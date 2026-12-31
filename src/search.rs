//! Recursive search, duplicate finder and disk usage. All run on worker threads.

use crate::config::Marks;
use crate::filter::{Picks, Stamp};
use crate::kinds::{self, Kind};
use gtk::gio;
use gtk::prelude::*;
use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    pub regex: bool,
    pub contents: bool,
    pub hidden: bool,
    /// Stars, tags and types that were ticked.
    pub picks: Picks,
    /// The stars and tags there were when the search began.
    pub marks: Marks,
    /// Which date, and the first and last second that fit.
    pub when: Option<(Stamp, i64, i64)>,
    /// The smallest and largest size in bytes. Folders never fit.
    pub size: Option<(u64, u64)>,
}

pub struct Matcher {
    q: Query,
    re: Option<Regex>,
    words: Vec<String>,
}

impl Matcher {
    pub fn new(q: &Query) -> Result<Self, String> {
        let re = if q.regex || q.contents {
            let p = if q.regex {
                q.text.clone()
            } else {
                regex::escape(&q.text)
            };
            Some(
                RegexBuilder::new(&p)
                    .case_insensitive(true)
                    .build()
                    .map_err(|_| "Not a valid pattern")?,
            )
        } else {
            None
        };
        Ok(Self {
            re,
            words: q
                .text
                .to_lowercase()
                .split_whitespace()
                .map(String::from)
                .collect(),
            q: q.clone(),
        })
    }

    /// Every word must appear, in any order.
    pub fn name(&self, name: &str) -> bool {
        match &self.re {
            Some(re) if self.q.regex => re.is_match(name),
            _ => {
                let l = name.to_lowercase();
                self.words.iter().all(|w| l.contains(w.as_str()))
            }
        }
    }

    fn date_fits(&self, changed: i64, created: i64) -> bool {
        self.q.when.is_none_or(|(stamp, from, to)| {
            let t = match stamp {
                Stamp::Changed => changed,
                // Without a creation date, the change date has to do.
                Stamp::Created if created > 0 => created,
                Stamp::Created => changed,
            };
            (from..=to).contains(&t)
        })
    }

    fn size_fits(&self, is_dir: bool, size: u64) -> bool {
        self.q
            .size
            .is_none_or(|(min, max)| !is_dir && (min..=max).contains(&size))
    }

    fn meta(&self, path: &Path, m: &std::fs::Metadata) -> bool {
        let kind = if m.is_dir() {
            Kind::Folder
        } else {
            kinds::by_name(&path.to_string_lossy())
        };
        let secs = |t: std::io::Result<std::time::SystemTime>| {
            t.ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64)
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.q.picks.type_fits(&name, kind)
            && self.size_fits(!m.is_file(), m.len())
            && self.date_fits(secs(m.modified()), secs(m.created()))
    }

    pub fn marked(&self, uri: &str) -> bool {
        self.q.picks.mark_fits(uri, &self.q.marks)
    }

    /// The same checks for an item already on screen.
    pub fn facts(
        &self,
        name: &str,
        kind: Kind,
        is_dir: bool,
        size: u64,
        (changed, created): (i64, i64),
    ) -> bool {
        self.q.picks.type_fits(name, kind)
            && self.size_fits(is_dir, size)
            && self.date_fits(changed, created)
    }

    /// The first matching line, for text files only.
    fn contents(&self, path: &Path) -> Option<(usize, String)> {
        let re = self.re.as_ref()?;
        let mut r = BufReader::with_capacity(64 << 10, std::fs::File::open(path).ok()?);
        if r.fill_buf().ok()?.iter().take(8192).any(|b| *b == 0) {
            return None;
        }
        let mut buf = vec![];
        for n in 1.. {
            buf.clear();
            // Very long lines are read in pieces so memory stays bounded.
            if (&mut r).take(1 << 20).read_until(b'\n', &mut buf).ok()? == 0 {
                return None;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Some(m) = re.find(&line) {
                let from = line[..m.start()]
                    .char_indices()
                    .rev()
                    .nth(30)
                    .map_or(0, |(i, _)| i);
                return Some((n, line[from..].trim().chars().take(160).collect()));
            }
        }
        None
    }
}

pub struct Hit {
    pub path: PathBuf,
    pub note: Option<String>,
}

/// Streams results in batches until done or cancelled. Stays on real folders:
/// links are listed, never followed.
pub fn search(
    root: &Path,
    m: Matcher,
    cancel: &gio::Cancellable,
    tx: &async_channel::Sender<Vec<Hit>>,
) {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(6);
    let walk = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .hidden(!m.q.hidden)
        .follow_links(false)
        .threads(threads)
        .filter_entry(|e| !matches!(e.path().to_str(), Some("/proc" | "/sys" | "/dev")))
        .build_parallel();
    let m = &m;
    walk.run(|| {
        let mut batch = Batch {
            items: vec![],
            last: std::time::Instant::now(),
            tx: tx.clone(),
        };
        Box::new(move |e| {
            if cancel.is_cancelled() {
                return ignore::WalkState::Quit;
            }
            let Ok(e) = e else {
                return ignore::WalkState::Continue;
            };
            if e.depth() == 0 {
                return ignore::WalkState::Continue;
            }
            let name = e.file_name().to_string_lossy();
            if !m.q.contents && !m.name(&name) {
                return ignore::WalkState::Continue;
            }
            if m.q.picks.by_mark() && !m.marked(&gio::File::for_path(e.path()).uri()) {
                return ignore::WalkState::Continue;
            }
            let needs_meta =
                m.q.contents || m.q.picks.by_type() || m.q.size.is_some() || m.q.when.is_some();
            let mut note = None;
            if needs_meta {
                let Ok(meta) = e.metadata() else {
                    return ignore::WalkState::Continue;
                };
                if !m.meta(e.path(), &meta) {
                    return ignore::WalkState::Continue;
                }
                if m.q.contents {
                    if !meta.is_file() {
                        return ignore::WalkState::Continue;
                    }
                    match m.contents(e.path()) {
                        Some((n, l)) => note = Some(format!("{n}: {l}")),
                        None => return ignore::WalkState::Continue,
                    }
                }
            }
            if !batch.push(Hit {
                path: e.into_path(),
                note,
            }) {
                return ignore::WalkState::Quit;
            }
            ignore::WalkState::Continue
        })
    });
}

struct Batch {
    items: Vec<Hit>,
    last: std::time::Instant,
    tx: async_channel::Sender<Vec<Hit>>,
}
impl Batch {
    fn push(&mut self, h: Hit) -> bool {
        self.items.push(h);
        if self.items.len() >= 200 || self.last.elapsed().as_millis() > 80 {
            self.last = std::time::Instant::now();
            return self
                .tx
                .send_blocking(std::mem::take(&mut self.items))
                .is_ok();
        }
        true
    }
}
impl Drop for Batch {
    fn drop(&mut self) {
        if !self.items.is_empty() {
            let _ = self.tx.send_blocking(std::mem::take(&mut self.items));
        }
    }
}

/// Groups of files with identical contents, the most wasteful first.
pub fn duplicates(
    root: &Path,
    hidden: bool,
    cancel: &gio::Cancellable,
    status: &async_channel::Sender<String>,
) -> Vec<(u64, Vec<PathBuf>)> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut inodes = HashSet::new();
    let mut n = 0u64;
    for e in ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .hidden(!hidden)
        .follow_links(false)
        .build()
        .flatten()
    {
        if cancel.is_cancelled() {
            return vec![];
        }
        let Ok(m) = e.metadata() else { continue };
        // Two names for one inode are not a duplicate and free no space.
        if m.is_file() && m.len() > 0 && inodes.insert((m.dev(), m.ino())) {
            by_size.entry(m.len()).or_default().push(e.into_path());
            n += 1;
            if n.is_multiple_of(500) {
                let _ = status.try_send(format!("{n} files looked at"));
            }
        }
    }
    let groups: Vec<_> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    let total: usize = groups.iter().map(|(_, v)| v.len()).sum();
    let (mut done, mut out) = (0, vec![]);
    for (size, paths) in groups {
        let mut heads: HashMap<_, Vec<PathBuf>> = HashMap::new();
        for p in paths {
            done += 1;
            let _ = status.try_send(format!("Comparing {done} of {total}"));
            if let Some(h) = hash(&p, Some(16 << 10), cancel) {
                heads.entry(h).or_default().push(p);
            }
        }
        for v in heads.into_values().filter(|v| v.len() > 1) {
            let mut full: HashMap<_, Vec<PathBuf>> = HashMap::new();
            for p in v {
                if cancel.is_cancelled() {
                    return vec![];
                }
                if let Some(h) = hash(&p, None, cancel) {
                    full.entry(h).or_default().push(p);
                }
            }
            for mut v in full.into_values().filter(|v| v.len() > 1) {
                v.sort();
                out.push((size, v));
            }
        }
    }
    out.sort_by_key(|(s, v)| std::cmp::Reverse(s * (v.len() as u64 - 1)));
    out
}

fn hash(p: &Path, limit: Option<u64>, cancel: &gio::Cancellable) -> Option<blake3::Hash> {
    let f = std::fs::File::open(p).ok()?;
    let mut f: Box<dyn Read> = match limit {
        Some(l) => Box::new(f.take(l)),
        None => Box::new(f),
    };
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0; 256 << 10];
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        match f.read(&mut buf).ok()? {
            0 => return Some(h.finalize()),
            n => h.update(&buf[..n]),
        };
    }
}

#[derive(Debug, Default)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
    pub children: Vec<Node>,
}

/// Space really used on this drive, biggest first. Other drives are left out.
pub fn usage(
    root: &Path,
    cancel: &gio::Cancellable,
    status: &async_channel::Sender<String>,
) -> Node {
    fn walk(
        p: &Path,
        dev: u64,
        seen: &mut HashSet<u64>,
        n: &mut u64,
        c: &gio::Cancellable,
        s: &async_channel::Sender<String>,
    ) -> Node {
        let mut node = Node {
            name: p
                .file_name()
                .map_or("/".into(), |n| n.to_string_lossy().into_owned()),
            is_dir: true,
            ..Default::default()
        };
        let Ok(rd) = std::fs::read_dir(p) else {
            return node;
        };
        for e in rd.flatten() {
            if c.is_cancelled() {
                break;
            }
            let Ok(m) = e.metadata() else { continue };
            if m.dev() != dev {
                continue;
            }
            *n += 1;
            if (*n).is_multiple_of(2000) {
                let _ = s.try_send(format!("{n} items counted"));
            }
            let own = if m.nlink() > 1 && !m.is_dir() && !seen.insert(m.ino()) {
                0
            } else {
                m.blocks() * 512
            };
            let mut child = if m.is_dir() {
                walk(&e.path(), dev, seen, n, c, s)
            } else {
                Node {
                    name: e.file_name().to_string_lossy().into_owned(),
                    files: 1,
                    ..Default::default()
                }
            };
            child.size += own;
            node.size += child.size;
            node.files += child.files;
            node.children.push(child);
        }
        node.children.sort_by_key(|c| std::cmp::Reverse(c.size));
        node
    }
    let dev = std::fs::metadata(root).map_or(0, |m| m.dev());
    walk(root, dev, &mut HashSet::new(), &mut 0, cancel, status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn find(d: &Path, q: Query) -> Vec<String> {
        let (tx, rx) = async_channel::unbounded();
        search(d, Matcher::new(&q).unwrap(), &gio::Cancellable::new(), &tx);
        drop(tx);
        let mut v = vec![];
        while let Ok(b) = rx.try_recv() {
            v.extend(b.into_iter().map(|h| {
                h.path
                    .strip_prefix(d)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            }));
        }
        v.sort();
        v
    }

    #[test]
    fn searches() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        fs::create_dir_all(d.join("sub/.secret")).unwrap();
        fs::write(d.join("Holiday Plan.txt"), "first\nBeach at Flic en Flac\n").unwrap();
        fs::write(d.join("sub/plan of holiday.png"), [0u8, 1, 2]).unwrap();
        fs::write(d.join("sub/.secret/holiday"), "beach").unwrap();
        std::os::unix::fs::symlink("..", d.join("sub/loop")).unwrap();
        let q = |t: &str| Query {
            text: t.into(),
            ..Default::default()
        };
        assert_eq!(
            find(d, q("holiday PLAN")),
            ["Holiday Plan.txt", "sub/plan of holiday.png"]
        );
        assert_eq!(
            find(
                d,
                Query {
                    hidden: true,
                    ..q("holiday")
                }
            )
            .len(),
            3
        );
        assert_eq!(
            find(
                d,
                Query {
                    picks: Picks {
                        kinds: vec![Kind::Image],
                        ..Default::default()
                    },
                    ..q("holiday")
                }
            ),
            ["sub/plan of holiday.png"]
        );
        assert_eq!(
            find(
                d,
                Query {
                    contents: true,
                    ..q("beach")
                }
            ),
            ["Holiday Plan.txt"]
        );
        assert_eq!(
            find(
                d,
                Query {
                    regex: true,
                    ..q("^plan")
                }
            ),
            ["sub/plan of holiday.png"]
        );
        let only = |picks: Picks, marks: Marks| Query {
            picks,
            marks,
            ..q("")
        };
        let mut marks = Marks::default();
        marks.toggle_star(&[gio::File::for_path(d.join("Holiday Plan.txt")).uri().into()]);
        let starred = Picks {
            starred: true,
            ..Default::default()
        };
        assert_eq!(find(d, only(starred, marks.clone())), ["Holiday Plan.txt"]);
        let rest = Picks {
            unstarred: true,
            ..Default::default()
        };
        assert!(!find(d, only(rest, marks)).contains(&"Holiday Plan.txt".to_string()));
        let endings = Picks {
            extensions: vec!["png".into()],
            ..Default::default()
        };
        assert_eq!(
            find(d, only(endings, Marks::default())),
            ["sub/plan of holiday.png"]
        );
        let size = |min, max| Query {
            size: Some((min, max)),
            ..q("")
        };
        assert_eq!(find(d, size(10, u64::MAX)), ["Holiday Plan.txt"]);
        assert_eq!(find(d, size(3, 3)), ["sub/plan of holiday.png"]);
    }

    #[test]
    fn searches_between_dates() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let at = |name: &str, secs: u64| {
            let f = fs::File::create(d.join(name)).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
                .unwrap();
        };
        at("june", 1_719_748_800);
        at("december", 1_764_700_000);
        let when = |from, to| Query {
            when: Some((Stamp::Changed, from, to)),
            ..Default::default()
        };
        assert_eq!(find(d, when(1_719_700_000, 1_719_800_000)), ["june"]);
        assert_eq!(find(d, when(1_719_748_800, 1_719_748_800)), ["june"]);
        assert_eq!(find(d, when(1_700_000_000, 1_800_000_000)).len(), 2);
        // Both were made just now, whatever date they carry.
        let made = Query {
            when: Some((Stamp::Created, 1_767_000_000, i64::MAX)),
            ..Default::default()
        };
        let m = Matcher::new(&made).unwrap();
        assert!(m.facts("x", Kind::Other, false, 0, (0, 1_767_000_001)));
        assert!(!m.facts("x", Kind::Other, false, 0, (1_700_000_000, 0)));
    }

    #[test]
    fn finds_duplicates_but_not_hard_links() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let big = vec![7u8; 50_000];
        let mut other = big.clone();
        other[49_999] = 1; // same size and same beginning
        fs::write(d.join("a"), &big).unwrap();
        fs::write(d.join("b"), &big).unwrap();
        fs::write(d.join("c"), &other).unwrap();
        fs::hard_link(d.join("c"), d.join("c2")).unwrap();
        let (tx, _rx) = async_channel::bounded(1);
        let r = duplicates(d, false, &gio::Cancellable::new(), &tx);
        assert_eq!(r, [(50_000, vec![d.join("a"), d.join("b")])]);
    }

    #[test]
    fn counts_usage() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("d")).unwrap();
        fs::write(t.path().join("d/x"), vec![1; 100_000]).unwrap();
        fs::write(t.path().join("y"), "y").unwrap();
        let (tx, _rx) = async_channel::bounded(1);
        let n = usage(t.path(), &gio::Cancellable::new(), &tx);
        assert_eq!((n.files, n.children[0].name.as_str()), (2, "d"));
        assert!(n.children[0].size >= 100_000);
    }
}
