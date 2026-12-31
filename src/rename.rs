//! Works out new names for a batch rename. Nothing here touches the disk.

use regex::RegexBuilder;

#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// Find and replace, either plain text or a regular expression.
    Replace {
        find: String,
        with: String,
        regex: bool,
        case: bool,
    },
    /// `{name}`, `{ext}`, `{date}`, `{n}`, `{nnn}` (padded) and `{parent}`.
    Template {
        text: String,
        start: u64,
    },
    Case(Case),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Case {
    Lower,
    Upper,
    Title,
    Snake,
    Kebab,
}

pub struct Input {
    pub name: String,
    pub is_dir: bool,
    pub date: String,
    pub parent: String,
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub new: String,
    pub problem: Option<&'static str>,
}

/// `taken` answers whether a name outside the batch is already used.
pub fn preview(
    inputs: &[Input],
    rule: &Rule,
    taken: impl Fn(&str) -> bool,
) -> Result<Vec<Row>, String> {
    let re = match rule {
        Rule::Replace {
            find, regex, case, ..
        } if !find.is_empty() => {
            let pat = if *regex {
                find.clone()
            } else {
                regex::escape(find)
            };
            Some(
                RegexBuilder::new(&pat)
                    .case_insensitive(!case)
                    .build()
                    .map_err(|_| "Not a valid pattern".to_string())?,
            )
        }
        _ => None,
    };
    let mut rows: Vec<Row> = inputs
        .iter()
        .enumerate()
        .map(|(i, inp)| {
            let (stem, ext) = if inp.is_dir {
                (inp.name.as_str(), "")
            } else {
                crate::ops::split_name(&inp.name)
            };
            let new = match rule {
                Rule::Replace { with, regex, .. } => match &re {
                    None => inp.name.clone(),
                    Some(re) if *regex => re.replace_all(&inp.name, with.as_str()).into_owned(),
                    Some(re) => re
                        .replace_all(&inp.name, regex::NoExpand(with))
                        .into_owned(),
                },
                Rule::Template { text, start } => {
                    let out = fill(text, stem, ext, inp, start + i as u64);
                    // Losing the extension is almost never wanted.
                    if text.contains("{ext}") {
                        out
                    } else {
                        out + ext
                    }
                }
                Rule::Case(c) => match c {
                    Case::Lower => inp.name.to_lowercase(),
                    Case::Upper => stem.to_uppercase() + ext,
                    Case::Title => title(stem) + ext,
                    Case::Snake => words(stem, "_") + ext,
                    Case::Kebab => words(stem, "-") + ext,
                },
            };
            Row {
                problem: invalid(&new),
                new,
            }
        })
        .collect();
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for r in &rows {
        *seen.entry(r.new.clone()).or_default() += 1;
    }
    let old: std::collections::HashSet<_> = inputs.iter().map(|i| i.name.as_str()).collect();
    for r in rows.iter_mut().filter(|r| r.problem.is_none()) {
        if seen[&r.new] > 1 {
            r.problem = Some("Used twice");
        } else if !old.contains(r.new.as_str()) && taken(&r.new) {
            r.problem = Some("Already exists");
        }
    }
    Ok(rows)
}

pub fn invalid(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("Empty name")
    } else if name == "." || name == ".." {
        Some("Reserved name")
    } else if name.contains(['/', '\0']) {
        Some("Contains a slash")
    } else if name.len() > 255 {
        Some("Too long")
    } else {
        None
    }
}

fn fill(text: &str, stem: &str, ext: &str, inp: &Input, n: u64) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find('}') else { break };
        let key = &rest[1..end];
        match key {
            "name" => out.push_str(stem),
            "ext" => out.push_str(ext),
            "date" => out.push_str(&inp.date),
            "parent" => out.push_str(&inp.parent),
            k if !k.is_empty() && k.bytes().all(|b| b == b'n') => {
                out.push_str(&format!("{n:0w$}", w = k.len()))
            }
            _ => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

fn title(s: &str) -> String {
    let mut start = true;
    s.chars()
        .flat_map(|c| {
            let v: Vec<char> = if start {
                c.to_uppercase().collect()
            } else {
                c.to_lowercase().collect()
            };
            start = !c.is_alphanumeric() && c != '\'';
            v
        })
        .collect()
}

fn words(s: &str, sep: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(sep)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inputs(n: &[&str]) -> Vec<Input> {
        n.iter()
            .map(|n| Input {
                name: n.to_string(),
                is_dir: false,
                date: "2026-12-30".into(),
                parent: "Trip".into(),
            })
            .collect()
    }
    fn new(n: &[&str], r: Rule) -> Vec<String> {
        preview(&inputs(n), &r, |_| false)
            .unwrap()
            .into_iter()
            .map(|r| r.new)
            .collect()
    }
    #[test]
    fn templates() {
        let r = Rule::Template {
            text: "{parent} {date} {nnn}".into(),
            start: 9,
        };
        assert_eq!(
            new(&["a.jpg", "b.tar.gz"], r),
            ["Trip 2026-12-30 009.jpg", "Trip 2026-12-30 010.tar.gz"]
        );
        let r = Rule::Template {
            text: "{name}{ext}.bak {x} {".into(),
            start: 1,
        };
        assert_eq!(new(&["a.jpg"], r), ["a.jpg.bak {x} {"]);
    }
    #[test]
    fn replace() {
        let r = |f: &str, w: &str, regex| Rule::Replace {
            find: f.into(),
            with: w.into(),
            regex,
            case: false,
        };
        assert_eq!(new(&["IMG.1.jpg"], r(".", "$0", false)), ["IMG$01$0jpg"]);
        assert_eq!(
            new(&["IMG_12.jpg"], r(r"img_(\d+)", "photo-$1", true)),
            ["photo-12.jpg"]
        );
        assert!(preview(&inputs(&["a"]), &r("(", "", true), |_| false).is_err());
    }
    #[test]
    fn cases() {
        assert_eq!(
            new(&["my file-Name.TXT"], Rule::Case(Case::Snake)),
            ["my_file_name.TXT"]
        );
        assert_eq!(
            new(&["it's a DOG.txt"], Rule::Case(Case::Title)),
            ["It's A Dog.txt"]
        );
    }
    #[test]
    fn problems() {
        let r = Rule::Template {
            text: "same".into(),
            start: 1,
        };
        assert!(preview(&inputs(&["a", "b"]), &r, |_| false)
            .unwrap()
            .iter()
            .all(|r| r.problem == Some("Used twice")));
        let r = Rule::Template {
            text: "a/b".into(),
            start: 1,
        };
        assert_eq!(
            preview(&inputs(&["a"]), &r, |_| false).unwrap()[0].problem,
            Some("Contains a slash")
        );
        let r = Rule::Template {
            text: "z".into(),
            start: 1,
        };
        assert_eq!(
            preview(&inputs(&["a"]), &r, |_| true).unwrap()[0].problem,
            Some("Already exists")
        );
    }
}
