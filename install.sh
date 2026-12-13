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
#   SWPL_PREFIX         install prefix (default: ~/.local; on Termux the
#                       $PREFIX environment prefix, whose bin/ is already
#                       on PATH like any other system toolchain)
#   SWPL_VERSION        release version to fetch (default: 0.1.0)
#   SWPL_RELEASE_BASE   base URL of the release assets
#                       (default: https://github.com/silentwolfproject/swpl-core/releases)
#   SWPL_NO_MODIFY_RC   set to skip adding PREFIX/bin to shell startup files
set -eu

VERSION="${SWPL_VERSION:-0.1.0}"
BASE="${SWPL_RELEASE_BASE:-https://github.com/silentwolfproject/swpl-core/releases}"
BASE="${BASE%/}"
case "$VERSION" in
  */*|*..*|"") echo "install.sh: invalid SWPL_VERSION '${VERSION}'" >&2; exit 1 ;;
esac

os="$(uname -s 2>/dev/null || echo unknown)"
arch="$(uname -m 2>/dev/null || echo unknown)"
# Termux detection must run before PREFIX (the install prefix) is derived:
# uname -o reports Android; TERMUX_VERSION and the com.termux $PREFIX/$HOME
# paths give it away even when uname -o is unavailable.
IS_TERMUX=no
if [ "$(uname -o 2>/dev/null || echo '')" = "Android" ]; then IS_TERMUX=yes; fi
if [ -n "${TERMUX_VERSION:-}" ]; then IS_TERMUX=yes; fi
case "${PREFIX:-}" in *com.termux*) IS_TERMUX=yes ;; esac
case "${HOME:-}" in *com.termux*) IS_TERMUX=yes ;; esac
case "$os" in
  Linux*)
    if [ "$IS_TERMUX" = yes ]; then OS=android; else OS=linux; fi ;;
  Darwin*) OS=macos ;;
  *) echo "install.sh: unsupported OS '$os' (use install.ps1 on Windows)" >&2; exit 1 ;;
esac
# Default install prefix. On Termux/Android use the environment's $PREFIX
# (…/files/usr): its bin/ is on PATH out of the box, so `swpl` works as a
# plain command exactly like python3. Everywhere else use ~/.local and
# persist bin/ onto PATH in the shell startup files (ensure_on_path).
if [ -n "${SWPL_PREFIX:-}" ]; then
  PREFIX="$SWPL_PREFIX"
elif [ "$OS" = android ] && [ -n "${PREFIX:-}" ]; then
  PREFIX="$PREFIX"
elif [ "$OS" = android ]; then
  case "${HOME:-}" in
    */home) PREFIX="${HOME%/home}/usr" ;;
    *) PREFIX="${HOME:-}/.local" ;;
  esac
else
  PREFIX="${HOME:-}/.local"
fi
case "$PREFIX" in
  ""|"/") echo "install.sh: refusing to install into an empty or root SWPL_PREFIX" >&2; exit 1 ;;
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
  [ -f "$staged_bin" ] || { echo "install.sh: staged binary missing: ${staged_bin}" >&2; exit 1; }
  [ -d "$staged_stdlib" ] || { echo "install.sh: staged stdlib missing: ${staged_stdlib}" >&2; exit 1; }
  if find "$staged_stdlib" -type l -print -quit | grep -q .; then
    echo "install.sh: staged stdlib contains a symbolic link; refusing to install" >&2; exit 1
  fi
  mkdir -p "$PREFIX/bin" "$PREFIX/share/swpl"
  cp "$staged_bin" "$PREFIX/bin/swpl"
  chmod +x "$PREFIX/bin/swpl"
  rm -rf "$PREFIX/share/swpl/stdlib"
  cp -r "$staged_stdlib" "$PREFIX/share/swpl/stdlib"
  echo "Installed SWPL ${VERSION} into ${PREFIX}"
}

download() {
  # download <url> <dest>
  curl -fsSL -o "$2" "$1" 2>/dev/null || wget -q -O "$2" "$1" 2>/dev/null
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | awk '{print tolower($1)}'
  else return 1; fi
}

_append_path_line() {
  # _append_path_line <rcfile> <line>: append <line> unless the install
  # prefix's bin/ directory is already mentioned in the file (idempotent
  # across reinstalls and upgrades).
  if [ -f "$1" ] && grep -Fq "$PREFIX/bin" "$1" 2>/dev/null; then
    return 0
  fi
  { printf '\n# Added by SWPL installer\n'; printf '%s\n' "$2"; } >> "$1" 2>/dev/null || {
    echo "install.sh: warning: could not update $1; add ${PREFIX}/bin to PATH manually" >&2
  }
}

ensure_on_path() {
  # After install, `swpl` must resolve as a plain PATH command in every new
  # shell, like python3. If PREFIX/bin is already on PATH (the Termux
  # default prefix is) there is nothing to persist. Otherwise append it to
  # the user's shell startup file(s) — both the interactive rc and the
  # login profile, so interactive non-login and login shells both see it.
  case ":${PATH:-}:" in
    *":$PREFIX/bin:"*)
      echo "install.sh: ${PREFIX}/bin is already on PATH" >&2
      return 0 ;;
  esac
  if [ -n "${SWPL_NO_MODIFY_RC:-}" ]; then
    echo "install.sh: ${PREFIX}/bin is not on PATH; add it with:" >&2
    echo "  export PATH=\"${PREFIX}/bin:\$PATH\"" >&2
    return 0
  fi
  if [ -z "${HOME:-}" ]; then
    echo "install.sh: HOME is unset; add ${PREFIX}/bin to PATH manually:" >&2
    echo "  export PATH=\"${PREFIX}/bin:\$PATH\"" >&2
    return 0
  fi
  local shell_name line zdir rc
  shell_name="$(basename "${SHELL:-sh}")"
  case "$shell_name" in
    fish)
      line="set -gx PATH \"$PREFIX/bin\" \$PATH # Added by SWPL installer"
      rc="${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"
      mkdir -p "$(dirname "$rc")" 2>/dev/null || true
      _append_path_line "$rc" "$line" ;;
    zsh)
      line="export PATH=\"$PREFIX/bin:\$PATH\" # Added by SWPL installer"
      zdir="${ZDOTDIR:-$HOME}"
      _append_path_line "$zdir/.zshrc" "$line"
      _append_path_line "$zdir/.zprofile" "$line" ;;
    bash)
      line="export PATH=\"$PREFIX/bin:\$PATH\" # Added by SWPL installer"
      _append_path_line "$HOME/.bashrc" "$line"
      _append_path_line "$HOME/.profile" "$line" ;;
    *)
      line="export PATH=\"$PREFIX/bin:\$PATH\" # Added by SWPL installer"
      _append_path_line "$HOME/.profile" "$line" ;;
  esac
  echo "install.sh: added ${PREFIX}/bin to your shell startup file(s)." >&2
  echo "Open a new terminal (or run: export PATH=\"${PREFIX}/bin:\$PATH\") to use `swpl`." >&2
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
  if download "$URL" "$TMP/$ASSET"; then
    # Verify SHA256 against the per-platform SHA256SUMS file that the
    # release publishes (SHA256SUMS-<target>.txt). Verification is
    # mandatory: without a trustworthy checksum we do not extract.
    SUMS_URL="${BASE}/download/v${VERSION}/SHA256SUMS-${TARGET}.txt"
    if ! download "$SUMS_URL" "$TMP/SHA256SUMS-${TARGET}.txt"; then
      echo "install.sh: could not download checksums from ${SUMS_URL}" >&2
      echo "Refusing to install an unverified archive." >&2; exit 1
    fi
    EXPECTED="$(awk -v a="$ASSET" '$2 == a || $2 == "*" a {print tolower($1); exit}' "$TMP/SHA256SUMS-${TARGET}.txt")"
    case "$EXPECTED" in
      *[!0-9a-f]*|"") echo "install.sh: no valid SHA256 entry for ${ASSET} in SHA256SUMS-${TARGET}.txt" >&2; exit 1 ;;
    esac
    [ "${#EXPECTED}" -eq 64 ] || { echo "install.sh: malformed SHA256 entry for ${ASSET}" >&2; exit 1; }
    ACTUAL="$(sha256_of "$TMP/$ASSET")" || { echo "install.sh: no SHA256 tool (sha256sum/shasum) available; refusing to install unverified" >&2; exit 1; }
    if [ "$ACTUAL" != "$EXPECTED" ]; then
      echo "install.sh: SHA256 mismatch for ${ASSET} (expected ${EXPECTED}, got ${ACTUAL})" >&2; exit 1
    fi
    echo "install.sh: SHA256 verified for ${ASSET}" >&2
    # Validate the archive member list before extracting anything:
    # no absolute paths, no '..' traversal, no symlinks/hardlinks.
    if ! tar -tzf "$TMP/$ASSET" > "$TMP/members.txt" 2>/dev/null; then
      echo "install.sh: downloaded file is not a readable tar.gz archive" >&2; exit 1
    fi
    while IFS= read -r member; do
      case "$member" in
        /*|../*|*/../*|..|*/..) echo "install.sh: unsafe archive member path '${member}'; refusing to extract" >&2; exit 1 ;;
      esac
    done < "$TMP/members.txt"
    if tar -tvzf "$TMP/$ASSET" 2>/dev/null | awk 'substr($0,1,1) == "l" || substr($0,1,1) == "h" {bad=1} END {exit bad ? 1 : 0}'; then
      : # no links
    else
      echo "install.sh: archive contains symbolic/hard links; refusing to extract" >&2; exit 1
    fi
    (cd "$TMP" && tar --no-same-owner -xzf "$ASSET")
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
ensure_on_path
