#!/usr/bin/env bash
# Binary-size regression gate for stage-1 dead-code elimination.
#
# Two mechanisms are measured end to end through `swpl build`:
#   1. Function-level pruning: importing a name that is never called
#      must not pull that function into the binary. Building
#      `from time import sleep, strftime` while only calling sleep
#      must produce a binary no larger than building with only
#      `from time import sleep` (strftime is pruned), and the program
#      object must not contain a swpl_fn_strftime symbol.
#   2. Runtime section garbage collection (Linux/Android): the C
#      runtime is compiled with -ffunction-sections/-fdata-sections
#      and linked with -Wl,--gc-sections, so a hello-world binary
#      stays far below the pre-DCE stripped size (307,296 bytes --
#      the symbol-stripped baseline before section GC existed).
#      An unused `import sqlite3` may keep the registered Connection
#      class methods (classes are never pruned in stage 1), so the
#      bound for that program is looser, but it must still be well
#      under the pre-DCE size and must not contain the pruned
#      top-level `connect` function symbol.
#
# On non-Linux/Android hosts the size assertions are skipped (the
# linker flags are gated to those targets in codegen.rs); the builds
# and runs still execute so the programs themselves stay verified.
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SWPL="$ROOT/target/debug/swpl"
if [ ! -x "$SWPL" ]; then
    echo "MATRIX FAIL: $SWPL not built (run cargo build first)" >&2
    exit 1
fi

WORK="$(mktemp -d /tmp/swpl-dce.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

fail=0
note_fail() {
    echo "DCE SIZE FAIL: $1" >&2
    fail=1
}

build_case() {
    # $1 = case name, $2 = source file; echoes binary size in bytes.
    local name="$1" src="$2"
    if ! "$SWPL" build "$src" >"$WORK/$name.build.log" 2>&1; then
        note_fail "$name failed to build (see $WORK/$name.build.log)"
        echo 0
        return
    fi
    local bin="$WORK/build/$name"
    if [ ! -x "$bin" ]; then
        note_fail "$name produced no binary at $bin"
        echo 0
        return
    fi
    local out
    out="$("$bin" 2>&1)"
    if [ "$out" != "hi" ]; then
        note_fail "$name binary printed '$out', expected 'hi'"
    fi
    stat -c%s "$bin" 2>/dev/null || stat -f%z "$bin"
}

printf 'fn main() { print("hi"); }\n' > "$WORK/dce_none.swpl"
printf 'import sqlite3\nfn main() { print("hi"); }\n' > "$WORK/dce_sqlite_unused.swpl"
printf 'from time import sleep\nfn main() { sleep(0); print("hi"); }\n' > "$WORK/dce_time_sleep.swpl"
printf 'from time import sleep, strftime\nfn main() { sleep(0); print("hi"); }\n' > "$WORK/dce_time_unused.swpl"

size_none="$(build_case dce_none "$WORK/dce_none.swpl")"
size_sqlite_unused="$(build_case dce_sqlite_unused "$WORK/dce_sqlite_unused.swpl")"
size_time_sleep="$(build_case dce_time_sleep "$WORK/dce_time_sleep.swpl")"
size_time_unused="$(build_case dce_time_unused "$WORK/dce_time_unused.swpl")"

case "$(uname -s)" in
    Linux|Darwin)
        # Section GC is enabled on Linux/Android only (see codegen.rs);
        # on Darwin-sized assertions would be meaningless, so only the
        # function-pruning equality below is enforced there too.
        ;;
esac

# Function pruning: an unused imported name adds no code at all.
if [ "$size_time_unused" -gt "$size_time_sleep" ]; then
    note_fail "unused from-import grew the binary: sleep-only=$size_time_sleep sleep+strftime=$size_time_unused"
fi
if [ -f "$WORK/build/dce_time_unused.o" ] && nm "$WORK/build/dce_time_unused.o" 2>/dev/null | grep -q "swpl_fn_strftime"; then
    note_fail "swpl_fn_strftime survived pruning in dce_time_unused object"
fi
if [ -f "$WORK/build/dce_sqlite_unused.o" ] && nm "$WORK/build/dce_sqlite_unused.o" 2>/dev/null | grep -q " swpl_fn_connect"; then
    note_fail "swpl_fn_connect survived pruning in dce_sqlite_unused object"
fi

# Runtime section GC (Linux/Android linker behaviour): hello-world
# must stay well under the pre-DCE stripped baseline of 307,296 B.
if [ "$(uname -s)" = "Linux" ]; then
    if [ "$size_none" -ge 150000 ]; then
        note_fail "hello-world binary too large: $size_none bytes (pre-DCE stripped baseline: 307296)"
    fi
    if [ "$size_sqlite_unused" -ge 150000 ]; then
        note_fail "unused-sqlite3-import binary too large: $size_sqlite_unused bytes (pre-DCE stripped baseline: 323888)"
    fi
fi

if [ "$fail" -ne 0 ]; then
    echo "DCE SIZE FAILURES (sizes: none=$size_none sqlite_unused=$size_sqlite_unused time_sleep=$size_time_sleep time_unused=$size_time_unused)" >&2
    exit 1
fi
echo "ok: dce sizes (none=$size_none sqlite_unused=$size_sqlite_unused time_sleep=$size_time_sleep time_unused=$size_time_unused)"
echo "DCE_SIZE_OK"
