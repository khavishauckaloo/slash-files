//! Copy, cut and paste that other file managers understand too.

use gtk::{gdk, gio, glib, prelude::*};
use std::cell::RefCell;
use std::collections::HashSet;

const GNOME: &str = "x-special/gnome-copied-files";

thread_local!(static CUT: RefCell<HashSet<String>> = RefCell::default());

pub fn is_cut(uri: &str) -> bool {
    CUT.with_borrow(|c| c.contains(uri))
}
pub fn clear_cut() {
    CUT.with_borrow_mut(HashSet::clear);
}

pub fn put(cb: &gdk::Clipboard, files: &[gio::File], cut: bool) {
    let uris: Vec<String> = files.iter().map(|f| f.uri().into()).collect();
    let text = files.iter().map(name_or_uri).collect::<Vec<_>>().join("\n");
    let special = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
    let p = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes(GNOME, &glib::Bytes::from_owned(special.into_bytes())),
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(files).to_value()),
        gdk::ContentProvider::for_value(&text.to_value()),
    ]);
    let _ = cb.set_content(Some(&p));
    CUT.with_borrow_mut(|c| {
        c.clear();
        if cut {
            c.extend(uris);
        }
    });
}

pub fn name_or_uri(f: &gio::File) -> String {
    f.path()
        .map_or_else(|| f.uri().into(), |p| p.display().to_string())
}

pub enum Pasted {
    Files(Vec<gio::File>, bool),
    Image(gdk::Texture),
    Text(String),
    Nothing,
}

pub async fn take(cb: &gdk::Clipboard) -> Pasted {
    let f = cb.formats();
    if f.contain_mime_type(GNOME) {
        if let Ok((s, _)) = cb.read_future(&[GNOME], glib::Priority::DEFAULT).await {
            let mut all = vec![];
            while let Ok(b) = s.read_bytes_future(64 << 10, glib::Priority::DEFAULT).await {
                if b.is_empty() {
                    break;
                }
                all.extend_from_slice(&b);
            }
            let (cut, files) = parse(&String::from_utf8_lossy(&all));
            if !files.is_empty() {
                return Pasted::Files(files, cut);
            }
        }
    }
    if f.contains_type(gdk::FileList::static_type()) {
        if let Ok(v) = cb
            .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
            .await
        {
            if let Ok(l) = v.get::<gdk::FileList>() {
                return Pasted::Files(l.files(), false);
            }
        }
    }
    if f.contains_type(gdk::Texture::static_type()) {
        if let Ok(Some(t)) = cb.read_texture_future().await {
            return Pasted::Image(t);
        }
    }
    match cb.read_text_future().await {
        Ok(Some(t)) if !t.is_empty() => Pasted::Text(t.into()),
        _ => Pasted::Nothing,
    }
}

fn parse(s: &str) -> (bool, Vec<gio::File>) {
    let mut l = s.trim_end_matches('\0').lines();
    let cut = l.next() == Some("cut");
    (
        cut,
        l.filter(|u| u.contains(":/"))
            .map(gio::File::for_uri)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use gtk::gio::prelude::FileExt;
    #[test]
    fn reads_what_nautilus_writes() {
        let (cut, f) = super::parse("cut\nfile:///a%20b\nfile:///c\0");
        assert!(cut && f.len() == 2 && f[0].path().unwrap() == std::path::Path::new("/a b"));
    }
}
