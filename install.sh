#!/usr/bin/env bash
# SWPL installer (POSIX).
#
# Downloads the prebuilt release archive for this platform when available;
# otherwise (or when run from a source checkout) builds from source with
# Cargo. Installs into ${SWPL_PREFIX:-~/.local}:
#
#   PREFIX/bin/swpl
#   PREFIX/share/swpl/stdlib/
#
# Overrides:
#   SWPL_PREFIX         install prefix (default: ~/.local)
#   SWPL_VERSION        release version to fetch (default: 0.1.0)
#   SWPL_RELEASE_BASE   base URL of the release assets
#                       (default: https://github.com/silentwolfproject/swpl-core/releases)
set -eu

PREFIX="${SWPL_PREFIX:-$HOME/.local}"
VERSION="${SWPL_VERSION:-0.1.0}"
BASE="${SWPL_RELEASE_BASE:-https://github.com/silentwolfproject/swpl-core/releases}"

os="$(uname -s 2>/dev/null || echo unknown)"
arch="$(uname -m 2>/dev/null || echo unknown)"
case "$os" in
  Linux*)
    # Termux exports TERMUX_VERSION and runs from a com.termux prefix.
    if [ -n "${TERMUX_VERSION:-}" ] || case "$PREFIX" in *com.termux*|*com.termux*) true;; *) false;; esac; then OS=android; else OS=linux; fi ;;
  Darwin*) OS=macos ;;
  *) echo "install.sh: unsupported OS '$os' (use install.ps1 on Windows)" >&2; exit 1 ;;
esac
case "$arch" in
  x86_64|amd64) ARCH=x86_64 ;;
  arm64|aarch64) ARCH=aarch64 ;;
  *) echo "install.sh: unsupported architecture '$arch'" >&2; exit 1 ;;
esac
TARGET="${OS}-${ARCH}"
ASSET="swpl-${VERSION}-${TARGET}.tar.gz"
URL="${BASE}/download/v${VERSION}/${ASSET}"
# Prebuilt archives are published only for these targets (release.yml matrix).
case "$TARGET" in
  linux-x86_64|macos-aarch64|android-aarch64) PREBUILT=yes ;;
  *) PREBUILT=no ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || echo .)"

install_tree() {
  local staged_bin="$1" staged_stdlib="$2"
  mkdir -p "$PREFIX/bin" "$PREFIX/share/swpl"
  cp "$staged_bin" "$PREFIX/bin/swpl"
  chmod +x "$PREFIX/bin/swpl"
  rm -rf "$PREFIX/share/swpl/stdlib"
  cp -r "$staged_stdlib" "$PREFIX/share/swpl/stdlib"
  echo "Installed SWPL ${VERSION} into ${PREFIX}"
}

if [ -f "$SCRIPT_DIR/Cargo.toml" ] && [ -d "$SCRIPT_DIR/stdlib" ]; then
  echo "Source checkout detected; building SWPL ${VERSION} with Cargo..." >&2
  (cd "$SCRIPT_DIR" && cargo build --release --quiet)
  install_tree "$SCRIPT_DIR/target/release/swpl" "$SCRIPT_DIR/stdlib"
else
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT
  if [ "$PREBUILT" != "yes" ]; then
    echo "install.sh: no prebuilt SWPL ${VERSION} archive is published for ${TARGET}" >&2
    echo "Build from source instead: git clone https://github.com/silentwolfproject/swpl-core && (cd swpl-core && cargo build --release) && copy target/release/swpl + stdlib/ into ${PREFIX}" >&2
    exit 1
  fi
  echo "Downloading ${URL}" >&2
  if curl -fsSL -o "$TMP/$ASSET" "$URL" 2>/dev/null || wget -q -O "$TMP/$ASSET" "$URL" 2>/dev/null; then
    # Verify SHA256 when the published checksum is available.
    if curl -fsSL -o "$TMP/$ASSET.sha256" "$URL.sha256" 2>/dev/null || wget -q -O "$TMP/$ASSET.sha256" "$URL.sha256" 2>/dev/null; then
      EXPECTED="$(awk '{print $1}' "$TMP/$ASSET.sha256")"
      if command -v sha256sum >/dev/null 2>&1; then ACTUAL="$(sha256sum "$TMP/$ASSET" | awk '{print $1}')"
      elif command -v shasum >/dev/null 2>&1; then ACTUAL="$(shasum -a 256 "$TMP/$ASSET" | awk '{print $1}')"
      else ACTUAL=""; fi
      if [ -n "$ACTUAL" ] && [ "$ACTUAL" != "$EXPECTED" ]; then
        echo "install.sh: SHA256 mismatch for ${ASSET} (expected ${EXPECTED}, got ${ACTUAL})" >&2; exit 1
      fi
    fi
    (cd "$TMP" && tar -xzf "$ASSET")
    # Current archives are flat (bin/, share/ at top level); tolerate the
    # older nested layout (swpl-VERSION-TARGET/bin/swpl) as well.
    if [ -f "$TMP/bin/swpl" ]; then
      install_tree "$TMP/bin/swpl" "$TMP/share/swpl/stdlib"
    else
      STAGE_DIR="$(find "$TMP" -maxdepth 2 -name swpl -path '*/bin/swpl' | head -1 | xargs -r dirname | xargs -r dirname)"
      [ -n "$STAGE_DIR" ] && [ -f "$STAGE_DIR/bin/swpl" ]
      install_tree "$STAGE_DIR/bin/swpl" "$STAGE_DIR/share/swpl/stdlib"
    fi
  else
    echo "install.sh: could not download ${URL}" >&2
    echo "Build from source instead: cargo build --release && copy target/release/swpl + stdlib/ into ${PREFIX}" >&2
    exit 1
  fi
fi

"$PREFIX/bin/swpl" version >/dev/null || { echo "install.sh: installed binary does not run" >&2; exit 1; }
case ":$PATH:" in
  *":$PREFIX/bin:"*) : ;;
  *) echo "Add ${PREFIX}/bin to your PATH, e.g.:" >&2
     echo "  export PATH=\"${PREFIX}/bin:\$PATH\"" >&2 ;;
esac
