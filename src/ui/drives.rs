//! Drive details, naming and formatting.

use super::dialogs::{form, note, scrolled, words};
use super::icons::{self, FileIcon, Look};
use super::preview::{fact, facts_grid};
use super::window::Window;
use crate::drives::{self, Block, Snapshot, Target};
use crate::kinds::Kind;
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// Which drive is meant.
#[derive(Clone)]
pub enum Which {
    Device(PathBuf),
    Folder(gio::File),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Then {
    Show,
    Rename,
    Format,
}

struct Found {
    snap: Snapshot,
    block: String,
}

fn find(w: &Which) -> Result<Found, String> {
    let snap = drives::snapshot()?;
    let b = match w {
        Which::Device(d) => snap.by_device(d),
        Which::Folder(f) => f
            .path()
            .and_then(|p| snap.by_folder(&p.canonicalize().unwrap_or(p))),
    };
    let block = b
        .map(|b| b.path.clone())
        .ok_or("Nothing more is known about this place")?;
    Ok(Found { snap, block })
}

fn title(b: &Block, s: &Snapshot) -> String {
    if b.mounts.iter().any(|m| m == std::path::Path::new("/")) {
        return "Computer".into();
    }
    let d = s
        .drive_of(b)
        .map(|d| d.name.clone())
        .filter(|n| !n.is_empty());
    Some(b.label.clone())
        .filter(|l| !l.is_empty())
        .or(d)
        .unwrap_or_else(|| format!("{} volume", glib::format_size(b.size)))
}

fn kind_name(k: &str) -> String {
    match k {
        "" => "Empty".into(),
        "crypto_LUKS" => "Encrypted".into(),
        "LVM2_member" => "Part of an LVM volume".into(),
        "linux_raid_member" => "Part of a RAID".into(),
        "swap" => "Swap".into(),
        k => drives::KINDS
            .iter()
            .find(|x| x.id == k)
            .map_or(k.into(), |x| x.name.into()),
    }
}

pub fn open(win: &Rc<Window>, which: Which, then: Then) {
    if let Which::Folder(f) = &which {
        if !f.is_native() {
            remote(win, f.clone());
            return;
        }
    }
    let win = win.clone();
    glib::spawn_future_local(async move {
        let w = which.clone();
        let r = gio::spawn_blocking(move || find(&w))
            .await
            .unwrap_or(Err("Drive details could not be read".into()));
        match r {
            Err(e) => win.fail(&e),
            Ok(f) => match then {
                Then::Show => details(&win, f),
                Then::Rename => rename(&win, f),
                Then::Format => match allowed(&f) {
                    Ok(_) => format(&win, f),
                    Err(_) => details(&win, f),
                },
            },
        }
    });
}

/// Formatting one volume, or failing that the whole drive.
fn allowed(f: &Found) -> Result<Target, String> {
    drives::may_erase(&f.snap, &f.block, false)
        .or_else(|_| drives::may_erase(&f.snap, &f.block, true))
}

fn details(win: &Rc<Window>, f: Found) {
    let s = &f.snap;
    let Some(b) = s.block(&f.block) else { return };
    let whole = s.whole(b);
    let dlg = form(&title(b, s), "", 520);
    let g = facts_grid();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    let i = icons::image(if s.drive_of(b).is_some_and(|d| d.removable) {
        "usb"
    } else {
        "hard-drive"
    });
    i.set_pixel_size(52);
    i.set_valign(gtk::Align::Start);
    i.add_css_class("mut");
    row.append(&i);
    row.append(&g);
    if let Some(d) = s.drive_of(b) {
        fact(
            &g,
            "Drive",
            if d.name.is_empty() {
                "Unnamed"
            } else {
                &d.name
            },
        );
        fact(&g, "Connection", drives::bus_name(d));
        if !d.serial.is_empty() {
            fact(&g, "Serial", &d.serial);
        }
    }
    fact(&g, "Drive size", &glib::format_size(whole.size));
    fact(
        &g,
        "File system",
        &if b.kind.is_empty() && !b.mounts.is_empty() {
            "Unknown".into()
        } else {
            kind_name(&b.kind)
        },
    );
    fact(&g, "Device", &b.device.display().to_string());
    if !b.uuid.is_empty() {
        fact(&g, "UUID", &b.uuid);
    }
    if let Some(m) = b.mounts.first() {
        fact(&g, "Opened at", &m.display().to_string());
        used(&g, gio::File::for_path(m));
    } else {
        fact(&g, "Opened at", "Not open");
    }
    dlg.body.append(&scrolled(&row, 440, 420));

    let parts = s.partitions(whole);
    if parts.len() > 1 {
        let l = gtk::Label::builder()
            .label("On this drive")
            .xalign(0.0)
            .build();
        l.add_css_class("strong");
        dlg.body.append(&l);
        dlg.body.append(&part_list(&parts));
    }

    let bt = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let may = allowed(&f);
    if let Err(why) = &may {
        dlg.body.append(&note(why));
    }
    let f = Rc::new(f);
    if can_rename(&f) {
        let r = pill("Rename", "");
        let (w, d, f) = (win.clone(), dlg.dlg.downgrade(), f.clone());
        r.connect_clicked(move |_| {
            if let Some(d) = d.upgrade() {
                d.close();
            }
            rename(
                &w,
                Found {
                    snap: f.snap.clone(),
                    block: f.block.clone(),
                },
            );
        });
        bt.append(&r);
    }
    if may.is_ok() {
        let r = pill("Format…", "danger");
        let (w, d) = (win.clone(), dlg.dlg.downgrade());
        r.connect_clicked(move |_| {
            if let Some(d) = d.upgrade() {
                d.close();
            }
            format(
                &w,
                Found {
                    snap: f.snap.clone(),
                    block: f.block.clone(),
                },
            );
        });
        bt.append(&r);
    }
    if bt.first_child().is_some() {
        dlg.body.append(&bt);
    }
    dlg.dlg.present(Some(&win.win));
}

fn pill(text: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.add_css_class("pill");
    if !class.is_empty() {
        b.add_css_class(class);
    }
    b
}

fn part_list(parts: &[&Block]) -> gtk::ListBox {
    let l = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    l.add_css_class("boxed");
    for p in parts {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let n = if p.label.is_empty() {
            p.device.display().to_string()
        } else {
            p.label.clone()
        };
        r.append(
            &gtk::Label::builder()
                .label(n)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::Middle)
                .build(),
        );
        r.append(&words(&kind_name(&p.kind)));
        r.append(&words(&glib::format_size(p.size)));
        l.append(&r);
    }
    l
}

fn used(g: &gtk::Box, f: gio::File) {
    let v = fact(g, "Used", "Counting");
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || space(&f)).await.ok().flatten();
        v.set_text(&r.unwrap_or_else(|| "Unknown".into()));
    });
}

fn space(f: &gio::File) -> Option<String> {
    let i = f
        .query_filesystem_info("filesystem::free,filesystem::size", gio::Cancellable::NONE)
        .ok()?;
    let (free, size) = (
        i.attribute_uint64("filesystem::free"),
        i.attribute_uint64("filesystem::size"),
    );
    (size > 0).then(|| {
        format!(
            "{} of {}, {} free",
            glib::format_size(size.saturating_sub(free)),
            glib::format_size(size),
            glib::format_size(free)
        )
    })
}

/// Phones and servers share files, not the drive underneath.
fn remote(win: &Rc<Window>, f: gio::File) {
    let phone = matches!(f.uri_scheme().as_deref(), Some("mtp" | "gphoto2" | "afc"));
    let mut top = f;
    while let Some(p) = top.parent() {
        top = p;
    }
    let dlg = form(&crate::ops::display_name(&top), "", 480);
    let g = facts_grid();
    fact(&g, "Kind", if phone { "Phone or camera" } else { "Server" });
    fact(&g, "Address", &top.uri());
    dlg.body.append(&scrolled(&g, 410, 420));
    dlg.body.append(&note(if phone {
        "It can only be formatted on the device itself."
    } else {
        "It can only be formatted on the server itself."
    }));
    dlg.dlg.present(Some(&win.win));
    glib::spawn_future_local(async move {
        let v = gio::spawn_blocking(move || {
            if let Some(s) = space(&top) {
                return vec![("Used".to_string(), s)];
            }
            // Phones answer for each storage, not for the phone as a whole.
            let Ok(e) = top.enumerate_children(
                "standard::name,standard::display-name",
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            ) else {
                return vec![];
            };
            e.flatten()
                .take(4)
                .filter_map(|i| {
                    Some((
                        i.attribute_as_string("standard::display-name")?.to_string(),
                        space(&top.child(i.name()))?,
                    ))
                })
                .collect()
        })
        .await
        .unwrap_or_default();
        for (k, s) in v {
            fact(&g, &k, &s);
        }
    });
}

fn can_rename(f: &Found) -> bool {
    let Some(b) = f.snap.block(&f.block) else {
        return false;
    };
    let usb = f
        .snap
        .drive_of(b)
        .is_some_and(|d| d.removable || d.bus == "usb" || d.bus == "sdio");
    usb && b.filesystem && !b.read_only && drives::KINDS.iter().any(|k| k.id == b.kind)
}

fn rename(win: &Rc<Window>, f: Found) {
    let Some(b) = f.snap.block(&f.block).filter(|_| can_rename(&f)).cloned() else {
        win.fail("This drive cannot be renamed here");
        return;
    };
    let kind = b.kind.clone();
    let w = win.clone();
    super::dialogs::ask_name(
        win,
        "Rename drive",
        "Rename",
        &b.label,
        move |n| drives::label_problem(&kind, n),
        move |n| {
            b.mounts
                .iter()
                .for_each(|m| w.leave(&gio::File::for_path(m)));
            let (w2, path) = (w.clone(), b.path.clone());
            let name = n.clone();
            w.work(
                &format!("Renaming to {n}"),
                move || drives::rename(&path, &name),
                move |r| match r {
                    Ok(at) => {
                        w2.done(&format!("The drive is now “{n}”"), "Renamed");
                        if let Some(at) = at {
                            w2.pane().go(gio::File::for_path(at));
                        }
                    }
                    Err(e) => w2.fail(&e),
                },
            );
        },
    );
}

fn format(win: &Rc<Window>, f: Found) {
    let one = drives::may_erase(&f.snap, &f.block, false).ok();
    let all = drives::may_erase(&f.snap, &f.block, true).ok();
    let Some(first) = one.clone().or(all.clone()) else {
        return;
    };
    let Some(b) = f.snap.block(&f.block) else {
        return;
    };
    let whole = f.snap.whole(b);
    let dlg = form("Format drive", "", 540);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);

    // What it is, so the wrong stick is easy to spot.
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    head.add_css_class("boxed");
    let i = gtk::Image::builder()
        .pixel_size(44)
        .margin_start(12)
        .margin_top(10)
        .margin_bottom(10)
        .build();
    i.set_paintable(Some(&FileIcon::new(
        Look {
            kind: Kind::Disk,
            ..Default::default()
        },
        44,
    )));
    let t = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .valign(gtk::Align::Center)
        .build();
    let n = gtk::Label::builder()
        .label(title(b, &f.snap))
        .xalign(0.0)
        .build();
    n.add_css_class("strong");
    t.append(&n);
    t.append(&note(&format!(
        "{}, {} drive, {}",
        first.drive.name,
        glib::format_size(whole.size),
        b.device.display()
    )));
    let now = note("");
    now.set_visible(false);
    t.append(&now);
    head.append(&i);
    head.append(&t);
    body.append(&head);
    if let Some(m) = b.mounts.first() {
        let m = gio::File::for_path(m);
        let now = now.clone();
        glib::spawn_future_local(async move {
            if let Ok(Some(s)) = gio::spawn_blocking(move || space(&m)).await {
                now.set_text(&format!("Has {s}"));
                now.set_visible(true);
            }
        });
    }

    let picked = Rc::new(Cell::new(usize::MAX));
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed");
    let mut group: Option<gtk::CheckButton> = None;
    let mut radios = vec![];
    for k in drives::KINDS {
        let r = gtk::CheckButton::new();
        r.set_group(group.as_ref());
        r.set_sensitive(false);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let name = gtk::Label::builder()
            .label(k.name)
            .xalign(0.0)
            .width_chars(6)
            .build();
        name.add_css_class("strong");
        let about = note(k.about);
        about.add_css_class("small");
        row.append(&name);
        row.append(&about);
        r.set_child(Some(&row));
        list.append(
            &gtk::ListBoxRow::builder()
                .child(&r)
                .activatable(false)
                .build(),
        );
        group.get_or_insert(r.clone());
        radios.push((r, about));
    }
    body.append(&list);

    let label = gtk::Entry::builder()
        .placeholder_text("New name")
        .text(if b.label.is_empty() { "USB" } else { &b.label })
        .build();
    let cap = words("New name");
    cap.add_css_class("small");
    body.append(&cap);
    body.append(&label);
    let err = note("");
    err.add_css_class("bad");
    err.add_css_class("small");
    err.set_visible(false);
    body.append(&err);

    let parts = f.snap.partitions(whole);
    let entire = gtk::CheckButton::with_label(&if parts.len() > 1 {
        let others: Vec<String> = parts
            .iter()
            .filter(|p| p.path != b.path)
            .map(|p| {
                if p.label.is_empty() {
                    p.device.display().to_string()
                } else {
                    format!("“{}”", p.label)
                }
            })
            .collect();
        format!("Erase the whole drive, including {}", others.join(", "))
    } else {
        "Erase the whole drive and start fresh".into()
    });
    entire.set_active(one.is_none());
    entire.set_sensitive(one.is_some() && all.is_some());
    entire.set_visible(whole.path != b.path || one.is_none());
    let slow = gtk::CheckButton::with_label("Overwrite the old files too (slow)");
    body.append(&entire);
    body.append(&slow);

    let ask = note("");
    let typed = gtk::Entry::new();
    body.append(&ask);
    body.append(&typed);
    let go = pill("Erase and format", "danger");
    go.set_halign(gtk::Align::End);
    go.set_sensitive(false);
    body.append(&go);

    let target: Rc<dyn Fn() -> Option<Target>> = {
        let e = entire.clone();
        Rc::new(move || {
            if e.is_active() {
                all.clone()
            } else {
                one.clone()
            }
        })
    };
    let check: Rc<dyn Fn()> = Rc::new({
        let (label, err, typed, go, ask, picked, target) = (
            label.clone(),
            err.clone(),
            typed.clone(),
            go.clone(),
            ask.clone(),
            picked.clone(),
            target.clone(),
        );
        move || {
            let Some(t) = target() else { return };
            ask.set_text(&format!(
                "Everything on it will be gone. Type “{}” to go on.",
                t.name
            ));
            let kind = drives::KINDS.get(picked.get());
            let p = kind.and_then(|k| drives::label_problem(k.id, label.text().trim()));
            err.set_text(p.as_deref().unwrap_or(""));
            err.set_visible(p.is_some());
            go.set_sensitive(
                kind.is_some()
                    && p.is_none()
                    && typed.text().trim().to_lowercase() == t.name.to_lowercase(),
            );
        }
    });
    for (n, (r, _)) in radios.iter().enumerate() {
        let (p, c) = (picked.clone(), check.clone());
        r.connect_toggled(move |r| {
            if r.is_active() {
                p.set(n);
                c();
            }
        });
    }
    for e in [&label, &typed] {
        let c = check.clone();
        e.connect_changed(move |_| c());
    }
    let (c, ty) = (check.clone(), typed.clone());
    entire.connect_toggled(move |_| {
        ty.set_text(""); // agreeing to one is not agreeing to the other
        c();
    });
    check();
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(|| {
            drives::KINDS
                .iter()
                .map(|k| drives::can_format(k.id))
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut chosen = false;
        for ((b, about), r) in radios.iter().zip(r) {
            match r {
                Ok(()) => {
                    b.set_sensitive(true);
                    if !chosen {
                        b.set_active(true);
                        chosen = true;
                    }
                }
                Err(e) => about.set_text(&e),
            }
        }
    });

    let mounts: Vec<PathBuf> = f
        .snap
        .partitions(whole)
        .iter()
        .chain([&whole])
        .flat_map(|b| b.mounts.clone())
        .collect();
    let (w, d) = (win.clone(), dlg.dlg.downgrade());
    go.connect_clicked(move |_| {
        let (Some(t), Some(k)) = (target(), drives::KINDS.get(picked.get())) else {
            return;
        };
        if let Some(d) = d.upgrade() {
            d.close();
        }
        mounts.iter().for_each(|m| w.leave(&gio::File::for_path(m)));
        let (name, over, w2) = (label.text().trim().to_string(), slow.is_active(), w.clone());
        let shown = t.name.clone();
        w.work(
            &format!("Formatting {shown}. Keep it plugged in"),
            move || drives::format(&t, k.id, &name, over).map(|v| drives::mount(&v)),
            move |r| match r {
                Ok(m) => {
                    w2.done("The drive is ready", &format!("{shown} was formatted"));
                    if let Ok(at) = m {
                        w2.pane().go(gio::File::for_path(at));
                    }
                }
                Err(e) => {
                    w2.fail(&format!("{shown} was not formatted: {e}"));
                    super::dialogs::errors(
                        &w2,
                        "The drive was not formatted",
                        &[(shown.clone(), e)],
                    )
                }
            },
        );
    });
    dlg.body.append(&scrolled(&body, 460, 680));
    dlg.dlg.present(Some(&win.win));
}
