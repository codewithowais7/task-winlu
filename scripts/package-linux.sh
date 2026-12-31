#!/usr/bin/env bash
# Packs dist/linux/taskdeck into dist/linux/taskdeck_<version>_<architecture>.deb. The package works
# on the Ubuntu it was built on and on newer ones.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."

bin=dist/linux/taskdeck
[[ -x $bin ]] || { echo "Run scripts/build-linux.sh first." >&2; exit 1; }
# A program needs the glibc it was built with, or a newer one. It can do without the "weak" parts.
glibc="$(LC_ALL=C readelf -VW $bin | sed -n 's/.*Name: GLIBC_\([0-9.]*\) *Flags: none.*/\1/p' | sort -V | tail -1)"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
root="$tmp/taskdeck"
share="$root/usr/share"
install -Dm755 $bin "$root/usr/bin/taskdeck"
install -Dm644 packaging/taskdeck.desktop "$share/applications/taskdeck.desktop"
install -Dm644 packaging/taskdeck.svg "$share/icons/hicolor/scalable/apps/taskdeck.svg"
install -Dm644 packaging/taskdeck.png "$share/icons/hicolor/256x256/apps/taskdeck.png" # for its own list, which reads no SVG
mkdir -p "$share/doc/taskdeck" "$root/DEBIAN"
{
    cat LICENSE
    printf '\n\nThe app includes the typeface Inter:\n\n'
    cat packaging/fonts/OFL.txt
} > "$share/doc/taskdeck/copyright"
cat > "$root/DEBIAN/control" <<EOF
Package: taskdeck
Version: $($bin --version | cut -d' ' -f2)
Architecture: $(dpkg --print-architecture)
Maintainer: Mohammad Owais <253234588+codewithowais7@users.noreply.github.com>
Homepage: https://github.com/codewithowais7/taskdeck
Section: utils
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libegl1, libfontconfig1, libgcc-s1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon-x11-0, libxkbcommon0, libxrender1
Recommends: pkexec, systemd, xdg-utils
Description: task manager with 24 hours of history
 Shows what is using the computer, now and over the last 24 hours: programs,
 processor, memory, disks, network and graphics cards. It can end programs,
 and it manages services and what starts with the desktop.
EOF
dpkg-deb --root-owner-group --build "$root" dist/linux
