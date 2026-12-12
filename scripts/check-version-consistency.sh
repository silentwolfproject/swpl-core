#!/usr/bin/env bash
# Version consistency gate.
#
# Single source of truth: [workspace.package] version in Cargo.toml
# (which is also what `swpl version` prints via CARGO_PKG_VERSION, and
# what a release tag `v<version>` is cut from). Every current-status
# document and release artifact below must agree with it, so a version
# bump is a single deliberate sweep instead of silent drift:
#
#   README.md                    "Version <version>" + install.sh URL
#   CHANGELOG.md                 "## [<version>]" released heading
#   SECURITY.md                  supported "<major>.<minor>.x" row
#   docs/ROADMAP.md              "from `v<version>`" SemVer statement
#   docs/LANGUAGE_SPEC.md        "implementation status: v<version>"
#   install.sh                   default SWPL_VERSION
#   packaging/windows/swpl.iss   default AppVersion
#
# Historical files are intentionally out of scope: released CHANGELOG
# sections and the pre-public notes (docs/RELEASE_NOTES_v0_*.md,
# docs/FOUNDATION_AUDIT_v0_5_6.md, docs/development-history/,
# scripts/check-dev*.sh) keep their original labels and carry (or, for
# the scripts, gain) a note that they predate public SemVer numbering.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [ -z "$VERSION" ]; then
  echo "VERSION DRIFT: no workspace version found in Cargo.toml"
  exit 1
fi
MAJOR_MINOR="$(printf '%s' "$VERSION" | cut -d. -f1,2)"

FAILURES=0
require() {
  # require <file> <literal text that must appear in it>
  if [ ! -f "$1" ] || ! grep -qF -- "$2" "$1"; then
    echo "VERSION DRIFT: $1 does not contain '$2' (expected version $VERSION)"
    FAILURES=$((FAILURES + 1))
  fi
}
forbid() {
  # forbid <file> <extended-regex that must not appear in it>
  if [ -f "$1" ] && grep -qE -- "$2" "$1"; then
    echo "VERSION DRIFT: $1 contains retired internal label matching '$2' (expected version $VERSION)"
    FAILURES=$((FAILURES + 1))
  fi
}

require README.md "<strong>Version $VERSION</strong>"
require README.md "swpl-core/v$VERSION/install.sh"
require CHANGELOG.md "## [$VERSION]"
require SECURITY.md "| $MAJOR_MINOR.x"
require SECURITY.md "| < $VERSION | No"
require docs/ROADMAP.md "from \`v$VERSION\`"
require docs/LANGUAGE_SPEC.md "implementation status: v$VERSION"
require install.sh "SWPL_VERSION:-$VERSION"
require packaging/windows/swpl.iss "#define AppVersion \"$VERSION\""
forbid docs/LANGUAGE_SPEC.md 'v0\.[2-9]|0\.7\.0-dev'

if [ "$FAILURES" -ne 0 ]; then
  echo "check-version-consistency: $FAILURES drift(s) against version $VERSION (Cargo.toml)"
  exit 1
fi
echo "check-version-consistency: all current-status documents agree on version $VERSION"
