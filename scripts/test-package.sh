#!/usr/bin/env bash
# Installs a package on a clean Ubuntu, opens the app and removes it again. This needs root and
# changes the system, so run it in a container such as ubuntu:24.04.
# Usage: scripts/test-package.sh <file.deb>
set -euo pipefail
deb="$(realpath "$1")"
export DEBIAN_FRONTEND=noninteractive

apt-get update -q
apt-get install -qy --no-install-recommends "$deb"

# The app opens most libraries by itself, so no tool notices when `Depends` forgets one.
# The one for NVIDIA cards comes with their driver.
known="$(ldconfig -p)"
missing=()
for lib in $(grep -aoE 'lib[A-Za-z0-9_-]+\.so\.[0-9]+' /usr/bin/taskwinlu | grep -v nvidia | sort -u); do
    [[ "$known" == *"$lib "* ]] || missing+=("$lib")
done
if ((${#missing[@]})); then
    echo "The package does not bring: ${missing[*]}" >&2
    exit 1
fi

if ! grep -q "eframe [0-9]" /usr/share/doc/taskwinlu/copyright; then
    echo "The package does not bring the licences." >&2
    exit 1
fi

# These bring libraries of their own, so they may only come now.
apt-get install -qy --no-install-recommends xvfb xauth x11-utils
xvfb-run -a bash -c '
    taskwinlu & app=$!
    for _ in {1..30}; do
        sleep 1
        xwininfo -name "Task Winlu" >/dev/null 2>&1 && break
    done
    sleep 3 # It must also stay open.
    xwininfo -name "Task Winlu" && kill $app
'

apt-get purge -qy taskwinlu
left="$(find /etc /usr /var -name '*taskwinlu*')"
if [[ "$left" ]]; then
    echo "Left behind: $left" >&2
    exit 1
fi
echo "The package works."
