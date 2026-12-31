//! One file in a view, and the code that reads folders into them.

use super::icons::Look;
use crate::kinds::{self, Kind};
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

pub const ATTRS: &str = "standard::name,standard::display-name,standard::type,standard::size,standard::is-hidden,\
standard::is-symlink,standard::symlink-target,standard::fast-content-type,standard::target-uri,time::modified,time::created,unix::mode,\
owner::user,access::can-read,access::can-execute";

#[derive(Clone, Debug)]
pub struct Data {
    pub file: gio::File,
    pub name: String,
    pub kind: Kind,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
    /// When the file appeared on this drive, or 0 where the drive does not say.
    pub ctime: i64,
    pub mode: u32,
    pub hidden: bool,
    pub link: Option<PathBuf>,
    pub mime: String,
    pub readable: bool,
    /// A link to something that is not there.
    pub broken: bool,
    /// A matching line, or where a found or deleted item lives.
    pub note: Option<String>,
    pub trashed: Option<trash::TrashItem>,
}

impl Data {
    pub fn from_info(file: gio::File, i: &gio::FileInfo) -> Self {
        let ft = if i.has_attribute("standard::type") {
            i.file_type()
        } else {
            gio::FileType::Unknown
        };
        let is_dir = matches!(
            ft,
            gio::FileType::Directory | gio::FileType::Mountable | gio::FileType::Shortcut
        );
        let name = i
            .attribute_as_string("standard::display-name")
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                file.basename()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        let mime = i
            .attribute_as_string("standard::fast-content-type")
            .map(|s| s.to_string())
            .unwrap_or_default();
        let mode = i.attribute_uint32("unix::mode");
        let mut kind = if is_dir {
            Kind::Folder
        } else {
            kinds::of(&name, &mime)
        };
        if kind == Kind::Other && ft == gio::FileType::Regular && mode & 0o111 != 0 {
            kind = Kind::Program;
        }
        Self {
            kind,
            is_dir,
            size: if is_dir {
                0
            } else {
                i.attribute_uint64("standard::size")
            },
            mtime: i.attribute_uint64("time::modified") as i64,
            ctime: if i.has_attribute("time::created") {
                i.attribute_uint64("time::created") as i64
            } else {
                0
            },
            mode,
            hidden: i.boolean("standard::is-hidden") || name.starts_with('.'),
            link: i
                .boolean("standard::is-symlink")
                .then(|| i.symlink_target().unwrap_or_default()),
            broken: ft == gio::FileType::SymbolicLink,
            readable: ft == gio::FileType::SymbolicLink
                || !i.has_attribute("access::can-read")
                || i.boolean("access::can-read"),
            mime,
            name,
            file,
            note: None,
            trashed: None,
        }
    }

    pub fn query(file: &gio::File) -> Option<Self> {
        let i = file
            .query_info(ATTRS, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
            .ok()?;
        Some(Self::from_info(file.clone(), &i))
    }

    pub fn type_text(&self) -> String {
        if self.broken {
            return "Broken link".into();
        }
        let e = kinds::extension(&self.name);
        let base = match self.kind {
            Kind::Folder => return "Folder".into(),
            Kind::Pdf => return "PDF".into(),
            Kind::Image => "image",
            Kind::Video => "video",
            Kind::Audio => "audio",
            Kind::Document => "document",
            Kind::Sheet => "sheet",
            Kind::Slides => "slides",
            Kind::Code => "code",
            Kind::Archive => "archive",
            Kind::Font => "font",
            Kind::Disk => "disk image",
            Kind::Program => "program",
            Kind::Other => "file",
        };
        if e.is_empty() || e.len() > 6 {
            let mut c = base.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        } else {
            format!("{} {base}", e.to_uppercase())
        }
    }
}

mod imp {
    use super::*;
    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::Item)]
    pub struct Item {
        pub data: RefCell<Option<Data>>,
        pub git: Cell<Option<char>>,
        /// Goes up when anything shown has changed.
        #[property(get, set)]
        pub rev: Cell<u32>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Item {
        const NAME: &'static str = "SlashItem";
        type Type = super::Item;
    }
    #[glib::derived_properties]
    impl ObjectImpl for Item {}
}
glib::wrapper! {
    pub struct Item(ObjectSubclass<imp::Item>);
}

impl Item {
    pub fn new(d: Data) -> Self {
        let o: Self = glib::Object::new();
        o.imp().data.replace(Some(d));
        o
    }
    pub fn data(&self) -> std::cell::Ref<'_, Data> {
        std::cell::Ref::map(self.imp().data.borrow(), |d| d.as_ref().unwrap())
    }
    pub fn file(&self) -> gio::File {
        self.data().file.clone()
    }
    pub fn uri(&self) -> String {
        self.data().file.uri().into()
    }
    pub fn update(&self, d: Data) {
        self.imp().data.replace(Some(d));
        self.touch();
    }
    pub fn touch(&self) {
        self.set_rev(self.rev().wrapping_add(1));
    }
    pub fn git(&self) -> Option<char> {
        self.imp().git.get()
    }
    pub fn set_git(&self, c: Option<char>) {
        if self.imp().git.replace(c) != c {
            self.touch();
        }
    }
    pub fn tags(&self) -> Vec<String> {
        let u = self.uri();
        crate::config::marks(|m| m.tags.get(&u).cloned().unwrap_or_default())
    }
    pub fn look(&self) -> Look {
        let tags = self.tags();
        let d = self.data();
        Look {
            kind: d.kind,
            ext: kinds::extension(&d.name),
            glyph: if d.is_dir { place_glyph(&d.file) } else { None },
            tint: tags.first().map(|t| crate::config::tag_color(t)),
            link: d.link.is_some(),
            broken: d.broken,
            locked: !d.readable,
            texture: None,
        }
    }
}

pub fn place_glyph(f: &gio::File) -> Option<&'static str> {
    let p = f.path()?;
    if p == glib::home_dir() {
        return Some("house");
    }
    if p == std::path::Path::new("/") {
        return Some("hard-drive");
    }
    use glib::UserDirectory::*;
    for (d, g) in [
        (Desktop, "monitor"),
        (Documents, "file-text"),
        (Downloads, "download"),
        (Music, "music"),
        (Pictures, "image"),
        (Videos, "film"),
        (Templates, "layout-template"),
        (PublicShare, "user"),
    ] {
        if glib::user_special_dir(d).is_some_and(|x| x == p) {
            return Some(g);
        }
    }
    p.join(".git").exists().then_some("git-branch")
}

/// Reads a folder on a worker thread and sends it over in batches.
pub fn read(
    dir: gio::File,
    cancel: gio::Cancellable,
) -> async_channel::Receiver<Result<Vec<Data>, glib::Error>> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || {
        let run = || -> Result<(), glib::Error> {
            let e = dir.enumerate_children(ATTRS, gio::FileQueryInfoFlags::NONE, Some(&cancel))?;
            let mut batch = Vec::with_capacity(1000);
            while let Some(i) = e.next_file(Some(&cancel))? {
                // Files a copy is still writing.
                if i.name().to_string_lossy().starts_with(".~slash-") {
                    continue;
                }
                let target = i
                    .attribute_string("standard::target-uri")
                    .map(|u| gio::File::for_uri(&u));
                batch.push(Data::from_info(
                    target.unwrap_or_else(|| dir.child(i.name())),
                    &i,
                ));
                if batch.len() >= 1000 && tx.send_blocking(Ok(std::mem::take(&mut batch))).is_err()
                {
                    return Ok(());
                }
            }
            let _ = tx.send_blocking(Ok(batch));
            Ok(())
        };
        if let Err(e) = run() {
            let _ = tx.send_blocking(Err(e));
        }
    });
    rx
}

pub fn read_trash() -> Vec<Data> {
    let home = glib::home_dir();
    trash::os_limited::list()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|t| {
            let info = PathBuf::from(&t.id);
            let path = info
                .parent()?
                .parent()?
                .join("files")
                .join(info.file_stem()?);
            let mut d = Data::query(&gio::File::for_path(path))?;
            d.name = t.name.to_string_lossy().into_owned();
            d.kind = if d.is_dir {
                Kind::Folder
            } else {
                kinds::of(&d.name, &d.mime)
            };
            d.hidden = false;
            d.mtime = t.time_deleted;
            d.ctime = 0;
            d.note = Some(match t.original_parent.strip_prefix(&home) {
                Ok(p) if p.as_os_str().is_empty() => "~".into(),
                Ok(p) => format!("~/{}", p.display()),
                _ => t.original_parent.display().to_string(),
            });
            d.trashed = Some(t);
            Some(d)
        })
        .collect()
}

pub fn date(secs: i64) -> String {
    if secs <= 0 {
        return "Unknown".into();
    }
    let (Ok(d), Ok(now)) = (
        glib::DateTime::from_unix_local(secs),
        glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    let same = |a: &glib::DateTime, b: &glib::DateTime| {
        a.year() == b.year() && a.day_of_year() == b.day_of_year()
    };
    let f = if same(&d, &now) {
        "Today %H:%M"
    } else if now.add_days(-1).is_ok_and(|y| same(&d, &y)) {
        "Yesterday %H:%M"
    } else if d.year() == now.year() {
        "%e %b %H:%M"
    } else {
        "%e %b %Y"
    };
    d.format(f)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Orders `a2` before `a10` and ignores case.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Less,
            (_, None) => return Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let n = |i: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = i.next_if(|c| c.is_ascii_digit()) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_string()
                };
                let (p, q) = (n(&mut x), n(&mut y));
                match p.len().cmp(&q.len()).then_with(|| p.cmp(&q)) {
                    Equal => {}
                    o => return o,
                }
            }
            (Some(c), Some(d)) => {
                match c.to_lowercase().cmp(d.to_lowercase()) {
                    Equal => {}
                    o => return o,
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_order() {
        let mut v = ["b10", "B2", "a", "b02x", "é", "b2"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a", "B2", "b2", "b02x", "b10", "é"]);
    }
}
