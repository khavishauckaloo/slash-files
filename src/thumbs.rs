//! Thumbnails: made on two worker threads, kept in the folder every Linux
//! desktop shares (`~/.cache/thumbnails`), with recent ones held in memory.

use gtk::{gdk, glib};
use image::ImageDecoder;
use md5::{Digest, Md5};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

const SIDE: u32 = 256;
const KEEP: usize = 500;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Pixels {
    pub fn texture(self) -> gdk::Texture {
        let bytes = glib::Bytes::from_owned(self.rgba);
        gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            self.width as usize * 4,
        )
        .into()
    }
}

struct Request {
    path: PathBuf,
    mtime: i64,
    reply: async_channel::Sender<Option<Pixels>>,
}
type Queue = Arc<(Mutex<VecDeque<Request>>, Condvar)>;

static QUEUE: LazyLock<Queue> = LazyLock::new(|| {
    let q: Queue = Default::default();
    for _ in 0..2 {
        let q = q.clone();
        std::thread::spawn(move || loop {
            let r = {
                let mut g = q.0.lock().unwrap();
                loop {
                    // Newest first: what is on screen now matters most.
                    match g.pop_back() {
                        Some(r) => break r,
                        None => g = q.1.wait(g).unwrap(),
                    }
                }
            };
            if r.reply.is_closed() {
                continue; // scrolled past already
            }
            // A damaged file must not take the worker down with it.
            let made = std::panic::catch_unwind(|| thumbnail(&r.path, r.mtime)).unwrap_or(None);
            let _ = r.reply.try_send(made);
        });
    }
    q
});

#[derive(Default)]
struct Cache {
    map: HashMap<(PathBuf, i64), Option<gdk::Texture>>,
    order: VecDeque<(PathBuf, i64)>,
}
thread_local!(static CACHE: RefCell<Cache> = RefCell::default());

pub fn cached(path: &Path, mtime: i64) -> Option<Option<gdk::Texture>> {
    CACHE.with_borrow(|c| c.map.get(&(path.into(), mtime)).cloned())
}

pub async fn load(path: PathBuf, mtime: i64) -> Option<gdk::Texture> {
    if let Some(t) = cached(&path, mtime) {
        return t;
    }
    let (tx, rx) = async_channel::bounded(1);
    QUEUE.0.lock().unwrap().push_back(Request {
        path: path.clone(),
        mtime,
        reply: tx,
    });
    QUEUE.1.notify_one();
    let t = rx.recv().await.ok()?.map(Pixels::texture);
    CACHE.with_borrow_mut(|c| {
        let k = (path, mtime);
        if c.map.insert(k.clone(), t.clone()).is_none() {
            c.order.push_back(k);
        }
        while c.order.len() > KEEP {
            if let Some(k) = c.order.pop_front() {
                c.map.remove(&k);
            }
        }
    });
    t
}

pub fn wanted(kind: crate::kinds::Kind) -> bool {
    use crate::kinds::Kind::*;
    matches!(kind, Image | Video | Pdf | Audio)
}

fn cache_file(path: &Path) -> Option<PathBuf> {
    let uri = gtk::gio::prelude::FileExt::uri(&gtk::gio::File::for_path(path));
    let hex: String = Md5::digest(uri.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(
        glib::user_cache_dir()
            .join("thumbnails/large")
            .join(format!("{hex}.png")),
    )
}

fn thumbnail(path: &Path, mtime: i64) -> Option<Pixels> {
    let cache = cache_file(path)?;
    if path.starts_with(glib::user_cache_dir().join("thumbnails")) {
        return decode(path, SIDE);
    }
    if let Some(p) = read_cached(&cache, mtime) {
        return Some(p);
    }
    let p = render(path, SIDE)?;
    let _ = write_cached(&cache, path, mtime, &p);
    Some(p)
}

fn read_cached(p: &Path, mtime: i64) -> Option<Pixels> {
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).ok()?));
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info().ok()?;
    let ok = r
        .info()
        .uncompressed_latin1_text
        .iter()
        .any(|t| t.keyword == "Thumb::MTime" && t.text.parse() == Ok(mtime));
    if !ok || r.info().width > 1024 || r.info().height > 1024 {
        return None;
    }
    let (width, height) = (r.info().width, r.info().height);
    let mut buf = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut buf).ok()?;
    let rgba = match i.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        _ => return None,
    };
    (rgba.len() == (width * height * 4) as usize).then_some(Pixels {
        width,
        height,
        rgba,
    })
}

fn write_cached(file: &Path, path: &Path, mtime: i64, p: &Pixels) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = file.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let tmp = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o600))
        .tempfile_in(dir)?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(tmp.as_file()), p.width, p.height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let uri = gtk::gio::prelude::FileExt::uri(&gtk::gio::File::for_path(path));
    e.add_text_chunk("Thumb::URI".into(), uri.into())?;
    e.add_text_chunk("Thumb::MTime".into(), mtime.to_string())?;
    let mut w = e.write_header()?;
    w.write_image_data(&p.rgba)?;
    w.finish()?;
    tmp.persist(file).map_err(|e| e.error)?;
    Ok(())
}

/// A picture of any supported file, no larger than `side` on its long edge.
pub fn render(path: &Path, side: u32) -> Option<Pixels> {
    use crate::kinds::{extension, Kind};
    match crate::kinds::by_name(&path.to_string_lossy()) {
        Kind::Image if extension(&path.to_string_lossy()) == "svg" => svg(path, side),
        Kind::Pdf => tool(path, side, "pdftoppm", |c, out| {
            c.args([
                "-png",
                "-singlefile",
                "-f",
                "1",
                "-scale-to",
                &side.to_string(),
            ])
            .arg(path)
            .arg(out.with_extension(""));
        }),
        Kind::Video => tool(path, side, "ffmpegthumbnailer", |c, out| {
            c.args(["-s", &side.to_string(), "-i"])
                .arg(path)
                .arg("-o")
                .arg(out);
        })
        .or_else(|| {
            tool(path, side, "ffmpeg", |c, out| {
                c.args(["-v", "error", "-nostdin", "-ss", "1", "-i"])
                    .arg(path)
                    .args(["-frames:v", "1", "-y"])
                    .arg(out);
            })
        }),
        Kind::Audio => cover(path, side),
        _ => decode(path, side),
    }
}

fn fit(img: image::DynamicImage, side: u32) -> Pixels {
    let img = if img.width().max(img.height()) > side {
        img.thumbnail(side, side)
    } else {
        img
    };
    let i = img.into_rgba8();
    Pixels {
        width: i.width(),
        height: i.height(),
        rgba: i.into_raw(),
    }
}

fn decode(path: &Path, side: u32) -> Option<Pixels> {
    let mut r = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(700 << 20);
    r.limits(limits);
    let mut d = r.into_decoder().ok()?;
    let turn = d.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(d).ok()?;
    if img.width().max(img.height()) > side {
        img = img.thumbnail(side, side);
    }
    if let Some(t) = turn {
        img.apply_orientation(t);
    }
    Some(fit(img, side))
}

fn svg(path: &Path, side: u32) -> Option<Pixels> {
    use resvg::{tiny_skia, usvg};
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut d = usvg::fontdb::Database::new();
        d.load_system_fonts();
        Arc::new(d)
    });
    if std::fs::metadata(path).ok()?.len() > 20 << 20 {
        return None;
    }
    let opt = usvg::Options {
        fontdb: FONTS.clone(),
        resources_dir: None,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&std::fs::read(path).ok()?, &opt).ok()?;
    let s = tree.size();
    let k = side as f32 / s.width().max(s.height());
    let (w, h) = (
        (s.width() * k).ceil().max(1.0) as u32,
        (s.height() * k).ceil().max(1.0) as u32,
    );
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(k, k),
        &mut pm.as_mut(),
    );
    let rgba = pm
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(Pixels {
        width: w,
        height: h,
        rgba,
    })
}

fn tool(
    path: &Path,
    side: u32,
    name: &str,
    args: impl Fn(&mut std::process::Command, &Path),
) -> Option<Pixels> {
    if !path.is_absolute() {
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let out = dir.path().join("t.png");
    let mut c = std::process::Command::new(name);
    args(&mut c, &out);
    let mut child = c
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed().as_secs() > 15 {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    decode(&out, side)
}

fn cover(path: &Path, side: u32) -> Option<Pixels> {
    use lofty::prelude::*;
    let f = lofty::read_from_path(path).ok()?;
    let pic = f
        .primary_tag()
        .or(f.first_tag())?
        .pictures()
        .first()?
        .data()
        .to_vec();
    Some(fit(image::load_from_memory(&pic).ok()?, side))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_and_survives_bad_files() {
        let t = tempfile::tempdir().unwrap();
        let p = |n: &str| t.path().join(n);
        image::RgbImage::from_pixel(1000, 500, image::Rgb([9, 9, 9]))
            .save(p("a.png"))
            .unwrap();
        let r = render(&p("a.png"), 256).unwrap();
        assert_eq!((r.width, r.height), (256, 128));
        std::fs::write(p("a.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20" fill="red"/></svg>"#).unwrap();
        let r = render(&p("a.svg"), 100).unwrap();
        assert_eq!(
            (r.width, r.height, &r.rgba[..4]),
            (50, 100, &[255, 0, 0, 255][..])
        );
        for n in ["b.png", "b.jpg", "b.svg", "b.pdf", "b.mp3", "b.mp4"] {
            std::fs::write(p(n), "not really").unwrap();
            assert!(render(&p(n), 256).is_none(), "{n}");
        }
        let px = render(&p("a.png"), 256).unwrap();
        write_cached(&p("c.png"), &p("a.png"), 77, &px).unwrap();
        assert!(read_cached(&p("c.png"), 77).is_some() && read_cached(&p("c.png"), 78).is_none());
    }
}
