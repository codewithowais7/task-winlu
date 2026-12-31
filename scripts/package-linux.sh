#!/usr/bin/env bash
# Packs dist/linux/taskwinlu into dist/linux/taskwinlu_<version>_<architecture>.deb. The package works
# on the Ubuntu it was built on and on newer ones.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."

bin=dist/linux/taskwinlu
[[ -x $bin ]] || { echo "Run scripts/build-linux.sh first." >&2; exit 1; }
# A program needs the glibc it was built with, or a newer one. It can do without the "weak" parts.
glibc="$(LC_ALL=C readelf -VW $bin | sed -n 's/.*Name: GLIBC_\([0-9.]*\) *Flags: none.*/\1/p' | sort -V | tail -1)"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
root="$tmp/taskwinlu"
share="$root/usr/share"
install -Dm755 $bin "$root/usr/bin/taskwinlu"
install -Dm644 packaging/taskwinlu.desktop "$share/applications/taskwinlu.desktop"
install -Dm644 packaging/taskwinlu.svg "$share/icons/hicolor/scalable/apps/taskwinlu.svg"
install -Dm644 packaging/taskwinlu.png "$share/icons/hicolor/256x256/apps/taskwinlu.png" # for its own list, which reads no SVG
mkdir -p "$share/doc/taskwinlu" "$root/DEBIAN"
{ cat LICENSE; echo; cat packaging/third-party-licenses.txt; } > "$share/doc/taskwinlu/copyright"
cat > "$root/DEBIAN/control" <<EOF
Package: taskwinlu
Version: $($bin --version | cut -d' ' -f2)
Architecture: $(dpkg --print-architecture)
Maintainer: Mohammad Owais <253234588+codewithowais7@users.noreply.github.com>
Homepage: https://github.com/codewithowais7/task-winlu
Section: utils
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libegl1, libfontconfig1, libgcc-s1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon-x11-0, libxkbcommon0, libxrender1
Recommends: curl | wget, libglib2.0-bin, pkexec, systemd, xdg-utils
Description: task manager with 24 hours of history
 Shows what is using the computer, now and over the last 24 hours: programs,
 processor, memory, disks, network and graphics cards. It can end programs,
 and it manages services and what starts with the desktop.
EOF
dpkg-deb --root-owner-group --build "$root" dist/linux
