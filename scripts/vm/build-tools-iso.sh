#!/usr/bin/env bash
# Build the disc the VM sees as its second CD: UTM's guest tools plus OUR Autounattend.xml.
#
# The stock guest tools disc carries UTM's own Autounattend.xml at its root. Windows Setup
# takes the first one it finds on any drive, so shipping a second disc with another copy
# would be a coin toss. One merged disc, with the stock file replaced, removes the choice.
#
# usage: build-tools-iso.sh <utm-guest-tools.iso> <autounattend.xml> <output.iso>
set -euo pipefail
[ $# -eq 3 ] || { sed -n '2,9p' "$0"; exit 2; }
SRC=$1; ANSWER=$2; OUT=$3
command -v mkisofs >/dev/null || { echo "mkisofs missing: brew install cdrtools" >&2; exit 1; }

WORK=$(mktemp -d); trap 'hdiutil detach "$MP" >/dev/null 2>&1 || true; rm -rf "$WORK"' EXIT
MP=$(hdiutil attach -readonly -nobrowse -noverify "$SRC" | grep -o '/Volumes/.*' | head -1)
[ -n "$MP" ] || { echo "could not mount $SRC" >&2; exit 1; }

cp -R "$MP"/. "$WORK"/
chmod -R u+w "$WORK"
cp "$ANSWER" "$WORK/Autounattend.xml"

mkisofs -quiet -J -R -V MACOZTOOLS -o "$OUT" "$WORK"
echo "built $OUT ($(du -h "$OUT" | cut -f1)), answer file: $(shasum -a 256 "$WORK/Autounattend.xml" | cut -c1-12)"
