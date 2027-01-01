//! The terminal under the files.

use super::icons;
use gtk::{gio, glib, pango, prelude::*};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use vte::prelude::*;

const ANSI: [&str; 16] = [
    "#4a4a4a", "#dd8b7c", "#8fbf9f", "#d6b97a", "#8fb0d6", "#c79ac0", "#86c2c4", "#c4c4c4",
    "#808080", "#eda294", "#a8d4b6", "#e8ce93", "#a9c6e8", "#dab1d4", "#a0d8da", "#ffffff",
];

pub struct Terminal {
    pub root: gtk::Box,
    term: vte::Terminal,
    path: gtk::Label,
    pid: Rc<Cell<Option<glib::Pid>>>,
}

fn shell() -> String {
    // The login shell, not $SHELL alone: a launcher may not pass that on.
    let from_login = unsafe {
        let p = libc::getpwuid(libc::getuid());
        if p.is_null() || (*p).pw_shell.is_null() {
            None
        } else {
            std::ffi::CStr::from_ptr((*p).pw_shell)
                .to_str()
                .ok()
                .map(String::from)
        }
    };
    from_login
        .filter(|s| Path::new(s).is_file())
        .unwrap_or_else(|| "/bin/sh".into())
}

impl Terminal {
    pub fn new(
        on_close: impl Fn() + 'static,
        folder: impl Fn() -> Option<PathBuf> + 'static,
    ) -> Rc<Self> {
        let term = vte::Terminal::builder()
            .vexpand(true)
            .hexpand(true)
            .scrollback_lines(10_000)
            .build();
        let c = icons::rgba;
        let pal: Vec<_> = ANSI.iter().map(|s| c(s)).collect();
        term.set_colors(
            Some(&c("#eeeeee")),
            Some(&c("#181818")),
            &pal.iter().collect::<Vec<_>>(),
        );
        term.set_color_cursor(Some(&c("#c45cff")));
        term.set_color_highlight(Some(&c("#3d2552")));
        term.set_color_highlight_foreground(Some(&c("#eeeeee")));
        term.set_font(Some(&pango::FontDescription::from_string(
            "Liberation Mono, Ubuntu Mono, monospace 10.5",
        )));
        term.set_cell_height_scale(1.14);
        let path = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::Start)
            .build();
        path.add_css_class("mut");
        path.add_css_class("small");
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        head.add_css_class("term-head");
        let here = icons::button("refresh-cw", "Restart in the open folder");
        let close = icons::button("x", "Close terminal");
        head.append(&path);
        head.append(&here);
        head.append(&close);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("term");
        root.append(&head);
        root.append(&gtk::ScrolledWindow::builder().child(&term).build());
        let t = Rc::new(Self {
            root,
            term,
            path,
            pid: Rc::default(),
        });
        let on_close = Rc::new(on_close);
        let oc = on_close.clone();
        close.connect_clicked(move |_| oc());
        let me = Rc::downgrade(&t);
        here.connect_clicked(move |_| {
            if let (Some(me), Some(p)) = (me.upgrade(), folder()) {
                me.stop();
                me.start(&p);
            }
        });
        let pid = t.pid.clone();
        t.term.connect_child_exited(move |t, _| {
            // A restart has already put a new shell in place.
            if pid.get().is_none() {
                return;
            }
            pid.set(None);
            t.reset(true, true);
            on_close();
        });
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (k, copy) in [("<Ctrl><Shift>c", true), ("<Ctrl><Shift>v", false)] {
            let w = t.term.downgrade();
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(k),
                Some(gtk::CallbackAction::new(move |_, _| {
                    if let Some(t) = w.upgrade() {
                        if copy {
                            t.copy_clipboard_format(vte::Format::Text)
                        } else {
                            t.paste_clipboard()
                        }
                    }
                    glib::Propagation::Stop
                })),
            ));
        }
        t.term.add_controller(keys);
        t
    }

    pub fn running(&self) -> bool {
        self.pid.get().is_some()
    }
    /// Where the shell is now, which may not be where it started.
    pub fn folder(&self) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/cwd", self.pid.get()?.0)).ok()
    }
    pub fn focus(&self) {
        self.term.grab_focus();
    }
    pub fn has_focus(&self) -> bool {
        self.term.has_focus()
    }

    pub fn stop(&self) {
        if let Some(p) = self.pid.take() {
            unsafe {
                libc::kill(p.0, libc::SIGHUP);
            }
        }
    }

    pub fn start(&self, dir: &Path) {
        self.path.set_text(&dir.display().to_string());
        self.term.reset(true, true);
        let pid = self.pid.clone();
        let term = self.term.clone();
        self.term.spawn_async(
            vte::PtyFlags::DEFAULT,
            dir.to_str(),
            &[&shell()],
            &["TERM_PROGRAM=xorez-files"],
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            gio::Cancellable::NONE,
            move |r| match r {
                Ok(p) => pid.set(Some(p)),
                Err(e) => {
                    term.feed(format!("Could not start the shell: {}\r\n", e.message()).as_bytes())
                }
            },
        );
    }
}
