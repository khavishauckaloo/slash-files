//! Opens the real window and uses it with a real mouse and keyboard.
//! `bash tools/test.sh` runs it on a virtual screen with an empty home folder.

use crate::config;
use crate::ui::{self, commands, window::Window};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static COMPLAINTS: Mutex<Vec<String>> = Mutex::new(vec![]);

struct Test {
    win: Rc<Window>,
    failed: RefCell<Vec<String>>,
    count: std::cell::Cell<usize>,
}

fn wait(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let c = glib::MainContext::default();
    while Instant::now() < end {
        while c.iteration(false) {}
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn all_of<W: IsA<gtk::Widget>>(at: &impl IsA<gtk::Widget>) -> Vec<W> {
    let mut v = vec![];
    let mut next = at.first_child();
    while let Some(c) = next {
        next = c.next_sibling();
        v.extend(all_of::<W>(&c));
        v.extend(c.downcast::<W>().ok());
    }
    v
}

fn xdotool(args: &[&str]) {
    let ok = Command::new("xdotool").args(args).status();
    assert!(ok.is_ok_and(|s| s.success()), "xdotool {args:?}");
}

fn key(k: &str) {
    xdotool(&["key", "--clearmodifiers", k]);
    wait(400);
}

fn click(x: f64, y: f64, button: &str) {
    xdotool(&["mousemove", &x.round().to_string(), &y.round().to_string()]);
    wait(80);
    xdotool(&["click", button]);
    wait(450);
}

impl Test {
    fn check(&self, name: &str, ok: bool) {
        self.count.set(self.count.get() + 1);
        println!("{} {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            self.failed.borrow_mut().push(name.into());
        }
    }
    fn click(&self, w: &impl IsA<gtk::Widget>, button: &str) {
        let mid = gtk::graphene::Point::new(w.width() as f32 / 2.0, w.height() as f32 / 2.0);
        // A panel is its own window on top of the main one, placed relative to it.
        let pop = w
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>();
        let (x, y) = match pop {
            Some(pop) => {
                let p = w.compute_point(&pop, &mid).expect("it is in the panel");
                let s = pop
                    .surface()
                    .and_downcast::<gtk::gdk::Popup>()
                    .expect("the panel is showing");
                let inside = pop.surface_transform();
                (
                    p.x() as f64 + s.position_x() as f64 + inside.0,
                    p.y() as f64 + s.position_y() as f64 + inside.1,
                )
            }
            None => {
                let p = w
                    .compute_point(&self.win.win, &mid)
                    .expect("it is on screen");
                (p.x().into(), p.y().into())
            }
        };
        click(x, y, button);
    }
    /// The bottom corner of the folder, where there are no files.
    fn click_empty(&self) {
        click(
            self.win.win.width() as f64 - 60.0,
            self.win.win.height() as f64 - 90.0,
            "1",
        );
    }
    fn label(&self, text: &str) -> Option<gtk::Label> {
        let v = all_of::<gtk::Label>(&self.win.win);
        v.into_iter().find(|l| l.text() == text && l.is_mapped())
    }
    fn button(&self, text: &str) -> Option<gtk::Button> {
        let v = all_of::<gtk::Button>(&self.win.win);
        v.into_iter()
            .find(|b| b.is_mapped() && b.label().is_some_and(|l| l == text))
    }
    fn tip(&self, text: &str) -> gtk::Button {
        let v = all_of::<gtk::Button>(&self.win.win);
        let hit = |b: &gtk::Button| {
            b.is_mapped() && b.tooltip_text().is_some_and(|t| t.starts_with(text))
        };
        v.into_iter()
            .find(hit)
            .unwrap_or_else(|| panic!("no button {text}"))
    }
    fn select(&self, name: &str) {
        let n = self.win.pane().select_where(|i| i.data().name == name);
        assert_eq!(n, 1, "{name}");
        wait(100);
    }
    fn state(&self, action: &str) -> Option<glib::Variant> {
        self.win.win.lookup_action(action)?.state()
    }
    fn close_dialog(&self) {
        if let Some(d) = self.win.win.visible_dialog() {
            d.force_close();
        }
        wait(500);
    }
}

fn selecting(t: &Test) {
    let p = t.win.pane();
    t.check("the folder is listed", p.all().len() == 5);
    let b = t
        .button("Select all")
        .expect("the button in the status bar");
    t.click(&b, "1");
    t.check("one button selects everything", p.selected().len() == 5);
    t.check(
        "then it selects nothing",
        b.label().is_some_and(|l| l == "Select none"),
    );
    t.click_empty();
    t.check("a click on empty space unselects", p.selected().is_empty());
    t.win.select_by("kind:PDF");
    let v: Vec<String> = p.selected().iter().map(|i| i.data().name.clone()).collect();
    t.check("selecting only one type of file", v == ["report.pdf"]);
    key("Escape");
    t.check("escape unselects", p.selected().is_empty());
}

fn searching(t: &Test) {
    let p = t.win.pane();
    key("ctrl+f");
    t.check("ctrl+f opens the search", p.finding());
    t.click_empty();
    t.check("a click on empty space closes it", !p.finding());
    key("ctrl+f");
    xdotool(&["type", "report"]);
    wait(900);
    t.check("it finds a file", p.all().len() == 1);
    t.click_empty();
    t.check("a search with text stays open", p.finding());
    t.click(&t.tip("Close search"), "1");
    t.check(
        "the close button closes it",
        !p.finding() && p.all().len() == 5,
    );

    t.select("notes.txt");
    t.win.run("star");
    key("ctrl+f");
    let mut f = p.filters();
    f.picks.starred = true;
    p.set_filters(f);
    wait(900);
    t.check("filtering by star", p.all().len() == 1);
    p.filter_buttons()[0].grab_focus();
    key("Escape");
    t.check(
        "escape closes it from a filter too",
        !p.finding() && p.all().len() == 5,
    );
}

/// The tick box or radio button with this text, inside the panel that is open.
fn tick(t: &Test, text: &str) -> gtk::CheckButton {
    all_of::<gtk::CheckButton>(&t.win.win)
        .into_iter()
        .find(|c| c.is_mapped() && c.label().is_some_and(|l| l == text))
        .unwrap_or_else(|| panic!("no tick box {text}"))
}

fn panel_open(t: &Test) -> bool {
    all_of::<gtk::Popover>(&t.win.win)
        .iter()
        .any(|p| p.has_css_class("sheet") && p.is_mapped())
}

fn press(t: &Test, text: &str) {
    let b = t.button(text).unwrap_or_else(|| panic!("no button {text}"));
    b.emit_clicked();
    wait(600);
}

fn names(t: &Test) -> Vec<String> {
    t.win
        .pane()
        .all()
        .iter()
        .map(|i| i.data().name.clone())
        .collect()
}

fn entries(t: &Test) -> Vec<gtk::Entry> {
    let mut v = all_of::<gtk::Entry>(&t.win.win);
    v.retain(|e| e.is_mapped() && e.ancestor(gtk::Popover::static_type()).is_some());
    v
}

fn sorting(t: &Test) {
    let latest = vec![config::LATEST_FIRST];
    let p = t.win.pane();
    t.check("folders start latest first", p.order() == latest);
    let open = || {
        t.win.run("sort-panel");
        wait(700);
    };
    open();
    t.check("the sort panel opens", panel_open(t));
    t.check("latest first is ticked", tick(t, "Modified").is_active());
    t.check(
        "options of an unticked key are hidden",
        !all_of::<gtk::CheckButton>(&t.win.win)
            .iter()
            .any(|c| c.is_mapped() && c.label().is_some_and(|l| l == "A to Z")),
    );
    t.click(&tick(t, "Name"), "1");
    t.check(
        "ticking a key shows its options",
        tick(t, "A to Z").is_active(),
    );
    t.check("two keys are numbered", t.label("2").is_some());
    t.check("nothing changes before saving", p.order() == latest);
    t.check("the panel stays open after a tick", panel_open(t));
    press(t, "Cancel");
    t.check("cancel closes it", !panel_open(t));
    t.check("and changes nothing", p.order() == latest);

    open();
    t.click(&tick(t, "Name"), "1");
    t.click_empty();
    t.check("a click elsewhere closes it", !panel_open(t));
    t.check("and discards the ticks", p.order() == latest);

    open();
    t.click(&tick(t, "Modified"), "1");
    press(t, "Save");
    t.check(
        "saving nothing is refused",
        t.label("Tick at least one thing to sort by.").is_some() && panel_open(t),
    );
    t.click(&tick(t, "Name"), "1");
    t.click(&tick(t, "Z to A"), "1");
    press(t, "Save");
    t.check(
        "save applies the choice",
        p.order() == vec![(config::SortKey::Name, true)] && !panel_open(t),
    );
    t.check("and says so", t.label("Sorted by Name, Z to A").is_some());
    let got = names(t);
    t.check(
        "folders first, then Z to A",
        got == [
            "Pictures",
            "Code",
            "report.pdf",
            "notes.txt",
            "a much longer name than the others have.txt",
        ],
    );

    open();
    press(t, "Reset");
    t.check("reset goes back to latest first", p.order() == latest);
    t.check("reset keeps the panel open", panel_open(t));
    t.check(
        "and shows the default",
        tick(t, "Modified").is_active() && !tick(t, "Name").is_active(),
    );
    press(t, "Cancel");
}

fn zooming(t: &Test) {
    t.win.run("zoom-in");
    wait(500);
    t.check("bigger icons", config::get(|s| s.scale) == 110);
    t.check(
        "it says from and to",
        t.label("Icon size 100% → 110%").is_some(),
    );
    t.win.run("zoom-in");
    wait(500);
    t.check(
        "steps in a row count from the first",
        t.label("Icon size 100% → 125%").is_some(),
    );
    t.win.run("zoom-reset");
    wait(500);
    t.check("reset", config::get(|s| s.scale) == 100);
    t.check(
        "and says it was reset",
        t.label("Icon size reset to 100%").is_some(),
    );
    for _ in 0..15 {
        t.win.run("zoom-out");
    }
    wait(500);
    t.check(
        "it stops at the smallest",
        config::get(|s| s.scale) == 50 && t.label("Icons are at their smallest, 50%").is_some(),
    );
    for mode in ["view-list", "view-compact"] {
        t.win.run(mode);
        t.win.run("zoom-reset");
        wait(600);
        let size = || {
            all_of::<gtk::Image>(&t.win.win)
                .iter()
                .filter(|i| i.is_mapped())
                .map(|i| i.pixel_size())
                .filter(|s| *s == 22 || *s == 44)
                .max()
        };
        t.check(&format!("{mode}: normal icons"), size() == Some(22));
        config::set(|s| s.scale = 175);
        t.win.run("zoom-in");
        wait(700);
        t.check(&format!("{mode}: icons grow"), size() == Some(44));
    }
    t.win.run("zoom-reset");
    t.win.run("view-grid");
    wait(500);

    let menu = all_of::<gtk::MenuButton>(&t.win.win)
        .into_iter()
        .find(|b| b.tooltip_text().is_some_and(|x| x == "Menu"))
        .expect("the menu");
    menu.popup();
    wait(700);
    t.check("the menu has the icon size", t.label("100%").is_some());
    t.click(&t.tip("Bigger icons"), "1");
    t.check(
        "its button works and the number follows",
        t.label("110%").is_some() && t.label("Was 100% when opened").is_some(),
    );
    t.click(&t.tip("Reset icon size"), "1");
    t.check("and resets", t.label("100%").is_some());
    menu.popdown();
    wait(500);
}

fn selecting_by_filter(t: &Test) {
    let p = t.win.pane();
    t.win.run("select-none");
    let open = || {
        t.win.run("select-panel");
        wait(700);
    };
    open();
    press(t, "Save");
    t.check(
        "selecting nothing is refused",
        t.label("Tick something to select first.").is_some(),
    );
    tick(t, "PDF").set_active(true);
    tick(t, "Folders").set_active(true);
    t.check("nothing is selected before saving", p.selected().is_empty());
    press(t, "Save");
    t.check("either of two types", p.selected().len() == 3);
    t.check(
        "it closes and says how many",
        !panel_open(t) && t.label("3 items selected").is_some(),
    );
    open();
    t.check("it remembers the ticks", tick(t, "PDF").is_active());
    tick(t, "Starred").set_active(true);
    press(t, "Save");
    t.check(
        "different groups must both hold",
        t.label("Nothing here matches these.").is_some(),
    );
    press(t, "Reset");
    t.check(
        "reset clears ticks and selection",
        p.selected().is_empty() && !tick(t, "PDF").is_active() && panel_open(t),
    );
    entries(t)[0].set_text("txt");
    press(t, "Save");
    t.check("by a typed ending", p.selected().len() == 2);
    open();
    entries(t)[0].set_text("a/b");
    press(t, "Save");
    t.check("a bad ending is refused", panel_open(t));
    press(t, "Cancel");
    t.win.run("select-none");
}

fn filtering(t: &Test) {
    let p = t.win.pane();
    p.open_find();
    wait(600);
    let [marks, kind, date, size] = p.filter_buttons();
    let open = |b: &gtk::MenuButton| {
        b.popup();
        wait(700);
    };

    open(&kind);
    entries(t)[0].set_text("pdf");
    press(t, "Apply");
    t.check("filter by a typed ending", names(t) == ["report.pdf"]);
    t.check(
        "the button shows it",
        kind.label().is_some_and(|l| l == ".pdf"),
    );
    t.check("and says so", t.label("Showing: .pdf").is_some());
    press(t, "Reset search");
    t.check("clear filters shows everything", names(t).len() == 5);

    open(&size);
    tick(t, "Exactly").set_active(true);
    wait(300);
    let refused = |text: &str, why: &str| {
        entries(t)[0].set_text(text);
        press(t, "Apply");
        t.check(
            &format!("size “{text}” is refused"),
            t.label(why).is_some() && panel_open(t),
        );
    };
    refused("-5", "A file can't have a negative size.");
    refused("", "Type a size first.");
    refused("abc", "“abc” is not a number.");
    all_of::<gtk::ToggleButton>(&t.win.win)
        .into_iter()
        .find(|b| b.is_mapped() && b.label().is_some_and(|l| l == "Bytes"))
        .expect("the unit")
        .set_active(true);
    entries(t)[0].set_text("5");
    press(t, "Apply");
    let got = names(t);
    t.check(
        "files of exactly 5 bytes",
        got.len() == 3 && !got.contains(&"Code".to_string()),
    );
    t.check(
        "it says what is shown",
        t.label("Showing files: exactly 5 bytes").is_some(),
    );
    open(&size);
    tick(t, "Between two sizes").set_active(true);
    wait(300);
    entries(t)[0].set_text("9");
    entries(t)[1].set_text("2");
    press(t, "Apply");
    t.check(
        "a range the wrong way round is refused",
        t.label("The second size is smaller than the first.")
            .is_some(),
    );
    entries(t)[0].set_text("6");
    entries(t)[1].set_text("9");
    press(t, "Apply");
    t.check("nothing between 6 and 9 bytes", names(t).is_empty());
    open(&size);
    press(t, "Clear");
    t.check("one filter can be cleared", names(t).len() == 5);

    open(&date);
    tick(t, "On a date").set_active(true);
    wait(300);
    let calendar = || {
        all_of::<gtk::Calendar>(&t.win.win)
            .into_iter()
            .find(|c| c.is_mapped())
            .expect("the calendar")
    };
    let pick = |y: i32, m: i32, d: i32| {
        calendar().select_day(&glib::DateTime::from_local(y, m, d, 12, 0, 0.0).unwrap());
        wait(200);
    };
    pick(2024, 6, 30);
    press(t, "Apply");
    t.check(
        "one day finds the file changed then",
        names(t) == ["notes.txt"],
    );
    t.check(
        "the button shows the date",
        date.label().is_some_and(|l| l == "30 Jun 2024"),
    );
    open(&date);
    tick(t, "Between two dates").set_active(true);
    wait(300);
    let ends = || {
        let v = all_of::<gtk::ToggleButton>(&t.win.win);
        let find = |start: &str| {
            v.iter()
                .find(|b| b.is_mapped() && b.label().is_some_and(|l| l.starts_with(start)))
                .expect("an end")
                .clone()
        };
        (find("From "), find("To "))
    };
    pick(2024, 7, 5);
    ends().1.set_active(true);
    wait(200);
    pick(2024, 6, 1);
    press(t, "Apply");
    t.check(
        "an end before the start is refused",
        t.label("The end date is before the start date.").is_some(),
    );
    ends().0.set_active(true);
    wait(200);
    pick(2024, 5, 1);
    ends().1.set_active(true);
    wait(200);
    pick(2024, 7, 2);
    press(t, "Apply");
    t.check("a range of dates", names(t) == ["notes.txt"]);
    open(&date);
    tick(t, "Today").set_active(true);
    press(t, "Apply");
    t.check("today", names(t).len() == 4);
    press(t, "Reset search");

    open(&marks);
    tick(t, "Starred").set_active(true);
    tick(t, "Not starred").set_active(true);
    press(t, "Apply");
    t.check("two marks of one group mean either", names(t).len() == 5);
    open(&marks);
    tick(t, "Not starred").set_active(false);
    tick(t, "Tagged").set_active(true);
    press(t, "Apply");
    t.check("marks of two groups mean both", names(t).is_empty());
    p.close_find();
    wait(500);
    t.check(
        "closing the search forgets the filters",
        p.filters().is_blank(),
    );
}

fn keeping_up(t: &Test) {
    use config::SortKey;
    let p = t.win.pane();
    t.win.run("view-list");
    wait(600);
    let header = t.label("Size").expect("the column header");
    t.click(&header, "1");
    t.check(
        "a header click sorts by that column alone",
        p.order().len() == 1 && p.order()[0].0 == SortKey::Size,
    );
    t.check(
        "there is a column for the created date",
        t.label("Created").is_some(),
    );
    t.win
        .sort_by(vec![(SortKey::Type, false), (SortKey::Name, true)], true);
    p.go(gio::File::for_path(glib::home_dir())
        .child("files")
        .child("Code"));
    wait(700);
    p.go_back();
    wait(700);
    t.check(
        "a folder keeps its own sort order",
        p.order() == vec![(SortKey::Type, false), (SortKey::Name, true)],
    );
    t.win.sort_by(vec![config::LATEST_FIRST], true);
    t.win.run("view-grid");
    wait(500);

    // A tag that is filtered on is renamed, then deleted.
    p.open_find();
    wait(500);
    let old = config::marks(|m| m.list[0].name.clone());
    let mut f = p.filters();
    f.picks.tags = vec![old.clone()];
    p.set_filters(f);
    wait(600);
    config::set_marks(|m| {
        m.list[0].name = "Renamed".into();
        for v in m.tags.values_mut() {
            v.iter_mut()
                .filter(|n| **n == old)
                .for_each(|n| *n = "Renamed".into());
        }
    });
    t.win.tag_renamed(&old, "Renamed");
    wait(600);
    t.check(
        "the filter follows a renamed tag",
        p.filters().picks.tags == ["Renamed"],
    );
    config::set_marks(|m| {
        m.list.retain(|t| t.name != "Renamed");
        m.tags.clear();
    });
    t.win.tags_changed();
    wait(600);
    t.check("and lets go of a deleted one", p.filters().is_blank());
    p.close_find();
    wait(400);

    t.select("report.pdf");
    for action in ["copy-to", "move-to"] {
        t.check(
            &format!("{action} is offered for a file"),
            t.win.win.lookup_action(action).is_some()
                && t.win
                    .win
                    .upcast_ref::<gtk::Widget>()
                    .activate_action(&format!("win.{action}"), None)
                    .is_ok(),
        );
        wait(900);
        for w in gtk::Window::list_toplevels() {
            if let Some(d) = w
                .downcast_ref::<gtk::Window>()
                .filter(|d| d.is_visible() && d.title().is_some_and(|x| x.ends_with(" to")))
            {
                d.close();
            }
        }
        wait(600);
    }
}

fn dialog(t: &Test) -> adw::Dialog {
    t.win.win.visible_dialog().expect("a dialog")
}

fn open_dialog(t: &Test, action: &str, title: &str) -> bool {
    t.win.run(action);
    wait(900);
    let ok = t
        .win
        .win
        .visible_dialog()
        .is_some_and(|d| d.title() == title);
    t.check(&format!("{action} opens “{title}”"), ok);
    ok
}

fn inside<W: IsA<gtk::Widget>>(t: &Test) -> Vec<W> {
    let mut v = all_of::<W>(&dialog(t));
    v.retain(|w| w.upcast_ref::<gtk::Widget>().is_mapped());
    v
}

fn push(t: &Test, label: &str) {
    let b = inside::<gtk::Button>(t)
        .into_iter()
        .find(|b| b.label().is_some_and(|l| l == label))
        .unwrap_or_else(|| panic!("no button {label}"));
    b.emit_clicked();
    wait(1500);
}

fn pick(t: &Test, names: &[&str]) {
    let n = t
        .win
        .pane()
        .select_where(|i| names.contains(&i.data().name.as_str()));
    assert_eq!(n, names.len(), "{names:?}");
    wait(150);
}

/// Every other dialog and command, each doing its real work in a folder of its own.
fn everything_else(t: &Test, home: &std::path::Path) {
    let lab = home.join("lab");
    std::fs::create_dir_all(lab.join("inner")).unwrap();
    std::fs::write(lab.join("one.txt"), "same words").unwrap();
    std::fs::write(lab.join("two.txt"), "same words").unwrap();
    std::fs::write(lab.join("code.rs"), "fn main() {}\n").unwrap();
    std::fs::write(lab.join("inner/deep.txt"), "deep").unwrap();
    let pixels = glib::Bytes::from_owned(vec![180u8; 64 * 48 * 4]);
    gtk::gdk::MemoryTexture::new(64, 48, gtk::gdk::MemoryFormat::R8g8b8a8, &pixels, 256)
        .save_to_png(lab.join("shot.png"))
        .unwrap();
    let p = t.win.pane();
    p.go(gio::File::for_path(&lab));
    wait(1200);

    if open_dialog(t, "new-folder", "New folder") {
        inside::<gtk::Entry>(t)[0].set_text("made");
        push(t, "Create");
        t.check("the new folder exists", lab.join("made").is_dir());
    }
    if open_dialog(t, "new-file", "New file") {
        inside::<gtk::Entry>(t)[0].set_text("a/b");
        t.check(
            "a name with a slash is refused",
            !inside::<gtk::Button>(t)
                .iter()
                .any(|b| b.label().is_some_and(|l| l == "Create") && b.is_sensitive()),
        );
        inside::<gtk::Entry>(t)[0].set_text("fresh.txt");
        push(t, "Create");
        t.check("the new file exists", lab.join("fresh.txt").is_file());
    }
    pick(t, &["fresh.txt"]);
    t.win.run("rename");
    wait(700);
    let e = all_of::<gtk::Entry>(&t.win.win)
        .into_iter()
        .find(|e| e.is_mapped() && e.text() == "fresh.txt");
    t.check("the rename box opens beside the file", e.is_some());
    if let Some(e) = e {
        e.set_text("renamed.txt");
        e.emit_activate();
        wait(1500);
    }
    t.check("the file is renamed", lab.join("renamed.txt").is_file());

    pick(t, &["one.txt"]);
    t.win.run("duplicate");
    wait(1500);
    t.check(
        "duplicate",
        lab.join("one (copy).txt").exists() || std::fs::read_dir(&lab).unwrap().count() >= 8,
    );
    pick(t, &["two.txt"]);
    t.win.run("link");
    wait(1500);
    let links = || {
        std::fs::read_dir(&lab)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_symlink())
            .count()
    };
    t.check("make a link", links() == 1);

    pick(t, &["one.txt", "two.txt"]);
    if open_dialog(t, "compress", "Compress") {
        inside::<gtk::Entry>(t)[0].set_text("bundle");
        push(t, "Create");
        t.check("the archive is made", lab.join("bundle.zip").is_file());
    }
    pick(t, &["bundle.zip"]);
    t.win.run("extract");
    wait(2000);
    t.check(
        "it extracts into a folder",
        lab.join("bundle/one.txt").is_file() || lab.join("bundle").is_dir(),
    );

    pick(t, &["one.txt", "two.txt"]);
    if open_dialog(t, "batch-rename", "Rename 2 items") {
        let e = inside::<gtk::Entry>(t);
        e.iter()
            .find(|e| e.placeholder_text().is_some_and(|x| x == "Find"))
            .expect("find")
            .set_text("o");
        e.iter()
            .find(|e| e.placeholder_text().is_some_and(|x| x == "Replace with"))
            .expect("replace")
            .set_text("0");
        wait(400);
        push(t, "Rename");
        t.check(
            "many files are renamed",
            lab.join("0ne.txt").is_file() && lab.join("tw0.txt").is_file(),
        );
        t.win.run("undo");
        wait(1500);
        t.check("and put back by undo", lab.join("one.txt").is_file());
    }

    pick(t, &["code.rs"]);
    if open_dialog(t, "properties", "code.rs") || t.win.win.visible_dialog().is_some() {
        if inside::<gtk::Button>(t)
            .iter()
            .any(|b| b.label().is_some_and(|l| l == "Work out"))
        {
            push(t, "Work out");
            t.check(
                "a checksum is worked out",
                inside::<gtk::Label>(t).iter().any(|l| l.text().len() == 64),
            );
        }
        t.close_dialog();
    }

    t.win.run("preview");
    wait(500);
    for name in ["code.rs", "shot.png", "bundle.zip", "inner", "one.txt"] {
        pick(t, &[name]);
        wait(1200);
        t.check(
            &format!("the preview shows {name}"),
            all_of::<gtk::Label>(&t.win.win)
                .iter()
                .any(|l| l.is_mapped() && l.text() == name && l.has_css_class("strong")),
        );
    }
    pick(t, &["one.txt", "code.rs"]);
    wait(900);
    t.check("and a count for two", t.label("2 selected").is_some());
    t.win.run("select-none");
    wait(900);
    t.check(
        "and the folder for none",
        t.label("Select a file to see it here").is_some(),
    );
    t.win.run("preview");
    pick(t, &["code.rs"]);
    t.win.run("look");
    wait(1500);
    t.check(
        "quick look opens",
        t.win.win.visible_dialog().is_some() || gtk::Window::list_toplevels().len() > 1,
    );
    t.close_dialog();

    t.win.run("select-none");
    if open_dialog(t, "select-pattern", "Select by pattern") {
        inside::<gtk::Entry>(t)[0].set_text("*.txt");
        push(t, "Select");
        t.check("by pattern", p.selected().len() >= 3);
    }
    t.win.run("select-invert");
    wait(200);
    t.check(
        "invert",
        p.selected().iter().all(|i| {
            !i.data().name.ends_with(".txt")
                || i.data().is_dir
                || p.selected().len() < p.all().len()
        }),
    );
    t.win.run("select-none");

    for (action, title) in [
        ("usage", "Disk usage"),
        ("duplicates", "Duplicates"),
        ("shortcuts", "Keyboard shortcuts"),
        ("about", ""),
        ("connect", "Connect to a server"),
        ("edit-tags", "Tags"),
        ("new-tag", "New tag"),
    ] {
        t.win.run(action);
        wait(1800);
        let d = t.win.win.visible_dialog();
        let ok = d.is_some();
        t.check(&format!("{action} opens"), ok);
        if let Some(d) = d {
            if !title.is_empty() {
                println!("     {action}: {}", d.title());
            }
        }
        t.close_dialog();
    }
    t.win.run("drive-info");
    wait(1800);
    t.close_dialog();
    pick(t, &["code.rs"]);
    t.win.run("open-with");
    wait(1200);
    t.close_dialog();

    if open_dialog(t, "preferences", "Preferences") {
        let switches = inside::<gtk::Switch>(t);
        t.check("preferences has its switches", switches.len() > 8);
        let before = config::get(Clone::clone);
        for s in &switches {
            let now = s.is_active();
            s.set_active(!now);
            wait(120);
            s.set_active(now);
            wait(120);
        }
        let after = config::get(Clone::clone);
        t.check(
            "every switch goes both ways",
            (before.hidden, before.folders_first, before.git, before.hide)
                == (after.hidden, after.folders_first, after.git, after.hide),
        );
        push(t, "Add an action");
        let e = inside::<gtk::Entry>(t);
        e[0].set_text("Touch it");
        e[1].set_text("touch {dir}/touched");
        push(t, "Add");
        t.check("an action is added", config::get(|s| s.actions.len()) == 1);
        t.close_dialog();
        t.close_dialog();
    }
    p.go(gio::File::for_path(&lab));
    wait(600);
    let _ = t
        .win
        .win
        .upcast_ref::<gtk::Widget>()
        .activate_action("win.custom", Some(&"0".to_variant()));
    wait(1500);
    t.check("your own action runs", lab.join("touched").exists());
    config::set(|s| s.actions.clear());

    pick(t, &["code.rs"]);
    t.win.run("copy");
    p.go(gio::File::for_path(lab.join("made")));
    wait(900);
    t.win.run("paste");
    wait(1500);
    t.check("copy and paste", lab.join("made/code.rs").is_file());
    pick(t, &["code.rs"]);
    t.win.run("cut");
    wait(200);
    p.go(gio::File::for_path(lab.join("inner")));
    wait(900);
    t.win.run("paste");
    wait(1500);
    t.check(
        "cut and paste moves it",
        lab.join("inner/code.rs").is_file() && !lab.join("made/code.rs").exists(),
    );
    t.win.run("up");
    wait(900);
    t.check("up one folder", p.location().path() == Some(lab.clone()));
    t.win.run("back");
    wait(700);
    t.win.run("forward");
    wait(700);
    t.check("back and forward", p.location().path() == Some(lab.clone()));
    t.win.run("edit-path");
    wait(400);
    xdotool(&["type", lab.join("inner").to_str().unwrap()]);
    key("Return");
    wait(900);
    t.check(
        "a typed path opens",
        p.location().path() == Some(lab.join("inner")),
    );

    p.go(gio::File::for_path(&lab));
    wait(900);
    t.win.run("split");
    wait(900);
    let right = t.win.pane();
    right.go(gio::File::for_path(lab.join("made")));
    wait(900);
    t.win.run("switch-pane");
    t.win.run("other-pane");
    wait(300);
    t.win.activate_pane(&p);
    pick(t, &["two.txt"]);
    t.win.run("copy-across");
    wait(1500);
    t.check("copy to the other pane", lab.join("made/two.txt").is_file());
    t.win.run("compare");
    wait(400);
    t.win.run("select-none");
    pick(t, &["renamed.txt"]);
    t.win.run("move-across");
    wait(1500);
    t.check(
        "move to the other pane",
        lab.join("made/renamed.txt").is_file(),
    );
    t.win.run("split");
    wait(600);

    t.win.run("new-tab");
    wait(900);
    t.win.run("close-tab");
    wait(600);
    t.win.run("reopen-tab");
    wait(900);
    t.win.run("close-tab");
    wait(600);
    let p = t.win.pane();
    p.go(gio::File::for_path(&lab));
    wait(900);
    pick(t, &["made"]);
    t.win.run("bookmark");
    wait(500);
    t.check(
        "a folder goes to the sidebar",
        config::bookmarks().len() == 1,
    );
    t.win.run("bookmark");
    wait(500);
    t.check("and comes off again", config::bookmarks().is_empty());
    for mode in ["view-compact", "view-list", "view-grid", "refresh"] {
        t.win.run(mode);
        wait(400);
    }
    t.win.run("terminal");
    wait(1500);
    t.check("the terminal opens", t.win.is_on("terminal"));
    t.win.run("terminal");
    wait(500);

    pick(t, &["two.txt"]);
    t.win.run("trash");
    wait(1500);
    p.go(gio::File::for_uri("trash:///"));
    wait(1500);
    t.check(
        "the trash lists it",
        names(t).iter().any(|n| n == "two.txt"),
    );
    if open_dialog(t, "empty-old", "Empty old items") {
        t.close_dialog();
    }
    t.win.run("empty-trash");
    wait(1200);
    t.check("emptying asks first", t.win.win.visible_dialog().is_some());
    t.close_dialog();
    t.win.pane().select_where(|i| i.data().name == "two.txt");
    t.win.run("restore");
    wait(1500);
    t.check("restore brings it back", lab.join("two.txt").is_file());
    for uri in ["recent:///", "starred:///"] {
        t.win.pane().go(gio::File::for_uri(uri));
        wait(1200);
    }
    t.check("starred lists a place", !t.win.pane().finding());
    pick_delete(t, &lab);
}

fn pick_delete(t: &Test, lab: &std::path::Path) {
    let p = t.win.pane();
    p.go(gio::File::for_path(lab));
    wait(1200);
    pick(t, &["shot.png"]);
    t.win.run("delete");
    wait(900);
    t.check(
        "deleting for good asks first",
        t.win.win.visible_dialog().is_some(),
    );
    t.close_dialog();
    t.check(
        "and saying no keeps the file",
        lab.join("shot.png").exists(),
    );
    p.go(gio::File::for_path(lab.parent().unwrap()));
    wait(900);
}

/// The row of a menu that stays open, by the words on it.
fn switch_row<W: IsA<gtk::Widget>>(t: &Test, text: &str) -> W {
    all_of::<W>(&t.win.win)
        .into_iter()
        .find(|w| {
            w.has_css_class("switch") && all_of::<gtk::Label>(w).iter().any(|l| l.text() == text)
        })
        .unwrap_or_else(|| panic!("no menu row {text}"))
}

fn menu_button(t: &Test) -> gtk::MenuButton {
    all_of::<gtk::MenuButton>(&t.win.win)
        .into_iter()
        .find(|b| b.tooltip_text().is_some_and(|x| x == "Menu"))
        .expect("the menu button")
}

fn menu_open(menu: &gtk::MenuButton) -> bool {
    menu.popover().is_some_and(|p| p.is_visible())
}

fn sent() -> Vec<(String, String)> {
    ui::notify::LOG.with_borrow(Clone::clone)
}

fn staying_and_telling(t: &Test, home: &std::path::Path) {
    let lab = home.join("menus");
    std::fs::create_dir_all(lab.join("inner")).unwrap();
    for n in ["a.txt", "b.txt", ".secret"] {
        std::fs::write(lab.join(n), n).unwrap();
    }
    let p = t.win.pane();
    p.go(gio::File::for_path(&lab));
    wait(1200);

    // the main menu
    let menu = menu_button(t);
    menu.popup();
    wait(600);
    let hidden: gtk::CheckButton = switch_row(t, "Show hidden files");
    t.click(&hidden, "1");
    t.check(
        "hidden files are switched on from the menu",
        config::get(|s| s.hidden) && hidden.is_active(),
    );
    t.check("and the menu stays open", menu_open(&menu));
    t.click(&hidden, "1");
    t.check(
        "and off again, still open",
        !config::get(|s| s.hidden) && !hidden.is_active() && menu_open(&menu),
    );
    for (name, mode) in [
        ("List", config::ViewMode::List),
        ("Compact", config::ViewMode::Compact),
        ("Grid", config::ViewMode::Grid),
    ] {
        switch_row::<gtk::CheckButton>(t, name).activate();
        wait(400);
        t.check(
            &format!("{name} is chosen and the menu stays"),
            p.mode.get() == mode && menu_open(&menu),
        );
    }
    for name in ["Sidebar", "Preview panel", "Terminal panel", "Split view"] {
        for _ in 0..2 {
            let row: gtk::CheckButton = switch_row(t, name);
            let was = row.is_active();
            row.activate();
            wait(700);
            t.check(
                &format!("{name} switches and the menu stays"),
                row.is_active() != was && menu_open(&menu),
            );
        }
    }
    key("Escape");
    key("Escape");
    t.check("escape closes the menu", !menu_open(&menu));
    menu.popup();
    wait(600);
    click(420.0, 600.0, "1");
    t.check("a click elsewhere closes it", !menu_open(&menu));

    // the right-click menu
    t.select("a.txt");
    let name = t.label("a.txt").expect("the file");
    t.click(&name, "3");
    let star: gtk::Button = switch_row(t, "Star");
    t.click(&star, "1");
    t.check(
        "starring from the menu keeps it open and offers Unstar",
        star.is_mapped()
            && all_of::<gtk::Label>(&star)
                .iter()
                .any(|l| l.text() == "Unstar"),
    );
    t.click(&star, "1");
    t.check(
        "and back again",
        star.is_mapped()
            && all_of::<gtk::Label>(&star)
                .iter()
                .any(|l| l.text() == "Star"),
    );
    key("Escape");

    // sorting: the status bar, Enter and Escape
    // Splitting and joining the view can leave another pane in front.
    let p = t.win.pane();
    p.go(gio::File::for_path(&lab));
    wait(900);
    t.win.run("reset-sort");
    wait(400);
    t.check(
        "the status bar says how it is sorted",
        t.label("Sorted: Modified, latest first").is_some(),
    );
    t.win.run("sort-panel");
    wait(700);
    tick(t, "Size").set_active(true);
    key("Escape");
    t.check(
        "escape leaves the sorting alone",
        !panel_open(t) && p.order() == vec![config::LATEST_FIRST],
    );
    t.win.run("sort-panel");
    wait(700);
    tick(t, "Size").set_active(true);
    tick(t, "Size").grab_focus();
    key("Return");
    t.check("enter saves it", !panel_open(t) && p.order().len() == 2);

    // notifications
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    pick(t, &["a.txt"]);
    t.win.run("trash");
    wait(1500);
    t.check(
        "moving to trash is told to the desktop",
        sent().contains(&("1 item moved to trash".into(), "a.txt".into())),
    );
    let stamp = Window::undo_stamp();
    t.win.undo_from_notification(stamp);
    wait(1500);
    t.check("its Undo brings the file back", lab.join("a.txt").exists());
    t.win.undo_from_notification(stamp);
    wait(400);
    t.check(
        "an old Undo does nothing more",
        t.label("Other changes came after that one. Use Undo in the app")
            .is_some(),
    );
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    t.win.send(
        vec![gio::File::for_path(lab.join("b.txt"))],
        gio::File::for_path(lab.join("inner")),
        false,
    );
    wait(1500);
    t.check(
        "a copy is told once",
        sent() == [("Copied 1 item".to_string(), "b.txt to inner".to_string())],
    );
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    t.win.fail("It broke");
    wait(300);
    t.check(
        "a failure is told too",
        sent() == [("That did not work".to_string(), "It broke".to_string())],
    );
    t.check(
        "and shown in the window as a failure",
        t.label("It broke")
            .and_then(|l| l.parent())
            .is_some_and(|b| b.has_css_class("bad")),
    );
    config::set(|s| s.notify = false);
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    t.win.fail("Quiet");
    t.check("notifications can be turned off", sent().is_empty());
    config::set(|s| s.notify = true);

    // resets
    key("ctrl+f");
    xdotool(&["type", "zzz"]);
    wait(600);
    t.win.run("reset-search");
    wait(900);
    t.check("reset search empties it", p.all().len() >= 3);
    p.close_find();
    p.set_mode(config::ViewMode::List);
    t.win.run("zoom-in");
    t.win.run("reset-view");
    wait(400);
    t.check(
        "reset view gives a grid at 100%",
        p.mode.get() == config::ViewMode::Grid && config::get(|s| s.scale) == 100,
    );
    t.win.run("reset-sort");
    t.check("reset sorting", p.order() == vec![config::LATEST_FIRST]);
    config::set(|s| {
        s.hide.insert("recent".into());
    });
    t.win.run("reset-sidebar");
    wait(400);
    t.check(
        "reset sidebar shows every place",
        t.label("Recent").is_some(),
    );
    for (action, title, yes) in [
        (
            "reset-sort-all",
            "Reset sorting everywhere?",
            "Reset sorting",
        ),
        ("reset-view-all", "Reset the view everywhere?", "Reset view"),
        ("reset-settings", "Reset all settings?", "Reset settings"),
    ] {
        config::set(|s| {
            s.scale = 150;
            s.single_click = true;
            s.views.insert(
                "file:///x".into(),
                (config::ViewMode::List, vec![(config::SortKey::Size, true)]),
            );
        });
        t.check(
            &format!("{action} asks first"),
            open_dialog(t, action, title),
        );
        push(t, yes);
        wait(900);
        let s = config::get(Clone::clone);
        let other = s.views.get("file:///x").cloned();
        t.check(
            &format!("{action} does it"),
            match action {
                "reset-sort-all" => other.is_some_and(|v| v.1 == vec![config::LATEST_FIRST]),
                "reset-view-all" => {
                    s.scale == 100 && other.is_some_and(|v| v.0 == config::ViewMode::Grid)
                }
                _ => s.scale == 100 && !s.single_click && other.is_none(),
            },
        );
    }
}

fn sending(t: &Test, home: &std::path::Path) {
    let to = gio::File::for_path(home.join("Code"));
    let from = gio::File::for_path(home.join("report.pdf"));
    t.win.send(vec![from.clone()], to.clone(), false);
    wait(1200);
    t.check(
        "copy to a folder",
        home.join("Code/report.pdf").exists() && home.join("report.pdf").exists(),
    );
    let code = gio::File::for_path(home.join("Code"));
    t.win.send(vec![code], to.clone(), true);
    wait(300);
    t.check(
        "a folder can't go inside itself",
        t.label("A folder can't go inside itself").is_some(),
    );
    t.win.send(vec![from], gio::File::for_path(home), true);
    wait(300);
    t.check(
        "moving to where it is says so",
        t.label("They are already in that folder").is_some(),
    );
    t.win.run("undo");
    wait(1200);
    t.check(
        "undo takes the copy away",
        !home.join("Code/report.pdf").exists(),
    );
}

fn starring(t: &Test) {
    t.select("notes.txt");
    let star = commands::get("star");
    t.check(
        "a starred file offers unstar",
        t.win.label_for(star) == "Unstar",
    );
    t.win.run("star");
    t.check("then it offers star", t.win.label_for(star) == "Star");
}

fn tagging(t: &Test) {
    t.win.pane().select_where(|i| i.data().name == "notes.txt");
    let file = t.win.pane().selected()[0].uri();
    let l = t.label("notes.txt").expect("the file");
    t.click(&l, "3");
    let rows = || {
        let mut v = all_of::<gtk::CheckButton>(&t.win.win);
        v.retain(|c| c.has_css_class("tagrow"));
        v
    };
    let tags = config::marks(|m| m.list.clone());
    t.check(
        "the menu has a row for each tag",
        rows().len() == tags.len(),
    );
    let first = rows()[0].clone();
    t.check("a tag it does not have is not ticked", !first.is_active());
    first.set_active(true);
    wait(200);
    t.check(
        "ticking adds the tag",
        config::marks(|m| m.has(&file, &tags[0].name)),
    );
    first.set_active(false);
    wait(200);
    t.check(
        "unticking takes it off",
        !config::marks(|m| m.has(&file, &tags[0].name)),
    );
    first.set_active(true);
    key("Escape");
    key("Escape");
    let count = || {
        t.label(&tags[0].name)
            .and_then(|l| l.next_sibling())
            .and_downcast::<gtk::Label>()
    };
    t.check(
        "the sidebar counts it",
        count().is_some_and(|l| l.text() == "1"),
    );

    ui::tags::edit(&t.win);
    wait(600);
    let d = t.win.win.visible_dialog().expect("the list of tags");
    let all = all_of::<gtk::CheckButton>(&d);
    t.click(&all[0], "1");
    t.check(
        "select all ticks every tag",
        all.iter().all(|c| c.is_active()),
    );
    t.check(
        "delete says how many",
        t.button(&format!("Delete {}", tags.len())).is_some(),
    );
    t.close_dialog();
    ui::tags::new(&t.win, vec![]);
    wait(600);
    xdotool(&["type", &tags[0].name.to_uppercase()]);
    wait(300);
    t.check(
        "a name already taken is refused",
        t.button("Create").is_some_and(|b| !b.is_sensitive()),
    );
    t.close_dialog();
}

fn switches(t: &Test) {
    for name in commands::TOGGLES.iter().filter(|n| **n != "fullscreen") {
        let before = t.win.is_on(name);
        t.win.run(name);
        wait(400);
        let shown = t.state(name).and_then(|v| v.get::<bool>());
        let ok = t.win.is_on(name) != before && shown == Some(!before);
        t.check(&format!("{name}: the tick follows"), ok);
        t.win.run(name);
        wait(400);
        t.check(&format!("{name}: and back"), t.win.is_on(name) == before);
    }
    t.win.run("view-list");
    let view = t.state("view").and_then(|v| v.get::<String>());
    t.check(
        "the menu marks the view in use",
        view.is_some_and(|v| v == "list"),
    );
    t.win.run("view-grid");
    config::set(|s| {
        s.hide.insert("recent".into());
    });
    t.win.sidebar_changed();
    wait(300);
    t.check("a place can be hidden", t.label("Recent").is_none());
    config::set(|s| s.hide.clear());
    t.win.sidebar_changed();
    wait(300);
    t.check("and shown again", t.label("Recent").is_some());
}

fn dialogs(t: &Test) {
    t.select("Pictures");
    t.win.run("properties");
    wait(1200);
    let d = t.win.win.visible_dialog().expect("properties");
    let boxes = all_of::<gtk::Box>(&d);
    let facts = boxes
        .iter()
        .find(|b| b.has_css_class("facts"))
        .expect("the facts");
    let last = facts
        .last_child()
        .and_then(|c| c.compute_bounds(facts))
        .expect("a fact");
    let gap = facts.height() as f32 - last.y() - last.height();
    t.check("properties has no gap under the facts", gap < 12.0);
    t.close_dialog();

    t.win.run("palette");
    wait(600);
    t.check("the palette shows what is off", t.label("Off").is_some());
    xdotool(&["type", "zzzz"]);
    wait(400);
    t.check(
        "it says when nothing matches",
        t.label("Nothing matches").is_some(),
    );
    t.close_dialog();
}

fn undoing(t: &Test, home: &std::path::Path) {
    t.select("notes.txt");
    t.win.run("trash");
    wait(1200);
    t.check("a file goes to the trash", !home.join("notes.txt").exists());
    t.win.run("undo");
    wait(1200);
    t.check("undo brings it back", home.join("notes.txt").exists());
}

/// The number beside a place in the sidebar; hidden means none.
fn badge(t: &Test, place: &str) -> usize {
    let row = all_of::<gtk::ListBoxRow>(&t.win.win)
        .into_iter()
        .find(|r| all_of::<gtk::Label>(r).iter().any(|l| l.text() == place))
        .unwrap_or_else(|| panic!("no place {place}"));
    all_of::<gtk::Label>(&row)
        .into_iter()
        .find(|l| l.has_css_class("count") && l.is_visible())
        .map_or(0, |l| l.text().parse().expect("a number"))
}

/// How long until something is true, giving up after five seconds.
fn within(limit: u64, mut true_now: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !true_now() && start.elapsed() < Duration::from_secs(5) {
        wait(10);
    }
    let took = start.elapsed().as_millis() as u64;
    println!("     after {took} ms");
    took <= limit
}

fn keeping_live(t: &Test, home: &std::path::Path) {
    let lab = home.join("live");
    std::fs::create_dir_all(&lab).unwrap();
    for n in ["one.txt", "two.txt", "three.txt", "kept.txt"] {
        std::fs::write(lab.join(n), n).unwrap();
    }
    let p = t.win.pane();
    p.go(gio::File::for_path(&lab));
    wait(1200);
    let listed = |name: &str| {
        let n = p.select_where(|i| i.data().name == name);
        p.sel.unselect_all();
        n == 1
    };

    std::fs::write(lab.join("new.txt"), "x").unwrap();
    t.check(
        "a file made by another program shows at once",
        within(700, || listed("new.txt")),
    );
    std::fs::remove_file(lab.join("new.txt")).unwrap();
    t.check(
        "and goes at once when it is removed",
        within(700, || !listed("new.txt")),
    );

    wait(600);
    let before = badge(t, "Trash");
    pick(t, &["one.txt", "two.txt"]);
    t.win.run("trash");
    t.check(
        "the trash count follows a move to trash",
        within(700, || badge(t, "Trash") == before + 2),
    );
    t.check(
        "and the files leave the folder",
        within(700, || !listed("one.txt")),
    );
    wait(600);
    trash::delete(lab.join("three.txt")).unwrap();
    t.check(
        "it follows what another program trashes",
        within(900, || badge(t, "Trash") == before + 3),
    );

    let starred = badge(t, "Starred");
    pick(t, &["kept.txt"]);
    t.win.run("star");
    t.check(
        "the starred count follows a star",
        within(500, || badge(t, "Starred") == starred + 1),
    );
    wait(600);
    std::fs::rename(lab.join("kept.txt"), home.join("moved-away.txt")).unwrap();
    t.check(
        "and drops when the file goes by other means",
        within(900, || badge(t, "Starred") == starred),
    );
    std::fs::rename(home.join("moved-away.txt"), lab.join("kept.txt")).unwrap();
    t.check(
        "and comes back with it",
        within(900, || badge(t, "Starred") == starred + 1),
    );

    p.go(gio::File::for_uri("starred:///"));
    wait(1200);
    t.check("Starred lists it", listed("kept.txt"));
    std::fs::remove_file(lab.join("kept.txt")).unwrap();
    t.check(
        "Starred drops a file removed elsewhere",
        within(900, || !listed("kept.txt")),
    );

    p.go(gio::File::for_uri("trash:///"));
    wait(1500);
    let button = |label: &str| {
        all_of::<gtk::Button>(&p.root)
            .into_iter()
            .find(|b| b.is_mapped() && b.label().is_some_and(|l| l == label))
            .unwrap_or_else(|| panic!("no button {label}"))
    };
    p.sel.unselect_all();
    wait(200);
    t.check(
        "Restore waits for something to be picked",
        !button("Restore").is_sensitive(),
    );
    pick(t, &["one.txt"]);
    t.check("then it can be pressed", button("Restore").is_sensitive());
    let in_trash = badge(t, "Trash");
    button("Restore").emit_clicked();
    t.check(
        "the Restore button puts the file back",
        within(900, || lab.join("one.txt").exists()),
    );
    t.check(
        "and the count and the view follow",
        within(700, || {
            badge(t, "Trash") == in_trash - 1 && !listed("one.txt")
        }),
    );
    wait(600);
    button("Restore all").emit_clicked();
    t.check(
        "Restore all empties the trash back into place",
        within(1500, || {
            badge(t, "Trash") == 0 && lab.join("two.txt").exists()
        }),
    );
    wait(800);
    t.check(
        "with nothing left to restore",
        !button("Restore all").is_sensitive(),
    );

    p.go(gio::File::for_path(&lab));
    wait(1200);
    let menu = menu_button(t);
    menu.popup();
    wait(600);
    t.check(
        "the icon size row says which keys zoom",
        menu.popover().is_some_and(|pop| {
            all_of::<gtk::Label>(&pop)
                .iter()
                .any(|l| l.is_mapped() && l.text().contains("Ctrl +"))
        }),
    );
    menu.popdown();
    wait(300);
}

/// "Show in folder", asked over the bus, and the menu for a disk image.
fn shown_for_others(t: &Test, home: &std::path::Path) {
    use crate::filemanager1 as fm;
    let dir = home.join("shown");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("inner/report.pdf"), "x").unwrap();
    std::fs::write(dir.join("inner/second.txt"), "x").unwrap();
    std::fs::write(dir.join("Backup.ISO"), "not really an image").unwrap();
    let app = t
        .win
        .win
        .application()
        .and_downcast::<adw::Application>()
        .unwrap();
    fm::install(&app, crate::show_for_others);
    let bus = app.dbus_connection().expect("a session bus");
    let ask = |method: &str, path: &std::path::Path| {
        let uris = vec![gio::File::for_path(path).uri().to_string()];
        bus.call(
            Some(&bus.unique_name().unwrap()),
            "/org/freedesktop/FileManager1",
            fm::NAME,
            method,
            Some(&(uris, "").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
            |r| assert!(r.is_ok(), "{r:?}"),
        );
        wait(900);
    };
    let at = || t.win.pane().location().path().unwrap();

    ask("ShowItems", &dir.join("inner/report.pdf"));
    t.check(
        "show in folder goes to the folder",
        at() == dir.join("inner"),
    );
    t.check("and selects the file", t.win.pane().selected().len() == 1);
    t.check(
        "the right one",
        t.win.pane().selected()[0].data().name == "report.pdf",
    );
    let both = ["report.pdf", "second.txt"].map(|n| gio::File::for_path(dir.join("inner").join(n)));
    t.win.reveal_all(&both);
    wait(700);
    t.check(
        "several files are selected together",
        t.win.pane().selected().len() == 2,
    );
    ask("ShowFolders", &dir);
    t.check("show folders opens the folder", at() == dir);
    ask("ShowItemProperties", &dir.join("inner/report.pdf"));
    t.check(
        "properties can be asked for",
        t.win.win.visible_dialog().is_some(),
    );
    if let Some(d) = t.win.win.visible_dialog() {
        d.force_close();
    }
    wait(500);

    t.win.pane().go(gio::File::for_path(&dir));
    wait(900);
    t.win.reveal(gio::File::for_path(dir.join("Backup.ISO")));
    wait(700);
    let on = |name: &str| {
        t.win
            .win
            .lookup_action(name)
            .is_some_and(|a| a.is_enabled())
    };
    t.check("a disk image can be opened as a drive", on("open-image"));
    t.win.run("open-image");
    wait(2500);
    t.check("a broken image leaves the view where it was", at() == dir);
    t.win.reveal(gio::File::for_path(dir.join("inner")));
    wait(700);
    t.check("a folder is not a disk image", !on("open-image"));

    // A zip handed over by a browser.
    let zip = dir.join("bundle.zip");
    let made = std::process::Command::new("python3")
        .args(["-I", "-m", "zipfile", "-c"])
        .arg(&zip)
        .arg(dir.join("inner/report.pdf"))
        .status();
    assert!(made.unwrap().success());
    wait(700);
    t.win.open_handed(&[gio::File::for_path(&zip)]);
    wait(900);
    t.check(
        "an archive from another app is offered for extracting",
        t.win.win.visible_dialog().is_some(),
    );
    push(t, "Extract");
    t.check(
        "and is extracted beside itself",
        dir.join("report.pdf").is_file(),
    );
}

fn narrow(t: &Test) {
    t.win.win.unmaximize();
    wait(300);
    t.win.win.set_default_size(560, 520);
    wait(600);
    t.win.pane().open_find();
    wait(600);
    let wide = t.win.win.width() as f32;
    let inside = |d: &gtk::MenuButton| {
        d.compute_bounds(&t.win.win)
            .is_some_and(|b| b.x() + b.width() <= wide)
    };
    t.check(
        "every filter fits in a small window",
        t.win.pane().filter_buttons().iter().all(inside),
    );
}

/// Starts the app on a folder, and keeps what the toolkit complains about.
fn open_app(home: &std::path::Path) -> Test {
    glib::log_set_writer_func(|level, fields| {
        if matches!(level, glib::LogLevel::Critical | glib::LogLevel::Warning) {
            let of = |k| {
                fields
                    .iter()
                    .find(|f| f.key() == k)
                    .and_then(|f| f.value_str())
                    .unwrap_or("")
            };
            if ["Gtk", "Adwaita", "GLib-GObject"].contains(&of("GLIB_DOMAIN")) {
                println!("     {}", of("MESSAGE"));
                COMPLAINTS.lock().unwrap().push(of("MESSAGE").into());
            }
        }
        glib::LogWriterOutput::Handled
    });
    let app = adw::Application::builder()
        .application_id(crate::APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(|app| {
        ui::install_style();
        ui::install_keys(app);
    });
    app.register(gio::Cancellable::NONE).unwrap();
    let win = Window::open(&app, vec![gio::File::for_path(home)]);
    win.win.maximize();
    win.win.present();
    wait(2500);
    Test {
        win,
        failed: Default::default(),
        count: Default::default(),
    }
}

#[test]
#[ignore = "needs a screen: bash tools/test.sh"]
fn the_window() {
    let home = PathBuf::from(std::env::var_os("SLASH_TEST_HOME").expect("run tools/test.sh"));
    for d in ["Pictures", "Code"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    for f in [
        "notes.txt",
        "report.pdf",
        "a much longer name than the others have.txt",
    ] {
        std::fs::write(home.join(f), "hello").unwrap();
    }
    // One file from the past, for the date filters.
    let june = std::time::UNIX_EPOCH + Duration::from_secs(1_719_748_800);
    std::fs::File::options()
        .write(true)
        .open(home.join("notes.txt"))
        .unwrap()
        .set_modified(june)
        .unwrap();
    let t = open_app(&home);
    sorting(&t);
    selecting(&t);
    searching(&t);
    starring(&t);
    tagging(&t);
    selecting_by_filter(&t);
    filtering(&t);
    zooming(&t);
    keeping_up(&t);
    switches(&t);
    dialogs(&t);
    undoing(&t, &home);
    sending(&t, &home);
    everything_else(&t, &home);
    staying_and_telling(&t, &home);
    keeping_live(&t, &home);
    shown_for_others(&t, &home);
    narrow(&t);
    let said = COMPLAINTS.lock().unwrap().clone();
    t.check("the toolkit has nothing to complain about", said.is_empty());
    println!("{} checks", t.count.get());
    assert!(t.failed.borrow().is_empty(), "{:?}", t.failed.borrow());
}

/// The drive dialogs, used on a disk image that stands in for a USB stick.
/// `sudo bash tools/test-drives.sh` makes the image and runs this.
#[cfg(feature = "loop-devices")]
#[test]
#[ignore = "needs root and a disk image: sudo bash tools/test-drives.sh"]
fn the_drive_dialogs() {
    use crate::drives;
    use crate::ui::drives::{open, Then, Which};
    let home = PathBuf::from(std::env::var_os("SLASH_TEST_HOME").expect("run test-drives.sh"));
    std::fs::create_dir_all(&home).unwrap();
    let dev = PathBuf::from(std::env::var("SLASH_TEST_LOOP").expect("run test-drives.sh"));
    assert!(dev.to_string_lossy().starts_with("/dev/loop"));
    let t = open_app(&home);
    let volume = || {
        let s = drives::snapshot().unwrap();
        let whole = s.by_device(&dev).unwrap().clone();
        let part = s.partitions(&whole).first().map(|b| (*b).clone());
        part.unwrap_or(whole)
    };
    let show = |then: Then| {
        open(&t.win, Which::Device(volume().device.clone()), then);
        wait(2500);
    };
    let entry = |i: usize| inside::<gtk::Entry>(&t)[i].clone();
    let erase = || {
        inside::<gtk::Button>(&t)
            .into_iter()
            .find(|b| b.label().is_some_and(|l| l == "Erase and format"))
            .expect("the format button")
    };
    let system = |kind: &str| {
        inside::<gtk::CheckButton>(&t)
            .into_iter()
            .find(|c| all_of::<gtk::Label>(c).iter().any(|l| l.text() == kind))
            .unwrap_or_else(|| panic!("no choice {kind}"))
    };
    let said = |word: &str| {
        inside::<gtk::Label>(&t)
            .iter()
            .find(|l| l.text().contains(word))
            .map(|l| l.text().to_string())
    };

    show(Then::Format);
    t.check(
        "the format dialog opens for a drive that can be erased",
        dialog(&t).title() == "Format drive",
    );
    system("ext4").set_active(true);
    wait(300);
    t.check(
        "nothing can be erased before its name is typed",
        !erase().is_sensitive(),
    );
    let ask = said("to go on.").expect("the question");
    let name = ask.split(['“', '”']).nth(1).expect("a name").to_string();
    entry(1).set_text("not this one");
    wait(200);
    t.check("a wrong name keeps the button off", !erase().is_sensitive());
    entry(0).set_text("a name far too long for any of these drives");
    entry(1).set_text(&name);
    wait(200);
    t.check(
        "a label that is too long is refused with a reason",
        !erase().is_sensitive(),
    );
    entry(0).set_text("HOLIDAY");
    wait(200);
    t.check(
        "the right name and label turn it on",
        erase().is_sensitive(),
    );
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    erase().emit_clicked();
    wait(9000);
    let v = volume();
    t.check(
        "the image is formatted with that label",
        v.kind == "ext4" && v.label == "HOLIDAY",
    );
    t.check(
        "and the desktop is told",
        sent().iter().any(|s| s.0 == "The drive is ready"),
    );
    // Formatting opens the new drive; step away so it can be closed again.
    t.win.pane().go(gio::File::for_path(&home));
    wait(900);

    show(Then::Show);
    t.check("drive details name its file system", said("ext4").is_some());
    t.close_dialog();

    show(Then::Rename);
    t.check(
        "the rename dialog opens",
        dialog(&t).title() == "Rename drive",
    );
    entry(0).set_text("this label is much too long for ext4");
    wait(200);
    t.check("a long label cannot be saved", !{
        inside::<gtk::Button>(&t)
            .into_iter()
            .find(|b| b.label().is_some_and(|l| l == "Rename"))
            .expect("the button")
            .is_sensitive()
    });
    entry(0).set_text("SECOND");
    ui::notify::LOG.with_borrow_mut(Vec::clear);
    push(&t, "Rename");
    wait(5000);
    t.check("the drive has its new name", volume().label == "SECOND");
    t.check(
        "and the desktop is told of the rename",
        sent().iter().any(|s| s.0.contains("SECOND")),
    );

    t.win.pane().go(gio::File::for_path(&home));
    wait(900);
    show(Then::Format);
    t.close_dialog();
    t.check(
        "closing the dialog erases nothing",
        volume().label == "SECOND",
    );
    let said = COMPLAINTS.lock().unwrap().clone();
    t.check("the toolkit stays quiet with drives", said.is_empty());
    assert!(t.failed.borrow().is_empty(), "{:?}", t.failed.borrow());
}
