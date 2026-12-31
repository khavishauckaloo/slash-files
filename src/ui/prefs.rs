//! Preferences.

use super::dialogs::{filling, form, note};
use super::icons;
use super::window::Window;
use crate::config::{self, CustomAction, Settings};
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

fn row(list: &gtk::ListBox, title: &str, sub: &str, end: &impl IsA<gtk::Widget>) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let t = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    t.append(&gtk::Label::builder().label(title).xalign(0.0).build());
    if !sub.is_empty() {
        let s = note(sub);
        s.add_css_class("small");
        t.append(&s);
    }
    b.append(&t);
    end.set_valign(gtk::Align::Center);
    b.append(end);
    list.append(
        &gtk::ListBoxRow::builder()
            .child(&b)
            .activatable(false)
            .build(),
    );
}

fn group(body: &gtk::Box, title: &str) -> gtk::ListBox {
    let l = gtk::Label::builder().label(title).xalign(0.0).build();
    l.add_css_class("strong");
    body.append(&l);
    let b = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    b.add_css_class("boxed");
    body.append(&b);
    b
}

type Field = fn(&mut Settings) -> &mut bool;

pub fn open(win: &Rc<Window>) {
    let f = form("Preferences", "", 560);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let toggle = |l: &gtk::ListBox, title: &str, sub: &str, field: Field| {
        let mut now = config::get(Clone::clone);
        let s = gtk::Switch::builder().active(*field(&mut now)).build();
        let w = win.clone();
        s.connect_active_notify(move |s| {
            config::set(|c| *field(c) = s.is_active());
            w.settings_changed();
        });
        row(l, title, sub, &s);
    };
    let g = group(&col, "Files");
    toggle(&g, "Open with one click", "", |s| &mut s.single_click);
    toggle(&g, "Folders before files", "", |s| &mut s.folders_first);
    toggle(&g, "Show hidden files", "", |s| &mut s.hidden);
    toggle(
        &g,
        "Thumbnails",
        "Pictures, videos, PDFs and album covers",
        |s| &mut s.thumbnails,
    );
    toggle(&g, "Git marks", "Changed files and the branch name", |s| {
        &mut s.git
    });
    toggle(&g, "Ask before moving to trash", "", |s| {
        &mut s.confirm_trash
    });
    let g = group(&col, "Trash");
    const AGES: [(u32, &str); 5] = [
        (0, "Never"),
        (1, "After 1 day"),
        (7, "After 1 week"),
        (30, "After 1 month"),
        (90, "After 3 months"),
    ];
    let ages = gtk::DropDown::from_strings(&AGES.map(|a| a.1));
    let now = config::get(|s| s.trash_days);
    ages.set_selected(AGES.iter().position(|a| a.0 == now).unwrap_or(0) as u32);
    let w = win.clone();
    ages.connect_selected_notify(move |d| {
        let (days, name) = AGES[d.selected() as usize];
        if config::get(|s| s.trash_days) == days {
            return;
        }
        if days == 0 {
            config::set(|s| s.trash_days = 0);
            return;
        }
        let (w, d) = (w.clone(), d.clone());
        glib::spawn_future_local(async move {
            let q = format!(
                "Everything in the trash is deleted for good {}, starting now.",
                name.to_lowercase()
            );
            if super::dialogs::confirm(&w, "Empty the trash by itself?", &q, "Turn on", true).await
            {
                config::set(|s| s.trash_days = days);
                w.tidy_trash();
            } else {
                let old = config::get(|s| s.trash_days);
                d.set_selected(AGES.iter().position(|a| a.0 == old).unwrap_or(0) as u32);
            }
        });
    });
    row(
        &g,
        "Delete old trash by itself",
        "Checked while the app is open",
        &ages,
    );
    let g = group(&col, "Notifications");
    toggle(
        &g,
        "Desktop notifications",
        "Moving, trashing, copying, drives and anything that fails",
        |s| &mut s.notify,
    );
    let g = group(&col, "Show in the sidebar");
    let mut places = vec![];
    for (key, name) in config::PLACES {
        let s = gtk::Switch::builder()
            .active(config::get(|s| !s.hide.contains(*key)))
            .build();
        let w = win.clone();
        s.connect_active_notify(move |s| {
            config::set(|c| {
                if s.is_active() {
                    c.hide.remove(*key);
                } else {
                    c.hide.insert(key.to_string());
                }
            });
            w.sidebar_changed();
        });
        row(&g, name, "", &s);
        places.push(s);
    }
    let every = gtk::Button::builder()
        .label("Show every place")
        .halign(gtk::Align::Start)
        .build();
    every.add_css_class("chip");
    every.connect_clicked(move |_| places.iter().for_each(|s| s.set_active(true)));
    col.append(&every);
    let g = group(&col, "Starting up");
    toggle(&g, "Open the last tabs again", "", |s| &mut s.restore_tabs);
    let app = gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().is_some_and(|i| i.starts_with(crate::APP_ID)));
    let is = crate::defaults::is_default();
    let b = gtk::Button::with_label(if is { "This app" } else { "Make default" });
    b.add_css_class("chip");
    b.set_sensitive(!is && app.is_some());
    let w = win.clone();
    b.connect_clicked(move |b| {
        let Some(a) = &app else { return };
        match crate::defaults::make_default(a) {
            Ok(()) => {
                b.set_label("This app");
                if let Some(app) = w.win.application().and_downcast::<adw::Application>() {
                    crate::filemanager1::sync(&app);
                }
                b.set_sensitive(false);
            }
            Err(e) => w.fail(e.message()),
        }
    });
    row(
        &g,
        "Default file manager",
        "Folders, archives, ISO images and Show in folder open here",
        &b,
    );

    let g = group(&col, "Your own actions");
    let fill: Rc<dyn Fn()> = {
        let (g, w) = (g.clone(), win.clone());
        Rc::new(move || {
            g.remove_all();
            let list = config::get(|s| s.actions.clone());
            if list.is_empty() {
                let l = note("Commands added here appear in the right-click menu.");
                g.append(
                    &gtk::ListBoxRow::builder()
                        .child(&l)
                        .activatable(false)
                        .build(),
                );
            }
            for a in &list {
                let x = icons::button("trash-2", "Remove");
                let (gone, w2) = (a.clone(), w.clone());
                x.connect_clicked(move |b| {
                    config::set(|s| s.actions.retain(|x| *x != gone));
                    if let Some(r) = b.ancestor(gtk::ListBoxRow::static_type()) {
                        r.set_visible(false);
                    }
                    w2.settings_changed();
                });
                row(&g, &a.name, &a.command, &x);
            }
        })
    };
    fill();
    let add = gtk::Button::builder()
        .label("Add an action")
        .halign(gtk::Align::Start)
        .build();
    add.add_css_class("chip");
    let (w, fl) = (win.clone(), fill);
    add.connect_clicked(move |_| edit(&w, fl.clone()));
    col.append(&add);

    let g = group(&col, "Reset");
    let all = gtk::Button::with_label("Reset all settings…");
    all.add_css_class("chip");
    all.add_css_class("warn");
    let (w, d) = (win.clone(), f.dlg.downgrade());
    all.connect_clicked(move |_| {
        // The switches above would no longer be true afterwards.
        if let Some(d) = d.upgrade() {
            d.close();
        }
        w.run("reset-settings");
    });
    row(
        &g,
        "Start again",
        "Keeps files, tags, stars, bookmarks and your actions",
        &all,
    );

    let s = filling(&col);
    f.tall(620);
    f.body.append(&s);
    f.dlg.present(Some(&win.win));
}

fn edit(win: &Rc<Window>, done: Rc<dyn Fn()>) {
    let f = form("New action", "Add", 480);
    let name = gtk::Entry::builder()
        .placeholder_text("Name, such as Resize to 50%")
        .build();
    let cmd = gtk::Entry::builder()
        .placeholder_text("Command, such as mogrify -resize 50% {files}")
        .activates_default(true)
        .build();
    f.body.append(&name);
    f.body.append(&cmd);
    let n = note("{files} is everything selected, {file} runs once for each, {dir} is the open folder. Names are quoted for you.");
    n.add_css_class("small");
    f.body.append(&n);
    f.dlg.set_default_widget(Some(&f.ok));
    f.ok.set_sensitive(false);
    for e in [&name, &cmd] {
        let (a, b, ok) = (name.clone(), cmd.clone(), f.ok.clone());
        e.connect_changed(move |_| {
            ok.set_sensitive(!a.text().trim().is_empty() && !b.text().trim().is_empty())
        });
    }
    let (d, n2) = (f.dlg.downgrade(), name.clone());
    f.ok.connect_clicked(move |_| {
        config::set(|s| {
            s.actions.push(CustomAction {
                name: n2.text().trim().into(),
                command: cmd.text().trim().into(),
            })
        });
        done();
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    f.dlg.present(Some(&win.win));
    name.grab_focus();
}
