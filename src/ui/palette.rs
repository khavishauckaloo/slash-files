//! Ctrl+K: run any command or jump to any place by typing part of its name.

use super::commands::COMMANDS;
use super::icons;
use super::window::Window;
use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
enum Entry {
    Command(usize),
    Place(gio::File, String),
}

pub fn keycap(key: &str) -> gtk::Label {
    let text = gtk::accelerator_parse(key)
        .map(|(k, m)| gtk::accelerator_get_label(k, m).to_string())
        .unwrap_or_default();
    let l = gtk::Label::new(Some(&text));
    l.add_css_class("keycap");
    l.set_valign(gtk::Align::Center);
    l
}

pub fn open(win: &Rc<Window>) {
    let entry = gtk::Entry::builder()
        .placeholder_text("Type a command or a place")
        .primary_icon_paintable(&icons::paintable("search"))
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Browse)
        .build();
    let none = gtk::Label::builder()
        .label("Nothing matches")
        .margin_top(28)
        .visible(false)
        .build();
    none.add_css_class("mut");
    // The list's own placeholder does not come back once the list has had rows.
    let hold = gtk::Box::new(gtk::Orientation::Vertical, 0);
    hold.append(&none);
    hold.append(&list);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&hold)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.add_css_class("palette");
    b.append(&entry);
    b.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    b.append(&scroll);
    let dlg = adw::Dialog::builder()
        .child(&b)
        .content_width(600)
        .content_height(460)
        .build();
    dlg.add_css_class("xorez");

    let mut all: Vec<Entry> = (0..COMMANDS.len())
        .filter(|i| COMMANDS[*i].action != "palette")
        .map(Entry::Command)
        .collect();
    let mut places: Vec<gio::File> = crate::config::bookmarks()
        .iter()
        .map(|(u, _)| gio::File::for_uri(u))
        .collect();
    for p in win.visited() {
        if !places.iter().any(|q| q.equal(&p)) {
            places.push(p);
        }
    }
    all.extend(places.into_iter().map(|f| {
        let n = super::clipboard::name_or_uri(&f);
        Entry::Place(f, n)
    }));
    let names: Vec<String> = COMMANDS.iter().map(|c| win.label_for(c)).collect();
    let states: Vec<Option<bool>> = COMMANDS
        .iter()
        .map(|c| {
            super::commands::TOGGLES
                .contains(&c.action)
                .then(|| win.is_on(c.action))
        })
        .collect();
    let shown: Rc<RefCell<Vec<Entry>>> = Rc::default();
    let fill = {
        let (list, none, shown) = (list.clone(), none.clone(), shown.clone());
        move |q: &str| {
            list.remove_all();
            let words: Vec<String> = q
                .to_lowercase()
                .split_whitespace()
                .map(String::from)
                .collect();
            let hit = |t: &str| {
                let t = t.to_lowercase();
                words.iter().all(|w| t.contains(w.as_str()))
            };
            let v: Vec<Entry> = all
                .iter()
                .filter(|e| match e {
                    Entry::Command(i) => {
                        hit(&format!("{} {}", COMMANDS[*i].label, COMMANDS[*i].group))
                    }
                    Entry::Place(_, n) => hit(n),
                })
                .take(60)
                .cloned()
                .collect();
            none.set_visible(v.is_empty());
            list.set_visible(!v.is_empty());
            for e in &v {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let (icon, text) = match e {
                    Entry::Command(i) => (COMMANDS[*i].icon, names[*i].as_str()),
                    Entry::Place(_, n) => ("folder", n.as_str()),
                };
                r.append(&icons::image(icon));
                r.append(
                    &gtk::Label::builder()
                        .label(text)
                        .xalign(0.0)
                        .hexpand(true)
                        .ellipsize(pango::EllipsizeMode::Start)
                        .build(),
                );
                if let Entry::Command(i) = e {
                    if let Some(on) = states[*i] {
                        let l = gtk::Label::new(Some(if on { "On" } else { "Off" }));
                        l.add_css_class(if on { "state-on" } else { "state-off" });
                        l.set_valign(gtk::Align::Center);
                        r.append(&l);
                    }
                    if let Some(k) = COMMANDS[*i].keys.first() {
                        r.append(&keycap(k));
                    }
                }
                list.append(&r);
            }
            list.select_row(list.row_at_index(0).as_ref());
            shown.replace(v);
        }
    };
    fill("");
    entry.connect_changed(move |e| fill(&e.text()));

    let run = {
        let (dlg, win) = (dlg.downgrade(), Rc::downgrade(win));
        move |i: i32| {
            let Some(e) = shown.borrow().get(i as usize).cloned() else {
                return;
            };
            if let Some(d) = dlg.upgrade() {
                d.close();
            }
            let win = win.clone();
            // After the dialog has let go of the focus.
            glib::idle_add_local_once(move || {
                let Some(w) = win.upgrade() else { return };
                match e {
                    Entry::Command(i) => w.run(COMMANDS[i].action),
                    Entry::Place(f, _) => w.pane().go(f),
                }
            });
        }
    };
    let (r2, l2) = (run.clone(), list.clone());
    entry.connect_activate(move |_| {
        if let Some(r) = l2.selected_row() {
            r2(r.index());
        }
    });
    list.connect_row_activated(move |_, r| run(r.index()));
    let kc = gtk::EventControllerKey::new();
    kc.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (l2, s2) = (list.clone(), scroll.clone());
    kc.connect_key_pressed(move |_, k, _, _| {
        let by = match k {
            gdk::Key::Down => 1,
            gdk::Key::Up => -1,
            _ => return glib::Propagation::Proceed,
        };
        let now = l2.selected_row().map_or(0, |r| r.index());
        if let Some(r) = l2.row_at_index((now + by).max(0)) {
            l2.select_row(Some(&r));
            if let Some(b) = r.compute_bounds(&l2) {
                s2.vadjustment()
                    .clamp_page(b.y() as f64 - 8.0, (b.y() + b.height()) as f64 + 8.0);
            }
        }
        glib::Propagation::Stop
    });
    entry.add_controller(kc);
    dlg.present(Some(&win.win));
    entry.grab_focus();
}
