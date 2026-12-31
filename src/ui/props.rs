//! Properties: facts, permissions, checksums and default app.

use super::dialogs::{form, note, scrolled, words};
use super::icons::FileIcon;
use super::item::{self, Item};
use super::preview::{details, fact, facts_grid};
use super::window::Window;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn open(win: &Rc<Window>, items: Vec<Item>) {
    let Some(it) = items.first() else { return };
    let d = it.data().clone();
    let many = items.len() > 1;
    let f = form(
        &if many {
            format!("{} items", items.len())
        } else {
            d.name.clone()
        },
        "",
        480,
    );
    let col = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let icon = gtk::Image::builder()
        .pixel_size(72)
        .halign(gtk::Align::Start)
        .build();
    icon.set_paintable(Some(&FileIcon::new(it.look(), 72)));
    let g = facts_grid();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    row.append(&icon);
    row.append(&g);
    icon.set_valign(gtk::Align::Start);
    col.append(&row);

    if !many {
        fact(&g, "Type", &d.type_text());
        if !d.is_dir {
            let mime = d
                .file
                .query_info(
                    "standard::content-type",
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                )
                .ok()
                .and_then(|i| i.content_type());
            if let Some(m) = &mime {
                fact(&g, "MIME", m);
                let app = gio::AppInfo::default_for_type(m, false)
                    .map_or("None".into(), |a| a.display_name());
                fact(&g, "Opens with", &app);
            }
        }
    }
    if let Some(p) = d.file.parent() {
        fact(&g, "In", &super::clipboard::name_or_uri(&p));
    }
    if let Some(l) = &d.link {
        fact(&g, "Links to", &l.display().to_string());
    }
    let size = fact(&g, "Size", "Counting");
    let count = (many || d.is_dir).then(|| fact(&g, "Contains", "Counting"));
    total(&items, &size, count, &f.dlg);
    let path = d.file.path();
    if !many {
        fact(&g, "Changed", &full_date(d.mtime));
        if let Some(m) = path
            .as_ref()
            .and_then(|p| std::fs::symlink_metadata(p).ok())
        {
            if let Ok(c) = m.created() {
                fact(
                    &g,
                    "Created",
                    &full_date(
                        c.duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64),
                    ),
                );
            }
            fact(&g, "Opened", &full_date(m.atime()));
        }
        if !d.is_dir {
            details(&g, path.clone(), d.kind, false);
        }
    }

    if let Some(p) = path.filter(|_| !many) {
        if d.link.is_none() || p.exists() {
            col.append(&permissions(win, &p, d.is_dir));
        }
        if !d.is_dir && p.is_file() {
            col.append(&checksums(&p));
        }
    }
    f.body.append(&scrolled(&col, 420, 600));
    f.dlg.present(Some(&win.win));
}

fn full_date(secs: i64) -> String {
    glib::DateTime::from_unix_local(secs)
        .and_then(|d| d.format("%e %B %Y, %H:%M:%S"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| item::date(secs))
}

fn total(items: &[Item], out: &gtk::Label, count: Option<gtk::Label>, dlg: &adw::Dialog) {
    let files = items.iter().map(Item::file).collect::<Vec<_>>();
    let c = gio::Cancellable::new();
    let c2 = c.clone();
    dlg.connect_closed(move |_| c2.cancel());
    let out = out.clone();
    let (tx, rx) = async_channel::bounded::<(u64, u64, bool)>(4);
    std::thread::spawn(move || {
        let (mut size, mut n) = (0u64, 0u64);
        let mut stack = files;
        while let Some(f) = stack.pop() {
            let Ok(i) = f.query_info(
                "standard::type,standard::size",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                Some(&c),
            ) else {
                if c.is_cancelled() {
                    return;
                }
                continue;
            };
            n += 1;
            if i.file_type() == gio::FileType::Directory {
                if let Ok(e) = f.enumerate_children(
                    "standard::name",
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    Some(&c),
                ) {
                    while let Ok(Some(i)) = e.next_file(Some(&c)) {
                        stack.push(f.child(i.name()));
                    }
                }
            } else {
                size += i.attribute_uint64("standard::size");
            }
            if n % 3000 == 0 {
                let _ = tx.try_send((size, n, false));
            }
        }
        let _ = tx.send_blocking((size, n, true));
    });
    // The folders themselves are not part of what is inside.
    let own = items.iter().filter(|i| i.data().is_dir).count() as u64;
    glib::spawn_future_local(async move {
        while let Ok((s, n, done)) = rx.recv().await {
            // Small files are already given in bytes.
            out.set_text(&match s {
                0..1000 => glib::format_size(s).to_string(),
                _ => format!("{} ({s} bytes)", glib::format_size(s)),
            });
            if let Some(c) = &count {
                let n = n - own.min(n);
                c.set_text(&format!(
                    "{n} {}{}",
                    if n == 1 { "item" } else { "items" },
                    if done { "" } else { "…" }
                ));
            }
        }
    });
}

fn permissions(win: &Rc<Window>, path: &Path, is_dir: bool) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let t = gtk::Label::builder()
        .label("Permissions")
        .xalign(0.0)
        .build();
    t.add_css_class("strong");
    b.append(&t);
    let Ok(m) = std::fs::metadata(path) else {
        return b.upcast();
    };
    let mine = m.uid() == unsafe { libc::geteuid() } || unsafe { libc::geteuid() } == 0;
    let info = gio::File::for_path(path)
        .query_info(
            "owner::user,owner::group",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok();
    let own = |a: &str| {
        info.as_ref()
            .and_then(|i| i.attribute_as_string(a))
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let g = gtk::Grid::builder()
        .column_spacing(26)
        .row_spacing(6)
        .build();
    for (i, h) in ["Read", "Write", if is_dir { "Enter" } else { "Run" }]
        .iter()
        .enumerate()
    {
        g.attach(&words(h), i as i32 + 1, 0, 1, 1);
    }
    let mode = Rc::new(Cell::new(m.mode() & 0o7777));
    let octal = gtk::Entry::builder()
        .max_length(4)
        .width_chars(5)
        .max_width_chars(5)
        .halign(gtk::Align::Start)
        .sensitive(mine)
        .build();
    let mut checks = vec![];
    for (r, (who, name)) in [
        ("Owner", own("owner::user")),
        ("Group", own("owner::group")),
        ("Others", String::new()),
    ]
    .iter()
    .enumerate()
    {
        let l = gtk::Label::builder()
            .label(if name.is_empty() {
                who.to_string()
            } else {
                format!("{who} ({name})")
            })
            .xalign(0.0)
            .hexpand(true)
            .build();
        g.attach(&l, 0, r as i32 + 1, 1, 1);
        for c in 0..3 {
            let bit = 0o400 >> (r * 3 + c);
            let k = gtk::CheckButton::builder()
                .active(mode.get() & bit != 0)
                .sensitive(mine)
                .halign(gtk::Align::Center)
                .build();
            g.attach(&k, c as i32 + 1, r as i32 + 1, 1, 1);
            checks.push((k, bit));
        }
    }
    g.attach(&words("Octal"), 0, 4, 1, 1);
    g.attach(&octal, 1, 4, 3, 1);
    octal.set_text(&format!("{:03o}", mode.get()));
    b.append(&g);
    if !mine {
        let n = note("Only the owner can change these.");
        n.add_css_class("small");
        b.append(&n);
        return b.upcast();
    }
    let checks = Rc::new(checks);
    let busy = Rc::new(Cell::new(false));
    let set: Rc<dyn Fn(u32)> = Rc::new({
        let (checks, octal, mode, busy, p, w) = (
            checks.clone(),
            octal.clone(),
            mode.clone(),
            busy.clone(),
            path.to_path_buf(),
            win.clone(),
        );
        move |m: u32| {
            if busy.replace(true) {
                return;
            }
            match std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)) {
                Ok(()) => mode.set(m),
                Err(e) => w.fail(&e.to_string()),
            }
            for (k, bit) in checks.iter() {
                k.set_active(mode.get() & bit != 0);
            }
            let t = format!("{:03o}", mode.get());
            if u32::from_str_radix(&octal.text(), 8) != Ok(mode.get()) {
                octal.set_text(&t);
            }
            busy.set(false);
        }
    });
    for (k, bit) in checks.iter() {
        let (s, m, bit) = (set.clone(), mode.clone(), *bit);
        k.connect_toggled(move |k| {
            s(if k.is_active() {
                m.get() | bit
            } else {
                m.get() & !bit
            })
        });
    }
    let s = set.clone();
    octal.connect_activate(move |e| {
        if let Ok(m) = u32::from_str_radix(&e.text(), 8) {
            s(m & 0o7777);
        }
    });
    if is_dir {
        let all = gtk::Button::builder()
            .label("Use for everything inside")
            .halign(gtk::Align::Start)
            .build();
        all.add_css_class("chip");
        let (w, p, m) = (win.clone(), path.to_path_buf(), mode);
        all.connect_clicked(move |_| {
            let (w, p, m) = (w.clone(), p.clone(), m.get());
            glib::spawn_future_local(async move {
                let bad = gio::spawn_blocking(move || inside(&p, m))
                    .await
                    .unwrap_or(0);
                if bad == 0 {
                    w.done("Permissions changed", "");
                } else {
                    w.fail(&format!("{bad} items could not be changed"));
                }
            });
        });
        b.append(&all);
    }
    b.upcast()
}

/// Files only become runnable if they already were. Links are left alone.
fn inside(dir: &Path, mode: u32) -> usize {
    let mut bad = 0;
    for e in ignore::WalkBuilder::new(dir)
        .standard_filters(false)
        .hidden(false)
        .follow_links(false)
        .build()
    {
        let Ok(e) = e else {
            bad += 1;
            continue;
        };
        let Ok(m) = e.metadata() else { continue };
        if m.is_symlink() || e.depth() == 0 {
            continue;
        }
        let want = if m.is_dir() || m.mode() & 0o111 != 0 {
            mode
        } else {
            mode & !0o111
        };
        if std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(want & 0o777))
            .is_err()
        {
            bad += 1;
        }
    }
    bad
}

fn checksums(path: &Path) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let t = gtk::Label::builder()
        .label("Checksums")
        .xalign(0.0)
        .hexpand(true)
        .build();
    t.add_css_class("strong");
    let go = gtk::Button::with_label("Work out");
    go.add_css_class("chip");
    head.append(&t);
    head.append(&go);
    b.append(&head);
    let g = facts_grid();
    g.set_visible(false);
    let check = gtk::Entry::builder()
        .placeholder_text("Paste a checksum to compare")
        .visible(false)
        .build();
    let verdict = note("");
    verdict.set_visible(false);
    b.append(&g);
    b.append(&check);
    b.append(&verdict);
    let path = path.to_path_buf();
    let sums: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
    let (s2, v2) = (sums.clone(), verdict.clone());
    check.connect_changed(move |e| {
        let t = e.text().trim().to_lowercase();
        let hit = s2.borrow().contains(&t);
        v2.set_visible(!t.is_empty());
        v2.set_text(if hit {
            "It matches"
        } else {
            "It does not match"
        });
        for (c, on) in [("good", hit), ("bad", !hit)] {
            if on {
                v2.add_css_class(c)
            } else {
                v2.remove_css_class(c)
            }
        }
    });
    go.connect_clicked(move |go| {
        go.set_sensitive(false);
        go.set_label("Reading");
        let (p, g, go, check, sums) = (
            path.clone(),
            g.clone(),
            go.clone(),
            check.clone(),
            sums.clone(),
        );
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || hashes(&p)).await;
            go.set_visible(false);
            match r {
                Ok(Ok(v)) => {
                    g.set_visible(true);
                    check.set_visible(true);
                    for (n, h) in &v {
                        fact(&g, n, h);
                    }
                    sums.replace(v.into_iter().map(|(_, h)| h).collect());
                }
                _ => {
                    g.set_visible(true);
                    fact(&g, "Error", "The file could not be read");
                }
            }
        });
    });
    b.upcast()
}

fn hashes(p: &PathBuf) -> std::io::Result<Vec<(&'static str, String)>> {
    use md5::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let (mut a, mut b, mut c, mut d) = (
        md5::Md5::new(),
        sha1::Sha1::new(),
        sha2::Sha256::new(),
        blake3::Hasher::new(),
    );
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        a.update(&buf[..n]);
        b.update(&buf[..n]);
        c.update(&buf[..n]);
        d.update(&buf[..n]);
    }
    let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok(vec![
        ("MD5", hex(&a.finalize())),
        ("SHA-1", hex(&b.finalize())),
        ("SHA-256", hex(&c.finalize())),
        ("BLAKE3", d.finalize().to_hex().to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_checksums() {
        let t = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(t.path(), "abc").unwrap();
        let h = hashes(&t.path().to_path_buf()).unwrap();
        assert_eq!(h[0].1, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(h[1].1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            h[2].1,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
    #[test]
    fn recursive_modes_do_not_make_files_runnable() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("d")).unwrap();
        std::fs::write(t.path().join("d/f"), "").unwrap();
        assert_eq!(inside(t.path(), 0o750), 0);
        let m = |p: &str| std::fs::metadata(t.path().join(p)).unwrap().mode() & 0o777;
        assert_eq!((m("d"), m("d/f")), (0o750, 0o640));
    }
}
