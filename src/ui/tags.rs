//! Making, renaming, colouring and deleting tags.

use super::dialogs::{ask_name, confirm, form, note, scrolled, words};
use super::icons;
use super::pane;
use super::window::Window;
use crate::config::{self, COLORS};
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::RefCell;
use std::rc::Rc;

/// A row of colours, one of them picked.
fn swatches(now: &str, picked: impl Fn(&'static str) + 'static) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let picked = Rc::new(picked);
    let mut group: Option<gtk::ToggleButton> = None;
    for (name, hex) in COLORS {
        let t = gtk::ToggleButton::builder()
            .child(&pane::swatch(hex, name))
            .tooltip_text(*name)
            .active(*hex == now)
            .build();
        t.add_css_class("swatch");
        t.set_group(group.as_ref());
        let p = picked.clone();
        t.connect_toggled(move |t| {
            if t.is_active() {
                p(hex);
            }
        });
        b.append(&t);
        group.get_or_insert(t);
    }
    b
}

/// `files` get the new tag straight away.
pub fn new(win: &Rc<Window>, files: Vec<String>) {
    let f = form("New tag", "Create", 430);
    let e = gtk::Entry::builder()
        .placeholder_text("Name")
        .activates_default(true)
        .max_length(30)
        .build();
    let err = note("");
    err.add_css_class("bad");
    let color = Rc::new(RefCell::new(config::marks(|m| m.next_color())));
    let c = color.clone();
    let now = *color.borrow();
    f.body.append(&e);
    f.body.append(&swatches(now, move |h| {
        c.replace(h);
    }));
    f.body.append(&err);
    if !files.is_empty() {
        f.body.append(&note(&if files.len() == 1 {
            "It goes on the selected item.".into()
        } else {
            format!("It goes on the {} selected items.", files.len())
        }));
    }
    f.dlg.set_default_widget(Some(&f.ok));
    f.ok.set_sensitive(false);
    let ok = f.ok.clone();
    e.connect_changed(move |e| {
        let p = config::marks(|m| m.tag_problem(&e.text(), None));
        ok.set_sensitive(p.is_none());
        // Always there, so the dialog does not jump when it has something to say.
        err.set_text(p.as_deref().filter(|_| !e.text().is_empty()).unwrap_or(""));
    });
    let (d, w, e2) = (f.dlg.downgrade(), win.clone(), e.clone());
    f.ok.connect_clicked(move |_| {
        let name = e2.text().trim().to_string();
        let mut r = Ok(());
        config::set_marks(|m| {
            r = m.add_tag(&name, *color.borrow());
            if r.is_ok() && !files.is_empty() {
                m.toggle_tag(&files, &name);
            }
        });
        if let Err(p) = r {
            w.fail(&p);
            return;
        }
        if let Some(d) = d.upgrade() {
            d.close();
        }
        w.tags_changed();
    });
    f.dlg.present(Some(&win.win));
    e.grab_focus();
}

pub fn rename(win: &Rc<Window>, name: &str) {
    let (old, w) = (name.to_string(), win.clone());
    let o = old.clone();
    ask_name(
        win,
        "Rename tag",
        "Rename",
        name,
        move |n| config::marks(|m| m.tag_problem(n, Some(&o))),
        move |n| {
            let mut r = Ok(());
            config::set_marks(|m| r = m.rename_tag(&old, &n));
            match r {
                Ok(()) => w.tag_renamed(&old, &n),
                Err(e) => w.fail(&e),
            }
        },
    );
}

pub fn clear(win: &Rc<Window>, name: String) {
    let n = config::marks(|m| m.tagged(&name).len());
    if n == 0 {
        win.tell("No file has this tag");
        return;
    }
    let w = win.clone();
    glib::spawn_future_local(async move {
        let what = if n == 1 {
            "1 file".into()
        } else {
            format!("{n} files")
        };
        if confirm(
            &w,
            &format!("Take “{name}” off {what}?"),
            "The files stay. The tag stays too.",
            "Take off",
            false,
        )
        .await
        {
            config::set_marks(|m| m.clear_tag(&name));
            w.tags_changed();
        }
    });
}

pub fn delete(win: &Rc<Window>, names: Vec<String>) {
    let used: usize = config::marks(|m| {
        m.tags
            .values()
            .filter(|v| v.iter().any(|t| names.contains(t)))
            .count()
    });
    let w = win.clone();
    glib::spawn_future_local(async move {
        let what = if let [n] = names.as_slice() {
            format!("“{n}”")
        } else {
            format!("{} tags", names.len())
        };
        let files = if used == 1 {
            "1 file".into()
        } else {
            format!("{used} files")
        };
        if used == 0
            || confirm(
                &w,
                &format!("Delete {what}?"),
                &format!("It comes off {files}. The files themselves stay."),
                "Delete",
                true,
            )
            .await
        {
            config::set_marks(|m| names.iter().for_each(|n| m.delete_tag(n)));
            w.tags_changed();
        }
    });
}

/// Every tag in one list, to change one or delete many.
pub fn edit(win: &Rc<Window>) {
    let f = form("Tags", "", 520);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed");
    let all = gtk::CheckButton::with_label("Select all");
    let del = gtk::Button::with_label("Delete");
    del.add_css_class("chip");
    del.add_css_class("warn");
    let new_ = gtk::Button::with_label("New tag");
    new_.add_css_class("chip");
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    all.set_hexpand(true);
    bar.append(&all);
    bar.append(&del);
    bar.append(&new_);
    let none = note("No tags yet.");
    f.body.append(&bar);
    f.body.append(&none);
    f.body.append(&scrolled(&list, 462, 420));

    let checks: Rc<RefCell<Vec<(gtk::CheckButton, String)>>> = Rc::default();
    let busy = Rc::new(std::cell::Cell::new(false));
    let show: Rc<dyn Fn()> = Rc::new({
        let (checks, all, del, busy) = (checks.clone(), all.clone(), del.clone(), busy.clone());
        move || {
            let c = checks.borrow();
            let n = c.iter().filter(|(c, _)| c.is_active()).count();
            del.set_sensitive(n > 0);
            del.set_label(&if n > 0 {
                format!("Delete {n}")
            } else {
                "Delete".into()
            });
            busy.set(true);
            all.set_active(n > 0 && n == c.len());
            all.set_inconsistent(n > 0 && n < c.len());
            busy.set(false);
            all.set_sensitive(!c.is_empty());
        }
    });
    let fill: Rc<dyn Fn()> = Rc::new({
        let (list, checks, show, w, none) = (
            list.clone(),
            checks.clone(),
            show.clone(),
            win.clone(),
            none.clone(),
        );
        move || {
            let ticked: Vec<String> = checks
                .borrow()
                .iter()
                .filter(|(c, _)| c.is_active())
                .map(|(_, n)| n.clone())
                .collect();
            list.remove_all();
            checks.borrow_mut().clear();
            let tags = config::marks(|m| {
                m.list
                    .iter()
                    .map(|t| (t.clone(), m.tagged(&t.name).len()))
                    .collect::<Vec<_>>()
            });
            none.set_visible(tags.is_empty());
            list.set_visible(!tags.is_empty());
            for (t, n) in tags {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                let c = gtk::CheckButton::builder()
                    .active(ticked.contains(&t.name))
                    .build();
                let s = show.clone();
                c.connect_toggled(move |_| s());
                let (w2, name) = (w.clone(), t.name.clone());
                let pop = gtk::Popover::new();
                let p = pop.downgrade();
                pop.set_child(Some(&swatches(&t.color, move |h| {
                    config::set_marks(|m| m.recolor(&name, h));
                    if let Some(p) = p.upgrade() {
                        p.popdown();
                    }
                    w2.tags_changed();
                })));
                let color = gtk::MenuButton::builder()
                    .child(&pane::dot(&t.name))
                    .popover(&pop)
                    .tooltip_text("Colour")
                    .valign(gtk::Align::Center)
                    .build();
                color.add_css_class("flat");
                let l = gtk::Label::builder()
                    .label(&t.name)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(pango::EllipsizeMode::End)
                    .build();
                let count = words(&if n == 1 {
                    "1 file".into()
                } else {
                    format!("{n} files")
                });
                count.add_css_class("small");
                let ren = icons::button("pencil", "Rename");
                let (w3, name) = (w.clone(), t.name.clone());
                ren.connect_clicked(move |_| rename(&w3, &name));
                r.append(&c);
                r.append(&color);
                r.append(&l);
                r.append(&count);
                r.append(&ren);
                list.append(
                    &gtk::ListBoxRow::builder()
                        .child(&r)
                        .activatable(false)
                        .build(),
                );
                checks.borrow_mut().push((c, t.name));
            }
            show();
        }
    });
    fill();
    // Changes made anywhere show up here while the list is open.
    let hook = win.on_tags(fill);
    let w = win.clone();
    f.dlg.connect_closed(move |_| w.drop_tags_hook(hook));
    let c = checks.clone();
    let b = busy;
    all.connect_toggled(move |a| {
        if !b.get() {
            // Read once, because each tick below updates this box as well.
            let on = a.is_active();
            let v: Vec<_> = c.borrow().iter().map(|(c, _)| c.clone()).collect();
            v.iter().for_each(|c| c.set_active(on));
        }
    });
    let w = win.clone();
    del.connect_clicked(move |_| {
        delete(
            &w,
            checks
                .borrow()
                .iter()
                .filter(|(c, _)| c.is_active())
                .map(|(_, n)| n.clone())
                .collect(),
        )
    });
    let w = win.clone();
    new_.connect_clicked(move |_| new(&w, vec![]));
    f.dlg.present(Some(&win.win));
}
