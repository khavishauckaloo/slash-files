#!/usr/bin/env bash
# Run every test. The window tests get a virtual screen and an empty home folder,
# so your own files, windows and settings are not touched.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

for tool in xvfb-run dbus-run-session openbox xdotool; do
    command -v "$tool" >/dev/null || {
        echo "Missing $tool. Run: sudo apt install xvfb xauth dbus-daemon openbox xdotool"
        exit 2
    }
done

# Cargo keeps its files in the real home folder.
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
HOME="$(mktemp -d)"
trap 'rm -rf "$HOME"' EXIT
export HOME XOREZ_TEST_HOME="$HOME/files"
export LANG=C.UTF-8 GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none
# Without this, file choosers ask a desktop service the test screen does not have.
export GDK_DEBUG=no-portals
unset XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME XDG_CACHE_HOME WAYLAND_DISPLAY

failed=0
echo "== Files, settings and documentation"
cargo test --locked || failed=1

echo "== The window"
# shellcheck disable=SC2016  # expanded by the inner shell
timeout 600 xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session \
    bash -c 'openbox >/dev/null 2>&1 & sleep 1; "$@"' run \
    cargo test --locked -- --ignored --nocapture the_window || failed=1

[ "$failed" = 0 ] && echo "Everything passed." || echo "Something failed."
exit "$failed"
