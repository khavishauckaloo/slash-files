//! Places, bookmarks, drives, servers and tags.

use super::drives::{Then, Which};
use super::icons;
use super::pane;
use super::window::Window;
use crate::config;
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

enum Target {
    Go(gio::File),
    Mount(gio::Volume),
    Run(&'static str),
}

pub struct Sidebar {
    pub root: gtk::ScrolledWindow,
    list: gtk::ListBox,
    rows: RefCell<Vec<Option<Target>>>,
    win: Weak<Window>,
    volumes: gio::VolumeMonitor,
    watch: RefCell<Vec<gio::FileMonitor>>,
    /// The numbers beside Starred, Trash and each tag.
    counts: RefCell<Vec<(String, gtk::Label)>>,
    /// The fill bar of each drive that has one.
    bars: RefCell<Vec<(gtk::LevelBar, gio::File)>>,
    /// Whether a count is running, whether another is owed, and the folders watched.
    counting: Cell<bool>,
    again: Cell<bool>,
    marked: RefCell<(Vec<String>, Vec<gio::FileMonitor>)>,
}

type MenuItem = (String, Box<dyn Fn(&Rc<Window>)>);

impl Sidebar {
    pub fn new(win: Weak<Window>) -> Rc<Self> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(214)
            .build();
        root.add_css_class("sidebar-pane");
        let s = Rc::new(Self {
            root,
            list,
            rows: Default::default(),
            win,
            volumes: gio::VolumeMonitor::get(),
            watch: Default::default(),
            counts: Default::default(),
            bars: Default::default(),
            counting: Default::default(),
            again: Default::default(),
            marked: Default::default(),
        });
        let me = Rc::downgrade(&s);
        s.list.connect_row_activated(move |_, r| {
            if let Some(me) = me.upgrade() {
                me.open(r.index() as usize);
            }
        });
        let v = &s.volumes;
        macro_rules! on {
            ($($sig:ident),*) => {$(
                let me = Rc::downgrade(&s);
                v.$sig(move |_, _| if let Some(me) = me.upgrade() { me.rebuild() });
            )*};
        }
        on!(
            connect_mount_added,
            connect_mount_removed,
            connect_volume_added,
            connect_volume_removed,
            connect_drive_connected,
            connect_drive_disconnected
        );
        if let Ok(m) = gio::File::for_path(config::bookmarks_path())
            .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        {
            let me = Rc::downgrade(&s);
            m.connect_changed(move |_, _, _, _| {
                if let Some(me) = me.upgrade() {
                    me.rebuild();
                }
            });
            s.watch.borrow_mut().push(m);
        }
        // The trash changes from other apps too.
        for f in [
            gio::File::for_path(glib::user_data_dir().join("Trash/info")),
            gio::File::for_uri("trash:///"),
        ] {
            let Ok(m) =
                f.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            m.set_rate_limit(50);
            s.follow(&m);
            s.watch.borrow_mut().push(m);
        }
        s.rebuild();
        s
    }

    fn follow(&self, m: &gio::FileMonitor) {
        let win = self.win.clone();
        m.connect_changed(move |_, _, _, _| {
            if let Some(w) = win.upgrade() {
                w.live();
            }
        });
    }

    /// Watches the folders that hold starred and tagged files.
    fn watch_marked(&self, uris: &[String]) {
        let mut folders: Vec<String> = uris
            .iter()
            .filter(|u| u.starts_with("file:"))
            .filter_map(|u| gio::File::for_uri(u).parent())
            .map(|d| d.uri().to_string())
            .collect();
        folders.sort();
        folders.dedup();
        folders.truncate(128);
        if self.marked.borrow().0 == folders {
            return;
        }
        let watching = folders
            .iter()
            .filter_map(|u| {
                let m = gio::File::for_uri(u)
                    .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
                    .ok()?;
                self.follow(&m);
                Some(m)
            })
            .collect();
        let old = self.marked.replace((folders, watching));
        old.1.iter().for_each(|m| {
            m.cancel();
        });
    }

    fn open(&self, i: usize) {
        let Some(w) = self.win.upgrade() else { return };
        match self.rows.borrow().get(i) {
            Some(Some(Target::Go(f))) => w.pane().go(f.clone()),
            Some(Some(Target::Run(a))) => w.run(a),
            Some(Some(Target::Mount(v))) => {
                let (v, w) = (v.clone(), w.clone());
                glib::spawn_future_local(async move {
                    let op = gtk::MountOperation::new(Some(&w.win));
                    match v.mount_future(gio::MountMountFlags::NONE, Some(&op)).await {
                        Ok(()) => {
                            if let Some(m) = v.get_mount() {
                                w.pane().go(m.default_location());
                            }
                        }
                        Err(e) if e.matches(gio::IOErrorEnum::FailedHandled) => {}
                        Err(e) => w.fail(e.message()),
                    }
                });
            }
            _ => {}
        }
    }

    fn head(&self, text: &str) {
        let r = gtk::ListBoxRow::builder()
            .child(
                &gtk::Label::builder()
                    .label(text.to_uppercase())
                    .xalign(0.0)
                    .build(),
            )
            .build();
        r.set_activatable(false);
        r.set_focusable(false);
        r.add_css_class("head");
        self.list.append(&r);
        self.rows.borrow_mut().push(None);
    }

    fn row(&self, icon: gtk::Widget, text: &str, t: Target) -> (gtk::ListBoxRow, gtk::Box) {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 11);
        b.append(&icon);
        b.append(
            &gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        let r = gtk::ListBoxRow::builder().child(&b).build();
        if let Target::Go(f) = &t {
            let to = f.clone();
            if !pane::is_virtual(f) {
                r.set_tooltip_text(Some(&super::clipboard::name_or_uri(f)));
            }
            let g = gtk::GestureClick::builder().button(2).build();
            let win = self.win.clone();
            g.connect_pressed(move |_, _, _, _| {
                if let Some(w) = win.upgrade() {
                    w.new_tab(to.clone(), false);
                }
            });
            r.add_controller(g);
            // Dropping on Starred or a tag marks the files. They stay where they are.
            if f.uri_scheme().as_deref() != Some("recent") {
                let (win, to) = (self.win.clone(), f.clone());
                pane::add_drop(&r, move || Some((win.upgrade()?, to.clone())));
            }
        }
        self.list.append(&r);
        self.rows.borrow_mut().push(Some(t));
        (r, b)
    }

    fn place(&self, icon: &str, text: &str, f: gio::File) -> (gtk::ListBoxRow, gtk::Box) {
        self.row(icons::image(icon).upcast(), text, Target::Go(f))
    }

    pub fn rebuild(self: &Rc<Self>) {
        let at = self.root.vadjustment().value();
        self.list.remove_all();
        self.rows.borrow_mut().clear();
        self.counts.borrow_mut().clear();
        self.bars.borrow_mut().clear();
        let hidden = config::get(|s| s.hide.clone());
        let shown = |k: &str| !hidden.contains(k);
        let uri = |u: &str| gio::File::for_uri(u);

        self.head("Places");
        self.place("house", "Home", gio::File::for_path(glib::home_dir()));
        if shown("recent") {
            let (r, _) = self.place("clock", "Recent", uri("recent:///"));
            self.menu(&r, hide_menu("recent", "Recent"));
        }
        if shown("starred") {
            let (r, b) = self.place("star", "Starred", uri("starred:///"));
            self.count(&b, "starred");
            self.menu(&r, hide_menu("starred", "Starred"));
        }
        use glib::UserDirectory::*;
        let mut listed = vec![];
        for (d, i, key) in [
            (Desktop, "monitor", "desktop"),
            (Documents, "file-text", "documents"),
            (Downloads, "download", "downloads"),
            (Pictures, "image", "pictures"),
            (Music, "music", "music"),
            (Videos, "film", "videos"),
        ] {
            if let Some(p) =
                glib::user_special_dir(d).filter(|p| *p != glib::home_dir() && p.is_dir())
            {
                let n = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let f = gio::File::for_path(p);
                listed.push(f.clone());
                if shown(key) {
                    let (r, _) = self.place(i, &n, f);
                    self.menu(&r, hide_menu(key, &n));
                }
            }
        }
        let (r, b) = self.place("trash-2", "Trash", uri("trash:///"));
        self.count(&b, "trash");
        self.menu(
            &r,
            vec![
                ("Empty trash".into(), Box::new(|w| w.run("empty-trash"))),
                ("Empty old items…".into(), Box::new(|w| w.run("empty-old"))),
            ],
        );

        // Ubuntu bookmarks Documents, Music and so on, which are already above.
        let marks: Vec<_> = config::bookmarks()
            .into_iter()
            .filter(|(u, _)| !listed.iter().any(|f| f.equal(&uri(u))))
            .collect();
        if !marks.is_empty() && shown("bookmarks") {
            self.head("Bookmarks");
            for (u, name) in marks {
                let f = uri(&u);
                let n = name.unwrap_or_else(|| pane::title_of(&f));
                let (r, _) = self.place("bookmark", &n, f);
                self.menu(
                    &r,
                    vec![(
                        "Remove from sidebar".into(),
                        Box::new(move |_| {
                            let v: Vec<_> = config::bookmarks()
                                .into_iter()
                                .filter(|(x, _)| *x != u)
                                .collect();
                            config::set_bookmarks(&v);
                        }),
                    )],
                );
            }
        }

        self.head("Drives");
        let (r, b) = self.place("hard-drive", "Computer", gio::File::for_path("/"));
        self.drive_menu(&r, Which::Folder(gio::File::for_path("/")), false);
        self.space(&b, gio::File::for_path("/"));
        let mut servers = vec![];
        let mut mounts: Vec<gio::Mount> = vec![];
        for v in self.volumes.volumes() {
            match v.get_mount() {
                Some(m) => mounts.push(m),
                None => {
                    let i = drive_icon(v.drive());
                    let usb = i == "usb";
                    let which = Which::Device(
                        v.identifier("unix-device")
                            .unwrap_or_default()
                            .as_str()
                            .into(),
                    );
                    let (r, _) = self.row(icons::image(i).upcast(), &v.name(), Target::Mount(v));
                    r.add_css_class("mut");
                    self.drive_menu(&r, which, usb);
                    r.set_tooltip_text(Some("Click to open this drive"));
                }
            }
        }
        for m in self.volumes.mounts() {
            if !mounts.iter().any(|x| x == &m) {
                mounts.push(m);
            }
        }
        for m in mounts.into_iter().filter(|m| !m.is_shadowed()) {
            let f = m.default_location();
            if !f.is_native() {
                servers.push(m);
                continue;
            }
            let i = drive_icon(m.drive());
            let (r, b) = self.place(i, &m.name(), f.clone());
            self.drive_menu(&r, Which::Folder(f.clone()), i == "usb");
            self.space(&b, f);
            self.eject(&b, m);
        }

        if shown("servers") || !servers.is_empty() {
            self.head("Servers");
        }
        for m in servers {
            let (r, b) = self.place("server", &m.name(), m.default_location());
            self.drive_menu(&r, Which::Folder(m.default_location()), false);
            self.eject(&b, m);
        }
        if shown("servers") {
            self.row(
                icons::image("plus").upcast(),
                "Connect…",
                Target::Run("connect"),
            );
        }

        if shown("tags") {
            self.tags();
        }
        self.recount();
        let a = self.root.vadjustment();
        glib::idle_add_local_once(move || a.set_value(at));
        if let Some(w) = self.win.upgrade() {
            if let Some(p) = w.try_pane() {
                self.mark(&p.location());
            }
        }
    }

    fn tags(self: &Rc<Self>) {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        head.append(
            &gtk::Label::builder()
                .label("TAGS")
                .xalign(0.0)
                .hexpand(true)
                .build(),
        );
        for (icon, tip, action) in [
            ("plus", "New tag", "win.new-tag"),
            ("pencil", "Edit tags", "win.edit-tags"),
        ] {
            let b = icons::button(icon, tip);
            b.set_action_name(Some(action));
            b.set_valign(gtk::Align::Center);
            head.append(&b);
        }
        let r = gtk::ListBoxRow::builder()
            .child(&head)
            .activatable(false)
            .focusable(false)
            .build();
        r.add_css_class("head");
        r.add_css_class("tools");
        self.list.append(&r);
        self.rows.borrow_mut().push(None);
        let list = config::marks(|m| m.list.clone());
        if list.is_empty() {
            self.row(
                icons::image("plus").upcast(),
                "New tag…",
                Target::Run("new-tag"),
            );
        }
        for t in list {
            let (r, b) = self.row(
                pane::dot(&t.name),
                &t.name,
                Target::Go(gio::File::for_uri(&config::tag_uri(&t.name))),
            );
            self.count(&b, &format!("tag:{}", t.name));
            let n = [(); 4].map(|_| t.name.clone());
            let [a, b, c, d] = n;
            self.menu(
                &r,
                vec![
                    (
                        "Select these files here".into(),
                        Box::new(move |w| w.select_by(&format!("tag:{a}"))),
                    ),
                    (
                        "Rename…".into(),
                        Box::new(move |w| super::tags::rename(w, &b)),
                    ),
                    (
                        "Take off every file".into(),
                        Box::new(move |w| super::tags::clear(w, c.clone())),
                    ),
                    (
                        "Delete tag".into(),
                        Box::new(move |w| super::tags::delete(w, vec![d.clone()])),
                    ),
                    ("Edit tags…".into(), Box::new(|w| w.run("edit-tags"))),
                ],
            );
        }
    }

    /// A number at the end of a row, filled in by `recount`.
    fn count(&self, b: &gtk::Box, key: &str) {
        let l = gtk::Label::builder()
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        l.add_css_class("count");
        b.append(&l);
        self.counts.borrow_mut().push((key.into(), l));
    }

    /// Counts files that still exist, away from the main thread.
    pub fn recount(self: &Rc<Self>) {
        for (bar, f) in self.bars.borrow().iter() {
            measure(bar.clone(), f.clone());
        }
        // One count at a time; a change during it asks for one more.
        if self.counting.replace(true) {
            self.again.set(true);
            return;
        }
        let (stars, tags) = config::marks(|m| {
            (
                m.starred.iter().cloned().collect::<Vec<_>>(),
                m.tags.clone(),
            )
        });
        let marked: Vec<String> = stars.iter().chain(tags.keys()).cloned().collect();
        self.watch_marked(&marked);
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let there = |u: &String| {
                    !u.starts_with("file:") || crate::ops::exists(&gio::File::for_uri(u))
                };
                let mut n = std::collections::HashMap::<String, usize>::new();
                n.insert("starred".into(), stars.iter().filter(|u| there(u)).count());
                for (_, v) in tags.iter().filter(|(u, _)| there(u)) {
                    for t in v {
                        *n.entry(format!("tag:{t}")).or_default() += 1;
                    }
                }
                n.insert(
                    "trash".into(),
                    trash::os_limited::list().map_or(0, |l| l.len()),
                );
                n
            })
            .await
            .unwrap_or_default();
            let Some(me) = me.upgrade() else { return };
            me.counting.set(false);
            let labels = me.counts.borrow().clone();
            for (k, l) in labels {
                let n = r.get(&k).copied().unwrap_or(0);
                l.set_text(&n.to_string());
                l.set_visible(n > 0);
            }
            if me.again.replace(false) {
                me.recount();
            }
        });
    }

    /// How full a drive is, measured off the main thread.
    fn space(&self, b: &gtk::Box, f: gio::File) {
        let lv = gtk::LevelBar::builder()
            .valign(gtk::Align::Center)
            .width_request(38)
            .build();
        for n in ["low", "high", "full"] {
            lv.remove_offset_value(Some(n));
        }
        lv.set_visible(false);
        b.append(&lv);
        self.bars.borrow_mut().push((lv.clone(), f.clone()));
        measure(lv, f);
    }
}

fn measure(lv: gtk::LevelBar, f: gio::File) {
    glib::spawn_future_local(async move {
        let Ok(Some((free, size))) = gio::spawn_blocking(move || {
            let i = f
                .query_filesystem_info("filesystem::free,filesystem::size", gio::Cancellable::NONE)
                .ok()?;
            Some((
                i.attribute_uint64("filesystem::free"),
                i.attribute_uint64("filesystem::size"),
            ))
        })
        .await
        else {
            return;
        };
        if size > 0 {
            let used = 1.0 - free as f64 / size as f64;
            lv.set_value(used);
            if used > 0.9 {
                lv.add_css_class("full");
            } else {
                lv.remove_css_class("full");
            }
            lv.set_tooltip_text(Some(&format!(
                "{} free of {}",
                glib::format_size(free),
                glib::format_size(size)
            )));
            lv.set_visible(true);
        }
    });
}

impl Sidebar {
    fn eject(&self, b: &gtk::Box, m: gio::Mount) {
        if !m.can_unmount() && !m.can_eject() {
            return;
        }
        let e = icons::button("eject", "Remove safely");
        e.set_valign(gtk::Align::Center);
        let win = self.win.clone();
        e.connect_clicked(move |_| {
            let (Some(w), m) = (win.upgrade(), m.clone()) else {
                return;
            };
            glib::spawn_future_local(async move {
                let op = gtk::MountOperation::new(Some(&w.win));
                w.leave(&m.root());
                let name = m.name();
                let r = if m.can_eject() {
                    m.eject_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op))
                        .await
                } else {
                    m.unmount_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op))
                        .await
                };
                match r {
                    Ok(()) => w.toast(&format!("“{name}” can be removed")),
                    Err(e) if e.matches(gio::IOErrorEnum::FailedHandled) => {}
                    Err(e) => w.fail(e.message()),
                }
            });
        });
        b.append(&e);
    }

    fn drive_menu(&self, r: &gtk::ListBoxRow, which: Which, usb: bool) {
        let mut v: Vec<MenuItem> = vec![];
        for (label, then, on) in [
            ("Drive details", Then::Show, true),
            ("Rename…", Then::Rename, usb),
            ("Format…", Then::Format, usb),
        ] {
            if on {
                let which = which.clone();
                v.push((
                    label.into(),
                    Box::new(move |w| super::drives::open(w, which.clone(), then)),
                ));
            }
        }
        self.menu(r, v);
    }

    fn menu(&self, r: &gtk::ListBoxRow, items: Vec<MenuItem>) {
        let items = Rc::new(items);
        let win = self.win.clone();
        let g = gtk::GestureClick::builder().button(3).build();
        let row = r.downgrade();
        g.connect_pressed(move |_, _, x, y| {
            let Some(row) = row.upgrade() else { return };
            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let p = gtk::Popover::builder().child(&b).has_arrow(false).build();
            for (n, (label, _)) in items.iter().enumerate() {
                let bt = gtk::Button::builder()
                    .child(&gtk::Label::builder().label(label).xalign(0.0).build())
                    .build();
                bt.add_css_class("flat");
                let (items, p, win) = (items.clone(), p.downgrade(), win.clone());
                bt.connect_clicked(move |_| {
                    if let Some(p) = p.upgrade() {
                        p.popdown();
                    }
                    if let Some(w) = win.upgrade() {
                        // Once the menu is gone: some of these rebuild the sidebar it hangs on.
                        let items = items.clone();
                        glib::timeout_add_local_once(
                            std::time::Duration::from_millis(20),
                            move || items[n].1(&w),
                        );
                    }
                });
                b.append(&bt);
            }
            p.set_parent(&row);
            p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            row.set_has_tooltip(false); // it would cover the menu
            let r = row.downgrade();
            p.connect_closed(move |p| {
                if let Some(r) = r.upgrade() {
                    r.set_has_tooltip(true);
                }
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            p.popup();
        });
        r.add_controller(g);
    }

    pub fn mark(&self, f: &gio::File) {
        for (i, t) in self.rows.borrow().iter().enumerate() {
            let Some(r) = self.list.row_at_index(i as i32) else {
                continue;
            };
            if matches!(t, Some(Target::Go(g)) if g.equal(f)) {
                r.add_css_class("here");
            } else {
                r.remove_css_class("here");
            }
        }
    }
}

/// What a place offers on a right-click: hiding it, and bringing back the others.
fn hide_menu(key: &'static str, name: &str) -> Vec<MenuItem> {
    let mut items = vec![hide(key, name)];
    if config::get(|s| !s.hide.is_empty()) {
        items.push((
            "Show hidden places".into(),
            Box::new(|w| w.run("reset-sidebar")),
        ));
    }
    items
}

fn hide(key: &'static str, name: &str) -> MenuItem {
    let name = name.to_string();
    (
        "Hide from sidebar".into(),
        Box::new(move |w| {
            config::set(|s| {
                s.hide.insert(key.into());
            });
            w.sidebar_changed();
            w.toast(&format!("{name} is hidden. Preferences brings it back"));
        }),
    )
}

fn drive_icon(d: Option<gio::Drive>) -> &'static str {
    match d {
        Some(d) if d.is_removable() || d.can_eject() => "usb",
        _ => "hard-drive",
    }
}
