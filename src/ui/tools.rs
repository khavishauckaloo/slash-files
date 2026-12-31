//! Rename many, disk usage and duplicates.

use super::dialogs::{filling, form, note, words};
use super::icons;
use super::item::Item;
use super::window::Window;
use crate::ops::{self, Action};
use crate::rename::{preview, Case, Input, Rule};
use crate::search::{self, Node};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub fn batch_rename(win: &Rc<Window>, items: Vec<Item>) {
    let f = form(&format!("Rename {} items", items.len()), "Rename", 760);
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let stack = gtk::Stack::new();
    let mut group: Option<gtk::ToggleButton> = None;
    let find = gtk::Entry::builder()
        .placeholder_text("Find")
        .hexpand(true)
        .build();
    let with = gtk::Entry::builder()
        .placeholder_text("Replace with")
        .hexpand(true)
        .build();
    let regex = gtk::CheckButton::with_label("Regular expression");
    let case = gtk::CheckButton::with_label("Match case");
    let template = gtk::Entry::builder()
        .text("{name} {nn}")
        .hexpand(true)
        .build();
    let start = gtk::SpinButton::with_range(0.0, 1e9, 1.0);
    start.set_value(1.0);
    let cases = gtk::DropDown::from_strings(&[
        "lower case",
        "UPPER CASE",
        "Title Case",
        "snake_case",
        "kebab-case",
    ]);

    let r = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let l = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    l.append(&find);
    l.append(&with);
    r.append(&l);
    let l = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    l.append(&regex);
    l.append(&case);
    r.append(&l);
    stack.add_named(&r, Some("0"));
    let r = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let l = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    l.append(&template);
    l.append(&words("from"));
    l.append(&start);
    r.append(&l);
    let l = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for (t, tip) in [
        ("{name}", "The old name"),
        ("{nnn}", "001, 002, 003"),
        ("{date}", "Day it was changed"),
        ("{parent}", "Folder name"),
        ("{ext}", "Extension"),
    ] {
        let b = gtk::Button::builder().label(t).tooltip_text(tip).build();
        b.add_css_class("chip");
        let e = template.clone();
        b.connect_clicked(move |_| {
            let mut p = e.position();
            e.insert_text(t, &mut p);
            e.set_position(p);
        });
        l.append(&b);
    }
    r.append(&l);
    stack.add_named(&r, Some("1"));
    let r = gtk::Box::new(gtk::Orientation::Vertical, 8);
    r.append(&cases);
    stack.add_named(&r, Some("2"));

    let list = gtk::Grid::builder()
        .column_spacing(14)
        .row_spacing(6)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    let inputs: Vec<Input> = items
        .iter()
        .map(|i| {
            let d = i.data();
            Input {
                name: d
                    .file
                    .basename()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                is_dir: d.is_dir,
                date: glib::DateTime::from_unix_local(d.mtime)
                    .and_then(|d| d.format("%Y-%m-%d"))
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                parent: d
                    .file
                    .parent()
                    .map(|p| ops::display_name(&p))
                    .unwrap_or_default(),
            }
        })
        .collect();
    const SHOW: usize = 200;
    let cells: Vec<gtk::Label> = inputs
        .iter()
        .take(SHOW)
        .enumerate()
        .map(|(n, i)| {
            let mk = |t: &str| {
                gtk::Label::builder()
                    .label(t)
                    .xalign(0.0)
                    .hexpand(true)
                    .width_chars(28)
                    .max_width_chars(28)
                    .ellipsize(pango::EllipsizeMode::Middle)
                    .build()
            };
            let a = mk(&i.name);
            a.add_css_class("mut");
            let b = mk("");
            let arrow = icons::image("arrow-right");
            arrow.add_css_class("mut");
            list.attach(&a, 0, n as i32, 1, 1);
            list.attach(&arrow, 1, n as i32, 1, 1);
            list.attach(&b, 2, n as i32, 1, 1);
            b
        })
        .collect();
    let status = note("");
    status.add_css_class("small");
    let mode = Rc::new(std::cell::Cell::new(0));
    let result: Rc<RefCell<Vec<String>>> = Rc::default();
    let dir = win.pane().location();
    let update: Rc<dyn Fn()> = Rc::new({
        let (find, with, regex, case, template, start, cases) = (
            find.clone(),
            with.clone(),
            regex.clone(),
            case.clone(),
            template.clone(),
            start.clone(),
            cases.clone(),
        );
        let (mode, result, ok, status) =
            (mode.clone(), result.clone(), f.ok.clone(), status.clone());
        move || {
            let rule = match mode.get() {
                0 => Rule::Replace {
                    find: find.text().into(),
                    with: with.text().into(),
                    regex: regex.is_active(),
                    case: case.is_active(),
                },
                1 => Rule::Template {
                    text: template.text().into(),
                    start: start.value() as u64,
                },
                _ => Rule::Case(
                    [
                        Case::Lower,
                        Case::Upper,
                        Case::Title,
                        Case::Snake,
                        Case::Kebab,
                    ][cases.selected() as usize],
                ),
            };
            match preview(&inputs, &rule, |n| ops::exists(&dir.child(n))) {
                Err(e) => {
                    status.set_text(&e);
                    ok.set_sensitive(false);
                }
                Ok(rows) => {
                    let bad = rows.iter().filter(|r| r.problem.is_some()).count();
                    let changed = rows
                        .iter()
                        .zip(&inputs)
                        .filter(|(r, i)| r.new != i.name)
                        .count();
                    for (l, (r, i)) in cells.iter().zip(rows.iter().zip(&inputs)) {
                        l.set_text(&match r.problem {
                            Some(p) => format!("{}  ({p})", r.new),
                            None => r.new.clone(),
                        });
                        for (c, on) in [
                            ("bad", r.problem.is_some()),
                            ("good", r.problem.is_none() && r.new != i.name),
                            ("mut", r.new == i.name),
                        ] {
                            if on {
                                l.add_css_class(c)
                            } else {
                                l.remove_css_class(c)
                            }
                        }
                    }
                    status.set_text(&if bad > 0 {
                        format!("{bad} names cannot be used")
                    } else {
                        format!("{changed} of {} will change", inputs.len())
                    });
                    ok.set_sensitive(bad == 0 && changed > 0);
                    result.replace(rows.into_iter().map(|r| r.new).collect());
                }
            }
        }
    });
    for (i, t) in ["Find and replace", "Template", "Letter case"]
        .into_iter()
        .enumerate()
    {
        let b = gtk::ToggleButton::with_label(t);
        b.add_css_class("chip");
        b.set_group(group.as_ref());
        b.set_active(i == 0);
        let (s, m, u) = (stack.clone(), mode.clone(), update.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                s.set_visible_child_name(&i.to_string());
                m.set(i);
                u();
            }
        });
        tabs.append(&b);
        group.get_or_insert(b);
    }
    f.dlg.set_default_widget(Some(&f.ok));
    for e in [&find, &with, &template] {
        e.set_activates_default(true);
        let u = update.clone();
        e.connect_changed(move |_| u());
    }
    for c in [&regex, &case] {
        let u = update.clone();
        c.connect_toggled(move |_| u());
    }
    let u = update.clone();
    start.connect_value_changed(move |_| u());
    let u = update.clone();
    cases.connect_selected_notify(move |_| u());
    update();

    f.body.append(&tabs);
    f.body.append(&stack);
    let s = filling(&list);
    f.tall(600);
    s.add_css_class("boxed");
    f.body.append(&s);
    f.body.append(&status);
    let (d, w) = (f.dlg.downgrade(), win.clone());
    f.ok.connect_clicked(move |_| {
        let pairs = items
            .iter()
            .zip(result.borrow().iter())
            .filter_map(|(i, n)| Some((i.file(), i.file().parent()?.child(n))))
            .filter(|(a, b)| !a.equal(b))
            .collect();
        if let Some(d) = d.upgrade() {
            d.close();
        }
        w.perform(Action::Relocate(pairs));
    });
    f.dlg.present(Some(&win.win));
    find.grab_focus();
}

/// A dialog that shows progress, then whatever the work produced.
fn working<T: Send + 'static>(
    win: &Rc<Window>,
    title: &str,
    work: impl FnOnce(gio::Cancellable, async_channel::Sender<String>) -> T + Send + 'static,
    show: impl FnOnce(&Rc<Window>, &adw::Dialog, &gtk::Box, T) + 'static,
) {
    let f = form(title, "", 660);
    f.tall(590);
    let spin = gtk::Spinner::builder()
        .spinning(true)
        .width_request(26)
        .height_request(26)
        .build();
    let label = note("Looking at files");
    label.set_xalign(0.5);
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .valign(gtk::Align::Center)
        .height_request(300)
        .build();
    b.append(&gtk::Box::builder().vexpand(true).build());
    b.append(&spin);
    b.append(&label);
    b.append(&gtk::Box::builder().vexpand(true).build());
    f.body.append(&b);
    let cancel = gio::Cancellable::new();
    let c = cancel.clone();
    f.dlg.connect_closed(move |_| c.cancel());
    let (tx, rx) = async_channel::bounded::<String>(2);
    glib::spawn_future_local(async move {
        while let Ok(s) = rx.recv().await {
            label.set_text(&s);
        }
    });
    f.dlg.present(Some(&win.win));
    let win = win.clone();
    glib::spawn_future_local(async move {
        let c = cancel.clone();
        let r = gio::spawn_blocking(move || work(c, tx)).await;
        if cancel.is_cancelled() {
            return;
        }
        if let Ok(r) = r {
            super::preview::clear(&f.body);
            show(&win, &f.dlg, &f.body, r);
        }
    });
}

pub fn usage(win: &Rc<Window>) {
    let Some(root) = win.pane().location().path() else {
        win.fail("Disk usage works on local folders");
        return;
    };
    let r = root.clone();
    working(
        win,
        "Disk usage",
        move |c, tx| search::usage(&r, &c, &tx),
        move |win, dlg, body, tree| {
            let trail: Rc<RefCell<Vec<usize>>> = Rc::default();
            let tree = Rc::new(tree);
            let path = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::Start)
                .build();
            path.add_css_class("strong");
            let up = icons::button("arrow-up", "Up one folder");
            let go = icons::button("folder-open", "Show this folder");
            let total = words("");
            total.set_wrap(false);
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            head.append(&up);
            head.append(&path);
            head.append(&total);
            head.append(&go);
            let list = gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .build();
            list.add_css_class("boxed");
            body.append(&head);
            body.append(&filling(&list));

            fn at<'a>(t: &'a Node, trail: &[usize]) -> &'a Node {
                trail.iter().fold(t, |n, i| &n.children[*i])
            }
            let full = {
                let (tree, trail) = (tree.clone(), trail.clone());
                move || {
                    let mut p = root.clone();
                    let mut n: &Node = &tree;
                    for i in trail.borrow().iter() {
                        n = &n.children[*i];
                        p.push(&n.name);
                    }
                    p
                }
            };
            let fill: Rc<dyn Fn()> = Rc::new({
                let (list, tree, trail, full, up) = (
                    list.clone(),
                    tree.clone(),
                    trail.clone(),
                    full.clone(),
                    up.clone(),
                );
                move || {
                    list.remove_all();
                    let n = at(&tree, &trail.borrow());
                    path.set_text(&full().display().to_string());
                    total.set_text(&format!(
                        "{} in {} files",
                        glib::format_size(n.size),
                        n.files
                    ));
                    up.set_sensitive(!trail.borrow().is_empty());
                    let max = n.children.first().map_or(1, |c| c.size.max(1));
                    for c in n.children.iter().take(150) {
                        let g = gtk::Grid::builder()
                            .column_spacing(12)
                            .row_spacing(6)
                            .build();
                        let i = icons::image(if c.is_dir {
                            "folder"
                        } else {
                            crate::kinds::by_name(&c.name).icon()
                        });
                        i.add_css_class("mut");
                        g.attach(&i, 0, 0, 1, 1);
                        g.attach(
                            &gtk::Label::builder()
                                .label(&c.name)
                                .xalign(0.0)
                                .hexpand(true)
                                .ellipsize(pango::EllipsizeMode::Middle)
                                .build(),
                            1,
                            0,
                            1,
                            1,
                        );
                        let pct = if n.size > 0 {
                            c.size as f64 * 100.0 / n.size as f64
                        } else {
                            0.0
                        };
                        g.attach(
                            &words(&format!("{:>5.1}%  {:>9}", pct, glib::format_size(c.size))),
                            2,
                            0,
                            1,
                            1,
                        );
                        let lv = gtk::ProgressBar::builder()
                            .fraction(c.size as f64 / max as f64)
                            .build();
                        g.attach(&lv, 1, 1, 2, 1);
                        let r = gtk::ListBoxRow::builder()
                            .child(&g)
                            .activatable(c.is_dir && !c.children.is_empty())
                            .build();
                        list.append(&r);
                    }
                }
            });
            fill();
            let (t, fl) = (trail.clone(), fill.clone());
            list.connect_row_activated(move |_, r| {
                t.borrow_mut().push(r.index() as usize);
                fl();
            });
            let (t, fl) = (trail.clone(), fill);
            up.connect_clicked(move |_| {
                t.borrow_mut().pop();
                fl();
            });
            let (w, d) = (win.clone(), dlg.downgrade());
            go.connect_clicked(move |_| {
                w.pane().go(gio::File::for_path(full()));
                if let Some(d) = d.upgrade() {
                    d.close();
                }
            });
        },
    );
}

pub fn duplicates(win: &Rc<Window>) {
    let Some(root) = win.pane().location().path() else {
        win.fail("Finding duplicates works on local folders");
        return;
    };
    let hidden = crate::config::get(|s| s.hidden);
    let r = root.clone();
    working(
        win,
        "Duplicates",
        move |c, tx| search::duplicates(&r, hidden, &c, &tx),
        move |win, dlg, body, groups| {
            if groups.is_empty() {
                let b = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(12)
                    .height_request(240)
                    .valign(gtk::Align::Center)
                    .build();
                let i = icons::image("circle-check");
                i.set_pixel_size(44);
                i.set_margin_top(60);
                i.add_css_class("good");
                b.append(&i);
                b.append(&gtk::Label::new(Some("No two files here are the same")));
                body.append(&b);
                return;
            }
            let waste: u64 = groups.iter().map(|(s, v)| s * (v.len() as u64 - 1)).sum();
            body.append(&note(&format!(
                "{} sets, {} could be freed. The first of each set is kept unless you tick it.",
                groups.len(),
                glib::format_size(waste)
            )));
            let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
            let checks: Rc<RefCell<Vec<(gtk::CheckButton, PathBuf, usize)>>> = Rc::default();
            for (g, (size, paths)) in groups.iter().take(300).enumerate() {
                let l = gtk::ListBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    .build();
                l.add_css_class("boxed");
                for (i, p) in paths.iter().enumerate() {
                    let r = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                    let c = gtk::CheckButton::builder().active(i > 0).build();
                    r.append(&c);
                    let rel = p.strip_prefix(&root).unwrap_or(p).display().to_string();
                    r.append(
                        &gtk::Label::builder()
                            .label(&rel)
                            .xalign(0.0)
                            .hexpand(true)
                            .ellipsize(pango::EllipsizeMode::Middle)
                            .tooltip_text(p.display().to_string())
                            .build(),
                    );
                    if i == 0 {
                        r.append(&words(&glib::format_size(*size)));
                    }
                    l.append(&r);
                    checks.borrow_mut().push((c, p.clone(), g));
                }
                b.append(&l);
            }
            body.append(&filling(&b));
            let ok = gtk::Button::builder()
                .label("Move ticked to trash")
                .halign(gtk::Align::End)
                .build();
            ok.add_css_class("pill");
            ok.add_css_class("go");
            body.append(&ok);
            // Every copy ticked would lose the file, so the button refuses that.
            let check: Rc<dyn Fn()> = Rc::new({
                let (checks, ok) = (checks.clone(), ok.clone());
                move || {
                    let mut left = std::collections::HashMap::<usize, bool>::new();
                    let mut n = 0;
                    for (c, _, g) in checks.borrow().iter() {
                        *left.entry(*g).or_default() |= !c.is_active();
                        n += usize::from(c.is_active());
                    }
                    let safe = left.values().all(|v| *v);
                    ok.set_sensitive(safe && n > 0);
                    ok.set_tooltip_text(
                        (!safe).then_some("Leave at least one file of each set unticked"),
                    );
                }
            });
            for (c, _, _) in checks.borrow().iter() {
                let k = check.clone();
                c.connect_toggled(move |_| k());
            }
            check();
            let (w, d) = (win.clone(), dlg.downgrade());
            ok.connect_clicked(move |_| {
                let v = checks
                    .borrow()
                    .iter()
                    .filter(|(c, _, _)| c.is_active())
                    .map(|(_, p, _)| gio::File::for_path(p))
                    .collect();
                if let Some(d) = d.upgrade() {
                    d.close();
                }
                w.perform(Action::Trash(v));
            });
        },
    );
}
