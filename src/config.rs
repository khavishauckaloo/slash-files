//! Settings, starred items and tags. Plain JSON in the usual XDG folders.

use gtk::glib;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ViewMode {
    #[default]
    Grid,
    List,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Type,
    Modified,
    Created,
}

/// One level of sorting: what to compare, and `true` for Z to A, largest or latest first.
pub type Level = (SortKey, bool);

/// What folders are sorted by until something else is chosen.
pub const LATEST_FIRST: Level = (SortKey::Modified, true);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomAction {
    pub name: String,
    /// `{files}`, `{file}` and `{dir}` are filled in.
    pub command: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub view: ViewMode,
    /// The first level decides, the others settle ties.
    pub order: Vec<Level>,
    /// Icon size in percent.
    pub scale: u32,
    pub hidden: bool,
    pub folders_first: bool,
    pub single_click: bool,
    pub thumbnails: bool,
    pub confirm_trash: bool,
    /// Whether file work is reported to the desktop's notifications.
    pub notify: bool,
    pub restore_tabs: bool,
    pub git: bool,
    pub sidebar: bool,
    pub preview: bool,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub tabs: Vec<String>,
    pub actions: Vec<CustomAction>,
    /// Keys from `PLACES`.
    pub hide: BTreeSet<String>,
    /// Trash older than this many days is deleted by itself. 0 means never.
    pub trash_days: u32,
    /// View and sort order remembered for single folders.
    pub views: BTreeMap<String, (ViewMode, Vec<Level>)>,
    /// What older versions saved. Only the view is still read from it.
    pub folders: BTreeMap<String, (ViewMode, SortKey, bool)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            view: ViewMode::Grid,
            order: vec![LATEST_FIRST],
            scale: 100,
            hidden: false,
            folders_first: true,
            single_click: false,
            thumbnails: true,
            confirm_trash: false,
            notify: true,
            restore_tabs: false,
            git: true,
            sidebar: true,
            preview: false,
            width: 1180,
            height: 740,
            maximized: false,
            tabs: vec![],
            actions: vec![],
            hide: BTreeSet::new(),
            trash_days: 0,
            views: BTreeMap::new(),
            folders: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Everything chosen goes back to how it started. The window's size, the open
    /// tabs and your own commands are kept, and stars and tags live elsewhere.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        (self.width, self.height, self.maximized) = (old.width, old.height, old.maximized);
        (self.tabs, self.actions) = (old.tabs, old.actions);
    }
}

/// Colours a tag can have.
pub const COLORS: &[(&str, &str)] = &[
    ("Red", "#dd8b7c"),
    ("Orange", "#e0a070"),
    ("Yellow", "#d6b97a"),
    ("Green", "#7fb08f"),
    ("Teal", "#86c2c4"),
    ("Blue", "#8fb0d6"),
    ("Purple", "#c79ac0"),
    ("Pink", "#e3a3b8"),
    ("White", "#e5e7eb"),
    ("Grey", "#9a9a9a"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub color: String,
}

/// Stars and tags. Files are kept as addresses, so they need no space on the
/// drive and never change the files themselves.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Marks {
    pub starred: BTreeSet<String>,
    pub tags: BTreeMap<String, Vec<String>>,
    /// The tags there are, in the order they are shown.
    pub list: Vec<Tag>,
}

impl Default for Marks {
    fn default() -> Self {
        let first = ["Red", "Yellow", "Green", "Blue", "Purple"];
        let list = COLORS
            .iter()
            .filter(|(n, _)| first.contains(n))
            .map(|(n, c)| Tag {
                name: n.to_string(),
                color: c.to_string(),
            })
            .collect();
        Self {
            starred: BTreeSet::new(),
            tags: BTreeMap::new(),
            list,
        }
    }
}

impl Marks {
    /// What is wrong with a name for a tag, if anything. `old` is the tag being renamed.
    pub fn tag_problem(&self, name: &str, old: Option<&str>) -> Option<String> {
        let name = name.trim();
        if name.is_empty() {
            return Some("Give it a name".into());
        }
        if name.chars().count() > 30 {
            return Some("Up to 30 letters".into());
        }
        if name.chars().any(char::is_control) {
            return Some("One line only".into());
        }
        let same =
            |t: &Tag| t.name.to_lowercase() == name.to_lowercase() && Some(t.name.as_str()) != old;
        self.list
            .iter()
            .any(same)
            .then(|| "There is already a tag with this name".into())
    }
    pub fn add_tag(&mut self, name: &str, color: &str) -> Result<(), String> {
        if let Some(p) = self.tag_problem(name, None) {
            return Err(p);
        }
        self.list.push(Tag {
            name: name.trim().into(),
            color: color.into(),
        });
        Ok(())
    }
    pub fn rename_tag(&mut self, old: &str, new: &str) -> Result<(), String> {
        if let Some(p) = self.tag_problem(new, Some(old)) {
            return Err(p);
        }
        let new = new.trim();
        self.list
            .iter_mut()
            .filter(|t| t.name == old)
            .for_each(|t| t.name = new.into());
        self.tags
            .values_mut()
            .flatten()
            .filter(|t| *t == old)
            .for_each(|t| *t = new.into());
        Ok(())
    }
    pub fn recolor(&mut self, name: &str, color: &str) {
        self.list
            .iter_mut()
            .filter(|t| t.name == name)
            .for_each(|t| t.color = color.into());
    }
    pub fn delete_tag(&mut self, name: &str) {
        self.list.retain(|t| t.name != name);
        self.clear_tag(name);
    }
    /// Takes the tag off every file but keeps the tag.
    pub fn clear_tag(&mut self, name: &str) {
        self.tags.values_mut().for_each(|v| v.retain(|t| t != name));
        self.tags.retain(|_, v| !v.is_empty());
    }
    pub fn has(&self, uri: &str, name: &str) -> bool {
        self.tags
            .get(uri)
            .is_some_and(|v| v.iter().any(|t| t == name))
    }
    pub fn tagged(&self, name: &str) -> Vec<String> {
        self.tags
            .iter()
            .filter(|(_, v)| v.iter().any(|t| t == name))
            .map(|(u, _)| u.clone())
            .collect()
    }
    /// Adds the tag, or takes it off when every one of them has it. True when added.
    pub fn toggle_tag(&mut self, uris: &[String], name: &str) -> bool {
        let all = uris.iter().all(|u| self.has(u, name));
        for u in uris {
            let v = self.tags.entry(u.clone()).or_default();
            v.retain(|t| t != name);
            if !all {
                v.push(name.into());
            }
        }
        self.tags.retain(|_, v| !v.is_empty());
        !all
    }
    /// Stars, or takes the stars off when every one of them has one. True when starred.
    pub fn toggle_star(&mut self, uris: &[String]) -> bool {
        let all = uris.iter().all(|u| self.starred.contains(u));
        for u in uris {
            if all {
                self.starred.remove(u);
            } else {
                self.starred.insert(u.clone());
            }
        }
        !all
    }
    /// The first colour no tag has yet.
    pub fn next_color(&self) -> &'static str {
        COLORS
            .iter()
            .map(|(_, c)| *c)
            .find(|c| !self.list.iter().any(|t| t.color == *c))
            .unwrap_or(COLORS[self.list.len() % COLORS.len()].1)
    }
}

pub fn tag_color(name: &str) -> String {
    marks(|m| {
        m.list
            .iter()
            .find(|t| t.name == name)
            .map_or("#888888".into(), |t| t.color.clone())
    })
}
pub fn tag_uri(name: &str) -> String {
    format!("tag:///{}", glib::Uri::escape_string(name, None, true))
}
pub fn tag_name(uri: &str) -> String {
    let raw = uri.trim_start_matches("tag:///");
    glib::Uri::unescape_string(raw, None).map_or(raw.into(), |s| s.into())
}

/// Items in the trash for longer than `days`. An unknown date never counts.
pub fn older_than(deleted: i64, days: u32, now: i64) -> bool {
    deleted > 0 && now - deleted >= days as i64 * 86400
}

/// Parts of the sidebar that can be hidden, by the key used in the settings.
pub const PLACES: &[(&str, &str)] = &[
    ("recent", "Recent"),
    ("starred", "Starred"),
    ("desktop", "Desktop"),
    ("documents", "Documents"),
    ("downloads", "Downloads"),
    ("pictures", "Pictures"),
    ("music", "Music"),
    ("videos", "Videos"),
    ("bookmarks", "Bookmarks"),
    ("servers", "Servers"),
    ("tags", "Tags"),
];

thread_local! {
    static SETTINGS: RefCell<Settings> = RefCell::new(load(settings_path()));
    static MARKS: RefCell<Marks> = RefCell::new(load(marks_path()));
}

pub fn dir() -> PathBuf {
    glib::user_config_dir().join("slash-files")
}
fn settings_path() -> PathBuf {
    dir().join("settings.json")
}
fn marks_path() -> PathBuf {
    glib::user_data_dir().join("slash-files/marks.json")
}

fn load<T: DeserializeOwned + Default>(p: PathBuf) -> T {
    let Ok(text) = std::fs::read(&p) else {
        return T::default();
    };
    serde_json::from_slice(&text).unwrap_or_else(|e| {
        // Keep the unreadable file so nothing in it is lost.
        eprintln!(
            "slash-files: {} could not be read ({e}), using defaults",
            p.display()
        );
        let _ = std::fs::rename(&p, p.with_extension("json.broken"));
        T::default()
    })
}

fn save<T: Serialize>(p: PathBuf, v: &T) {
    let write = || -> std::io::Result<()> {
        let dir = p.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut t = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut t, v)?;
        t.persist(&p).map_err(|e| e.error)?;
        Ok(())
    };
    if let Err(e) = write() {
        eprintln!("slash-files: {} could not be saved: {e}", p.display());
    }
}

pub fn get<R>(f: impl FnOnce(&Settings) -> R) -> R {
    SETTINGS.with_borrow(f)
}
pub fn set(f: impl FnOnce(&mut Settings)) {
    let s = SETTINGS.with_borrow_mut(|s| {
        f(s);
        s.clone()
    });
    save(settings_path(), &s);
}
pub fn marks<R>(f: impl FnOnce(&Marks) -> R) -> R {
    MARKS.with_borrow(f)
}
pub fn set_marks(f: impl FnOnce(&mut Marks)) {
    let m = MARKS.with_borrow_mut(|m| {
        f(m);
        m.clone()
    });
    save(marks_path(), &m);
}

/// Stars and tags follow a renamed or moved item, and everything inside it.
pub fn follow(pairs: &[(String, String)]) {
    let moved = |u: &str| {
        pairs
            .iter()
            .find_map(|(a, b)| match u.strip_prefix(a.as_str()) {
                Some("") => Some(b.clone()),
                Some(rest) if rest.starts_with('/') => Some(format!("{b}{rest}")),
                _ => None,
            })
    };
    if marks(|m| {
        !m.starred
            .iter()
            .chain(m.tags.keys())
            .any(|u| moved(u).is_some())
    }) {
        return;
    }
    set_marks(|m| {
        m.starred = std::mem::take(&mut m.starred)
            .into_iter()
            .map(|u| moved(&u).unwrap_or(u))
            .collect();
        m.tags = std::mem::take(&mut m.tags)
            .into_iter()
            .map(|(u, t)| (moved(&u).unwrap_or(u), t))
            .collect();
    });
}

/// Sidebar bookmarks are the ones GTK and Files (Nautilus) use, so they stay in step.
pub fn bookmarks() -> Vec<(String, Option<String>)> {
    std::fs::read_to_string(bookmarks_path())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| match l.split_once(' ') {
            Some((u, n)) => (u.to_string(), Some(n.to_string())),
            None => (l.to_string(), None),
        })
        .collect()
}
pub fn bookmarks_path() -> PathBuf {
    glib::user_config_dir().join("gtk-3.0/bookmarks")
}
pub fn set_bookmarks(v: &[(String, Option<String>)]) {
    let text: String = v
        .iter()
        .map(|(u, n)| match n {
            Some(n) => format!("{u} {n}\n"),
            None => format!("{u}\n"),
        })
        .collect();
    let p = bookmarks_path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let _ = std::fs::write(p, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_or_partial_settings_still_load() {
        let s: Settings = serde_json::from_str(r#"{"scale": 150, "gone": true}"#).unwrap();
        assert_eq!((s.scale, s.folders_first), (150, true));
        // Older settings keep working, and start out latest first.
        let s: Settings = serde_json::from_str(
            r#"{"sort": "Name", "descending": false, "zoom": 4,
                "folders": {"file:///a": ["List", "Size", true]}}"#,
        )
        .unwrap();
        assert_eq!((s.order, s.scale), (vec![LATEST_FIRST], 100));
        assert_eq!(s.folders["file:///a"].0, ViewMode::List);
    }

    fn sample() -> Marks {
        let mut m = Marks::default();
        m.toggle_tag(&["file:///a".into(), "file:///b".into()], "Red");
        m.toggle_tag(&["file:///a".into()], "Blue");
        m
    }

    #[test]
    fn marks_from_an_older_version_get_the_first_tags() {
        let m: Marks =
            serde_json::from_str(r#"{"starred":["file:///a"],"tags":{"file:///a":["Red"]}}"#)
                .unwrap();
        assert_eq!(m.list.len(), 5);
        assert!(m.has("file:///a", "Red"));
        // Someone who deleted every tag does not get them back.
        let m: Marks = serde_json::from_str(r#"{"list":[]}"#).unwrap();
        assert!(m.list.is_empty());
    }

    #[test]
    fn no_two_tags_share_a_name() {
        let mut m = sample();
        assert!(m.add_tag(" red ", "#fff").is_err());
        assert!(m.add_tag("  ", "#fff").is_err());
        assert!(m.add_tag(&"x".repeat(31), "#fff").is_err());
        m.add_tag(" Uni work ", "#fff").unwrap();
        assert_eq!(m.list.last().unwrap().name, "Uni work");
        assert!(m.rename_tag("Uni work", "BLUE").is_err());
        assert!(
            m.rename_tag("Red", "RED").is_ok(),
            "only the letter case changes"
        );
        assert_eq!(m.tagged("RED").len(), 2);
    }

    #[test]
    fn a_tag_goes_on_and_comes_off() {
        let mut m = sample();
        let both = ["file:///a".to_string(), "file:///b".to_string()];
        assert!(
            m.toggle_tag(&both, "Blue"),
            "one of the two has it, so both get it"
        );
        assert_eq!(m.tagged("Blue").len(), 2);
        assert_eq!(m.tags["file:///a"].len(), 2, "never twice on one file");
        assert!(!m.toggle_tag(&both, "Blue"));
        assert!(m.tagged("Blue").is_empty());
        m.toggle_tag(&both, "Red");
        assert!(m.tags.is_empty());
    }

    #[test]
    fn renaming_and_deleting_reach_every_file() {
        let mut m = sample();
        m.rename_tag("Red", "Urgent").unwrap();
        assert_eq!((m.tagged("Urgent").len(), m.tagged("Red").len()), (2, 0));
        m.delete_tag("Urgent");
        assert!(!m.list.iter().any(|t| t.name == "Urgent"));
        assert_eq!(m.tags.len(), 1, "the file with another tag keeps it");
        m.clear_tag("Blue");
        assert!(m.tags.is_empty() && m.list.iter().any(|t| t.name == "Blue"));
    }

    #[test]
    fn stars_follow_the_same_rule() {
        let mut m = Marks::default();
        let v = ["file:///a".to_string(), "file:///b".to_string()];
        m.toggle_star(&v[..1]);
        assert!(m.toggle_star(&v) && m.starred.len() == 2);
        assert!(!m.toggle_star(&v) && m.starred.is_empty());
    }

    #[test]
    fn tag_addresses() {
        for n in ["Red", "Uni work", "50% done", "été/2026", "a#b?c"] {
            assert_eq!(tag_name(&tag_uri(n)), n);
        }
    }

    #[test]
    fn trash_age() {
        let now = 100 * 86400;
        assert!(older_than(now - 30 * 86400, 30, now));
        assert!(!older_than(now - 30 * 86400 + 1, 30, now));
        assert!(!older_than(0, 1, now), "no date, so it stays");
        assert!(!older_than(now + 500, 1, now), "a clock that was wrong");
    }
}
