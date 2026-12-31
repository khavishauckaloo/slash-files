#!/usr/bin/env bash
# Remove what install.sh created. Your settings, stars and tags stay unless you
# add --all.
set -euo pipefail

src="$(cd "$(dirname "$0")/.." && pwd)"
. "$src/scripts/lib.sh"
data="${XDG_DATA_HOME:-$HOME/.local/share}"

rm -f "$HOME/.local/bin/$slug" \
      "$data/applications/$app_id.desktop" \
      "$data/metainfo/$app_id.metainfo.xml" \
      "$data/icons/hicolor/scalable/apps/$app_id.svg" \
      "$data/icons/hicolor/256x256/apps/$app_id.png"
# Lets "Show in folder" start the app. Only removed if this app wrote it.
show="$data/dbus-1/services/org.freedesktop.FileManager1.service"
if grep -qs '^# Written by Slash Files' "$show"; then rm -f "$show"; fi
if [ "${1:-}" = "--all" ]; then
    config="${XDG_CONFIG_HOME:-$HOME/.config}/$slug"
    rm -f "$config/settings.json" "$data/$slug/marks.json"
    rmdir "$config" "$data/$slug" 2>/dev/null || true
fi
command -v update-desktop-database >/dev/null && update-desktop-database -q "$data/applications" || true
[ -d "$data/icons/hicolor" ] && touch "$data/icons/hicolor"
echo "Uninstalled."
