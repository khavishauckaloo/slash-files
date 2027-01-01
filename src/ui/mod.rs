pub mod clipboard;
pub mod commands;
pub mod dialogs;
pub mod drives;
pub mod filters;
pub mod icons;
pub mod item;
pub mod notify;
pub mod palette;
pub mod pane;
pub mod pathbar;
pub mod prefs;
pub mod preview;
pub mod props;
pub mod sidebar;
pub mod tags;
pub mod terminal;
pub mod tools;
pub mod window;
pub mod wrap;

use gtk::{gdk, glib, prelude::*};

pub fn logo() -> gdk::Texture {
    let b = glib::Bytes::from_static(include_bytes!("../../data/icon-256.png"));
    gdk::Texture::from_bytes(&b).expect("the built-in icon is a valid picture")
}

/// One fixed look, whatever the desktop theme is.
pub fn install_style() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let mut css = include_str!("style.css").to_string();
    // Newer versions of libadwaita take their colours from here, not from the names above.
    if gtk::minor_version() >= 16 {
        css.push_str(":root{\
--accent-bg-color:#c45cff;--accent-color:#c45cff;--accent-fg-color:#111;\
--window-bg-color:#131313;--window-fg-color:#eee;--view-bg-color:#181818;--view-fg-color:#eee;\
--headerbar-bg-color:#131313;--headerbar-fg-color:#eee;--popover-bg-color:#1c1c1c;--popover-fg-color:#eee;\
--dialog-bg-color:#181818;--dialog-fg-color:#eee;--card-bg-color:#1e1e1e;--card-fg-color:#eee;\
--sidebar-bg-color:#101010;--destructive-bg-color:#a8503f;--destructive-color:#eda294;}");
    }
    let p = gtk::CssProvider::new();
    p.load_from_string(&css);
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &p, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
}

pub fn install_keys(app: &adw::Application) {
    for c in commands::COMMANDS {
        let k: Vec<&str> = c
            .keys
            .iter()
            .copied()
            .filter(|k| !commands::PLAIN_KEYS.contains(k))
            .collect();
        app.set_accels_for_action(&format!("win.{}", c.action), &k);
    }
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
}
