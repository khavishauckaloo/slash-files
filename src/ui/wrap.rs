//! A row that starts a new line when it runs out of width, like words do.
//! libadwaita has one too, but only from 1.7.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, Orientation};

const GAP: i32 = 6;

/// Where each child goes: x, y, width, height. Also the height of it all.
fn places(w: &gtk::Widget, width: i32) -> (Vec<(gtk::Widget, [i32; 4])>, i32) {
    let (mut v, mut x, mut y, mut tall) = (vec![], 0, 0, 0);
    let mut next = w.first_child();
    while let Some(c) = next {
        next = c.next_sibling();
        if !c.should_layout() {
            continue;
        }
        let cw = c.measure(Orientation::Horizontal, -1).1.min(width);
        let ch = c.measure(Orientation::Vertical, cw).1;
        if x > 0 && x + cw > width {
            (x, y, tall) = (0, y + tall + GAP, 0);
        }
        v.push((c, [x, y, cw, ch]));
        x += cw + GAP;
        tall = tall.max(ch);
    }
    (v, y + tall)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Wrap;

    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "XorezWrap";
        type Type = super::Wrap;
        type ParentType = gtk::LayoutManager;
    }
    impl ObjectImpl for Wrap {}
    impl LayoutManagerImpl for Wrap {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, w: &gtk::Widget, way: Orientation, size: i32) -> (i32, i32, i32, i32) {
            if way == Orientation::Horizontal {
                let v = places(w, i32::MAX).0;
                let least = v.iter().map(|(_, p)| p[2]).max().unwrap_or(0);
                let most = v.last().map_or(0, |(_, p)| p[0] + p[2]);
                (least, most, -1, -1)
            } else {
                let h = places(w, if size < 0 { i32::MAX } else { size }).1;
                (h, h, -1, -1)
            }
        }
        fn allocate(&self, w: &gtk::Widget, width: i32, _: i32, _: i32) {
            for (c, [x, y, cw, ch]) in places(w, width).0 {
                c.size_allocate(&gtk::Allocation::new(x, y, cw, ch), -1);
            }
        }
    }
}

glib::wrapper! {
    pub struct Wrap(ObjectSubclass<imp::Wrap>) @extends gtk::LayoutManager;
}

pub fn row() -> gtk::Box {
    let b = gtk::Box::new(Orientation::Horizontal, 0);
    b.set_layout_manager(Some(glib::Object::new::<Wrap>()));
    b
}
