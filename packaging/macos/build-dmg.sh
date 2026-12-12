#!/usr/bin/env bash
# Build a macOS disk image (.dmg) containing a staged SWPL tree.
#
# Usage: build-dmg.sh <stage-dir> <volume-name> <output.dmg>
# The stage dir must contain bin/swpl and share/swpl/stdlib.
# macOS only (uses hdiutil).
set -eu

STAGE="${1:?usage: build-dmg.sh <stage-dir> <volume-name> <output.dmg>}"
VOLUME="${2:?missing volume name}"
OUT="${3:?missing output .dmg path}"

mkdir -p "$(dirname "$OUT")"
rm -f "$OUT"
hdiutil create -volname "$VOLUME" -srcfolder "$STAGE" -ov -format UDZO "$OUT"
echo "Built $OUT"
