#!/usr/bin/env bash
# SWPL package manager + venv end-to-end test.
# Builds a throwaway library repo, installs it (copy and editable, from a
# path and via git+file://) into a fresh venv and into a prefix, runs a
# consumer program through the venv/prefix binaries from a foreign cwd,
# then uninstalls and checks that nothing is left behind.
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
SWPL="$ROOT/target/debug/swpl"
if [ ! -x "$SWPL" ]; then
  cargo build --quiet
fi
WORK="$(mktemp -d "${TMPDIR:-/tmp}/swpl-pm-test.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

fail() { echo "PM FAIL: $*" >&2; exit 1; }

mkdir -p "$WORK/mypkgdemo/subpkg" "$WORK/app"
cat > "$WORK/mypkgdemo/swpl.toml" <<'EOF'
[package]
name = "mypkgdemo"
version = "1.0.0"
EOF
cat > "$WORK/mypkgdemo/topmod.swpl" <<'EOF'
fn shout(text: str) -> str { return text + "!"; }
EOF
cat > "$WORK/mypkgdemo/subpkg/__init__.swpl" <<'EOF'
fn whisper(text: str) -> str { return text + "..."; }
EOF
cat > "$WORK/app/main.swpl" <<'EOF'
import topmod
import subpkg
fn main() -> int {
    print(topmod.shout("copy"))
    print(subpkg.whisper("editable"))
    return 0;
}
EOF
(cd "$WORK/mypkgdemo" && git init -q . && git add -A \
  && git -c user.email=t@t -c user.name=t commit -qm init && git tag v1) \
  || fail "cannot set up git fixture"

expect() {
  local desc="$1"; shift
  local out
  out="$("$@" 2>&1)" || fail "$desc (exit $?)"
  case "$out" in
    *"copy!"*"editable..."*) : ;;
    *) fail "$desc: unexpected output: $out" ;;
  esac
  echo "ok: $desc"
}

# --- venv ---
"$SWPL" venv "$WORK/venv" >/dev/null || fail "venv creation"
VSWPL="$WORK/venv/bin/swpl"
[ -x "$VSWPL" ] || fail "venv binary missing"
[ -f "$WORK/venv/swplvenv.cfg" ] || fail "swplvenv.cfg missing"
[ -f "$WORK/venv/bin/activate" ] || fail "activate script missing"

"$VSWPL" install "$WORK/mypkgdemo" >/dev/null || fail "venv copy install"
"$VSWPL" list | grep -q "mypkgdemo 1.0.0" || fail "venv list after copy install"
(cd /tmp && expect "run via venv binary (copy install, foreign cwd)" "$VSWPL" run "$WORK/app/main.swpl")

"$VSWPL" install -e "$WORK/mypkgdemo" >/dev/null || fail "venv editable install"
[ -f "$WORK/venv/lib/swpl/site-packages/topmod.pth" ] || fail "editable .pth missing"
(cd /tmp && expect "run via venv binary (editable install)" "$VSWPL" run "$WORK/app/main.swpl")

"$VSWPL" uninstall mypkgdemo >/dev/null || fail "venv uninstall"
"$VSWPL" list | grep -q "No packages installed" || fail "venv list after uninstall"
leftovers="$(find "$WORK/venv/lib/swpl/site-packages" -mindepth 1 | wc -l)"
[ "$leftovers" -eq 0 ] || fail "venv uninstall left $leftovers entries behind"

# --- git+file:// install into a second venv ---
"$SWPL" venv "$WORK/venv2" >/dev/null || fail "second venv creation"
VSWPL2="$WORK/venv2/bin/swpl"
"$VSWPL2" install "git+file://$WORK/mypkgdemo@v1#subdir=." >/dev/null || fail "git+file install"
(cd /tmp && expect "run via second venv (git+file install)" "$VSWPL2" run "$WORK/app/main.swpl")

# --- prefix install through the repo binary ---
"$SWPL" install --prefix "$WORK/prefix" "$WORK/mypkgdemo" >/dev/null || fail "prefix install"
(cd /tmp && expect "run with SWPL_PREFIX prefix install" env SWPL_PREFIX="$WORK/prefix" "$SWPL" run "$WORK/app/main.swpl")
"$SWPL" uninstall --prefix "$WORK/prefix" mypkgdemo >/dev/null || fail "prefix uninstall"
leftovers="$(find "$WORK/prefix/share/swpl/site-packages" -mindepth 1 | wc -l)"
[ "$leftovers" -eq 0 ] || fail "prefix uninstall left $leftovers entries behind"

# --- requirements file ---
printf -- "-e %s\n" "$WORK/mypkgdemo" > "$WORK/req.txt"
"$SWPL" install -r "$WORK/req.txt" --prefix "$WORK/prefix" >/dev/null || fail "requirements install"
"$SWPL" pip list --prefix "$WORK/prefix" | grep -q "mypkgdemo 1.0.0" || fail "requirements list (pip alias)"
"$SWPL" uninstall --prefix "$WORK/prefix" mypkgdemo >/dev/null || fail "requirements uninstall"

# --- init ---
"$SWPL" init "$WORK/newproj" >/dev/null || fail "init"
[ -f "$WORK/newproj/swpl.toml" ] || fail "init swpl.toml missing"
"$SWPL" run "$WORK/newproj/main.swpl" | grep -q "hello from SWPL" || fail "init project runs"

echo "PM_OK"
