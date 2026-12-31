//! Which files in a folder Git sees as changed.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub branch: String,
    /// First path part below the folder, and a one letter mark.
    pub marks: HashMap<String, char>,
}

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let o = Command::new("git")
        // A repository can name programs for Git to run. Browsing must never do that.
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status.success().then_some(o.stdout)
}

pub fn status(dir: &Path) -> Option<Status> {
    if !dir.ancestors().any(|d| d.join(".git").exists()) {
        return None;
    }
    let prefix = String::from_utf8(git(dir, &["rev-parse", "--show-prefix"])?)
        .ok()?
        .trim_end()
        .to_string();
    let raw = git(
        dir,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--ignore-submodules",
            "--",
            ".",
        ],
    )?;
    let mut s = parse(&String::from_utf8_lossy(&raw), &prefix);
    if s.branch.is_empty() {
        s.branch = "detached".into();
    }
    Some(s)
}

fn parse(raw: &str, prefix: &str) -> Status {
    let mut s = Status::default();
    let mut it = raw.split('\0');
    while let Some(l) = it.next() {
        if l.len() < 4 {
            continue;
        }
        if let Some(b) = l.strip_prefix("## ") {
            let b = b.strip_prefix("No commits yet on ").unwrap_or(b);
            if !b.starts_with("HEAD (") {
                s.branch = b.split("...").next().unwrap_or(b).to_string();
            }
            continue;
        }
        let (Some(code), Some(path)) = (l.get(..2), l.get(3..)) else {
            continue;
        };
        if code.starts_with(['R', 'C']) {
            it.next(); // the old name
        }
        let mark = match code {
            "??" => '?',
            c if c.contains('U') || c == "AA" || c == "DD" => '!',
            c if c.contains('A') => 'A',
            c if c.contains('D') => 'D',
            _ => 'M',
        };
        let Some(first) = path.strip_prefix(prefix).and_then(|p| p.split('/').next()) else {
            continue;
        };
        let whole = path.len() == prefix.len() + first.len();
        let e = s.marks.entry(first.to_string()).or_insert(mark);
        if !whole && *e != mark {
            *e = 'M';
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses() {
        let raw = "## main...origin/main [ahead 1]\0 M src/a.rs\0?? src/new.rs\0R  src/b.rs\0src/old.rs\0A  src/x/y\0";
        let s = parse(raw, "");
        assert_eq!((s.branch.as_str(), s.marks["src"]), ("main", 'M'));
        let s = parse(raw, "src/");
        assert_eq!(
            (
                s.marks["a.rs"],
                s.marks["new.rs"],
                s.marks["b.rs"],
                s.marks["x"]
            ),
            ('M', '?', 'M', 'A')
        );
        assert!(!s.marks.contains_key("old.rs"));
    }
}
