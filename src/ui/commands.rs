//! Every command once: the menus, the shortcuts, the palette and the shortcut
//! list are all made from this table.

pub struct Command {
    pub action: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub keys: &'static [&'static str],
    pub group: &'static str,
}

const fn c(
    group: &'static str,
    action: &'static str,
    label: &'static str,
    icon: &'static str,
    keys: &'static [&'static str],
) -> Command {
    Command {
        action,
        label,
        icon,
        keys,
        group,
    }
}

pub const COMMANDS: &[Command] = &[
    c("Go", "back", "Back", "arrow-left", &["<Alt>Left"]),
    c("Go", "forward", "Forward", "arrow-right", &["<Alt>Right"]),
    c(
        "Go",
        "up",
        "Up one folder",
        "arrow-up",
        &["<Alt>Up", "BackSpace"],
    ),
    c("Go", "home", "Go home", "house", &["<Alt>Home"]),
    c("Go", "edit-path", "Type a path", "pencil", &["<Ctrl>l"]),
    c("Go", "connect", "Connect to a server", "server", &[]),
    c(
        "Go",
        "palette",
        "Command palette",
        "command",
        &["<Ctrl>k", "<Ctrl><Shift>p"],
    ),
    c("Go", "find", "Search and filter", "search", &["<Ctrl>f"]),
    c("Go", "refresh", "Refresh", "refresh-cw", &["F5", "<Ctrl>r"]),
    c("Tabs and panes", "new-tab", "New tab", "plus", &["<Ctrl>t"]),
    c(
        "Tabs and panes",
        "close-tab",
        "Close tab",
        "x",
        &["<Ctrl>w"],
    ),
    c(
        "Tabs and panes",
        "reopen-tab",
        "Reopen closed tab",
        "history",
        &["<Ctrl><Shift>t"],
    ),
    c(
        "Tabs and panes",
        "new-window",
        "New window",
        "external-link",
        &["<Ctrl>n"],
    ),
    c(
        "Tabs and panes",
        "split",
        "Split view",
        "columns-2",
        &["F3"],
    ),
    c(
        "Tabs and panes",
        "other-pane",
        "Switch pane",
        "arrow-right",
        &["F6"],
    ),
    c(
        "Tabs and panes",
        "copy-across",
        "Copy to the other pane",
        "copy",
        &["<Shift>F5"],
    ),
    c(
        "Tabs and panes",
        "move-across",
        "Move to the other pane",
        "arrow-up-right",
        &["<Shift>F6"],
    ),
    c(
        "Tabs and panes",
        "compare",
        "Select what the other pane lacks",
        "columns-2",
        &[],
    ),
    c("Files", "open", "Open", "arrow-up-right", &[]),
    c(
        "Files",
        "open-tab",
        "Open in new tab",
        "plus",
        &["<Ctrl>Return"],
    ),
    c("Files", "open-image", "Open disk image", "hard-drive", &[]),
    c("Files", "open-with", "Open with…", "external-link", &[]),
    c("Files", "look", "Quick look", "eye", &["space"]),
    c(
        "Files",
        "new-folder",
        "New folder",
        "folder-plus",
        &["<Ctrl><Shift>n"],
    ),
    c(
        "Files",
        "new-file",
        "New file",
        "file-plus",
        &["<Ctrl><Alt>n"],
    ),
    c("Files", "rename", "Rename", "pencil", &["F2"]),
    c(
        "Files",
        "batch-rename",
        "Rename many",
        "replace",
        &["<Ctrl>F2"],
    ),
    c("Files", "duplicate", "Duplicate", "copy", &["<Ctrl>d"]),
    c("Files", "link", "Make a link", "link", &["<Ctrl>m"]),
    c("Files", "compress", "Compress…", "archive", &[]),
    c("Files", "extract", "Extract here", "package-open", &[]),
    c("Files", "trash", "Move to trash", "trash-2", &["Delete"]),
    c(
        "Files",
        "delete",
        "Delete for good",
        "x",
        &["<Shift>Delete"],
    ),
    c("Files", "restore", "Restore", "undo-2", &[]),
    c("Files", "restore-all", "Restore all", "undo-2", &[]),
    c("Files", "empty-trash", "Empty trash", "trash-2", &[]),
    c("Files", "empty-old", "Empty old items…", "trash-2", &[]),
    c("Files", "new-tag", "New tag…", "tag", &[]),
    c(
        "Files",
        "edit-tags",
        "Edit tags…",
        "tag",
        &["<Ctrl><Shift>g"],
    ),
    c("Files", "star", "Star or unstar", "star", &["<Ctrl>b"]),
    c(
        "Files",
        "bookmark",
        "Add to sidebar",
        "bookmark-plus",
        &["<Ctrl><Shift>d"],
    ),
    c(
        "Files",
        "properties",
        "Properties",
        "info",
        &["<Alt>Return", "<Ctrl>i"],
    ),
    c("Edit", "undo", "Undo", "undo-2", &["<Ctrl>z"]),
    c("Edit", "redo", "Redo", "redo-2", &["<Ctrl><Shift>z"]),
    c("Edit", "cut", "Cut", "scissors", &["<Ctrl>x"]),
    c("Edit", "copy", "Copy", "copy", &["<Ctrl>c"]),
    c("Edit", "paste", "Paste", "clipboard-paste", &["<Ctrl>v"]),
    c("Files", "copy-to", "Copy to…", "copy", &[]),
    c("Files", "move-to", "Move to…", "folder-open", &[]),
    c("Edit", "select-panel", "Select by filter…", "filter", &[]),
    c(
        "Edit",
        "copy-path",
        "Copy path",
        "terminal",
        &["<Ctrl><Shift>c"],
    ),
    c(
        "Edit",
        "select-all",
        "Select all",
        "copy-check",
        &["<Ctrl>a"],
    ),
    c(
        "Edit",
        "select-none",
        "Select nothing",
        "x",
        &["<Ctrl><Shift>a"],
    ),
    c(
        "Edit",
        "select-invert",
        "Invert selection",
        "copy-check",
        &["<Ctrl><Shift>i"],
    ),
    c(
        "Edit",
        "select-pattern",
        "Select by pattern",
        "filter",
        &["<Ctrl>s"],
    ),
    c("View", "sort-panel", "Sort by…", "arrow-down-up", &[]),
    c("View", "reset-search", "Reset search", "refresh-cw", &[]),
    c("View", "reset-sort", "Reset sorting", "refresh-cw", &[]),
    c(
        "View",
        "reset-sort-all",
        "Reset sorting everywhere…",
        "refresh-cw",
        &[],
    ),
    c("View", "reset-view", "Reset view", "refresh-cw", &[]),
    c(
        "View",
        "reset-view-all",
        "Reset view everywhere…",
        "refresh-cw",
        &[],
    ),
    c(
        "View",
        "reset-sidebar",
        "Show hidden sidebar places",
        "refresh-cw",
        &[],
    ),
    c(
        "View",
        "reset-settings",
        "Reset all settings…",
        "refresh-cw",
        &[],
    ),
    c("View", "view-grid", "Grid", "layout-grid", &["<Ctrl>1"]),
    c("View", "view-list", "List", "list", &["<Ctrl>2"]),
    c("View", "view-compact", "Compact", "rows-3", &["<Ctrl>3"]),
    c(
        "View",
        "zoom-in",
        "Bigger icons",
        "plus",
        &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"],
    ),
    c(
        "View",
        "zoom-out",
        "Smaller icons",
        "minus",
        &["<Ctrl>minus", "<Ctrl>KP_Subtract"],
    ),
    c(
        "View",
        "zoom-reset",
        "Reset icon size",
        "search",
        &["<Ctrl>0"],
    ),
    c("View", "hidden", "Show hidden files", "eye", &["<Ctrl>h"]),
    c(
        "View",
        "folders-first",
        "Folders before files",
        "folder",
        &[],
    ),
    c("View", "sidebar", "Sidebar", "panel-left", &["F9"]),
    c("View", "preview", "Preview panel", "panel-right", &["F7"]),
    c("View", "terminal", "Terminal panel", "terminal", &["F4"]),
    c("View", "fullscreen", "Full screen", "monitor", &["F11"]),
    c("Tools", "usage", "Disk usage", "chart-pie", &[]),
    c("Tools", "drive-info", "Drive details", "hard-drive", &[]),
    c("Tools", "duplicates", "Find duplicates", "copy-check", &[]),
    c(
        "Tools",
        "open-terminal",
        "Open in terminal app",
        "square-terminal",
        &[],
    ),
    c(
        "Tools",
        "open-admin",
        "Open as administrator",
        "shield",
        &[],
    ),
    c(
        "App",
        "preferences",
        "Preferences",
        "settings",
        &["<Ctrl>comma"],
    ),
    c(
        "App",
        "shortcuts",
        "Keyboard shortcuts",
        "keyboard",
        &["<Ctrl>question", "F1"],
    ),
    c("App", "about", "About Slash Files", "info", &[]),
];

/// Keys that must reach a text field first, so the window handles them itself.
pub const PLAIN_KEYS: &[&str] = &[
    "BackSpace",
    "Delete",
    "<Shift>Delete",
    "space",
    "<Ctrl>a",
    "<Ctrl>c",
    "<Ctrl>x",
    "<Ctrl>v",
    "<Ctrl>z",
    "<Ctrl><Shift>z",
    "<Ctrl>Return",
];

/// Commands that are either on or off. Menus and the palette show which.
pub const TOGGLES: &[&str] = &[
    "hidden",
    "folders-first",
    "sidebar",
    "preview",
    "terminal",
    "split",
    "fullscreen",
];

pub fn get(action: &str) -> &'static Command {
    COMMANDS
        .iter()
        .find(|c| c.action == action)
        .expect("unknown command")
}

/// A tooltip with the shortcut, so the keys can be learned from the buttons.
pub fn tip(action: &str, label: &str) -> String {
    let key = get(action).keys.first();
    match key.and_then(|k| gtk::accelerator_parse(*k)) {
        Some((k, m)) => format!("{label}  ({})", gtk::accelerator_get_label(k, m)),
        None => label.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_shortcut_is_used_twice_and_every_icon_exists() {
        let mut seen = std::collections::HashSet::new();
        for c in COMMANDS {
            assert!(
                crate::icons_data::ICONS.iter().any(|(n, _)| *n == c.icon),
                "{}",
                c.icon
            );
            for k in c.keys {
                assert!(seen.insert(*k), "{k} twice");
            }
        }
    }
}
