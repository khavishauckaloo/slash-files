//! Drive details, naming and formatting through UDisks2.
//!
//! The rules that decide what may be erased are in `may_erase`. It works on a
//! plain copy of the system's drives, so tests can describe any layout. It runs
//! when the button is drawn and again right before the drive is touched.
//! When something is unknown the answer is no.

use gtk::gio::{self, prelude::*};
use gtk::glib::{variant::ObjectPath, Variant, VariantDict};
use std::path::{Path, PathBuf};

const BUS: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub path: String,
    pub name: String,
    pub serial: String,
    pub size: u64,
    pub bus: String,
    pub removable: bool,
    pub optical: bool,
    pub rotation: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub path: String,
    pub device: PathBuf,
    pub number: u64,
    pub drive: String,
    pub size: u64,
    pub read_only: bool,
    /// ext4, vfat, crypto_LUKS, LVM2_member...
    pub kind: String,
    pub label: String,
    pub uuid: String,
    pub mounts: Vec<PathBuf>,
    pub filesystem: bool,
    /// The drive this is a partition of.
    pub table: Option<String>,
    /// gpt or dos, when this holds partitions itself.
    pub table_kind: Option<String>,
    /// The locked volume this one was opened from.
    pub backing: Option<String>,
    pub swap_on: bool,
    /// The file behind a loop device, such as a disk image opened as a drive.
    pub image: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub drives: Vec<Drive>,
    pub blocks: Vec<Block>,
    /// Device numbers in use according to the kernel, with where.
    pub kernel_mounts: Vec<(u64, PathBuf)>,
    /// Device numbers used as swap.
    pub kernel_swaps: Vec<u64>,
}

/// What was shown to the person, compared again before erasing.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub block: String,
    pub device: PathBuf,
    pub size: u64,
    pub drive: Drive,
    pub name: String,
    pub whole: bool,
}

impl Snapshot {
    pub fn block(&self, path: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.path == path)
    }
    pub fn drive_of(&self, b: &Block) -> Option<&Drive> {
        let mut b = b;
        for _ in 0..8 {
            match b.backing.as_deref().and_then(|p| self.block(p)) {
                Some(p) => b = p,
                None => break,
            }
        }
        self.drives.iter().find(|d| d.path == b.drive)
    }
    /// The block for the whole drive, not one of its partitions.
    pub fn whole<'a>(&'a self, b: &'a Block) -> &'a Block {
        b.table.as_deref().and_then(|t| self.block(t)).unwrap_or(b)
    }
    pub fn partitions(&self, whole: &Block) -> Vec<&Block> {
        let mut v: Vec<_> = self
            .blocks
            .iter()
            .filter(|b| b.table.as_deref() == Some(whole.path.as_str()))
            .collect();
        v.sort_by(|a, b| {
            crate::ui::item::natural(&a.device.to_string_lossy(), &b.device.to_string_lossy())
        });
        v
    }
    pub fn by_device(&self, dev: &Path) -> Option<&Block> {
        let real = dev.canonicalize().unwrap_or_else(|_| dev.into());
        self.blocks
            .iter()
            .find(|b| b.device == real || b.device == dev)
    }
    /// The one mounted closest to a folder.
    pub fn by_folder(&self, dir: &Path) -> Option<&Block> {
        self.blocks
            .iter()
            .flat_map(|b| b.mounts.iter().map(move |m| (m, b)))
            .filter(|(m, _)| dir.starts_with(m))
            .max_by_key(|(m, _)| m.components().count())
            .map(|(_, b)| b)
    }
    /// Everything on a drive, including volumes opened from locked partitions.
    fn on_drive(&self, drive: &str) -> Vec<&Block> {
        self.blocks
            .iter()
            .filter(|b| self.drive_of(b).is_some_and(|d| d.path == drive))
            .collect()
    }
}

/// Places that removable drives are opened at.
fn is_media(p: &Path) -> bool {
    ["/media", "/run/media", "/mnt"]
        .iter()
        .any(|m| p.starts_with(m) && p != Path::new(m))
}

pub fn may_erase(s: &Snapshot, block: &str, whole: bool) -> Result<Target, String> {
    let no = |m: &str| Err(m.to_string());
    let Some(asked) = s.block(block) else {
        return no("This drive is gone");
    };
    let b = if whole { s.whole(asked) } else { asked };
    let Some(drive) = s.drive_of(b) else {
        return no("Only USB drives and memory cards can be formatted here");
    };
    if drive.optical {
        return no("Discs cannot be formatted here");
    }
    if !(drive.removable || matches!(drive.bus.as_str(), "usb" | "sdio")) {
        return no(
            "This drive is built in. Only USB drives and memory cards can be formatted here",
        );
    }
    if b.backing.is_some() {
        return no("Lock this volume first");
    }
    let all = s.on_drive(&drive.path);
    let system = |p: &Path| !is_media(p);
    for x in &all {
        if x.swap_on || s.kernel_swaps.contains(&x.number) {
            return no("Your system is using this drive as memory");
        }
        // Both UDisks2 and the kernel are asked. One of them saying so is enough.
        let kernel = s
            .kernel_mounts
            .iter()
            .filter(|(n, _)| *n == x.number)
            .map(|(_, p)| p);
        if x.mounts.iter().chain(kernel).any(|p| system(p)) {
            return no("Your system is running from this drive");
        }
        if x.kind.ends_with("_member") {
            return no("This drive is part of a larger volume");
        }
    }
    if b.size == 0 {
        return no("There is no card or disc inside");
    }
    if b.read_only || all.iter().any(|x| x.path == s.whole(b).path && x.read_only) {
        return no("This drive is write protected");
    }
    if !whole && b.table_kind.is_some() {
        return no("This drive has partitions. Erase the whole drive instead");
    }
    let name = [&b.label, &drive.name]
        .into_iter()
        .find(|n| !n.trim().is_empty());
    Ok(Target {
        block: b.path.clone(),
        device: b.device.clone(),
        size: b.size,
        name: if whole { None } else { name }
            .or(Some(&drive.name).filter(|n| !n.trim().is_empty()))
            .map_or("USB drive".into(), |n| n.trim().to_string()),
        drive: drive.clone(),
        whole,
    })
}

/// Is this still the drive that was agreed to?
pub fn recheck(s: &Snapshot, t: &Target) -> Result<(), String> {
    let now = may_erase(s, &t.block, t.whole)?;
    if now.drive == t.drive && now.size == t.size && now.device == t.device && now.block == t.block
    {
        Ok(())
    } else {
        Err("The drive changed since you opened this. Nothing was erased".into())
    }
}

pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub label_max: usize,
}
pub const KINDS: &[Kind] = &[
    Kind {
        id: "exfat",
        name: "exFAT",
        about: "Windows, Mac and Linux. Any file size",
        label_max: 11,
    },
    Kind {
        id: "vfat",
        name: "FAT32",
        about: "Almost everything, even old TVs. Files up to 4 GB",
        label_max: 11,
    },
    Kind {
        id: "ntfs",
        name: "NTFS",
        about: "Mainly Windows",
        label_max: 32,
    },
    Kind {
        id: "ext4",
        name: "ext4",
        about: "Linux only. Keeps permissions",
        label_max: 16,
    },
];

pub fn label_problem(kind: &str, label: &str) -> Option<String> {
    let max = KINDS
        .iter()
        .find(|k| k.id == kind)
        .map_or(11, |k| k.label_max);
    if label.len() > max {
        return Some(format!("Up to {max} letters"));
    }
    if label
        .chars()
        .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return Some("Only letters, numbers, spaces, - and _".into());
    }
    (kind == "vfat" && !label.is_ascii()).then(|| "FAT32 names cannot have accents".into())
}

pub fn bus_name(d: &Drive) -> &'static str {
    match d.bus.as_str() {
        "usb" => "USB",
        "sdio" => "Memory card",
        "" if d.rotation == 0 => "Built in, solid state",
        "" => "Built in",
        _ => "Other",
    }
}

// ------------------------------------------------------------------- UDisks2

fn call(path: &str, iface: &str, method: &str, args: Option<&Variant>) -> Result<Variant, String> {
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)
        .map_err(|_| "The system's drive service cannot be reached".to_string())?;
    bus.call_sync(
        Some(BUS),
        path,
        iface,
        method,
        args,
        None,
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        // Formatting takes as long as it takes.
        i32::MAX,
        gio::Cancellable::NONE,
    )
    .map_err(|e| {
        let m = e.message();
        if m.contains("NotAuthorized") {
            "You did not give permission".into()
        } else if m.contains("DeviceBusy") || m.contains("target is busy") {
            "Something is still using this drive. Close it and try again".into()
        } else {
            m.split_once(": ")
                .filter(|_| m.starts_with("GDBus.Error:"))
                .map_or(m, |(_, r)| r)
                .to_string()
        }
    })
}

fn bytes(v: &Variant) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let mut b: Vec<u8> = v.iter().filter_map(|x| x.get::<u8>()).collect();
    while b.last() == Some(&0) {
        b.pop();
    }
    std::ffi::OsString::from_vec(b).into()
}

pub fn snapshot() -> Result<Snapshot, String> {
    let r = call(
        ROOT,
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
    )?;
    let mut s = Snapshot::default();
    for obj in r.child_value(0).iter() {
        let path = obj.child_value(0).str().unwrap_or("").to_string();
        let ifaces = VariantDict::new(None);
        for i in obj.child_value(1).iter() {
            let name = i
                .child_value(0)
                .str()
                .unwrap_or("")
                .trim_start_matches("org.freedesktop.UDisks2.")
                .to_string();
            ifaces.insert_value(&name, &i.child_value(1));
        }
        let get = |iface: &str, prop: &str| {
            ifaces
                .lookup_value(iface, None)
                .and_then(|d| VariantDict::new(Some(&d)).lookup_value(prop, None))
        };
        let has = |iface: &str| ifaces.contains(iface);
        let text = |i: &str, p: &str| {
            get(i, p)
                .and_then(|v| v.str().map(String::from))
                .unwrap_or_default()
        };
        let flag = |i: &str, p: &str| get(i, p).and_then(|v| v.get::<bool>()).unwrap_or(false);
        let num = |i: &str, p: &str| get(i, p).and_then(|v| v.get::<u64>()).unwrap_or(0);
        let real = |p: String| Some(p).filter(|p| p.len() > 1);
        if has("Drive") {
            let name = format!(
                "{} {}",
                text("Drive", "Vendor").trim(),
                text("Drive", "Model").trim()
            );
            s.drives.push(Drive {
                path,
                name: name.trim().into(),
                serial: text("Drive", "Serial"),
                size: num("Drive", "Size"),
                bus: text("Drive", "ConnectionBus"),
                removable: flag("Drive", "MediaRemovable"),
                optical: flag("Drive", "Optical"),
                rotation: get("Drive", "RotationRate")
                    .and_then(|v| v.get::<i32>())
                    .unwrap_or(-1),
            });
        } else if has("Block") {
            #[allow(unused_mut)]
            let mut b = Block {
                device: get("Block", "Device")
                    .map(|v| bytes(&v))
                    .unwrap_or_default(),
                number: num("Block", "DeviceNumber"),
                drive: text("Block", "Drive"),
                size: num("Block", "Size"),
                read_only: flag("Block", "ReadOnly"),
                kind: text("Block", "IdType"),
                label: text("Block", "IdLabel"),
                uuid: text("Block", "IdUUID"),
                mounts: get("Filesystem", "MountPoints")
                    .map(|v| v.iter().map(|m| bytes(&m)).collect())
                    .unwrap_or_default(),
                filesystem: has("Filesystem"),
                table: real(text("Partition", "Table")),
                table_kind: has("PartitionTable").then(|| text("PartitionTable", "Type")),
                backing: real(text("Block", "CryptoBackingDevice")),
                swap_on: flag("Swapspace", "Active"),
                image: get("Loop", "BackingFile")
                    .map(|v| bytes(&v))
                    .filter(|p| !p.as_os_str().is_empty()),
                path,
            };
            // Only in test builds: disk images made by the tests stand in for USB sticks.
            #[cfg(feature = "loop-devices")]
            if let Some(n) = b
                .device
                .to_string_lossy()
                .strip_prefix("/dev/loop")
                .and_then(|n| n.split('p').next()?.parse::<u32>().ok())
            {
                b.drive = format!("/test/loop{n}");
                if b.table.is_none() && b.size > 0 {
                    s.drives.push(Drive {
                        path: b.drive.clone(),
                        name: "Test Stick".into(),
                        serial: format!("T{n}"),
                        size: b.size,
                        bus: "usb".into(),
                        removable: true,
                        ..Default::default()
                    });
                }
            }
            s.blocks.push(b);
        }
    }
    s.blocks
        .retain(|b| b.size > 0 || !b.drive.is_empty() && b.drive != "/");
    s.kernel_mounts = std::fs::read_to_string("/proc/self/mountinfo")
        .map(|t| parse_mounts(&t))
        .map_err(|e| e.to_string())?;
    s.kernel_swaps = std::fs::read_to_string("/proc/swaps")
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter_map(|l| std::fs::metadata(l.split_whitespace().next()?).ok())
        .map(|m| std::os::unix::fs::MetadataExt::rdev(&m))
        .filter(|n| *n != 0)
        .collect();
    Ok(s)
}

fn parse_mounts(t: &str) -> Vec<(u64, PathBuf)> {
    t.lines()
        .filter_map(|l| {
            let mut f = l.split(' ').skip(2);
            let (maj, min) = f.next()?.split_once(':')?;
            let at = f.nth(1)?.replace("\\040", " ");
            Some((
                libc::makedev(maj.parse().ok()?, min.parse().ok()?),
                at.into(),
            ))
        })
        .collect()
}

/// `Err` holds the name of the missing program.
pub fn can_format(kind: &str) -> Result<(), String> {
    let r = call(
        &format!("{ROOT}/Manager"),
        "org.freedesktop.UDisks2.Manager",
        "CanFormat",
        Some(&(kind,).to_variant()),
    )?;
    let v = r.child_value(0);
    if v.child_value(0).get::<bool>() == Some(true) {
        Ok(())
    } else {
        Err(match (kind, v.child_value(1).str().unwrap_or("")) {
            ("exfat", _) => "Install exfatprogs".into(),
            ("ntfs", _) => "Install ntfs-3g".into(),
            (_, m) => format!("Needs {m}"),
        })
    }
}

fn options() -> VariantDict {
    VariantDict::new(None)
}

fn unmount(b: &Block) -> Result<(), String> {
    for _ in &b.mounts {
        call(
            &b.path,
            "org.freedesktop.UDisks2.Filesystem",
            "Unmount",
            Some(&Variant::tuple_from_iter([options().end()])),
        )?;
    }
    Ok(())
}

pub fn mount(block: &str) -> Result<PathBuf, String> {
    let r = call(
        block,
        "org.freedesktop.UDisks2.Filesystem",
        "Mount",
        Some(&Variant::tuple_from_iter([options().end()])),
    )?;
    r.child_value(0)
        .str()
        .map(PathBuf::from)
        .ok_or("It could not be opened".into())
}

// ------------------------------------------------------------- disk images

/// Where the files are on an attached image: the whole of it, or one of its partitions.
pub fn image_volume<'a>(s: &'a Snapshot, attached: &str) -> Option<&'a Block> {
    let whole = s.block(attached)?;
    if whole.filesystem {
        return Some(whole);
    }
    let mut parts: Vec<&Block> = s.partitions(whole);
    parts.retain(|b| b.filesystem);
    parts.sort_by_key(|b| !matches!(b.kind.as_str(), "iso9660" | "udf"));
    parts.first().copied()
}

fn attach(file: &Path) -> Result<String, String> {
    let cannot = |e: &dyn std::fmt::Display| format!("The image cannot be read: {e}");
    let f = std::fs::File::open(file).map_err(|e| cannot(&e))?;
    let list = gio::UnixFDList::new();
    let index = list.append(&f).map_err(|e| cannot(&e))?;
    let how = options();
    how.insert("read-only", true);
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)
        .map_err(|_| "The system's drive service cannot be reached".to_string())?;
    let args =
        Variant::tuple_from_iter([gtk::glib::variant::Handle(index).to_variant(), how.end()]);
    let (r, _) = bus
        .call_with_unix_fd_list_sync(
            Some(BUS),
            &format!("{ROOT}/Manager"),
            "org.freedesktop.UDisks2.Manager",
            "LoopSetup",
            Some(&args),
            None,
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            i32::MAX,
            Some(&list),
            gio::Cancellable::NONE,
        )
        .map_err(|e| format!("The image could not be attached: {}", e.message()))?;
    r.child_value(0)
        .str()
        .map(String::from)
        .ok_or("The image could not be attached".into())
}

fn loop_call(attached: &str, method: &str, args: Vec<Variant>) {
    // Tidying up: nothing to tell anyone if it does not work.
    let _ = call(
        attached,
        "org.freedesktop.UDisks2.Loop",
        method,
        Some(&Variant::tuple_from_iter(args)),
    );
}

/// Opens a disk image as a read-only drive and returns the folder it is on.
pub fn open_image(file: &Path) -> Result<PathBuf, String> {
    let file = file.canonicalize().map_err(|e| e.to_string())?;
    let before = snapshot()?
        .blocks
        .into_iter()
        .find(|b| b.image.as_deref() == Some(file.as_path()))
        .map(|b| b.path);
    let new = before.is_none();
    let attached = match before {
        Some(p) => p,
        None => attach(&file)?,
    };
    let mut found = Err("There is nothing on this image that can be opened".to_string());
    // The system takes a moment to work out what is on it.
    for tries in 0..30 {
        let s = snapshot()?;
        // Partitions turn up one by one, so give the one with the files a chance.
        let ready = image_volume(&s, &attached).filter(|v| {
            tries >= 5 || v.table.is_none() || matches!(v.kind.as_str(), "iso9660" | "udf")
        });
        if let Some(v) = ready {
            found = match v.mounts.first() {
                Some(m) => Ok(m.clone()),
                None => mount(&v.path),
            };
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if new {
        match &found {
            // The device goes away by itself once the drive is ejected.
            Ok(_) => loop_call(
                &attached,
                "SetAutoclear",
                vec![true.to_variant(), options().end()],
            ),
            Err(_) => loop_call(&attached, "Delete", vec![options().end()]),
        }
    }
    found
}

/// Checks everything again, then erases. Returns the new volume.
pub fn format(t: &Target, kind: &str, label: &str, overwrite: bool) -> Result<String, String> {
    let before = snapshot()?;
    let r = erase(t, kind, label, overwrite);
    if r.is_err() {
        // Volumes that were closed for nothing are opened again.
        for b in before
            .blocks
            .iter()
            .filter(|b| b.drive == t.drive.path && !b.mounts.is_empty())
        {
            let _ = mount(&b.path);
        }
    }
    r
}

fn erase(t: &Target, kind: &str, label: &str, overwrite: bool) -> Result<String, String> {
    let s = snapshot()?;
    recheck(&s, t)?;
    if let Some(p) = label_problem(kind, label) {
        return Err(p);
    }
    let me = s.block(&t.block).ok_or("This drive is gone")?;
    let mut touched = vec![me];
    if t.whole {
        touched.extend(s.partitions(me));
    }
    // Volumes opened from a locked partition go first.
    for b in s.blocks.iter().filter(|b| {
        b.backing
            .as_deref()
            .is_some_and(|p| touched.iter().any(|t| t.path == p))
    }) {
        unmount(b)?;
        call(
            b.backing.as_deref().unwrap(),
            "org.freedesktop.UDisks2.Encrypted",
            "Lock",
            Some(&Variant::tuple_from_iter([options().end()])),
        )?;
    }
    for b in &touched {
        unmount(b)?;
    }
    // Unmounting can take a while, and drives can be swapped in the meantime.
    recheck(&snapshot()?, t)?;

    let o = options();
    o.insert("label", label);
    if kind == "ext4" {
        o.insert("take-ownership", true);
    }
    if !t.whole {
        o.insert("update-partition-type", true);
        if overwrite {
            o.insert("erase", "zero");
        }
        call(
            &t.block,
            "org.freedesktop.UDisks2.Block",
            "Format",
            Some(&Variant::tuple_from_iter([kind.to_variant(), o.end()])),
        )?;
        return Ok(t.block.clone());
    }
    let e = options();
    if overwrite {
        e.insert("erase", "zero");
    }
    // MBR is what TVs and car radios read, but it stops at 2 TB.
    let table = if t.size > 2 << 40 { "gpt" } else { "dos" };
    call(
        &t.block,
        "org.freedesktop.UDisks2.Block",
        "Format",
        Some(&Variant::tuple_from_iter([table.to_variant(), e.end()])),
    )?;
    o.insert("update-partition-type", true);
    let args = Variant::tuple_from_iter([
        (1u64 << 20).to_variant(),
        0u64.to_variant(),
        "".to_variant(),
        "".to_variant(),
        options().end(),
        kind.to_variant(),
        o.end(),
    ]);
    let r = call(
        &t.block,
        "org.freedesktop.UDisks2.PartitionTable",
        "CreatePartitionAndFormat",
        Some(&args),
    )?;
    r.child_value(0)
        .get::<ObjectPath>()
        .map(|p| p.as_str().to_string())
        .ok_or("The drive was erased but has no volume. Try again".into())
}

/// Names a volume. Most file systems have to be closed for that, so it is opened again after.
pub fn rename(block: &str, label: &str) -> Result<Option<PathBuf>, String> {
    let s = snapshot()?;
    let b = s.block(block).ok_or("This drive is gone")?;
    if let Some(p) = label_problem(&b.kind, label) {
        return Err(p);
    }
    if b.mounts.iter().any(|m| !is_media(m)) {
        return Err("Your system is running from this drive".into());
    }
    let open = !b.mounts.is_empty();
    unmount(b)?;
    let r = call(
        block,
        "org.freedesktop.UDisks2.Filesystem",
        "SetLabel",
        Some(&Variant::tuple_from_iter([
            label.to_variant(),
            options().end(),
        ])),
    );
    let at = if open { mount(block).ok() } else { None };
    r.map(|_| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(path: &str, bus: &str, removable: bool) -> Drive {
        Drive {
            path: path.into(),
            name: format!("Model {path}"),
            serial: "S1".into(),
            size: 1000,
            bus: bus.into(),
            removable,
            ..Default::default()
        }
    }
    fn block(path: &str, drive: &str, n: u64) -> Block {
        Block {
            path: path.into(),
            device: format!("/dev/{path}").into(),
            drive: drive.into(),
            number: n,
            size: 1000,
            ..Default::default()
        }
    }
    /// sda is built in and runs the system. sdb is a USB stick with one partition.
    fn usual() -> Snapshot {
        let mut a = block("sda", "A", 1);
        a.table_kind = Some("gpt".into());
        let mut a1 = block("sda1", "A", 2);
        a1.table = Some("sda".into());
        a1.mounts = vec!["/".into()];
        let mut b = block("sdb", "B", 3);
        b.table_kind = Some("dos".into());
        let mut b1 = block("sdb1", "B", 4);
        b1.table = Some("sdb".into());
        b1.label = "PHOTOS".into();
        b1.mounts = vec!["/media/k/PHOTOS".into()];
        Snapshot {
            drives: vec![drive("A", "", false), drive("B", "usb", true)],
            blocks: vec![a, a1, b, b1],
            kernel_mounts: vec![(2, "/".into()), (4, "/media/k/PHOTOS".into())],
            kernel_swaps: vec![],
        }
    }
    fn at<'a>(s: &'a mut Snapshot, p: &str) -> &'a mut Block {
        s.blocks.iter_mut().find(|b| b.path == p).unwrap()
    }
    fn refused(s: &Snapshot, p: &str) {
        for whole in [false, true] {
            assert!(may_erase(s, p, whole).is_err(), "{p} whole={whole}");
        }
    }

    #[test]
    fn the_part_of_an_image_with_the_files_is_picked() {
        let mut s = usual();
        assert!(image_volume(&s, "gone").is_none());
        assert!(image_volume(&s, "sdb").is_none());
        at(&mut s, "sdb1").filesystem = true;
        assert_eq!(image_volume(&s, "sdb").unwrap().path, "sdb1");
        // An installer image has a boot partition first; the files are what is wanted.
        let mut second = block("sdb2", "B", 9);
        second.table = Some("sdb".into());
        second.filesystem = true;
        second.kind = "iso9660".into();
        s.blocks.push(second);
        assert_eq!(image_volume(&s, "sdb").unwrap().path, "sdb2");
        at(&mut s, "sdb").filesystem = true;
        assert_eq!(image_volume(&s, "sdb").unwrap().path, "sdb");
    }

    #[test]
    fn a_usb_stick_is_fine() {
        let s = usual();
        let t = may_erase(&s, "sdb1", false).unwrap();
        assert_eq!((t.block.as_str(), t.name.as_str()), ("sdb1", "PHOTOS"));
        let t = may_erase(&s, "sdb1", true).unwrap();
        assert_eq!((t.block.as_str(), t.name.as_str()), ("sdb", "Model B"));
        assert!(
            may_erase(&s, "sdb", false).is_err(),
            "partitions need the whole drive option"
        );
    }

    #[test]
    fn built_in_drives_are_refused() {
        let mut s = usual();
        refused(&s, "sda");
        refused(&s, "sda1");
        at(&mut s, "sda1").mounts.clear();
        s.kernel_mounts.clear();
        refused(&s, "sda1"); // even when nothing on it is open
    }

    #[test]
    fn a_system_running_from_usb_is_refused() {
        for place in [
            "/",
            "/home",
            "/boot/efi",
            "/cdrom",
            "/var/lib/docker",
            "/media",
            "/mediafiles",
        ] {
            let mut s = usual();
            at(&mut s, "sdb1").mounts = vec!["/media/k/X".into(), place.into()];
            refused(&s, "sdb1");
            refused(&s, "sdb");
            // UDisks2 does not know, but the kernel does.
            let mut s = usual();
            at(&mut s, "sdb1").mounts.clear();
            s.kernel_mounts.push((4, place.into()));
            refused(&s, "sdb1");
        }
    }

    #[test]
    fn another_partition_on_the_same_stick_counts() {
        let mut s = usual();
        let mut b2 = block("sdb2", "B", 5);
        b2.table = Some("sdb".into());
        b2.mounts = vec!["/home".into()];
        s.blocks.push(b2);
        refused(&s, "sdb1");
    }

    #[test]
    fn swap_encryption_lvm_and_raid_are_refused() {
        let mut s = usual();
        at(&mut s, "sdb1").swap_on = true;
        refused(&s, "sdb1");
        let mut s = usual();
        s.kernel_swaps = vec![4];
        refused(&s, "sdb1");
        for k in ["LVM2_member", "linux_raid_member", "zfs_member"] {
            let mut s = usual();
            at(&mut s, "sdb1").kind = k.into();
            refused(&s, "sdb1");
        }
        // The system inside an encrypted partition on the stick.
        let mut s = usual();
        at(&mut s, "sdb1").mounts.clear();
        let mut open = block("dm-0", "/", 9);
        open.backing = Some("sdb1".into());
        open.mounts = vec!["/".into()];
        s.blocks.push(open);
        refused(&s, "sdb1");
        // An ordinary encrypted stick is fine, but not its opened inside.
        at(&mut s, "dm-0").mounts = vec!["/media/k/Secret".into()];
        assert!(may_erase(&s, "sdb1", false).is_ok());
        assert!(may_erase(&s, "dm-0", false).is_err());
    }

    #[test]
    fn unknown_empty_protected_and_optical_are_refused() {
        let mut s = usual();
        refused(&s, "nothing");
        at(&mut s, "sdb1").drive = "/".into();
        assert!(may_erase(&s, "sdb1", false).is_err());
        let mut s = usual();
        at(&mut s, "sdb").read_only = true;
        refused(&s, "sdb1");
        let mut s = usual();
        at(&mut s, "sdb1").size = 0;
        assert!(may_erase(&s, "sdb1", false).is_err());
        let mut s = usual();
        s.drives[1].optical = true;
        refused(&s, "sdb1");
    }

    #[test]
    fn a_swapped_drive_is_noticed() {
        let s = usual();
        let t = may_erase(&s, "sdb1", false).unwrap();
        assert!(recheck(&s, &t).is_ok());
        for change in [
            (|s: &mut Snapshot| s.drives[1].serial = "S2".into()) as fn(&mut Snapshot),
            |s| s.drives[1].size = 5,
            |s| s.drives[1].path = "C".into(),
            |s| at(s, "sdb1").size = 5,
            |s| at(s, "sdb1").device = "/dev/sdc1".into(),
            |s| at(s, "sdb1").mounts.push("/home".into()),
            |s| s.blocks.clear(),
        ] {
            let mut s = usual();
            change(&mut s);
            assert!(recheck(&s, &t).is_err());
        }
    }

    #[test]
    fn labels_and_mount_lines() {
        assert!(label_problem("vfat", "MY STICK").is_none());
        assert!(label_problem("vfat", "TWELVE CHARS").is_some());
        assert!(label_problem("vfat", "ÉTÉ").is_some());
        assert!(label_problem("exfat", "a/b").is_some());
        assert!(label_problem("ext4", "sixteen_chars_ok").is_none());
        let m = parse_mounts(
            "36 35 8:17 / /media/k/MY\\040STICK rw,nosuid shared:1 - vfat /dev/sdb1 rw\nbad line",
        );
        assert_eq!(
            m,
            [(libc::makedev(8, 17), PathBuf::from("/media/k/MY STICK"))]
        );
    }

    /// Needs root, UDisks2 and the two images that test-drives.sh makes.
    #[test]
    #[cfg(feature = "loop-devices")]
    fn opens_disk_images() {
        let Some(dir) = std::env::var_os("SLASH_TEST_IMAGES").map(PathBuf::from) else {
            return;
        };
        let attached = |file: &Path| {
            let s = snapshot().unwrap();
            let on = |b: &&Block| b.image.as_deref() == Some(file);
            s.blocks.iter().filter(on).count()
        };
        let eject = |file: &Path| {
            let s = snapshot().unwrap();
            let on = |b: &&Block| b.image.as_deref() == Some(file);
            unmount(s.blocks.iter().find(on).unwrap()).unwrap();
        };
        let settle = || std::thread::sleep(std::time::Duration::from_secs(1));

        let disk = dir.join("disk.img").canonicalize().unwrap();
        let at = open_image(&disk).unwrap();
        let read = std::fs::read_to_string(at.join("hello.txt")).unwrap();
        assert_eq!(read, "hello\n");
        assert!(std::fs::write(at.join("new"), "x").is_err(), "read only");
        assert_eq!(open_image(&disk).unwrap(), at, "not attached twice");
        assert_eq!(attached(&disk), 1);
        eject(&disk);
        settle();
        assert_eq!(attached(&disk), 0, "ejecting detaches it");

        // A real ISO. Where the kernel cannot read them, nothing may stay attached.
        let iso = dir.join("disc.iso").canonicalize().unwrap();
        match open_image(&iso) {
            Ok(at) => {
                assert!(at.join("hello.txt").is_file());
                eject(&iso);
                println!("     ISO opened and ejected");
            }
            Err(e) => println!("     ISO not mounted here: {e}"),
        }
        settle();
        assert_eq!(attached(&iso), 0);

        let junk = dir.join("junk.iso");
        std::fs::write(&junk, vec![0u8; 1 << 20]).unwrap();
        assert!(open_image(&junk).is_err());
        settle();
        assert_eq!(attached(&junk.canonicalize().unwrap()), 0);
    }

    /// Formats a real disk image. Run by tools/test-drives.sh, which makes it.
    #[test]
    #[cfg(feature = "loop-devices")]
    fn formats_a_real_image() {
        let Ok(dev) = std::env::var("SLASH_TEST_LOOP") else {
            panic!("run tools/test-drives.sh")
        };
        assert!(dev.starts_with("/dev/loop"));
        let find = || {
            snapshot()
                .unwrap()
                .by_device(Path::new(&dev))
                .unwrap()
                .path
                .clone()
        };
        for k in KINDS.iter().filter(|k| can_format(k.id).is_ok()) {
            for (whole, over) in [(true, false), (false, k.id == "vfat")] {
                let s = snapshot().unwrap();
                let base = find();
                let on = if whole {
                    base
                } else {
                    s.partitions(s.block(&base).unwrap())[0].path.clone()
                };
                let t = may_erase(&s, &on, whole).unwrap();
                let vol = format(&t, k.id, "TEST ONE", over)
                    .unwrap_or_else(|e| panic!("{} whole={whole}: {e}", k.id));
                let s = snapshot().unwrap();
                let b = s.block(&vol).unwrap();
                assert_eq!((b.kind.as_str(), b.label.as_str()), (k.id, "TEST ONE"));
                assert!(b.table.is_some());
                println!("{} whole={whole} formatted", k.id);
                let at = match mount(&vol) {
                    Ok(at) => at,
                    Err(e) if e.contains("not configured in kernel") => {
                        println!("{}: this kernel cannot open it, skipping the rest", k.id);
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                std::fs::write(at.join("hello.txt"), "hi").unwrap();
                let at = rename(&vol, "SECOND").unwrap().expect("opened again");
                assert_eq!(std::fs::read_to_string(at.join("hello.txt")).unwrap(), "hi");
                assert_eq!(snapshot().unwrap().block(&vol).unwrap().label, "SECOND");
                // A file still open stops it before anything is lost.
                let open = std::fs::File::open(at.join("hello.txt")).unwrap();
                let t = may_erase(&snapshot().unwrap(), &vol, false).unwrap();
                assert!(format(&t, k.id, "NO", false)
                    .unwrap_err()
                    .contains("still using"));
                assert_eq!(std::fs::read_to_string(at.join("hello.txt")).unwrap(), "hi");
                std::mem::drop(open);
            }
        }
    }
}
