//! What a file is, for icons, filters and the Type column.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Sheet,
    Slides,
    Pdf,
    Code,
    Archive,
    Font,
    Disk,
    Program,
    #[default]
    Other,
}

impl Kind {
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::Image => "image",
            Kind::Video => "film",
            Kind::Audio => "music",
            Kind::Document | Kind::Pdf => "file-text",
            Kind::Sheet => "table",
            Kind::Slides => "presentation",
            Kind::Code => "file-code",
            Kind::Archive => "archive",
            Kind::Font => "type",
            Kind::Disk => "disc",
            Kind::Program => "square-terminal",
            Kind::Other => "file",
        }
    }
    /// Muted, from the same family as the Xorez Terminal colours.
    pub fn color(self) -> &'static str {
        match self {
            Kind::Folder => "#e5e7eb",
            Kind::Image => "#8fb0d6",
            Kind::Video => "#c79ac0",
            Kind::Audio => "#d6b97a",
            Kind::Pdf => "#dd8b7c",
            Kind::Document => "#a9c6e8",
            Kind::Sheet | Kind::Program => "#8fbf9f",
            Kind::Slides => "#eda294",
            Kind::Code => "#86c2c4",
            Kind::Archive => "#e8ce93",
            Kind::Font | Kind::Disk => "#c4c4c4",
            Kind::Other => "#a0a0a0",
        }
    }
}

pub const FILTERS: &[(&str, Kind)] = &[
    ("Folders", Kind::Folder),
    ("Images", Kind::Image),
    ("Videos", Kind::Video),
    ("Audio", Kind::Audio),
    ("PDF", Kind::Pdf),
    ("Documents", Kind::Document),
    ("Code", Kind::Code),
    ("Archives", Kind::Archive),
];

pub fn extension(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => base[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn by_name(name: &str) -> Kind {
    match extension(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tif" | "tiff"
        | "heic" | "heif" | "avif" | "xcf" | "psd" | "raw" | "cr2" | "nef" | "arw" | "dng"
        | "jxl" | "qoi" | "tga" => Kind::Image,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" | "flv" | "ogv"
        | "3gp" => Kind::Video,
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" | "aiff" | "mid" => {
            Kind::Audio
        }
        "pdf" => Kind::Pdf,
        "txt" | "md" | "markdown" | "rst" | "rtf" | "doc" | "docx" | "odt" | "epub" | "tex"
        | "log" | "pages" => Kind::Document,
        "xls" | "xlsx" | "ods" | "csv" | "tsv" => Kind::Sheet,
        "ppt" | "pptx" | "odp" => Kind::Slides,
        "rs" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "cc"
        | "go" | "java" | "kt" | "swift" | "rb" | "php" | "sh" | "bash" | "fish" | "zsh"
        | "html" | "htm" | "css" | "scss" | "json" | "toml" | "yaml" | "yml" | "xml" | "sql"
        | "lua" | "vue" | "svelte" | "qml" | "cs" | "r" | "pl" | "ini" | "conf" | "ipynb"
        | "diff" | "patch" | "nix" | "zig" | "dart" | "lock" => Kind::Code,
        "zip" | "tar" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "tbz2" | "zst" | "tzst" | "7z"
        | "rar" | "deb" | "rpm" | "jar" | "apk" | "cab" => Kind::Archive,
        "ttf" | "otf" | "woff" | "woff2" => Kind::Font,
        "iso" | "img" | "qcow2" | "vdi" | "vmdk" => Kind::Disk,
        "appimage" | "run" | "exe" | "desktop" | "flatpakref" => Kind::Program,
        _ => match name.rsplit('/').next().unwrap_or("") {
            "Makefile" | "Dockerfile" | "CMakeLists.txt" | "PKGBUILD" => Kind::Code,
            "README" | "LICENSE" | "NOTICE" | "AUTHORS" => Kind::Document,
            _ => Kind::Other,
        },
    }
}

/// The name decides; the detected type fills in when the name says nothing.
pub fn of(name: &str, mime: &str) -> Kind {
    match by_name(name) {
        Kind::Other => match mime {
            m if m.starts_with("image/") => Kind::Image,
            m if m.starts_with("video/") => Kind::Video,
            m if m.starts_with("audio/") => Kind::Audio,
            m if m.starts_with("font/") => Kind::Font,
            "application/x-executable"
            | "application/x-pie-executable"
            | "application/x-sharedlib" => Kind::Program,
            "application/x-shellscript"
            | "text/x-python"
            | "text/x-script"
            | "application/json" => Kind::Code,
            "application/pdf" => Kind::Pdf,
            m if m.starts_with("text/") => Kind::Document,
            _ => Kind::Other,
        },
        k => k,
    }
}
