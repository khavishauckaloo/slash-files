//! The README, the website details, the version and the test list agree with
//! the files.
//!
//! After adding a test, write the list in TESTING.md again with
//! UPDATE_TEST_LIST=1 cargo test the_test_list

use crate::ui::commands::COMMANDS;
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DOCS: [&str; 5] = [
    "README.md",
    "ARCHITECTURE.md",
    "CONTRIBUTING.md",
    "TESTING.md",
    "CHANGELOG.md",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(name: &str) -> String {
    fs::read_to_string(root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The first group of every match.
fn find(pattern: &str, text: &str) -> Vec<String> {
    let r = Regex::new(pattern).expect("a valid pattern");
    r.captures_iter(text).map(|c| c[1].to_string()).collect()
}

/// The anchor GitHub gives a heading.
fn anchor(heading: &str) -> String {
    let heading = heading.trim().to_lowercase();
    let kept = heading
        .chars()
        .filter(|c| c.is_alphanumeric() || "_- ".contains(*c));
    kept.collect::<String>().replace(' ', "-")
}

/// `<Ctrl><Shift>t` the way the README writes it.
fn written(key: &str) -> String {
    let mut out = String::new();
    for name in ["Ctrl", "Alt", "Shift"] {
        if key.contains(&format!("<{name}>")) {
            out += name;
            out.push('+');
        }
    }
    let last = key.rsplit('>').next().unwrap();
    out += match last {
        "comma" => ",",
        "plus" => "+",
        "equal" => "=",
        "minus" => "-",
        "question" => "?",
        "space" => "Space",
        "Return" => "Enter",
        "BackSpace" => "Backspace",
        "KP_Add" => "keypad +",
        "KP_Subtract" => "keypad -",
        k if k.len() == 1 => return out + &k.to_uppercase(),
        k => k,
    };
    out
}

#[test]
fn every_picture_and_file_link_exists() {
    for name in DOCS {
        let text = read(name);
        let mut links = find(r#"(?:src|href)="([^"]+)""#, &text);
        links.extend(find(r"\]\(([^)]+)\)", &text));
        for link in links {
            if link.starts_with("http") || link.starts_with('#') {
                continue;
            }
            let file = link.split('#').next().unwrap_or("");
            assert!(root().join(file).exists(), "{name}: {link}");
        }
    }
}

#[test]
fn every_link_inside_a_page_has_its_heading() {
    for name in DOCS {
        let text: String = read(name).split("```").step_by(2).collect();
        let headings = find(r"(?m)^#+ (.+)$", &text);
        let anchors: HashSet<String> = headings.iter().map(|h| anchor(h)).collect();
        for link in find(r##"(?:\]\(|href=")#([^)"]+)"##, &text) {
            assert!(anchors.contains(&link), "{name}: #{link}");
        }
    }
}

#[test]
fn the_changelog_starts_with_this_version() {
    assert_eq!(find(r"(?m)^## (\S+)", &read("CHANGELOG.md"))[0], VERSION);
}

#[test]
fn the_app_details_name_this_version() {
    let text = read(&format!("data/{}.metainfo.xml", crate::APP_ID));
    assert_eq!(find(r#"<release version="([^"]+)""#, &text)[0], VERSION);
}

#[test]
fn the_website_details_point_at_real_files() {
    let data: serde_json::Value = serde_json::from_str(&read("project-store.json")).unwrap();
    let mut files = vec![data["icon"].as_str().expect("an icon")];
    let shots = data["screenshots"].as_array().expect("screenshots");
    files.extend(shots.iter().filter_map(|s| s.as_str()));
    assert!(files.len() > 1);
    for f in files {
        assert!(root().join(f).is_file(), "{f}");
    }
}

#[test]
fn every_shortcut_in_the_app_is_in_the_readme() {
    let text = read("README.md");
    for c in COMMANDS.iter().filter(|c| !c.keys.is_empty()) {
        let keys: Vec<String> = c.keys.iter().map(|k| format!("`{}`", written(k))).collect();
        let row = format!("| {} | {} |", keys.join(", "), c.label);
        assert!(text.contains(&row), "{row}");
    }
}

// The list in TESTING.md

const START: &str = "<!-- generated: test-inventory -->";
const END: &str = "<!-- end generated -->";

const AREAS: [(&str, &str, &[&str]); 6] = [
    (
        "Files and archives",
        "Copy, move, rename, trash and undo on real files, and every archive format",
        &["ops.rs", "archive.rs", "rename.rs"],
    ),
    (
        "Search, thumbnails and Git",
        "Finding files, duplicates, disk usage, damaged pictures",
        &["search.rs", "thumbs.rs", "git.rs"],
    ),
    (
        "Settings, stars and tags",
        "Old settings files, tag names, what happens to files when a tag changes",
        &["config.rs"],
    ),
    (
        "Drives",
        "Which drives may be erased, and reading disk images",
        &["drives.rs"],
    ),
    (
        "Interface and documentation",
        "Shortcuts, typed paths, checksums, the clipboard, default apps, links, the version and this list",
        &["ui", "tests/project.rs", "defaults.rs", "filemanager1.rs"],
    ),
    (
        "The window",
        "The real app, used with a mouse and a keyboard",
        &["tests/window.rs"],
    ),
];

fn sentence(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.trim().chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn checks_in(path: &Path) -> Vec<String> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(path)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        return files.iter().flat_map(|f| checks_in(f)).collect();
    }
    let text = fs::read_to_string(path).unwrap();
    let names = if path.ends_with("tests/window.rs") {
        let each = Regex::new(r"\{\w+\}").unwrap();
        let names = find(r#"\.check\(\s*(?:&format!\(\s*)?"([^"]+)""#, &text);
        names
            .iter()
            .map(|n| each.replace_all(n, "Each option").into_owned())
            .collect()
    } else {
        find(r"#\[test\]\s+fn (\w+)", &text)
    };
    names.iter().map(|n| sentence(n)).collect()
}

fn test_list() -> String {
    let mut table = String::from("| Area | What it covers | Checks |\n|---|---|---:|\n");
    let mut lists = String::new();
    let mut total = 0;
    for (title, about, files) in AREAS {
        lists += &format!("#### {title}\n\n");
        let mut count = 0;
        for f in files {
            let v = checks_in(&root().join("src").join(f));
            count += v.len();
            lists += &format!("`src/{f}`\n\n");
            v.iter().for_each(|c| lists += &format!("- {c}\n"));
            lists.push('\n');
        }
        table += &format!("| **{title}** | {about} | {count} |\n");
        total += count;
    }
    format!(
        "{START}\n\n{table}| | **Total** | **{total}** |\n\n<details>\n\
         <summary>Every check, by name</summary>\n\n{lists}</details>\n\n{END}"
    )
}

#[test]
fn the_test_list_is_current() {
    let current = read("TESTING.md");
    let (head, rest) = current.split_once(START).expect("the first marker");
    let (_, tail) = rest.split_once(END).expect("the second marker");
    let wanted = format!("{head}{}{tail}", test_list());
    if std::env::var_os("UPDATE_TEST_LIST").is_some() {
        fs::write(root().join("TESTING.md"), &wanted).unwrap();
    } else if current != wanted {
        panic!("Run: UPDATE_TEST_LIST=1 cargo test the_test_list");
    }
}
