//! What "Make default" in Preferences covers: folders, and the files this app
//! can open itself. The desktop file lists the same types.

use gtk::gio::{self, prelude::*};

pub const TYPES: &[&str] = &[
    "inode/directory",
    "application/zip",
    "application/x-7z-compressed",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/x-xz-compressed-tar",
    "application/x-bzip-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-zstd-compressed-tar",
    "application/vnd.rar",
    "application/gzip",
    "application/x-xz",
    "application/x-bzip",
    "application/x-bzip2",
    "application/zstd",
    "application/x-cd-image",
    "application/x-iso9660-image",
    "application/vnd.efi.iso",
];

fn default_of(kind: &str) -> Option<String> {
    gio::AppInfo::default_for_type(kind, false)
        .and_then(|a| a.id())
        .map(|i| i.to_string())
}

fn ours(id: &str) -> bool {
    id.starts_with(crate::APP_ID)
}

pub fn is_default() -> bool {
    TYPES
        .iter()
        .all(|t| default_of(t).is_some_and(|i| ours(&i)))
}

pub fn make_default(app: &gio::AppInfo) -> Result<(), gtk::glib::Error> {
    TYPES
        .iter()
        .try_for_each(|t| app.set_as_default_for_type(t))
}

/// Should this archive be unpacked here? Yes, unless an archive program has
/// been chosen for it. A file manager as the choice means nobody has.
pub fn unpacked_here(name: &str) -> bool {
    let (kind, _) = gio::content_type_guess(Some(name), None::<&[u8]>);
    TYPES[1..].contains(&kind.as_str())
        && default_of(&kind).is_none_or(|i| ours(&i) || i == "org.gnome.Nautilus.desktop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_file_lists_every_type() {
        let desktop = include_str!("../data/io.github.khavishauckaloo.SlashFiles.desktop");
        let listed = desktop
            .lines()
            .find_map(|l| l.strip_prefix("MimeType="))
            .unwrap();
        let listed: Vec<&str> = listed.split_terminator(';').collect();
        assert_eq!(listed, TYPES);
    }

    #[test]
    fn packages_keep_their_own_apps() {
        for name in ["app.deb", "app.rpm", "lib.jar", "app.apk", "photo.png"] {
            assert!(!unpacked_here(name), "{name}");
        }
    }
}
