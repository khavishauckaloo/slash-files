//! Small questions and forms.

use super::icons::{self, FileIcon};
use super::item::{self, Data, Item};
use super::window::Window;
use crate::archive::FORMATS;
use crate::ops::{self, Action, Answer, Conflict};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::Cell;
use std::rc::Rc;

/// A plain dialog: a title, a body and a row of buttons.
pub struct Form {
    pub dlg: adw::Dialog,
    pub body: gtk::Box,
    pub ok: gtk::Button,
}

pub fn form(title: &str, ok: &str, width: i32) -> Form {
    let head = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .hexpand(true)
        .wrap(title.chars().count() > 24)
        .build();
    head.add_css_class("h1");
    let x = icons::button("x", "Close");
    x.set_valign(gtk::Align::Start);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.append(&head);
    top.append(&x);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    // Text that wraps asks for too much height unless its width is known.
    body.set_width_request(width.min(440) - 42);
    let ok = gtk::Button::builder()
        .label(ok)
        .halign(gtk::Align::End)
        .visible(!ok.is_empty())
        .build();
    ok.add_css_class("pill");
    ok.add_css_class("go");
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(20)
        .margin_bottom(20)
        .margin_start(22)
        .margin_end(20)
        .build();
    b.append(&top);
    b.append(&body);
    b.append(&ok);
    let dlg = adw::Dialog::builder()
        .child(&b)
        .content_width(width)
        .title(title)
        .build();
    dlg.add_css_class("xorez");
    let d = dlg.downgrade();
    x.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    Form { dlg, body, ok }
}

impl Form {
    /// A fixed height with the list inside taking the room, which still fits small windows.
    pub fn tall(&self, height: i32) {
        self.dlg.set_content_height(height);
        self.body.set_vexpand(true);
    }
}

/// For content of unknown height. A label that wraps asks for the height it would
/// need at its narrowest, which left a big gap, so the width is fixed here. The
/// margin keeps the scrollbar off the text.
pub fn scrolled(w: &impl IsA<gtk::Widget>, width: i32, max: i32) -> gtk::ScrolledWindow {
    w.set_width_request(width);
    w.set_margin_end(16);
    w.set_margin_bottom(4);
    gtk::ScrolledWindow::builder()
        .child(w)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(max)
        .build()
}

/// The same for lists that take the room there is.
pub fn filling(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    w.set_margin_end(16);
    w.set_margin_bottom(4);
    w.set_valign(gtk::Align::Start);
    gtk::ScrolledWindow::builder()
        .child(w)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build()
}

pub fn note(text: &str) -> gtk::Label {
    let l = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build();
    l.add_css_class("mut");
    l
}

/// A few words beside a control. These never wrap.
pub fn words(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("mut");
    l
}

pub async fn confirm(win: &Rc<Window>, title: &str, body: &str, yes: &str, danger: bool) -> bool {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.add_css_class("xorez");
    d.add_responses(&[("no", "Cancel"), ("yes", yes)]);
    d.set_response_appearance(
        "yes",
        if danger {
            adw::ResponseAppearance::Destructive
        } else {
            adw::ResponseAppearance::Suggested
        },
    );
    d.set_default_response(Some(if danger { "no" } else { "yes" }));
    d.set_close_response("no");
    d.choose_future(Some(&win.win)).await == "yes"
}

/// Asks for one name. `check` returns what is wrong with it, if anything.
pub fn ask_name(
    win: &Rc<Window>,
    title: &str,
    ok: &str,
    start: &str,
    check: impl Fn(&str) -> Option<String> + 'static,
    done: impl Fn(String) + 'static,
) {
    let f = form(title, ok, 420);
    let e = gtk::Entry::builder()
        .text(start)
        .activates_default(true)
        .build();
    let err = note("");
    err.add_css_class("bad");
    err.add_css_class("small");
    f.body.append(&e);
    f.body.append(&err);
    f.dlg.set_default_widget(Some(&f.ok));
    let test = {
        let ok = f.ok.clone();
        move |e: &gtk::Entry| {
            let p = check(e.text().trim());
            ok.set_sensitive(p.is_none() && !e.text().trim().is_empty());
            err.set_text(p.as_deref().filter(|_| !e.text().is_empty()).unwrap_or(""));
        }
    };
    test(&e);
    e.connect_changed(test);
    let (d, e2) = (f.dlg.downgrade(), e.clone());
    f.ok.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
        done(e2.text().trim().to_string());
    });
    f.dlg.present(Some(&win.win));
    e.grab_focus();
    let stem = ops::split_name(start).0.chars().count() as i32;
    e.select_region(0, stem);
}

fn name_problem(dir: &gio::File, n: &str) -> Option<String> {
    crate::rename::invalid(n)
        .map(String::from)
        .or_else(|| ops::exists(&dir.child(n)).then(|| "Already exists".into()))
}

pub fn new_folder(win: &Rc<Window>) {
    let dir = win.pane().location();
    let start = ops::free_name(&dir, "New folder", true);
    let (d, w) = (dir.clone(), win.clone());
    ask_name(
        win,
        "New folder",
        "Create",
        &ops::display_name(&start),
        move |n| name_problem(&d, n),
        move |n| {
            w.perform(Action::NewFolder(dir.child(n)));
        },
    );
}

pub fn new_file(win: &Rc<Window>) {
    let dir = win.pane().location();
    let f = form("New file", "Create", 420);
    let mut templates = vec![("Empty file".to_string(), None)];
    if let Some(t) =
        glib::user_special_dir(glib::UserDirectory::Templates).filter(|t| *t != glib::home_dir())
    {
        let mut v: Vec<_> = std::fs::read_dir(t)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.path())
            .collect();
        v.sort();
        templates.extend(v.into_iter().map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                Some(p),
            )
        }));
    }
    let names: Vec<&str> = templates.iter().map(|t| t.0.as_str()).collect();
    let drop = gtk::DropDown::from_strings(&names);
    drop.set_visible(templates.len() > 1);
    let e = gtk::Entry::builder()
        .text(ops::display_name(&ops::free_name(
            &dir,
            "Untitled.txt",
            false,
        )))
        .activates_default(true)
        .build();
    let err = note("");
    err.add_css_class("bad");
    f.body.append(&drop);
    f.body.append(&e);
    f.body.append(&err);
    f.dlg.set_default_widget(Some(&f.ok));
    let (ok, d) = (f.ok.clone(), dir.clone());
    e.connect_changed(move |e| {
        let p = name_problem(&d, e.text().trim());
        ok.set_sensitive(p.is_none());
        err.set_text(p.as_deref().unwrap_or(""));
    });
    let templates = Rc::new(templates);
    let (t2, e2, d2) = (templates.clone(), e.clone(), dir.clone());
    drop.connect_selected_notify(move |d| {
        let n = match &t2[d.selected() as usize] {
            (_, None) => "Untitled.txt",
            (n, _) => n,
        };
        e2.set_text(&ops::display_name(&ops::free_name(&d2, n, false)));
    });
    let (dl, w, e2) = (f.dlg.downgrade(), win.clone(), e.clone());
    f.ok.connect_clicked(move |_| {
        if let Some(d) = dl.upgrade() {
            d.close();
        }
        let template = templates[drop.selected() as usize]
            .1
            .as_ref()
            .map(gio::File::for_path);
        w.perform(Action::NewFile {
            file: dir.child(e2.text().trim()),
            template,
        });
    });
    f.dlg.present(Some(&win.win));
    e.grab_focus();
    e.select_region(0, ops::split_name(&e.text()).0.chars().count() as i32);
}

/// Renames in a small box beside the file.
pub fn rename(win: &Rc<Window>, it: &Item) {
    let pane = win.pane();
    let old = it
        .data()
        .file
        .basename()
        .map(|b| b.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_dir = it.data().is_dir;
    let file = it.file();
    let Some(dir) = file.parent() else { return };
    let e = gtk::Entry::builder()
        .text(&old)
        .width_chars((old.chars().count() as i32 + 3).clamp(26, 52))
        .build();
    let err = note("");
    err.add_css_class("bad");
    err.add_css_class("small");
    err.set_visible(false);
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    b.append(&e);
    b.append(&err);
    let p = gtk::Popover::builder()
        .child(&b)
        .position(gtk::PositionType::Bottom)
        .build();
    let (parent, at) = pane.anchor();
    p.set_parent(&parent);
    p.set_pointing_to(Some(&at));
    let old = Rc::new(old);
    let problem = {
        let (old, dir) = (old.clone(), dir.clone());
        Rc::new(move |n: &str| {
            if n == *old {
                None
            } else {
                name_problem(&dir, n)
            }
        })
    };
    let pr = problem.clone();
    e.connect_changed(move |e| {
        let t = pr(&e.text());
        err.set_text(t.as_deref().unwrap_or(""));
        err.set_visible(t.is_some());
    });
    let (w, p2) = (win.clone(), p.downgrade());
    e.connect_activate(move |e| {
        let n = e.text().to_string();
        if problem(&n).is_some() {
            return;
        }
        if let Some(p) = p2.upgrade() {
            p.popdown();
        }
        if n != *old {
            w.perform(Action::Relocate(vec![(file.clone(), dir.child(n))]));
        }
    });
    p.connect_closed(move |p| {
        let (p, pane) = (p.clone(), pane.clone());
        glib::idle_add_local_once(move || {
            p.unparent();
            pane.focus();
        });
    });
    p.popup();
    e.grab_focus();
    let t = e.text().to_string();
    let stem = if is_dir {
        t.as_str()
    } else {
        ops::split_name(&t).0
    };
    e.select_region(0, stem.chars().count() as i32);
}

pub fn compress(win: &Rc<Window>, items: Vec<std::path::PathBuf>) {
    let Some(first) = items.first().cloned() else {
        return;
    };
    let Some(dir) = first.parent().map(|p| p.to_path_buf()) else {
        return;
    };
    let base = if items.len() == 1 { &first } else { &dir };
    let base = base
        .file_name()
        .map_or("Archive".into(), |n| n.to_string_lossy().into_owned());
    let stem = if first.is_dir() || items.len() > 1 {
        base
    } else {
        ops::split_name(&base).0.to_string()
    };
    let f = form("Compress", "Create", 480);
    let name = gtk::Entry::builder()
        .text(&stem)
        .hexpand(true)
        .activates_default(true)
        .build();
    f.body.append(&name);
    let chosen = Rc::new(Cell::new(0usize));
    let grid = gtk::FlowBox::builder()
        .max_children_per_line(3)
        .min_children_per_line(3)
        .column_spacing(6)
        .row_spacing(6)
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .build();
    let pw = gtk::PasswordEntry::builder()
        .placeholder_text("Password (optional)")
        .show_peek_icon(true)
        .activates_default(true)
        .build();
    let hint = note(FORMATS[0].2);
    hint.add_css_class("small");
    let mut group: Option<gtk::ToggleButton> = None;
    for (i, (fmt, ext, why)) in FORMATS.iter().enumerate() {
        let b = gtk::ToggleButton::with_label(ext);
        b.add_css_class("chip");
        b.set_group(group.as_ref());
        b.set_active(i == 0);
        let (c, h, p) = (chosen.clone(), hint.clone(), pw.clone());
        let can = matches!(
            fmt,
            crate::archive::Format::Zip | crate::archive::Format::SevenZ
        );
        b.connect_toggled(move |b| {
            if b.is_active() {
                c.set(i);
                h.set_text(why);
                p.set_sensitive(can);
            }
        });
        grid.insert(&b, -1);
        group.get_or_insert(b);
    }
    f.body.append(&grid);
    f.body.append(&hint);
    f.body.append(&pw);
    let err = note("");
    err.add_css_class("bad");
    f.body.append(&err);
    f.dlg.set_default_widget(Some(&f.ok));
    let (d, w, n2) = (f.dlg.downgrade(), win.clone(), name.clone());
    f.ok.connect_clicked(move |_| {
        let (format, ext, _) = FORMATS[chosen.get()];
        let n = n2.text().trim().trim_end_matches(ext).to_string();
        if let Some(p) = crate::rename::invalid(&n) {
            err.set_text(p);
            return;
        }
        if let Some(d) = d.upgrade() {
            d.close();
        }
        let output = ops::free_name(&gio::File::for_path(&dir), &format!("{n}{ext}"), false)
            .path()
            .unwrap();
        let password = Some(pw.text().to_string()).filter(|p| !p.is_empty() && pw.is_sensitive());
        w.perform(Action::Compress {
            items: items.clone(),
            output,
            format,
            password,
        });
    });
    f.dlg.present(Some(&win.win));
    name.grab_focus();
}

pub fn password(win: &Rc<Window>, name: &str, wrong: bool, done: impl Fn(String) + 'static) {
    let f = form("Password needed", "Extract", 420);
    f.body.append(&note(&format!("“{name}” is protected.")));
    let e = gtk::PasswordEntry::builder()
        .show_peek_icon(true)
        .activates_default(true)
        .build();
    f.body.append(&e);
    if wrong {
        let l = note("That password did not work.");
        l.add_css_class("bad");
        f.body.append(&l);
    }
    f.dlg.set_default_widget(Some(&f.ok));
    let (d, e2) = (f.dlg.downgrade(), e.clone());
    f.ok.connect_clicked(move |_| {
        if e2.text().is_empty() {
            return;
        }
        if let Some(d) = d.upgrade() {
            d.close();
        }
        done(e2.text().into());
    });
    f.dlg.present(Some(&win.win));
    e.grab_focus();
}

pub async fn conflict(win: &Rc<Window>, c: Conflict) -> (Answer, bool) {
    let name = ops::display_name(&c.dest);
    let d = adw::AlertDialog::new(
        Some(if c.merge {
            "This folder is already there"
        } else {
            "This file is already there"
        }),
        Some(&if c.merge {
            format!("“{name}” can be merged. Files inside with the same name will ask again.")
        } else {
            format!("Replacing “{name}” cannot be undone.")
        }),
    );
    d.add_css_class("xorez");
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for (label, f) in [("Existing", &c.dest), ("New", &c.src)] {
        if let Some(x) = Data::query(f) {
            let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            r.add_css_class("boxed");
            let i = gtk::Image::builder()
                .pixel_size(36)
                .margin_start(10)
                .margin_top(8)
                .margin_bottom(8)
                .build();
            let size = if x.is_dir {
                String::new()
            } else {
                glib::format_size(x.size).to_string()
            };
            let when = item::date(x.mtime);
            i.set_paintable(Some(&FileIcon::new(Item::new(x).look(), 36)));
            let v = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .valign(gtk::Align::Center)
                .build();
            let t = gtk::Label::builder().label(label).xalign(0.0).build();
            t.add_css_class("strong");
            v.append(&t);
            v.append(&note(&format!("{when}  {size}")));
            r.append(&i);
            r.append(&v);
            b.append(&r);
        }
    }
    let all = gtk::CheckButton::with_label("Do this for all of them");
    b.append(&all);
    d.set_extra_child(Some(&b));
    d.add_responses(&[
        ("cancel", "Stop"),
        ("skip", "Skip"),
        ("both", "Keep both"),
        ("yes", if c.merge { "Merge" } else { "Replace" }),
    ]);
    d.set_response_appearance(
        "yes",
        if c.merge {
            adw::ResponseAppearance::Suggested
        } else {
            adw::ResponseAppearance::Destructive
        },
    );
    d.set_default_response(Some("both"));
    d.set_close_response("cancel");
    let a = match d.choose_future(Some(&win.win)).await.as_str() {
        "yes" => Answer::Replace,
        "both" => Answer::KeepBoth,
        "skip" => Answer::Skip,
        _ => Answer::Cancel,
    };
    (a, all.is_active())
}

/// What has been in the trash for at least this many days.
pub fn old_trash(days: u32) -> Vec<trash::TrashItem> {
    let now = glib::DateTime::now_local().map_or(0, |d| d.to_unix());
    let all = trash::os_limited::list().unwrap_or_default();
    all.into_iter()
        .filter(|i| crate::config::older_than(i.time_deleted, days, now))
        .collect()
}

pub fn empty_old(win: &Rc<Window>) {
    let f = form("Empty old items", "Delete", 440);
    f.ok.remove_css_class("go");
    f.ok.add_css_class("danger");
    let days = gtk::SpinButton::with_range(1.0, 3650.0, 1.0);
    days.set_value(30.0);
    days.set_numeric(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.append(&words("In the trash for at least"));
    row.append(&days);
    row.append(&words("days"));
    f.body.append(&row);
    let quick = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for (label, n) in [
        ("1 day", 1.0),
        ("1 week", 7.0),
        ("1 month", 30.0),
        ("3 months", 90.0),
    ] {
        let b = gtk::Button::with_label(label);
        b.add_css_class("chip");
        let d = days.clone();
        b.connect_clicked(move |_| d.set_value(n));
        quick.append(&b);
    }
    f.body.append(&quick);
    let what = note("");
    f.body.append(&what);
    let found: Rc<std::cell::RefCell<Vec<trash::TrashItem>>> = Rc::default();
    let count: Rc<dyn Fn()> = Rc::new({
        let (days, found, what, ok) = (days.clone(), found.clone(), what.clone(), f.ok.clone());
        move || {
            let n = days.value() as u32;
            let (days, found, what, ok) = (days.clone(), found.clone(), what.clone(), ok.clone());
            ok.set_sensitive(false);
            glib::spawn_future_local(async move {
                let v = gio::spawn_blocking(move || old_trash(n))
                    .await
                    .unwrap_or_default();
                // The number may have changed while this was counting.
                if days.value() as u32 != n {
                    return;
                }
                what.set_text(&match v.len() {
                    0 => "Nothing is that old.".into(),
                    1 => "1 item will be gone for good.".to_string(),
                    k => format!("{k} items will be gone for good."),
                });
                ok.set_sensitive(!v.is_empty());
                found.replace(v);
            });
        }
    });
    count();
    let c = count.clone();
    days.connect_value_changed(move |_| c());
    let (d, w) = (f.dlg.downgrade(), win.clone());
    f.ok.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
        w.perform(Action::Purge(found.take()));
    });
    // Not on the close button, and Enter here deletes nothing.
    f.dlg.set_focus(Some(&days));
    f.dlg.present(Some(&win.win));
}

pub fn errors(win: &Rc<Window>, title: &str, list: &[(String, String)]) {
    let f = form(title, "", 520);
    let l = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    l.add_css_class("boxed");
    for (n, e) in list.iter().take(200) {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 3);
        b.append(
            &gtk::Label::builder()
                .label(n)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::Middle)
                .build(),
        );
        let e = note(e);
        e.add_css_class("small");
        b.append(&e);
        l.append(&b);
    }
    let s = scrolled(&l, 440, 320);
    f.body.append(&s);
    f.dlg.present(Some(&win.win));
}

pub fn select_pattern(win: &Rc<Window>) {
    let w = win.clone();
    ask_name(
        win,
        "Select by pattern",
        "Select",
        "*.",
        |p| glob(p).is_none().then(|| "Not a valid pattern".into()),
        move |p| {
            let Some(re) = glob(&p) else { return };
            let n = w.pane().select_where(|i| re.is_match(&i.data().name));
            w.toast(&if n == 1 {
                "1 item selected".into()
            } else {
                format!("{n} items selected")
            });
        },
    );
}

/// `*.jpg`, `IMG_??.*`, several separated by spaces or commas.
fn glob(p: &str) -> Option<regex::Regex> {
    let v: Vec<String> = p
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.chars()
                .map(|c| match c {
                    '*' => ".*".into(),
                    '?' => ".".into(),
                    c => regex::escape(&c.to_string()),
                })
                .collect()
        })
        .collect();
    if v.is_empty() {
        return None;
    }
    regex::RegexBuilder::new(&format!("^(?:{})$", v.join("|")))
        .case_insensitive(true)
        .build()
        .ok()
}

pub fn connect(win: &Rc<Window>) {
    let f = form("Connect to a server", "Connect", 480);
    let e = gtk::Entry::builder()
        .placeholder_text("sftp://name@server/folder")
        .activates_default(true)
        .build();
    f.body.append(&e);
    let g = gtk::Grid::builder()
        .column_spacing(16)
        .row_spacing(6)
        .build();
    g.add_css_class("small");
    for (i, (k, v)) in [
        ("SSH", "sftp://"),
        ("Windows share", "smb://"),
        ("FTP", "ftp://"),
        ("WebDAV", "davs://"),
        ("NFS", "nfs://"),
    ]
    .iter()
    .enumerate()
    {
        g.attach(&words(k), 0, i as i32, 1, 1);
        let b = gtk::Button::builder()
            .label(*v)
            .halign(gtk::Align::Start)
            .build();
        b.add_css_class("chip");
        let e = e.clone();
        b.connect_clicked(move |_| {
            e.set_text(v);
            e.grab_focus();
            e.set_position(-1);
        });
        g.attach(&b, 1, i as i32, 1, 1);
    }
    f.body.append(&g);
    f.dlg.set_default_widget(Some(&f.ok));
    f.ok.set_sensitive(false);
    let ok = f.ok.clone();
    e.connect_changed(move |e| {
        ok.set_sensitive(
            e.text()
                .split_once("://")
                .is_some_and(|(s, r)| !s.is_empty() && !r.trim().is_empty()),
        )
    });
    let (d, w, e2) = (f.dlg.downgrade(), win.clone(), e.clone());
    f.ok.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
        w.pane().go(gio::File::for_uri(e2.text().trim()));
    });
    f.dlg.present(Some(&win.win));
    e.grab_focus();
}

/// Lists every app, the suggested ones first.
pub fn open_with(win: &Rc<Window>, files: Vec<gio::File>) {
    let Some(first) = files.first().cloned() else {
        return;
    };
    let mime = first
        .query_info(
            "standard::content-type",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|i| i.content_type())
        .unwrap_or_else(|| "application/octet-stream".into());
    let mut apps = gio::AppInfo::recommended_for_type(&mime);
    let good = apps.len();
    for a in gio::AppInfo::all() {
        if a.should_show()
            && (a.supports_files() || a.supports_uris())
            && !apps.iter().any(|b| b.equal(&a))
        {
            apps.push(a);
        }
    }
    let f = form("Open with", "Open", 460);
    let find = gtk::SearchEntry::builder()
        .placeholder_text("Find an app")
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Browse)
        .build();
    list.add_css_class("boxed");
    for (i, a) in apps.iter().enumerate() {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let img = a.icon().map_or_else(
            || icons::image("square-terminal"),
            |g| gtk::Image::from_gicon(&g),
        );
        img.set_pixel_size(24);
        r.append(&img);
        r.append(
            &gtk::Label::builder()
                .label(a.display_name())
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build(),
        );
        if i < good {
            let s = words("Suggested");
            s.add_css_class("small");
            r.append(&s);
        }
        list.append(&r);
    }
    list.select_row(list.row_at_index(0).as_ref());
    f.ok.set_sensitive(!apps.is_empty());
    if apps.is_empty() {
        f.body.append(&note("No installed app can open files."));
    }
    let names: Vec<String> = apps
        .iter()
        .map(|a| a.display_name().to_lowercase())
        .collect();
    let q = find.clone();
    list.set_filter_func(move |r| {
        names
            .get(r.index() as usize)
            .is_some_and(|n| n.contains(&q.text().to_lowercase()))
    });
    let l = list.clone();
    find.connect_search_changed(move |_| l.invalidate_filter());
    let always = gtk::CheckButton::with_label("Always use it for this type");
    f.body.append(&find);
    f.body.append(&filling(&list));
    f.body.append(&always);
    f.tall(520);
    let (d, w) = (f.dlg.downgrade(), win.clone());
    let go = Rc::new(move |i: i32| {
        let Some(a) = apps.get(i as usize) else {
            return;
        };
        if always.is_active() {
            if let Err(e) = a.set_as_default_for_type(&mime) {
                w.fail(e.message());
            }
        }
        if let Err(e) = a.launch(&files, Some(&w.launch_context())) {
            w.fail(e.message());
        }
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    let (g, l) = (go.clone(), list.clone());
    f.ok.connect_clicked(move |_| {
        if let Some(r) = l.selected_row() {
            g(r.index());
        }
    });
    list.set_activate_on_single_click(false);
    list.connect_row_activated(move |_, r| go(r.index()));
    f.dlg.present(Some(&win.win));
}

pub fn shortcuts(win: &Rc<Window>) {
    let f = form("Keyboard shortcuts", "", 860);
    let flow = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(34)
        .homogeneous(true)
        .build();
    let cols = [0, 1].map(|_| gtk::Box::new(gtk::Orientation::Vertical, 5));
    cols.iter().for_each(|c| flow.append(c));
    let (mut last, mut n) = ("", 0);
    let total = super::commands::COMMANDS
        .iter()
        .filter(|c| !c.keys.is_empty())
        .count();
    for c in super::commands::COMMANDS
        .iter()
        .filter(|c| !c.keys.is_empty())
    {
        let col = &cols[usize::from(n * 2 >= total)];
        if c.group != last || (n * 2 >= total && col.first_child().is_none()) {
            let l = gtk::Label::builder()
                .label(c.group)
                .xalign(0.0)
                .margin_top(if col.first_child().is_some() { 14 } else { 0 })
                .margin_bottom(4)
                .build();
            l.add_css_class("strong");
            col.append(&l);
            last = c.group;
        }
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        r.append(
            &gtk::Label::builder()
                .label(c.label)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build(),
        );
        for k in c.keys.iter().take(2) {
            r.append(&super::palette::keycap(k));
        }
        col.append(&r);
        n += 1;
    }
    f.body.append(&filling(&flow));
    f.tall(620);
    f.dlg.present(Some(&win.win));
}

pub fn about(win: &Rc<Window>) {
    let f = form("", "", 380);
    let i = gtk::Image::builder()
        .pixel_size(96)
        .halign(gtk::Align::Center)
        .build();
    i.set_paintable(Some(&super::logo()));
    f.body.append(&i);
    let t = gtk::Label::new(Some("Xorez Files"));
    t.add_css_class("h1");
    f.body.append(&t);
    for s in [
        concat!("Version ", env!("CARGO_PKG_VERSION")),
        "Part of Xorez. Built by Khavish Auckaloo.",
        "Apache License 2.0. Icons from Lucide (ISC).",
    ] {
        let l = note(s);
        l.set_xalign(0.5);
        l.set_justify(gtk::Justification::Center);
        f.body.append(&l);
    }
    let l = gtk::LinkButton::with_label(
        "https://khavishauckaloo.github.io",
        "khavishauckaloo.github.io",
    );
    f.body.append(&l);
    f.dlg.present(Some(&win.win));
}

#[cfg(test)]
mod tests {
    #[test]
    fn globs() {
        let g = super::glob("*.jpg, IMG_??.png").unwrap();
        assert!(
            g.is_match("a.JPG")
                && g.is_match("img_01.png")
                && !g.is_match("img_1.png")
                && !g.is_match("ajpg")
        );
        assert!(super::glob("a(b*").unwrap().is_match("a(b)"));
    }
}
