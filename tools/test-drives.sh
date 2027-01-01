#!/usr/bin/env bash
# Formats a real disk image with every file system. Needs root and UDisks2.
# It only ever touches the loop device it makes itself.
set -euo pipefail
cd "$(dirname "$0")/.."
img="$(mktemp /tmp/xorez-drive.XXXX)"
truncate -s 400M "$img"
dev="$(losetup -Pf --show "$img")"
# -P gives the image real partition scanning, like a USB drive has.
trap 'umount "$dev"p* 2>/dev/null || true; losetup -d "$dev" || true; rm -f "$img"' EXIT
udevadm trigger "$dev"
udevadm settle
export XOREZ_TEST_LOOP="$dev"
cargo test --features loop-devices --target-dir "${DRIVES_TARGET:-target/drives}" formats_a_real_image -- --nocapture

# Disk images opened as drives: a plain one and an ISO.
if command -v xorriso >/dev/null; then
    images="$(mktemp -d)"
    mkdir "$images/in"
    echo hello >"$images/in/hello.txt"
    truncate -s 16M "$images/disk.img"
    mkfs.ext4 -q -d "$images/in" "$images/disk.img"
    xorriso -as mkisofs -quiet -V XOREZTEST -o "$images/disc.iso" "$images/in"
    XOREZ_TEST_IMAGES="$images" cargo test --features loop-devices --target-dir "${DRIVES_TARGET:-target/drives}" \
        opens_disk_images -- --nocapture
    rm -rf "$images"
else
    echo "Skipping the disk images: xorriso is missing."
fi

# The same drive through the dialogs, on a screen and in a home of its own.
for tool in xvfb-run dbus-run-session openbox xdotool; do
    command -v "$tool" >/dev/null || {
        echo "Skipping the dialogs: $tool is missing."
        exit 0
    }
done
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
home="$(mktemp -d)"
trap 'umount "$dev"p* 2>/dev/null || true; losetup -d "$dev" || true; rm -rf "$img" "$home"' EXIT
export HOME="$home" XOREZ_TEST_HOME="$home/files"
export LANG=C.UTF-8 GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none GDK_DEBUG=no-portals
unset XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME XDG_CACHE_HOME WAYLAND_DISPLAY
# shellcheck disable=SC2016  # expanded by the inner shell
timeout 600 xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session \
    bash -c 'openbox >/dev/null 2>&1 & sleep 1; "$@"' run \
    cargo test --features loop-devices --target-dir "${DRIVES_TARGET:-target/drives}" the_drive_dialogs -- --ignored --nocapture
