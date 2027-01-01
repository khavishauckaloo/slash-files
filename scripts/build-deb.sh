#!/usr/bin/env bash
# Builds dist/xorez-files_<version>_<arch>.deb
set -euo pipefail
cd "$(dirname "$0")/.."
src="$PWD"
. scripts/lib.sh
arch="$(dpkg --print-architecture)"
cargo build --release --locked
# Test builds treat disk images as USB sticks. One must never be packaged.
if [ "$(target/release/xorez-files --version)" != "xorez-files $version" ]; then
  echo "This is a test build" >&2
  exit 1
fi

root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
install -Dm755 target/release/xorez-files "$root/usr/bin/xorez-files"
install_data "$root/usr/share" xorez-files
install -Dm644 NOTICE "$root/usr/share/doc/xorez-files/copyright"
gzip -9n < data/third-party.txt | install -Dm644 /dev/stdin "$root/usr/share/doc/xorez-files/third-party.txt.gz"
gzip -9n < CHANGELOG.md | install -Dm644 /dev/stdin "$root/usr/share/doc/xorez-files/changelog.gz"

# Lets dpkg work out which library versions the program really needs.
work="$(mktemp -d)"
mkdir -p "$work/debian"
echo "Source: xorez-files" > "$work/debian/control"
libs="$(cd "$work" && dpkg-shlibdeps -O "$root/usr/bin/xorez-files" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')"
rm -rf "$work"
test -n "$libs"

printf -v helpers '%s, ' "${runtime[@]}"

mkdir -p "$root/DEBIAN" dist
cat > "$root/DEBIAN/control" <<CONTROL
Package: xorez-files
Replaces: slash-files
Conflicts: slash-files
Provides: slash-files
Version: $version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: Khavish Auckaloo <a.khavish.personal@gmail.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $libs, ${helpers%, }
Homepage: https://github.com/khavishauckaloo/xorez-files
Description: File manager for the Linux desktop
 Tabs, split view, search inside files, archives, a built-in terminal,
 previews, tags and undo, in one dark look.
CONTROL
dpkg-deb --root-owner-group --build "$root" "dist/xorez-files_${version}_${arch}.deb"
