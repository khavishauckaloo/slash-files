//! The panels that open from the search filters, the Sort button and Select.

use super::pane::Pane;
use super::window::Window;
use super::{commands, dialogs, icons};
use crate::config::{self, Level, SortKey, LATEST_FIRST};
use crate::filter::{self, Day, Picks, SizeRule, Stamp, When};
use crate::kinds;
use crate::order;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ------------------------------------------------------------------------ pieces

/// A tick box, or a radio button when it joins a group.
fn tick(label: &str, on: bool) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_label(label);
    c.set_active(on);
    c.add_css_class("pick");
    c
}

fn heading(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("section");
    l
}

/// Where a panel says why it cannot do what was asked.
fn error_line() -> gtk::Label {
    let l = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(30)
        .visible(false)
        .build();
    l.add_css_class("wrong");
    l
}

fn say(line: &gtk::Label, text: &str) {
    line.set_text(text);
    line.set_visible(!text.is_empty());
}

fn pill(label: &str, main: bool) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.add_css_class("chip");
    if main {
        b.add_css_class("go");
    }
    b
}

struct Panel {
    pop: gtk::Popover,
    body: gtk::Box,
    error: gtk::Label,
    buttons: gtk::Box,
}

/// A box under a title with its buttons at the bottom. It stays until a button
/// closes it, or a click lands somewhere else.
fn panel(title: &str, height: i32) -> Panel {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
    // Room for the focus outline, which the scrolled area would cut off.
    body.set_margin_start(3);
    body.set_margin_end(8);
    body.set_margin_top(3);
    let head = gtk::Label::new(Some(title));
    head.add_css_class("h2");
    let scroll = dialogs::scrolled(&body, 240, height.clamp(180, 560));
    // Grows when something wider is shown, such as the calendar.
    scroll.set_propagate_natural_width(true);
    // Shows there is more below, instead of a list that looks finished.
    scroll.set_overlay_scrolling(false);
    let error = error_line();
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let all = gtk::Box::new(gtk::Orientation::Vertical, 10);
    all.add_css_class("panel");
    all.append(&head);
    all.append(&scroll);
    all.append(&error);
    all.append(&buttons);
    let pop = gtk::Popover::builder().child(&all).has_arrow(true).build();
    pop.add_css_class("sheet");
    enter_confirms(&pop, &buttons);
    Panel {
        pop,
        body,
        error,
        buttons,
    }
}

/// Enter does what the last button says, unless another button has the focus.
/// Escape closes a panel by itself. Ticks are still made with Space.
fn enter_confirms(pop: &gtk::Popover, buttons: &gtk::Box) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (p, row) = (pop.downgrade(), buttons.downgrade());
    keys.connect_key_pressed(move |_, key, _, _| {
        if !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
            return glib::Propagation::Proceed;
        }
        let (Some(pop), Some(row)) = (p.upgrade(), row.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let on_button = pop
            .focus_child()
            .and_then(|_| pop.root().and_then(|r| r.focus()))
            .is_some_and(|w| w.type_() == gtk::Button::static_type());
        match row.last_child().and_downcast::<gtk::Button>() {
            Some(main) if !on_button => {
                main.emit_clicked();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    pop.add_controller(keys);
}

/// Opens a panel pointing at a button, and lets go of it once it has closed.
fn open_at(pop: &gtk::Popover, anchor: &impl IsA<gtk::Widget>) {
    pop.set_parent(anchor);
    // A tooltip would sit on top of the panel's title.
    let button = anchor.as_ref().clone();
    let tip = button.has_tooltip();
    button.set_has_tooltip(false);
    pop.connect_closed(move |p| {
        button.set_has_tooltip(tip);
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

fn room(win: &Rc<Window>) -> i32 {
    win.win.height() - 210
}

// -------------------------------------------------------------------------- sort

struct SortRow {
    key: SortKey,
    main: gtk::CheckButton,
    number: gtk::Label,
    ways: gtk::Revealer,
    first: gtk::CheckButton,
    second: gtk::CheckButton,
}

pub fn sort(win: &Rc<Window>, anchor: &impl IsA<gtk::Widget>) {
    let p = panel("Sort by", room(win));
    // The keys in the order they were ticked: the first one decides.
    let ticked: Rc<RefCell<Vec<SortKey>>> = Rc::new(RefCell::new(
        win.pane().order().iter().map(|l| l.0).collect(),
    ));
    let mut rows = vec![];
    for key in order::KEYS {
        let now = win.pane().order().iter().find(|l| l.0 == key).copied();
        let main = tick(order::name_of(key), now.is_some());
        main.set_hexpand(true);
        let number = gtk::Label::new(None);
        number.add_css_class("number");
        number.set_valign(gtk::Align::Center);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&main);
        line.append(&number);
        let [(a, a_desc), (b, _)] = order::directions(key);
        let desc = now.map_or(a_desc, |l| l.1);
        let first = tick(a, desc == a_desc);
        let second = tick(b, desc != a_desc);
        second.set_group(Some(&first));
        let inner = gtk::Box::new(gtk::Orientation::Vertical, 2);
        inner.add_css_class("sub");
        inner.append(&first);
        inner.append(&second);
        if key == SortKey::Modified {
            let note = dialogs::note("New downloads and copies count as recent");
            note.set_max_width_chars(26);
            inner.append(&note);
        }
        let ways = gtk::Revealer::builder()
            .child(&inner)
            .reveal_child(now.is_some())
            .build();
        p.body.append(&line);
        p.body.append(&ways);
        rows.push(SortRow {
            key,
            main,
            number,
            ways,
            first,
            second,
        });
    }
    let folders = tick("Folders before files", config::get(|s| s.folders_first));
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("apart");
    p.body.append(&rule);
    p.body.append(&folders);
    let everywhere = pill("Reset every folder…", false);
    everywhere.set_halign(gtk::Align::Start);
    everywhere.set_action_name(Some("win.reset-sort-all"));
    let pop = p.pop.downgrade();
    everywhere.connect_clicked(move |_| {
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
    });
    p.body.append(&everywhere);

    let rows = Rc::new(rows);
    let renumber = {
        let (rows, ticked) = (rows.clone(), ticked.clone());
        move || {
            let t = ticked.borrow();
            for r in rows.iter() {
                let at = t.iter().position(|k| *k == r.key);
                // A number only means something when there is more than one.
                let text = at.filter(|_| t.len() > 1).map(|i| (i + 1).to_string());
                r.number.set_text(text.as_deref().unwrap_or(""));
                r.number.set_visible(text.is_some());
                r.ways.set_reveal_child(at.is_some());
            }
        }
    };
    renumber();
    let renumber = Rc::new(renumber);
    for r in rows.iter() {
        let (ticked, renumber, key, error) =
            (ticked.clone(), renumber.clone(), r.key, p.error.clone());
        r.main.connect_toggled(move |c| {
            let mut t = ticked.borrow_mut();
            t.retain(|k| *k != key);
            if c.is_active() {
                t.push(key);
            }
            std::mem::drop(t);
            say(&error, "");
            renumber();
        });
    }

    let (reset, cancel, save) = (
        pill("Reset", false),
        pill("Cancel", false),
        pill("Save", true),
    );
    for b in [&reset, &cancel, &save] {
        p.buttons.append(b);
    }
    let pop = p.pop.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
    });
    let w = Rc::downgrade(win);
    let (r2, f2, t2) = (rows.clone(), folders.clone(), ticked.clone());
    reset.connect_clicked(move |_| {
        let Some(w) = w.upgrade() else { return };
        for r in r2.iter() {
            let on = r.key == LATEST_FIRST.0;
            r.main.set_active(on);
            let [(_, a_desc), _] = order::directions(r.key);
            let desc = if on { LATEST_FIRST.1 } else { a_desc };
            r.first.set_active(desc == a_desc);
            r.second.set_active(desc != a_desc);
        }
        t2.replace(vec![LATEST_FIRST.0]);
        renumber();
        f2.set_active(true);
        w.sort_by(vec![LATEST_FIRST], true);
        w.toast("Sorting reset: modified, latest first");
    });
    let w = Rc::downgrade(win);
    let (pop, error) = (p.pop.downgrade(), p.error.clone());
    save.connect_clicked(move |_| {
        let Some(w) = w.upgrade() else { return };
        let levels: Vec<Level> = ticked
            .borrow()
            .iter()
            .filter_map(|k| {
                let r = rows.iter().find(|r| r.key == *k)?;
                let [(_, a), (_, b)] = order::directions(r.key);
                Some((r.key, if r.first.is_active() { a } else { b }))
            })
            .collect();
        if levels.is_empty() {
            say(&error, "Tick at least one thing to sort by.");
            return;
        }
        let text = format!("Sorted by {}", order::describe(&levels));
        w.sort_by(levels, folders.is_active());
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
        w.toast(&text);
    });
    open_at(&p.pop, anchor);
}

// ------------------------------------------------------------------------ ticks

/// Tick boxes for stars and tags, filled from and read back into `Picks`.
struct MarkTicks {
    fixed: [gtk::CheckButton; 4],
    tags: Vec<(String, gtk::CheckButton)>,
}

impl MarkTicks {
    fn new(into: &gtk::Box, now: &Picks) -> Self {
        into.append(&heading("Stars"));
        let starred = tick("Starred", now.starred);
        let unstarred = tick("Not starred", now.unstarred);
        into.append(&starred);
        into.append(&unstarred);
        into.append(&heading("Tags"));
        let tagged = tick("Tagged", now.tagged);
        let untagged = tick("Not tagged", now.untagged);
        into.append(&tagged);
        into.append(&untagged);
        let tags = config::marks(|m| m.list.clone())
            .into_iter()
            .map(|t| {
                let c = tick(&t.name, now.tags.contains(&t.name));
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                c.set_hexpand(true);
                line.append(&c);
                line.append(&super::pane::dot(&t.name));
                into.append(&line);
                (t.name, c)
            })
            .collect();
        Self {
            fixed: [starred, unstarred, tagged, untagged],
            tags,
        }
    }
    fn read(&self, p: &mut Picks) {
        [p.starred, p.unstarred, p.tagged, p.untagged] =
            [0, 1, 2, 3].map(|i| self.fixed[i].is_active());
        p.tags = self
            .tags
            .iter()
            .filter(|t| t.1.is_active())
            .map(|t| t.0.clone())
            .collect();
    }
    fn clear(&self) {
        self.fixed
            .iter()
            .chain(self.tags.iter().map(|t| &t.1))
            .for_each(|c| c.set_active(false));
    }
}

/// The same for kinds of file, with a box for any other ending.
struct TypeTicks {
    kinds: Vec<(kinds::Kind, gtk::CheckButton)>,
    other: gtk::Entry,
}

impl TypeTicks {
    fn new(into: &gtk::Box, now: &Picks) -> Self {
        into.append(&heading("Types"));
        let kinds = kinds::FILTERS
            .iter()
            .map(|(n, k)| {
                let c = tick(n, now.kinds.contains(k));
                into.append(&c);
                (*k, c)
            })
            .collect();
        into.append(&heading("Other endings"));
        let other = gtk::Entry::builder()
            .placeholder_text("Such as psd, rar")
            .text(now.extensions.join(", "))
            .build();
        into.append(&other);
        Self { kinds, other }
    }
    fn read(&self, p: &mut Picks) -> Result<(), String> {
        p.kinds = self
            .kinds
            .iter()
            .filter(|k| k.1.is_active())
            .map(|k| k.0)
            .collect();
        p.extensions = filter::extensions(&self.other.text())?;
        Ok(())
    }
    fn clear(&self) {
        self.kinds.iter().for_each(|k| k.1.set_active(false));
        self.other.set_text("");
    }
}

// ----------------------------------------------------------------------- select

pub fn select(win: &Rc<Window>, anchor: &impl IsA<gtk::Widget>) {
    let p = panel("Select", room(win));
    let now = win.picked.borrow().clone();
    let marks = Rc::new(MarkTicks::new(&p.body, &now));
    let types = Rc::new(TypeTicks::new(&p.body, &now));
    let (reset, cancel, save) = (
        pill("Reset", false),
        pill("Cancel", false),
        pill("Save", true),
    );
    for b in [&reset, &cancel, &save] {
        p.buttons.append(b);
    }
    let pop = p.pop.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
    });
    let (w, m, t, error) = (
        Rc::downgrade(win),
        marks.clone(),
        types.clone(),
        p.error.clone(),
    );
    reset.connect_clicked(move |_| {
        let Some(w) = w.upgrade() else { return };
        m.clear();
        t.clear();
        say(&error, "");
        w.picked.replace(Picks::default());
        w.run("select-none");
        w.toast("Selection reset");
    });
    let (w, pop, error) = (Rc::downgrade(win), p.pop.downgrade(), p.error.clone());
    let apply = Rc::new(move || {
        let Some(w) = w.upgrade() else { return };
        let mut picks = Picks::default();
        marks.read(&mut picks);
        if let Err(e) = types.read(&mut picks) {
            say(&error, &e);
            return;
        }
        if picks.is_empty() {
            say(&error, "Tick something to select first.");
            return;
        }
        match w.select_picks(&picks) {
            0 => say(&error, "Nothing here matches these."),
            n => {
                w.picked.replace(picks);
                if let Some(p) = pop.upgrade() {
                    p.popdown();
                }
                w.toast(&if n == 1 {
                    "1 item selected".to_string()
                } else {
                    format!("{n} items selected")
                });
            }
        }
    });
    let a = apply.clone();
    save.connect_clicked(move |_| a());
    if let Some(e) = p.body.last_child().and_downcast::<gtk::Entry>() {
        e.connect_activate(move |_| apply());
    }
    open_at(&p.pop, anchor);
}

// ---------------------------------------------------------------- search filters

/// Gives the four filter buttons of a pane their panels.
pub fn wire(pane: &Rc<Pane>) {
    type Build = fn(&Rc<Pane>) -> gtk::Popover;
    let builds: [Build; 4] = [marks_panel, types_panel, date_panel, size_panel];
    for (button, build) in pane.filter_buttons().into_iter().zip(builds) {
        let w = Rc::downgrade(pane);
        // Built each time it opens, so it shows what is chosen now.
        button.set_create_popup_func(move |b| {
            if let Some(p) = w.upgrade() {
                b.set_popover(Some(&build(&p)));
            }
        });
    }
    let w = Rc::downgrade(pane);
    pane.clear_button().connect_clicked(move |_| {
        if let Some(p) = w.upgrade() {
            p.reset_search();
            toast(&p, "Search reset");
        }
    });
}

fn toast(pane: &Pane, text: &str) {
    if let Some(w) = pane.win.upgrade() {
        w.toast(text);
    }
}

fn height(pane: &Pane) -> i32 {
    pane.root.height() - 190
}

/// Adds Clear and Apply. `read` puts the panel's choice into the filters, and
/// `clear` takes its part out.
fn finish(
    p: &Panel,
    pane: &Rc<Pane>,
    what: &'static str,
    read: impl Fn(&mut filter::Filters) -> Result<String, String> + 'static,
    clear: impl Fn(&mut filter::Filters) + 'static,
) -> Rc<dyn Fn()> {
    let (reset, apply) = (pill("Clear", false), pill("Apply", true));
    p.buttons.append(&reset);
    p.buttons.append(&apply);
    let (w, pop) = (Rc::downgrade(pane), p.pop.downgrade());
    reset.connect_clicked(move |_| {
        let (Some(me), Some(pop)) = (w.upgrade(), pop.upgrade()) else {
            return;
        };
        let mut f = me.filters();
        clear(&mut f);
        pop.popdown();
        me.set_filters(f);
        toast(&me, &format!("{what} filter cleared"));
    });
    let (w, pop, error) = (Rc::downgrade(pane), p.pop.downgrade(), p.error.clone());
    let go: Rc<dyn Fn()> = Rc::new(move || {
        let (Some(me), Some(pop)) = (w.upgrade(), pop.upgrade()) else {
            return;
        };
        let mut f = me.filters();
        match read(&mut f) {
            Ok(done) => {
                pop.popdown();
                me.set_filters(f);
                toast(&me, &done);
            }
            Err(e) => say(&error, &e),
        }
    });
    let g = go.clone();
    apply.connect_clicked(move |_| g());
    go
}

fn marks_panel(pane: &Rc<Pane>) -> gtk::Popover {
    let p = panel("Stars and tags", height(pane));
    let ticks = MarkTicks::new(&p.body, &pane.filters().picks);
    finish(
        &p,
        pane,
        "Tag",
        move |f| {
            ticks.read(&mut f.picks);
            Ok(match f.picks.mark_names() {
                n if n.is_empty() => "Showing files with any tag".into(),
                n => format!("Showing: {}", n.join(", ")),
            })
        },
        |f| {
            let types = (f.picks.kinds.clone(), f.picks.extensions.clone());
            f.picks = Picks::default();
            (f.picks.kinds, f.picks.extensions) = types;
        },
    );
    p.pop
}

fn types_panel(pane: &Rc<Pane>) -> gtk::Popover {
    let p = panel("Type", height(pane));
    let ticks = Rc::new(TypeTicks::new(&p.body, &pane.filters().picks));
    let entry = ticks.other.clone();
    let go = finish(
        &p,
        pane,
        "Type",
        move |f| {
            ticks.read(&mut f.picks)?;
            Ok(match f.picks.type_names() {
                n if n.is_empty() => "Showing every type".into(),
                n => format!("Showing: {}", n.join(", ")),
            })
        },
        |f| {
            f.picks.kinds.clear();
            f.picks.extensions.clear();
        },
    );
    entry.connect_activate(move |_| go());
    p.pop
}

/// Radio buttons for a list of choices, with the one now marked.
fn radios<T: Copy + 'static>(
    into: &gtk::Box,
    list: &[(&str, T)],
    chosen: impl Fn(&T) -> bool,
    picked: Rc<dyn Fn(T)>,
) {
    let mut group: Option<gtk::CheckButton> = None;
    for (label, value) in list {
        let c = tick(label, false);
        c.set_group(group.as_ref());
        c.set_active(chosen(value));
        let (v, f) = (*value, picked.clone());
        c.connect_toggled(move |c| {
            if c.is_active() {
                f(v);
            }
        });
        into.append(&c);
        group.get_or_insert(c);
    }
}

fn date_panel(pane: &Rc<Pane>) -> gtk::Popover {
    let p = panel("Date", height(pane));
    let now = pane.filters();
    let today = filter::today();
    let stamp = Rc::new(Cell::new(now.stamp));
    let when = Rc::new(Cell::new(now.when));
    // The two ends of a range, kept while another choice is tried.
    let (from, to) = match now.when {
        When::Between(a, b) => (a, b),
        When::On(d) => (d, d),
        _ => (today, today),
    };
    let ends: Rc<Cell<(Day, Day)>> = Rc::new(Cell::new((from, to)));
    // Which end the calendar is setting.
    let second = Rc::new(Cell::new(false));

    // The calendar opens beside the choices, so both stay in view.
    p.body.set_orientation(gtk::Orientation::Horizontal);
    p.body.set_spacing(0);
    let left = gtk::Box::new(gtk::Orientation::Vertical, 2);
    left.set_width_request(230);
    p.body.append(&left);
    left.append(&heading("Look at"));
    let s = stamp.clone();
    radios(
        &left,
        &[
            ("Last changed", Stamp::Changed),
            ("Created", Stamp::Created),
        ],
        |v| *v == now.stamp,
        Rc::new(move |v| s.set(v)),
    );
    left.append(&heading("When"));
    let choices = gtk::Box::new(gtk::Orientation::Vertical, 2);
    left.append(&choices);

    let end_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let start_btn = gtk::ToggleButton::new();
    let stop_btn = gtk::ToggleButton::new();
    for b in [&start_btn, &stop_btn] {
        b.add_css_class("chip");
        b.set_hexpand(true);
        end_row.append(b);
    }
    stop_btn.set_group(Some(&start_btn));
    start_btn.set_active(true);
    let calendar = gtk::Calendar::new();
    calendar.add_css_class("pickday");
    let pick = gtk::Box::new(gtk::Orientation::Vertical, 8);
    pick.set_margin_start(16);
    pick.set_valign(gtk::Align::Center);
    pick.append(&end_row);
    pick.append(&calendar);
    let reveal = gtk::Revealer::builder()
        .child(&pick)
        .transition_type(gtk::RevealerTransitionType::None)
        .visible(false)
        .build();
    p.body.append(&reveal);

    let show = {
        let (when, ends, second, error) =
            (when.clone(), ends.clone(), second.clone(), p.error.clone());
        let (start_btn, stop_btn, calendar, reveal, end_row) = (
            start_btn.clone(),
            stop_btn.clone(),
            calendar.clone(),
            reveal.clone(),
            end_row.clone(),
        );
        Rc::new(move || {
            say(&error, "");
            let range = matches!(when.get(), When::Between(..));
            let one = matches!(when.get(), When::On(_));
            reveal.set_visible(range || one);
            reveal.set_reveal_child(range || one);
            end_row.set_visible(range);
            let (a, b) = ends.get();
            start_btn.set_label(&format!("From {}", filter::show_day(a)));
            stop_btn.set_label(&format!("To {}", filter::show_day(b)));
            let d = if range && second.get() { b } else { a };
            if let Ok(t) = glib::DateTime::from_local(d.0, d.1, d.2, 12, 0, 0.0) {
                calendar.select_day(&t);
            }
        })
    };
    let w = when.clone();
    let sh = show.clone();
    radios(
        &choices,
        &[
            ("Any time", When::Any),
            ("Today", When::Today),
            ("Yesterday", When::Yesterday),
            ("Past 7 days", When::Week),
            ("Past 30 days", When::Month),
            ("Past year", When::Year),
            ("On a date", When::On(today)),
            ("Between two dates", When::Between(today, today)),
        ],
        |v| std::mem::discriminant(v) == std::mem::discriminant(&now.when),
        Rc::new(move |v| {
            w.set(v);
            sh();
        }),
    );
    for (b, is_second) in [(&start_btn, false), (&stop_btn, true)] {
        let (second, show) = (second.clone(), show.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                second.set(is_second);
                show();
            }
        });
    }
    let (e, s, sh, w) = (ends.clone(), second.clone(), show.clone(), when.clone());
    calendar.connect_day_selected(move |c| {
        let d = c.date().ymd();
        let (mut a, mut b) = e.get();
        let at_second = matches!(w.get(), When::Between(..)) && s.get();
        let old = if at_second { b } else { a };
        if d == old {
            return;
        }
        if at_second {
            b = d;
        } else {
            a = d;
        }
        e.set((a, b));
        sh();
    });
    show();

    finish(
        &p,
        pane,
        "Date",
        move |f| {
            let (a, b) = ends.get();
            let chosen = match when.get() {
                When::On(_) => When::On(a),
                When::Between(..) => When::Between(a, b),
                other => other,
            };
            chosen.range(today)?;
            (f.when, f.stamp) = (chosen, stamp.get());
            let verb = if f.stamp == Stamp::Created {
                "created"
            } else {
                "changed"
            };
            Ok(match chosen {
                When::Any => "Showing files from any time".into(),
                When::On(_) => format!("Showing files {verb} on {}", chosen.describe()),
                When::Between(a, b) if a == b => {
                    format!("Showing files {verb} on {}", chosen.describe())
                }
                When::Between(a, b) => format!(
                    "Showing files {verb} from {} to {}",
                    filter::show_day(a),
                    filter::show_day(b)
                ),
                _ => format!("Showing files {verb}: {}", chosen.describe().to_lowercase()),
            })
        },
        |f| (f.when, f.stamp) = (When::Any, Stamp::Changed),
    );
    p.pop
}

fn size_panel(pane: &Rc<Pane>) -> gtk::Popover {
    let p = panel("Size", height(pane));
    let now = pane.filters().size;
    let rule = Rc::new(Cell::new(now.rule));
    let unit = Rc::new(Cell::new(now.unit));
    let choices = gtk::Box::new(gtk::Orientation::Vertical, 2);
    p.body.append(&choices);

    let entry = |text: &str, hint: &str| {
        gtk::Entry::builder()
            .text(text)
            .placeholder_text(hint)
            .input_purpose(gtk::InputPurpose::Number)
            .hexpand(true)
            .width_chars(8)
            .build()
    };
    let first = entry(&now.first, "Size");
    let from = first.clone();
    let second = entry(&now.second, "Up to");
    let fields = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    fields.append(&first);
    fields.append(&second);
    let units = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    units.add_css_class("units");
    let mut group: Option<gtk::ToggleButton> = None;
    for (i, (name, _)) in filter::UNITS.iter().enumerate() {
        let b = gtk::ToggleButton::with_label(name);
        b.add_css_class("chip");
        b.set_group(group.as_ref());
        b.set_active(i == now.unit);
        let u = unit.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                u.set(i);
            }
        });
        units.append(&b);
        group.get_or_insert(b);
    }
    let hint = dialogs::note("");
    hint.set_max_width_chars(28);
    let typed = gtk::Box::new(gtk::Orientation::Vertical, 8);
    typed.append(&fields);
    typed.append(&units);
    typed.append(&hint);
    let reveal = gtk::Revealer::builder().child(&typed).build();
    p.body.append(&reveal);

    let show = {
        let (reveal, second, hint, error) = (
            reveal.clone(),
            second.clone(),
            hint.clone(),
            p.error.clone(),
        );
        Rc::new(move |r: SizeRule| {
            say(&error, "");
            reveal.set_reveal_child(r != SizeRule::Any);
            second.set_visible(r == SizeRule::Between);
            from.set_placeholder_text(Some(if r == SizeRule::Between {
                "From"
            } else {
                "Size"
            }));
            hint.set_text(match r {
                SizeRule::Exactly => "5 MB includes every file shown as 5.0 MB.",
                _ => "1 MB is 1,000,000 bytes. Folders are left out.",
            });
        })
    };
    let (r, sh) = (rule.clone(), show.clone());
    radios(
        &choices,
        &[
            ("Any size", SizeRule::Any),
            ("Exactly", SizeRule::Exactly),
            ("At least", SizeRule::AtLeast),
            ("At most", SizeRule::AtMost),
            ("Between two sizes", SizeRule::Between),
        ],
        |v| *v == now.rule,
        Rc::new(move |v| {
            r.set(v);
            sh(v);
        }),
    );
    show(now.rule);

    let (a, b) = (first.clone(), second.clone());
    let go = finish(
        &p,
        pane,
        "Size",
        move |f| {
            let choice = filter::SizeChoice {
                rule: rule.get(),
                first: a.text().trim().into(),
                second: b.text().trim().into(),
                unit: unit.get(),
            };
            choice.range()?;
            f.size = choice;
            Ok(match f.size.rule {
                SizeRule::Any => "Showing every size".into(),
                _ => format!("Showing files: {}", f.size.describe().to_lowercase()),
            })
        },
        |f| f.size = Default::default(),
    );
    for e in [first, second] {
        let go = go.clone();
        e.connect_activate(move |_| go());
    }
    p.pop
}

// -------------------------------------------------------------------------- zoom

/// The row in the menu: smaller, the size now, bigger, and back to normal.
pub fn zoom_row(win: &Rc<Window>) -> gtk::Box {
    let opened = config::get(|s| s.scale);
    let value = gtk::Label::new(Some(&format!("{opened}%")));
    value.add_css_class("zoomval");
    value.set_width_chars(5);
    let name = gtk::Label::builder()
        .label("Icon size")
        .xalign(0.0)
        .hexpand(true)
        .build();
    let less = icons::button("minus", &commands::tip("zoom-out", "Smaller icons"));
    let more = icons::button("plus", &commands::tip("zoom-in", "Bigger icons"));
    let reset = icons::button("undo-2", &commands::tip("zoom-reset", "Reset icon size"));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    line.append(&name);
    line.append(&less);
    line.append(&value);
    line.append(&more);
    line.append(&reset);
    let was = gtk::Label::builder()
        .label(format!("Was {opened}% when opened"))
        .xalign(0.0)
        .build();
    was.add_css_class("mut");
    was.add_css_class("small");
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    row.add_css_class("zoomrow");
    let keys = gtk::Label::builder()
        .label("Keys: Ctrl +, Ctrl −, Ctrl 0, Ctrl+wheel")
        .xalign(0.0)
        .build();
    keys.add_css_class("mut");
    keys.add_css_class("small");
    row.append(&line);
    row.append(&was);
    row.append(&keys);
    for (b, action) in [(less, "zoom-out"), (more, "zoom-in"), (reset, "zoom-reset")] {
        let (w, value) = (Rc::downgrade(win), value.clone());
        b.connect_clicked(move |_| {
            if let Some(w) = w.upgrade() {
                w.run(action);
                value.set_text(&format!("{}%", config::get(|s| s.scale)));
            }
        });
    }
    row
}
