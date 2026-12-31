#!/usr/bin/env bash
# Shared by the other scripts, which set src.
# shellcheck disable=SC2034,SC2154
name="Slash Files"
slug="slash-files"
app_id="io.github.khavishauckaloo.SlashFiles"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$src/Cargo.toml" | head -n 1)"

# What the app uses while it runs. The package depends on all of it, and
# install.sh installs it too.
runtime=(
    fonts-liberation                      # the text
    gvfs gvfs-backends gvfs-fuse          # trash, phones and servers
    udisks2 polkitd                       # drives and disk images
    exfatprogs ntfs-3g dosfstools e2fsprogs  # formatting
    7zip libarchive-tools                 # rar, iso, deb and other archives
    poppler-utils ffmpegthumbnailer       # PDF and video thumbnails
    libgtk-4-media-gstreamer gstreamer1.0-plugins-good gstreamer1.0-libav  # playing media
    git                                   # marks on changed files
    xdg-utils                             # Show in folder
)

install_data() {  # data-directory program
    install -d "$1/applications"
    sed "s|^Exec=$slug|Exec=$2|" "$src/data/$app_id.desktop" > "$1/applications/$app_id.desktop"
    chmod 644 "$1/applications/$app_id.desktop"
    install -Dm644 "$src/data/$app_id.metainfo.xml" "$1/metainfo/$app_id.metainfo.xml"
    install -Dm644 "$src/data/$app_id.svg" "$1/icons/hicolor/scalable/apps/$app_id.svg"
    install -Dm644 "$src/data/icon-256.png" "$1/icons/hicolor/256x256/apps/$app_id.png"
}
