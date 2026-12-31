#!/usr/bin/env bash
# Prints the text of a release: how to install it, and its part of CHANGELOG.md. It fails when the
# tag is not the version in Cargo.toml or when CHANGELOG.md does not know it.
# Usage: scripts/release-notes.sh v0.1.0
set -euo pipefail
cd "$(dirname "$0")/.."

tag="$1"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
if [[ "$tag" != "v$version" ]]; then
    echo "The tag is $tag, but the version in Cargo.toml is $version." >&2
    exit 1
fi
changes="$(awk -v title="## $version" '/^## /{on = ($0 == title || index($0, title " ") == 1); next} on' CHANGELOG.md)"
if [[ ! "$changes" =~ [^[:space:]] ]]; then
    echo "CHANGELOG.md has no part for $version." >&2
    exit 1
fi

files="$(sed -n 's/^repository = "\(.*\)"$/\1/p' Cargo.toml)/releases/download/$tag"

cat <<EOF
## Install

- **Windows 11:** download [\`taskwinlu_${version}_windows.exe\`]($files/taskwinlu_${version}_windows.exe) and open it. There is nothing to install. The file is not signed, so Windows may warn at first: choose **More info**, then **Run anyway**. Edge may ask before that whether to keep the download: choose **Keep**, then **Keep anyway**.
- **Ubuntu 22.04 or newer:** download [\`taskwinlu_${version}_amd64.deb\`]($files/taskwinlu_${version}_amd64.deb), open a terminal in that folder and run \`sudo apt install ./taskwinlu_${version}_amd64.deb\`.

Both are for computers with a 64-bit Intel or AMD processor. [\`SHA256SUMS.txt\`]($files/SHA256SUMS.txt) has the checksums.

## What is new
${changes}
EOF
