//! Messages: the one inside the window, and the desktop's own for file work.

use super::icons;
use crate::{config, APP_ID};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Something was done.
    Good,
    /// Nothing was changed, and that is fine.
    Info,
    /// Something could not be done.
    Bad,
}

/// The bar at the bottom of the window, with a mark that shows how it went.
pub fn banner(tone: Tone, text: &str) -> adw::Toast {
    let (icon, class) = match tone {
        Tone::Good => ("circle-check", "good"),
        Tone::Info => ("info", "info"),
        Tone::Bad => ("circle-alert", "bad"),
    };
    let mark = icons::image(icon);
    mark.add_css_class("mark");
    let label = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        // Without this a short message is squeezed onto two lines.
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .lines(3)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(58)
        .tooltip_text(text)
        .build();
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.add_css_class("message");
    line.add_css_class(class);
    line.append(&mark);
    line.append(&label);
    let t = adw::Toast::builder()
        .title(glib::markup_escape_text(text))
        .timeout(if tone == Tone::Bad { 8 } else { 4 })
        .build();
    t.set_custom_title(Some(&line));
    t
}

thread_local! {
    static SENT: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// What would have reached the desktop.
    pub static LOG: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tells the desktop, which shows it with the app's name and icon whether or not
/// the window is in front. `undo` adds a button that takes the work back.
pub fn desktop(app: &adw::Application, tone: Tone, heading: &str, body: &str, undo: Option<u64>) {
    if !config::get(|s| s.notify) {
        return;
    }
    #[cfg(test)]
    LOG.with_borrow_mut(|l| l.push((heading.into(), body.into())));
    let n = gio::Notification::new(heading);
    if !body.is_empty() {
        n.set_body(Some(body));
    }
    n.set_icon(&gio::ThemedIcon::new(APP_ID));
    if tone == Tone::Bad {
        n.set_priority(gio::NotificationPriority::High);
    }
    n.set_default_action("app.raise");
    if let Some(stamp) = undo {
        n.add_button_with_target_value("Undo", "app.undo-notified", Some(&stamp.to_variant()));
    }
    let id = SENT.get() + 1;
    SENT.set(id);
    app.send_notification(Some(&format!("task-{}-{id}", std::process::id())), &n);
}

/// What the buttons on a notification do.
pub fn install(app: &adw::Application) {
    let raise = gio::SimpleAction::new("raise", None);
    raise.connect_activate(|_, _| {
        if let Some(w) = super::window::Window::current() {
            w.win.present();
        }
    });
    app.add_action(&raise);
    let undo = gio::SimpleAction::new("undo-notified", Some(glib::VariantTy::UINT64));
    undo.connect_activate(|_, v| {
        if let (Some(w), Some(stamp)) = (
            super::window::Window::current(),
            v.and_then(glib::Variant::get::<u64>),
        ) {
            w.win.present();
            w.undo_from_notification(stamp);
        }
    });
    app.add_action(&undo);
}
