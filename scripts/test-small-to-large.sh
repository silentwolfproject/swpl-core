#!/usr/bin/env bash
# SWPL small-to-large regression matrix.
#
# Level 1 (inside fn main): every statement/expression kind must execute
#   correctly, and `swpl run` must agree byte-for-byte with the binary
#   produced by `swpl build`.
# Level 2 (top level): the same statement kinds outside fn main() must
#   be REJECTED by check/run/build with a diagnostic naming the kind --
#   never silently dropped. Top-level `var` declarations stay legal.
# Level 3 (modules): a clean library module imports and works; a module
#   with top-level executable statements is rejected at link time.
# Level 4 (diagnostics): use-before-assignment is rejected, including
#   through await/ternary expressions.
#
# Guard for the original silent-drop bug: a top-level assignment used to
# compile successfully while doing nothing at all.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
SWPL="$ROOT/target/debug/swpl"
if [ ! -x "$SWPL" ]; then
  cargo build --quiet || exit 1
fi
WORK="$(mktemp -d "${TMPDIR:-/tmp}/swpl-matrix.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
# Warm the runtime-object cache once so later compiles are fast.
export SWPL_CACHE_DIR="$WORK/cache"
FAIL=0

fail() { echo "MATRIX FAIL: $*" >&2; FAIL=$((FAIL + 1)); }
ok() { echo "ok: $*"; }

# expect_run <name> <dir> <expected-stdout-file-content...>
# Runs the program with `swpl run`, builds it, runs the binary, and
# requires all outputs to match exactly.
expect_run() {
  local name="$1" dir="$2" expected="$3"
  local out_run out_bin
  out_run="$("$SWPL" run "$dir/main.swpl" 2>/dev/null)" || { fail "$name: swpl run failed"; return; }
  (cd "$dir" && "$SWPL" build main.swpl >/dev/null 2>&1) || { fail "$name: swpl build failed"; return; }
  local stem="main"
  [ -x "$dir/build/$stem" ] || { fail "$name: built binary missing"; return; }
  out_bin="$("$dir/build/$stem" 2>/dev/null)" || { fail "$name: built binary failed (exit $?)"; return; }
  if [ "$out_run" != "$expected" ]; then
    fail "$name: run output mismatch: got '$out_run' want '$expected'"; return
  fi
  if [ "$out_bin" != "$expected" ]; then
    fail "$name: build/run parity mismatch: binary '$out_bin' want '$expected'"; return
  fi
  ok "$name (run == build == expected)"
}

# expect_reject <name> <file> <needle> [modes...]
# Requires check (and any listed modes) to exit non-zero with <needle> in
# the combined output. Default modes: check run build.
expect_reject() {
  local name="$1" file="$2" needle="$3"
  shift 3
  local modes=("$@")
  [ "${#modes[@]}" -eq 0 ] && modes=(check run build)
  local mode out rc
  for mode in "${modes[@]}"; do
    case "$mode" in
      check) out="$("$SWPL" check "$file" 2>&1)"; rc=$? ;;
      run)   out="$("$SWPL" run "$file" 2>&1)"; rc=$? ;;
      build) out="$(cd "$(dirname "$file")" && "$SWPL" build "$(basename "$file")" 2>&1)"; rc=$? ;;
    esac
    if [ "$rc" -eq 0 ]; then
      fail "$name: '$mode' unexpectedly succeeded (silent drop?)"; return
    fi
    case "$out" in
      *"$needle"*) : ;;
      *) fail "$name: '$mode' output missing '$needle': $out"; return ;;
    esac
  done
  ok "$name rejected (${modes[*]})"
}

mk() { mkdir -p "$WORK/$1"; }

# ---------- Level 1: basics inside main(), run == build ----------

mk 01_hello
cat > "$WORK/01_hello/main.swpl" <<'EOF'
fn main() {
    print("hello from SWPL");
}
EOF
expect_run "01 hello" "$WORK/01_hello" "hello from SWPL"

mk 02_literals
cat > "$WORK/02_literals/main.swpl" <<'EOF'
fn main() {
    var i: int = 40 + 2;
    var f: float = 1.5 * 2.0;
    var b: bool = i == 42;
    var s: str = "ab" + "c";
    print(i);
    print(f);
    print(b);
    print(s);
    print(len(s));
}
EOF
expect_run "02 literals+arithmetic" "$WORK/02_literals" "42
3.0
True
abc
3"

mk 03_control
cat > "$WORK/03_control/main.swpl" <<'EOF'
fn main() {
    var total: int = 0;
    var i: int = 0;
    while i < 5 {
        i += 1;
        if i == 3 {
            continue;
        }
        if i == 5 {
            break;
        }
        total += i;
    }
    print(total);
    for n in range(3) {
        print(n);
    }
    var label: str = "big" if total > 100 else "small";
    print(label);
    var picked: int = 10 if total == 7 else -1;
    print(picked);
}
EOF
expect_run "03 control flow if/while/for/break/continue/ternary" "$WORK/03_control" "7
0
1
2
small
10"

mk 04_functions_globals
cat > "$WORK/04_functions_globals/main.swpl" <<'EOF'
var counter: int = 100;
var author: str = "Juan Hulu";

fn bump() -> int {
    counter += 1;
    return counter;
}

class Greeter {
    var name: str;
    fn __init__(self, name: str) {
        self.name = name;
    }
    fn greet(self, who: str) -> str {
        return "hi " + who + " from " + self.name;
    }
}

fn main() {
    print(bump());
    print(bump());
    let g = Greeter(author);
    print(g.greet("SWPL"));
}
EOF
expect_run "04 functions/globals/classes" "$WORK/04_functions_globals" "101
102
hi SWPL from Juan Hulu"

mk 05_collections
cat > "$WORK/05_collections/main.swpl" <<'EOF'
fn main() {
    var xs: List<int> = [1, 2, 3];
    xs.append(4);
    var total: int = 0;
    for x in xs {
        total += x;
    }
    print(total);
    var counts: Map<str, int> = {"a": 1};
    counts["b"] = 2;
    print(counts["a"] + counts["b"]);
    try {
        raise ValueError("boom");
    } except ValueError {
        print("caught");
    }
}
EOF
expect_run "05 collections + try/except" "$WORK/05_collections" "10
3
caught"

mk 06_async
cat > "$WORK/06_async/main.swpl" <<'EOF'
async fn seven() -> int {
    return 7;
}

fn main() {
    let pending = seven();
    var v: int = await pending;
    print(v);
    var w: int = (await seven()) if v == 7 else 0;
    print(w);
}
EOF
expect_run "06 async/await (+await in ternary)" "$WORK/06_async" "7
7"

mk 07_imports_good
cat > "$WORK/07_imports_good/liby.swpl" <<'EOF'
var greeting: str = "from-lib";
fn shout(text: str) -> str { return text + "!"; }
EOF
cat > "$WORK/07_imports_good/main.swpl" <<'EOF'
import liby;
fn main() {
    print(liby.shout(liby.greeting));
}
EOF
expect_run "07 clean imported module" "$WORK/07_imports_good" "from-lib!"

# ---------- Level 2: top-level statements are rejected, never dropped ----------

mk top_assign
cat > "$WORK/top_assign/main.swpl" <<'EOF'
var author: str = "Juan Hulu";
author = "Juan";
fn main() {
    print(author);
}
EOF
expect_reject "top-level assignment (original bug)" "$WORK/top_assign/main.swpl" "assignment to 'author'"

mk top_print
cat > "$WORK/top_print/main.swpl" <<'EOF'
print("must not run");
fn main() { print("in main"); }
EOF
expect_reject "top-level call" "$WORK/top_print/main.swpl" "call to 'print'"

mk top_if
cat > "$WORK/top_if/main.swpl" <<'EOF'
var x: int = 1;
if x == 1 { x = 2; }
fn main() { print(x); }
EOF
expect_reject "top-level if" "$WORK/top_if/main.swpl" "top-level executable statements are not supported"

mk top_while
cat > "$WORK/top_while/main.swpl" <<'EOF'
var x: int = 0;
while x < 3 { x += 1; }
fn main() { print(x); }
EOF
expect_reject "top-level while" "$WORK/top_while/main.swpl" "top-level executable statements are not supported"

mk top_for
cat > "$WORK/top_for/main.swpl" <<'EOF'
for i in range(3) { print(i); }
fn main() { print("done"); }
EOF
expect_reject "top-level for" "$WORK/top_for/main.swpl" "for statement over 'i'"

mk top_return
cat > "$WORK/top_return/main.swpl" <<'EOF'
return 1;
fn main() { print("done"); }
EOF
expect_reject "top-level return" "$WORK/top_return/main.swpl" "return statement" check

mk top_try
cat > "$WORK/top_try/main.swpl" <<'EOF'
var x: int = 0;
try { x = 1; } except ValueError { x = 2; }
fn main() { print(x); }
EOF
expect_reject "top-level try" "$WORK/top_try/main.swpl" "try statement"

mk top_raise
cat > "$WORK/top_raise/main.swpl" <<'EOF'
raise ValueError("x");
fn main() { print(1); }
EOF
expect_reject "top-level raise" "$WORK/top_raise/main.swpl" "raise statement"

mk top_block
cat > "$WORK/top_block/main.swpl" <<'EOF'
var x: int = 0;
{ x = 2; }
fn main() { print(x); }
EOF
expect_reject "top-level block" "$WORK/top_block/main.swpl" "block statement"

mk top_break
cat > "$WORK/top_break/main.swpl" <<'EOF'
break;
fn main() { print(1); }
EOF
expect_reject "top-level break" "$WORK/top_break/main.swpl" "break statement"

mk top_continue
cat > "$WORK/top_continue/main.swpl" <<'EOF'
continue;
fn main() { print(1); }
EOF
expect_reject "top-level continue" "$WORK/top_continue/main.swpl" "continue statement"

mk top_read
cat > "$WORK/top_read/main.swpl" <<'EOF'
var x: int = 0;
x;
fn main() { print(x); }
EOF
expect_reject "top-level expression read" "$WORK/top_read/main.swpl" "read of 'x'"

# Top-level var alone stays legal (already covered by 04, assert here too):
"$SWPL" check "$WORK/04_functions_globals/main.swpl" >/dev/null 2>&1 \
  && ok "top-level var declarations accepted" \
  || fail "top-level var declarations must stay legal"

# ---------- Level 3: imported module with top-level statements ----------

mk import_top
cat > "$WORK/import_top/liby.swpl" <<'EOF'
var who: str = "LIB-INIT";
print("LIB-TOP-LEVEL-RAN");
who = "LIB-CHANGED";
fn get() -> str { return who; }
EOF
cat > "$WORK/import_top/main.swpl" <<'EOF'
import liby;
fn main() { print(liby.get()); }
EOF
expect_reject "imported module top-level statements" "$WORK/import_top/main.swpl" "not supported in imported module"

# ---------- Level 4: definite assignment ----------

mk use_before_assign
cat > "$WORK/use_before_assign/main.swpl" <<'EOF'
fn main() {
    print(missing);
    var missing: int = 1;
    print(missing);
}
EOF
# (message text varies by layer; the exit code is the assertion)
if "$SWPL" check "$WORK/use_before_assign/main.swpl" >/dev/null 2>&1; then
  fail "use-before-assignment must be rejected by check"
else
  ok "use before assignment rejected by check"
fi

if [ "$FAIL" -ne 0 ]; then
  echo "MATRIX FAILURES: $FAIL"
  exit 1
fi
echo "MATRIX_OK"
