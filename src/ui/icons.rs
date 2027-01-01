//! The app draws every icon itself, so none depend on the desktop's icon theme
//! or on an SVG loader being present.

use crate::kinds::Kind;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

thread_local! {
    static PATHS: RefCell<HashMap<&'static str, Vec<gsk::Path>>> = RefCell::default();
    static TEXT: gtk::Label = gtk::Label::new(None);
}

fn shapes(name: &str) -> Vec<gsk::Path> {
    PATHS.with_borrow_mut(|m| {
        if let Some(v) = m.get(name) {
            return v.clone();
        }
        let Some((key, d)) = crate::icons_data::ICONS.iter().find(|(n, _)| *n == name) else {
            debug_assert!(false, "no icon named {name}");
            return vec![];
        };
        let v: Vec<_> = d.iter().filter_map(|d| gsk::Path::parse(d).ok()).collect();
        m.insert(key, v.clone());
        v
    })
}

fn stroke_icon(
    s: &gtk::Snapshot,
    name: &str,
    x: f32,
    y: f32,
    size: f32,
    width: f32,
    c: &gdk::RGBA,
) {
    s.save();
    s.translate(&graphene::Point::new(x, y));
    s.scale(size / 24.0, size / 24.0);
    let st = gsk::Stroke::new(width);
    st.set_line_cap(gsk::LineCap::Round);
    st.set_line_join(gsk::LineJoin::Round);
    for p in shapes(name) {
        s.append_stroke(&p, &st, c);
    }
    s.restore();
}

pub fn rgba(s: &str) -> gdk::RGBA {
    gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::WHITE)
}

// ------------------------------------------------- line icons, coloured by CSS

mod line {
    use super::*;
    #[derive(Default)]
    pub struct LineIcon {
        pub name: RefCell<String>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for LineIcon {
        const NAME: &'static str = "XorezLineIcon";
        type Type = super::LineIcon;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }
    impl ObjectImpl for LineIcon {}
    impl PaintableImpl for LineIcon {
        fn intrinsic_width(&self) -> i32 {
            16
        }
        fn intrinsic_height(&self) -> i32 {
            16
        }
        fn snapshot(&self, s: &gdk::Snapshot, w: f64, h: f64) {
            self.snapshot_symbolic(s, w, h, &[rgba("#eeeeee")]);
        }
    }
    impl SymbolicPaintableImpl for LineIcon {
        fn snapshot_symbolic(&self, s: &gdk::Snapshot, w: f64, h: f64, colors: &[gdk::RGBA]) {
            let s = s.downcast_ref::<gtk::Snapshot>().unwrap();
            let size = w.min(h) as f32;
            let c = colors.first().copied().unwrap_or(gdk::RGBA::WHITE);
            let (x, y) = ((w as f32 - size) / 2.0, (h as f32 - size) / 2.0);
            stroke_icon(s, &self.name.borrow(), x, y, size, 1.8, &c);
        }
    }
}
glib::wrapper! {
    pub struct LineIcon(ObjectSubclass<line::LineIcon>) @implements gdk::Paintable, gtk::SymbolicPaintable;
}

pub fn paintable(name: &str) -> LineIcon {
    let o: LineIcon = glib::Object::new();
    o.imp().name.replace(name.into());
    o
}

pub fn image(name: &str) -> gtk::Image {
    let i = gtk::Image::from_paintable(Some(&paintable(name)));
    i.set_pixel_size(16);
    // Without this the icon would stretch to fill its button.
    i.set_halign(gtk::Align::Center);
    i.set_valign(gtk::Align::Center);
    i
}

pub fn button(name: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .child(&image(name))
        .tooltip_text(tip)
        .build();
    b.add_css_class("flat");
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

// ------------------------------------------------------- pictures of the files

#[derive(Clone, Default)]
pub struct Look {
    pub kind: Kind,
    pub ext: String,
    /// Drawn on special folders such as Downloads.
    pub glyph: Option<&'static str>,
    pub tint: Option<String>,
    pub link: bool,
    pub locked: bool,
    pub broken: bool,
    pub texture: Option<gdk::Texture>,
}

mod file {
    use super::*;
    #[derive(Default)]
    pub struct FileIcon {
        pub look: RefCell<Look>,
        pub side: Cell<i32>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for FileIcon {
        const NAME: &'static str = "XorezFileIcon";
        type Type = super::FileIcon;
        type Interfaces = (gdk::Paintable,);
    }
    impl ObjectImpl for FileIcon {}
    impl PaintableImpl for FileIcon {
        fn intrinsic_width(&self) -> i32 {
            self.side.get()
        }
        fn intrinsic_height(&self) -> i32 {
            self.side.get()
        }
        fn snapshot(&self, s: &gdk::Snapshot, w: f64, h: f64) {
            let s = s.downcast_ref::<gtk::Snapshot>().unwrap();
            let l = self.look.borrow();
            let side = w.min(h) as f32;
            s.save();
            s.translate(&graphene::Point::new(
                (w as f32 - side) / 2.0,
                (h as f32 - side) / 2.0,
            ));
            match &l.texture {
                Some(t) => picture(s, t, side, l.kind),
                None => {
                    s.save();
                    s.scale(side / 64.0, side / 64.0);
                    if l.kind == Kind::Folder {
                        folder(s, &l, side)
                    } else {
                        page(s, &l, side)
                    }
                    s.restore();
                }
            }
            if l.link || l.locked {
                let d = (side * 0.3).clamp(9.0, 26.0);
                let (x, y) = (side - d, side - d);
                let r = gsk::RoundedRect::from_rect(graphene::Rect::new(x, y, d, d), d / 2.0);
                s.push_rounded_clip(&r);
                s.append_color(&rgba("#131313"), r.bounds());
                s.pop();
                let name = if l.broken {
                    "x"
                } else if l.locked {
                    "lock"
                } else {
                    "arrow-up-right"
                };
                stroke_icon(
                    s,
                    name,
                    x + d * 0.18,
                    y + d * 0.18,
                    d * 0.64,
                    2.6,
                    &rgba(if l.broken { "#dd8b7c" } else { "#e5e7eb" }),
                );
            }
            s.restore();
        }
    }
}
glib::wrapper! {
    pub struct FileIcon(ObjectSubclass<file::FileIcon>) @implements gdk::Paintable;
}
impl FileIcon {
    pub fn new(look: Look, side: i32) -> Self {
        let o: Self = glib::Object::new();
        o.imp().look.replace(look);
        o.imp().side.set(side);
        o
    }
}

fn fill(s: &gtk::Snapshot, d: &str, c: &gdk::RGBA) {
    if let Ok(p) = gsk::Path::parse(d) {
        s.append_fill(&p, gsk::FillRule::Winding, c);
    }
}

fn mix(c: &gdk::RGBA, k: f32) -> gdk::RGBA {
    gdk::RGBA::new(c.red() * k, c.green() * k, c.blue() * k, 1.0)
}

fn folder(s: &gtk::Snapshot, l: &Look, side: f32) {
    let base = l.tint.as_deref().map_or(rgba("#cfd3da"), rgba);
    fill(s, "M5 17A5 5 0 0 1 10 12H23A5 5 0 0 1 26.6 13.5L30.2 17H54A5 5 0 0 1 59 22V48A5 5 0 0 1 54 53H10A5 5 0 0 1 5 48Z", &mix(&base, 0.62));
    if let Ok(p) = gsk::Path::parse(
        "M5 26A4 4 0 0 1 9 22H55A4 4 0 0 1 59 26V48A5 5 0 0 1 54 53H10A5 5 0 0 1 5 48Z",
    ) {
        s.push_fill(&p, gsk::FillRule::Winding);
        s.append_linear_gradient(
            &graphene::Rect::new(5.0, 22.0, 54.0, 31.0),
            &graphene::Point::new(32.0, 22.0),
            &graphene::Point::new(32.0, 53.0),
            &[
                gsk::ColorStop::new(0.0, mix(&base, 1.08)),
                gsk::ColorStop::new(1.0, mix(&base, 0.86)),
            ],
        );
        s.pop();
    }
    if let Some(g) = l.glyph.filter(|_| side >= 36.0) {
        stroke_icon(
            s,
            g,
            23.0,
            28.5,
            18.0,
            2.0,
            &gdk::RGBA::new(0.07, 0.07, 0.07, 0.62),
        );
    }
}

fn page(s: &gtk::Snapshot, l: &Look, side: f32) {
    let c = rgba(l.kind.color());
    let small = side < 40.0;
    let outline = "M12 9A5 5 0 0 1 17 4H37L52 19V55A5 5 0 0 1 47 60H17A5 5 0 0 1 12 55Z";
    fill(s, outline, &rgba("#262626"));
    if let Ok(p) = gsk::Path::parse(outline) {
        s.append_stroke(
            &p,
            &gsk::Stroke::new(if small { 3.0 } else { 1.4 }),
            &if small {
                mix(&c, 0.75)
            } else {
                rgba("#474747")
            },
        );
    }
    fill(
        s,
        "M37 4L52 19H41A4 4 0 0 1 37 15Z",
        &if small {
            mix(&c, 0.75)
        } else {
            rgba("#474747")
        },
    );
    if small {
        stroke_icon(s, l.kind.icon(), 19.0, 25.0, 26.0, 2.6, &c);
        return;
    }
    let label = !l.ext.is_empty() && l.ext.len() <= 5 && side >= 60.0;
    let (y, size) = if label { (21.0, 20.0) } else { (24.0, 24.0) };
    stroke_icon(s, l.kind.icon(), 32.0 - size / 2.0, y, size, 1.7, &c);
    if label {
        let lay = TEXT.with(|t| t.create_pango_layout(Some(&l.ext.to_uppercase())));
        let mut f = pango::FontDescription::from_string("Liberation Mono, monospace Bold");
        f.set_absolute_size(8.5 * pango::SCALE as f64);
        lay.set_font_description(Some(&f));
        let (w, _) = lay.pixel_size();
        s.save();
        s.translate(&graphene::Point::new(32.0 - w as f32 / 2.0, 46.0));
        s.append_layout(&lay, &c);
        s.restore();
    }
}

fn picture(s: &gtk::Snapshot, t: &gdk::Texture, side: f32, kind: Kind) {
    let (tw, th) = (t.width() as f32, t.height() as f32);
    // Tiny pictures such as icons keep their size instead of being blown up.
    let k = (side / tw.max(th)).min(2.0);
    let (w, h) = (tw * k, th * k);
    let r = graphene::Rect::new((side - w) / 2.0, (side - h) / 2.0, w, h);
    let round = gsk::RoundedRect::from_rect(r, (side * 0.05).clamp(2.0, 8.0).min(w.min(h) / 2.0));
    s.push_rounded_clip(&round);
    if kind == Kind::Pdf {
        s.append_color(&gdk::RGBA::WHITE, &r);
    }
    s.append_scaled_texture(t, gsk::ScalingFilter::Trilinear, &r);
    s.pop();
    if side >= 40.0 {
        s.append_border(&round, &[1.0; 4], &[gdk::RGBA::new(1.0, 1.0, 1.0, 0.10); 4]);
    }
    if matches!(kind, Kind::Video | Kind::Audio) && side >= 40.0 {
        let d = side * 0.26;
        let (x, y) = ((side - d) / 2.0, (side - d) / 2.0);
        let c = gsk::RoundedRect::from_rect(graphene::Rect::new(x, y, d, d), d / 2.0);
        s.push_rounded_clip(&c);
        s.append_color(&gdk::RGBA::new(0.07, 0.07, 0.07, 0.72), c.bounds());
        s.pop();
        let g = if kind == Kind::Video { "play" } else { "music" };
        stroke_icon(
            s,
            g,
            x + d * 0.25,
            y + d * 0.25,
            d * 0.5,
            2.2,
            &gdk::RGBA::WHITE,
        );
    }
}
