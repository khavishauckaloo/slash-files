//! Keeps settings, tags and the default choice from before the app was renamed.

use std::fs;
use std::path::Path;

const OLD_ID: &str = "io.github.khavishauckaloo.SlashFiles";

pub fn run(config: &Path, data: &Path) {
    adopt(&config.join("slash-files"), &config.join("xorez-files"));
    adopt(&data.join("slash-files"), &data.join("xorez-files"));
    for list in [
        config.join("mimeapps.list"),
        data.join("applications/mimeapps.list"),
    ] {
        reword(&list, OLD_ID, crate::APP_ID);
    }
    // The old "Show in folder" file points at a program that is gone.
    let service = data.join("dbus-1/services/org.freedesktop.FileManager1.service");
    if fs::read_to_string(&service).is_ok_and(|text| text.contains(OLD_ID)) {
        let _ = fs::remove_file(service);
    }
}

/// Move what is in `old` to `new`. Nothing that already exists is overwritten.
fn adopt(old: &Path, new: &Path) {
    let Ok(entries) = fs::read_dir(old) else {
        return;
    };
    let _ = fs::create_dir_all(new);
    for entry in entries.flatten() {
        let to = new.join(entry.file_name());
        if !to.exists() {
            let _ = fs::rename(entry.path(), to);
        }
    }
    let _ = fs::remove_dir(old);
}

/// Change one name for another inside a file, if the file has it.
fn reword(file: &Path, old: &str, new: &str) {
    match fs::read_to_string(file) {
        Ok(text) if text.contains(old) => {
            let _ = fs::write(file, text.replace(old, new));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_under_the_old_name_is_carried_over() {
        let home = tempfile::tempdir().unwrap();
        let (config, data) = (home.path().join("config"), home.path().join("data"));
        fs::create_dir_all(config.join("slash-files")).unwrap();
        fs::write(config.join("slash-files/settings.json"), "{}").unwrap();
        fs::write(
            config.join("mimeapps.list"),
            format!("inode/directory={OLD_ID}.desktop\n"),
        )
        .unwrap();
        let service = data.join("dbus-1/services/org.freedesktop.FileManager1.service");
        fs::create_dir_all(service.parent().unwrap()).unwrap();
        fs::write(&service, OLD_ID).unwrap();
        run(&config, &data);
        run(&config, &data);
        assert!(config.join("xorez-files/settings.json").exists());
        assert!(!config.join("slash-files").exists() && !service.exists());
        let list = fs::read_to_string(config.join("mimeapps.list")).unwrap();
        assert!(list.contains(crate::APP_ID));
    }
}
