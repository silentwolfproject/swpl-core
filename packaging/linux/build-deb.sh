#!/usr/bin/env bash
# Build a Debian package (.deb) for SWPL.
#
# Usage: build-deb.sh <swpl-binary> <version> <deb-arch> <output.deb>
#   e.g. build-deb.sh target/release/swpl 0.1.0 amd64 dist/swpl_0.1.0_amd64.deb
#
# Layout installed by the package:
#   /usr/bin/swpl
#   /usr/share/swpl/stdlib/
#   /usr/share/doc/swpl/
set -eu

BIN="${1:?usage: build-deb.sh <swpl-binary> <version> <deb-arch> <output.deb>}"
VERSION="${2:?missing version}"
ARCH="${3:?missing deb architecture (amd64|arm64)}"
OUT="${4:?missing output .deb path}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PKG="$WORK/pkg"

mkdir -p "$PKG/usr/bin" "$PKG/usr/share/swpl" "$PKG/usr/share/doc/swpl" "$PKG/DEBIAN"
install -m 0755 "$BIN" "$PKG/usr/bin/swpl"
cp -r "$ROOT/stdlib" "$PKG/usr/share/swpl/stdlib"
cp "$ROOT/LICENSE" "$PKG/usr/share/doc/swpl/copyright"
cp "$ROOT/README.md" "$PKG/usr/share/doc/swpl/README.md" 2>/dev/null || true

cat > "$PKG/DEBIAN/control" <<EOF
Package: swpl
Version: $VERSION
Section: devel
Priority: optional
Architecture: $ARCH
Maintainer: silentwolfproject <335944964+silentwolfproject@users.noreply.github.com>
Homepage: https://github.com/silentwolfproject/swpl-core
Description: SWPL language compiler and runtime
 SWPL is a typed, Python-compatible programming language that compiles
 to native binaries. This package installs the swpl compiler/CLI and
 the SWPL standard library under /usr/share/swpl/stdlib.
License: MIT
EOF

mkdir -p "$(dirname "$OUT")"
dpkg-deb --build --root-owner-group "$PKG" "$OUT"
echo "Built $OUT"
