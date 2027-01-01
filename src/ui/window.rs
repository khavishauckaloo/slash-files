//! The window: tabs, panes, commands and running jobs.

use super::commands::{self, COMMANDS};
use super::item::Item;
use super::notify::{self, Tone};
use super::pane::{self, Pane};
use super::pathbar::PathBar;
use super::sidebar::Sidebar;
use super::terminal::Terminal;
use super::{clipboard, dialogs, filters, icons, palette, prefs, preview, props, tags, tools};
use crate::config::{self, Level, ViewMode, LATEST_FIRST};
use crate::filter::Picks;
use crate::kinds::Kind;
use crate::ops::{self, Action, Answer, Conflict, Control};
use crate::order;
use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::Ordering;
use std::sync::Arc;

struct Tab {
    page: adw::TabPage,
    paned: gtk::Paned,
    panes: RefCell<Vec<Rc<Pane>>>,
    active: Cell<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    New,
    Undo,
    Redo,
}

thread_local! {
    static UNDO: RefCell<Vec<Action>> = RefCell::default();
    static REDO: RefCell<Vec<Action>> = RefCell::default();
    /// Changes each time what Undo would do changes.
    static UNDO_STAMP: Cell<u64> = const { Cell::new(0) };
    static RUNNING: Cell<usize> = const { Cell::new(0) };
    static WINDOWS: RefCell<Vec<Rc<Window>>> = RefCell::default();
}

fn is_image(d: &crate::ui::item::Data) -> bool {
    !d.is_dir && d.name.to_ascii_lowercase().ends_with(".iso")
}

pub struct Window {
    pub win: adw::ApplicationWindow,
    app: adw::Application,
    view: adw::TabView,
    tabs: RefCell<Vec<Rc<Tab>>>,
    closed: RefCell<Vec<gio::File>>,
    visited: RefCell<Vec<gio::File>>,
    toasts: adw::ToastOverlay,
    last_toast: RefCell<Option<adw::Toast>>,
    path: Rc<PathBar>,
    side: RefCell<Option<Rc<Sidebar>>>,
    side_box: gtk::Box,
    preview_scroll: gtk::ScrolledWindow,
    preview: gtk::Box,
    preview_timer: RefCell<Option<glib::SourceId>>,
    term: RefCell<Option<Rc<Terminal>>>,
    term_split: gtk::Paned,
    jobs: gtk::Box,
    status: gtk::Label,
    /// Says in the status bar what the folder is sorted by.
    sorted: gtk::Label,
    space: gtk::Label,
    branch: gtk::Label,
    modes: [gtk::ToggleButton; 3],
    actions: RefCell<Vec<(&'static str, gio::SimpleAction)>>,
    radios: RefCell<Vec<(&'static str, gio::SimpleAction)>>,
    /// Buttons that light up while their command is on.
    lit: Vec<(&'static str, gtk::Button)>,
    all_btn: gtk::Button,
    /// Opens the Select panel, and Sort, which the menu points to as well.
    pub pick_btn: gtk::Button,
    pub sort_btn: gtk::Button,
    /// What was last saved in the Select panel.
    pub picked: RefCell<Picks>,
    /// The icon size before the zooming going on now, and when it last moved.
    zoomed: Cell<Option<(u32, std::time::Instant)>>,
    tag_hooks: RefCell<Vec<(u32, Hook)>>,
    menu_rows: RefCell<Vec<(String, gtk::Widget)>>,
    ready: Cell<bool>,
}

/// Run when a tag changes.
type Hook = Rc<dyn Fn()>;

fn quote(s: &str) -> String {
    glib::shell_quote(s).to_string_lossy().into_owned()
}

impl Window {
    pub fn open(app: &adw::Application, start: Vec<gio::File>) -> Rc<Self> {
        let s = config::get(Clone::clone);
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("Xorez Files")
            .default_width(s.width)
            .default_height(s.height)
            .width_request(480)
            .height_request(360)
            .icon_name(crate::APP_ID)
            .build();
        win.add_css_class("xorez");
        if s.maximized {
            win.maximize();
        }

        let me = Rc::new_cyclic(|weak: &Weak<Window>| {
            let cmd_button = |action: &'static str| {
                let c = commands::get(action);
                let b = icons::button(c.icon, &commands::tip(action, c.label));
                b.set_action_name(Some(&format!("win.{action}")));
                b
            };
            // Top bar
            let lit =
                ["sidebar", "find", "split", "preview", "terminal"].map(|n| (n, cmd_button(n)));
            let [side_btn, find_btn, split_btn, prev_btn, term_btn] =
                [0, 1, 2, 3, 4].map(|i| lit[i].1.clone());
            let path = PathBar::new(weak.clone());
            let modes = [
                ("layout-grid", "view-grid", "Grid"),
                ("list", "view-list", "List"),
                ("rows-3", "view-compact", "Compact"),
            ]
            .map(|(i, a, t)| {
                let b = gtk::ToggleButton::builder()
                    .child(&icons::image(i))
                    .tooltip_text(commands::tip(a, t))
                    .build();
                b.add_css_class("flat");
                b
            });
            let views = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            views.add_css_class("views");
            views.set_valign(gtk::Align::Center);
            for (i, b) in modes.iter().enumerate() {
                if i > 0 {
                    b.set_group(Some(&modes[0]));
                }
                let w = weak.clone();
                b.connect_clicked(move |_| {
                    if let Some(w) = w.upgrade() {
                        w.pane()
                            .set_mode([ViewMode::Grid, ViewMode::List, ViewMode::Compact][i]);
                        w.pane().focus();
                    }
                });
                views.append(b);
            }
            let menu = gtk::MenuButton::builder()
                .child(&icons::image("menu"))
                .tooltip_text("Menu")
                .build();
            // Built each time it opens, so new tags are in it.
            menu.connect_active_notify(|b| b.set_has_tooltip(!b.is_active()));
            let w = weak.clone();
            menu.set_create_popup_func(move |b| {
                let Some(w) = w.upgrade() else { return };
                b.set_menu_model(Some(&w.main_menu()));
                if let Some(p) = b.popover() {
                    for (id, row) in w.take_menu_rows() {
                        pane::place_row(p.upcast_ref(), &row, &id);
                    }
                    pane::place_row(p.upcast_ref(), filters::zoom_row(&w).upcast_ref(), "zoom");
                }
            });
            menu.add_css_class("flat");
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            top.add_css_class("topbar");
            let start = gtk::WindowControls::builder()
                .side(gtk::PackType::Start)
                .valign(gtk::Align::Center)
                .build();
            let end = gtk::WindowControls::builder()
                .side(gtk::PackType::End)
                .valign(gtk::Align::Center)
                .build();
            start.set_visible(!start.is_empty());
            top.append(&start);
            for b in [
                &side_btn,
                &cmd_button("back"),
                &cmd_button("forward"),
                &cmd_button("up"),
            ] {
                top.append(b);
            }
            top.append(&path.root);
            top.append(&find_btn);
            top.append(&views);
            let sort_btn = cmd_button("sort-panel");
            top.append(&sort_btn);
            top.append(&split_btn);
            top.append(&prev_btn);
            top.append(&menu);
            top.append(&end);
            let handle = gtk::WindowHandle::builder().child(&top).build();

            // Middle
            let view = adw::TabView::new();
            view.remove_shortcuts(
                adw::TabViewShortcuts::CONTROL_HOME
                    | adw::TabViewShortcuts::CONTROL_END
                    | adw::TabViewShortcuts::CONTROL_SHIFT_HOME
                    | adw::TabViewShortcuts::CONTROL_SHIFT_END,
            );
            let bar = adw::TabBar::builder()
                .view(&view)
                .autohide(true)
                .expand_tabs(false)
                .build();
            let files = gtk::Box::new(gtk::Orientation::Vertical, 0);
            files.append(&bar);
            files.append(&view);
            view.set_vexpand(true);
            let term_split = gtk::Paned::builder()
                .orientation(gtk::Orientation::Vertical)
                .start_child(&files)
                .resize_start_child(true)
                .shrink_start_child(false)
                .resize_end_child(false)
                .shrink_end_child(false)
                .hexpand(true)
                .vexpand(true)
                .build();
            let side_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
            side_box.set_visible(s.sidebar);
            let preview = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(14)
                .margin_top(14)
                .margin_bottom(18)
                .margin_start(14)
                .margin_end(14)
                .build();
            let preview_scroll = gtk::ScrolledWindow::builder()
                .child(&preview)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .width_request(296)
                .hexpand(false)
                .hexpand_set(true)
                .visible(s.preview)
                .build();
            preview_scroll.add_css_class("preview");
            let mid = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            mid.append(&side_box);
            mid.append(&term_split);
            mid.append(&preview_scroll);

            // Bottom
            let jobs = gtk::Box::new(gtk::Orientation::Vertical, 0);
            jobs.add_css_class("jobs");
            jobs.set_visible(false);
            let status = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let space = gtk::Label::new(None);
            let branch = gtk::Label::new(None);
            branch.add_css_class("branch");
            let foot = gtk::Box::new(gtk::Orientation::Horizontal, 14);
            foot.add_css_class("statusbar");
            foot.append(&status);
            foot.append(&branch);
            foot.append(&space);
            let sorted = gtk::Label::builder()
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let order_btn = gtk::Button::builder()
                .child(&sorted)
                .tooltip_text(commands::tip("sort-panel", "Change the sorting"))
                .build();
            order_btn.add_css_class("flat");
            order_btn.add_css_class("text");
            let w = weak.clone();
            order_btn.connect_clicked(move |b| {
                if let Some(w) = w.upgrade() {
                    filters::sort(&w, b);
                }
            });
            foot.append(&order_btn);
            let all_btn = gtk::Button::with_label("Select all");
            all_btn.add_css_class("flat");
            all_btn.add_css_class("text");
            all_btn.set_tooltip_text(Some(&commands::tip("select-all", "Select all")));
            let w = weak.clone();
            all_btn.connect_clicked(move |_| {
                if let Some(w) = w.upgrade() {
                    let p = w.pane();
                    w.run(if p.all_selected() {
                        "select-none"
                    } else {
                        "select-all"
                    });
                    p.focus();
                }
            });
            let pick_btn = gtk::Button::with_label("Select…");
            pick_btn.add_css_class("flat");
            pick_btn.add_css_class("text");
            pick_btn.set_action_name(Some("win.select-panel"));
            foot.prepend(&pick_btn);
            foot.prepend(&all_btn);
            foot.append(&term_btn);

            let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
            for w in [
                handle.upcast_ref::<gtk::Widget>(),
                mid.upcast_ref(),
                jobs.upcast_ref(),
                foot.upcast_ref(),
            ] {
                all.append(w);
            }
            let toasts = adw::ToastOverlay::new();
            toasts.set_child(Some(&all));
            win.set_content(Some(&toasts));
            Window {
                win: win.clone(),
                app: app.clone(),
                view,
                tabs: Default::default(),
                closed: Default::default(),
                visited: Default::default(),
                toasts,
                last_toast: Default::default(),
                path,
                side: Default::default(),
                side_box,
                preview_scroll,
                preview,
                preview_timer: Default::default(),
                term: Default::default(),
                term_split,
                jobs,
                status,
                sorted,
                space,
                branch,
                modes,
                actions: Default::default(),
                radios: Default::default(),
                lit: lit.into(),
                all_btn,
                pick_btn,
                sort_btn,
                picked: Default::default(),
                zoomed: Default::default(),
                tag_hooks: Default::default(),
                menu_rows: Default::default(),
                ready: Cell::new(false),
            }
        });
        me.connect();
        for f in start {
            me.new_tab(f, true);
        }
        me.ready.set(true);
        let side = Sidebar::new(Rc::downgrade(&me));
        side.root.set_vexpand(true);
        me.side_box.append(&side.root);
        me.side.replace(Some(side));
        WINDOWS.with_borrow_mut(|w| w.push(me.clone()));
        me.pane_changed(&me.pane());
        me.sync();
        me.win.present();
        me.tidy_trash();
        me.pane().focus();
        me
    }

    /// The window used last.
    pub fn current() -> Option<Rc<Self>> {
        WINDOWS.with_borrow(|w| w.iter().find(|x| x.win.is_active()).or(w.last()).cloned())
    }

    fn connect(self: &Rc<Self>) {
        let add = |name: &'static str| {
            let a = if commands::TOGGLES.contains(&name) {
                gio::SimpleAction::new_stateful(name, None, &false.to_variant())
            } else {
                gio::SimpleAction::new(name, None)
            };
            let me = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(me) = me.upgrade() {
                    me.run(name);
                }
            });
            self.win.add_action(&a);
            self.actions.borrow_mut().push((name, a));
        };
        COMMANDS.iter().for_each(|c| add(c.action));
        for (name, f) in [
            (
                "view",
                (|w: &Rc<Window>, v: &str| w.run(&format!("view-{v}"))) as fn(&Rc<Window>, &str),
            ),
            ("select-by", |w, v| w.select_by(v)),
            ("custom", |w, v| w.custom(v.parse().unwrap_or(usize::MAX))),
        ] {
            // These show a dot beside the one that is chosen.
            let radio = name == "view";
            let a = if radio {
                gio::SimpleAction::new_stateful(
                    name,
                    Some(glib::VariantTy::STRING),
                    &"".to_variant(),
                )
            } else {
                gio::SimpleAction::new(name, Some(glib::VariantTy::STRING))
            };
            if radio {
                self.radios.borrow_mut().push((name, a.clone()));
            }
            let me = Rc::downgrade(self);
            a.connect_activate(move |_, v| {
                if let (Some(me), Some(v)) =
                    (me.upgrade(), v.and_then(|v| v.str().map(String::from)))
                {
                    f(&me, &v);
                    me.sync();
                }
            });
            self.win.add_action(&a);
        }

        let me = Rc::downgrade(self);
        self.view.connect_selected_page_notify(move |_| {
            if let Some(me) = me.upgrade().filter(|m| m.ready.get()) {
                if let Some(p) = me.try_pane() {
                    me.pane_changed(&p);
                    p.focus();
                }
            }
        });
        let me = Rc::downgrade(self);
        self.view.connect_close_page(move |v, page| {
            if let Some(me) = me.upgrade() {
                let tab = me.tabs.borrow().iter().find(|t| t.page == *page).cloned();
                if let Some(t) = tab {
                    for p in t.panes.borrow().iter() {
                        me.closed.borrow_mut().push(p.location());
                        p.close();
                    }
                    if v.n_pages() == 1 {
                        me.win.close();
                        v.close_page_finish(page, false);
                        return glib::Propagation::Stop;
                    }
                    me.tabs.borrow_mut().retain(|x| x.page != *page);
                }
            }
            v.close_page_finish(page, true);
            glib::Propagation::Stop
        });

        let me = Rc::downgrade(self);
        self.win.connect_close_request(move |w| {
            let Some(me) = me.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let last = WINDOWS.with_borrow(|w| w.len()) == 1;
            if last && RUNNING.get() > 0 && w.is_visible() {
                let me = me.clone();
                glib::spawn_future_local(async move {
                    if dialogs::confirm(
                        &me,
                        "Work is still running",
                        "Closing now stops it. Files already finished stay as they are.",
                        "Stop and close",
                        true,
                    )
                    .await
                    {
                        RUNNING.set(0);
                        me.win.close();
                    }
                });
                return glib::Propagation::Stop;
            }
            me.shut();
            glib::Propagation::Proceed
        });

        for sig in ["fullscreened", "is-active"] {
            let me = Rc::downgrade(self);
            self.win.connect_notify_local(Some(sig), move |w, _| {
                let Some(me) = me.upgrade() else { return };
                me.sync();
                // Files may have come and gone while another app was in front.
                if w.is_active() {
                    if let Some(s) = me.side.borrow().as_ref() {
                        s.recount();
                    }
                }
            });
        }

        // Extra mouse buttons and Ctrl+Tab style keys work anywhere in the window.
        let kc = gtk::EventControllerKey::new();
        let me = Rc::downgrade(self);
        kc.connect_key_pressed(move |_, k, _, m| {
            let Some(me) = me.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if let (true, Some(n)) = (
                m.contains(gdk::ModifierType::ALT_MASK),
                k.to_unicode().and_then(|c| c.to_digit(10)),
            ) {
                if n >= 1 && (n as i32) <= me.view.n_pages() {
                    me.view.set_selected_page(&me.view.nth_page(n as i32 - 1));
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        self.win.add_controller(kc);
    }

    fn shut(self: &Rc<Self>) {
        let uris: Vec<String> = self
            .tabs
            .borrow()
            .iter()
            .flat_map(|t| t.panes.borrow().first().map(|p| p.location().uri().into()))
            .collect();
        let (w, h) = self.win.default_size();
        let max = self.win.is_maximized();
        config::set(|s| {
            s.tabs = uris;
            s.maximized = max;
            if !max {
                (s.width, s.height) = (w, h);
            }
        });
        for t in self.tabs.borrow().iter() {
            t.panes.borrow().iter().for_each(|p| p.close());
        }
        if let Some(t) = self.term.take() {
            t.stop();
        }
        if let Some(t) = self.preview_timer.take() {
            t.remove();
        }
        self.path.dispose();
        WINDOWS.with_borrow_mut(|w| w.retain(|x| !Rc::ptr_eq(x, self)));
    }

    // --------------------------------------------------------------- tabs and panes

    fn tab(&self) -> Option<Rc<Tab>> {
        let p = self.view.selected_page()?;
        self.tabs.borrow().iter().find(|t| t.page == p).cloned()
    }
    pub fn try_pane(&self) -> Option<Rc<Pane>> {
        let t = self.tab()?;
        let p = t.panes.borrow().get(t.active.get()).cloned();
        p
    }
    pub fn pane(&self) -> Rc<Pane> {
        self.try_pane().expect("a window always has a tab")
    }
    fn other(&self) -> Option<Rc<Pane>> {
        let t = self.tab()?;
        let p = t.panes.borrow().get(1 - t.active.get()).cloned();
        p
    }
    fn every_pane() -> Vec<Rc<Pane>> {
        WINDOWS.with_borrow(|w| {
            w.iter()
                .flat_map(|w| {
                    w.tabs
                        .borrow()
                        .iter()
                        .flat_map(|t| t.panes.borrow().clone())
                        .collect::<Vec<_>>()
                })
                .collect()
        })
    }

    pub fn new_tab(self: &Rc<Self>, f: gio::File, front: bool) {
        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        let was = self.ready.replace(false);
        let page = self.view.append(&paned);
        self.ready.set(was);
        let tab = Rc::new(Tab {
            page: page.clone(),
            paned,
            panes: Default::default(),
            active: Cell::new(0),
        });
        self.tabs.borrow_mut().push(tab.clone());
        let p = Pane::new(self, f);
        tab.paned.set_start_child(Some(&p.root));
        tab.panes.borrow_mut().push(p.clone());
        self.name_tab(&tab);
        if front || self.view.n_pages() == 1 {
            self.view.set_selected_page(&page);
            if self.ready.get() {
                self.pane_changed(&p);
                p.focus();
            }
        }
    }

    fn name_tab(&self, t: &Tab) {
        let n: Vec<String> = t
            .panes
            .borrow()
            .iter()
            .map(|p| pane::title_of(&p.location()))
            .collect();
        t.page.set_title(&n.join(" | "));
    }

    fn split(self: &Rc<Self>) {
        let Some(t) = self.tab() else { return };
        let two = t.panes.borrow().len() == 2;
        if two {
            let gone = t.panes.borrow_mut().remove(1 - t.active.get());
            gone.close();
            t.paned.set_start_child(gtk::Widget::NONE);
            t.paned.set_end_child(gtk::Widget::NONE);
            t.active.set(0);
            let left = t.panes.borrow()[0].clone();
            t.paned.set_start_child(Some(&left.root));
        } else {
            let p = Pane::new(self, self.pane().location());
            t.paned.set_position(t.paned.width() / 2);
            t.paned.set_end_child(Some(&p.root));
            t.panes.borrow_mut().push(p);
            t.active.set(1);
        }
        self.name_tab(&t);
        self.show_active(&t);
        self.pane_changed(&self.pane());
        self.pane().focus();
    }

    fn show_active(&self, t: &Tab) {
        let two = t.panes.borrow().len() == 2;
        for (i, p) in t.panes.borrow().iter().enumerate() {
            p.set_split(two, i == t.active.get());
        }
    }

    pub fn activate_pane(self: &Rc<Self>, p: &Rc<Pane>) {
        let Some(t) = self.tab() else { return };
        let i = t.panes.borrow().iter().position(|x| Rc::ptr_eq(x, p));
        if let Some(i) = i.filter(|i| *i != t.active.get()) {
            t.active.set(i);
            self.show_active(&t);
            self.pane_changed(p);
        }
    }

    /// Called when a pane shows another folder or becomes the active one.
    pub fn pane_changed(self: &Rc<Self>, p: &Rc<Pane>) {
        self.sorted
            .set_text(&format!("Sorted: {}", order::describe(&p.order())));
        let tab = self
            .tabs
            .borrow()
            .iter()
            .find(|t| t.panes.borrow().iter().any(|x| Rc::ptr_eq(x, p)))
            .cloned();
        if let Some(t) = tab {
            self.name_tab(&t);
        }
        if !self.ready.get() || !self.try_pane().is_some_and(|x| Rc::ptr_eq(&x, p)) {
            return;
        }
        let l = p.location();
        self.path.show(&l);
        self.win.set_title(Some(&pane::title_of(&l)));
        if let Some(s) = self.side.borrow().as_ref() {
            s.mark(&l);
        }
        let mut v = self.visited.borrow_mut();
        v.retain(|f| !f.equal(&l));
        v.insert(0, l);
        v.truncate(40);
        std::mem::drop(v);
        self.modes[match p.mode.get() {
            ViewMode::Grid => 0,
            ViewMode::List => 1,
            ViewMode::Compact => 2,
        }]
        .set_active(true);
        self.sync();
        self.selection_changed(p);
    }

    pub fn visited(&self) -> Vec<gio::File> {
        self.visited.borrow().clone()
    }

    pub fn selection_changed(self: &Rc<Self>, p: &Rc<Pane>) {
        if !self.ready.get() || !self.try_pane().is_some_and(|x| Rc::ptr_eq(&x, p)) {
            return;
        }
        let s = p.selected();
        let n = p.sel.n_items();
        let plural = |n: usize| {
            if n == 1 {
                "1 item".to_string()
            } else {
                format!("{n} items")
            }
        };
        let text = match s.len() {
            0 if p.searching.get() => format!("{} found", plural(n as usize)),
            0 => plural(n as usize),
            1 => {
                let d = s[0].data();
                if d.is_dir {
                    format!("“{}”", d.name)
                } else {
                    format!("“{}”  {}", d.name, glib::format_size(d.size))
                }
            }
            k => {
                let size: u64 = s.iter().map(|i| i.data().size).sum();
                format!("{k} of {n} selected  {}", glib::format_size(size))
            }
        };
        self.status.set_text(&text);
        self.space.set_text(
            &p.free
                .borrow()
                .map(|(f, _)| format!("{} free", glib::format_size(f)))
                .unwrap_or_default(),
        );
        self.branch.set_text(
            &p.branch
                .borrow()
                .as_ref()
                .map(|b| format!("git: {b}"))
                .unwrap_or_default(),
        );
        self.branch.set_visible(p.branch.borrow().is_some());
        self.enable(p, &s);
        self.all_btn.set_label(if p.all_selected() {
            "Select none"
        } else {
            "Select all"
        });
        self.all_btn.set_sensitive(n > 0);
        if self.preview_scroll.get_visible() && self.preview_timer.borrow().is_none() {
            let me = Rc::downgrade(self);
            self.preview_timer
                .replace(Some(glib::timeout_add_local_once(
                    std::time::Duration::from_millis(90),
                    move || {
                        if let Some(me) = me.upgrade() {
                            me.preview_timer.replace(None);
                            if let Some(p) = me.try_pane() {
                                preview::panel(&me.preview, &p.selected(), &p.location());
                            }
                        }
                    },
                )));
        }
    }

    /// Greys out what cannot be done right now.
    fn enable(&self, p: &Rc<Pane>, s: &[Item]) {
        let l = p.location();
        let (virt, trash) = (
            pane::is_virtual(&l),
            l.uri_scheme().as_deref() == Some("trash"),
        );
        let (any, one) = (!s.is_empty(), s.len() == 1);
        let (b, f, u) = p.can();
        let two = self.other().is_some();
        for (n, a) in self.actions.borrow().iter() {
            let on = match *n {
                "back" => b,
                "forward" => f,
                "up" => u,
                "new-folder" | "new-file" | "paste" | "bookmark" | "usage" | "drive-info"
                | "duplicates" | "open-terminal" | "open-admin" => !virt,
                "open" | "copy-path" | "properties" | "look" => any,
                "cut" | "copy" | "trash" | "star" | "open-with" | "link" | "compress" => {
                    any && !trash
                }
                "duplicate" => any && !virt,
                "rename" => one && !trash,
                "open-image" => one && !trash && s.iter().all(|i| is_image(&i.data())),
                "batch-rename" => s.len() > 1 && !trash && !p.searching.get() && !virt,
                "delete" => any,
                "extract" => any && !trash && s.iter().all(|i| pane::is_archive(&i.data())),
                "open-tab" => s.iter().any(|i| i.data().is_dir) && !trash,
                "restore" => any && trash,
                "restore-all" => trash && p.sel.n_items() > 0,
                "empty-trash" => !trash || p.sel.n_items() > 0,
                "copy-across" | "move-across" => any && two && !trash,
                "copy-to" | "move-to" => any && !trash,
                "select-panel" => p.sel.n_items() > 0,
                "compare" | "other-pane" => two,
                "select-all" | "select-pattern" | "select-invert" => p.sel.n_items() > 0,
                "select-none" => any,
                "undo" => UNDO.with_borrow(|u| !u.is_empty()),
                "redo" => REDO.with_borrow(|u| !u.is_empty()),
                "reopen-tab" => !self.closed.borrow().is_empty(),
                _ => true,
            };
            a.set_enabled(on);
        }
    }

    /// A short word inside the window that something was done.
    pub fn toast(&self, text: &str) {
        self.show_toast(notify::banner(Tone::Good, text));
    }

    /// The same for something that changed nothing.
    pub fn tell(&self, text: &str) {
        self.show_toast(notify::banner(Tone::Info, text));
    }

    /// Something could not be done. The desktop hears of it too.
    pub fn fail(&self, text: &str) {
        self.show_toast(notify::banner(Tone::Bad, text));
        notify::desktop(&self.app, Tone::Bad, "That did not work", text, None);
    }

    /// File work that went well, in the window and on the desktop.
    pub fn done(&self, text: &str, detail: &str) {
        self.toast(text);
        notify::desktop(&self.app, Tone::Good, text, detail, None);
    }

    #[cfg(test)]
    pub fn undo_stamp() -> u64 {
        UNDO_STAMP.get()
    }

    /// The Undo button of a notification. It only undoes what it spoke about.
    pub fn undo_from_notification(self: &Rc<Self>, stamp: u64) {
        if stamp == UNDO_STAMP.get() {
            self.run("undo");
        } else {
            self.tell("Other changes came after that one. Use Undo in the app");
        }
    }

    /// One message at a time, so an Undo button always belongs to the last action.
    fn show_toast(&self, t: adw::Toast) {
        if let Some(old) = self.last_toast.replace(Some(t.clone())) {
            old.dismiss();
        }
        self.toasts.add_toast(t);
    }

    pub fn is_on(&self, name: &str) -> bool {
        match name {
            "hidden" => config::get(|s| s.hidden),
            "folders-first" => config::get(|s| s.folders_first),
            "sidebar" => self.side_box.get_visible(),
            "preview" => self.preview_scroll.get_visible(),
            "terminal" => self.term_split.end_child().is_some(),
            "split" => self.other().is_some(),
            "fullscreen" => self.win.is_fullscreen(),
            "find" => self.try_pane().is_some_and(|p| p.finding()),
            _ => false,
        }
    }

    /// Brings every tick, dot and lit button in line with what is really on.
    pub fn sync(&self) {
        for (n, a) in self
            .actions
            .borrow()
            .iter()
            .filter(|(n, _)| commands::TOGGLES.contains(n))
        {
            a.set_state(&self.is_on(n).to_variant());
        }
        for (n, b) in &self.lit {
            if self.is_on(n) {
                b.add_css_class("toggle-on")
            } else {
                b.remove_css_class("toggle-on")
            }
        }
        let Some(p) = self.try_pane() else { return };
        self.sorted
            .set_text(&format!("Sorted: {}", order::describe(&p.order())));
        for (_, a) in self.radios.borrow().iter() {
            a.set_state(&format!("{:?}", p.mode.get()).to_lowercase().to_variant());
        }
    }

    pub fn settings_changed(self: &Rc<Self>) {
        for p in Self::every_pane() {
            p.build_views();
            p.refilter();
            p.touch_all();
            p.search_again();
        }
        Self::every_window().iter().for_each(|w| w.sync());
        self.selection_changed(&self.pane());
    }

    fn every_window() -> Vec<Rc<Window>> {
        WINDOWS.with_borrow(Clone::clone)
    }

    /// Files changed somewhere: brings the sidebar's numbers and drive bars up to date.
    pub fn live(&self) {
        thread_local!(static DUE: Cell<bool> = const { Cell::new(false) });
        if DUE.replace(true) {
            return;
        }
        glib::timeout_add_local_once(std::time::Duration::from_millis(30), || {
            DUE.set(false);
            for w in Self::every_window() {
                if let Some(s) = w.side.borrow().as_ref() {
                    s.recount();
                }
            }
        });
    }

    pub fn sidebar_changed(&self) {
        for w in Self::every_window() {
            if let Some(s) = w.side.borrow().as_ref() {
                s.rebuild();
            }
        }
    }

    /// Steps out of a drive that is about to be removed.
    pub fn leave(&self, root: &gio::File) {
        for p in Self::every_pane() {
            let l = p.location();
            if l.equal(root) || l.has_prefix(root) {
                p.go(gio::File::for_path(glib::home_dir()));
            }
        }
        // A shell inside the drive would keep it busy.
        let inside = self
            .term
            .borrow()
            .as_ref()
            .and_then(|t| t.folder())
            .is_some_and(|d| root.path().is_some_and(|r| d.starts_with(r)));
        let t = if inside { self.term.take() } else { None };
        if let Some(t) = t {
            t.stop();
            self.term_split.set_end_child(gtk::Widget::NONE);
        }
    }

    /// Runs work that cannot be paused or stopped, such as formatting.
    pub fn work<T: Send + 'static>(
        self: &Rc<Self>,
        title: &str,
        run: impl FnOnce() -> Result<T, String> + Send + 'static,
        then: impl FnOnce(Result<T, String>) + 'static,
    ) {
        let row = self.job_row(title, &Arc::default(), false);
        let hold = self.app.hold();
        let awake = self.app.inhibit(
            Some(&self.win),
            gtk::ApplicationInhibitFlags::SUSPEND | gtk::ApplicationInhibitFlags::LOGOUT,
            Some(title),
        );
        RUNNING.set(RUNNING.get() + 1);
        let app = self.app.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(run)
                .await
                .unwrap_or(Err("It stopped unexpectedly".into()));
            RUNNING.set(RUNNING.get().saturating_sub(1));
            row.set(true);
            if awake != 0 {
                app.uninhibit(awake);
            }
            then(r);
            std::mem::drop(hold);
        });
    }

    // --------------------------------------------------------------------- commands

    /// One step bigger or smaller, or with 0 back to normal, saying where it got to.
    fn zoom(self: &Rc<Self>, by: i32) {
        let was = config::get(|s| s.scale);
        let now = match by {
            0 => 100,
            b if b > 0 => *pane::SCALES.iter().find(|s| **s > was).unwrap_or(&was),
            _ => *pane::SCALES
                .iter()
                .rev()
                .find(|s| **s < was)
                .unwrap_or(&was),
        };
        if now != was {
            config::set(|s| s.scale = now);
            Self::every_pane().iter().for_each(|p| p.build_views());
        }
        if by == 0 {
            self.zoomed.set(None);
            self.toast(&format!("Icon size reset to {now}%"));
            return;
        }
        if now == was {
            let end = if by > 0 { "largest" } else { "smallest" };
            self.tell(&format!("Icons are at their {end}, {now}%"));
            return;
        }
        // Steps taken close together count as one change.
        let start = self
            .zoomed
            .get()
            .filter(|z| z.1.elapsed().as_secs() < 3)
            .map_or(was, |z| z.0);
        self.zoomed.set(Some((start, std::time::Instant::now())));
        self.toast(&format!("Icon size {start}% → {now}%"));
    }

    /// The resets that reach further than the folder in front, so they ask.
    fn reset_all(self: &Rc<Self>, what: &str) {
        let (title, body, yes) = match what {
            "reset-sort-all" => (
                "Reset sorting everywhere?",
                "Every folder goes back to modified, latest first.",
                "Reset sorting",
            ),
            "reset-view-all" => (
                "Reset the view everywhere?",
                "Every folder goes back to a grid, with icons at 100%.",
                "Reset view",
            ),
            _ => (
                "Reset all settings?",
                "Everything in Preferences, the view and the sorting go back to how they started. Your files, tags, stars, bookmarks and own commands stay.",
                "Reset settings",
            ),
        };
        let (me, what) = (self.clone(), what.to_string());
        glib::spawn_future_local(async move {
            if !dialogs::confirm(&me, title, body, yes, true).await {
                return;
            }
            match what.as_str() {
                "reset-sort-all" => {
                    config::set(|s| {
                        (s.order, s.folders_first) = (vec![LATEST_FIRST], true);
                        s.views.values_mut().for_each(|v| v.1 = vec![LATEST_FIRST]);
                    });
                    Self::every_pane()
                        .iter()
                        .for_each(|p| p.put_order(vec![LATEST_FIRST]));
                    me.settings_changed();
                    me.toast("Sorting reset in every folder");
                }
                "reset-view-all" => {
                    config::set(|s| {
                        (s.view, s.scale) = (ViewMode::Grid, 100);
                        s.views.values_mut().for_each(|v| v.0 = ViewMode::Grid);
                        s.folders.clear();
                    });
                    Self::every_pane()
                        .iter()
                        .for_each(|p| p.put_mode(ViewMode::Grid));
                    me.settings_changed();
                    me.toast("View reset in every folder");
                }
                _ => {
                    config::set(config::Settings::reset);
                    for w in Self::every_window() {
                        w.side_box.set_visible(true);
                        w.preview_scroll.set_visible(false);
                    }
                    for p in Self::every_pane() {
                        p.put_mode(ViewMode::Grid);
                        p.put_order(vec![LATEST_FIRST]);
                    }
                    me.settings_changed();
                    me.sidebar_changed();
                    me.toast("All settings reset");
                }
            }
            me.pane_changed(&me.pane());
        });
    }

    /// Sorts the folder in front, and keeps the choice.
    pub fn sort_by(self: &Rc<Self>, order: Vec<Level>, folders_first: bool) {
        config::set(|s| s.folders_first = folders_first);
        self.pane().set_order(order);
        for p in Self::every_pane() {
            p.refilter();
        }
        Self::every_window().iter().for_each(|w| w.sync());
    }

    /// Asks for a folder, then copies or moves the files into it.
    fn send_to(self: &Rc<Self>, items: Vec<gio::File>, moving: bool) {
        let (me, from) = (self.clone(), self.pane().location());
        glib::spawn_future_local(async move {
            let verb = if moving { "Move" } else { "Copy" };
            let d = gtk::FileDialog::builder()
                .title(format!("{verb} to"))
                .accept_label(format!("{verb} here"))
                .modal(true)
                .build();
            if !pane::is_virtual(&from) {
                d.set_initial_folder(Some(&from));
            }
            // Cancelling is not an error worth a message.
            if let Ok(dest) = d.select_folder_future(Some(&me.win)).await {
                me.send(items, dest, moving);
            }
        });
    }

    pub fn send(self: &Rc<Self>, items: Vec<gio::File>, dest: gio::File, moving: bool) {
        if dest.path().is_none() && moving {
            self.fail("Files can't be moved there");
            return;
        }
        let same = moving
            && items
                .iter()
                .all(|i| i.parent().is_some_and(|p| p.equal(&dest)));
        if same {
            self.tell("They are already in that folder");
        } else if items.iter().any(|i| dest.equal(i) || dest.has_prefix(i)) {
            self.fail("A folder can't go inside itself");
        } else if moving {
            self.perform(Action::Move { items, dest });
        } else {
            self.perform(Action::Copy { items, dest });
        }
    }

    /// Selects what the ticks describe, and says how many that is.
    pub fn select_picks(self: &Rc<Self>, picks: &Picks) -> usize {
        let p = self.pane();
        let marks = config::marks(Clone::clone);
        let n = p.select_where(|i| {
            let (uri, d) = (i.uri(), i.data());
            picks.mark_fits(&uri, &marks) && picks.type_fits(&d.name, d.kind)
        });
        if n > 0 {
            p.show_first_selected();
        }
        p.focus();
        n
    }

    pub fn run(self: &Rc<Self>, name: &str) {
        self.carry_out(name);
        if self.try_pane().is_some() {
            self.sync();
        }
    }

    fn carry_out(self: &Rc<Self>, name: &str) {
        // Shortcuts reach here directly, so check what the menus check.
        if self
            .actions
            .borrow()
            .iter()
            .any(|(n, a)| *n == name && !a.is_enabled())
        {
            return;
        }
        let p = self.pane();
        match name {
            "back" => p.go_back(),
            "forward" => p.go_forward(),
            "up" => p.go_up(),
            "home" => p.go(gio::File::for_path(glib::home_dir())),
            "edit-path" => self.path.edit(),
            "connect" => dialogs::connect(self),
            "palette" => palette::open(self),
            "find" => p.toggle_find(),
            "refresh" => p.load(),
            "new-tab" => self.new_tab(p.location(), true),
            "close-tab" => {
                if let Some(t) = self.tab() {
                    self.view.close_page(&t.page);
                }
            }
            "reopen-tab" => {
                let f = self.closed.borrow_mut().pop();
                if let Some(f) = f {
                    self.new_tab(f, true);
                }
            }
            "new-window" => {
                Window::open(&self.app, vec![p.location()]);
            }
            "split" => self.split(),
            "other-pane" => {
                if let Some(o) = self.other() {
                    self.activate_pane(&o);
                    o.focus();
                }
            }
            "copy-across" | "move-across" => {
                let Some(o) = self.other() else { return };
                let dest = o.location();
                if pane::is_virtual(&dest) {
                    self.fail("The other pane is not a real folder");
                    return;
                }
                let items = p.files();
                self.perform(if name == "copy-across" {
                    Action::Copy { items, dest }
                } else {
                    Action::Move { items, dest }
                });
            }
            "compare" => {
                let Some(o) = self.other() else { return };
                let there: std::collections::HashMap<String, (u64, i64)> = o
                    .all()
                    .iter()
                    .map(|i| {
                        let d = i.data();
                        (d.name.clone(), (d.size, d.mtime))
                    })
                    .collect();
                let n = p.select_where(|i| {
                    let d = i.data();
                    match there.get(&d.name) {
                        None => true,
                        Some((s, t)) => !d.is_dir && (*s != d.size || *t < d.mtime),
                    }
                });
                self.toast(&if n == 0 {
                    "The other pane has everything".into()
                } else {
                    format!("{n} missing or older on the other side")
                });
            }
            "open" => self.open_selected(),
            "open-tab" => p
                .selected()
                .iter()
                .filter(|i| i.data().is_dir)
                .take(12)
                .for_each(|i| self.new_tab(i.file(), false)),
            "open-with" => dialogs::open_with(self, p.files()),
            "look" => preview::quick_look(self),
            "new-folder" => dialogs::new_folder(self),
            "new-file" => dialogs::new_file(self),
            "rename" => {
                if let Some(i) = p.selected().first() {
                    dialogs::rename(self, i)
                }
            }
            "batch-rename" => tools::batch_rename(self, p.selected()),
            "duplicate" => self.perform(Action::Copy {
                items: p.files(),
                dest: p.location(),
            }),
            "link" => {
                let items = p.files();
                let dest = if pane::is_virtual(&p.location()) || p.searching.get() {
                    items[0].parent()
                } else {
                    Some(p.location())
                };
                if let Some(dest) = dest {
                    self.perform(Action::Link { items, dest });
                }
            }
            "compress" => {
                let v: Vec<PathBuf> = p.files().iter().filter_map(|f| f.path()).collect();
                dialogs::compress(self, v);
            }
            "extract" => p
                .files()
                .iter()
                .filter_map(|f| f.path())
                .for_each(|a| self.extract(a, None)),
            "trash" => self.trash(p.files()),
            "delete" => self.delete(&p),
            "restore" => {
                let v = p
                    .selected()
                    .iter()
                    .filter_map(|i| i.data().trashed.clone())
                    .collect();
                self.perform(Action::Restore(v));
            }
            "open-image" => {
                if let Some(i) = p.selected().first() {
                    self.open_image(i.file());
                }
            }
            "restore-all" => {
                let me = self.clone();
                glib::spawn_future_local(async move {
                    let v = gio::spawn_blocking(|| trash::os_limited::list().unwrap_or_default())
                        .await
                        .unwrap_or_default();
                    if v.is_empty() {
                        me.tell("The trash is already empty");
                    } else {
                        me.perform(Action::Restore(v));
                    }
                });
            }
            "empty-trash" => {
                let me = self.clone();
                glib::spawn_future_local(async move {
                    let v = gio::spawn_blocking(|| trash::os_limited::list().unwrap_or_default())
                        .await
                        .unwrap_or_default();
                    if v.is_empty() {
                        me.tell("The trash is already empty");
                    } else if dialogs::confirm(
                        &me,
                        "Empty the trash?",
                        &format!(
                            "{} will be deleted for good.",
                            if v.len() == 1 {
                                "1 item".into()
                            } else {
                                format!("{} items", v.len())
                            }
                        ),
                        "Empty trash",
                        true,
                    )
                    .await
                    {
                        me.perform(Action::Purge(v));
                    }
                });
            }
            "star" => {
                let v: Vec<String> = p.selected().iter().map(Item::uri).collect();
                let mut on = false;
                config::set_marks(|m| on = m.toggle_star(&v));
                self.marks_changed();
                self.toast(if on { "Starred" } else { "Star removed" });
            }
            "bookmark" => {
                let f = p
                    .selected()
                    .first()
                    .filter(|i| i.data().is_dir)
                    .map_or(p.location(), Item::file);
                let mut v = config::bookmarks();
                let u = f.uri().to_string();
                let n = v.len();
                v.retain(|(x, _)| *x != u);
                let added = v.len() == n;
                if added {
                    v.push((u, None));
                }
                config::set_bookmarks(&v);
                self.sidebar_changed();
                self.toast(if added {
                    "Added to the sidebar"
                } else {
                    "Removed from the sidebar"
                });
            }
            "properties" => props::open(self, p.selected()),
            "undo" | "redo" => {
                let undo = name == "undo";
                let a = if undo { &UNDO } else { &REDO }.with_borrow_mut(Vec::pop);
                if let Some(a) = a {
                    UNDO_STAMP.set(UNDO_STAMP.get() + 1);
                    self.job(a, if undo { How::Undo } else { How::Redo });
                }
            }
            "cut" | "copy" => {
                let v = p.files();
                clipboard::put(&self.win.clipboard(), &v, name == "cut");
                p.touch_all();
                let n = if v.len() == 1 {
                    "1 item".into()
                } else {
                    format!("{} items", v.len())
                };
                self.toast(&if name == "cut" {
                    format!("{n} ready to move")
                } else {
                    format!("{n} copied")
                });
            }
            "paste" => self.paste(),
            "copy-path" => {
                let t: Vec<String> = p.files().iter().map(clipboard::name_or_uri).collect();
                self.win.clipboard().set_text(&t.join("\n"));
                self.toast("Path copied");
            }
            "select-all" => {
                p.sel.select_all();
            }
            "select-none" => {
                p.sel.unselect_all();
            }
            "select-invert" => p.invert(),
            "select-pattern" => dialogs::select_pattern(self),
            "view-grid" | "view-list" | "view-compact" => {
                p.set_mode(match name {
                    "view-grid" => ViewMode::Grid,
                    "view-list" => ViewMode::List,
                    _ => ViewMode::Compact,
                });
                self.pane_changed(&p);
                p.focus();
            }
            "zoom-in" => self.zoom(1),
            "zoom-out" => self.zoom(-1),
            "zoom-reset" => self.zoom(0),
            "reset-search" => {
                p.reset_search();
                self.toast("Search reset");
            }
            "reset-sort" => {
                self.sort_by(vec![LATEST_FIRST], true);
                self.toast("Sorting reset: modified, latest first");
            }
            "reset-view" => {
                p.set_mode(ViewMode::Grid);
                config::set(|s| s.scale = 100);
                Self::every_pane().iter().for_each(|p| p.build_views());
                self.pane_changed(&p);
                self.toast("View reset: grid at 100%");
            }
            "reset-sidebar" => {
                config::set(|s| s.hide.clear());
                self.sidebar_changed();
                self.toast("Every place is back in the sidebar");
            }
            "reset-sort-all" | "reset-view-all" | "reset-settings" => self.reset_all(name),
            "sort-panel" => {
                let w = self.clone();
                // Lets a menu that asked for this close first.
                glib::idle_add_local_once(move || filters::sort(&w, &w.sort_btn));
            }
            "select-panel" => {
                let w = self.clone();
                glib::idle_add_local_once(move || filters::select(&w, &w.pick_btn));
            }
            "copy-to" => self.send_to(p.files(), false),
            "move-to" => self.send_to(p.files(), true),
            "hidden" => {
                config::set(|s| s.hidden = !s.hidden);
                self.settings_changed();
                self.toast(if config::get(|s| s.hidden) {
                    "Hidden files shown"
                } else {
                    "Hidden files hidden"
                });
            }
            "folders-first" => {
                config::set(|s| s.folders_first = !s.folders_first);
                self.settings_changed();
            }
            "new-tag" => tags::new(
                self,
                if p.location().uri_scheme().as_deref() == Some("trash") {
                    vec![]
                } else {
                    p.selected().iter().map(Item::uri).collect()
                },
            ),
            "edit-tags" => tags::edit(self),
            "empty-old" => dialogs::empty_old(self),
            "sidebar" => {
                let on = !self.side_box.get_visible();
                self.side_box.set_visible(on);
                config::set(|s| s.sidebar = on);
            }
            "preview" => {
                let on = !self.preview_scroll.get_visible();
                self.preview_scroll.set_visible(on);
                config::set(|s| s.preview = on);
                self.selection_changed(&p);
            }
            "terminal" => self.terminal(),
            "fullscreen" => {
                if self.win.is_fullscreen() {
                    self.win.unfullscreen()
                } else {
                    self.win.fullscreen()
                }
            }
            "usage" => tools::usage(self),
            "drive-info" => super::drives::open(
                self,
                super::drives::Which::Folder(p.location()),
                super::drives::Then::Show,
            ),
            "duplicates" => tools::duplicates(self),
            "open-terminal" => self.terminal_app(),
            "open-admin" => {
                if let Some(x) = p.location().path() {
                    p.go(gio::File::for_uri(&format!(
                        "admin://{}",
                        gio::File::for_path(x).uri().trim_start_matches("file://")
                    )));
                }
            }
            "preferences" => prefs::open(self),
            "shortcuts" => dialogs::shortcuts(self),
            "about" => dialogs::about(self),
            _ => {}
        }
    }

    pub fn launch_context(&self) -> gdk::AppLaunchContext {
        gtk::prelude::WidgetExt::display(&self.win).app_launch_context()
    }

    /// Used for typed paths: a folder opens, a file is shown in its folder.
    pub fn open_location(self: &Rc<Self>, f: gio::File) {
        let p = self.pane();
        if pane::is_virtual(&f) || !f.is_native() {
            p.go(f);
            return;
        }
        match f.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE) {
            gio::FileType::Directory => p.go(f),
            gio::FileType::Unknown => {
                self.fail(&format!("“{}” does not exist", clipboard::name_or_uri(&f)));
                p.focus();
            }
            _ => self.reveal(f),
        }
    }

    pub fn reveal(self: &Rc<Self>, f: gio::File) {
        self.reveal_all(&[f]);
    }

    /// Selects several files of one folder, going there first.
    pub fn reveal_all(self: &Rc<Self>, files: &[gio::File]) {
        let p = self.pane();
        if let Some(d) = files.first().and_then(|f| f.parent()) {
            p.select_after_load(files.iter().map(|f| f.uri().into()).collect());
            if d.equal(&p.location()) {
                p.load()
            } else {
                p.go(d)
            }
        }
    }

    fn open_selected(self: &Rc<Self>) {
        let p = self.pane();
        let s = p.selected();
        if s.iter().any(|i| i.data().trashed.is_some()) {
            self.fail("Restore it first to open it");
            return;
        }
        if let [i] = s.as_slice() {
            if i.data().is_dir {
                p.go(i.file());
                return;
            }
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            if s.len() > 15
                && !dialogs::confirm(
                    &me,
                    &format!("Open {} items?", s.len()),
                    "Each one opens in its own app.",
                    "Open",
                    false,
                )
                .await
            {
                return;
            }
            for i in s {
                if i.data().is_dir {
                    me.new_tab(i.file(), false);
                } else {
                    me.launch(&i).await;
                }
            }
        });
    }

    async fn launch(self: &Rc<Self>, i: &Item) {
        let d = i.data().clone();
        let program =
            d.kind == Kind::Program && d.mode & 0o111 != 0 && !d.name.ends_with(".desktop");
        if let Some(path) = d.file.path().filter(|_| program) {
            if dialogs::confirm(
                self,
                &format!("Run “{}”?", d.name),
                "Only run programs you trust.",
                "Run",
                false,
            )
            .await
            {
                let r = std::process::Command::new(&path)
                    .current_dir(path.parent().unwrap())
                    .stdin(std::process::Stdio::null())
                    .spawn();
                match r {
                    Ok(mut c) => {
                        std::thread::spawn(move || c.wait());
                    }
                    Err(e) => self.fail(&format!("“{}” did not start: {e}", d.name)),
                }
            }
            return;
        }
        if is_image(&d) {
            self.open_image(d.file);
            return;
        }
        if let Some(p) = d.file.path().filter(|_| pane::is_archive(&d)) {
            if crate::defaults::unpacked_here(&d.name) {
                self.offer_extract(vec![p]).await;
                return;
            }
        }
        if gio::AppInfo::launch_default_for_uri_future(&d.file.uri(), Some(&self.launch_context()))
            .await
            .is_err()
        {
            if pane::is_archive(&d) {
                if let Some(p) = d.file.path() {
                    if dialogs::confirm(
                        self,
                        &format!("Extract “{}”?", d.name),
                        "It goes in this folder.",
                        "Extract",
                        false,
                    )
                    .await
                    {
                        self.extract(p, None);
                    }
                }
            } else {
                dialogs::open_with(self, vec![d.file]);
            }
        } else {
            gtk::RecentManager::default().add_item(&d.file.uri());
        }
    }

    /// Files that another app asked to have opened. They are already selected.
    pub fn open_handed(self: &Rc<Self>, files: &[gio::File]) {
        let name = |f: &gio::File| ops::display_name(f);
        if let Some(f) = files
            .iter()
            .find(|f| name(f).to_ascii_lowercase().ends_with(".iso"))
        {
            self.open_image(f.clone());
            return;
        }
        let archives: Vec<PathBuf> = files
            .iter()
            .filter(|f| crate::defaults::unpacked_here(&name(f)))
            .filter_map(|f| f.path())
            .collect();
        if !archives.is_empty() {
            let me = self.clone();
            glib::spawn_future_local(async move { me.offer_extract(archives).await });
        }
    }

    async fn offer_extract(self: &Rc<Self>, archives: Vec<PathBuf>) {
        let Some(dest) = archives[0].parent().map(PathBuf::from) else {
            return;
        };
        let title = match archives.as_slice() {
            [one] => format!(
                "Extract “{}”?",
                one.file_name().unwrap_or_default().to_string_lossy()
            ),
            _ => format!("Extract {} archives?", archives.len()),
        };
        if dialogs::confirm(self, &title, "It goes in this folder.", "Extract", false).await {
            self.perform(Action::Extract {
                archives,
                dest,
                password: None,
            });
        }
    }

    /// A disk image opens like a drive, and is ejected from the sidebar.
    fn open_image(self: &Rc<Self>, f: gio::File) {
        let Some(path) = f.path() else {
            self.fail("Copy the image to this computer first");
            return;
        };
        let (me, name) = (self.clone(), ops::display_name(&f));
        let from = self.pane();
        let was = from.location();
        self.tell(&format!("Opening “{name}”…"));
        glib::spawn_future_local(async move {
            match gio::spawn_blocking(move || crate::drives::open_image(&path)).await {
                Ok(Ok(dir)) => {
                    // Only take the view there if it has not been moved meanwhile.
                    if from.location().equal(&was) {
                        from.go(gio::File::for_path(dir));
                    }
                    me.toast(&format!(
                        "“{name}” is open. Eject it in the sidebar when done"
                    ));
                }
                Ok(Err(e)) => me.fail(&format!("“{name}” did not open: {e}")),
                Err(_) => me.fail(&format!("“{name}” did not open")),
            }
        });
    }

    fn trash(self: &Rc<Self>, files: Vec<gio::File>) {
        if !config::get(|s| s.confirm_trash) {
            self.perform(Action::Trash(files));
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            let what = if let [f] = files.as_slice() {
                format!("“{}”", ops::display_name(f))
            } else {
                format!("{} items", files.len())
            };
            if dialogs::confirm(
                &me,
                "Move to trash?",
                &format!("{what} can be restored later."),
                "Move to trash",
                false,
            )
            .await
            {
                me.perform(Action::Trash(files));
            }
        });
    }

    fn delete(self: &Rc<Self>, p: &Rc<Pane>) {
        let s = p.selected();
        let trashed: Vec<_> = s.iter().filter_map(|i| i.data().trashed.clone()).collect();
        let a = if trashed.is_empty() {
            Action::Delete(p.files())
        } else {
            Action::Purge(trashed)
        };
        self.delete_for_good(
            if let [i] = s.as_slice() {
                format!("“{}”", i.data().name)
            } else {
                format!("{} items", s.len())
            },
            a,
        );
    }

    fn delete_for_good(self: &Rc<Self>, what: String, a: Action) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            if dialogs::confirm(
                &me,
                "Delete for good?",
                &format!("{what} will be gone. This cannot be undone."),
                "Delete",
                true,
            )
            .await
            {
                me.perform(a);
            }
        });
    }

    fn extract(self: &Rc<Self>, a: PathBuf, password: Option<String>) {
        if let Some(dest) = a.parent().map(PathBuf::from) {
            self.perform(Action::Extract {
                archives: vec![a],
                dest,
                password,
            });
        }
    }

    fn paste(self: &Rc<Self>) {
        let (me, dest) = (self.clone(), self.pane().location());
        glib::spawn_future_local(async move {
            let cb = me.win.clipboard();
            match clipboard::take(&cb).await {
                clipboard::Pasted::Files(items, true) => {
                    clipboard::clear_cut();
                    let _ = cb.set_content(gdk::ContentProvider::NONE);
                    Self::every_pane().iter().for_each(|p| p.touch_all());
                    me.perform(Action::Move { items, dest });
                }
                clipboard::Pasted::Files(items, false) => me.perform(Action::Copy { items, dest }),
                clipboard::Pasted::Image(t) => {
                    me.save(dest, "Pasted image.png", t.save_to_png_bytes().to_vec())
                }
                clipboard::Pasted::Text(t) => me.save(dest, "Pasted text.txt", t.into_bytes()),
                clipboard::Pasted::Nothing => me.tell("Nothing to paste"),
            }
        });
    }

    fn save(self: &Rc<Self>, dir: gio::File, name: &'static str, bytes: Vec<u8>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let f = ops::free_name(&dir, name, false);
                let s = f.create(gio::FileCreateFlags::NONE, gio::Cancellable::NONE)?;
                s.write_all(&bytes, gio::Cancellable::NONE)?;
                s.close(gio::Cancellable::NONE)?;
                Ok::<_, glib::Error>(f)
            })
            .await;
            match r {
                Ok(Ok(f)) => {
                    UNDO.with_borrow_mut(|u| u.push(Action::Trash(vec![f.clone()])));
                    UNDO_STAMP.set(UNDO_STAMP.get() + 1);
                    me.show_created(&[f]);
                }
                Ok(Err(e)) => me.fail(e.message()),
                Err(_) => me.fail("It could not be saved"),
            }
        });
    }

    pub fn drop_files(
        self: &Rc<Self>,
        items: Vec<gio::File>,
        dest: gio::File,
        a: gdk::DragAction,
    ) -> bool {
        if items.is_empty() || items.iter().any(|i| i.equal(&dest)) {
            return false;
        }
        if dest.uri_scheme().as_deref() == Some("trash") {
            self.trash(items);
            return true;
        }
        if let Some(kind @ ("starred" | "tag")) = dest.uri_scheme().as_deref() {
            let v: Vec<String> = items.iter().map(|f| f.uri().into()).collect();
            let name = config::tag_name(&dest.uri());
            config::set_marks(|m| {
                // Dropping only ever adds.
                if kind == "starred" {
                    m.starred.extend(v);
                } else {
                    let new: Vec<String> = v.into_iter().filter(|u| !m.has(u, &name)).collect();
                    m.toggle_tag(&new, &name);
                }
            });
            self.marks_changed();
            return true;
        }
        if a == gdk::DragAction::MOVE {
            let items: Vec<_> = items
                .into_iter()
                .filter(|i| i.parent().is_none_or(|p| !p.equal(&dest)))
                .collect();
            if items.is_empty() {
                return false;
            }
            self.perform(Action::Move { items, dest });
        } else if a == gdk::DragAction::LINK {
            self.perform(Action::Link { items, dest });
        } else {
            self.perform(Action::Copy { items, dest });
        }
        true
    }

    fn marks_changed(self: &Rc<Self>) {
        for p in Self::every_pane() {
            if matches!(
                p.location().uri_scheme().as_deref(),
                Some("starred" | "tag")
            ) {
                p.refresh_soon();
            } else {
                p.touch_all();
                p.search_again();
            }
        }
        for w in Self::every_window() {
            if let Some(s) = w.side.borrow().as_ref() {
                s.recount();
            }
        }
        self.selection_changed(&self.pane());
    }

    /// The list of tags itself changed: names, colours, or how many there are.
    pub fn tags_changed(self: &Rc<Self>) {
        self.tags_now(None);
    }

    fn tags_now(self: &Rc<Self>, renamed: Option<(&str, &str)>) {
        for p in Self::every_pane() {
            p.refresh_marks(renamed);
            let l = p.location();
            if l.uri_scheme().as_deref() == Some("tag") {
                let name = config::tag_name(&l.uri());
                if !config::marks(|m| m.list.iter().any(|t| t.name == name)) {
                    p.go(gio::File::for_path(glib::home_dir()));
                }
            }
        }
        self.sidebar_changed();
        self.marks_changed();
        for w in Self::every_window() {
            let hooks: Vec<_> = w
                .tag_hooks
                .borrow()
                .iter()
                .map(|(_, f)| f.clone())
                .collect();
            hooks.iter().for_each(|f| f());
        }
    }

    pub fn tag_renamed(self: &Rc<Self>, old: &str, new: &str) {
        let names = (old, new);
        let (old, new) = (config::tag_uri(old), config::tag_uri(new));
        for p in Self::every_pane()
            .iter()
            .filter(|p| p.location().uri() == old)
        {
            p.go(gio::File::for_uri(&new));
        }
        self.tags_now(Some(names));
    }

    /// Calls `f` whenever the tags change, until `drop_tags_hook`.
    pub fn on_tags(&self, f: Rc<dyn Fn()>) -> u32 {
        let id = glib::random_int();
        self.tag_hooks.borrow_mut().push((id, f));
        id
    }
    pub fn drop_tags_hook(&self, id: u32) {
        self.tag_hooks.borrow_mut().retain(|(i, _)| *i != id);
    }

    /// `starred`, `tagged`, `untagged`, `tag:Name` or `kind:Images`.
    pub fn select_by(self: &Rc<Self>, what: &str) {
        let p = self.pane();
        let n = p.select_where(|i| {
            let u = i.uri();
            match what.split_once(':') {
                Some(("tag", t)) => config::marks(|m| m.has(&u, t)),
                Some((_, k)) => crate::kinds::FILTERS
                    .iter()
                    .any(|(n, kind)| *n == k && *kind == i.data().kind),
                None => config::marks(|m| match what {
                    "starred" => m.starred.contains(&u),
                    "tagged" => m.tags.contains_key(&u),
                    _ => !m.tags.contains_key(&u),
                }),
            }
        });
        if n > 0 {
            p.show_first_selected();
        }
        p.focus();
        self.toast(&match n {
            0 => "Nothing here matches".into(),
            1 => "1 item selected".to_string(),
            n => format!("{n} items selected"),
        });
    }

    /// Deletes trash that is older than the age set in Preferences, if one is.
    pub fn tidy_trash(self: &Rc<Self>) {
        thread_local!(static TIMER: Cell<bool> = const { Cell::new(false) });
        if !TIMER.replace(true) {
            glib::timeout_add_local(std::time::Duration::from_secs(6 * 3600), || {
                if let Some(w) = Self::current() {
                    w.tidy_trash();
                }
                glib::ControlFlow::Continue
            });
        }
        let days = config::get(|s| s.trash_days);
        if days == 0 {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            let old = gio::spawn_blocking(move || dialogs::old_trash(days))
                .await
                .unwrap_or_default();
            if !old.is_empty() {
                me.perform(Action::Purge(old));
            }
        });
    }

    fn toggle_tag(self: &Rc<Self>, t: &str) {
        let v: Vec<String> = self.pane().selected().iter().map(Item::uri).collect();
        config::set_marks(|m| {
            m.toggle_tag(&v, t);
        });
        self.marks_changed();
    }

    /// Stars or unstars, and stays open to show which it now is.
    fn star_row(self: &Rc<Self>, v: &[Item]) -> gtk::Button {
        let uris: Vec<String> = v.iter().map(Item::uri).collect();
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let show = {
            let label = label.clone();
            move || {
                let all = config::marks(|m| uris.iter().all(|u| m.starred.contains(u)));
                label.set_text(if all { "Unstar" } else { "Star" });
            }
        };
        show();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.append(&label);
        let k = gtk::Label::new(Some(&keys_of("star")));
        k.add_css_class("keys");
        line.append(&k);
        let b = gtk::Button::builder().child(&line).build();
        b.add_css_class("flat");
        b.add_css_class("switch");
        b.set_sensitive(
            self.actions
                .borrow()
                .iter()
                .any(|(n, a)| *n == "star" && a.is_enabled()),
        );
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.run("star");
                show();
            }
        });
        b
    }

    /// The Tag menu for what is selected. A tick means it has the tag already, and
    /// a line means only some of the selected files do. The menu stays open, so
    /// several tags can go on or come off in one visit.
    fn tag_menu(self: &Rc<Self>, v: &[Item]) -> gio::Menu {
        let uris: Rc<Vec<String>> = Rc::new(v.iter().map(Item::uri).collect());
        let first = gio::Menu::new();
        let mut rows = vec![];
        for (i, t) in config::marks(|m| m.list.clone()).into_iter().enumerate() {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 9);
            b.append(&pane::swatch(&t.color, &t.name));
            let l = gtk::Label::builder()
                .label(&t.name)
                .xalign(0.0)
                .hexpand(true)
                .build();
            b.append(&l);
            let c = gtk::CheckButton::builder().child(&b).build();
            c.add_css_class("tagrow");
            let show = {
                let (uris, name) = (uris.clone(), t.name.clone());
                move |c: &gtk::CheckButton| {
                    let n = config::marks(|m| uris.iter().filter(|u| m.has(u, &name)).count());
                    c.set_active(n == uris.len());
                    c.set_inconsistent(n > 0 && n < uris.len());
                }
            };
            show(&c);
            let busy = Cell::new(false);
            let (me, name) = (Rc::downgrade(self), t.name);
            c.connect_toggled(move |c| {
                if busy.replace(true) {
                    return;
                }
                if let Some(me) = me.upgrade() {
                    me.toggle_tag(&name);
                }
                show(c);
                busy.set(false);
            });
            let id = format!("tag{i}");
            let item = gio::MenuItem::new(None, None);
            item.set_attribute_value("custom", Some(&id.to_variant()));
            first.append_item(&item);
            rows.push((id, c.upcast()));
        }
        self.menu_rows.borrow_mut().extend(rows);
        let m = gio::Menu::new();
        m.append_section(None, &first);
        m.append_section(None, &section(&["new-tag", "edit-tags"]));
        m
    }

    /// Makes a place in `m` for a widget of our own.
    fn put(&self, m: &gio::Menu, w: &impl IsA<gtk::Widget>) {
        let mut rows = self.menu_rows.borrow_mut();
        let id = format!("row{}", rows.len());
        let item = gio::MenuItem::new(None, None);
        item.set_attribute_value("custom", Some(&id.to_variant()));
        m.append_item(&item);
        rows.push((id, w.clone().upcast()));
    }

    /// A tick, or a dot when there is a `target`, that leaves the menu open.
    fn switch(&self, m: &gio::Menu, action: &str, label: &str, target: Option<&str>) {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let text = gtk::Label::builder()
            .label(label)
            .xalign(0.0)
            .hexpand(true)
            .build();
        line.append(&text);
        let keys = target.map_or_else(|| keys_of(action), |t| keys_of(&format!("{action}-{t}")));
        if !keys.is_empty() {
            let k = gtk::Label::new(Some(&keys));
            k.add_css_class("keys");
            line.append(&k);
        }
        let c = gtk::CheckButton::builder().child(&line).build();
        c.add_css_class("switch");
        c.set_action_target_value(target.map(|t| t.to_variant()).as_ref());
        c.set_action_name(Some(&format!("win.{action}")));
        self.put(m, &c);
    }

    fn view_menu(self: &Rc<Self>) -> gio::Menu {
        let views = gio::Menu::new();
        for (n, label) in [("grid", "Grid"), ("list", "List"), ("compact", "Compact")] {
            self.switch(&views, "view", label, Some(n));
        }
        let reset = gio::Menu::new();
        reset.append_item(&entry_as("reset-view", "Reset this folder"));
        reset.append_item(&entry_as("reset-view-all", "Reset every folder"));
        views.append_section(None, &reset);
        let v = gio::Menu::new();
        v.append_submenu(Some("View"), &views);
        v.append_item(&entry("sort-panel"));
        self.switch(&v, "hidden", "Show hidden files", None);
        v
    }

    pub fn main_menu(self: &Rc<Self>) -> gio::Menu {
        self.menu_rows.borrow_mut().clear();
        let m = gio::Menu::new();
        m.append_section(
            None,
            &section(&["new-tab", "new-window", "new-folder", "new-file"]),
        );
        m.append_section(None, &section(&["undo", "redo"]));
        m.append_section(None, &select_menu());
        let v = self.view_menu();
        let panels = gio::Menu::new();
        for (a, label) in [
            ("sidebar", "Sidebar"),
            ("preview", "Preview panel"),
            ("terminal", "Terminal panel"),
            ("split", "Split view"),
            ("fullscreen", "Full screen"),
        ] {
            self.switch(&panels, a, label, None);
        }
        v.append_submenu(Some("Panels"), &panels);
        v.append_submenu(Some("Reset"), &reset_menu());
        m.append_section(None, &v);
        m.append_section(None, &custom_row("zoom"));
        let t = section(&[
            "usage",
            "drive-info",
            "duplicates",
            "compare",
            "edit-tags",
            "empty-trash",
            "empty-old",
        ]);
        let tools = gio::Menu::new();
        tools.append_submenu(Some("Tools"), &t);
        tools.append_item(&entry("palette"));
        m.append_section(None, &tools);
        m.append_section(None, &section(&["preferences", "shortcuts", "about"]));
        m
    }

    /// Widgets that belong in the menu made last.
    pub fn take_menu_rows(&self) -> Vec<(String, gtk::Widget)> {
        self.menu_rows.take()
    }

    /// Runs one of the user's own commands.
    fn custom(self: &Rc<Self>, i: usize) {
        let Some(a) = config::get(|s| s.actions.get(i).cloned()) else {
            return;
        };
        let p = self.pane();
        let files: Vec<String> = p
            .files()
            .iter()
            .filter_map(|f| f.path())
            .map(|p| quote(&p.to_string_lossy()))
            .collect();
        let dir = p
            .location()
            .path()
            .or_else(|| {
                p.files()
                    .first()
                    .and_then(|f| f.parent())
                    .and_then(|f| f.path())
            })
            .unwrap_or_else(glib::home_dir);
        let base = a.command.replace("{dir}", &quote(&dir.to_string_lossy()));
        let cmds: Vec<String> = if base.contains("{file}") {
            files.iter().map(|f| base.replace("{file}", f)).collect()
        } else {
            vec![base.replace("{files}", &files.join(" "))]
        };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                for c in cmds {
                    let o = std::process::Command::new("sh")
                        .arg("-c")
                        .arg(&c)
                        .current_dir(&dir)
                        .stdin(std::process::Stdio::null())
                        .output();
                    match o {
                        Ok(o) if o.status.success() => {}
                        Ok(o) => {
                            let e = String::from_utf8_lossy(&o.stderr);
                            return Err(e.lines().last().filter(|l| !l.is_empty()).map_or_else(
                                || format!("exit {}", o.status.code().unwrap_or(-1)),
                                String::from,
                            ));
                        }
                        Err(e) => return Err(e.to_string()),
                    }
                }
                Ok(())
            })
            .await;
            match r {
                Ok(Ok(())) => me.done(&format!("“{}” finished", a.name), ""),
                Ok(Err(e)) => me.fail(&format!("“{}” failed: {e}", a.name)),
                Err(_) => {}
            }
        });
    }

    fn terminal(self: &Rc<Self>) {
        if self.term_split.end_child().is_some() {
            // Hides it; a running program carries on.
            let had = self.term.borrow().as_ref().is_some_and(|t| t.has_focus());
            self.term_split.set_end_child(gtk::Widget::NONE);
            if had {
                self.pane().focus();
            }
            return;
        }
        let t = self.term.borrow().clone().unwrap_or_else(|| {
            let (a, b) = (Rc::downgrade(self), Rc::downgrade(self));
            Terminal::new(
                move || {
                    if let Some(w) = a.upgrade() {
                        w.term_split.set_end_child(gtk::Widget::NONE);
                        w.pane().focus();
                    }
                },
                move || b.upgrade()?.pane().location().path(),
            )
        });
        self.term_split.set_end_child(Some(&t.root));
        let h = self.term_split.height();
        self.term_split.set_position((h - 230).max(h / 2));
        if !t.running() {
            t.start(&self.pane().location().path().unwrap_or_else(glib::home_dir));
        }
        t.focus();
        self.term.replace(Some(t));
    }

    fn terminal_app(self: &Rc<Self>) {
        let Some(d) = self.pane().location().path() else {
            return;
        };
        for t in [
            "xdg-terminal-exec",
            "xorez-terminal",
            "ptyxis",
            "gnome-terminal",
            "kgx",
            "konsole",
            "xfce4-terminal",
            "alacritty",
            "kitty",
            "xterm",
        ] {
            let mut c = std::process::Command::new(t);
            c.current_dir(&d);
            if matches!(t, "gnome-terminal" | "ptyxis") {
                c.arg(format!("--working-directory={}", d.display()));
            }
            if t == "ptyxis" {
                c.arg("--new-window");
            }
            if let Ok(mut c) = c.stdin(std::process::Stdio::null()).spawn() {
                std::thread::spawn(move || c.wait());
                return;
            }
        }
        self.fail("No terminal app found. F4 opens the one built in.");
    }

    // ------------------------------------------------------------------------- jobs

    pub fn perform(self: &Rc<Self>, a: Action) {
        self.job(a, How::New);
    }

    fn job(self: &Rc<Self>, action: Action, how: How) {
        let ctl = Arc::new(Control::default());
        let (qtx, qrx) =
            async_channel::unbounded::<(Conflict, std::sync::mpsc::Sender<(Answer, bool)>)>();
        let ask: ops::Ask = Box::new(move |c| {
            let (tx, rx) = std::sync::mpsc::channel();
            if qtx.send_blocking((c, tx)).is_err() {
                return (Answer::Cancel, true);
            }
            rx.recv().unwrap_or((Answer::Cancel, true))
        });
        let me = self.clone();
        glib::spawn_future_local(async move {
            while let Ok((c, tx)) = qrx.recv().await {
                let _ = tx.send(dialogs::conflict(&me, c).await);
            }
        });
        let hold = self.app.hold();
        RUNNING.set(RUNNING.get() + 1);
        let row = self.job_row(&action.title(), &ctl, true);
        let rx = ops::spawn(action.clone(), ctl, ask);
        let me = self.clone();
        glib::spawn_future_local(async move {
            let out = rx.recv().await.unwrap_or_default();
            RUNNING.set(RUNNING.get().saturating_sub(1));
            row.set(true);
            std::mem::drop(hold);
            me.finished(action, how, out);
        });
    }

    /// A line above the status bar, shown only when work takes a moment.
    fn job_row(self: &Rc<Self>, title: &str, ctl: &Arc<Control>, can_stop: bool) -> Rc<Cell<bool>> {
        let done = Rc::new(Cell::new(false));
        let title = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let sub = gtk::Label::builder()
            .xalign(1.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::Middle)
            .build();
        sub.add_css_class("mut");
        sub.add_css_class("small");
        let bar = gtk::ProgressBar::new();
        let pause = icons::button("pause", "Pause");
        let stop = icons::button("x", "Stop");
        pause.set_visible(can_stop);
        stop.set_visible(can_stop);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&title);
        line.append(&sub);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&line);
        text.append(&bar);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("job");
        row.append(&text);
        row.append(&pause);
        row.append(&stop);
        let c = ctl.clone();
        pause.connect_clicked(move |b| {
            let on = !c.paused.load(Ordering::Relaxed);
            c.paused.store(on, Ordering::Relaxed);
            b.set_child(Some(&icons::image(if on { "play" } else { "pause" })));
            b.set_tooltip_text(Some(if on { "Carry on" } else { "Pause" }));
        });
        let c = ctl.clone();
        stop.connect_clicked(move |b| {
            c.cancel.cancel();
            b.set_sensitive(false);
        });
        let (jobs, d, c) = (self.jobs.downgrade(), done.clone(), ctl.clone());
        let mut ticks = 0u32;
        let mut rate = 0.0f64;
        let mut last = 0u64;
        glib::timeout_add_local(std::time::Duration::from_millis(125), move || {
            let Some(jobs) = jobs.upgrade() else {
                return glib::ControlFlow::Break;
            };
            ticks += 1;
            if d.get() {
                if row.parent().is_some() {
                    jobs.remove(&row);
                }
                jobs.set_visible(jobs.first_child().is_some());
                return glib::ControlFlow::Break;
            }
            if ticks == 3 {
                jobs.append(&row);
                jobs.set_visible(true);
            }
            let p = c.progress.lock().unwrap().clone();
            if c.paused.load(Ordering::Relaxed) {
                sub.set_text("Paused");
                return glib::ControlFlow::Continue;
            }
            let now = p.done_bytes.saturating_sub(last) as f64 * 8.0;
            last = p.done_bytes;
            rate = if rate == 0.0 {
                now
            } else {
                rate * 0.9 + now * 0.1
            };
            if p.total_bytes > 0 {
                bar.set_fraction((p.done_bytes as f64 / p.total_bytes as f64).min(1.0));
                let left = p.total_bytes.saturating_sub(p.done_bytes) as f64 / rate.max(1.0);
                let eta = if ticks < 12 || rate < 1.0 {
                    String::new()
                } else {
                    format!("  {}", eta(left))
                };
                sub.set_text(&format!(
                    "{}  {} of {}  {}/s{eta}",
                    p.current,
                    glib::format_size(p.done_bytes),
                    glib::format_size(p.total_bytes),
                    glib::format_size(rate as u64)
                ));
            } else if p.total_files > 1 {
                bar.set_fraction((p.done_files as f64 / p.total_files as f64).min(1.0));
                sub.set_text(&format!(
                    "{}  {} of {}",
                    p.current, p.done_files, p.total_files
                ));
            } else {
                bar.pulse();
                sub.set_text(&p.current);
            }
            glib::ControlFlow::Continue
        });
        done
    }

    fn finished(self: &Rc<Self>, action: Action, how: How, out: ops::Outcome) {
        if let Some(inv) = out.inverse.clone() {
            UNDO_STAMP.set(UNDO_STAMP.get() + 1);
            if let Action::Relocate(pairs) = &inv {
                let v: Vec<_> = pairs
                    .iter()
                    .map(|(to, from)| (from.uri().to_string(), to.uri().to_string()))
                    .collect();
                config::follow(&v);
            }
            match how {
                How::New => {
                    REDO.with_borrow_mut(Vec::clear);
                    UNDO.with_borrow_mut(|u| u.push(inv));
                }
                How::Undo => REDO.with_borrow_mut(|u| u.push(inv)),
                How::Redo => UNDO.with_borrow_mut(|u| u.push(inv)),
            }
            UNDO.with_borrow_mut(|u| {
                if u.len() > 100 {
                    u.remove(0);
                }
            });
        }
        // Every view and count catches up now, without waiting to be told by the disk.
        Self::every_pane().iter().for_each(|p| p.refresh_soon());
        self.live();
        self.show_created(&out.created);
        self.selection_changed(&self.pane());

        if !out.untrashable.is_empty() {
            let v = out.untrashable;
            let me = self.clone();
            glib::spawn_future_local(async move {
                let what = if let [f] = v.as_slice() {
                    format!("“{}” is", ops::display_name(f))
                } else {
                    format!("{} items are", v.len())
                };
                if dialogs::confirm(
                    &me,
                    "There is no trash here",
                    &format!("{what} on a drive without a trash. Delete for good instead?"),
                    "Delete",
                    true,
                )
                .await
                {
                    me.perform(Action::Delete(v));
                }
            });
        }
        if let (
            true,
            Action::Extract {
                archives, password, ..
            },
        ) = (out.needs_password, &action)
        {
            let a = archives[0].clone();
            let me = self.clone();
            let name = a
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            dialogs::password(self, &name, password.is_some(), move |p| {
                me.extract(a.clone(), Some(p))
            });
            return;
        }
        if !out.errors.is_empty() {
            let n = out.errors.len();
            if n == 1 {
                self.fail(&format!("{}: {}", out.errors[0].0, out.errors[0].1));
            } else {
                let heading = format!("{n} items had a problem");
                notify::desktop(&self.app, Tone::Bad, &heading, &action.detail(), None);
                dialogs::errors(self, &heading, &out.errors);
            }
            return;
        }
        if out.cancelled {
            self.tell("Stopped");
            return;
        }
        let quiet =
            matches!(action, Action::NewFolder(_) | Action::NewFile { .. }) && how == How::New;
        let text = match how {
            How::Undo => "Undone".into(),
            How::Redo => "Done again".into(),
            How::New => action.past(),
        };
        let undoable = out.inverse.is_some() && !quiet;
        if undoable {
            let t = notify::banner(Tone::Good, &text);
            if how == How::New {
                t.set_button_label(Some("Undo"));
                t.set_action_name(Some("win.undo"));
            }
            self.show_toast(t);
        } else if matches!(action, Action::Delete(_) | Action::Purge(_)) {
            self.toast(&text);
        }
        if action.notable() && (undoable || out.inverse.is_none()) {
            let undo = (undoable
                && how == How::New
                && matches!(action, Action::Move { .. } | Action::Trash(_)))
            .then(|| UNDO_STAMP.get());
            notify::desktop(&self.app, Tone::Good, &text, &action.detail(), undo);
        }
    }

    fn show_created(self: &Rc<Self>, v: &[gio::File]) {
        let Some(dir) = v.first().and_then(|f| f.parent()) else {
            return;
        };
        let p = self.pane();
        if p.location().equal(&dir) && !p.searching.get() {
            p.select_after_load(v.iter().map(|f| f.uri().into()).collect());
            p.refresh_soon();
        }
    }

    // ------------------------------------------------------------------------- menus

    pub fn context_menu(self: &Rc<Self>, p: &Rc<Pane>, on_item: bool) -> gio::Menu {
        self.menu_rows.borrow_mut().clear();
        let m = gio::Menu::new();
        let s = p.selected();
        let l = p.location();
        if l.uri_scheme().as_deref() == Some("trash") {
            m.append_section(
                None,
                &section(if on_item {
                    &["restore", "properties"]
                } else {
                    &["empty-trash", "empty-old"]
                }),
            );
            m.append_section(
                None,
                &section(if on_item {
                    &["delete", "select-all"]
                } else {
                    &["select-all"]
                }),
            );
            return m;
        }
        let real = !pane::is_virtual(&l);
        if !on_item {
            if real {
                m.append_section(None, &section(&["new-folder", "new-file", "paste"]));
            }
            m.append_section(None, &select_menu());
            m.append_section(None, &self.view_menu());
            if real {
                let g = section(&["open-terminal", "open-admin"]);
                g.prepend_item(&self.bookmark_entry(&l));
                m.append_section(None, &g);
            }
            return m;
        }
        let dir = s.first().is_some_and(|i| i.data().is_dir);
        let image = matches!(s.as_slice(), [one] if is_image(&one.data()));
        let open = section(if dir {
            &["open", "open-tab"]
        } else if image {
            &["open-image", "open-with", "look"]
        } else {
            &["open", "open-with", "look"]
        });
        if let (true, [one]) = (dir, s.as_slice()) {
            open.append_item(&self.bookmark_entry(&one.file()));
        }
        m.append_section(None, &open);
        m.append_section(
            None,
            &section(&["cut", "copy", "copy-path", "copy-to", "move-to"]),
        );
        let edit = section(if s.len() > 1 {
            &["batch-rename", "duplicate"]
        } else {
            &["rename", "duplicate"]
        });
        if s.iter().all(|i| pane::is_archive(&i.data())) {
            edit.append_item(&entry("extract"));
        } else {
            edit.append_item(&entry("compress"));
        }
        m.append_section(None, &edit);
        if self.other().is_some() {
            m.append_section(None, &section(&["copy-across", "move-across"]));
        }
        let mark = gio::Menu::new();
        self.put(&mark, &self.star_row(&s));
        mark.append_submenu(Some("Tag"), &self.tag_menu(&s));
        let own = config::get(|s| s.actions.clone());
        if !own.is_empty() {
            let a = gio::Menu::new();
            for (i, x) in own.iter().enumerate() {
                a.append(Some(&x.name), Some(&format!("win.custom::{i}")));
            }
            mark.append_submenu(Some("Your actions"), &a);
        }
        m.append_section(None, &mark);
        m.append_section(None, &section(&["select-all"]));
        m.append_section(None, &section(&["trash", "properties"]));
        m
    }

    fn bookmark_entry(&self, f: &gio::File) -> gio::MenuItem {
        let u = f.uri().to_string();
        let there = config::bookmarks().iter().any(|(x, _)| *x == u);
        entry_as(
            "bookmark",
            if there {
                "Remove from sidebar"
            } else {
                "Add to sidebar"
            },
        )
    }

    /// What a command is called right now, for the palette.
    pub fn label_for(&self, c: &commands::Command) -> String {
        if c.action == "star" {
            let s = self.pane().selected();
            let all =
                !s.is_empty() && config::marks(|m| s.iter().all(|i| m.starred.contains(&i.uri())));
            return if all { "Unstar" } else { "Star" }.into();
        }
        c.label.into()
    }
}

fn eta(s: f64) -> String {
    let s = s as u64;
    match s {
        0..=59 => format!("{s} s left"),
        60..=3599 => format!("{} min left", s.div_ceil(60)),
        _ => format!("{} h {} min left", s / 3600, s % 3600 / 60),
    }
}

fn entry(action: &str) -> gio::MenuItem {
    let c = commands::get(action);
    let i = gio::MenuItem::new(Some(c.label), Some(&format!("win.{action}")));
    if let Some(k) = c.keys.first() {
        i.set_attribute_value("accel", Some(&k.to_variant()));
    }
    i
}

fn section(actions: &[&str]) -> gio::Menu {
    let m = gio::Menu::new();
    actions.iter().for_each(|a| m.append_item(&entry(a)));
    m
}

fn entry_as(action: &str, label: &str) -> gio::MenuItem {
    let i = entry(action);
    i.set_label(Some(label));
    i
}

fn select_menu() -> gio::Menu {
    let m = section(&["select-all", "select-none", "select-invert"]);
    m.append_item(&entry("select-panel"));
    m.append_item(&entry("select-pattern"));
    let out = gio::Menu::new();
    out.append_submenu(Some("Select"), &m);
    out
}

fn reset_menu() -> gio::Menu {
    let m = gio::Menu::new();
    for part in [
        &[("reset-search", "Search")][..],
        &[
            ("reset-sort", "Sort, this folder"),
            ("reset-sort-all", "Sort, every folder"),
            ("reset-view", "View and icon size, this folder"),
            ("reset-view-all", "View and icon size, every folder"),
        ],
        &[
            ("reset-sidebar", "Hidden sidebar places"),
            ("reset-settings", "All settings…"),
        ],
    ] {
        let s = gio::Menu::new();
        part.iter()
            .for_each(|(a, label)| s.append_item(&entry_as(a, label)));
        m.append_section(None, &s);
    }
    m
}

/// A place in a menu for a widget of our own.
fn custom_row(id: &str) -> gio::Menu {
    let i = gio::MenuItem::new(None, None);
    i.set_attribute_value("custom", Some(&id.to_variant()));
    let m = gio::Menu::new();
    m.append_item(&i);
    m
}

/// A shortcut as it is read, such as Ctrl+H.
fn keys_of(action: &str) -> String {
    commands::get(action)
        .keys
        .first()
        .and_then(|k| gtk::accelerator_parse(*k))
        .map(|(key, mods)| gtk::accelerator_get_label(key, mods).to_string())
        .unwrap_or_default()
}
