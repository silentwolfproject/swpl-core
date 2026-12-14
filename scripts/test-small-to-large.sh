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
# Level 5 (lexer): literal forms execute (scientific notation, escapes,
#   unicode, single/triple-quoted strings, f-strings, # comments);
#   invalid forms are rejected (hex/underscore literals, i64 overflow,
#   stray characters, // comments); diagnostics carry line:col.
# Level 6 (parser): precedence/associativity, statement + function +
#   import forms and slices execute; malformed forms are rejected
#   (unbalanced braces, elif, `in` operator).
# Level 7 (semantic): type mismatches, immutable assignment, arity,
#   undefined/duplicate names, return rules, loop context, and definite
#   assignment (if/else and try/except branches) are enforced.
# Level 8 (globals): initializer order, no-initializer reads (runtime
#   NameError), assignment inside main, global value types, duplicate
#   globals, imported globals and aliases.
# Level 9 (expressions): every operator's value, short-circuiting,
#   string/list/map indexing and mutation, member access, calls with
#   positional/keyword/default arguments, ternary, await; list equality
#   is identity (documented SWPL semantics, pinned here).
# Level 10 (classes): construction, fields, methods, inheritance,
#   statics, properties, abstract classes, generic functions; generic
#   class specialization is a known gap pinned by its diagnostics.
# Level 11 (control-flow edges): nested break/continue affect only the
#   inner loop; finally runs on break/continue/return; exceptions in
#   loops can be caught outside.
# Level 12 (stdlib smoke): every stdlib/*.swpl passes `swpl check`, and
#   the permanent runtime probes (exact/foundations/base64) still pass.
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


# expect_runtime_error <name> <dir> <needle>
# The program compiles in every mode, but raises <needle> at runtime in
# both `swpl run` and the built binary (same verdict, same message).
expect_runtime_error() {
  local name="$1" dir="$2" needle="$3"
  local out rc
  out="$("$SWPL" run "$dir/main.swpl" 2>&1)"; rc=$?
  if [ "$rc" -eq 0 ]; then fail "$name: swpl run unexpectedly succeeded"; return; fi
  case "$out" in
    *"$needle"*) : ;;
    *) fail "$name: run output missing '$needle': $out"; return ;;
  esac
  (cd "$dir" && "$SWPL" build main.swpl >/dev/null 2>&1) || { fail "$name: build failed"; return; }
  out="$("$dir/build/main" 2>&1)"; rc=$?
  if [ "$rc" -eq 0 ]; then fail "$name: binary unexpectedly succeeded"; return; fi
  case "$out" in
    *"$needle"*) : ;;
    *) fail "$name: binary output missing '$needle': $out"; return ;;
  esac
  ok "$name (run+binary raise: $needle)"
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


# ---------- Level 5: lexer ----------
# Scientific notation, .5, escapes, unicode, quote forms, f-strings,
# # comments, multiline strings all execute identically run/build.

mk 10_lexer_literals
cat > "$WORK/10_lexer_literals/main.swpl" <<'EOF'
fn main() {
    print(1e3);
    print(1.5e-2);
    print(.5);
    print("a\tb");
    print('single');
    print("""triple""");
    var name: str = "bob";
    print(f"hi {name}");
    print(len("héllo"));
    # a line comment
    print("after comment");
}
EOF
expect_run "10 lexer literal forms" "$WORK/10_lexer_literals" "1000.0
0.015
0.5
a	b
single
triple
hi bob
5
after comment"

mk 11_lexer_escapes
cat > "$WORK/11_lexer_escapes/main.swpl" <<'EOF'
fn main() {
    print("a\tb\nc\"d\\e");
    var s: str = "line1
line2";
    print(s);
}
EOF
expect_run "11 lexer escapes + multiline string" "$WORK/11_lexer_escapes" "a	b
c\"d\\e
line1
line2"

# Rejected literal forms (clear diagnostics, every mode).
for spec in "hex:0x1F:invalid numeric literal" "underscore:1_000:invalid numeric literal" "overflow:99999999999999999999999:out of range for i64"; do
  cname="${spec%%:*}"; rest="${spec#*:}"; lit="${rest%%:*}"; needle="${rest#*:}"
  mk "lex_bad_$cname"
  printf 'fn main() { print(%s); }\n' "$lit" > "$WORK/lex_bad_$cname/main.swpl"
  expect_reject "lexer rejects $cname literal" "$WORK/lex_bad_$cname/main.swpl" "$needle"
done

mk lex_bad_char
cat > "$WORK/lex_bad_char/main.swpl" <<'EOF'
fn main() { print(1 $ 2); }
EOF
expect_reject "lexer rejects stray character" "$WORK/lex_bad_char/main.swpl" "unexpected character '\$'"

mk lex_bad_slashcomment
cat > "$WORK/lex_bad_slashcomment/main.swpl" <<'EOF'
fn main() { // not a comment in SWPL
    print(1);
}
EOF
expect_reject "lexer: // is not a comment" "$WORK/lex_bad_slashcomment/main.swpl" "found '//'" check

# Diagnostics carry line:col (error is on line 3).
mk lex_linecol
cat > "$WORK/lex_linecol/main.swpl" <<'EOF'
fn main() {
    var x: int = 1;
    print(undefined_name_here);
}
EOF
expect_reject "diagnostic line:col points at line 3" "$WORK/lex_linecol/main.swpl" ":3:" check

# ---------- Level 6: parser ----------

mk 12_precedence
cat > "$WORK/12_precedence/main.swpl" <<'EOF'
fn main() {
    print(2 + 3 * 4);
    print((2 + 3) * 4);
    print(10 - 4 - 3);
    print(2 * 3 % 4);
    print(2 ** 3 ** 2);
    print(-7 // 2);
    print(not true);
    print(!false);
}
EOF
expect_run "12 precedence + associativity" "$WORK/12_precedence" "14
20
3
2
512
-4
False
True"

mk 13_else_if
cat > "$WORK/13_else_if/main.swpl" <<'EOF'
fn main() {
    var x: int = 2;
    if x == 1 { print(1); } else if x == 2 { print(2); } else { print(3); }
}
EOF
expect_run "13 else-if chains" "$WORK/13_else_if" "2"

mk 14_fn_forms
cat > "$WORK/14_fn_forms/main.swpl" <<'EOF'
fn greet(name: str = "world", punct: str = "!") -> str { return "hi " + name + punct; }
fn add(a: int, b: int) -> int { return a + b; }
fn add(a: int) -> int { return a; }
fn main() {
    print(greet());
    print(greet("swpl"));
    print(greet(name = "kw", punct = "?"));
    print(add(1, 2));
    print(add(5));
}
EOF
expect_run "14 function forms (defaults/kwargs/overloads)" "$WORK/14_fn_forms" "hi world!
hi swpl!
hi kw?
3
5"

mk 15_import_forms
cat > "$WORK/15_import_forms/liby.swpl" <<'EOF'
var greeting: str = "from-lib";
fn shout(text: str) -> str { return text + "!"; }
EOF
cat > "$WORK/15_import_forms/main.swpl" <<'EOF'
import liby as ly;
from liby import shout as yelling, greeting;
fn main() {
    print(ly.shout(ly.greeting));
    print(yelling("hey"));
    print(greeting);
}
EOF
expect_run "15 import forms (alias/from-alias/comma)" "$WORK/15_import_forms" "from-lib!
hey!
from-lib"

mk 16_semis_optional
cat > "$WORK/16_semis_optional/main.swpl" <<'EOF'
fn main() { var x: int = 1 print(x) print(x + 1) }
EOF
expect_run "16 semicolons optional" "$WORK/16_semis_optional" "1
2"

# Parser rejects: unbalanced braces, elif, `in` operator. Slices execute.
mk parse_unbalanced
cat > "$WORK/parse_unbalanced/main.swpl" <<'EOF'
fn main() { print(1);
EOF
expect_reject "parser rejects unbalanced braces" "$WORK/parse_unbalanced/main.swpl" "expected '}' to close block"

mk slice_syntax
cat > "$WORK/slice_syntax/main.swpl" <<'EOF'
fn main() {
    var s: str = "hello";
    print(s[1:3]);
    print(s[::-1]);
    var xs: List<int> = [10, 20, 30, 40];
    print(xs[1:]);
    print(xs[:2]);
    print(xs[::2]);
    print(xs[-2:]);
}
EOF
expect_run "slice syntax (str/list)" "$WORK/slice_syntax" "el
olleh
[20, 30, 40]
[10, 20]
[10, 30]
[30, 40]"

mk parse_elif
cat > "$WORK/parse_elif/main.swpl" <<'EOF'
fn main() { var x: int = 2; if x == 1 { print(1); } elif x == 2 { print(2); } }
EOF
expect_reject "parser rejects elif (use else if)" "$WORK/parse_elif/main.swpl" "unresolved name 'elif'" check

mk parse_inop
cat > "$WORK/parse_inop/main.swpl" <<'EOF'
fn main() { print(2 in [1, 2, 3]); }
EOF
expect_reject "parser rejects in-operator" "$WORK/parse_inop/main.swpl" "expected ')' after call arguments" check

# ---------- Level 7: semantic ----------

sem_reject() {
  local name="$1" needle="$2" body="$3"
  mk "sem_$name"
  printf '%s\n' "$body" > "$WORK/sem_$name/main.swpl"
  expect_reject "semantic: $name" "$WORK/sem_$name/main.swpl" "$needle"
}

sem_reject type_mismatch "type mismatch in variable" 'fn main() { var x: int = "s"; print(x); }'
sem_reject immutable "cannot assign to immutable binding" 'fn main() { let x: int = 1; x = 2; print(x); }'
sem_reject arity_many "does not match any overload" 'fn f(a: int) -> int { return a; } fn main() { print(f(1, 2)); }'
sem_reject arity_few "does not match any overload" 'fn f(a: int, b: int) -> int { return a + b; } fn main() { print(f(1)); }'
sem_reject undefined "unresolved name" 'fn main() { print(nope); }'
sem_reject dup_var "is already declared in this scope" 'fn main() { var x: int = 1; var x: int = 2; print(x); }'
sem_reject dup_fn "duplicate export" 'fn f() -> int { return 1; } fn f() -> int { return 2; } fn main() { print(f()); }'
sem_reject return_type "type mismatch in return value" 'fn f() -> int { return "s"; } fn main() { print(f()); }'
sem_reject missing_return "may finish without returning" 'fn f() -> int { var x: int = 1; } fn main() { print(f()); }'
sem_reject break_outside "break/continue used outside a loop" 'fn main() { break; }'
sem_reject continue_outside "break/continue used outside a loop" 'fn main() { continue; }'
sem_reject defassign_if "may be used before initialization" 'fn main() { var x: int; if true { x = 1; } print(x); }'

mk 17_defassign_branches
cat > "$WORK/17_defassign_branches/main.swpl" <<'EOF'
fn pick(flag: bool) -> int {
    var x: int;
    if flag { x = 1; } else { x = 2; }
    return x;
}
fn pick_try(flag: bool) -> int {
    var y: int;
    try { if flag { raise ValueError("no"); } y = 1; } except ValueError { y = 2; }
    return y;
}
fn main() {
    print(pick(true));
    print(pick(false));
    print(pick_try(false));
    print(pick_try(true));
}
EOF
expect_run "17 definite assignment via if/else and try/except" "$WORK/17_defassign_branches" "1
2
1
2"

# ---------- Level 8: globals ----------

mk 18_global_order
cat > "$WORK/18_global_order/main.swpl" <<'EOF'
var a: int = 1;
var b: int = a + 1;
fn main() { print(b); }
EOF
expect_run "18 global initializer order" "$WORK/18_global_order" "2"

mk glob_forward_ref
cat > "$WORK/glob_forward_ref/main.swpl" <<'EOF'
var b: int = a + 1;
var a: int = 10;
fn main() { print(b); }
EOF
expect_runtime_error "global forward reference raises at runtime" "$WORK/glob_forward_ref" "global read before initialization"

mk glob_noinit_read
cat > "$WORK/glob_noinit_read/main.swpl" <<'EOF'
var x: int;
fn main() { print(x); }
EOF
expect_runtime_error "no-initializer global read raises at runtime" "$WORK/glob_noinit_read" "global read before initialization"

mk 19_global_noinit_assign
cat > "$WORK/19_global_noinit_assign/main.swpl" <<'EOF'
var x: int;
fn main() { x = 5; print(x); }
EOF
expect_run "19 assign no-initializer global inside main" "$WORK/19_global_noinit_assign" "5"

mk 20_global_types
cat > "$WORK/20_global_types/main.swpl" <<'EOF'
class Counter {
    var n: int = 0;
    fn inc(self) -> int { self.n += 1; return self.n; }
}
var xs: List<int> = [1, 2];
var m: Map<str, int> = {"a": 1};
var counter: Counter = Counter();
fn main() {
    print(len(xs));
    print(m["a"]);
    print(counter.inc());
    print(counter.inc());
}
EOF
expect_run "20 global types (list/map/class)" "$WORK/20_global_types" "2
1
1
2"

mk glob_dup
cat > "$WORK/glob_dup/main.swpl" <<'EOF'
var x: int = 1;
var x: int = 2;
fn main() { print(x); }
EOF
expect_reject "duplicate global rejected" "$WORK/glob_dup/main.swpl" "duplicate export"

mk 21_imported_globals
cat > "$WORK/21_imported_globals/liby.swpl" <<'EOF'
var greeting: str = "from-lib";
fn shout(text: str) -> str { return text + "!"; }
EOF
cat > "$WORK/21_imported_globals/main.swpl" <<'EOF'
from liby import shout as yelling;
import liby;
fn main() {
    print(liby.greeting);
    print(yelling(liby.greeting));
}
EOF
expect_run "21 imported globals + aliases" "$WORK/21_imported_globals" "from-lib
from-lib!"

# ---------- Level 9: expressions ----------

mk 22_operators
cat > "$WORK/22_operators/main.swpl" <<'EOF'
fn main() {
    let a: int = 12;
    let b: int = 5;
    print(a + b);
    print(a - b);
    print(a * b);
    print(a / b);
    print(a // b);
    print(a % b);
    print(a ** 2);
    print(a == b);
    print(a != b);
    print(a < b);
    print(a <= b);
    print(a > b);
    print(a >= b);
    print((a > 0) and (b > 0) or false);
    print((a & b) | (a ^ b));
    print((a << 1) >> 1);
}
EOF
expect_run "22 every operator value" "$WORK/22_operators" "17
7
60
2.4
2
2
144
False
True
False
False
True
True
True
13
12"

mk 23_short_circuit
cat > "$WORK/23_short_circuit/main.swpl" <<'EOF'
fn boom() -> bool { print("boom called"); return true; }
fn main() {
    var r: bool = false and boom();
    print(r);
    var r2: bool = true or boom();
    print(r2);
}
EOF
expect_run "23 boolean short-circuit" "$WORK/23_short_circuit" "False
True"

mk 24_index_mutation
cat > "$WORK/24_index_mutation/main.swpl" <<'EOF'
fn main() {
    var s: str = "abc";
    print(s[0]);
    print(s[1]);
    var xs: List<int> = [1, 2, 3];
    xs[1] = 20;
    print(xs[1]);
    var counts: Map<str, int> = {"a": 1};
    counts["a"] = 10;
    counts["b"] = 2;
    print(counts["a"] + counts["b"]);
    print(len(xs));
}
EOF
expect_run "24 string/list/map index + mutation" "$WORK/24_index_mutation" "a
b
20
12
3"

mk 25_list_equality
cat > "$WORK/25_list_equality/main.swpl" <<'EOF'
fn main() {
    print([1, 2] == [1, 2]);
    var a: List<int> = [1, 2];
    var b: List<int> = [1, 2];
    print(a == b);
    print(a == a);
}
EOF
# SWPL list equality is identity, unlike Python content equality.
expect_run "25 list equality is identity" "$WORK/25_list_equality" "False
False
True"

# Calls: positional/keyword/defaults are covered by 14; ternary by 03;
# await by 06. Chained comparisons execute; other rejected forms:
mk 25b_chained_compare
cat > "$WORK/25b_chained_compare/main.swpl" <<'EOF'
fn main() {
    print(1 < 2 < 3);
    print(3 > 2 > 1);
    print(1 < 2 > 3);
    print(1 <= 1 < 2);
    print(3 >= 3 > 2);
}
EOF
expect_run "25b chained comparisons" "$WORK/25b_chained_compare" "True
True
False
True
True"
# Known parser-desugar limitation: a side-effecting middle operand is
# duplicated in the lowered tree and evaluates twice when the first
# comparison is true (see TODO.local.md). Constants pin the values;
# no side-effecting middle operand is asserted here.
sem_reject str_repeat "cannot unify Str with Int" 'fn main() { print("ab" * 3); }'

# Negative indexing follows Python: -1 is the last element (see also
# 31k). An out-of-range negative index raises IndexError at runtime —
# one semantics, stated once, no contradiction with 31k.
mk 26_negative_index
cat > "$WORK/26_negative_index/main.swpl" <<'EOF'
fn main() { var xs: List<int> = [1, 2, 3]; print(xs[-4]); }
EOF
expect_runtime_error "out-of-range negative list index raises IndexError" "$WORK/26_negative_index" "IndexError: list index out of range"

# ---------- Level 10: classes ----------

mk 27_inheritance
cat > "$WORK/27_inheritance/main.swpl" <<'EOF'
class A {
    var n: str;
    fn __init__(self, n: str) { self.n = n; }
    fn who(self) -> str { return "A:" + self.n; }
}
class B(A) {
    fn who(self) -> str { return "B:" + self.n; }
}
fn main() {
    var b = B("rex");
    print(b.who());
}
EOF
expect_run "27 inheritance + override" "$WORK/27_inheritance" "B:rex"

mk 28_statics_property
cat > "$WORK/28_statics_property/main.swpl" <<'EOF'
class Counter {
    static var total: int = 0;
    var n: int = 0;
    fn inc(self) -> int { self.n = self.n + 1; Counter.total = Counter.total + 1; return self.n; }
    @property
    fn doubled(self) -> int { return self.n * 2; }
    @doubled.setter
    fn doubled(self, v: int) { self.n = v // 2; }
}
fn main() {
    var c1 = Counter();
    var c2 = Counter();
    print(c1.inc());
    print(c2.inc());
    print(Counter.total);
    print(c1.doubled);
    c1.doubled = 10;
    print(c1.n);
    print(c1.doubled);
}
EOF
expect_run "28 statics + property get/set" "$WORK/28_statics_property" "1
1
2
2
5
10"

mk 29_abstract
cat > "$WORK/29_abstract/main.swpl" <<'EOF'
@abstractmethod
class Shape {
    @abstractmethod
    fn area(self) -> int { return 0; }
}
class Square(Shape) {
    fn area(self) -> int { return 9; }
}
fn main() {
    var s = Square();
    print(s.area());
}
EOF
expect_run "29 abstract subclass implementation" "$WORK/29_abstract" "9"

mk 30_generic_fn
cat > "$WORK/30_generic_fn/main.swpl" <<'EOF'
fn identity<T>(value: T) -> T { return value; }
fn first<T>(a: T, b: T) -> T { return a; }
fn main() {
    print(identity(42));
    print(identity("generic SWPL"));
    print(first(1, 2));
    print(first("a", "b"));
}
EOF
expect_run "30 generic functions infer T" "$WORK/30_generic_fn" "42
generic SWPL
1
a"

mk 31_generic_class_ctor
cat > "$WORK/31_generic_class_ctor/main.swpl" <<'EOF'
class Box<T> { var v: T; }
fn main() { var b = Box(); print("made"); }
EOF
expect_run "31 generic class default construction" "$WORK/31_generic_class_ctor" "made"

# Generic classes: erasure runtime + static substitution. Ctor
# inference (`Box(42)`), explicit type arguments (`Box<int>(42)`),
# annotated receivers (`var b: Box<int>`), and parameterized bases
# (`Child(Base<int>)`) all run; misuse is rejected identically by
# check/build/run with precise diagnostics.
mk 31b_generic_class_ctor_infer
cat > "$WORK/31b_generic_class_ctor_infer/main.swpl" <<'EOF'
class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
fn main() { var b = Box(42); print(b.get()); }
EOF
expect_run "31b generic class ctor inference" "$WORK/31b_generic_class_ctor_infer" "42"

mk 31c_generic_class_annotated
cat > "$WORK/31c_generic_class_annotated/main.swpl" <<'EOF'
class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
fn main() { var b: Box<int> = Box<int>(42); print(b.get()); }
EOF
expect_run "31c generic class annotated + explicit type args" "$WORK/31c_generic_class_annotated" "42"

mk 31d_generic_base
cat > "$WORK/31d_generic_base/main.swpl" <<'EOF'
class Base<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
class Child(Base<int>) { fn describe(self) -> str { return "child"; } }
fn main() { var c: Child = Child(7); print(c.get()); print(c.describe()); }
EOF
expect_run "31d parameterized base class" "$WORK/31d_generic_base" "7
child"

mk 31e_listany_fn_widen
cat > "$WORK/31e_listany_fn_widen/main.swpl" <<'EOF'
fn dbl(x: int) -> int { return x * 2; }
fn take(fs: List<any>) { print(len(fs)); }
fn main() {
    var fns: List<any> = [dbl];
    fns = [dbl];
    take(fns);
    take([dbl]);
}
EOF
expect_run "31e List<any> function widening (store/assign/call)" "$WORK/31e_listany_fn_widen" "1
1"

mk 31f_while_if_any
cat > "$WORK/31f_while_if_any/main.swpl" <<'EOF'
fn main() {
    var a: any = true;
    var n: int = 0;
    while a {
        n += 1;
        if n >= 2 { a = false; }
    }
    print(n);
    var b: any = false;
    if b { print("then"); } else { print("else"); }
}
EOF
expect_run "31f while/if over any conditions" "$WORK/31f_while_if_any" "2
else"

mk 31g_for_str_concat
cat > "$WORK/31g_for_str_concat/main.swpl" <<'EOF'
fn main() {
    for c in "ab" + "cd" { print(c); }
}
EOF
expect_run "31g for over concatenated string" "$WORK/31g_for_str_concat" "a
b
c
d"

mk 31h_generic_map_template
cat > "$WORK/31h_generic_map_template/main.swpl" <<'EOF'
fn build<K>(k: K) -> int { var m = {k: 7}; return m[k]; }
fn main() { print(build("x")); print(build(3)); }
EOF
expect_run "31h generic map template (str/int keys)" "$WORK/31h_generic_map_template" "7
7"

mk 31i_inferred_field_initializer
cat > "$WORK/31i_inferred_field_initializer/main.swpl" <<'EOF'
fn initial_value() -> int { return 42; }
class Config { var cached = initial_value(); }
fn main() {
    let c: Config = Config();
    assert(c.cached == 42);
    print(c.cached);
}
EOF
expect_run "31i inferred field initializer readback" "$WORK/31i_inferred_field_initializer" "42"

mk 31j_any_compound_assign
cat > "$WORK/31j_any_compound_assign/main.swpl" <<'EOF'
var g: any = 1;
class C { var v: any; fn __init__(self) { self.v = 1; } }
class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
fn main() {
    var a: any = 1;
    a += 2;
    print(a);
    var s: any = "x";
    s += "y";
    s = 1;
    s *= 3;
    print(s);
    var c = C();
    c.v += 2;
    print(c.v);
    var xs: List<any> = [1, 2];
    xs[0] += 10;
    print(xs);
    var b: Box<int> = Box(1);
    b.v += 2;
    print(b.get());
    g = "x";
    g += "y";
    print(g);
}
EOF
expect_run "31j any compound assignment (local/field/index/erased/global)" "$WORK/31j_any_compound_assign" "3
3
3
[11, 2]
3
xy"

mk 31k_negative_list_index
cat > "$WORK/31k_negative_list_index/main.swpl" <<'EOF'
fn main() {
    var xs: List<int> = [10, 20, 30];
    print(xs[-1]);
    print(xs[-3]);
    xs[-1] = 99;
    print(xs);
    var s: str = "abc";
    print(s[-1]);
}
EOF
expect_run "31k negative list/string index" "$WORK/31k_negative_list_index" "30
10
[10, 20, 99]
c"

sem_reject generic_ctor_mismatch "expected int, found str" 'class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } } fn main() { var b: Box<int> = Box<int>("x"); print("no"); }'
sem_reject generic_inferred_mismatch "expected Box<int>, found Box<str>" 'class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } } fn main() { var b: Box<int> = Box("hi"); print("no"); }'
sem_reject generic_ctor_arity "expects 1 argument(s), received 0" 'class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } } fn main() { var b = Box(); print("no"); }'
sem_reject generic_float_key_any "cannot index a value of type any with a float index" 'class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } } fn main() { var b = Box<List<int>>([1]); print(b.get()[1.5]); }'

mk 31l_dynamic_any_access
cat > "$WORK/31l_dynamic_any_access/main.swpl" <<'EOF'
class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
fn main() {
    var a: any = [10, 20, 30];
    print(len(a));
    print(a[1]);
    print(a[-1]);
    a[1] = 99;
    a[0] += 5;
    print(a);
    for x in a { print(x) }
    var s: any = "abc";
    print(len(s));
    print(s[1]);
    for ch in s { print(ch) }
    var m: any = {"x": 1, "y": 2};
    print(len(m));
    print(m["y"]);
    m["z"] = 3;
    m["x"] += 10;
    print(m["x"]);
    var total: int = 0;
    for k in m { var v: int = m[k]; total += v; }
    print(total);
    var b = Box<List<int>>([7, 8]);
    print(b.get()[1]);
    for y in b.get() { print(y) }
    b.get()[0] = 9;
    print(b.get());
}
EOF
expect_run "31l dynamic any access (len/index/set/for + erased generic)" "$WORK/31l_dynamic_any_access" "3
20
30
[15, 99, 30]
15
99
30
3
b
a
b
c
2
2
11
16
8
7
8
[9, 8]"
mk 31m_dynamic_any_member_and_callable
cat > "$WORK/31m_dynamic_any_member_and_callable/main.swpl" <<'EOF'
class K {
    var v: int;
    fn __init__(self) { self.v = 41; }
    fn im(self, x: int) -> int { return self.v + x; }
}
fn one(x: int) -> int { return x + 1; }
fn two(x: int) -> int { return x + 2; }
fn main() {
    var a: any = K();
    print(a.v);
    print(a.im(1));
    var fns = [one, two];
    print(len(fns));
    print(fns[0](10));
    print(fns[1](10));
    var g: any = one;
    print(g(21));
}
EOF
expect_run "31m dynamic any member/method + callable values" "$WORK/31m_dynamic_any_member_and_callable" "41
42
2
11
12
22"

mk 31n_dynamic_any_member_on_scalar
cat > "$WORK/31n_dynamic_any_member_on_scalar/main.swpl" <<'EOF'
fn main() { var a: any = 1; print(a.value); }
EOF
expect_runtime_error "31n member on scalar any raises TypeError" "$WORK/31n_dynamic_any_member_on_scalar" "member access on a non-object dynamic value"

# HIR-lowering rejects (check == build == run): the remaining
# dynamic-typed forms that codegen cannot lower directly must fail
# at lowering, not pass `check` and die generically in `build`.
sem_reject hir_index_any_index "cannot index with a value of type any" 'fn main() { var a: any = 0; var xs = [1, 2]; print(xs[a]); }'
sem_reject hir_range_any_bound "range bounds of type any" 'fn main() { var a: any = 1; for i in a..3 { print(i); } }'
sem_reject hir_print_fn "print() cannot print a function value directly" 'fn one(x: int) -> int { return x + 1; } fn main() { print(one); }'
sem_reject hir_map_float_key "map keys must be int or str" 'fn main() { var m: Map<float, int> = {1.5: 2}; print(m[1.5]); }'
sem_reject hir_generic_float_map "in generic function" 'fn build<K>(k: K) -> int { var m = {k: 7}; return m[k]; } fn main() { print(build(1.5)); }'
sem_reject bad_field "has no member" 'class C { var n: int = 0; } fn main() { var c = C(); print(c.missing); }'

# ---------- Level 11: control-flow edges ----------

mk 32_nested_break
cat > "$WORK/32_nested_break/main.swpl" <<'EOF'
fn main() {
    var c: int = 0;
    var i: int = 0;
    while i < 3 {
        var j: int = 0;
        while j < 3 { if j == 1 { break; } c += 1; j += 1; }
        i += 1;
    }
    print(c);
}
EOF
expect_run "32 break exits inner loop only" "$WORK/32_nested_break" "3"

mk 33_nested_continue
cat > "$WORK/33_nested_continue/main.swpl" <<'EOF'
fn main() {
    var c: int = 0;
    var i: int = 0;
    while i < 3 {
        var j: int = 0;
        while j < 3 { j += 1; if j == 2 { continue; } c += 1; }
        i += 1;
    }
    print(c);
}
EOF
expect_run "33 continue affects inner loop only" "$WORK/33_nested_continue" "6"

mk 34_finally_return
cat > "$WORK/34_finally_return/main.swpl" <<'EOF'
fn f() -> int { try { return 1; } finally { print("fin"); } }
fn main() { print(f()); }
EOF
expect_run "34 finally runs on return" "$WORK/34_finally_return" "fin
1"

mk 35_finally_break_continue
cat > "$WORK/35_finally_break_continue/main.swpl" <<'EOF'
fn main() {
    var i: int = 0;
    while i < 3 {
        try {
            i += 1;
            if i == 2 { continue; }
            print("body " + int_to_str(i));
        } finally {
            print("fin " + int_to_str(i));
        }
    }
    print("end");
    var k: int = 0;
    while k < 5 {
        try { if k == 1 { break; } } finally { print("bfin"); }
        k += 1;
    }
    print("done");
}
EOF
expect_run "35 finally runs on continue and break" "$WORK/35_finally_break_continue" "body 1
fin 1
fin 2
body 3
fin 3
end
bfin
bfin
done"

mk 36_exception_in_loop
cat > "$WORK/36_exception_in_loop/main.swpl" <<'EOF'
fn main() {
    var i: int = 0;
    try {
        while i < 5 {
            if i == 2 { raise ValueError("x"); }
            i += 1;
        }
    } except ValueError {
        print("caught at " + int_to_str(i));
    }
}
EOF
expect_run "36 exception in loop caught outside" "$WORK/36_exception_in_loop" "caught at 2"

# ---------- Level 12: stdlib smoke ----------

# (a) Every stdlib module passes check (parse + semantic + lowering +
#     module exports). New modules are covered automatically by the glob.
for f in "$ROOT"/stdlib/*.swpl; do
  mod="$(basename "$f" .swpl)"
  if "$SWPL" check "$f" >/dev/null 2>&1; then
    ok "stdlib check: $mod"
  else
    fail "stdlib check: $mod"
  fi
done

# (b) Permanent runtime probes for stdlib behaviour stay green.
for probe in stdlib_exact_probe stdlib_foundations_probe stdlib_base64_probe; do
  pout="$("$SWPL" run "examples/v07/$probe.swpl" 2>/dev/null)"
  prc=$?
  if [ "$prc" -eq 0 ]; then
    ok "stdlib runtime probe: $probe ($(printf '%s' "$pout" | tail -1))"
  else
    fail "stdlib runtime probe: $probe exited $prc"
  fi
done

if [ "$FAIL" -ne 0 ]; then
  echo "MATRIX FAILURES: $FAIL"
  exit 1
fi
echo "MATRIX_OK"
