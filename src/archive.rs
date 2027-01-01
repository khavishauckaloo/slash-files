//! Making, listing and unpacking archives.
//!
//! Unpacking goes to a hidden folder beside the target first. Entries that try
//! to leave it (`../`, absolute paths) are refused, and links are made last so
//! nothing can be written through them.

use crate::ops::{free_name, split_name, Control};
use gtk::{gio, prelude::*};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    TarGz,
    TarXz,
    TarZst,
    Tar,
}

pub const FORMATS: &[(Format, &str, &str)] = &[
    (Format::Zip, ".zip", "Opens everywhere"),
    (Format::SevenZ, ".7z", "Small, slower to make"),
    (Format::TarGz, ".tar.gz", "The Linux standard"),
    (Format::TarXz, ".tar.xz", "Smallest, slowest"),
    (Format::TarZst, ".tar.zst", "Small and very fast"),
    (Format::Tar, ".tar", "No compression"),
];

#[derive(Debug)]
pub enum Error {
    Password,
    Cancelled,
    Other(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Password => f.write_str("Needs a password"),
            Error::Cancelled => f.write_str("Cancelled"),
            Error::Other(s) => f.write_str(s),
        }
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Other(e.to_string())
    }
}
impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        use zip::result::ZipError as Z;
        match e {
            Z::InvalidPassword | Z::UnsupportedArchive(Z::PASSWORD_REQUIRED) => Error::Password,
            e => Error::Other(e.to_string()),
        }
    }
}
impl From<sevenz_rust2::Error> for Error {
    fn from(e: sevenz_rust2::Error) -> Self {
        use sevenz_rust2::Error as S;
        match e {
            S::PasswordRequired | S::MaybeBadPassword(_) => Error::Password,
            e => Error::Other(e.to_string()),
        }
    }
}
type Res<T> = Result<T, Error>;

fn kind(path: &Path) -> &'static str {
    let n = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    for (ends, k) in [
        (&[".tar.gz", ".tgz"][..], "tar.gz"),
        (&[".tar.xz", ".txz"], "tar.xz"),
        (&[".tar.bz2", ".tbz2", ".tbz"], "tar.bz2"),
        (&[".tar.zst", ".tzst"], "tar.zst"),
        (&[".tar"], "tar"),
        (&[".zip", ".jar", ".apk"], "zip"),
        (&[".7z"], "7z"),
        (&[".gz"], "gz"),
        (&[".xz"], "xz"),
        (&[".bz2"], "bz2"),
        (&[".zst"], "zst"),
        (&[".rar", ".deb", ".rpm", ".iso", ".cab"], "tool"),
    ] {
        if ends.iter().any(|e| n.ends_with(e)) {
            return k;
        }
    }
    ""
}

pub fn supported(path: &Path) -> bool {
    !kind(path).is_empty()
}

/// Copies while keeping the progress bar and the pause button working.
fn pump(r: &mut dyn Read, w: &mut dyn Write, ctl: &Control) -> io::Result<()> {
    let mut buf = vec![0; 128 << 10];
    loop {
        if !ctl.go() {
            return Err(io::Error::other("Cancelled"));
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        w.write_all(&buf[..n])?;
        ctl.update(|p| p.done_bytes += n as u64);
    }
}

struct Counted<'a, R> {
    r: R,
    ctl: &'a Control,
}
impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if !self.ctl.go() {
            return Err(io::Error::other("Cancelled"));
        }
        let n = self.r.read(b)?;
        self.ctl.update(|p| p.done_bytes += n as u64);
        Ok(n)
    }
}

// ---------------------------------------------------------------- creating

pub fn create(
    items: &[PathBuf],
    out: &Path,
    format: Format,
    password: Option<&str>,
    ctl: &Control,
) -> Res<()> {
    let dir = out
        .parent()
        .ok_or(Error::Other("No folder to write to".into()))?;
    if fs::symlink_metadata(out).is_ok() {
        return Err(Error::Other(
            "Something with this name is already there".into(),
        ));
    }
    let tmp = tempfile::Builder::new()
        .prefix(".~xorez-")
        .tempfile_in(dir)?;
    let mut list = vec![];
    for i in items {
        let base = i.parent().unwrap_or(Path::new("/"));
        collect(i, base, tmp.path(), &mut list, ctl)?;
    }
    {
        let w = BufWriter::with_capacity(256 << 10, tmp.as_file());
        match format {
            Format::Zip => make_zip(&list, w, password, ctl)?,
            Format::SevenZ => make_7z(&list, w, password, ctl)?,
            Format::Tar => make_tar(&list, w, ctl)?.flush()?,
            Format::TarGz => make_tar(
                &list,
                flate2::write::GzEncoder::new(w, Default::default()),
                ctl,
            )?
            .finish()?
            .flush()?,
            Format::TarXz => make_tar(&list, xz2::write::XzEncoder::new(w, 6), ctl)?
                .finish()?
                .flush()?,
            Format::TarZst => make_tar(&list, zstd::Encoder::new(w, 6)?, ctl)?
                .finish()?
                .flush()?,
        }
    }
    if ctl.cancelled() {
        return Err(Error::Cancelled);
    }
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    tmp.persist_noclobber(out).map_err(|e| e.error)?;
    Ok(())
}

struct Entry {
    path: PathBuf,
    name: String,
    meta: fs::Metadata,
}

fn collect(p: &Path, base: &Path, skip: &Path, out: &mut Vec<Entry>, ctl: &Control) -> Res<()> {
    if !ctl.go() {
        return Err(Error::Cancelled);
    }
    if p == skip {
        return Ok(());
    }
    let say = |e: io::Error| Error::Other(format!("{}: {e}", p.display()));
    let meta = fs::symlink_metadata(p).map_err(say)?;
    let t = meta.file_type();
    if !(t.is_dir() || t.is_file() || t.is_symlink()) {
        return Ok(()); // sockets and pipes have no contents to keep
    }
    let name = p
        .strip_prefix(base)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned();
    out.push(Entry {
        path: p.into(),
        name,
        meta,
    });
    if t.is_dir() {
        let mut v: Vec<_> = fs::read_dir(p)
            .map_err(say)?
            .flatten()
            .map(|e| e.path())
            .collect();
        v.sort();
        for c in v {
            collect(&c, base, skip, out, ctl)?;
        }
    }
    Ok(())
}

fn make_zip<W: Write + Seek>(list: &[Entry], w: W, pw: Option<&str>, ctl: &Control) -> Res<()> {
    let mut z = zip::ZipWriter::new(w);
    for e in list {
        ctl.update(|p| p.current = e.name.clone());
        let mut o = zip::write::SimpleFileOptions::default()
            .unix_permissions(e.meta.mode() & 0o777)
            .large_file(e.meta.len() > u32::MAX as u64 / 2);
        if let Some(t) = zip_time(e.meta.mtime()) {
            o = o.last_modified_time(t);
        }
        if let Some(p) = pw {
            o = o.with_aes_encryption(zip::AesMode::Aes256, p);
        }
        if e.meta.is_dir() {
            z.add_directory(format!("{}/", e.name), o)?;
        } else if e.meta.is_symlink() {
            z.add_symlink(&e.name, fs::read_link(&e.path)?.to_string_lossy(), o)?;
        } else {
            z.start_file(&e.name, o)?;
            pump(&mut File::open(&e.path)?, &mut z, ctl)?;
        }
    }
    z.finish()?.flush()?;
    Ok(())
}

fn zip_time(secs: i64) -> Option<zip::DateTime> {
    let d = gtk::glib::DateTime::from_unix_local(secs).ok()?;
    zip::DateTime::from_date_and_time(
        d.year() as u16,
        d.month() as u8,
        d.day_of_month() as u8,
        d.hour() as u8,
        d.minute() as u8,
        d.second() as u8,
    )
    .ok()
}

fn make_7z<W: Write + Seek>(list: &[Entry], w: W, pw: Option<&str>, ctl: &Control) -> Res<()> {
    use sevenz_rust2::{
        encoder_options::AesEncoderOptions, ArchiveEntry, ArchiveWriter, EncoderMethod,
    };
    let mut z = ArchiveWriter::new(w)?;
    if let Some(p) = pw {
        z.set_content_methods(vec![
            AesEncoderOptions::new(p.into()).into(),
            EncoderMethod::LZMA2.into(),
        ]);
        z.set_encrypt_header(true);
    }
    for e in list {
        ctl.update(|p| p.current = e.name.clone());
        let entry = ArchiveEntry::from_path(&e.path, e.name.clone());
        if e.meta.is_dir() {
            z.push_archive_entry::<&[u8]>(entry, None)?;
        } else if e.path.is_file() {
            // 7z has no portable links, so the file a link points to is stored.
            z.push_archive_entry(
                entry,
                Some(Counted {
                    r: File::open(&e.path)?,
                    ctl,
                }),
            )?;
        }
    }
    z.finish()?;
    Ok(())
}

fn make_tar<W: Write>(list: &[Entry], w: W, ctl: &Control) -> Res<W> {
    let mut t = tar::Builder::new(w);
    t.follow_symlinks(false);
    for e in list {
        ctl.update(|p| p.current = e.name.clone());
        if e.meta.is_file() {
            let mut h = tar::Header::new_gnu();
            h.set_metadata(&e.meta);
            // Exactly the size in the header, even if the file changes meanwhile.
            let r = Counted {
                r: File::open(&e.path)?.take(e.meta.len()),
                ctl,
            };
            t.append_data(&mut h, &e.name, r.chain(io::empty()))?;
        } else {
            t.append_path_with_name(&e.path, &e.name)?;
        }
    }
    Ok(t.into_inner()?)
}

// --------------------------------------------------------------- extracting

/// Returns what was made: the single item inside, or a folder named after the archive.
pub fn extract(path: &Path, dest: &Path, password: Option<&str>, ctl: &Control) -> Res<PathBuf> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    ctl.update(|p| {
        p.current = name.clone();
        p.total_bytes += fs::metadata(path).map_or(0, |m| m.len());
    });
    let tmp = tempfile::Builder::new()
        .prefix(".~xorez-")
        .tempdir_in(dest)?;
    let root = tmp.path().join("x");
    fs::create_dir(&root)?;
    let open = || -> io::Result<_> {
        Ok(BufReader::with_capacity(
            256 << 10,
            Counted {
                r: File::open(path)?,
                ctl,
            },
        ))
    };
    let stem = split_name(&name).0.to_string();
    let single = |r: &mut dyn Read| -> Res<()> {
        io::copy(r, &mut File::create(root.join(&stem))?)?;
        Ok(())
    };
    let r = match kind(path) {
        "zip" => un_zip(path, &root, password, ctl),
        "7z" => un_7z(path, &root, password, ctl),
        "tar" => un_tar(open()?, &root),
        "tar.gz" => un_tar(flate2::read::MultiGzDecoder::new(open()?), &root),
        "tar.xz" => un_tar(xz2::read::XzDecoder::new_multi_decoder(open()?), &root),
        "tar.bz2" => un_tar(bzip2::read::MultiBzDecoder::new(open()?), &root),
        "tar.zst" => un_tar(zstd::Decoder::new(open()?)?, &root),
        "gz" => single(&mut flate2::read::MultiGzDecoder::new(open()?)),
        "xz" => single(&mut xz2::read::XzDecoder::new_multi_decoder(open()?)),
        "bz2" => single(&mut bzip2::read::MultiBzDecoder::new(open()?)),
        "zst" => single(&mut zstd::Decoder::new(open()?)?),
        "tool" => un_tool(path, &root, ctl),
        _ => Err(Error::Other("Not an archive this app can open".into())),
    };
    if ctl.cancelled() {
        return Err(Error::Cancelled);
    }
    r?;

    let mut inner = fs::read_dir(&root)?.flatten().map(|e| e.path());
    let first = inner.next();
    let (from, want) = match (first, inner.next()) {
        (Some(p), None) => {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (p, n)
        }
        _ => (root.clone(), stem),
    };
    let is_dir = fs::symlink_metadata(&from)?.is_dir();
    if is_dir {
        // A folder has to be writable to be moved out of the temporary one.
        let m = fs::metadata(&from)?.permissions().mode();
        fs::set_permissions(&from, fs::Permissions::from_mode(m | 0o700))?;
    }
    let to = free_name(&gio::File::for_path(dest), &want, is_dir)
        .path()
        .unwrap();
    fs::rename(&from, &to)?;
    Ok(to)
}

/// `a/./b` is fine; anything absolute or climbing out is refused.
fn safe(root: &Path, name: &Path) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for c in name.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

fn unsafe_name(n: impl std::fmt::Display) -> Error {
    Error::Other(format!(
        "Refused: “{n}” would be written outside the folder"
    ))
}

fn un_zip(path: &Path, root: &Path, pw: Option<&str>, ctl: &Control) -> Res<()> {
    let mut z = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut links = vec![];
    let mut dirs = vec![];
    ctl.update(|p| p.total_bytes = 0);
    let mut total = 0;
    for i in 0..z.len() {
        total += z.by_index_raw(i)?.size();
    }
    ctl.update(|p| {
        p.total_bytes = total;
        p.done_bytes = 0;
    });
    for i in 0..z.len() {
        if !ctl.go() {
            return Err(Error::Cancelled);
        }
        let mut e = match pw {
            Some(p) if z.by_index_raw(i)?.encrypted() => z.by_index_decrypt(i, p.as_bytes())?,
            _ => z.by_index(i)?,
        };
        let name = e.name()?.into_owned();
        let out = safe(root, Path::new(&name)).ok_or_else(|| unsafe_name(&name))?;
        if out == root {
            continue;
        }
        if e.is_dir() {
            fs::create_dir_all(&out)?;
            dirs.push((out, e.unix_mode()));
            continue;
        }
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        if e.is_symlink() {
            let mut t = String::new();
            (&mut e).take(4096).read_to_string(&mut t)?;
            links.push((out, t));
            continue;
        }
        let mut f = BufWriter::new(File::create(&out)?);
        pump(&mut e, &mut f, ctl).map_err(|x| {
            // A wrong password can pass the first check and fail on the data.
            if pw.is_some() && x.kind() == io::ErrorKind::InvalidData {
                Error::Password
            } else {
                x.into()
            }
        })?;
        f.flush()?;
        let f = f.into_inner().map_err(|e| e.into_error())?;
        if let Some(m) = e.unix_mode() {
            f.set_permissions(fs::Permissions::from_mode((m & 0o777) | 0o600))?;
        }
        if let Some(t) = e.last_modified().and_then(|t| {
            gtk::glib::DateTime::from_local(
                t.year() as i32,
                t.month() as i32,
                t.day() as i32,
                t.hour() as i32,
                t.minute() as i32,
                t.second() as f64,
            )
            .ok()
        }) {
            let t =
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.to_unix().max(0) as u64);
            let _ = f.set_modified(t);
        }
    }
    for (l, t) in links {
        if link_stays_inside(root, &l, &t) {
            std::os::unix::fs::symlink(&t, &l)?;
        }
    }
    for (d, m) in dirs {
        if let Some(m) = m.filter(|m| m & 0o777 != 0) {
            let _ = fs::set_permissions(d, fs::Permissions::from_mode((m & 0o777) | 0o700));
        }
    }
    Ok(())
}

fn link_stays_inside(root: &Path, link: &Path, target: &str) -> bool {
    let mut depth = link
        .strip_prefix(root)
        .map_or(0, |p| p.components().count() as i32 - 1);
    for c in Path::new(target).components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

fn un_7z(path: &Path, root: &Path, pw: Option<&str>, ctl: &Control) -> Res<()> {
    let password = pw.map_or(sevenz_rust2::Password::empty(), Into::into);
    let bad = |e: sevenz_rust2::Error| {
        // A 7z cannot tell a wrong password from damaged data.
        if pw.is_some() && !matches!(e, sevenz_rust2::Error::Io(..)) {
            Error::Password
        } else {
            e.into()
        }
    };
    let mut z = sevenz_rust2::ArchiveReader::open(path, password).map_err(bad)?;
    let total = z.archive().files.iter().map(|f| f.size()).sum();
    ctl.update(|p| p.total_bytes = total);
    let mut fault = None;
    let r = z.for_each_entries(|e, r| {
        let mut one = || -> Res<()> {
            let out = safe(root, Path::new(e.name())).ok_or_else(|| unsafe_name(e.name()))?;
            if e.is_directory() {
                fs::create_dir_all(&out)?;
            } else {
                if let Some(p) = out.parent() {
                    fs::create_dir_all(p)?;
                }
                pump(r, &mut File::create(&out)?, ctl)?;
            }
            Ok(())
        };
        match one() {
            Ok(()) => Ok(true),
            Err(e) => {
                fault = Some(e);
                Ok(false)
            }
        }
    });
    if let Some(e) = fault {
        return Err(
            if pw.is_some()
                && !ctl.cancelled()
                && !matches!(&e, Error::Other(s) if s.starts_with("Refused"))
            {
                Error::Password
            } else {
                e
            },
        );
    }
    r.map_err(bad)
}

fn un_tar<R: Read>(r: R, root: &Path) -> Res<()> {
    let mut t = tar::Archive::new(r);
    t.set_preserve_mtime(true);
    let mut dirs = vec![];
    for e in t.entries()? {
        let mut e = e?;
        if e.header().entry_type().is_dir() {
            // Set folder permissions last, or a read-only one blocks its contents.
            dirs.push(e);
            continue;
        }
        let name = e.path()?.into_owned();
        if !e.unpack_in(root)? {
            return Err(unsafe_name(name.display()));
        }
    }
    for mut e in dirs {
        e.unpack_in(root)?;
    }
    Ok(())
}

/// RAR, DEB, ISO and friends need a program that knows them.
fn un_tool(path: &Path, root: &Path, ctl: &Control) -> Res<()> {
    let out = format!("-o{}", root.display());
    let tries: [(&str, Vec<&std::ffi::OsStr>); 3] = [
        (
            "7z",
            vec![
                "x".as_ref(),
                "-y".as_ref(),
                "-p".as_ref(),
                out.as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        ),
        (
            "bsdtar",
            vec![
                "-xf".as_ref(),
                path.as_os_str(),
                "-C".as_ref(),
                root.as_os_str(),
            ],
        ),
        (
            "unar",
            vec![
                "-q".as_ref(),
                "-f".as_ref(),
                "-D".as_ref(),
                "-o".as_ref(),
                root.as_os_str(),
                path.as_os_str(),
            ],
        ),
    ];
    let mut failed = None;
    for (tool, args) in tries {
        let c = std::process::Command::new(tool)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut c) = c else { continue };
        loop {
            if ctl.cancelled() {
                let _ = c.kill();
                let _ = c.wait();
                return Err(Error::Cancelled);
            }
            if let Some(s) = c.try_wait()? {
                if s.success() {
                    return Ok(());
                }
                // Another program may know this format. 7zip cannot read every RAR.
                failed.get_or_insert(tool);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    Err(Error::Other(match failed {
        Some(tool) => format!("{tool} could not open it"),
        None => "Install 7zip to open this kind of archive".into(),
    }))
}

/// Names and sizes, for the preview.
pub fn list(path: &Path, max: usize) -> Res<Vec<(String, u64)>> {
    fn tar_list<R: Read>(r: R, max: usize) -> Res<Vec<(String, u64)>> {
        let mut v = vec![];
        for e in tar::Archive::new(r).entries()?.take(max) {
            let e = e?;
            v.push((e.path()?.to_string_lossy().into_owned(), e.size()));
        }
        Ok(v)
    }
    let f = || File::open(path).map(BufReader::new);
    match kind(path) {
        "zip" => {
            let mut z = zip::ZipArchive::new(f()?)?;
            (0..z.len().min(max))
                .map(|i| {
                    let e = z.by_index_raw(i)?;
                    let n = e.name()?.into_owned();
                    Ok((n, e.size()))
                })
                .collect()
        }
        "7z" => {
            let a = sevenz_rust2::Archive::open(path)?;
            Ok(a.files
                .iter()
                .take(max)
                .map(|e| (e.name().to_string(), e.size()))
                .collect())
        }
        "tar" => tar_list(f()?, max),
        "tar.gz" => tar_list(flate2::read::MultiGzDecoder::new(f()?), max),
        "tar.xz" => tar_list(xz2::read::XzDecoder::new_multi_decoder(f()?), max),
        "tar.bz2" => tar_list(bzip2::read::MultiBzDecoder::new(f()?), max),
        "tar.zst" => tar_list(zstd::Decoder::new(f()?)?, max),
        _ => Err(Error::Other("No list for this kind of archive".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(d: &Path) -> PathBuf {
        let s = d.join("src/Projet été");
        fs::create_dir_all(s.join("empty")).unwrap();
        fs::write(s.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(s.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            s.join("data.bin"),
            (0..300_000u32).map(|i| (i * 7) as u8).collect::<Vec<_>>(),
        )
        .unwrap();
        std::os::unix::fs::symlink("run.sh", s.join("link")).unwrap();
        s
    }

    #[test]
    fn round_trips() {
        for (fmt, ext, _) in FORMATS {
            for pw in [None, Some("pâss word")] {
                if pw.is_some() && !matches!(fmt, Format::Zip | Format::SevenZ) {
                    continue;
                }
                let t = tempfile::tempdir().unwrap();
                let s = sample(t.path());
                let a = t.path().join(format!("a{ext}"));
                let ctl = Control::default();
                create(std::slice::from_ref(&s), &a, *fmt, pw, &ctl).unwrap();
                if pw.is_some() {
                    assert!(
                        matches!(extract(&a, t.path(), None, &ctl), Err(Error::Password)),
                        "{ext} no password"
                    );
                    assert!(
                        matches!(
                            extract(&a, t.path(), Some("no"), &ctl),
                            Err(Error::Password)
                        ),
                        "{ext} wrong"
                    );
                } else {
                    assert!(list(&a, 100).unwrap().len() >= 4, "{ext} list");
                }
                let out = extract(&a, t.path(), pw, &ctl).unwrap();
                assert_eq!(out, t.path().join("Projet été"), "{ext}");
                assert_eq!(
                    fs::read(out.join("data.bin")).unwrap(),
                    fs::read(s.join("data.bin")).unwrap()
                );
                assert!(out.join("empty").is_dir(), "{ext}");
                assert_eq!(
                    fs::read_to_string(out.join("link")).unwrap(),
                    "#!/bin/sh\necho hi\n",
                    "{ext}"
                );
                if *fmt != Format::SevenZ {
                    assert_eq!(
                        fs::metadata(out.join("run.sh")).unwrap().mode() & 0o777,
                        0o755,
                        "{ext}"
                    );
                }
                // Nothing temporary left behind, and a second go gets its own name.
                let again = extract(&a, t.path(), pw, &ctl).unwrap();
                assert_eq!(again, t.path().join("Projet été (2)"));
                assert!(fs::read_dir(t.path())
                    .unwrap()
                    .flatten()
                    .all(|e| !e.file_name().to_string_lossy().starts_with('.')));
            }
        }
    }

    #[test]
    fn refuses_to_write_outside() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("evil.zip");
        let mut z = zip::ZipWriter::new(File::create(&a).unwrap());
        z.start_file(
            "../../escaped.txt",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        let d = t.path().join("a/b");
        fs::create_dir_all(&d).unwrap();
        assert!(extract(&a, &d, None, &Control::default()).is_err());
        assert!(!t.path().join("escaped.txt").exists() && !t.path().join("a/escaped.txt").exists());
        assert!(!link_stays_inside(
            Path::new("/r"),
            Path::new("/r/a/l"),
            "../../etc/passwd"
        ));
        assert!(!link_stays_inside(
            Path::new("/r"),
            Path::new("/r/l"),
            "/etc/passwd"
        ));
        assert!(link_stays_inside(
            Path::new("/r"),
            Path::new("/r/a/l"),
            "../b"
        ));
    }

    #[test]
    fn several_roots_go_in_a_folder() {
        let t = tempfile::tempdir().unwrap();
        for n in ["1", "2"] {
            fs::write(t.path().join(n), n).unwrap();
        }
        let a = t.path().join("both.tar.gz");
        create(
            &[t.path().join("1"), t.path().join("2")],
            &a,
            Format::TarGz,
            None,
            &Control::default(),
        )
        .unwrap();
        let o = extract(&a, t.path(), None, &Control::default()).unwrap();
        assert_eq!(o, t.path().join("both"));
        assert!(o.join("1").exists() && o.join("2").exists());
    }
}
