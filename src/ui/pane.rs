//! One folder on screen: loading, watching, sorting, filtering, selecting.

use super::icons::{self, FileIcon};
use super::item::{self, Data, Item};
use super::window::Window;
use crate::config::{self, Level, SortKey, ViewMode};
use crate::filter::{self, Filters, SizeRule, Stamp, When};
use crate::kinds::Kind;
use crate::order;
use crate::search::{Matcher, Query};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

/// Icon sizes on offer, in percent of the normal size.
pub const SCALES: [u32; 13] = [50, 60, 70, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
const GRID_ICON: u32 = 72;
const ROW_ICON: u32 = 22;

pub fn icon_side(normal: u32, scale: u32) -> i32 {
    (normal * scale.clamp(SCALES[0], SCALES[SCALES.len() - 1]) / 100) as i32
}
const MAX_HITS: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scope {
    Here,
    Deep,
    Contents,
}

struct Find {
    bar: gtk::Revealer,
    entry: gtk::SearchEntry,
    scopes: [gtk::ToggleButton; 3],
    regex: gtk::ToggleButton,
    /// The buttons that open each filter.
    pub marks: gtk::MenuButton,
    pub kind: gtk::MenuButton,
    pub date: gtk::MenuButton,
    pub size: gtk::MenuButton,
    pub clear: gtk::Button,
    pub chosen: RefCell<Filters>,
}

pub struct Pane {
    pub root: gtk::Box,
    pub win: Weak<Window>,
    title: gtk::Label,
    trash_bar: gtk::Box,
    loc: RefCell<gio::File>,
    back: RefCell<Vec<gio::File>>,
    forward: RefCell<Vec<gio::File>>,
    store: gio::ListStore,
    index: RefCell<HashMap<String, Item>>,
    filter: gtk::CustomFilter,
    sorter: gtk::CustomSorter,
    pub sel: gtk::MultiSelection,
    stack: gtk::Stack,
    grid: gtk::GridView,
    compact: gtk::GridView,
    columns: gtk::ColumnView,
    empty: gtk::Box,
    spinner: gtk::Spinner,
    find: Find,
    matcher: Rc<RefCell<Option<Matcher>>>,
    order: Rc<RefCell<Vec<Level>>>,
    pub mode: Cell<ViewMode>,
    pub searching: Cell<bool>,
    cancel: RefCell<gio::Cancellable>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    /// Folders outside the open one that change what is on screen.
    also: RefCell<Vec<gio::FileMonitor>>,
    syncing: Cell<bool>,
    synced: Cell<Option<std::time::Instant>>,
    extras_due: Cell<bool>,
    recent: RefCell<Option<glib::SignalHandlerId>>,
    dirty: RefCell<HashSet<String>>,
    dirty_all: Cell<bool>,
    timer: Cell<bool>,
    debounce: RefCell<Option<glib::SourceId>>,
    want: RefCell<Vec<String>>,
    pub branch: RefCell<Option<String>>,
    pub free: RefCell<Option<(u64, u64)>>,
    menu: RefCell<Option<gtk::PopoverMenu>>,
    lock_sort: Cell<bool>,
}

pub fn is_virtual(f: &gio::File) -> bool {
    matches!(
        f.uri_scheme().as_deref(),
        Some("trash" | "recent" | "starred" | "tag")
    )
}

pub fn title_of(f: &gio::File) -> String {
    match f.uri_scheme().as_deref() {
        Some("trash") => "Trash".into(),
        Some("recent") => "Recent".into(),
        Some("starred") => "Starred".into(),
        Some("tag") => config::tag_name(&f.uri()),
        _ => crate::ops::display_name(f),
    }
}

fn chip(label: &str) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::with_label(label);
    b.add_css_class("chip");
    b.set_valign(gtk::Align::Center);
    b
}

fn filter_button(tip: &str) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder()
        .label(tip)
        .always_show_arrow(true)
        .valign(gtk::Align::Center)
        .build();
    b.add_css_class("chip");
    b.add_css_class("filter");
    b
}

impl Pane {
    pub fn new(win: &Rc<Window>, start: gio::File) -> Rc<Self> {
        let store = gio::ListStore::new::<Item>();
        let matcher: Rc<RefCell<Option<Matcher>>> = Rc::default();
        let order = Rc::new(RefCell::new(config::get(|s| s.order.clone())));
        let filter = gtk::CustomFilter::new({
            let matcher = matcher.clone();
            move |o| {
                let i = o.downcast_ref::<Item>().unwrap();
                let d = i.data();
                (!d.hidden || config::get(|s| s.hidden))
                    && matcher.borrow().as_ref().is_none_or(|m| m.item(&d))
            }
        });
        let sorter = gtk::CustomSorter::new({
            let order = order.clone();
            move |a, b| {
                let (a, b): (&Item, &Item) = (a.downcast_ref().unwrap(), b.downcast_ref().unwrap());
                let folders_first = config::get(|s| s.folders_first);
                order::compare(&a.data(), &b.data(), &order.borrow(), folders_first).into()
            }
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
        let sel = gtk::MultiSelection::new(Some(sorted));

        let mk = || {
            gtk::GridView::builder()
                .max_columns(12)
                .min_columns(1)
                .enable_rubberband(true)
                .build()
        };
        let (grid, compact) = (mk(), mk());
        compact.set_max_columns(8);
        let columns = gtk::ColumnView::builder().enable_rubberband(true).build();

        let stack = gtk::Stack::builder().vexpand(true).hexpand(true).build();
        for (w, n) in [
            (grid.upcast_ref::<gtk::Widget>(), "grid"),
            (compact.upcast_ref(), "compact"),
            (columns.upcast_ref(), "list"),
        ] {
            let s = gtk::ScrolledWindow::builder().child(w).build();
            stack.add_named(&s, Some(n));
        }
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 12);
        empty.add_css_class("empty");
        empty.set_valign(gtk::Align::Center);
        empty.set_halign(gtk::Align::Center);
        empty.set_can_target(false);
        let spinner = gtk::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(28)
            .height_request(28)
            .visible(false)
            .build();
        let over = gtk::Overlay::builder().child(&stack).build();
        over.add_overlay(&empty);
        over.add_overlay(&spinner);

        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Search or filter")
            .hexpand(true)
            .build();
        entry.set_max_width_chars(60);
        let scopes = [
            chip("This folder"),
            chip("Subfolders"),
            chip("File contents"),
        ];
        scopes[1].set_group(Some(&scopes[0]));
        scopes[2].set_group(Some(&scopes[0]));
        scopes[0].set_active(true);
        let regex = chip("Regex");
        regex.set_tooltip_text(Some("Treat the text as a regular expression"));
        let find = Find {
            bar: gtk::Revealer::new(),
            marks: filter_button("Any tag"),
            kind: filter_button("Any type"),
            date: filter_button("Any time"),
            size: filter_button("Any size"),
            clear: gtk::Button::with_label("Reset search"),
            chosen: Default::default(),
            entry,
            scopes,
            regex,
        };
        find.clear.add_css_class("chip");
        find.clear.set_valign(gtk::Align::Center);
        let row = super::wrap::row();
        find.scopes.iter().for_each(|s| row.append(s));
        row.append(&find.regex);
        for d in [&find.marks, &find.kind, &find.date, &find.size] {
            row.append(d);
        }
        row.append(&find.clear);
        let bar = gtk::Box::new(gtk::Orientation::Vertical, 8);
        bar.add_css_class("findbar");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&find.entry);
        let shut = icons::button("x", "Close search  (Esc)");
        shut.add_css_class("shut");
        line.append(&shut);
        bar.append(&line);
        bar.append(&row);
        find.bar.set_child(Some(&bar));

        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::Start)
            .visible(false)
            .build();
        title.add_css_class("pane-title");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("pane");
        root.append(&title);
        root.append(&find.bar);
        // The buttons go to a second line in a narrow pane rather than off its edge.
        let trash_bar = gtk::Box::new(gtk::Orientation::Vertical, 8);
        trash_bar.add_css_class("trashbar");
        trash_bar.set_visible(false);
        let l = gtk::Label::builder()
            .label("Items stay here until you delete them")
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        l.add_css_class("mut");
        trash_bar.append(&l);
        let buttons = super::wrap::row();
        for (text, action) in [
            ("Restore", "win.restore"),
            ("Restore all", "win.restore-all"),
            ("Empty old items…", "win.empty-old"),
            ("Empty trash", "win.empty-trash"),
        ] {
            let b = gtk::Button::builder()
                .label(text)
                .action_name(action)
                .valign(gtk::Align::Center)
                .build();
            b.add_css_class("chip");
            buttons.append(&b);
        }
        trash_bar.append(&buttons);
        root.append(&trash_bar);
        root.append(&over);

        let p = Rc::new(Pane {
            root,
            win: Rc::downgrade(win),
            title,
            trash_bar,
            loc: RefCell::new(start.clone()),
            back: Default::default(),
            forward: Default::default(),
            store,
            index: Default::default(),
            filter,
            sorter,
            sel,
            stack,
            grid,
            compact,
            columns,
            empty,
            spinner,
            find,
            matcher,
            order,
            mode: Cell::new(config::get(|s| s.view)),
            searching: Cell::new(false),
            cancel: Default::default(),
            monitor: Default::default(),
            also: Default::default(),
            syncing: Default::default(),
            synced: Default::default(),
            extras_due: Default::default(),
            recent: Default::default(),
            dirty: Default::default(),
            dirty_all: Cell::new(false),
            timer: Cell::new(false),
            debounce: Default::default(),
            want: Default::default(),
            branch: Default::default(),
            free: Default::default(),
            menu: Default::default(),
            lock_sort: Cell::new(false),
        });
        let me = Rc::downgrade(&p);
        shut.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.close_find();
                me.focus();
            }
        });
        // Recent changes when any app opens a file.
        let me = Rc::downgrade(&p);
        let recent = gtk::RecentManager::default();
        let id = recent.connect_changed(move |_| {
            if let Some(me) = me.upgrade() {
                if me.location().uri_scheme().as_deref() == Some("recent") {
                    me.refresh_soon();
                }
            }
        });
        p.recent.replace(Some(id));
        p.build_views();
        p.connect();
        p.apply_mode();
        p.load();
        p
    }

    pub fn location(&self) -> gio::File {
        self.loc.borrow().clone()
    }
    fn window(&self) -> Rc<Window> {
        self.win.upgrade().expect("window outlives its panes")
    }

    // ------------------------------------------------------------- moving about

    pub fn go(self: &Rc<Self>, to: gio::File) {
        let from = self.location();
        if from.equal(&to) {
            self.close_find();
            self.focus();
            return;
        }
        self.back.borrow_mut().push(from);
        self.forward.borrow_mut().clear();
        self.jump(to);
    }

    fn jump(self: &Rc<Self>, to: gio::File) {
        self.loc.replace(to);
        self.close_find();
        self.load();
        self.focus();
    }

    pub fn go_back(self: &Rc<Self>) {
        let Some(to) = self.back.borrow_mut().pop() else {
            return;
        };
        let from = self.location();
        self.want.replace(vec![from.uri().into()]);
        self.forward.borrow_mut().push(from);
        self.jump(to);
    }
    pub fn go_forward(self: &Rc<Self>) {
        let Some(to) = self.forward.borrow_mut().pop() else {
            return;
        };
        self.back.borrow_mut().push(self.location());
        self.jump(to);
    }
    pub fn go_up(self: &Rc<Self>) {
        let here = self.location();
        if let Some(p) = here.parent().filter(|_| !is_virtual(&here)) {
            self.want.replace(vec![here.uri().into()]);
            self.go(p);
        }
    }
    pub fn can(&self) -> (bool, bool, bool) {
        let l = self.location();
        (
            !self.back.borrow().is_empty(),
            !self.forward.borrow().is_empty(),
            !is_virtual(&l) && l.parent().is_some(),
        )
    }

    pub fn focus(&self) {
        let v: gtk::Widget = match self.mode.get() {
            ViewMode::Grid => self.grid.clone().upcast(),
            ViewMode::Compact => self.compact.clone().upcast(),
            ViewMode::List => self.columns.clone().upcast(),
        };
        v.grab_focus();
    }

    // ------------------------------------------------------------------ loading

    fn fresh_cancel(&self) -> gio::Cancellable {
        let c = gio::Cancellable::new();
        self.cancel.replace(c.clone()).cancel();
        c
    }

    pub fn select_after_load(&self, uris: Vec<String>) {
        self.want.replace(uris);
    }

    pub fn load(self: &Rc<Self>) {
        let cancel = self.fresh_cancel();
        self.searching.set(false);
        let loc = self.location();
        self.title.set_text(
            &loc.path()
                .map_or(title_of(&loc), |p| p.display().to_string()),
        );
        self.trash_bar
            .set_visible(loc.uri_scheme().as_deref() == Some("trash"));
        self.restore_folder_view(&loc);
        self.index.borrow_mut().clear();
        self.store.remove_all();
        self.branch.replace(None);
        self.free.replace(None);
        if let Some(m) = self.monitor.take() {
            m.cancel();
        }
        self.also.take().iter().for_each(|m| {
            m.cancel();
        });
        self.show_empty(None);
        self.spinner.set_visible(false);
        self.window().pane_changed(self);

        if is_virtual(&loc) {
            self.load_virtual(loc, cancel);
            return;
        }
        self.watch(&loc);
        self.watch_git();
        // Only show the spinner when a folder is slow to answer.
        let (me, c) = (Rc::downgrade(self), cancel.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if let Some(me) = me.upgrade().filter(|_| !c.is_cancelled()) {
                if me.spinner.widget_name() != "done" {
                    me.spinner.set_visible(true);
                    me.spinner.start();
                }
            }
        });
        self.spinner.set_widget_name("");
        let rx = item::read(loc.clone(), cancel.clone());
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut failed = None;
            let (mut rest, mut first) = (vec![], true);
            while let Ok(r) = rx.recv().await {
                let Some(me) = me.upgrade().filter(|_| !cancel.is_cancelled()) else {
                    return;
                };
                match r {
                    // The first part shows at once; the rest is sorted in one go.
                    Ok(batch) if first => {
                        first = false;
                        me.add(batch);
                    }
                    Ok(batch) => rest.extend(batch),
                    Err(e) => failed = Some(e),
                }
            }
            let Some(me) = me.upgrade().filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            let more = !rest.is_empty();
            me.add(rest);
            if more && me.want.borrow().is_empty() {
                // Files sorted in above would otherwise leave the view part way down.
                me.scroll_to(0);
            }
            me.loaded();
            if let Some(e) = failed {
                me.failed(&loc, e);
            } else {
                me.extras(cancel);
            }
        });
    }

    fn load_virtual(self: &Rc<Self>, loc: gio::File, cancel: gio::Cancellable) {
        let uris: Vec<String> = match loc.uri_scheme().as_deref() {
            Some("starred") => config::marks(|m| m.starred.iter().cloned().collect()),
            Some("tag") => {
                let t = title_of(&loc);
                config::marks(|m| {
                    m.tags
                        .iter()
                        .filter(|(_, v)| v.contains(&t))
                        .map(|(u, _)| u.clone())
                        .collect()
                })
            }
            Some("recent") => {
                let mut v = gtk::RecentManager::default().items();
                v.sort_by_key(|i| std::cmp::Reverse(i.modified().to_unix()));
                v.iter()
                    .filter(|i| i.is_local())
                    .take(300)
                    .map(|i| i.uri().into())
                    .collect()
            }
            _ => vec![],
        };
        let trash = loc.uri_scheme().as_deref() == Some("trash");
        if trash {
            let f = gio::File::for_path(glib::user_data_dir().join("Trash/info"));
            self.watch(&f);
        }
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                if trash {
                    return item::read_trash();
                }
                let home = glib::home_dir();
                uris.iter()
                    .filter_map(|u| Data::query(&gio::File::for_uri(u)))
                    .map(|mut d| {
                        d.note = place(&d.file, &home);
                        d
                    })
                    .collect()
            })
            .await
            .unwrap_or_default();
            let Some(me) = me.upgrade().filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            me.add(r);
            if !trash {
                me.watch_parents();
            }
            me.loaded();
        });
    }

    fn add(&self, batch: Vec<Data>) {
        let mut ix = self.index.borrow_mut();
        let items: Vec<Item> = batch
            .into_iter()
            .filter_map(|d| {
                let u = d.file.uri().to_string();
                if ix.contains_key(&u) {
                    return None;
                }
                let i = Item::new(d);
                ix.insert(u, i.clone());
                Some(i)
            })
            .collect();
        std::mem::drop(ix);
        self.store.extend_from_slice(&items);
    }

    fn loaded(self: &Rc<Self>) {
        self.spinner.set_widget_name("done");
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.update_empty();
        self.apply_want();
        self.window().selection_changed(self);
    }

    /// Selects and scrolls to what was asked for, such as a file just pasted.
    fn apply_want(&self) {
        let want = self.want.borrow().clone();
        if want.is_empty() {
            return;
        }
        let set: HashSet<&str> = want.iter().map(String::as_str).collect();
        let hits: Vec<u32> = (0..self.sel.n_items())
            .filter(|i| {
                self.sel
                    .item(*i)
                    .and_downcast::<Item>()
                    .is_some_and(|x| set.contains(x.uri().as_str()))
            })
            .collect();
        if hits.len() == want.len() || !hits.is_empty() {
            self.want.borrow_mut().clear();
            self.sel.unselect_all();
            for h in &hits {
                self.sel.select_item(*h, false);
            }
            self.scroll_to(hits[0]);
        }
    }

    pub fn scroll_to(&self, pos: u32) {
        let f = gtk::ListScrollFlags::FOCUS;
        match self.mode.get() {
            ViewMode::Grid => self.grid.scroll_to(pos, f, None),
            ViewMode::Compact => self.compact.scroll_to(pos, f, None),
            ViewMode::List => self.columns.scroll_to(pos, None, f, None),
        }
    }

    fn failed(self: &Rc<Self>, loc: &gio::File, e: glib::Error) {
        if e.matches(gio::IOErrorEnum::NotMounted) {
            let (me, loc) = (Rc::downgrade(self), loc.clone());
            let op = gtk::MountOperation::new(Some(&self.window().win));
            self.show_empty(Some(("server", "Connecting…")));
            glib::spawn_future_local(async move {
                let r = loc
                    .mount_enclosing_volume_future(gio::MountMountFlags::NONE, Some(&op))
                    .await;
                let Some(me) = me.upgrade().filter(|m| m.location().equal(&loc)) else {
                    return;
                };
                match r {
                    Ok(()) => me.load(),
                    Err(e) if e.matches(gio::IOErrorEnum::AlreadyMounted) => me.load(),
                    Err(e) => me.show_empty(Some(("circle-alert", e.message()))),
                }
            });
        } else if e.matches(gio::IOErrorEnum::PermissionDenied) {
            self.show_empty(Some((
                "lock",
                "You do not have permission to open this folder",
            )));
        } else if e.matches(gio::IOErrorEnum::NotFound) {
            self.show_empty(Some((
                "circle-alert",
                "This folder does not exist any more",
            )));
        } else {
            self.show_empty(Some(("circle-alert", e.message())));
        }
    }

    /// Free space and Git marks, once the files are already on screen.
    fn extras(self: &Rc<Self>, cancel: gio::Cancellable) {
        let loc = self.location();
        let me = Rc::downgrade(self);
        let want_git = config::get(|s| s.git);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let space = loc
                    .query_filesystem_info(
                        "filesystem::free,filesystem::size",
                        gio::Cancellable::NONE,
                    )
                    .ok()
                    .filter(|i| i.has_attribute("filesystem::free"))
                    .map(|i| {
                        (
                            i.attribute_uint64("filesystem::free"),
                            i.attribute_uint64("filesystem::size"),
                        )
                    });
                let git = loc
                    .path()
                    .filter(|p| want_git && !p.starts_with("/run/user"))
                    .and_then(|p| crate::git::status(&p));
                (space, git)
            })
            .await;
            let (Ok((space, git)), Some(me)) = (r, me.upgrade()) else {
                return;
            };
            if cancel.is_cancelled() {
                return;
            }
            me.free.replace(space);
            me.branch.replace(git.as_ref().map(|g| g.branch.clone()));
            for i in me.index.borrow().values() {
                let m = git
                    .as_ref()
                    .and_then(|g| g.marks.get(&i.data().name).copied());
                i.set_git(m);
            }
            me.window().selection_changed(&me);
        });
    }

    // ----------------------------------------------------------------- watching

    fn watch(self: &Rc<Self>, dir: &gio::File) {
        if let Some(m) = self.monitor_of(dir, false) {
            self.monitor.replace(Some(m));
        }
    }

    /// With `listed_only`, only changes to files already on screen matter.
    fn monitor_of(self: &Rc<Self>, dir: &gio::File, listed_only: bool) -> Option<gio::FileMonitor> {
        let m = dir
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            .ok()?;
        // The default holds repeat changes back for most of a second.
        m.set_rate_limit(50);
        let me = Rc::downgrade(self);
        m.connect_changed(move |_, f, other, ev| {
            let Some(me) = me.upgrade() else { return };
            if listed_only {
                let known = |f: &gio::File| me.index.borrow().contains_key(f.uri().as_str());
                if !known(f) && !other.is_some_and(known) {
                    return;
                }
            }
            if ev == gio::FileMonitorEvent::ChangesDoneHint
                && me.dirty.borrow().is_empty()
                && me.timer.get()
            {
                return;
            }
            let mut d = me.dirty.borrow_mut();
            d.insert(f.uri().into());
            if let Some(o) = other {
                d.insert(o.uri().into());
            }
            std::mem::drop(d);
            me.schedule();
        });
        Some(m)
    }

    /// Starred, Recent and tags list files from all over, so their folders are watched.
    fn watch_parents(self: &Rc<Self>) {
        let mut seen = HashSet::new();
        let folders: Vec<gio::File> = self
            .index
            .borrow()
            .values()
            .filter_map(|i| i.file().parent())
            .filter(|d| d.is_native() && seen.insert(d.uri().to_string()))
            .take(64)
            .collect();
        let also = folders
            .iter()
            .filter_map(|d| self.monitor_of(d, true))
            .collect();
        self.also.replace(also);
    }

    /// Git and free space, once for any number of changes close together.
    fn extras_soon(self: &Rc<Self>) {
        if self.extras_due.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(100), move || {
            if let Some(me) = me.upgrade() {
                me.extras_due.set(false);
                me.extras(me.cancel.borrow().clone());
            }
        });
    }

    /// Git marks change on a commit or a checkout, which the folder does not show.
    fn watch_git(self: &Rc<Self>) {
        let Some(path) = self.location().path().filter(|_| config::get(|s| s.git)) else {
            return;
        };
        let Some(git) = path
            .ancestors()
            .map(|d| d.join(".git"))
            .find(|d| d.is_dir())
        else {
            return;
        };
        let Ok(m) = gio::File::for_path(git)
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            return;
        };
        let me = Rc::downgrade(self);
        m.connect_changed(move |_, f, other, _| {
            // Lock files come and go while Git reads; only the real ones matter.
            let lock = |f: &gio::File| {
                f.basename()
                    .is_some_and(|n| n.extension().is_some_and(|e| e == "lock"))
            };
            if lock(f) && other.is_none_or(lock) {
                return;
            }
            if let Some(me) = me.upgrade() {
                me.extras_soon();
            }
        });
        self.also.borrow_mut().push(m);
    }

    fn schedule(self: &Rc<Self>) {
        if self.timer.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        // A single change shows at once. A stream of them, as during a big copy,
        // is taken in steps so the window stays smooth.
        let busy = self
            .synced
            .get()
            .is_some_and(|t| t.elapsed().as_millis() < 200);
        let wait = if busy { 150 } else { 30 };
        glib::timeout_add_local_once(std::time::Duration::from_millis(wait), move || {
            if let Some(me) = me.upgrade() {
                me.timer.set(false);
                me.sync();
            }
        });
    }

    /// Called after a job, for places that cannot report changes themselves.
    pub fn refresh_soon(self: &Rc<Self>) {
        self.dirty_all.set(true);
        self.schedule();
    }

    /// Brings the view in line with the disk without losing the selection or scroll.
    fn sync(self: &Rc<Self>) {
        if self.searching.get() {
            self.dirty.borrow_mut().clear();
            self.dirty_all.set(false);
            self.drop_missing();
            return;
        }
        // One read at a time, so an older answer never lands on top of a newer one.
        if self.syncing.get() {
            self.schedule();
            return;
        }
        self.synced.set(Some(std::time::Instant::now()));
        let loc = self.location();
        let changed: Vec<String> = self.dirty.borrow_mut().drain().collect();
        let all = self.dirty_all.replace(false) || changed.len() > 150 || is_virtual(&loc);
        if all && is_virtual(&loc) {
            // Small lists: reading them again is simplest.
            let keep: Vec<String> = self.selected().iter().map(|i| i.uri()).collect();
            self.want.replace(keep);
            self.load();
            self.window().live();
            return;
        }
        let me = Rc::downgrade(self);
        let cancel = self.cancel.borrow().clone();
        let here = loc.clone();
        self.syncing.set(true);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                if all {
                    let mut v = vec![];
                    let rx = item::read(here, gio::Cancellable::new());
                    while let Ok(b) = rx.recv_blocking() {
                        match b {
                            Ok(b) => {
                                v.extend(b.into_iter().map(|d| (d.file.uri().to_string(), Some(d))))
                            }
                            Err(e) => return Err(e.matches(gio::IOErrorEnum::NotFound)),
                        }
                    }
                    return Ok(v);
                }
                Ok(changed
                    .into_iter()
                    .filter(|u| !u.contains("/.~xorez-"))
                    .map(|u| {
                        let f = gio::File::for_uri(&u);
                        let d = if f.parent().is_some_and(|p| p.equal(&here)) {
                            Data::query(&f)
                        } else {
                            None
                        };
                        (u, d)
                    })
                    .collect::<Vec<_>>())
            })
            .await;
            let Some(me) = me.upgrade() else { return };
            me.syncing.set(false);
            let Ok(r) = r else { return };
            if cancel.is_cancelled() {
                return;
            }
            match r {
                Ok(v) => me.merge(v, all),
                Err(true) => me.leave_missing_folder(),
                Err(false) => {}
            }
        });
    }

    fn merge(self: &Rc<Self>, v: Vec<(String, Option<Data>)>, all: bool) {
        let here = self.location().uri().to_string();
        let mut gone: HashSet<String> = HashSet::new();
        if all {
            let seen: HashSet<&String> = v.iter().map(|(u, _)| u).collect();
            gone.extend(
                self.index
                    .borrow()
                    .keys()
                    .filter(|u| !seen.contains(u))
                    .cloned(),
            );
        }
        let mut new = vec![];
        for (u, d) in v {
            match d {
                Some(d) => {
                    let known = self.index.borrow().get(&u).cloned();
                    match known {
                        Some(i) => i.update(d),
                        None => new.push(d),
                    }
                }
                None if u == here => {
                    if !crate::ops::exists(&self.location()) {
                        self.leave_missing_folder();
                        return;
                    }
                }
                None => {
                    gone.insert(u);
                }
            }
        }
        self.remove(&gone);
        self.add(new);
        if self.order.borrow().iter().any(|l| l.0 != SortKey::Name) {
            self.sorter.changed(gtk::SorterChange::Different);
        }
        self.update_empty();
        self.apply_want();
        self.window().selection_changed(self);
        self.extras_soon();
        self.window().live();
    }

    fn remove(&self, gone: &HashSet<String>) {
        let had = {
            let mut ix = self.index.borrow_mut();
            gone.iter().filter(|u| ix.remove(*u).is_some()).count()
        };
        if had > 0 {
            self.store
                .retain(|o| !gone.contains(&o.downcast_ref::<Item>().unwrap().uri()));
        }
    }

    fn drop_missing(self: &Rc<Self>) {
        let uris: Vec<String> = self.index.borrow().keys().cloned().collect();
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                uris.into_iter()
                    .filter(|u| !crate::ops::exists(&gio::File::for_uri(u)))
                    .collect::<HashSet<_>>()
            })
            .await;
            if let (Ok(g), Some(me)) = (r, me.upgrade()) {
                me.remove(&g);
                me.update_empty();
                me.window().selection_changed(&me);
            }
        });
    }

    /// The open folder was deleted: go to the closest one that still exists.
    fn leave_missing_folder(self: &Rc<Self>) {
        let mut f = self.location();
        while let Some(p) = f.parent() {
            f = p;
            if crate::ops::exists(&f) {
                break;
            }
        }
        self.jump(f);
    }

    // ----------------------------------------------------------------- emptiness

    fn update_empty(&self) {
        if self.sel.n_items() > 0 {
            self.show_empty(None);
        } else if self.searching.get() || self.matcher.borrow().is_some() {
            self.show_empty(Some(("search", "Nothing found")));
        } else {
            let l = self.location();
            self.show_empty(Some(match l.uri_scheme().as_deref() {
                Some("trash") => ("trash-2", "The trash is empty"),
                Some("starred") => ("star", "Press Ctrl+B on a file to keep it here"),
                Some("recent") => ("clock", "No recent files"),
                Some("tag") => ("tag", "Nothing has this tag"),
                _ if self.store.n_items() > 0 => ("eye-off", "Only hidden files here"),
                _ => ("folder-open", "This folder is empty"),
            }));
        }
    }

    fn show_empty(&self, what: Option<(&str, &str)>) {
        while let Some(c) = self.empty.first_child() {
            self.empty.remove(&c);
        }
        self.empty.set_visible(what.is_some());
        if let Some((icon, text)) = what {
            let i = icons::image(icon);
            i.set_pixel_size(46);
            self.empty.append(&i);
            let l = gtk::Label::builder()
                .label(text)
                .wrap(true)
                .max_width_chars(46)
                .justify(gtk::Justification::Center)
                .build();
            self.empty.append(&l);
        }
    }

    // ----------------------------------------------------------------- selection

    pub fn selected(&self) -> Vec<Item> {
        let b = self.sel.selection();
        (0..b.size())
            .filter_map(|n| self.sel.item(b.nth(n as u32)).and_downcast())
            .collect()
    }
    pub fn files(&self) -> Vec<gio::File> {
        self.selected().iter().map(Item::file).collect()
    }
    pub fn all(&self) -> Vec<Item> {
        (0..self.sel.n_items())
            .filter_map(|i| self.sel.item(i).and_downcast())
            .collect()
    }
    pub fn select_where(&self, f: impl Fn(&Item) -> bool) -> usize {
        self.sel.unselect_all();
        let mut n = 0;
        for (i, it) in self.all().iter().enumerate() {
            if f(it) {
                self.sel.select_item(i as u32, false);
                n += 1;
            }
        }
        n
    }
    pub fn all_selected(&self) -> bool {
        let n = self.sel.n_items() as u64;
        n > 0 && self.sel.selection().size() == n
    }
    pub fn show_first_selected(&self) {
        let b = self.sel.selection();
        if !b.is_empty() {
            self.scroll_to(b.nth(0));
        }
    }
    pub fn invert(&self) {
        let old = self.sel.selection();
        let all = gtk::Bitset::new_range(0, self.sel.n_items());
        let new = all.copy();
        new.subtract(&old);
        self.sel.set_selection(&new, &all);
    }
    /// Moves the selection by one, for the quick look window.
    pub fn step(&self, by: i32) -> Option<Item> {
        let n = self.sel.n_items() as i32;
        if n == 0 {
            return None;
        }
        let b = self.sel.selection();
        let now = if b.is_empty() { 0 } else { b.nth(0) as i32 };
        let to = (now + by).clamp(0, n - 1) as u32;
        self.sel.select_item(to, true);
        self.scroll_to(to);
        self.sel.item(to).and_downcast()
    }
    pub fn touch_all(&self) {
        self.index.borrow().values().for_each(Item::touch);
    }

    // -------------------------------------------------------------------- views

    pub fn set_mode(self: &Rc<Self>, m: ViewMode) {
        self.mode.set(m);
        self.remember();
        self.apply_mode();
    }
    fn apply_mode(&self) {
        self.stack.set_visible_child_name(match self.mode.get() {
            ViewMode::Grid => "grid",
            ViewMode::Compact => "compact",
            ViewMode::List => "list",
        });
        // Views that are not on screen should not follow every change.
        let m = self.mode.get();
        self.grid
            .set_model((m == ViewMode::Grid).then_some(&self.sel));
        self.compact
            .set_model((m == ViewMode::Compact).then_some(&self.sel));
        self.columns
            .set_model((m == ViewMode::List).then_some(&self.sel));
    }
    /// Takes a view or an order without noting it down as a choice.
    pub fn put_mode(&self, m: ViewMode) {
        self.mode.set(m);
        self.apply_mode();
    }
    pub fn put_order(&self, order: Vec<Level>) {
        self.order.replace(order);
        self.apply_order();
    }
    /// The search box and every filter, as they are when first opened.
    pub fn reset_search(self: &Rc<Self>) {
        let f = &self.find;
        f.entry.set_text("");
        f.regex.set_active(false);
        f.scopes[usize::from(!is_virtual(&self.location()))].set_active(true);
        self.set_filters(Filters::default());
    }
    pub fn order(&self) -> Vec<Level> {
        self.order.borrow().clone()
    }
    pub fn set_order(self: &Rc<Self>, order: Vec<Level>) {
        self.order.replace(order);
        self.remember();
        self.apply_order();
    }
    /// Sorts again and puts the arrow on the header of the first level.
    fn apply_order(&self) {
        self.sorter.changed(gtk::SorterChange::Different);
        let first = self.order.borrow().first().copied();
        self.lock_sort.set(true);
        let col = first.and_then(|(k, _)| {
            let at = order::KEYS.iter().position(|x| *x == k)?;
            self.columns
                .columns()
                .item(at as u32)
                .and_downcast::<gtk::ColumnViewColumn>()
        });
        self.columns.sort_by_column(None, gtk::SortType::Ascending); // drops the old arrow
        self.columns.sort_by_column(
            col.as_ref(),
            if first.is_some_and(|(_, desc)| desc) {
                gtk::SortType::Descending
            } else {
                gtk::SortType::Ascending
            },
        );
        self.lock_sort.set(false);
    }
    pub fn refilter(&self) {
        self.filter.changed(gtk::FilterChange::Different);
        self.sorter.changed(gtk::SorterChange::Different);
        self.update_empty();
    }

    /// The last used view becomes the default, and each folder keeps its own.
    fn remember(&self) {
        let (mode, order) = (self.mode.get(), self.order());
        let u = self.location().uri().to_string();
        config::set(|s| {
            (s.view, s.order) = (mode, order.clone());
            s.views.insert(u, (mode, order));
            while s.views.len() > 400 {
                s.views.pop_first();
            }
        });
    }
    fn restore_folder_view(&self, loc: &gio::File) {
        let u = loc.uri().to_string();
        let (mode, order) = config::get(|s| s.views.get(&u).cloned()).unwrap_or_else(|| {
            let old = config::get(|s| s.folders.get(&u).map(|f| f.0));
            match loc.uri_scheme().as_deref() {
                Some("trash" | "recent") => {
                    (old.unwrap_or(ViewMode::List), vec![config::LATEST_FIRST])
                }
                _ => config::get(|s| (old.unwrap_or(s.view), s.order.clone())),
            }
        });
        // Files in the trash carry the date they were deleted.
        if let Some(c) = self
            .columns
            .columns()
            .item(3)
            .and_downcast::<gtk::ColumnViewColumn>()
        {
            c.set_title(Some(if loc.has_uri_scheme("trash") {
                "Deleted"
            } else {
                "Modified"
            }));
        }
        self.mode.set(mode);
        self.apply_mode();
        self.order.replace(order);
        self.apply_order();
    }

    pub fn build_views(self: &Rc<Self>) {
        let scale = config::get(|s| s.scale);
        let side = icon_side(GRID_ICON, scale);
        // GTK prepares thirty rows of the widest grid it may need, so allow only as
        // many columns as the largest screen can show.
        let screen = gdk::Display::default()
            .map(|d| {
                d.monitors()
                    .iter::<gdk::Monitor>()
                    .flatten()
                    .map(|m| m.geometry().width())
                    .max()
                    .unwrap_or(1920)
            })
            .unwrap_or(1920);
        self.grid
            .set_max_columns((screen / (side + 60)).clamp(3, 40) as u32);
        self.grid.set_factory(Some(&self.grid_factory(side)));
        self.compact.set_factory(Some(&self.row_factory(true)));
        // The name column draws the list's icons.
        if let Some(c) = self
            .columns
            .columns()
            .item(0)
            .and_downcast::<gtk::ColumnViewColumn>()
        {
            c.set_factory(Some(&self.row_factory(false)));
        }
        let single = config::get(|s| s.single_click);
        self.grid.set_single_click_activate(single);
        self.compact.set_single_click_activate(single);
        self.columns.set_single_click_activate(single);
        if self.columns.columns().n_items() == 0 {
            let cols: [(&str, i32, gtk::SignalListItemFactory); 5] = [
                ("Name", -1, self.row_factory(false)),
                (
                    "Size",
                    110,
                    self.text_factory(0.0, |d| {
                        if d.is_dir {
                            "–".into()
                        } else {
                            glib::format_size(d.size).into()
                        }
                    }),
                ),
                ("Type", 150, self.text_factory(0.0, Data::type_text)),
                (
                    "Modified",
                    170,
                    self.text_factory(0.0, |d| item::date(d.mtime)),
                ),
                (
                    "Created",
                    170,
                    self.text_factory(0.0, |d| match d.ctime {
                        0 => "–".into(),
                        t => item::date(t),
                    }),
                ),
            ];
            for (t, w, f) in cols {
                let c = gtk::ColumnViewColumn::new(Some(t), Some(f));
                c.set_resizable(true);
                if w > 0 {
                    c.set_fixed_width(w);
                } else {
                    c.set_expand(true);
                }
                // Clicking a header only needs a sorter to exist. The order itself
                // comes from `compare`, which keeps folders first.
                c.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
                self.columns.append_column(&c);
            }
        }
    }

    fn grid_factory(self: &Rc<Self>, side: i32) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let me = Rc::downgrade(self);
        f.connect_setup(move |_, o| {
            let li = o.downcast_ref::<gtk::ListItem>().unwrap();
            let b = gtk::Box::new(gtk::Orientation::Vertical, 7);
            b.add_css_class("cell");
            let img = gtk::Image::builder().pixel_size(side).build();
            let l = gtk::Label::builder()
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .lines(3)
                .ellipsize(pango::EllipsizeMode::Middle)
                .justify(gtk::Justification::Center)
                .max_width_chars(((side + 44) / 8).max(11))
                .width_chars(((side + 30) / 8).max(10))
                .valign(gtk::Align::Start)
                .build();
            b.append(&img);
            b.append(&l);
            b.append(&marks_row(gtk::Align::Center));
            li.set_child(Some(&b));
            if let Some(me) = me.upgrade() {
                me.wire(&b, li);
            }
        });
        self.bind(&f, side, |b, d| {
            let l = b
                .first_child()
                .and_then(|c| c.next_sibling())
                .and_downcast::<gtk::Label>()
                .unwrap();
            l.set_text(&d.name);
            // Only when the name may be cut short, or there is more to say.
            b.set_tooltip_text(
                match &d.note {
                    Some(n) => Some(format!("{}\n{n}", d.name)),
                    None => (d.name.chars().count() > 20).then(|| d.name.clone()),
                }
                .as_deref(),
            );
        });
        f
    }

    fn row_factory(self: &Rc<Self>, compact: bool) -> gtk::SignalListItemFactory {
        let side = icon_side(ROW_ICON, config::get(|s| s.scale));
        let f = gtk::SignalListItemFactory::new();
        let me = Rc::downgrade(self);
        f.connect_setup(move |_, o| {
            let li = o.downcast_ref::<gtk::ListItem>().unwrap();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            b.add_css_class("cell-row");
            let l = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::Middle)
                .build();
            if compact {
                l.set_width_chars(24);
                l.set_max_width_chars(24);
            }
            let note = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .hexpand(true)
                .build();
            note.add_css_class("mut");
            note.add_css_class("small");
            b.append(&gtk::Image::builder().pixel_size(side).build());
            b.append(&l);
            b.append(&note);
            b.append(&marks_row(gtk::Align::End));
            li.set_child(Some(&b));
            if let Some(me) = me.upgrade() {
                me.wire(&b, li);
            }
        });
        self.bind(&f, side, move |b, d| {
            let l = b
                .first_child()
                .and_then(|c| c.next_sibling())
                .and_downcast::<gtk::Label>()
                .unwrap();
            l.set_text(&d.name);
            let n = l.next_sibling().and_downcast::<gtk::Label>().unwrap();
            n.set_text(d.note.as_deref().unwrap_or(""));
            n.set_visible(!compact);
            b.set_tooltip_text(d.note.as_deref().or(compact.then_some(d.name.as_str())));
        });
        f
    }

    fn text_factory(
        self: &Rc<Self>,
        x: f32,
        text: impl Fn(&Data) -> String + 'static,
    ) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let me = Rc::downgrade(self);
        f.connect_setup(move |_, o| {
            let li = o.downcast_ref::<gtk::ListItem>().unwrap();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            b.add_css_class("cell-row");
            b.add_css_class("mut");
            b.append(
                &gtk::Label::builder()
                    .xalign(x)
                    .hexpand(true)
                    .ellipsize(pango::EllipsizeMode::End)
                    .build(),
            );
            li.set_child(Some(&b));
            if let Some(me) = me.upgrade() {
                me.wire(&b, li);
            }
        });
        self.bind(&f, 0, move |b, d| {
            b.first_child()
                .and_downcast::<gtk::Label>()
                .unwrap()
                .set_text(&text(d));
        });
        f
    }

    /// Fills a cell and keeps it right while it shows that item.
    fn bind(
        self: &Rc<Self>,
        f: &gtk::SignalListItemFactory,
        side: i32,
        fill: impl Fn(&gtk::Box, &Data) + 'static,
    ) {
        type Live = Rc<
            RefCell<HashMap<gtk::ListItem, (Item, glib::SignalHandlerId, glib::JoinHandle<()>)>>,
        >;
        let live: Live = Rc::default();
        let fill = Rc::new(fill);
        let l2 = live.clone();
        f.connect_bind(move |_, o| {
            let li = o.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(it), Some(b)) = (
                li.item().and_downcast::<Item>(),
                li.child().and_downcast::<gtk::Box>(),
            ) else {
                return;
            };
            let draw = {
                let (b, fill) = (b.downgrade(), fill.clone());
                move |it: &Item| {
                    let Some(b) = b.upgrade() else { return };
                    paint(&b, it, side);
                    fill(&b, &it.data());
                }
            };
            draw(&it);
            let id = it.connect_rev_notify(draw);
            let (path, mtime, kind, trashed) = {
                let d = it.data();
                (d.file.path(), d.mtime, d.kind, d.trashed.is_some())
            };
            let img = b.first_child().and_downcast::<gtk::Image>();
            let weak = it.downgrade();
            let job = glib::spawn_future_local(async move {
                let (Some(path), Some(img)) = (path, img) else {
                    return;
                };
                // Only this computer's own files: a slow server must not stall scrolling.
                if trashed
                    || !crate::thumbs::wanted(kind)
                    || !config::get(|s| s.thumbnails)
                    || path.starts_with("/run/user")
                {
                    return;
                }
                if let Some(t) = crate::thumbs::load(path, mtime).await {
                    if let Some(it) = weak.upgrade() {
                        let look = icons::Look {
                            texture: Some(t),
                            ..it.look()
                        };
                        img.set_paintable(Some(&FileIcon::new(look, side)));
                    }
                }
            });
            l2.borrow_mut().insert(li.clone(), (it, id, job));
        });
        f.connect_unbind(move |_, o| {
            let li = o.downcast_ref::<gtk::ListItem>().unwrap();
            if let Some((it, id, job)) = live.borrow_mut().remove(li) {
                it.disconnect(id);
                job.abort();
            }
        });
    }

    // ------------------------------------------------------------- mouse and drag

    fn wire(self: &Rc<Self>, cell: &gtk::Box, li: &gtk::ListItem) {
        let (me, l) = (Rc::downgrade(self), li.downgrade());
        let g = gtk::GestureClick::builder().button(0).build();
        g.connect_pressed(move |g, _, x, y| {
            let (Some(me), Some(l)) = (me.upgrade(), l.upgrade()) else {
                return;
            };
            me.window().activate_pane(&me);
            match g.current_button() {
                3 => {
                    if !l.is_selected() {
                        me.sel.select_item(l.position(), true);
                    }
                    g.set_state(gtk::EventSequenceState::Claimed);
                    let w = g.widget().unwrap();
                    if let Some(p) =
                        w.compute_point(&me.root, &gtk::graphene::Point::new(x as f32, y as f32))
                    {
                        me.popup(p.x() as f64, p.y() as f64, true);
                    }
                }
                2 => {
                    if let Some(i) = l.item().and_downcast::<Item>().filter(|i| i.data().is_dir) {
                        g.set_state(gtk::EventSequenceState::Claimed);
                        me.window().new_tab(i.file(), false);
                    }
                }
                _ => {}
            }
        });
        cell.add_controller(g);

        let d = gtk::DragSource::builder()
            .actions(gdk::DragAction::COPY | gdk::DragAction::MOVE | gdk::DragAction::LINK)
            .build();
        let (me, l) = (Rc::downgrade(self), li.downgrade());
        d.connect_prepare(move |s, _, _| {
            let (me, l) = (me.upgrade()?, l.upgrade()?);
            if !l.is_selected() {
                me.sel.select_item(l.position(), true);
            }
            let items = me.selected();
            let first = items.first()?;
            if first.data().trashed.is_some() {
                return None;
            }
            s.set_icon(Some(&FileIcon::new(first.look(), 56)), 20, 20);
            me.rubberband(false);
            Some(gdk::ContentProvider::for_value(
                &gdk::FileList::from_array(&me.files()).to_value(),
            ))
        });
        // The same movement would also start a selection box, which never ends
        // once the drag has taken over the pointer.
        let me = Rc::downgrade(self);
        d.connect_drag_end(move |_, _, _| {
            if let Some(me) = me.upgrade() {
                me.rubberband(true);
            }
        });
        cell.add_controller(d);

        let (me, l) = (Rc::downgrade(self), li.downgrade());
        let target = move || -> Option<(Rc<Window>, gio::File)> {
            let me = me.upgrade()?;
            let i = l.upgrade()?.item().and_downcast::<Item>()?;
            let ok = i.data().is_dir && i.data().trashed.is_none();
            ok.then(|| (me.window(), i.file()))
        };
        add_drop(cell, target);
    }

    fn connect(self: &Rc<Self>) {
        for v in [&self.grid, &self.compact] {
            let me = Rc::downgrade(self);
            v.connect_activate(move |_, _| {
                if let Some(me) = me.upgrade() {
                    me.window().activate_pane(&me);
                    me.window().run("open");
                }
            });
        }
        let me = Rc::downgrade(self);
        self.columns.connect_activate(move |_, _| {
            if let Some(me) = me.upgrade() {
                me.window().activate_pane(&me);
                me.window().run("open");
            }
        });
        let me = Rc::downgrade(self);
        self.sel.connect_selection_changed(move |_, _, _| {
            if let Some(me) = me.upgrade() {
                me.window().selection_changed(&me);
            }
        });
        if let Some(s) = self
            .columns
            .sorter()
            .and_downcast::<gtk::ColumnViewSorter>()
        {
            let me = Rc::downgrade(self);
            s.connect_changed(move |s, _| {
                let Some(me) = me.upgrade().filter(|m| !m.lock_sort.get()) else {
                    return;
                };
                let Some(c) = s.primary_sort_column() else {
                    return;
                };
                let key = match c.title().as_deref() {
                    Some("Size") => SortKey::Size,
                    Some("Type") => SortKey::Type,
                    Some("Modified" | "Deleted") => SortKey::Modified,
                    Some("Created") => SortKey::Created,
                    _ => SortKey::Name,
                };
                let desc = s.primary_sort_order() == gtk::SortType::Descending;
                me.order.replace(vec![(key, desc)]);
                me.remember();
                me.sorter.changed(gtk::SorterChange::Different);
            });
        }

        // The empty part of the folder.
        let g = gtk::GestureClick::builder().button(0).build();
        let me = Rc::downgrade(self);
        g.connect_pressed(move |g, _, x, y| {
            let Some(me) = me.upgrade() else { return };
            me.window().activate_pane(&me);
            match g.current_button() {
                3 => {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    me.sel.unselect_all();
                    if let Some(p) = me
                        .stack
                        .compute_point(&me.root, &gtk::graphene::Point::new(x as f32, y as f32))
                    {
                        me.popup(p.x() as f64, p.y() as f64, false);
                    }
                }
                8 => me.go_back(),
                9 => me.go_forward(),
                1 if me.is_empty_at(x, y) => {
                    let keep = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                    if !g.current_event_state().intersects(keep) {
                        me.sel.unselect_all();
                    }
                    // A search with something in it stays, since its results are on screen.
                    if me.find.bar.reveals_child() && me.query_is_blank() {
                        me.close_find();
                    }
                    me.focus();
                    gtk::prelude::GtkWindowExt::set_focus_visible(&me.window().win, false);
                }
                _ => {}
            }
        });
        self.stack.add_controller(g);
        let me = Rc::downgrade(self);
        add_drop(&self.stack, move || {
            let me = me.upgrade()?;
            let l = me.location();
            (l.uri_scheme().as_deref() == Some("trash") || !is_virtual(&l))
                .then(|| (me.window(), l))
        });

        // Ctrl and the wheel change the icon size.
        let sc = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        sc.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = Rc::downgrade(self);
        sc.connect_scroll(move |c, _, dy| {
            if !c
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            if let Some(me) = me.upgrade() {
                me.window()
                    .run(if dy < 0.0 { "zoom-in" } else { "zoom-out" });
            }
            glib::Propagation::Stop
        });
        self.stack.add_controller(sc);

        let fc = gtk::EventControllerFocus::new();
        let me = Rc::downgrade(self);
        fc.connect_enter(move |_| {
            if let Some(me) = me.upgrade() {
                me.window().activate_pane(&me);
            }
        });
        self.root.add_controller(fc);

        // Keys that text fields also use only count while the files have the focus.
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        for c in super::commands::COMMANDS {
            for k in c
                .keys
                .iter()
                .filter(|k| super::commands::PLAIN_KEYS.contains(k))
            {
                let me = Rc::downgrade(self);
                let act = gtk::CallbackAction::new(move |_, _| {
                    if let Some(me) = me.upgrade() {
                        me.window().activate_pane(&me);
                        me.window().run(c.action);
                    }
                    glib::Propagation::Stop
                });
                keys.add_shortcut(gtk::Shortcut::new(
                    gtk::ShortcutTrigger::parse_string(k),
                    Some(act),
                ));
            }
        }
        let me = Rc::downgrade(self);
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(me) = me.upgrade() {
                    let has = !me.sel.selection().is_empty();
                    me.popup(
                        me.root.width() as f64 / 3.0,
                        me.root.height() as f64 / 3.0,
                        has,
                    );
                }
                glib::Propagation::Stop
            })),
        ));
        // Escape lets go of things one at a time: first the selection, then the search.
        let me = Rc::downgrade(self);
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(move |_, _| {
                let Some(me) = me.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if !me.sel.selection().is_empty() {
                    me.sel.unselect_all();
                } else if me.find.bar.reveals_child() {
                    me.close_find();
                    me.focus();
                } else {
                    return glib::Propagation::Proceed;
                }
                glib::Propagation::Stop
            })),
        ));
        self.stack.add_controller(keys);
        let bar = gtk::ShortcutController::new();
        let me = Rc::downgrade(self);
        bar.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(me) = me.upgrade() {
                    me.close_find();
                    me.focus();
                }
                glib::Propagation::Stop
            })),
        ));
        self.find.bar.add_controller(bar);

        // Searching.
        let f = &self.find;
        f.entry.set_key_capture_widget(Some(&self.stack));
        f.entry.set_search_delay(140);
        let me = Rc::downgrade(self);
        f.entry.connect_search_started(move |_| {
            if let Some(me) = me.upgrade() {
                me.find.bar.set_reveal_child(true);
                me.window().sync();
            }
        });
        let again = |me: &Weak<Self>| {
            let me = me.clone();
            move || {
                if let Some(me) = me.upgrade() {
                    me.query_changed();
                }
            }
        };
        let w = Rc::downgrade(self);
        let r = again(&w);
        f.entry.connect_search_changed(move |_| r());
        for b in f.scopes.iter().chain([&f.regex]) {
            let r = again(&w);
            b.connect_toggled(move |b| {
                if b.is_active() || b.label().as_deref() == Some("Regex") {
                    r()
                }
            });
        }
        super::filters::wire(self);
        let me = w.clone();
        f.entry.connect_stop_search(move |_| {
            if let Some(me) = me.upgrade() {
                me.close_find();
                me.focus();
            }
        });
        let me = w.clone();
        f.entry.connect_activate(move |_| {
            if let Some(me) = me.upgrade().filter(|m| m.sel.n_items() > 0) {
                if me.sel.selection().is_empty() {
                    me.sel.select_item(0, true);
                }
                me.focus();
                if me.sel.n_items() == 1 {
                    me.window().run("open");
                }
            }
        });
        let kc = gtk::EventControllerKey::new();
        kc.connect_key_pressed(move |_, k, _, _| {
            let Some(me) = w.upgrade().filter(|_| k == gdk::Key::Down) else {
                return glib::Propagation::Proceed;
            };
            if me.sel.n_items() > 0 && me.sel.selection().is_empty() {
                me.sel.select_item(0, true);
            }
            me.focus();
            glib::Propagation::Stop
        });
        f.entry.add_controller(kc);
    }

    // ------------------------------------------------------------------ searching

    /// The search button and Ctrl+F: open it, or close it when there is nothing in it.
    pub fn toggle_find(self: &Rc<Self>) {
        if self.find.bar.reveals_child() && self.query_is_blank() {
            self.close_find();
            self.focus();
        } else {
            self.open_find();
        }
    }
    pub fn finding(&self) -> bool {
        self.find.bar.reveals_child()
    }

    fn query_is_blank(&self) -> bool {
        let f = &self.find;
        f.entry.text().trim().is_empty() && f.chosen.borrow().is_blank()
    }

    /// Runs the search again, after hidden files, stars or tags changed.
    pub fn search_again(self: &Rc<Self>) {
        if self.searching.get() || self.matcher.borrow().is_some() {
            self.query_changed();
        }
    }

    pub fn filters(&self) -> Filters {
        self.find.chosen.borrow().clone()
    }

    /// Takes new filters, shows them on the buttons and searches with them.
    pub fn set_filters(self: &Rc<Self>, f: Filters) {
        self.find.chosen.replace(f);
        self.show_filters();
        self.query_changed();
    }

    fn show_filters(&self) {
        let f = &self.find;
        let c = f.chosen.borrow();
        let few = |names: Vec<String>, none: &str, many: &str| match names.len() {
            0 => none.to_string(),
            1 | 2 => names.join(", "),
            n => format!("{n} {many}"),
        };
        let date = match (c.when, c.stamp) {
            (When::Any, _) => "Any time".into(),
            (w, Stamp::Changed) => w.describe(),
            (w, Stamp::Created) => format!("Created: {}", w.describe()),
        };
        for (button, text, on) in [
            (
                &f.marks,
                few(c.picks.mark_names(), "Any tag", "marks"),
                c.picks.by_mark(),
            ),
            (
                &f.kind,
                few(c.picks.type_names(), "Any type", "types"),
                c.picks.by_type(),
            ),
            (&f.date, date, c.when != When::Any),
            (&f.size, c.size.describe(), c.size.rule != SizeRule::Any),
        ] {
            button.set_label(&text);
            if on {
                button.add_css_class("on");
            } else {
                button.remove_css_class("on");
            }
        }
    }

    /// The four filter buttons, in the order they are shown.
    pub fn filter_buttons(&self) -> [gtk::MenuButton; 4] {
        let f = &self.find;
        [&f.marks, &f.kind, &f.date, &f.size].map(Clone::clone)
    }
    pub fn clear_button(&self) -> gtk::Button {
        self.find.clear.clone()
    }

    /// Keeps the filter right when a tag is deleted or renamed.
    pub fn refresh_marks(self: &Rc<Self>, renamed: Option<(&str, &str)>) {
        let mut c = self.filters();
        let known = config::marks(|m| m.list.clone());
        for name in &mut c.picks.tags {
            if let Some((_, new)) = renamed.filter(|(old, _)| old == name) {
                *name = new.to_string();
            }
        }
        c.picks.tags.retain(|n| known.iter().any(|t| t.name == *n));
        if c != self.filters() {
            self.set_filters(c);
        }
    }

    /// True where no file, header or scrollbar is.
    fn is_empty_at(&self, x: f64, y: f64) -> bool {
        let mut w = self.stack.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(i) = w {
            if i == *self.stack.upcast_ref::<gtk::Widget>() {
                return true;
            }
            if matches!(
                i.css_name().as_str(),
                "child" | "row" | "header" | "scrollbar" | "button"
            ) {
                return false;
            }
            w = i.parent();
        }
        true
    }

    pub fn open_find(&self) {
        self.find.bar.set_reveal_child(true);
        if self.find.entry.text().is_empty() {
            self.find.scopes[if is_virtual(&self.location()) { 0 } else { 1 }].set_active(true);
        }
        self.find.entry.grab_focus();
    }

    pub fn close_find(self: &Rc<Self>) {
        if !self.find.bar.reveals_child()
            && self.matcher.borrow().is_none()
            && !self.searching.get()
        {
            return;
        }
        let f = &self.find;
        f.bar.set_reveal_child(false);
        f.entry.set_text("");
        f.regex.set_active(false);
        f.chosen.replace(Filters::default());
        self.show_filters();
        f.scopes[0].set_active(true);
        self.end_search();
        self.window().sync();
    }

    fn end_search(self: &Rc<Self>) {
        if let Some(d) = self.debounce.take() {
            d.remove();
        }
        self.matcher.replace(None);
        if self.searching.get() {
            self.load();
        } else {
            self.refilter();
        }
    }

    fn query_changed(self: &Rc<Self>) {
        let f = &self.find;
        if !f.bar.reveals_child() {
            return;
        }
        let scope = if f.scopes[1].is_active() {
            Scope::Deep
        } else if f.scopes[2].is_active() {
            Scope::Contents
        } else {
            Scope::Here
        };
        let c = f.chosen.borrow().clone();
        // Checked when they were chosen; a date can only have moved since.
        let when = c.when.range(filter::today()).ok().flatten();
        let q = Query {
            text: f.entry.text().trim().into(),
            regex: f.regex.is_active(),
            contents: scope == Scope::Contents,
            hidden: config::get(|s| s.hidden),
            marks: if c.picks.by_mark() {
                config::marks(Clone::clone)
            } else {
                Default::default()
            },
            picks: c.picks.clone(),
            when: when.map(|(from, to)| (c.stamp, from, to)),
            size: c.size.range().ok().flatten(),
        };
        if q.text.is_empty() && (c.is_blank() || scope == Scope::Contents) {
            self.end_search();
            return;
        }
        let m = match Matcher::new(&q) {
            Ok(m) => {
                f.entry.remove_css_class("error");
                m
            }
            Err(_) => {
                f.entry.add_css_class("error");
                return;
            }
        };
        let root = self
            .location()
            .path()
            .filter(|_| !is_virtual(&self.location()));
        if scope == Scope::Here || root.is_none() {
            if self.searching.get() {
                self.load();
            }
            self.matcher.replace(Some(m));
            self.refilter();
            return;
        }
        self.matcher.replace(None);
        if let Some(d) = self.debounce.take() {
            d.remove();
        }
        let me = Rc::downgrade(self);
        let mut hold = Some((root.unwrap(), m));
        self.debounce.replace(Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(160),
            move || {
                if let (Some(me), Some((r, m))) = (me.upgrade(), hold.take()) {
                    me.debounce.replace(None);
                    me.search(r, m);
                }
            },
        )));
    }

    fn search(self: &Rc<Self>, root: std::path::PathBuf, m: Matcher) {
        let cancel = self.fresh_cancel();
        self.searching.set(true);
        self.index.borrow_mut().clear();
        self.store.remove_all();
        self.show_empty(None);
        self.spinner.set_visible(true);
        self.spinner.start();
        let (tx, rx) = async_channel::bounded::<Vec<crate::search::Hit>>(64);
        let (tx2, rx2) = async_channel::bounded::<Vec<Data>>(64);
        let (c, r) = (cancel.clone(), root.clone());
        std::thread::spawn(move || crate::search::search(&r, m, &c, &tx));
        let c = cancel.clone();
        std::thread::spawn(move || {
            while let Ok(b) = rx.recv_blocking() {
                let v = b
                    .into_iter()
                    .filter_map(|h| {
                        let mut d = Data::query(&gio::File::for_path(&h.path))?;
                        let rel = h
                            .path
                            .parent()?
                            .strip_prefix(&root)
                            .ok()?
                            .display()
                            .to_string();
                        d.note = Some(match (h.note, rel.is_empty()) {
                            (Some(n), true) => n,
                            (Some(n), false) => format!("{rel}  {n}"),
                            (None, true) => String::new(),
                            (None, false) => rel,
                        });
                        Some(d)
                    })
                    .collect();
                if c.is_cancelled() || tx2.send_blocking(v).is_err() {
                    return;
                }
            }
        });
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(b) = rx2.recv().await {
                let Some(me) = me.upgrade().filter(|_| !cancel.is_cancelled()) else {
                    return;
                };
                me.add(b);
                me.window().selection_changed(&me);
                if me.store.n_items() as usize > MAX_HITS {
                    cancel.cancel();
                    me.loaded();
                    me.window()
                        .toast("Showing the first 20,000 results. Add a word to narrow them.");
                    return;
                }
            }
            if let Some(me) = me.upgrade().filter(|_| !cancel.is_cancelled()) {
                me.loaded();
            }
        });
    }

    // --------------------------------------------------------------- context menu

    fn popup(self: &Rc<Self>, x: f64, y: f64, on_item: bool) {
        let w = self.window();
        w.activate_pane(self);
        if let Some(m) = self.menu.take() {
            m.unparent();
        }
        let model = w.context_menu(self, on_item);
        let m = gtk::PopoverMenu::from_model_full(&model, gtk::PopoverMenuFlags::NESTED);
        for (id, row) in w.take_menu_rows() {
            place_row(m.upcast_ref(), &row, &id);
        }
        m.set_has_arrow(false);
        m.set_halign(gtk::Align::Start);
        m.set_parent(&self.root);
        m.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        m.popup();
        self.menu.replace(Some(m));
    }

    /// The cell showing the first selected item, to place the rename box at.
    pub fn anchor(&self) -> (gtk::Widget, gdk::Rectangle) {
        let root: gtk::Widget = self.root.clone().upcast();
        let mid = gdk::Rectangle::new(root.width() / 2, root.height() / 3, 1, 1);
        let Some(f) = self
            .root
            .root()
            .and_then(|r| r.focus())
            .filter(|f| f.is_ancestor(&self.stack))
        else {
            return (root, mid);
        };
        match f.compute_bounds(&root) {
            Some(b)
                if b.height() < 400.0
                    && b.y() >= 0.0
                    && (b.y() + b.height()) < root.height() as f32 + 40.0 =>
            {
                let x = if self.mode.get() == ViewMode::List {
                    b.x() as i32 + 160
                } else {
                    (b.x() + b.width() / 2.0) as i32
                };
                (
                    root,
                    gdk::Rectangle::new(x, b.y() as i32, 1, b.height() as i32),
                )
            }
            _ => (root, mid),
        }
    }

    fn rubberband(&self, on: bool) {
        self.grid.set_enable_rubberband(on);
        self.compact.set_enable_rubberband(on);
        self.columns.set_enable_rubberband(on);
    }

    pub fn set_split(&self, split: bool, active: bool) {
        self.title.set_visible(split);
        for (c, on) in [("split", split), ("active", split && active)] {
            if on {
                self.root.add_css_class(c)
            } else {
                self.root.remove_css_class(c)
            }
        }
    }

    pub fn close(&self) {
        self.cancel.borrow().cancel();
        if let Some(m) = self.monitor.take() {
            m.cancel();
        }
        self.also.take().iter().for_each(|m| {
            m.cancel();
        });
        if let Some(id) = self.recent.take() {
            gtk::RecentManager::default().disconnect(id);
        }
        if let Some(m) = self.menu.take() {
            m.unparent();
        }
    }
}

impl Matcher {
    fn item(&self, d: &Data) -> bool {
        self.name(&d.name)
            && self.marked(&d.file.uri())
            && self.facts(
                &d.name,
                d.kind,
                d.is_dir,
                d.size,
                (d.mtime, order::created(d)),
            )
    }
}

fn marks_row(align: gtk::Align) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    b.set_halign(align);
    b.set_valign(gtk::Align::Center);
    b
}

fn paint(b: &gtk::Box, it: &Item, side: i32) {
    if let Some(img) = b.first_child().and_downcast::<gtk::Image>() {
        let mut look = it.look();
        {
            let d = it.data();
            if let Some(p) = d
                .file
                .path()
                .filter(|_| crate::thumbs::wanted(d.kind) && config::get(|s| s.thumbnails))
            {
                look.texture = crate::thumbs::cached(&p, d.mtime).flatten();
            }
        }
        img.set_paintable(Some(&FileIcon::new(look, side)));
        let row = b.last_child().and_downcast::<gtk::Box>().unwrap();
        while let Some(c) = row.first_child() {
            row.remove(&c);
        }
        let uri = it.uri();
        if config::marks(|m| m.starred.contains(&uri)) {
            let s = icons::image("star");
            s.set_pixel_size(13);
            s.add_css_class("starred");
            s.set_tooltip_text(Some("Starred"));
            row.append(&s);
        }
        for t in it.tags() {
            row.append(&dot(&t));
        }
        if let Some(g) = it.git() {
            let l = gtk::Label::new(Some(&g.to_string()));
            l.add_css_class("git");
            l.add_css_class(match g {
                '?' => "Q",
                '!' => "X",
                'A' => "A",
                'D' => "D",
                _ => "M",
            });
            row.append(&l);
        }
        row.set_visible(row.first_child().is_some());
    }
    let cut = super::clipboard::is_cut(&it.uri());
    let faded = cut || it.data().hidden;
    for (c, on) in [("cut", cut), ("dim", faded && !cut)] {
        if on {
            b.add_css_class(c)
        } else {
            b.remove_css_class(c)
        }
    }
}

pub fn dot(tag: &str) -> gtk::Widget {
    swatch(&config::tag_color(tag), tag)
}

pub fn swatch(color: &str, tag: &str) -> gtk::Widget {
    let c = icons::rgba(color);
    let d = gtk::DrawingArea::builder()
        .content_width(9)
        .content_height(9)
        .valign(gtk::Align::Center)
        .tooltip_text(tag)
        .build();
    d.set_draw_func(move |_, cr, w, h| {
        cr.set_source_rgb(c.red() as f64, c.green() as f64, c.blue() as f64);
        cr.arc(
            w as f64 / 2.0,
            h as f64 / 2.0,
            4.5,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill();
    });
    d.upcast()
}

fn place(f: &gio::File, home: &std::path::Path) -> Option<String> {
    let p = f.path()?;
    let d = p.parent()?;
    Some(match d.strip_prefix(home) {
        Ok(r) if r.as_os_str().is_empty() => "~".into(),
        Ok(r) => format!("~/{}", r.display()),
        _ => d.display().to_string(),
    })
}

/// Lets files be dropped on a widget. `target` says where they would go.
pub fn add_drop(
    w: &impl IsA<gtk::Widget>,
    target: impl Fn() -> Option<(Rc<Window>, gio::File)> + 'static,
) {
    let t = gtk::DropTarget::new(
        gdk::FileList::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE | gdk::DragAction::LINK,
    );
    t.set_preload(true);
    let target = Rc::new(target);
    let choose = {
        let target = target.clone();
        move |t: &gtk::DropTarget| -> gdk::DragAction {
            let Some((_, dest)) = target() else {
                return gdk::DragAction::empty();
            };
            let offered = t
                .current_drop()
                .map_or(gdk::DragAction::COPY, |d| d.actions());
            // With a modifier held only that one action is offered.
            for a in [
                gdk::DragAction::COPY,
                gdk::DragAction::MOVE,
                gdk::DragAction::LINK,
            ] {
                if offered == a {
                    return a;
                }
            }
            let files = t
                .value_as::<gdk::FileList>()
                .map(|l| l.files())
                .unwrap_or_default();
            if files.iter().any(|f| f.equal(&dest)) {
                return gdk::DragAction::empty();
            }
            // Same drive moves, another drive copies, like every file manager.
            if files.iter().all(|f| same_drive(f, &dest)) {
                gdk::DragAction::MOVE
            } else {
                gdk::DragAction::COPY
            }
        }
    };
    let c = Rc::new(choose);
    let c2 = c.clone();
    let mark = |w: &gtk::Widget, on: bool| {
        if on {
            w.add_css_class("droptarget")
        } else {
            w.remove_css_class("droptarget")
        }
    };
    t.connect_enter(move |t, _, _| {
        let a = c2(t);
        if let Some(w) = t
            .widget()
            .filter(|w| !a.is_empty() && !w.is::<gtk::Stack>())
        {
            mark(&w, true);
        }
        a
    });
    let c3 = c.clone();
    t.connect_motion(move |t, _, _| c3(t));
    t.connect_leave(move |t| {
        if let Some(w) = t.widget() {
            mark(&w, false);
        }
    });
    t.connect_drop(move |t, v, _, _| {
        if let Some(w) = t.widget() {
            mark(&w, false);
        }
        let a = c(t);
        let (Some((win, dest)), Ok(l)) = (target(), v.get::<gdk::FileList>()) else {
            return false;
        };
        if a.is_empty() {
            return false;
        }
        win.drop_files(l.files(), dest, a)
    });
    w.add_controller(t);
}

fn same_drive(a: &gio::File, b: &gio::File) -> bool {
    use std::os::unix::fs::MetadataExt;
    if b.uri_scheme().as_deref() == Some("trash") {
        return true;
    }
    match (a.path(), b.path()) {
        (Some(a), Some(b)) => match (std::fs::symlink_metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        },
        _ => a.uri_scheme() == b.uri_scheme(),
    }
}

pub fn is_archive(d: &Data) -> bool {
    d.kind == Kind::Archive && d.file.path().is_some_and(|p| crate::archive::supported(&p))
}

/// Puts a widget in the menu that has a slot for it. A flyout menu is a popover of
/// its own, so the slot may be further down.
pub fn place_row(at: &gtk::Widget, row: &gtk::Widget, id: &str) -> bool {
    if let Some(m) = at.downcast_ref::<gtk::PopoverMenu>() {
        if m.add_child(row, id) {
            return true;
        }
    }
    let mut next = at.first_child();
    while let Some(c) = next {
        if place_row(&c, row, id) {
            return true;
        }
        next = c.next_sibling();
    }
    false
}
