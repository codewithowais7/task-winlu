#!/usr/bin/env bash
# Installs dist/linux/taskdeck for the current user. Usage: scripts/install-linux.sh [--remove]
set -euo pipefail
cd "$(dirname "$0")/.."

bin="$HOME/.local/bin/taskdeck"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
entry="$data/applications/taskdeck.desktop"
icon="$data/icons/hicolor/scalable/apps/taskdeck.svg"
small="$data/icons/hicolor/256x256/apps/taskdeck.png" # for its own list, which reads no SVG
if [[ "${1:-}" == "--remove" ]]; then
    rm -f "$bin" "$entry" "$icon" "$small"
    echo "Removed. Settings and history stay in ~/.config/taskdeck and $data/taskdeck."
    exit
fi
[[ -x dist/linux/taskdeck ]] || { echo "Run scripts/build-linux.sh first." >&2; exit 1; }
install -Dm755 dist/linux/taskdeck "$bin"
install -Dm644 packaging/taskdeck.svg "$icon"
install -Dm644 packaging/taskdeck.png "$small"
# An absolute path, because ~/.local/bin is not always on the desktop's PATH.
mkdir -p "$(dirname "$entry")"
sed "s|^Exec=.*|Exec=\"$bin\"|" packaging/taskdeck.desktop > "$entry"
echo "Installed. Open Taskdeck from the app menu."
