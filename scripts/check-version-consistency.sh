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
#   stdlib/**/*.swpl, examples/**/*.swpl   every "SWPL <version>" literal
#
# Historical files are intentionally out of scope: released CHANGELOG
# sections keep their original labels. Pre-public development notes are
# not shipped at all -- they live only in the maintainer's local archive
# (docs/development-history/, scripts/dev-history/, both gitignored) --
# so no historical document in the public tree carries a retired
# internal version label.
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
# LANGUAGE_SPEC must name the current version and no other vX.Y.Z label.
# (The previous static pattern 'v0\.[2-9]' could never pass on the 0.2.x
# line: it forbade the current version itself.)
forbid docs/LANGUAGE_SPEC.md '0\.7\.0-dev'
if [ -f docs/LANGUAGE_SPEC.md ]; then
  for label in $(grep -Eo 'v[0-9]+\.[0-9]+\.[0-9]+' docs/LANGUAGE_SPEC.md | sort -u); do
    if [ "$label" != "v$VERSION" ]; then
      echo "VERSION DRIFT: docs/LANGUAGE_SPEC.md contains stale label '$label' (expected v$VERSION)"
      FAILURES=$((FAILURES + 1))
    fi
  done
fi

# stdlib and examples embed the version string literally (the fallback
# in stdlib/platform.swpl and probe asserts that compare against it).
# Any "SWPL X.Y.Z" literal there must be the current version, or a
# probe assert silently goes stale and only fails at runtime (this is
# how "SWPL 0.1.0" survived the 0.2.x bumps in stdlib_misc_probe).
for f in $(grep -rlE 'SWPL [0-9]+\.[0-9]+\.[0-9]+' stdlib examples --include='*.swpl' 2>/dev/null); do
  # Labels contain a space ("SWPL 0.2.8"), so read them line-wise via a
  # herestring instead of word-splitting $(...) (which would compare
  # "SWPL" and "0.2.8" separately and always report drift).
  while IFS= read -r label; do
    [ -n "$label" ] || continue
    if [ "$label" != "SWPL $VERSION" ]; then
      echo "VERSION DRIFT: $f contains stale label '$label' (expected SWPL $VERSION)"
      FAILURES=$((FAILURES + 1))
    fi
  done <<< "$(grep -Eo 'SWPL [0-9]+\.[0-9]+\.[0-9]+' "$f" | sort -u)"
done

if [ "$FAILURES" -ne 0 ]; then
  echo "check-version-consistency: $FAILURES drift(s) against version $VERSION (Cargo.toml)"
  exit 1
fi
echo "check-version-consistency: all current-status documents agree on version $VERSION"
