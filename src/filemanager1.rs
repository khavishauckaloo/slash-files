//! `org.freedesktop.FileManager1`, which browsers and other apps call for
//! "Show in folder". It is only taken over while Xorez Files is the default.

use std::cell::RefCell;

use gtk::{gio, glib, prelude::*};

pub const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
/// Marks the activation file as ours, so that nobody else's is replaced or removed.
const MARK: &str = "# Written by Xorez Files";

const XML: &str = r#"<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowFolders">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
    <method name="ShowItems">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
    <method name="ShowItemProperties">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
  </interface>
</node>"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Folders,
    Items,
    Properties,
}

thread_local! {
    static OWNED: RefCell<Option<gio::OwnerId>> = const { RefCell::new(None) };
    static WATCH: RefCell<Option<gio::AppInfoMonitor>> = const { RefCell::new(None) };
}

/// Answers the three calls. `show` does the opening.
pub fn install(
    app: &adw::Application,
    show: impl Fn(&adw::Application, Show, Vec<gio::File>, &str) + 'static,
) {
    let Some(bus) = app.dbus_connection() else {
        return;
    };
    let Some(iface) = gio::DBusNodeInfo::for_xml(XML)
        .ok()
        .and_then(|n| n.lookup_interface(NAME))
    else {
        return;
    };
    let weak = app.downgrade();
    let ok = bus
        .register_object(PATH, &iface)
        .method_call(move |_, _, _, _, method, args, reply| {
            let what = match method {
                "ShowFolders" => Show::Folders,
                "ShowItems" => Show::Items,
                _ => Show::Properties,
            };
            let uris: Vec<String> = args.child_value(0).get().unwrap_or_default();
            let files: Vec<gio::File> = uris.iter().map(|u| gio::File::for_uri(u)).collect();
            // Lets the window come to the front on Wayland.
            let startup: String = args.child_value(1).get().unwrap_or_default();
            if let Some(app) = weak.upgrade() {
                if !files.is_empty() {
                    show(&app, what, files, &startup);
                }
            }
            reply.return_value(None);
        })
        .build();
    if ok.is_err() {
        return;
    }
    // The default can be changed in the system's settings while this runs.
    let monitor = gio::AppInfoMonitor::get();
    let weak = app.downgrade();
    monitor.connect_changed(move |_| {
        if let Some(app) = weak.upgrade() {
            sync(&app);
        }
    });
    WATCH.replace(Some(monitor));
    sync(app);
}

pub fn is_default() -> bool {
    gio::AppInfo::default_for_type("inode/directory", false)
        .and_then(|a| a.id())
        .is_some_and(|i| i.starts_with(crate::APP_ID))
}

/// Takes the name, or gives it up, to match whether Xorez Files is the default.
pub fn sync(app: &adw::Application) {
    let Some(bus) = app.dbus_connection() else {
        return;
    };
    let wanted = is_default();
    if wanted {
        OWNED.with_borrow_mut(|o| {
            o.get_or_insert_with(|| {
                gio::bus_own_name_on_connection(
                    &bus,
                    NAME,
                    gio::BusNameOwnerFlags::REPLACE,
                    |_, _| {},
                    |_, _| {},
                )
            });
        });
    } else if let Some(id) = OWNED.take() {
        gio::bus_unown_name(id);
    }
    let file = glib::user_data_dir().join("dbus-1/services/org.freedesktop.FileManager1.service");
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    if write_activation(&file, wanted.then_some(program.as_path())) {
        // So that the bus notices without a log out.
        bus.call(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ReloadConfig",
            None,
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |_| {},
        );
    }
}

/// The file that lets "Show in folder" start the app when it is closed. If the
/// app has been removed, or is no longer the default, the call goes back to the
/// Files app.
pub fn activation(program: &str) -> String {
    format!(
        "{MARK}\n[D-BUS Service]\nName={NAME}\n\
         Exec=/bin/sh -c 'test -x \"$0\" && xdg-mime query default inode/directory | \
         grep -q \"^{id}\" && exec \"$0\" --gapplication-service; \
         exec nautilus --gapplication-service' \"{program}\"\n",
        id = crate::APP_ID
    )
}

/// Writes or removes that file. True if anything changed.
fn write_activation(file: &std::path::Path, program: Option<&std::path::Path>) -> bool {
    let now = std::fs::read_to_string(file).ok();
    if now.as_ref().is_some_and(|t| !t.starts_with(MARK)) {
        return false;
    }
    match program
        .and_then(|p| p.to_str())
        .filter(|p| !p.contains(['"', '\\', '$', '`', '\n']))
    {
        Some(p) => {
            let text = activation(p);
            now.as_deref() != Some(text.as_str())
                && file
                    .parent()
                    .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
                && std::fs::write(file, text).is_ok()
        }
        None => now.is_some() && std::fs::remove_file(file).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_activation_file_is_ours_to_write_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("services/fm.service");
        let program = std::path::Path::new("/usr/bin/xorez files");
        assert!(!write_activation(&file, None));
        assert!(write_activation(&file, Some(program)));
        assert!(!write_activation(&file, Some(program)));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Name=org.freedesktop.FileManager1\n"));
        assert!(text.ends_with("\"/usr/bin/xorez files\"\n"));
        assert!(write_activation(&file, None));
        assert!(!file.exists());

        std::fs::write(&file, "[D-BUS Service]\nsomeone else's\n").unwrap();
        assert!(!write_activation(&file, Some(program)));
        assert!(!write_activation(&file, None));
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("someone else's"));
    }
}
