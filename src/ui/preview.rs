//! What a file looks like: used by the side panel and by quick look.

use super::icons::{self, FileIcon};
use super::item::{self, Item};
use super::pane::dot;
use crate::kinds::{extension, Kind};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use sv::prelude::*;

const TEXT_MAX: u64 = 256 << 10;

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// One line of a list of facts. Plain rows, because newer GTK reserves far too much
/// height for wrapped text inside a grid.
pub fn fact(g: &gtk::Box, key: &str, value: &str) -> gtk::Label {
    let k = gtk::Label::builder()
        .label(key)
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .width_chars(11)
        .max_width_chars(11)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    k.add_css_class("key");
    let v = gtk::Label::builder()
        .label(value)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .selectable(true)
        .hexpand(true)
        .build();
    v.set_focusable(false);
    v.set_width_chars(16);
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.append(&k);
    r.append(&v);
    g.append(&r);
    v
}

pub fn facts_grid() -> gtk::Box {
    let g = gtk::Box::new(gtk::Orientation::Vertical, 7);
    g.set_hexpand(true);
    g.add_css_class("facts");
    g
}

pub fn panel(b: &gtk::Box, items: &[Item], here: &gio::File) {
    clear(b);
    let Some(it) = items.first() else {
        let i = gtk::Image::builder().pixel_size(84).margin_top(26).build();
        i.set_paintable(Some(&FileIcon::new(
            icons::Look {
                kind: Kind::Folder,
                glyph: item::place_glyph(here),
                ..Default::default()
            },
            84,
        )));
        b.append(&i);
        let l = gtk::Label::builder()
            .label(super::pane::title_of(here))
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .build();
        l.add_css_class("strong");
        b.append(&l);
        let l = gtk::Label::new(Some("Select a file to see it here"));
        l.add_css_class("mut");
        l.add_css_class("small");
        b.append(&l);
        return;
    };
    if items.len() > 1 {
        let size: u64 = items.iter().map(|i| i.data().size).sum();
        let folders = items.iter().filter(|i| i.data().is_dir).count();
        let i = icons::image("copy-check");
        i.set_pixel_size(52);
        i.set_margin_top(40);
        i.add_css_class("mut");
        b.append(&i);
        let l = gtk::Label::new(Some(&format!("{} selected", items.len())));
        l.add_css_class("h1");
        b.append(&l);
        let g = facts_grid();
        fact(&g, "Folders", &folders.to_string());
        fact(&g, "Files", &(items.len() - folders).to_string());
        fact(&g, "Size", &glib::format_size(size));
        b.append(&g);
        return;
    }
    let v = view(it, false);
    b.append(&v);
    let d = it.data();
    let l = gtk::Label::builder()
        .label(&d.name)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0)
        .selectable(true)
        .build();
    l.set_focusable(false);
    l.add_css_class("strong");
    b.append(&l);
    let tags = it.tags();
    if !tags.is_empty() {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        for t in tags {
            r.append(&dot(&t));
            r.append(&gtk::Label::new(Some(&t)));
        }
        b.append(&r);
    }
    let g = facts_grid();
    fact(&g, "Type", &d.type_text());
    if !d.is_dir {
        fact(&g, "Size", &glib::format_size(d.size));
    }
    fact(
        &g,
        if d.trashed.is_some() {
            "Deleted"
        } else {
            "Changed"
        },
        &item::date(d.mtime),
    );
    if let Some(l) = &d.link {
        fact(&g, "Links to", &l.display().to_string());
    }
    if let (true, Some(n)) = (d.trashed.is_some(), &d.note) {
        fact(&g, "From", n);
    }
    b.append(&g);
    details(&g, d.file.path(), d.kind, d.is_dir);
}

/// Dimensions, camera, artist and so on, read off the main thread.
pub fn details(g: &gtk::Box, path: Option<PathBuf>, kind: Kind, is_dir: bool) {
    let Some(path) = path.filter(|p| !p.starts_with("/run/user")) else {
        return;
    };
    let g = g.downgrade();
    glib::spawn_future_local(async move {
        let v = gio::spawn_blocking(move || {
            if is_dir {
                let n = std::fs::read_dir(&path).map(|r| r.count()).ok();
                return n
                    .map(|n| {
                        vec![(
                            "Inside",
                            if n == 1 {
                                "1 item".into()
                            } else {
                                format!("{n} items")
                            },
                        )]
                    })
                    .unwrap_or_default();
            }
            std::panic::catch_unwind(|| read_details(&path, kind)).unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        if let Some(g) = g.upgrade() {
            for (k, v) in v {
                fact(&g, k, &v);
            }
        }
    });
}

fn read_details(p: &Path, kind: Kind) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    match kind {
        Kind::Image => {
            if let Some((w, h)) = image::ImageReader::open(p)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.into_dimensions().ok())
            {
                out.push(("Pixels", format!("{w} × {h}")));
            }
            let f = std::fs::File::open(p).ok();
            if let Some(x) = f.and_then(|f| {
                exif::Reader::new()
                    .read_from_container(&mut std::io::BufReader::new(f))
                    .ok()
            }) {
                for (name, tag) in [
                    ("Camera", exif::Tag::Model),
                    ("Taken", exif::Tag::DateTimeOriginal),
                    ("Lens", exif::Tag::LensModel),
                    ("Exposure", exif::Tag::ExposureTime),
                    ("Aperture", exif::Tag::FNumber),
                    ("ISO", exif::Tag::PhotographicSensitivity),
                ] {
                    if let Some(f) = x.get_field(tag, exif::In::PRIMARY) {
                        out.push((
                            name,
                            f.display_value()
                                .with_unit(&x)
                                .to_string()
                                .trim_matches('"')
                                .to_string(),
                        ));
                    }
                }
            }
        }
        Kind::Audio => {
            use lofty::prelude::*;
            if let Ok(f) = lofty::read_from_path(p) {
                if let Some(t) = f.primary_tag().or(f.first_tag()) {
                    for (n, v) in [
                        ("Title", t.title()),
                        ("Artist", t.artist()),
                        ("Album", t.album()),
                    ] {
                        if let Some(v) = v {
                            out.push((n, v.into_owned()));
                        }
                    }
                }
                let s = f.properties().duration().as_secs();
                if s > 0 {
                    out.push(("Length", format!("{}:{:02}", s / 60, s % 60)));
                }
                if let Some(b) = f.properties().audio_bitrate() {
                    out.push(("Bitrate", format!("{b} kbit/s")));
                }
            }
        }
        _ => {}
    }
    out
}

fn has_media() -> bool {
    gio::IOExtensionPoint::lookup("gtk-media-file")
        .is_some_and(|p| p.extensions().iter().any(|e| !e.name().contains("nothing")))
}

/// The file itself, as large as asked.
pub fn view(it: &Item, big: bool) -> gtk::Widget {
    let d = it.data().clone();
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.add_css_class("frame");
    frame.set_overflow(gtk::Overflow::Hidden);
    if big {
        frame.set_vexpand(true);
        frame.set_hexpand(true);
    }
    let icon = {
        let side = if big { 160 } else { 104 };
        let i = gtk::Image::builder()
            .pixel_size(side)
            .vexpand(big)
            .margin_top(24)
            .margin_bottom(24)
            .build();
        i.set_paintable(Some(&FileIcon::new(it.look(), side)));
        i
    };
    frame.append(&icon);
    let Some(path) = d.file.path().filter(|_| !d.is_dir) else {
        return frame.upcast();
    };
    let remote = path.starts_with("/run/user");
    // By the shown name: a file in the trash can be stored under another one.
    let ext = extension(&d.name);

    if big && matches!(d.kind, Kind::Video | Kind::Audio) && has_media() {
        let m = gtk::MediaFile::for_file(&d.file);
        if d.kind == Kind::Video {
            frame.remove(&icon);
            let v = gtk::Video::builder()
                .media_stream(&m)
                .autoplay(true)
                .vexpand(true)
                .build();
            frame.append(&v);
        } else {
            let c = gtk::MediaControls::new(Some(&m));
            m.play();
            frame.append(&c);
        }
        let m2 = m.clone();
        frame.connect_unrealize(move |_| m2.pause());
        return frame.upcast();
    }

    let texty =
        matches!(d.kind, Kind::Code | Kind::Document | Kind::Sheet) || d.mime.starts_with("text/");
    if matches!(d.kind, Kind::Image | Kind::Pdf | Kind::Video | Kind::Audio) && !remote {
        let side = if big { 1800 } else { 560 };
        let (f, i) = (frame.downgrade(), icon);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                std::panic::catch_unwind(|| crate::thumbs::render(&path, side))
                    .ok()
                    .flatten()
            })
            .await;
            if let (Ok(Some(px)), Some(f)) = (r, f.upgrade()) {
                f.remove(&i);
                let t = px.texture();
                let p = gtk::Picture::builder()
                    .paintable(&t)
                    .content_fit(gtk::ContentFit::ScaleDown)
                    .can_shrink(true)
                    .build();
                if big {
                    p.set_vexpand(true);
                } else {
                    let k = (260.0 / t.width() as f64).min(1.0);
                    p.set_height_request((t.height() as f64 * k).min(320.0) as i32);
                }
                f.append(&p);
            }
        });
    } else if d.kind == Kind::Archive && !remote {
        let f = frame.downgrade();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || crate::archive::list(&path, 500).ok()).await;
            if let (Ok(Some(v)), Some(f)) = (r, f.upgrade()) {
                let t: String = v
                    .iter()
                    .map(|(n, s)| format!("{:>9}  {n}\n", glib::format_size(*s)))
                    .collect();
                f.append(&text(&t, None, big));
            }
        });
    } else if (texty || d.kind == Kind::Other)
        && !remote
        && !matches!(
            ext.as_str(),
            "docx" | "doc" | "odt" | "epub" | "pages" | "xlsx" | "xls" | "ods"
        )
    {
        let f = frame.downgrade();
        let name = d.name.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                use std::io::Read;
                let mut b = vec![];
                std::fs::File::open(path)
                    .ok()?
                    .take(TEXT_MAX)
                    .read_to_end(&mut b)
                    .ok()?;
                (!b.is_empty() && !b.contains(&0)).then(|| String::from_utf8_lossy(&b).into_owned())
            })
            .await;
            if let (Ok(Some(t)), Some(f)) = (r, f.upgrade()) {
                f.remove(&icon);
                f.append(&text(&t, Some(&name), big));
            }
        });
    }
    frame.upcast()
}

fn text(t: &str, name: Option<&str>, big: bool) -> gtk::Widget {
    let buf = sv::Buffer::new(None);
    if let Some(l) = name.and_then(|n| sv::LanguageManager::default().guess_language(Some(n), None))
    {
        buf.set_language(Some(&l));
    }
    buf.set_style_scheme(
        sv::StyleSchemeManager::default()
            .scheme("Adwaita-dark")
            .as_ref(),
    );
    buf.set_text(t);
    let v = sv::View::builder()
        .buffer(&buf)
        .editable(false)
        .cursor_visible(big)
        .monospace(true)
        .left_margin(12)
        .right_margin(12)
        .top_margin(10)
        .bottom_margin(10)
        .build();
    v.set_focusable(big);
    if name.is_some() {
        v.set_wrap_mode(gtk::WrapMode::WordChar);
    }
    v.add_css_class("code");
    let s = gtk::ScrolledWindow::builder()
        .child(&v)
        .vexpand(big)
        .build();
    if !big {
        s.set_height_request(290);
    }
    s.upcast()
}

/// Space opens this. Arrow keys go to the next file, Space or Escape closes it.
pub fn quick_look(win: &Rc<super::window::Window>) {
    let pane = win.pane();
    let Some(first) = pane.selected().into_iter().next() else {
        return;
    };
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("look");
    let title = gtk::Label::builder()
        .ellipsize(pango::EllipsizeMode::Middle)
        .hexpand(true)
        .xalign(0.0)
        .build();
    title.add_css_class("strong");
    let info = gtk::Label::new(None);
    info.add_css_class("mut");
    info.add_css_class("small");
    let top = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .margin_start(16)
        .margin_end(8)
        .margin_top(8)
        .margin_bottom(8)
        .build();
    let open = icons::button("external-link", "Open");
    let close = icons::button("x", "Close");
    for w in [
        title.upcast_ref::<gtk::Widget>(),
        info.upcast_ref(),
        open.upcast_ref(),
        close.upcast_ref(),
    ] {
        top.append(w);
    }
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_start(10)
        .margin_end(10)
        .margin_bottom(10)
        .vexpand(true)
        .build();
    holder.append(&top);
    holder.append(&body);
    let dlg = adw::Dialog::builder()
        .child(&holder)
        .content_width(980)
        .content_height(700)
        .build();
    dlg.add_css_class("slash");
    let show = Rc::new({
        let body = body.clone();
        move |it: &Item| {
            clear(&body);
            let d = it.data();
            title.set_text(&d.name);
            info.set_text(&if d.is_dir {
                d.type_text()
            } else {
                format!("{}  {}", d.type_text(), glib::format_size(d.size))
            });
            std::mem::drop(d);
            body.append(&view(it, true));
        }
    });
    show(&first);
    let kc = gtk::EventControllerKey::new();
    kc.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (d2, p2) = (dlg.downgrade(), pane.clone());
    kc.connect_key_pressed(move |_, k, _, _| {
        use gtk::gdk::Key;
        match k {
            Key::space | Key::Escape => {
                if let Some(d) = d2.upgrade() {
                    d.close();
                }
            }
            Key::Left | Key::Up | Key::Right | Key::Down => {
                if let Some(i) = p2.step(if matches!(k, Key::Left | Key::Up) {
                    -1
                } else {
                    1
                }) {
                    show(&i);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    dlg.add_controller(kc);
    let d2 = dlg.downgrade();
    close.connect_clicked(move |_| {
        if let Some(d) = d2.upgrade() {
            d.close();
        }
    });
    let (d2, w) = (dlg.downgrade(), Rc::downgrade(win));
    open.connect_clicked(move |_| {
        if let (Some(d), Some(w)) = (d2.upgrade(), w.upgrade()) {
            d.close();
            w.run("open");
        }
    });
    dlg.connect_closed(move |_| pane.focus());
    dlg.present(Some(&win.win));
}
