//! Where you are, as buttons. Click the empty part or press Ctrl+L to type.

use super::icons;
use super::pane;
use super::window::Window;
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub struct PathBar {
    pub root: gtk::Stack,
    crumbs: gtk::Box,
    scroll: gtk::ScrolledWindow,
    entry: gtk::Entry,
    pop: gtk::Popover,
    list: gtk::ListBox,
    found: RefCell<Vec<String>>,
    here: RefCell<Option<gio::File>>,
    win: Weak<Window>,
}

impl PathBar {
    pub fn new(win: Weak<Window>) -> Rc<Self> {
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&crumbs)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::External)
            .hexpand(true)
            .build();
        let entry = gtk::Entry::builder().hexpand(true).build();
        let root = gtk::Stack::builder().hexpand(true).build();
        root.add_css_class("pathbar");
        root.set_overflow(gtk::Overflow::Hidden);
        root.add_named(&scroll, Some("crumbs"));
        root.add_named(&entry, Some("entry"));
        let list = gtk::ListBox::new();
        list.add_css_class("boxed");
        let pop = gtk::Popover::builder()
            .child(&list)
            .autohide(false)
            .has_arrow(false)
            .position(gtk::PositionType::Bottom)
            .build();
        pop.set_parent(&entry);
        pop.set_can_focus(false);
        let b = Rc::new(Self {
            root,
            crumbs,
            scroll,
            entry,
            pop,
            list,
            found: Default::default(),
            here: Default::default(),
            win,
        });

        let g = gtk::GestureClick::new();
        let me = Rc::downgrade(&b);
        g.connect_released(move |_, _, _, _| {
            if let Some(me) = me.upgrade() {
                me.edit();
            }
        });
        b.scroll.add_controller(g);

        let me = Rc::downgrade(&b);
        b.entry.connect_activate(move |e| {
            if let Some(me) = me.upgrade() {
                me.commit(&e.text());
            }
        });
        let me = Rc::downgrade(&b);
        b.entry.connect_changed(move |e| {
            if let Some(me) = me
                .upgrade()
                .filter(|_| e.has_focus() || e.focus_child().is_some())
            {
                me.suggest();
            }
        });
        let kc = gtk::EventControllerKey::new();
        kc.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = Rc::downgrade(&b);
        kc.connect_key_pressed(move |_, k, _, _| {
            let Some(me) = me.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match k {
                gdk::Key::Escape => me.stop(true),
                gdk::Key::Tab => {
                    let f = me.found.borrow().clone();
                    if let Some(t) = common(&f) {
                        me.entry.set_text(&t);
                        me.entry.set_position(-1);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        b.entry.add_controller(kc);
        let fc = gtk::EventControllerFocus::new();
        let me = Rc::downgrade(&b);
        fc.connect_leave(move |_| {
            if let Some(me) = me.upgrade() {
                me.stop(false);
            }
        });
        b.entry.add_controller(fc);
        let me = Rc::downgrade(&b);
        b.list.connect_row_activated(move |_, r| {
            if let Some(me) = me.upgrade() {
                let t = me.found.borrow().get(r.index() as usize).cloned();
                if let Some(t) = t {
                    me.commit(&t);
                }
            }
        });
        b
    }

    pub fn show(self: &Rc<Self>, f: &gio::File) {
        self.here.replace(Some(f.clone()));
        while let Some(c) = self.crumbs.first_child() {
            self.crumbs.remove(&c);
        }
        let mut chain = vec![f.clone()];
        if !pane::is_virtual(f) {
            let home = gio::File::for_path(glib::home_dir());
            while let Some(p) = chain
                .last()
                .filter(|l| !l.equal(&home))
                .and_then(|l| l.parent())
            {
                chain.push(p);
            }
        }
        chain.reverse();
        let n = chain.len();
        for (i, c) in chain.into_iter().enumerate() {
            if i > 0 {
                let s = icons::image("chevron-right");
                s.set_pixel_size(12);
                s.add_css_class("sep");
                self.crumbs.append(&s);
            }
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 7);
            if i == 0 {
                let glyph = match c.uri_scheme().as_deref() {
                    Some("trash") => "trash-2",
                    Some("recent") => "clock",
                    Some("starred") => "star",
                    Some("tag") => "tag",
                    Some("file") if c.path().is_some_and(|p| p == glib::home_dir()) => "house",
                    Some("file") => "hard-drive",
                    _ => "server",
                };
                row.append(&icons::image(glyph));
            }
            let text = pane::title_of(&c);
            if text != "/" {
                row.append(
                    &gtk::Label::builder()
                        .label(&text)
                        .ellipsize(gtk::pango::EllipsizeMode::Middle)
                        .max_width_chars(28)
                        .build(),
                );
            }
            let b = gtk::Button::builder().child(&row).build();
            b.add_css_class("flat");
            if i + 1 == n {
                b.add_css_class("last");
            }
            let (win, to) = (self.win.clone(), c.clone());
            b.connect_clicked(move |_| {
                if let Some(w) = win.upgrade() {
                    w.pane().go(to.clone());
                }
            });
            let win = self.win.clone();
            pane::add_drop(&b, move || {
                Some((win.upgrade()?, c.clone())).filter(|(_, c)| {
                    !matches!(
                        c.uri_scheme().as_deref(),
                        Some("recent" | "starred" | "tag")
                    )
                })
            });
            self.crumbs.append(&b);
        }
        self.stop(false);
        // Long paths: keep the end in view.
        let a = self.scroll.hadjustment();
        glib::idle_add_local_once(move || a.set_value(a.upper()));
    }

    pub fn edit(&self) {
        let t = self
            .here
            .borrow()
            .as_ref()
            .map(super::clipboard::name_or_uri)
            .unwrap_or_default();
        self.entry
            .set_text(&if t.ends_with('/') || t.contains("://") {
                t
            } else {
                t + "/"
            });
        self.root.set_visible_child_name("entry");
        // Taking the focus selects everything, so typing starts a new path.
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
        let e = self.entry.clone();
        glib::idle_add_local_once(move || e.select_region(0, -1));
    }

    fn stop(&self, refocus: bool) {
        self.pop.popdown();
        self.root.set_visible_child_name("crumbs");
        if refocus {
            if let Some(w) = self.win.upgrade() {
                w.pane().focus();
            }
        }
    }

    fn commit(&self, text: &str) {
        let Some(w) = self.win.upgrade() else { return };
        let base = self.here.borrow().as_ref().and_then(|f| f.path());
        let f = resolve(text.trim(), base.as_deref());
        self.stop(false);
        w.open_location(f);
    }

    fn suggest(&self) {
        let text = self.entry.text().to_string();
        let v = matches(
            &text,
            self.here
                .borrow()
                .as_ref()
                .and_then(|f| f.path())
                .as_deref(),
        );
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        for s in v.iter().take(8) {
            let l = gtk::Label::builder()
                .label(s)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::Start)
                .build();
            self.list.append(&l);
        }
        let show = !v.is_empty();
        self.found.replace(v);
        if show {
            self.pop.set_size_request(self.root.width().min(520), -1);
            self.pop.popup();
        } else {
            self.pop.popdown();
        }
    }

    pub fn dispose(&self) {
        self.pop.unparent();
    }
}

pub fn resolve(text: &str, base: Option<&std::path::Path>) -> gio::File {
    if text.contains("://") || text.starts_with("trash:") || text.starts_with("recent:") {
        return gio::File::for_uri(text);
    }
    let p = if text == "~" {
        glib::home_dir()
    } else if let Some(r) = text.strip_prefix("~/") {
        glib::home_dir().join(r)
    } else {
        base.unwrap_or(&glib::home_dir()).join(text)
    };
    gio::File::for_path(p)
}

/// Folders that begin with what has been typed so far.
fn matches(text: &str, base: Option<&std::path::Path>) -> Vec<String> {
    if text.contains("://") || text.is_empty() {
        return vec![];
    }
    let (dir, part) = text
        .rsplit_once('/')
        .map_or(("", text), |(d, p)| (&text[..d.len() + 1], p));
    let Some(real) = resolve(if dir.is_empty() { "." } else { dir }, base)
        .path()
        .filter(|p| !p.starts_with("/run/user"))
    else {
        return vec![];
    };
    let low = part.to_lowercase();
    let mut v: Vec<String> = std::fs::read_dir(real)
        .into_iter()
        .flatten()
        .flatten()
        .take(20_000)
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let ok = n.to_lowercase().starts_with(&low)
                && (!n.starts_with('.') || part.starts_with('.'));
            (ok && e.path().is_dir()).then(|| format!("{dir}{n}/"))
        })
        .collect();
    v.sort_by(|a, b| super::item::natural(a.trim_end_matches('/'), b.trim_end_matches('/')));
    v
}

fn common(v: &[String]) -> Option<String> {
    let first = v.first()?;
    let n = first
        .chars()
        .enumerate()
        .take_while(|(i, c)| v.iter().all(|s| s.chars().nth(*i) == Some(*c)))
        .count();
    Some(first.chars().take(n).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_paths() {
        let t = tempfile::tempdir().unwrap();
        for d in ["Photos", "photos-old", ".config", "Work"] {
            std::fs::create_dir(t.path().join(d)).unwrap();
        }
        let v = matches("ph", Some(t.path()));
        assert_eq!(v, ["Photos/", "photos-old/"]);
        assert_eq!(
            matches(&format!("{}/.c", t.path().display()), None).len(),
            1
        );
        assert_eq!(common(&["ab/".into(), "abc/".into()]).unwrap(), "ab");
        assert_eq!(
            resolve("../x", Some(std::path::Path::new("/a/b")))
                .path()
                .unwrap(),
            std::path::Path::new("/a/x")
        );
        assert_eq!(resolve("sftp://h/x", None).uri_scheme().unwrap(), "sftp");
    }
}
