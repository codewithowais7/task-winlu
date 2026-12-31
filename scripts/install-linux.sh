#!/usr/bin/env bash
# Installs dist/linux/taskwinlu for the current user. Usage: scripts/install-linux.sh [--remove]
set -euo pipefail
cd "$(dirname "$0")/.."

bin="$HOME/.local/bin/taskwinlu"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
entry="$data/applications/taskwinlu.desktop"
icon="$data/icons/hicolor/scalable/apps/taskwinlu.svg"
small="$data/icons/hicolor/256x256/apps/taskwinlu.png" # for its own list, which reads no SVG
if [[ "${1:-}" == "--remove" ]]; then
    if [[ -x "$bin" ]]; then "$bin" --shortcut off || true; fi
    rm -f "$bin" "$entry" "$icon" "$small"
    echo "Removed. Settings and history stay in ~/.config/taskwinlu and $data/taskwinlu."
    exit
fi
[[ -x dist/linux/taskwinlu ]] || { echo "Run scripts/build-linux.sh first." >&2; exit 1; }
install -Dm755 dist/linux/taskwinlu "$bin"
install -Dm644 packaging/taskwinlu.svg "$icon"
install -Dm644 packaging/taskwinlu.png "$small"
# An absolute path, because ~/.local/bin is not always on the desktop's PATH.
mkdir -p "$(dirname "$entry")"
sed "s|^Exec=.*|Exec=\"$bin\"|" packaging/taskwinlu.desktop > "$entry"
echo "Installed. Open Task Winlu from the app menu. After that, Ctrl+Shift+Esc opens it too."
