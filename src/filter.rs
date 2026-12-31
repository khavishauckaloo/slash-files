//! What the search filters and the Select panel pick, and checking what is typed
//! into them.

use crate::config::Marks;
use crate::kinds::{self, Kind};
use gtk::glib;

/// Ticks in one group mean any of them. Ticks in different groups must all hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks {
    pub starred: bool,
    pub unstarred: bool,
    pub tagged: bool,
    pub untagged: bool,
    pub tags: Vec<String>,
    pub kinds: Vec<Kind>,
    /// Endings without the dot, in small letters.
    pub extensions: Vec<String>,
}

impl Picks {
    pub fn by_star(&self) -> bool {
        self.starred || self.unstarred
    }
    pub fn by_tag(&self) -> bool {
        self.tagged || self.untagged || !self.tags.is_empty()
    }
    pub fn by_type(&self) -> bool {
        !self.kinds.is_empty() || !self.extensions.is_empty()
    }
    pub fn by_mark(&self) -> bool {
        self.by_star() || self.by_tag()
    }
    pub fn is_empty(&self) -> bool {
        !self.by_mark() && !self.by_type()
    }

    pub fn mark_fits(&self, uri: &str, marks: &Marks) -> bool {
        let star = marks.starred.contains(uri);
        let tagged = marks.tags.contains_key(uri);
        (!self.by_star() || (self.starred && star) || (self.unstarred && !star))
            && (!self.by_tag()
                || (self.tagged && tagged)
                || (self.untagged && !tagged)
                || self.tags.iter().any(|t| marks.has(uri, t)))
    }

    pub fn type_fits(&self, name: &str, kind: Kind) -> bool {
        if !self.by_type() {
            return true;
        }
        let low = name.to_lowercase();
        self.kinds.contains(&kind)
            || (kind != Kind::Folder
                && self.extensions.iter().any(|e| {
                    low.strip_suffix(e.as_str())
                        .is_some_and(|s| s.ends_with('.'))
                }))
    }

    /// The names of what is ticked, for buttons and messages.
    pub fn mark_names(&self) -> Vec<String> {
        [
            (self.starred, "Starred"),
            (self.unstarred, "Not starred"),
            (self.tagged, "Tagged"),
            (self.untagged, "Not tagged"),
        ]
        .into_iter()
        .filter(|x| x.0)
        .map(|x| x.1.to_string())
        .chain(self.tags.iter().cloned())
        .collect()
    }
    pub fn type_names(&self) -> Vec<String> {
        kinds::FILTERS
            .iter()
            .filter(|(_, k)| self.kinds.contains(k))
            .map(|(n, _)| n.to_string())
            .chain(self.extensions.iter().map(|e| format!(".{e}")))
            .collect()
    }
}

/// "psd, .RAR *.tar.gz" becomes psd, rar and tar.gz.
pub fn extensions(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for word in text.split([',', ';', ' ']).filter(|w| !w.is_empty()) {
        let e = word
            .trim_start_matches('*')
            .trim_start_matches('.')
            .to_lowercase();
        let odd = |c: char| !(c.is_alphanumeric() || "._-+~".contains(c));
        if e.is_empty() || e.ends_with('.') || e.chars().any(odd) || e.len() > 32 {
            return Err(format!(
                "“{word}” is not a file ending. Write them like: psd, rar"
            ));
        }
        if !out.contains(&e) {
            out.push(e);
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------- sizes

pub const UNITS: [(&str, f64); 4] = [("Bytes", 1.0), ("KB", 1e3), ("MB", 1e6), ("GB", 1e9)];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SizeRule {
    #[default]
    Any,
    Exactly,
    AtLeast,
    AtMost,
    Between,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SizeChoice {
    pub rule: SizeRule,
    pub first: String,
    pub second: String,
    /// Index into `UNITS`.
    pub unit: usize,
}

impl Default for SizeChoice {
    fn default() -> Self {
        Self {
            rule: SizeRule::Any,
            first: String::new(),
            second: String::new(),
            unit: 2,
        }
    }
}

/// The number typed, and how many digits follow its point.
fn number(text: &str) -> Result<(f64, i32), String> {
    let t = text.trim().replace(',', ".");
    if t.is_empty() {
        return Err("Type a size first.".into());
    }
    if t.starts_with('-') {
        return Err("A file can't have a negative size.".into());
    }
    let plain = t.chars().all(|c| c.is_ascii_digit() || c == '.');
    let n: f64 = t
        .parse()
        .ok()
        .filter(|_| plain)
        .ok_or(format!("“{}” is not a number.", text.trim()))?;
    let decimals = t.split_once('.').map_or(0, |(_, d)| d.len()) as i32;
    Ok((n, decimals))
}

impl SizeChoice {
    /// The smallest and largest size in bytes that fit, or nothing for any size.
    pub fn range(&self) -> Result<Option<(u64, u64)>, String> {
        if self.rule == SizeRule::Any {
            return Ok(None);
        }
        let (unit, scale) = UNITS[self.unit.min(UNITS.len() - 1)];
        let bytes = |text: &str| -> Result<(f64, i32), String> {
            let (n, decimals) = number(text)?;
            let b = n * scale;
            if b > 1e15 {
                return Err("That is larger than any drive can hold.".into());
            }
            if unit == "Bytes" && decimals > 0 {
                return Err("Bytes are whole numbers.".into());
            }
            Ok((b, decimals))
        };
        let (a, decimals) = bytes(&self.first)?;
        Ok(Some(match self.rule {
            SizeRule::Any => unreachable!(),
            SizeRule::Exactly if unit == "Bytes" => (a as u64, a as u64),
            // Sizes are shown with one decimal, so 5 MB means what reads as 5.0 MB.
            SizeRule::Exactly => {
                let half = scale * 0.5 * 10f64.powi(-decimals.max(1));
                (
                    (a - half).max(0.0).ceil() as u64,
                    ((a + half).ceil() as u64).saturating_sub(1),
                )
            }
            SizeRule::AtLeast => (a.round() as u64, u64::MAX),
            SizeRule::AtMost => (0, a.round() as u64),
            SizeRule::Between => {
                let (b, _) = bytes(&self.second)?;
                if b < a {
                    return Err("The second size is smaller than the first.".into());
                }
                (a.round() as u64, b.round() as u64)
            }
        }))
    }

    pub fn describe(&self) -> String {
        let u = UNITS[self.unit.min(UNITS.len() - 1)].0;
        let (a, b) = (self.first.trim(), self.second.trim());
        match self.rule {
            SizeRule::Any => "Any size".into(),
            SizeRule::Exactly => format!("Exactly {a} {u}"),
            SizeRule::AtLeast => format!("At least {a} {u}"),
            SizeRule::AtMost => format!("At most {a} {u}"),
            SizeRule::Between => format!("{a} to {b} {u}"),
        }
    }
}

// ------------------------------------------------------------------------- dates

/// Year, month from 1, day of the month.
pub type Day = (i32, i32, i32);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum When {
    #[default]
    Any,
    Today,
    Yesterday,
    Week,
    Month,
    Year,
    On(Day),
    Between(Day, Day),
}

/// Which date of a file is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stamp {
    #[default]
    Changed,
    Created,
}

fn midnight(d: Day) -> Result<glib::DateTime, String> {
    glib::DateTime::from_local(d.0, d.1, d.2, 0, 0, 0.0).map_err(|_| "That is not a date.".into())
}

pub fn today() -> Day {
    glib::DateTime::now_local().map_or((1970, 1, 1), |d| d.ymd())
}

pub fn show_day(d: Day) -> String {
    midnight(d)
        .ok()
        .and_then(|t| t.format("%-d %b %Y").ok())
        .map_or_else(|| "?".into(), |s| s.to_string())
}

impl When {
    /// The first and last second that fit, or nothing for any time.
    pub fn range(&self, today: Day) -> Result<Option<(i64, i64)>, String> {
        let now = midnight(today)?;
        let back = |days: i32| -> Result<Day, String> {
            Ok(now.add_days(-days).map_err(|_| "Bad date.")?.ymd())
        };
        let (from, to) = match *self {
            When::Any => return Ok(None),
            When::Today => (today, today),
            When::Yesterday => (back(1)?, back(1)?),
            When::Week => (back(6)?, today),
            When::Month => (back(29)?, today),
            When::Year => (back(364)?, today),
            When::On(d) => (d, d),
            When::Between(a, b) => (a, b),
        };
        if from > to {
            return Err("The end date is before the start date.".into());
        }
        if from > today {
            return Err("That date is in the future, so nothing can match.".into());
        }
        let start = midnight(from)?.to_unix();
        let end = midnight(to)?
            .add_days(1)
            .map_err(|_| "Bad date.")?
            .to_unix()
            - 1;
        Ok(Some((start, end)))
    }

    pub fn describe(&self) -> String {
        match *self {
            When::Any => "Any time".into(),
            When::Today => "Today".into(),
            When::Yesterday => "Yesterday".into(),
            When::Week => "Past 7 days".into(),
            When::Month => "Past 30 days".into(),
            When::Year => "Past year".into(),
            When::On(d) => show_day(d),
            When::Between(a, b) if a == b => show_day(a),
            When::Between(a, b) => format!("{} to {}", show_day(a), show_day(b)),
        }
    }
}

// ------------------------------------------------------------------------ search

/// Everything chosen under the search box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub picks: Picks,
    pub stamp: Stamp,
    pub when: When,
    pub size: SizeChoice,
}

impl Filters {
    pub fn is_blank(&self) -> bool {
        self.picks.is_empty() && self.when == When::Any && self.size.rule == SizeRule::Any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(rule: SizeRule, a: &str, b: &str, unit: usize) -> Result<Option<(u64, u64)>, String> {
        SizeChoice {
            rule,
            first: a.into(),
            second: b.into(),
            unit,
        }
        .range()
    }

    #[test]
    fn reads_sizes() {
        use SizeRule::*;
        assert_eq!(size(Any, "junk", "", 2), Ok(None));
        assert_eq!(size(Exactly, "1234", "", 0), Ok(Some((1234, 1234))));
        assert_eq!(size(Exactly, "0", "", 0), Ok(Some((0, 0))));
        assert_eq!(size(Exactly, "5", "", 2), Ok(Some((4_950_000, 5_049_999))));
        assert_eq!(
            size(Exactly, "5.25", "", 2),
            Ok(Some((5_245_000, 5_254_999)))
        );
        assert_eq!(size(AtLeast, "1,5", "", 1), Ok(Some((1500, u64::MAX))));
        assert_eq!(size(AtMost, "2", "", 3), Ok(Some((0, 2_000_000_000))));
        assert_eq!(size(Between, "1", "2", 1), Ok(Some((1000, 2000))));
        assert_eq!(size(Between, "2", "2", 1), Ok(Some((2000, 2000))));
    }

    #[test]
    fn refuses_impossible_sizes() {
        use SizeRule::*;
        let says = |r: Result<_, String>, part: &str| {
            let e = r.map(|_: Option<(u64, u64)>| ()).unwrap_err();
            assert!(e.contains(part), "{e}");
        };
        says(size(Exactly, "-1", "", 2), "negative");
        says(size(Between, "1", "-2", 2), "negative");
        says(size(AtLeast, " ", "", 2), "Type a size");
        says(size(Between, "1", "", 2), "Type a size");
        says(size(AtLeast, "big", "", 2), "not a number");
        says(size(AtLeast, "1e3", "", 2), "not a number");
        says(size(AtLeast, "inf", "", 2), "not a number");
        says(size(AtLeast, "1.2.3", "", 2), "not a number");
        says(size(Exactly, "1.5", "", 0), "whole");
        says(size(AtLeast, "99999999999", "", 3), "larger than any drive");
        says(size(Between, "5", "1", 2), "smaller than the first");
    }

    #[test]
    fn describes_sizes() {
        let mut c = SizeChoice {
            first: "1".into(),
            second: "2".into(),
            ..Default::default()
        };
        for (rule, text) in [
            (SizeRule::Any, "Any size"),
            (SizeRule::Exactly, "Exactly 1 MB"),
            (SizeRule::AtLeast, "At least 1 MB"),
            (SizeRule::AtMost, "At most 1 MB"),
            (SizeRule::Between, "1 to 2 MB"),
        ] {
            c.rule = rule;
            assert_eq!(c.describe(), text);
        }
    }

    #[test]
    fn reads_file_endings() {
        assert_eq!(
            extensions("psd, .RAR *.tar.gz;psd"),
            Ok(vec!["psd".into(), "rar".into(), "tar.gz".into()])
        );
        assert_eq!(extensions("  "), Ok(vec![]));
        for bad in ["a/b", ".", "*", "x.", "a?b"] {
            assert!(extensions(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn counts_whole_days() {
        let now = (2026, 3, 10);
        let start = |d: Day| midnight(d).unwrap().to_unix();
        let range = |w: When| w.range(now).unwrap().unwrap();
        assert_eq!(When::Any.range(now), Ok(None));
        assert_eq!(range(When::Today), (start(now), start((2026, 3, 11)) - 1));
        assert_eq!(
            range(When::Yesterday),
            (start((2026, 3, 9)), start(now) - 1)
        );
        assert_eq!(range(When::Week).0, start((2026, 3, 4)));
        assert_eq!(range(When::Month).0, start((2026, 2, 9)));
        assert_eq!(range(When::Year).0, start((2025, 3, 11)));
        assert_eq!(
            range(When::On((2024, 6, 30))),
            (start((2024, 6, 30)), start((2024, 7, 1)) - 1)
        );
        let past = When::Between((2025, 11, 30), (2025, 12, 3));
        assert_eq!(
            range(past),
            (start((2025, 11, 30)), start((2025, 12, 4)) - 1)
        );
    }

    #[test]
    fn refuses_impossible_dates() {
        let now = (2026, 12, 31);
        let says = |w: When, part: &str| {
            let e = w.range(now).unwrap_err();
            assert!(e.contains(part), "{e}");
        };
        says(
            When::Between((2026, 12, 3), (2026, 11, 30)),
            "before the start",
        );
        says(When::On((2027, 1, 1)), "future");
        says(When::On((2026, 2, 30)), "not a date");
        // A range that only ends in the future is fine.
        assert!(When::Between((2026, 12, 30), (2027, 1, 5))
            .range(now)
            .is_ok());
    }

    #[test]
    fn describes_dates() {
        assert_eq!(When::On((2024, 6, 30)).describe(), "30 Jun 2024");
        assert_eq!(
            When::Between((2026, 11, 30), (2026, 12, 3)).describe(),
            "30 Nov 2026 to 3 Dec 2026"
        );
        // Both ends on one day read as that day.
        assert_eq!(
            When::Between((2024, 6, 30), (2024, 6, 30)).describe(),
            "30 Jun 2024"
        );
        for w in [
            When::Any,
            When::Today,
            When::Yesterday,
            When::Week,
            When::Month,
            When::Year,
        ] {
            assert!(!w.describe().is_empty());
        }
    }

    #[test]
    fn ticks_combine() {
        let mut m = Marks::default();
        m.toggle_star(&["file:///a".into()]);
        m.toggle_tag(&["file:///b".into()], "Work");
        let fits = |p: &Picks| {
            ["file:///a", "file:///b", "file:///c"]
                .into_iter()
                .filter(|u| p.mark_fits(u, &m))
                .collect::<Vec<_>>()
                .len()
        };
        let p = Picks::default();
        assert!(p.is_empty() && fits(&p) == 3 && p.type_fits("x", Kind::Other));
        let p = Picks {
            starred: true,
            ..Default::default()
        };
        assert_eq!(fits(&p), 1);
        let p = Picks {
            unstarred: true,
            ..Default::default()
        };
        assert_eq!(fits(&p), 2);
        let p = Picks {
            tagged: true,
            ..Default::default()
        };
        assert_eq!(fits(&p), 1);
        let p = Picks {
            untagged: true,
            tags: vec!["Work".into()],
            ..Default::default()
        };
        assert_eq!(fits(&p), 3);
        // Different groups must all hold.
        let p = Picks {
            starred: true,
            tags: vec!["Work".into()],
            ..Default::default()
        };
        assert_eq!(fits(&p), 0);
        assert_eq!(p.mark_names(), ["Starred", "Work"]);

        let p = Picks {
            kinds: vec![Kind::Image],
            extensions: vec!["psd".into(), "tar.gz".into()],
            ..Default::default()
        };
        assert!(p.type_fits("a.png", Kind::Image));
        assert!(p.type_fits("a.PSD", Kind::Other));
        assert!(p.type_fits("a.tar.gz", Kind::Archive));
        assert!(!p.type_fits("psd", Kind::Other));
        assert!(!p.type_fits("a.psd", Kind::Folder));
        assert_eq!(p.type_names(), ["Images", ".psd", ".tar.gz"]);
    }
}
