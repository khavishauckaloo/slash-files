//! Xorez Files, a file manager for the Linux desktop.

mod archive;
mod config;
mod defaults;
mod drives;
mod filemanager1;
mod filter;
mod git;
mod icons_data;
mod kinds;
mod migrate;
mod ops;
mod order;
mod rename;
mod search;
#[cfg(test)]
mod tests;
mod thumbs;
mod ui;

use gtk::{gio, glib, prelude::*};

pub const APP_ID: &str = "io.github.khavishauckaloo.XorezFiles";

const HELP: &str = "\
Usage: xorez-files [OPTION] [FOLDER or FILE]...

Opens each folder in a tab. A file is shown selected in its folder, and an
archive or ISO image given there is opened.

  -n, --new-window   open another window
  -s, --select       show the items in their folder instead of opening them
  -v, --version      print the version
  -h, --help         print this text";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for a in args.iter().take_while(|a| *a != "--") {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return glib::ExitCode::SUCCESS;
            }
            "-v" | "--version" => {
                let test = if cfg!(feature = "loop-devices") {
                    " (test build)"
                } else {
                    ""
                };
                println!("xorez-files {}{test}", env!("CARGO_PKG_VERSION"));
                return glib::ExitCode::SUCCESS;
            }
            "-n" | "--new-window" | "-s" | "--select" | "--gapplication-service" => {}
            a if a.starts_with('-') && a.len() > 1 => {
                eprintln!("xorez-files: unknown option {a}\n\n{HELP}");
                return glib::ExitCode::from(2);
            }
            _ => {}
        }
    }
    migrate::run(&glib::user_config_dir(), &glib::user_data_dir());
    glib::set_application_name("Xorez Files");
    glib::set_prgname(Some(APP_ID));
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        ui::install_style();
        ui::install_keys(app);
        ui::notify::install(app);
        let q = gio::SimpleAction::new("quit", None);
        let a = app.downgrade();
        q.connect_activate(move |_, _| {
            if let Some(a) = a.upgrade() {
                a.windows().iter().for_each(|w| w.close());
            }
        });
        app.add_action(&q);
        filemanager1::install(app, show_for_others);
    });
    app.connect_command_line(|app, line| {
        let args: Vec<_> = line.arguments().into_iter().skip(1).collect();
        let flag = |s: &str, l: &str| {
            args.iter()
                .take_while(|a| *a != "--")
                .any(|a| a == s || a == l)
        };
        let (new, select) = (flag("-n", "--new-window"), flag("-s", "--select"));
        let mut plain = false;
        let files: Vec<gio::File> = args
            .iter()
            .filter(|a| {
                if !plain && *a == "--" {
                    plain = true;
                    return false;
                }
                plain || !a.to_string_lossy().starts_with('-')
            })
            .map(|a| line.create_file_for_arg(a))
            .collect();
        open(app, files, new, select);
        glib::ExitCode::SUCCESS
    });
    app.run()
}

/// "Show in folder" and its relatives, asked for by another app.
pub fn show_for_others(
    app: &adw::Application,
    what: filemanager1::Show,
    files: Vec<gio::File>,
    startup: &str,
) {
    use filemanager1::Show;
    open(app, files, false, what != Show::Folders);
    if let Some(w) = ui::window::Window::current() {
        if !startup.is_empty() {
            w.win.set_startup_id(startup);
            w.win.present();
        }
        if what == Show::Properties {
            properties_when_selected(w);
        }
    }
}

/// The folder is read in the background, so wait for the selection to be there.
fn properties_when_selected(w: std::rc::Rc<ui::window::Window>) {
    let mut tries = 0;
    glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        tries += 1;
        if w.pane().selected().is_empty() && tries < 100 {
            return glib::ControlFlow::Continue;
        }
        w.run("properties");
        glib::ControlFlow::Break
    });
}

fn open(app: &adw::Application, files: Vec<gio::File>, new: bool, select: bool) {
    let mut folders = vec![];
    let mut show = vec![];
    for f in files {
        let dir = !f.is_native()
            || f.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
                == gio::FileType::Directory;
        if dir && !select {
            folders.push(f);
        } else if ops::exists(&f) {
            show.push(f);
        } else {
            eprintln!(
                "xorez-files: {} does not exist",
                f.path()
                    .map_or(f.uri().to_string(), |p| p.display().to_string())
            );
        }
    }
    let current = ui::window::Window::current();
    let win = match current.filter(|_| !new) {
        Some(w) => {
            if folders.is_empty() && show.is_empty() {
                // Started again from the launcher: people expect a window.
                ui::window::Window::open(app, vec![gio::File::for_path(glib::home_dir())]);
                return;
            }
            folders.into_iter().for_each(|f| w.new_tab(f, true));
            w
        }
        None => {
            if folders.is_empty() {
                if let Some(p) = show.first().and_then(|f| f.parent()) {
                    folders.push(p);
                } else if config::get(|s| s.restore_tabs) {
                    folders = config::get(|s| {
                        s.tabs
                            .iter()
                            .map(|u| gio::File::for_uri(u))
                            .filter(|f| !f.is_native() || ops::exists(f))
                            .collect()
                    });
                }
                if folders.is_empty() {
                    folders.push(gio::File::for_path(glib::home_dir()));
                }
            }
            ui::window::Window::open(app, folders)
        }
    };
    // One tab for each folder, with all of its files selected.
    let mut groups: Vec<(gio::File, Vec<gio::File>)> = vec![];
    for f in show {
        let Some(d) = f.parent() else { continue };
        match groups.iter_mut().find(|(g, _)| g.equal(&d)) {
            Some((_, files)) => files.push(f),
            None => groups.push((d, vec![f])),
        }
    }
    let asked: Vec<gio::File> = groups.iter().flat_map(|(_, f)| f.clone()).collect();
    for (d, files) in groups {
        if !win.pane().location().equal(&d) {
            win.new_tab(d, true);
        }
        win.reveal_all(&files);
    }
    win.win.present();
    // Opened from a browser or another app, rather than shown.
    if !select {
        win.open_handed(&asked);
    }
}
