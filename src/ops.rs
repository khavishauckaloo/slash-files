//! Everything that changes files: copy, move, trash, restore, delete, rename.
//!
//! No interface code lives here. A job runs on its own thread, reports progress
//! through `Control`, asks about name clashes through a callback, and returns an
//! `Outcome` that carries the action which would reverse it. Undo and redo are
//! just that action being run.

use gtk::gio::{self, prelude::*};
use gtk::glib;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOFOLLOW: gio::FileQueryInfoFlags = gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS;
const ATTRS: &str = "standard::type,standard::size,standard::name";

#[derive(Clone, Debug)]
pub enum Action {
    Copy {
        items: Vec<gio::File>,
        dest: gio::File,
    },
    Move {
        items: Vec<gio::File>,
        dest: gio::File,
    },
    /// Exact source and target pairs. Used for renaming and for undoing moves.
    Relocate(Vec<(gio::File, gio::File)>),
    Link {
        items: Vec<gio::File>,
        dest: gio::File,
    },
    Trash(Vec<gio::File>),
    Restore(Vec<trash::TrashItem>),
    Purge(Vec<trash::TrashItem>),
    Delete(Vec<gio::File>),
    NewFolder(gio::File),
    NewFile {
        file: gio::File,
        template: Option<gio::File>,
    },
    Compress {
        items: Vec<PathBuf>,
        output: PathBuf,
        format: crate::archive::Format,
        password: Option<String>,
    },
    Extract {
        archives: Vec<PathBuf>,
        dest: PathBuf,
        password: Option<String>,
    },
}

impl Action {
    pub fn title(&self) -> String {
        let n = |v: usize| {
            if v == 1 {
                "1 item".to_string()
            } else {
                format!("{v} items")
            }
        };
        match self {
            Action::Copy { items, dest } => {
                format!("Copying {} to {}", n(items.len()), display_name(dest))
            }
            Action::Move { items, dest } => {
                format!("Moving {} to {}", n(items.len()), display_name(dest))
            }
            Action::Relocate(v) => format!("Renaming {}", n(v.len())),
            Action::Link { items, .. } => format!("Linking {}", n(items.len())),
            Action::Trash(v) => format!("Moving {} to trash", n(v.len())),
            Action::Restore(v) => format!("Restoring {}", n(v.len())),
            Action::Purge(v) => format!("Deleting {}", n(v.len())),
            Action::Delete(v) => format!("Deleting {}", n(v.len())),
            Action::NewFolder(_) => "Creating folder".into(),
            Action::NewFile { .. } => "Creating file".into(),
            Action::Compress { items, .. } => format!("Compressing {}", n(items.len())),
            Action::Extract { archives, .. } => format!("Extracting {}", n(archives.len())),
        }
    }

    /// The files or the place a job was about, for a message.
    pub fn detail(&self) -> String {
        let name = |p: &std::path::Path| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let list = |v: Vec<String>| match v.len() {
            0..=3 => v.join(", "),
            n => format!("{}, {} and {} more", v[0], v[1], n - 2),
        };
        let files = |v: &[gio::File]| list(v.iter().map(display_name).collect());
        match self {
            Action::Copy { items, dest } | Action::Move { items, dest } => {
                format!("{} to {}", files(items), display_name(dest))
            }
            Action::Link { items, .. } | Action::Trash(items) | Action::Delete(items) => {
                files(items)
            }
            Action::Relocate(v) => list(v.iter().map(|p| display_name(&p.1)).collect()),
            Action::Restore(v) | Action::Purge(v) => list(
                v.iter()
                    .map(|i| i.name.to_string_lossy().into_owned())
                    .collect(),
            ),
            Action::NewFolder(f) | Action::NewFile { file: f, .. } => display_name(f),
            Action::Compress { output, .. } => name(output),
            Action::Extract { archives, dest, .. } => format!(
                "{} into {}",
                list(archives.iter().map(|a| name(a)).collect()),
                name(dest)
            ),
        }
    }

    /// Whether the end of this job is worth telling the desktop about.
    pub fn notable(&self) -> bool {
        !matches!(
            self,
            Action::Relocate(_)
                | Action::Link { .. }
                | Action::NewFolder(_)
                | Action::NewFile { .. }
        )
    }

    /// Shown once the job is over.
    pub fn past(&self) -> String {
        let n = |v: usize| {
            if v == 1 {
                "1 item".to_string()
            } else {
                format!("{v} items")
            }
        };
        match self {
            Action::Copy { items, .. } => format!("Copied {}", n(items.len())),
            Action::Move { items, .. } => format!("Moved {}", n(items.len())),
            Action::Relocate(v) => format!("Renamed {}", n(v.len())),
            Action::Link { items, .. } => format!("Linked {}", n(items.len())),
            Action::Trash(v) => format!("{} moved to trash", n(v.len())),
            Action::Restore(v) => format!("Restored {}", n(v.len())),
            Action::Purge(v) => format!("Deleted {}", n(v.len())),
            Action::Delete(v) => format!("Deleted {}", n(v.len())),
            Action::NewFolder(_) => "Folder created".into(),
            Action::NewFile { .. } => "File created".into(),
            Action::Compress { .. } => "Archive created".into(),
            Action::Extract { archives, .. } => format!("Extracted {}", n(archives.len())),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub total_files: u64,
    pub done_files: u64,
    pub current: String,
}

/// Shared between a running job and the interface.
#[derive(Default)]
pub struct Control {
    pub cancel: gio::Cancellable,
    pub paused: AtomicBool,
    pub progress: Mutex<Progress>,
}

impl Control {
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    /// Blocks while paused. False once cancelled.
    pub fn go(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.cancelled() {
            std::thread::sleep(Duration::from_millis(40));
        }
        !self.cancelled()
    }
    pub fn update(&self, f: impl FnOnce(&mut Progress)) {
        f(&mut self.progress.lock().unwrap());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Replaces a file, merges a folder.
    Replace,
    Skip,
    KeepBoth,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub src: gio::File,
    pub dest: gio::File,
    pub merge: bool,
}

/// Returns the answer and whether it applies to every later clash of that kind.
pub type Ask = Box<dyn Fn(Conflict) -> (Answer, bool) + Send>;

#[derive(Default, Debug)]
pub struct Outcome {
    pub errors: Vec<(String, String)>,
    /// What to select in the view afterwards.
    pub created: Vec<gio::File>,
    /// Actions that reverse this one, in the order to run them.
    pub inverse: Option<Action>,
    /// Items on a drive that has no trash.
    pub untrashable: Vec<gio::File>,
    pub needs_password: bool,
    pub cancelled: bool,
}

pub fn display_name(f: &gio::File) -> String {
    if let Some(p) = f.path() {
        if p == Path::new("/") {
            return "Computer".into();
        }
        if p == glib::home_dir() {
            return "Home".into();
        }
    }
    // The top of a server is named after the server.
    if !f.is_native() && f.basename().is_none_or(|b| b == Path::new("/")) {
        let u = f.uri();
        if let Some(host) = u
            .split("://")
            .nth(1)
            .and_then(|r| r.split('/').next())
            .filter(|h| !h.is_empty())
        {
            return host.rsplit('@').next().unwrap_or(host).into();
        }
    }
    f.basename()
        .map(|b| b.to_string_lossy().into_owned())
        .unwrap_or_else(|| f.uri().into())
}

pub fn exists(f: &gio::File) -> bool {
    kind(f).is_some()
}

fn kind(f: &gio::File) -> Option<gio::FileType> {
    f.query_info(ATTRS, NOFOLLOW, gio::Cancellable::NONE)
        .ok()
        .map(|i| i.file_type())
}

/// `photo.tar.gz` gives `("photo", ".tar.gz")`, `.bashrc` gives `(".bashrc", "")`.
pub fn split_name(name: &str) -> (&str, &str) {
    let lower = name.to_lowercase();
    for ext in [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2"] {
        if lower.ends_with(ext) && name.len() > ext.len() && lower.len() == name.len() {
            return name.split_at(name.len() - ext.len());
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name.split_at(i),
        _ => (name, ""),
    }
}

/// A free name in `dir`: `a.txt`, `a (2).txt`, `a (3).txt`...
pub fn free_name(dir: &gio::File, name: &str, is_dir: bool) -> gio::File {
    let first = dir.child(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = if is_dir { (name, "") } else { split_name(name) };
    // Continue an existing "(n)" instead of stacking a second one.
    let base = match stem.rfind(" (") {
        Some(i) if stem.ends_with(')') && stem[i + 2..stem.len() - 1].parse::<u32>().is_ok() => {
            &stem[..i]
        }
        _ => stem,
    };
    (2..)
        .map(|n| dir.child(format!("{base} ({n}){ext}")))
        .find(|f| !exists(f))
        .unwrap()
}

fn inside(child: &gio::File, parent: &gio::File) -> bool {
    if child.equal(parent) || child.has_prefix(parent) {
        return true;
    }
    match (
        child.path().and_then(|p| p.canonicalize().ok()),
        parent.path().and_then(|p| p.canonicalize().ok()),
    ) {
        (Some(c), Some(p)) => c.starts_with(p),
        _ => false,
    }
}

fn children(dir: &gio::File, cancel: &gio::Cancellable) -> Result<Vec<gio::FileInfo>, glib::Error> {
    let e = dir.enumerate_children(ATTRS, NOFOLLOW, Some(cancel))?;
    let mut out = vec![];
    while let Some(i) = e.next_file(Some(cancel))? {
        out.push(i);
    }
    let _ = e.close(gio::Cancellable::NONE);
    Ok(out)
}

/// From this size on, a file is copied here in pieces. GIO hands the whole file to
/// the kernel in one call, which cannot be paused, stopped or measured.
const BIG: u64 = 32 << 20;

fn copy_big(src: &Path, dst: &Path, ctl: &Control, start: u64) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    use std::os::unix::io::AsRawFd;
    let from = std::fs::File::open(src)?;
    let to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dst)?;
    let len = from.metadata()?.len();
    to.set_len(len)?;
    let (a, b) = (from.as_raw_fd(), to.as_raw_fd());
    let mut kernel = true;
    let mut buf = vec![];
    let mut pos = 0u64;
    while pos < len {
        // Skip holes, so a sparse disk image stays small.
        let data = unsafe { libc::lseek(a, pos as i64, libc::SEEK_DATA) };
        if data < 0 && Error::last_os_error().raw_os_error() == Some(libc::ENXIO) {
            break;
        }
        let hole = if data < 0 {
            -1
        } else {
            unsafe { libc::lseek(a, data, libc::SEEK_HOLE) }
        };
        let end = if hole < 0 {
            len
        } else {
            (hole as u64).min(len)
        };
        pos = if data < 0 { pos } else { data as u64 };
        while pos < end {
            if !ctl.go() {
                return Err(Error::new(ErrorKind::Interrupted, "Cancelled"));
            }
            let want = (end - pos).min(8 << 20) as usize;
            let mut n = 0isize;
            if kernel {
                let (mut x, mut y) = (pos as i64, pos as i64);
                n = unsafe { libc::copy_file_range(a, &mut x, b, &mut y, want, 0) };
                if n < 0 {
                    let e = Error::last_os_error();
                    match e.raw_os_error() {
                        Some(
                            libc::EXDEV
                            | libc::ENOSYS
                            | libc::EINVAL
                            | libc::EOPNOTSUPP
                            | libc::EPERM,
                        ) => kernel = false,
                        Some(libc::EINTR) => continue,
                        _ => return Err(e),
                    }
                }
            }
            if !kernel || n == 0 {
                buf.resize(want.min(1 << 20), 0);
                let r = from.read_at(&mut buf, pos)?;
                if r == 0 {
                    return Err(Error::new(
                        ErrorKind::UnexpectedEof,
                        "The file became shorter while it was being copied",
                    ));
                }
                to.write_all_at(&buf[..r], pos)?;
                n = r as isize;
            }
            pos += n as u64;
            ctl.update(|p| p.done_bytes = start + pos);
        }
    }
    Ok(())
}

struct Job<'a> {
    ctl: &'a Control,
    ask: &'a Ask,
    out: Outcome,
    for_files: Option<Answer>,
    for_dirs: Option<Answer>,
    made: Vec<gio::File>,
    moved: Vec<(gio::File, gio::File)>,
}

pub fn run(action: Action, ctl: &Control, ask: &Ask) -> Outcome {
    let mut j = Job {
        ctl,
        ask,
        out: Outcome::default(),
        for_files: None,
        for_dirs: None,
        made: vec![],
        moved: vec![],
    };
    j.start(action);
    j.out.cancelled = ctl.cancelled();
    j.out
}

impl Job<'_> {
    fn fail(&mut self, f: &gio::File, e: impl std::fmt::Display) {
        if !self.ctl.cancelled() {
            self.out.errors.push((display_name(f), e.to_string()));
        }
    }

    fn start(&mut self, action: Action) {
        match action {
            Action::Copy { items, dest } => {
                self.measure(&items);
                if !self.room(&dest) {
                    return;
                }
                for f in &items {
                    if !self.ctl.go() {
                        break;
                    }
                    self.transfer_top(f, &dest, false);
                }
                self.finish_created();
            }
            Action::Move { items, dest } => {
                self.ctl.update(|p| p.total_files = items.len() as u64);
                for f in &items {
                    if !self.ctl.go() {
                        break;
                    }
                    self.transfer_top(f, &dest, true);
                }
                if !self.moved.is_empty() {
                    let back = self.moved.drain(..).rev().map(|(a, b)| (b, a)).collect();
                    self.out.inverse = Some(Action::Relocate(back));
                }
            }
            Action::Relocate(pairs) => self.relocate(pairs),
            Action::Link { items, dest } => {
                for f in &items {
                    let (Some(p), Some(name)) = (f.path(), f.basename()) else {
                        self.fail(f, "Only local files can be linked");
                        continue;
                    };
                    let is_dir = kind(f) == Some(gio::FileType::Directory);
                    let l = free_name(&dest, &name.to_string_lossy(), is_dir);
                    match l.make_symbolic_link(p, Some(&self.ctl.cancel)) {
                        Ok(()) => self.made.push(l),
                        Err(e) => self.fail(f, e.message()),
                    }
                }
                self.finish_created();
            }
            Action::Trash(items) => self.trash(items),
            Action::Restore(items) => self.restore(items),
            Action::Purge(items) => {
                self.ctl.update(|p| p.total_files = items.len() as u64);
                for i in items {
                    if !self.ctl.go() {
                        break;
                    }
                    let name = i.name.to_string_lossy().into_owned();
                    self.ctl.update(|p| p.current = name.clone());
                    if let Err(e) = trash::os_limited::purge_all([i]) {
                        self.out.errors.push((name, e.to_string()));
                    }
                    self.ctl.update(|p| p.done_files += 1);
                }
            }
            Action::Delete(items) => {
                self.measure(&items);
                for f in &items {
                    if !self.ctl.go() {
                        break;
                    }
                    self.delete(f);
                }
            }
            Action::NewFolder(f) => match f.make_directory(Some(&self.ctl.cancel)) {
                Ok(()) => {
                    self.made.push(f);
                    self.finish_created();
                }
                Err(e) => self.fail(&f, e.message()),
            },
            Action::NewFile { file, template } => {
                let r = match template {
                    Some(t) => t.copy(
                        &file,
                        gio::FileCopyFlags::TARGET_DEFAULT_PERMS,
                        Some(&self.ctl.cancel),
                        None,
                    ),
                    None => file
                        .create(gio::FileCreateFlags::NONE, Some(&self.ctl.cancel))
                        .and_then(|s| s.close(gio::Cancellable::NONE))
                        .map(|_| ()),
                };
                match r {
                    Ok(()) => {
                        self.made.push(file);
                        self.finish_created();
                    }
                    Err(e) => self.fail(&file, e.message()),
                }
            }
            Action::Compress {
                items,
                output,
                format,
                password,
            } => {
                let files: Vec<_> = items.iter().map(gio::File::for_path).collect();
                self.measure(&files);
                match crate::archive::create(&items, &output, format, password.as_deref(), self.ctl)
                {
                    Ok(()) => {
                        self.made.push(gio::File::for_path(&output));
                        self.finish_created();
                    }
                    Err(e) => self.fail(&gio::File::for_path(output), e),
                }
            }
            Action::Extract {
                archives,
                dest,
                password,
            } => {
                for a in archives {
                    if !self.ctl.go() {
                        break;
                    }
                    match crate::archive::extract(&a, &dest, password.as_deref(), self.ctl) {
                        Ok(p) => self.made.push(gio::File::for_path(p)),
                        Err(crate::archive::Error::Password) => {
                            self.out.needs_password = true;
                            if password.is_some() {
                                self.fail(&gio::File::for_path(a), "Wrong password");
                            }
                        }
                        Err(e) => self.fail(&gio::File::for_path(a), e),
                    }
                }
                self.finish_created();
            }
        }
    }

    fn finish_created(&mut self) {
        let made = std::mem::take(&mut self.made);
        if !made.is_empty() {
            self.out.inverse = Some(Action::Trash(made.clone()));
        }
        self.out.created.extend(made);
        self.out.created.dedup_by(|a, b| a.equal(b));
    }

    /// Total size and count, for the progress bar.
    fn measure(&mut self, items: &[gio::File]) {
        self.ctl.update(|p| p.current = "Counting files".into());
        let mut stack: Vec<_> = items.to_vec();
        while let Some(f) = stack.pop() {
            if !self.ctl.go() {
                return;
            }
            let Ok(i) = f.query_info(ATTRS, NOFOLLOW, Some(&self.ctl.cancel)) else {
                continue;
            };
            self.ctl.update(|p| {
                p.total_files += 1;
                if i.file_type() == gio::FileType::Regular {
                    p.total_bytes += i.attribute_uint64("standard::size");
                }
            });
            if i.file_type() == gio::FileType::Directory {
                if let Ok(c) = children(&f, &self.ctl.cancel) {
                    stack.extend(c.iter().map(|c| f.child(c.name())));
                }
            }
        }
    }

    fn room(&mut self, dest: &gio::File) -> bool {
        let need = self.ctl.progress.lock().unwrap().total_bytes;
        let free = dest
            .query_filesystem_info("filesystem::free", Some(&self.ctl.cancel))
            .ok()
            .filter(|i| i.has_attribute("filesystem::free"))
            .map(|i| i.attribute_uint64("filesystem::free"));
        match free {
            Some(f) if f < need => {
                let msg = format!(
                    "Not enough space: {} needed, {} free",
                    glib::format_size(need),
                    glib::format_size(f)
                );
                self.fail(dest, msg);
                false
            }
            _ => true,
        }
    }

    fn transfer_top(&mut self, src: &gio::File, dest: &gio::File, is_move: bool) {
        let Some(name) = src.basename() else {
            self.fail(src, "This location cannot be copied");
            return;
        };
        if kind(src) == Some(gio::FileType::Directory) && inside(dest, src) {
            self.fail(src, "A folder cannot be placed inside itself");
            return;
        }
        let before = self.made.len();
        if let Some(f) = self.transfer(src, dest, &name, is_move) {
            if is_move || self.made.len() == before {
                self.out.created.push(f);
            }
        }
    }

    fn resolve(&mut self, src: &gio::File, dest: &gio::File, merge: bool) -> Answer {
        let slot = if merge { self.for_dirs } else { self.for_files };
        if let Some(a) = slot {
            return a;
        }
        let (a, all) = (self.ask)(Conflict {
            src: src.clone(),
            dest: dest.clone(),
            merge,
        });
        if a == Answer::Cancel {
            self.ctl.cancel.cancel();
        } else if all {
            if merge {
                self.for_dirs = Some(a);
            } else {
                self.for_files = Some(a);
            }
        }
        a
    }

    /// Copies or moves one item. Returns where it ended up, or None if any part
    /// of it was skipped or failed, in which case a move keeps the source.
    fn transfer(
        &mut self,
        src: &gio::File,
        dir: &gio::File,
        name: &Path,
        is_move: bool,
    ) -> Option<gio::File> {
        if !self.ctl.go() {
            return None;
        }
        let cancel = self.ctl.cancel.clone();
        let info = match src.query_info(ATTRS, NOFOLLOW, Some(&cancel)) {
            Ok(i) => i,
            Err(e) => {
                self.fail(src, e.message());
                return None;
            }
        };
        let is_dir = info.file_type() == gio::FileType::Directory;
        let size = info.attribute_uint64("standard::size");
        let text = name.to_string_lossy().into_owned();
        self.ctl.update(|p| p.current = text.clone());

        let mut dst = dir.child(name);
        let mut merge = false;
        let mut replace = false;
        if let Some(k) = kind(&dst) {
            if dst.equal(src) {
                if is_move {
                    return Some(dst);
                }
                dst = free_name(dir, &text, is_dir);
            } else {
                let both = is_dir && k == gio::FileType::Directory;
                match self.resolve(src, &dst, both) {
                    Answer::Cancel => return None,
                    Answer::Skip => {
                        self.ctl.update(|p| p.done_bytes += size);
                        return None;
                    }
                    Answer::KeepBoth => dst = free_name(dir, &text, is_dir),
                    Answer::Replace if both => merge = true,
                    // A file over a folder or the reverse: the old one goes to the
                    // trash first, because it may hold far more than one file.
                    Answer::Replace if is_dir || k == gio::FileType::Directory => {
                        if let Err(e) = dst.trash(Some(&cancel)) {
                            self.fail(&dst, e.message());
                            return None;
                        }
                    }
                    Answer::Replace => replace = true,
                }
            }
        }

        if is_move && !merge {
            let mut flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS
                | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE
                | gio::FileCopyFlags::ALL_METADATA;
            if replace {
                flags |= gio::FileCopyFlags::OVERWRITE;
            }
            match src.move_(&dst, flags, Some(&cancel), None) {
                Ok(()) => {
                    self.moved.push((src.clone(), dst.clone()));
                    self.ctl.update(|p| p.done_files += 1);
                    return Some(dst);
                }
                // Another drive: copy, then remove the source.
                Err(e)
                    if e.matches(gio::IOErrorEnum::NotSupported)
                        || e.matches(gio::IOErrorEnum::WouldRecurse) =>
                {
                    let known = self.ctl.progress.lock().unwrap().total_bytes;
                    if known == 0 {
                        self.ctl
                            .update(|p| p.total_files = p.total_files.saturating_sub(1));
                        self.measure(std::slice::from_ref(src));
                    }
                }
                Err(e) => {
                    self.fail(src, e.message());
                    return None;
                }
            }
        }

        if is_dir {
            self.transfer_dir(src, dst, merge, is_move)
        } else {
            let regular = info.file_type() == gio::FileType::Regular;
            self.transfer_file(src, dst, dir, (size, regular), replace, is_move)
        }
    }

    fn transfer_dir(
        &mut self,
        src: &gio::File,
        dst: gio::File,
        merge: bool,
        is_move: bool,
    ) -> Option<gio::File> {
        let cancel = self.ctl.cancel.clone();
        if !merge {
            if let Err(e) = dst.make_directory(Some(&cancel)) {
                self.fail(&dst, e.message());
                return None;
            }
        }
        let list = match children(src, &cancel) {
            Ok(l) => l,
            Err(e) => {
                self.fail(src, e.message());
                return None;
            }
        };
        let (made, moved) = (self.made.len(), self.moved.len());
        let mut whole = true;
        for c in list {
            whole &= self
                .transfer(&src.child(c.name()), &dst, &c.name(), is_move)
                .is_some();
        }
        if !merge {
            let _ = src.copy_attributes(
                &dst,
                gio::FileCopyFlags::ALL_METADATA | gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                Some(&cancel),
            );
            // The new folder stands for everything inside it.
            self.made.truncate(made);
            if !is_move {
                self.made.push(dst.clone());
            }
        }
        self.ctl.update(|p| p.done_files += 1);
        if is_move && whole {
            if let Err(e) = src.delete(Some(&cancel)) {
                self.fail(src, e.message());
                return None;
            }
            if !merge {
                self.moved.truncate(moved);
                self.moved.push((src.clone(), dst.clone()));
            }
        }
        (whole || !is_move).then_some(dst)
    }

    /// Writes to a hidden temporary name and renames it into place, so a cancelled
    /// or failed copy never leaves half a file under the real name.
    fn transfer_file(
        &mut self,
        src: &gio::File,
        dst: gio::File,
        dir: &gio::File,
        (size, regular): (u64, bool),
        replace: bool,
        is_move: bool,
    ) -> Option<gio::File> {
        let cancel = self.ctl.cancel.clone();
        let tmp = dir.child(format!(".~xorez-{:08x}", glib::random_int()));
        let start = self.ctl.progress.lock().unwrap().done_bytes;
        let ctl = self.ctl;
        let mut cb = |done: i64, _total: i64| {
            ctl.update(|p| p.done_bytes = start + done.max(0) as u64);
            ctl.go();
        };
        let flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::ALL_METADATA;
        let big = size >= BIG && regular;
        let copied = match (src.path(), tmp.path()) {
            (Some(a), Some(b)) if big => copy_big(&a, &b, ctl, start)
                .map(|()| {
                    // Extended attributes and the owner are kept where the drive allows it.
                    // GIO reports the ones it cannot set, such as the size, as an error.
                    let _ = src.copy_attributes(&tmp, flags, Some(&cancel));
                })
                .and_then(|()| {
                    let m = std::fs::metadata(&a)?;
                    let _ = std::fs::set_permissions(&b, m.permissions()); // not on FAT
                    std::fs::File::options()
                        .write(true)
                        .open(&b)
                        .and_then(|f| f.set_modified(m.modified()?))
                        .or(Ok(()))
                })
                .map_err(|e: std::io::Error| e.to_string()),
            _ => src
                .copy(&tmp, flags, Some(&cancel), Some(&mut cb))
                .map_err(|e| e.message().to_string()),
        };
        if let Err(e) = copied {
            let _ = tmp.delete(gio::Cancellable::NONE);
            self.fail(src, e);
            return None;
        }
        self.ctl.update(|p| p.done_bytes = start + size);
        let mut flags =
            gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE;
        if replace {
            flags |= gio::FileCopyFlags::OVERWRITE;
        }
        if let Err(e) = tmp.move_(&dst, flags, Some(&cancel), None) {
            let _ = tmp.delete(gio::Cancellable::NONE);
            self.fail(src, e.message());
            return None;
        }
        self.ctl.update(|p| p.done_files += 1);
        if is_move {
            if let Err(e) = src.delete(Some(&cancel)) {
                self.fail(src, e.message());
                return None;
            }
            self.moved.push((src.clone(), dst.clone()));
        } else if !replace {
            // Undoing a copy must not remove a file that replaced an older one.
            self.made.push(dst.clone());
        }
        Some(dst)
    }

    fn relocate(&mut self, pairs: Vec<(gio::File, gio::File)>) {
        self.ctl.update(|p| p.total_files = pairs.len() as u64);
        let flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::ALL_METADATA;
        let cancel = self.ctl.cancel.clone();
        // Targets that are also sources (a to b while b to a) go through a
        // temporary name, and so does a change of case only.
        let uris: std::collections::HashSet<_> =
            pairs.iter().map(|(a, _)| a.uri().to_lowercase()).collect();
        let mut staged = vec![];
        for (from, to) in pairs {
            if from.equal(&to) {
                continue;
            }
            if uris.contains(&to.uri().to_lowercase()) {
                let Some(parent) = from.parent() else {
                    continue;
                };
                let tmp = parent.child(format!(".~xorez-{:08x}", glib::random_int()));
                match from.move_(&tmp, flags, Some(&cancel), None) {
                    Ok(()) => staged.push((from, tmp, to)),
                    Err(e) => self.fail(&from, e.message()),
                }
            } else {
                staged.push((from.clone(), from, to));
            }
        }
        for (orig, now, to) in staged {
            let go = self.ctl.go();
            let result = if !go {
                Err("Cancelled".to_string())
            } else if exists(&to) {
                Err(format!("“{}” already exists", display_name(&to)))
            } else {
                if let Some(p) = to.parent() {
                    if !exists(&p) {
                        let _ = p.make_directory_with_parents(Some(&cancel));
                    }
                }
                match now.move_(
                    &to,
                    flags | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE,
                    Some(&cancel),
                    None,
                ) {
                    // Back to another drive: copy and remove, like any other move.
                    Err(e)
                        if e.matches(gio::IOErrorEnum::NotSupported)
                            || e.matches(gio::IOErrorEnum::WouldRecurse) =>
                    {
                        let (Some(dir), Some(name)) = (to.parent(), to.basename()) else {
                            continue;
                        };
                        if self.transfer(&now, &dir, &name, true).is_some() {
                            self.out.created.push(to);
                        }
                        continue;
                    }
                    r => r.map_err(|e| e.message().to_string()),
                }
            };
            match result {
                Ok(()) => {
                    self.moved.push((orig, to.clone()));
                    self.out.created.push(to);
                }
                Err(e) => {
                    if !now.equal(&orig) {
                        let _ = now.move_(&orig, flags, gio::Cancellable::NONE, None);
                    }
                    self.fail(&orig, e);
                }
            }
            self.ctl.update(|p| p.done_files += 1);
        }
        if !self.moved.is_empty() {
            let back = self.moved.drain(..).rev().map(|(a, b)| (b, a)).collect();
            self.out.inverse = Some(Action::Relocate(back));
        }
    }

    fn trash(&mut self, items: Vec<gio::File>) {
        self.ctl.update(|p| p.total_files = items.len() as u64);
        let mut originals = vec![];
        for f in items {
            if !self.ctl.go() {
                break;
            }
            self.ctl.update(|p| p.current = display_name(&f));
            let real = f
                .path()
                .and_then(|p| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?)));
            match f.trash(Some(&self.ctl.cancel)) {
                Ok(()) => originals.extend(real),
                Err(e) if e.matches(gio::IOErrorEnum::NotSupported) => self.out.untrashable.push(f),
                Err(e) => self.fail(&f, e.message()),
            }
            self.ctl.update(|p| p.done_files += 1);
        }
        if originals.is_empty() {
            return;
        }
        // The newest entry for each path is the one just made.
        let mut found: std::collections::HashMap<PathBuf, trash::TrashItem> = Default::default();
        for i in trash::os_limited::list().unwrap_or_default() {
            let p = i.original_path();
            let key = p
                .parent()
                .and_then(|d| d.canonicalize().ok())
                .and_then(|d| Some(d.join(p.file_name()?)))
                .unwrap_or(p);
            if originals.contains(&key) && found.get(&key).is_none_or(|o| newer(&i, o)) {
                found.insert(key, i);
            }
        }
        if !found.is_empty() {
            self.out.inverse = Some(Action::Restore(found.into_values().collect()));
        }
    }

    fn restore(&mut self, items: Vec<trash::TrashItem>) {
        self.ctl.update(|p| p.total_files = items.len() as u64);
        for i in items {
            if !self.ctl.go() {
                break;
            }
            let to = gio::File::for_path(i.original_path());
            if exists(&to) {
                self.fail(&to, "Something with this name is already there");
            } else {
                if let Some(p) = to.parent() {
                    let _ = p.make_directory_with_parents(gio::Cancellable::NONE);
                }
                match trash::os_limited::restore_all([i]) {
                    Ok(()) => self.made.push(to),
                    Err(e) => self.fail(&to, e),
                }
            }
            self.ctl.update(|p| p.done_files += 1);
        }
        self.finish_created();
    }

    fn delete(&mut self, f: &gio::File) {
        if !self.ctl.go() {
            return;
        }
        let cancel = self.ctl.cancel.clone();
        let before = self.out.errors.len();
        let info = f.query_info(ATTRS, NOFOLLOW, Some(&cancel)).ok();
        if info
            .as_ref()
            .is_some_and(|i| i.file_type() == gio::FileType::Directory)
        {
            match children(f, &cancel) {
                Ok(l) => l.iter().for_each(|c| self.delete(&f.child(c.name()))),
                Err(e) => self.fail(f, e.message()),
            }
        }
        // A folder whose contents failed would only add a second error.
        if self.out.errors.len() == before && self.ctl.go() {
            if let Err(e) = f.delete(Some(&cancel)) {
                self.fail(f, e.message());
            }
        }
        self.ctl.update(|p| {
            p.done_files += 1;
            p.done_bytes += info
                .filter(|i| i.file_type() == gio::FileType::Regular)
                .map_or(0, |i| i.attribute_uint64("standard::size"));
        });
    }
}

fn newer(a: &trash::TrashItem, b: &trash::TrashItem) -> bool {
    // Two deletions within one second tie, so the id breaks it.
    (a.time_deleted, &a.id) > (b.time_deleted, &b.id)
}

/// Runs a job on its own thread.
pub fn spawn(action: Action, ctl: Arc<Control>, ask: Ask) -> async_channel::Receiver<Outcome> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let out = run(action, &ctl, &ask);
        let _ = tx.send_blocking(out);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn f(p: impl AsRef<Path>) -> gio::File {
        gio::File::for_path(p)
    }
    fn go(a: Action, answer: Answer) -> Outcome {
        run(
            a,
            &Control::default(),
            &(Box::new(move |_| (answer, true)) as Ask),
        )
    }
    fn tree(d: &Path) {
        fs::create_dir_all(d.join("a/sub")).unwrap();
        fs::write(d.join("a/one.txt"), "one").unwrap();
        fs::write(d.join("a/sub/two.txt"), "two").unwrap();
        symlink("one.txt", d.join("a/link")).unwrap();
        symlink("/nowhere/at/all", d.join("a/broken")).unwrap();
        fs::create_dir(d.join("b")).unwrap();
    }
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn copy_keeps_links_modes_and_times() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        fs::set_permissions(d.join("a/one.txt"), fs::Permissions::from_mode(0o750)).unwrap();
        let o = go(
            Action::Copy {
                items: vec![f(d.join("a"))],
                dest: f(d.join("b")),
            },
            Answer::Cancel,
        );
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(names(&d.join("b/a")), ["broken", "link", "one.txt", "sub"]);
        assert_eq!(
            fs::read_link(d.join("b/a/broken")).unwrap(),
            Path::new("/nowhere/at/all")
        );
        assert_eq!(
            fs::read_to_string(d.join("b/a/sub/two.txt")).unwrap(),
            "two"
        );
        let (x, y) = (
            fs::metadata(d.join("a/one.txt")).unwrap(),
            fs::metadata(d.join("b/a/one.txt")).unwrap(),
        );
        assert_eq!(y.permissions().mode() & 0o777, 0o750);
        assert_eq!(x.modified().unwrap(), y.modified().unwrap());
    }

    #[test]
    fn copy_into_same_folder_makes_a_numbered_copy() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("x.tar.gz"), "1").unwrap();
        for _ in 0..2 {
            go(
                Action::Copy {
                    items: vec![f(t.path().join("x.tar.gz"))],
                    dest: f(t.path()),
                },
                Answer::Cancel,
            );
        }
        assert_eq!(
            names(t.path()),
            ["x (2).tar.gz", "x (3).tar.gz", "x.tar.gz"]
        );
    }

    #[test]
    fn folder_never_goes_inside_itself() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path());
        symlink(t.path().join("a/sub"), t.path().join("sneaky")).unwrap();
        for dest in ["a/sub", "a", "sneaky"] {
            for mv in [true, false] {
                let (items, dest) = (vec![f(t.path().join("a"))], f(t.path().join(dest)));
                let o = go(
                    if mv {
                        Action::Move { items, dest }
                    } else {
                        Action::Copy { items, dest }
                    },
                    Answer::Replace,
                );
                assert_eq!(o.errors.len(), 1);
            }
        }
        assert_eq!(names(&t.path().join("a/sub")), ["two.txt"]);
    }

    #[test]
    fn clashes() {
        for (ans, expect_y, count) in [
            (Answer::Replace, "new", 1),
            (Answer::Skip, "old", 1),
            (Answer::KeepBoth, "old", 2),
        ] {
            let t = tempfile::tempdir().unwrap();
            let d = t.path();
            fs::create_dir(d.join("to")).unwrap();
            fs::write(d.join("y"), "new").unwrap();
            fs::write(d.join("to/y"), "old").unwrap();
            let o = go(
                Action::Move {
                    items: vec![f(d.join("y"))],
                    dest: f(d.join("to")),
                },
                ans,
            );
            assert!(o.errors.is_empty());
            assert_eq!(fs::read_to_string(d.join("to/y")).unwrap(), expect_y);
            assert_eq!(names(&d.join("to")).len(), count);
            assert_eq!(d.join("y").exists(), ans == Answer::Skip);
        }
    }

    #[test]
    fn merging_a_move_can_be_undone() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        fs::create_dir_all(d.join("b/a")).unwrap();
        fs::write(d.join("b/a/kept.txt"), "kept").unwrap();
        let o = go(
            Action::Move {
                items: vec![f(d.join("a"))],
                dest: f(d.join("b")),
            },
            Answer::Replace,
        );
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!d.join("a").exists());
        assert_eq!(
            names(&d.join("b/a")),
            ["broken", "kept.txt", "link", "one.txt", "sub"]
        );
        let o = go(o.inverse.unwrap(), Answer::Cancel);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(names(&d.join("a")), ["broken", "link", "one.txt", "sub"]);
        assert_eq!(names(&d.join("b/a")), ["kept.txt"]);
    }

    #[test]
    fn move_across_drives() {
        let shm = Path::new("/dev/shm");
        if !shm.is_dir() {
            return;
        }
        let (t, u) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir_in(shm).unwrap(),
        );
        tree(t.path());
        let o = go(
            Action::Move {
                items: vec![f(t.path().join("a"))],
                dest: f(u.path()),
            },
            Answer::Cancel,
        );
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!t.path().join("a").exists());
        assert_eq!(
            names(&u.path().join("a")),
            ["broken", "link", "one.txt", "sub"]
        );
        let o = go(o.inverse.unwrap(), Answer::Cancel);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(
            names(&t.path().join("a")),
            ["broken", "link", "one.txt", "sub"]
        );
    }

    #[test]
    fn swapping_two_names() {
        let t = tempfile::tempdir().unwrap();
        let p = |n: &str| f(t.path().join(n));
        fs::write(t.path().join("a"), "A").unwrap();
        fs::write(t.path().join("b"), "B").unwrap();
        let o = go(
            Action::Relocate(vec![(p("a"), p("b")), (p("b"), p("a"))]),
            Answer::Cancel,
        );
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(fs::read_to_string(t.path().join("a")).unwrap(), "B");
        go(o.inverse.unwrap(), Answer::Cancel);
        assert_eq!(fs::read_to_string(t.path().join("a")).unwrap(), "A");
        assert_eq!(names(t.path()), ["a", "b"]);
    }

    #[test]
    fn renaming_never_overwrites() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("a"), "A").unwrap();
        fs::write(t.path().join("b"), "B").unwrap();
        let o = go(
            Action::Relocate(vec![(f(t.path().join("a")), f(t.path().join("b")))]),
            Answer::Replace,
        );
        assert_eq!(o.errors.len(), 1);
        assert_eq!(fs::read_to_string(t.path().join("b")).unwrap(), "B");
    }

    #[test]
    fn delete_does_not_follow_links() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("safe")).unwrap();
        fs::write(t.path().join("safe/x"), "x").unwrap();
        fs::create_dir(t.path().join("gone")).unwrap();
        symlink(t.path().join("safe"), t.path().join("gone/link")).unwrap();
        let o = go(
            Action::Delete(vec![f(t.path().join("gone"))]),
            Answer::Cancel,
        );
        assert!(o.errors.is_empty());
        assert_eq!(names(t.path()), ["safe"]);
        assert_eq!(names(&t.path().join("safe")), ["x"]);
    }

    #[test]
    fn cancel_leaves_no_partial_file() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        fs::create_dir(d.join("to")).unwrap();
        fs::write(d.join("big"), vec![1u8; 40 << 20]).unwrap();
        let ctl = Arc::new(Control::default());
        ctl.paused.store(true, Ordering::Relaxed);
        let rx = spawn(
            Action::Copy {
                items: vec![f(d.join("big"))],
                dest: f(d.join("to")),
            },
            ctl.clone(),
            Box::new(|_| (Answer::Cancel, true)),
        );
        std::thread::sleep(Duration::from_millis(150));
        ctl.cancel.cancel();
        let o = rx.recv_blocking().unwrap();
        assert!(o.cancelled && o.errors.is_empty());
        assert!(names(&d.join("to")).is_empty());
    }

    #[test]
    fn big_and_sparse_files() {
        let (t, shm) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir_in("/dev/shm").unwrap(),
        );
        let d = t.path();
        let data: Vec<u8> = (0..(BIG as usize + 12_345))
            .map(|i| (i / 7) as u8)
            .collect();
        fs::write(d.join("big"), &data).unwrap();
        fs::set_permissions(d.join("big"), fs::Permissions::from_mode(0o640)).unwrap();
        let s = fs::File::create(d.join("sparse")).unwrap();
        s.set_len(BIG * 8).unwrap();
        std::os::unix::fs::FileExt::write_all_at(&s, b"end", BIG * 8 - 3).unwrap();
        fs::create_dir(d.join("to")).unwrap();
        for dest in [d.join("to"), shm.path().into()] {
            let ctl = Control::default();
            let items = vec![f(d.join("big")), f(d.join("sparse"))];
            let o = run(
                Action::Copy {
                    items,
                    dest: f(&dest),
                },
                &ctl,
                &(Box::new(|_| (Answer::Cancel, true)) as Ask),
            );
            assert!(o.errors.is_empty(), "{:?}", o.errors);
            assert!(fs::read(dest.join("big")).unwrap() == data);
            let (a, b) = (
                fs::metadata(d.join("big")).unwrap(),
                fs::metadata(dest.join("big")).unwrap(),
            );
            assert_eq!(
                (a.modified().unwrap(), 0o640),
                (b.modified().unwrap(), b.permissions().mode() & 0o777)
            );
            let m = fs::metadata(dest.join("sparse")).unwrap();
            assert_eq!(m.len(), BIG * 8);
            assert!(std::os::unix::fs::MetadataExt::blocks(&m) * 512 < BIG);
            assert!(fs::read(dest.join("sparse")).unwrap().ends_with(b"\0end"));
            let p = ctl.progress.lock().unwrap().clone();
            assert_eq!(p.done_bytes, p.total_bytes);
        }
    }

    #[test]
    fn trash_undo_and_redo() {
        // Needs a home folder on the same drive as the file.
        let t = tempfile::tempdir_in(glib::home_dir()).unwrap();
        fs::write(t.path().join("note é (1).txt"), "hi").unwrap();
        let file = f(t.path().join("note é (1).txt"));
        let o = go(Action::Trash(vec![file.clone()]), Answer::Cancel);
        assert!(o.errors.is_empty() && !exists(&file), "{:?}", o);
        let o = go(o.inverse.expect("restore"), Answer::Cancel);
        assert!(o.errors.is_empty() && exists(&file));
        let o = go(o.inverse.unwrap(), Answer::Cancel);
        assert!(!exists(&file));
        let Some(Action::Restore(items)) = o.inverse else {
            panic!()
        };
        assert!(go(Action::Purge(items), Answer::Cancel).errors.is_empty());
    }

    #[test]
    fn unreadable_items_are_reported_and_the_rest_is_copied() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        let items = vec![f(d.join("missing")), f(d.join("a/one.txt"))];
        let o = go(
            Action::Copy {
                items,
                dest: f(d.join("b")),
            },
            Answer::Cancel,
        );
        assert_eq!(o.errors.len(), 1);
        assert_eq!(names(&d.join("b")), ["one.txt"]);
    }

    #[test]
    fn names_split() {
        assert_eq!(split_name("a.tar.gz"), ("a", ".tar.gz"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("a.b.c"), ("a.b", ".c"));
        assert_eq!(split_name("end."), ("end.", ""));
    }
}
