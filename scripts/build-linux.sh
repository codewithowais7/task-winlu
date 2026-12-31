#!/usr/bin/env bash
# Checks, tests and builds Taskdeck. Usage: scripts/build-linux.sh [--install | --deb]
set -euo pipefail
cd "$(dirname "$0")/.."

for tool in cargo cc; do
    command -v "$tool" >/dev/null || {
        echo "'$tool' is missing. See 'Setup on Ubuntu' in README.md." >&2
        exit 1
    }
done
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
bin="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')/release/taskdeck"
mkdir -p dist/linux
install -m755 "$bin" dist/linux/taskdeck
echo "Built dist/linux/taskdeck ($(du -h dist/linux/taskdeck | cut -f1))"
if [[ "${1:-}" == "--install" ]]; then scripts/install-linux.sh; fi
if [[ "${1:-}" == "--deb" ]]; then scripts/package-linux.sh; fi
