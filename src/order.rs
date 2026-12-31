//! Sorting by several things at once.

use crate::config::{Level, SortKey};
use crate::ui::item::{self, Data};
use gtk::glib;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

pub const KEYS: [SortKey; 5] = [
    SortKey::Name,
    SortKey::Size,
    SortKey::Type,
    SortKey::Modified,
    SortKey::Created,
];

pub fn name_of(k: SortKey) -> &'static str {
    match k {
        SortKey::Name => "Name",
        SortKey::Size => "Size",
        SortKey::Type => "Type",
        SortKey::Modified => "Modified",
        SortKey::Created => "Created",
    }
}

/// The two directions of a key, the one it starts with first. The flag means
/// Z to A, largest first or latest first.
pub fn directions(k: SortKey) -> [(&'static str, bool); 2] {
    match k {
        SortKey::Name | SortKey::Type => [("A to Z", false), ("Z to A", true)],
        SortKey::Size => [("Largest first", true), ("Smallest first", false)],
        SortKey::Modified | SortKey::Created => [("Latest first", true), ("Oldest first", false)],
    }
}

/// "Modified, latest first, then Name, A to Z"
pub fn describe(order: &[Level]) -> String {
    order
        .iter()
        .map(|(k, desc)| {
            let way = directions(*k).iter().find(|d| d.1 == *desc).unwrap().0;
            let way = if way.starts_with("A ") || way.starts_with("Z ") {
                way.to_string()
            } else {
                way.to_lowercase()
            };
            format!("{}, {way}", name_of(*k))
        })
        .collect::<Vec<_>>()
        .join(", then ")
}

/// A new download or copy counts as recent even when it kept an older date.
fn changed(d: &Data) -> i64 {
    d.mtime.max(d.ctime)
}

/// Drives that do not record it leave the date the file was last changed.
pub fn created(d: &Data) -> i64 {
    if d.ctime > 0 {
        d.ctime
    } else {
        d.mtime
    }
}

/// The calendar day a moment falls on, where this computer is.
fn day(t: i64) -> (i32, i32) {
    thread_local!(static KNOWN: RefCell<HashMap<i64, (i32, i32)>> = Default::default());
    // Time zones are whole quarters of an hour, so a quarter never spans two days.
    let quarter = t.div_euclid(900);
    KNOWN.with_borrow_mut(|m| {
        if m.len() > 50_000 {
            m.clear();
        }
        *m.entry(quarter).or_insert_with(|| {
            glib::DateTime::from_unix_local(quarter * 900)
                .map_or((0, 0), |d| (d.year(), d.day_of_year()))
        })
    })
}

pub fn compare(a: &Data, b: &Data, order: &[Level], folders_first: bool) -> Ordering {
    if folders_first && a.is_dir != b.is_dir {
        return b.is_dir.cmp(&a.is_dir);
    }
    let by_name = || item::natural(&a.name, &b.name);
    for (n, (key, desc)) in order.iter().enumerate() {
        // Times differ to the second, which would leave nothing for the levels
        // that follow to settle. With more to come, a date means the day.
        let date = |x: i64, y: i64| {
            if n + 1 < order.len() {
                day(x).cmp(&day(y))
            } else {
                x.cmp(&y)
            }
        };
        let o = match key {
            SortKey::Name => by_name(),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Type => a.type_text().cmp(&b.type_text()),
            SortKey::Modified => date(changed(a), changed(b)),
            SortKey::Created => date(created(a), created(b)),
        };
        let o = if *desc { o.reverse() } else { o };
        if o != Ordering::Equal {
            return o;
        }
    }
    by_name()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Kind;
    use gtk::gio;

    fn file(name: &str, size: u64, mtime: i64, ctime: i64) -> Data {
        Data {
            file: gio::File::for_path(name),
            name: name.into(),
            kind: Kind::Other,
            is_dir: false,
            size,
            mtime,
            ctime,
            mode: 0,
            hidden: false,
            link: None,
            mime: String::new(),
            readable: true,
            broken: false,
            note: None,
            trashed: None,
        }
    }

    fn sorted(files: &[Data], order: &[Level], folders_first: bool) -> Vec<String> {
        let mut v = files.to_vec();
        v.sort_by(|a, b| compare(a, b, order, folders_first));
        v.into_iter().map(|d| d.name).collect()
    }

    /// Noon on 10 March 2026, far from any midnight.
    const NOON: i64 = 1_773_144_000;

    #[test]
    fn sorts_by_each_key_both_ways() {
        let f = [
            file("b.txt", 5, NOON, 0),
            file("a.zip", 50, NOON - 100, 0),
            file("c.md", 1, NOON + 100, 0),
        ];
        let by = |k, desc| sorted(&f, &[(k, desc)], false);
        assert_eq!(by(SortKey::Name, false), ["a.zip", "b.txt", "c.md"]);
        assert_eq!(by(SortKey::Name, true), ["c.md", "b.txt", "a.zip"]);
        assert_eq!(by(SortKey::Size, true), ["a.zip", "b.txt", "c.md"]);
        assert_eq!(by(SortKey::Size, false), ["c.md", "b.txt", "a.zip"]);
        assert_eq!(by(SortKey::Modified, true), ["c.md", "b.txt", "a.zip"]);
        assert_eq!(by(SortKey::Modified, false), ["a.zip", "b.txt", "c.md"]);
        assert_eq!(by(SortKey::Type, false).len(), 3);
    }

    #[test]
    fn a_new_download_with_an_old_date_is_recent() {
        let f = [
            file("edited", 1, NOON, NOON - 1000),
            file("downloaded", 1, NOON - 9_000_000, NOON + 50),
            file("old", 1, NOON - 500, NOON - 600),
        ];
        assert_eq!(
            sorted(&f, &[(SortKey::Modified, true)], false),
            ["downloaded", "edited", "old"]
        );
        // Created goes by the creation date alone, or the change date without one.
        let f = [file("no-date", 1, NOON, 0), file("newer", 1, 5, NOON + 1)];
        assert_eq!(
            sorted(&f, &[(SortKey::Created, true)], false),
            ["newer", "no-date"]
        );
    }

    #[test]
    fn a_date_followed_by_another_key_compares_days() {
        let f = [
            file("b", 1, NOON + 60, 0),
            file("a", 9, NOON, 0),
            file("z", 1, NOON - 3 * 86400, 0),
        ];
        let two = [(SortKey::Modified, true), (SortKey::Size, true)];
        assert_eq!(sorted(&f, &two, false), ["a", "b", "z"]);
        let one = [(SortKey::Modified, true)];
        assert_eq!(sorted(&f, &one, false), ["b", "a", "z"]);
    }

    #[test]
    fn folders_can_stay_first() {
        let mut dir = file("zz", 0, 0, 0);
        dir.is_dir = true;
        let f = [file("a", 1, NOON, 0), dir];
        let order = [(SortKey::Name, false)];
        assert_eq!(sorted(&f, &order, true), ["zz", "a"]);
        assert_eq!(sorted(&f, &order, false), ["a", "zz"]);
        assert_eq!(sorted(&f, &[], false), ["a", "zz"]);
    }

    #[test]
    fn says_what_it_sorts_by() {
        assert_eq!(
            describe(&[(SortKey::Modified, true), (SortKey::Name, false)]),
            "Modified, latest first, then Name, A to Z"
        );
    }
}
