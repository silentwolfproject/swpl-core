#!/usr/bin/env bash
# SWPL release smoke: build the compiler, run the workspace tests,
# run the core/stdlib/package examples, and exercise the live `requests`
# package against a local test server when the companion libraries are
# present next to this checkout; otherwise those steps are skipped.
# Exits non-zero on the first failure (after reporting it). Run from
# anywhere; paths are workspace-relative.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
FAILURES=0
step() {
  printf '\n== %s ==\n' "$1"
}
run() {
  step "$*"
  "$@"
  rc=$?
  if [ "$rc" -ne 0 ]; then
    echo "FAIL (exit $rc): $*"
    FAILURES=$((FAILURES + 1))
  fi
  return 0
}
export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"
# Third-party libraries (libraries/, not stdlib) -- see libraries/README.md.
export SWPL_PATH="${SWPL_PATH:+$SWPL_PATH:}$ROOT/libraries/requests:$ROOT/libraries/rich:$ROOT/libraries/bs4:$ROOT/libraries/numpy:$ROOT/libraries/selenium:$ROOT/libraries/customtkinter:$ROOT/libraries/swplxl:$ROOT/libraries/swplpdf"
run cargo test --workspace
run cargo build --workspace
SWPL="$ROOT/target/debug/swpl"
run "$SWPL" version
run "$SWPL" run examples/hello.swpl
run "$SWPL" run examples/native_smoke.swpl
run "$SWPL" run examples/stdlib_smoke.swpl
if [ -f examples/stdlib_packages.swpl ]; then
  run "$SWPL" run examples/stdlib_packages.swpl
else
  step "stdlib_packages (skipped: companion library example not present)"
fi
run "$SWPL" run examples/stdlib_exact_probe.swpl
run "$SWPL" run examples/stdlib_foundations_probe.swpl
run "$SWPL" run examples/stdlib_base64_probe.swpl
run "$SWPL" run examples/crypto_probe.swpl
run "$SWPL" run examples/cluster_simulation.swpl
run "$SWPL" run examples/tkinter_probe.swpl
# Examples depending on companion libraries (separate repositories, see
# libraries/README.md) run only when those examples are present locally.
for ex in customtkinter_probe customtkinter_gui selenium_probe rich_console bs4_soup; do
  if [ -f "examples/$ex.swpl" ]; then
    run "$SWPL" run "examples/$ex.swpl"
  else
    step "$ex (skipped: companion library example not present)"
  fi
done
run "$SWPL" run examples/collections_python_surface.swpl
run "$SWPL" run examples/foundation_zip.swpl
# foundation_swplxl / foundation_swplpdf import companion libraries that
# live outside swpl-core (libraries/, gitignored local checkouts); run
# them only when those checkouts are present, skip honestly otherwise.
for pair in "foundation_swplxl swplxl" "foundation_swplpdf swplpdf"; do
  ex="${pair%% *}"; lib="${pair##* }"
  if [ -d "libraries/$lib" ]; then
    run "$SWPL" run "examples/$ex.swpl"
  else
    step "$ex (skipped: companion library libraries/$lib not present)"
  fi
done
# FFI examples link libsqlite3; skip cleanly where it is absent.
if ldconfig -p 2>/dev/null | grep -q libsqlite3 || [ -e /usr/lib/libsqlite3.so ] || [ -e /usr/lib64/libsqlite3.so ]; then
  for ex in foundation_sqlite3 foundation_ffi_process; do
    run "$SWPL" run "examples/$ex.swpl"
  done
else
  step "foundation_sqlite3/foundation_ffi_process (skipped: libsqlite3 not found)"
fi
if [ -d libraries/requests ] && [ -d libraries/bs4 ]; then
  run bash scripts/test-requests-bs4-snippet.sh "$SWPL"
else
  step "requests_bs4_snippet (skipped: companion libraries/requests or libraries/bs4 not present)"
fi
run "$SWPL" run examples/python_batch2.swpl
run "$SWPL" run examples/pkg_demo/main.swpl
if [ -f examples/requests_live.swpl ]; then
  run "$SWPL" build examples/requests_live.swpl
  run bash scripts/test-requests-smoke.sh examples/build/requests_live
  run "$SWPL" build examples/requests_extended.swpl
  run bash scripts/test-requests-extended-smoke.sh examples/build/requests_extended
else
  step "requests library examples (skipped: companion library not present)"
fi
run "$SWPL" run examples/subprocess_os.swpl
run "$SWPL" run examples/asyncio_tasks.swpl
run "$SWPL" run examples/async_coroutines.swpl
run "$SWPL" run examples/quantum_statevector.swpl
run bash scripts/test-package-manager.sh
run "$SWPL" build examples/websocket_probe.swpl
run bash scripts/test-websocket-smoke.sh examples/build/websocket_probe
run "$SWPL" build examples/input_prompt.swpl
run bash -c 'printf "Ada\nsecond line\n" | "$1"' _ "$ROOT/examples/build/input_prompt"
# Python-parity examples: facebook_comments against its local mock server
# (2 pages over one keep-alive connection), and the group_facebook port's
# offline smoke mode (no network, no live Facebook login).
if [ -f examples/facebook_comments.swpl ]; then
  run "$SWPL" build examples/facebook_comments.swpl
  run bash scripts/test-facebook-comments-smoke.sh examples/build/facebook_comments
  run "$SWPL" build examples/group_facebook.swpl
  run bash -c '"$1" smoke' _ "$ROOT/examples/build/group_facebook"
else
  step "facebook parity examples (skipped: companion library examples not present)"
fi
# C runtime under ASan+UBSan (scripts/bench/run_asan.sh, results in
# scripts/bench/ASAN_RESULTS.md).
run bash scripts/bench/run_asan.sh
# Facebook Python-parity proof (scripts/bench/run_facebook_parity.py) needs
# the original scraping/main.py, which is not shipped in this repo; run it
# when the original is present next to the checkout (or via the env var).
FB_PY="${SWPL_FACEBOOK_PYTHON_MAIN:-/run/media/juanhulu/DATA/Project/Python/scraping/main.py}"
if [ -f "$FB_PY" ]; then
  run python3 scripts/bench/run_facebook_parity.py --runs 3 --python "$FB_PY"
else
  step "facebook parity (skipped: python original not found at $FB_PY)"
fi
# Full SWPL-vs-CPython benchmark (scripts/bench/run_bench.py) rewrites
# BENCHMARK_RESULTS.md, so it is opt-in here; run it for release numbers with:
#   SWPL_RUN_BENCH=1 bash scripts/smoke.sh
if [ "${SWPL_RUN_BENCH:-0}" = "1" ]; then
  run python3 scripts/bench/run_bench.py "${SWPL_BENCH_REPS:-3}"
fi
if [ "$FAILURES" -ne 0 ]; then
  echo "smoke: $FAILURES failure(s)"
  exit 1
fi
echo "smoke: all checks passed"
