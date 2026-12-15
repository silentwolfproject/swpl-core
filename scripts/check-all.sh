#!/usr/bin/env bash
# Run every supported validation command and capture ALL output in one shareable log.
set +e
FAILURES=0
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
mkdir -p logs
# Third-party libraries live outside stdlib (see libraries/README.md);
# put their installable roots on SWPL_PATH so examples can import them
# from this checkout without installing into a prefix/venv.
export SWPL_PATH="${SWPL_PATH:+$SWPL_PATH:}$ROOT/libraries/requests:$ROOT/libraries/rich:$ROOT/libraries/bs4:$ROOT/libraries/numpy:$ROOT/libraries/selenium:$ROOT/libraries/customtkinter:$ROOT/libraries/swplxl:$ROOT/libraries/swplpdf"
# Cranelift can exhaust rustc worker stack on Android/Termux ARM64; rustc requested 128 MiB after the 64 MiB retry in the latest Termux ARM64 log.
export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
LOG="$ROOT/logs/swpl_diagnostics.log"
: > "$LOG"
run(){
  printf '\n\n===== COMMAND: ' | tee -a "$LOG"
  printf '%q ' "$@" | tee -a "$LOG"
  printf '\n===== START: %s =====\n' "$(date -Is 2>/dev/null || date)" | tee -a "$LOG"
  "$@" >>"$LOG" 2>&1
  rc=$?
  printf '\n===== EXIT CODE: %s =====\n' "$rc" | tee -a "$LOG"
  if [ "$rc" -ne 0 ]; then FAILURES=$((FAILURES+1)); fi
  return 0
}
{
  echo 'SWPL DIAGNOSTIC BUNDLE'
  echo "Date: $(date -Is 2>/dev/null || date)"
  echo "OS: $(uname -a 2>&1)"
  echo "Working directory: $ROOT"
  echo "Rust: $(rustc --version 2>&1)"
  echo "Rust toolchain details: $(rustc -vV 2>&1 | tr '\n' ';')"
  echo "Installed Rust targets: $(rustup target list --installed 2>&1 | tr '\n' ';')"
  echo "Cranelift feature tree:"
  echo "Cargo: $(cargo --version 2>&1)"
  echo "C compiler: $(cc --version 2>&1 | head -n 1)"
  echo "Linker: $(ld --version 2>&1 | head -n 1)"
  echo "RUST_MIN_STACK: $RUST_MIN_STACK"
  echo "CARGO_BUILD_JOBS: $CARGO_BUILD_JOBS"
  echo "CARGO_PROFILE_DEV_DEBUG: $CARGO_PROFILE_DEV_DEBUG"
} >> "$LOG" 2>&1
run cargo tree -e features -i cranelift-codegen
run cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_test
if [ -x "$ROOT/logs/runtime_abi_test" ]; then run "$ROOT/logs/runtime_abi_test"; fi
run cc -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -fno-omit-frame-pointer tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_sanitized
if [ -x "$ROOT/logs/runtime_abi_sanitized" ]; then run env ASAN_OPTIONS=detect_leaks=0 UBSAN_OPTIONS=halt_on_error=1 "$ROOT/logs/runtime_abi_sanitized"; fi
run cargo fmt --all
run cargo fmt --all -- --check
run bash scripts/check-version-consistency.sh
run cargo check --workspace --all-targets
run cargo test --workspace --all-targets
run cargo build --workspace
run cargo run --quiet -- version
run cargo run --quiet -- check examples/hello.swpl
run cargo run --quiet -- check examples/classes.swpl
run cargo run --quiet -- check examples/native_classes_end_to_end.swpl
run cargo run --quiet -- check examples/imports.swpl
run cargo run --quiet -- check examples/operators.swpl
run cargo run --quiet -- check examples/native_smoke.swpl
run cargo run --quiet -- check examples/generic_smoke.swpl
run cargo run --quiet -- check examples/native_loops.swpl
run cargo run --quiet -- check examples/native_collections.swpl
run cargo run --quiet -- check examples/native_generic_collections.swpl
run cargo run --quiet -- check examples/stdlib_smoke.swpl
if [ -f examples/stdlib_packages.swpl ]; then run cargo run --quiet -- check examples/stdlib_packages.swpl; fi
run cargo run --quiet -- check examples/stdlib_exact_probe.swpl
run cargo run --quiet -- check examples/stdlib_foundations_probe.swpl
run cargo run --quiet -- check examples/stdlib_base64_probe.swpl
run cargo run --quiet -- check examples/stdlib_namespace_probe.swpl
run cargo run --quiet -- check examples/stdlib_missing_modules_probe.swpl
run cargo run --quiet -- check examples/stdlib_batch45_probe.swpl
run cargo run --quiet -- check examples/stdlib_batch6_probe.swpl
run cargo run --quiet -- check examples/stdlib_calendar_probe.swpl
run cargo run --quiet -- check examples/stdlib_datetime_probe.swpl
run cargo run --quiet -- check examples/python_type_alias_probe.swpl
run cargo run --quiet -- check examples/stdlib_colorsys_probe.swpl
run cargo run --quiet -- check examples/stdlib_errno_stat_probe.swpl
run cargo run --quiet -- check examples/stdlib_fnmatch_probe.swpl
run cargo run --quiet -- check examples/stdlib_glob_probe.swpl
run cargo run --quiet -- check examples/stdlib_ipaddress_probe.swpl
run cargo run --quiet -- check examples/stdlib_misc_probe.swpl
run cargo run --quiet -- check examples/stdlib_shlex_probe.swpl
run cargo run --quiet -- check examples/stdlib_struct_probe.swpl
run cargo run --quiet -- check examples/stdlib_zlib_probe.swpl
run cargo run --quiet -- check examples/crypto_probe.swpl
run cargo run --quiet -- check examples/cluster_simulation.swpl
run cargo run --quiet -- check examples/tkinter_probe.swpl
if [ -f examples/customtkinter_probe.swpl ]; then run cargo run --quiet -- check examples/customtkinter_probe.swpl; fi
if [ -f examples/customtkinter_gui.swpl ]; then run cargo run --quiet -- check examples/customtkinter_gui.swpl; fi
if [ -f examples/selenium_probe.swpl ]; then run cargo run --quiet -- check examples/selenium_probe.swpl; fi
run cargo run --quiet -- check examples/collections_python_surface.swpl
run cargo run --quiet -- check examples/python_methods_probe.swpl
run cargo run --quiet -- check examples/nested_import_probe.swpl
run cargo run --quiet -- check examples/stdlib_batch7_probe.swpl
run cargo run --quiet -- check examples/any_alias_probe.swpl
run cargo run --quiet -- check examples/for_literal_probe.swpl
run cargo run --quiet -- check examples/gc_root_regressions.swpl
run cargo run --quiet -- check examples/any_bind_first_probe.swpl
run cargo run --quiet -- check examples/with_open_json_probe.swpl
run cargo run --quiet -- check examples/decorator_builtins_probe.swpl
run cargo run --quiet -- check examples/closures.swpl
run cargo run --quiet -- check examples/tuple_python_surface.swpl
run cargo run --quiet -- check examples/python_batch2.swpl
if [ -f examples/requests_live.swpl ]; then run cargo run --quiet -- check examples/requests_live.swpl; fi
run cargo run --quiet -- check examples/subprocess_os.swpl
run cargo run --quiet -- check examples/asyncio_tasks.swpl
run cargo run --quiet -- check examples/async_coroutines.swpl
run cargo run --quiet -- check examples/quantum_statevector.swpl
run cargo run --quiet -- check examples/input_prompt.swpl
run cargo run --quiet -- check examples/websocket_probe.swpl
if [ -f examples/rich_console.swpl ]; then run cargo run --quiet -- check examples/rich_console.swpl; fi
if [ -f examples/bs4_soup.swpl ]; then run cargo run --quiet -- check examples/bs4_soup.swpl; fi
run cargo run --quiet -- check examples/foundation_zip.swpl
if [ -d libraries/swplxl ]; then run cargo run --quiet -- check examples/foundation_swplxl.swpl; fi
if [ -d libraries/swplpdf ]; then run cargo run --quiet -- check examples/foundation_swplpdf.swpl; fi
run cargo run --quiet -- check examples/foundation_sqlite3.swpl
run cargo run --quiet -- check examples/foundation_ffi_process.swpl
if [ -d libraries/requests ] && [ -d libraries/bs4 ]; then run cargo run --quiet -- check examples/requests_bs4_snippet.swpl; fi
if [ -f examples/requests_extended.swpl ]; then run cargo run --quiet -- check examples/requests_extended.swpl; fi
run cargo run --quiet -- check examples/pkg_demo/main.swpl
run cargo run --quiet -- ast examples/native_smoke.swpl
run cargo run --quiet -- build examples/native_smoke.swpl
run cargo run --quiet -- build examples/generic_smoke.swpl
run cargo run --quiet -- build examples/native_loops.swpl
run cargo run --quiet -- build examples/native_collections.swpl
run cargo run --quiet -- build examples/native_generic_collections.swpl
run cargo run --quiet -- build examples/stdlib_smoke.swpl
run cargo run --quiet -- build examples/stdlib_io_smoke.swpl
run cargo run --quiet -- build examples/tcp_loopback.swpl
run cargo run --quiet -- build examples/network_binary.swpl
run cargo run --quiet -- build examples/http_client_smoke.swpl
run cargo run --quiet -- build examples/http_hv_probe.swpl
if [ -f examples/stdlib_packages.swpl ]; then run cargo run --quiet -- build examples/stdlib_packages.swpl; fi
run cargo run --quiet -- build examples/stdlib_exact_probe.swpl
run cargo run --quiet -- build examples/stdlib_foundations_probe.swpl
run cargo run --quiet -- build examples/stdlib_base64_probe.swpl
run cargo run --quiet -- build examples/stdlib_namespace_probe.swpl
run cargo run --quiet -- build examples/stdlib_missing_modules_probe.swpl
run cargo run --quiet -- build examples/stdlib_batch45_probe.swpl
run cargo run --quiet -- build examples/stdlib_batch6_probe.swpl
run cargo run --quiet -- build examples/stdlib_calendar_probe.swpl
run cargo run --quiet -- build examples/stdlib_datetime_probe.swpl
run cargo run --quiet -- build examples/python_type_alias_probe.swpl
run cargo run --quiet -- build examples/stdlib_colorsys_probe.swpl
run cargo run --quiet -- build examples/stdlib_errno_stat_probe.swpl
run cargo run --quiet -- build examples/stdlib_fnmatch_probe.swpl
run cargo run --quiet -- build examples/stdlib_glob_probe.swpl
run cargo run --quiet -- build examples/stdlib_ipaddress_probe.swpl
run cargo run --quiet -- build examples/stdlib_misc_probe.swpl
run cargo run --quiet -- build examples/stdlib_shlex_probe.swpl
run cargo run --quiet -- build examples/stdlib_struct_probe.swpl
run cargo run --quiet -- build examples/stdlib_zlib_probe.swpl
run cargo run --quiet -- build examples/crypto_probe.swpl
run cargo run --quiet -- build examples/cluster_simulation.swpl
run cargo run --quiet -- build examples/tkinter_probe.swpl
if [ -f examples/customtkinter_probe.swpl ]; then run cargo run --quiet -- build examples/customtkinter_probe.swpl; fi
if [ -f examples/customtkinter_gui.swpl ]; then run cargo run --quiet -- build examples/customtkinter_gui.swpl; fi
if [ -f examples/selenium_probe.swpl ]; then run cargo run --quiet -- build examples/selenium_probe.swpl; fi
run cargo run --quiet -- build examples/collections_python_surface.swpl
run cargo run --quiet -- build examples/python_methods_probe.swpl
run cargo run --quiet -- build examples/nested_import_probe.swpl
run cargo run --quiet -- build examples/stdlib_batch7_probe.swpl
run cargo run --quiet -- build examples/any_alias_probe.swpl
run cargo run --quiet -- build examples/for_literal_probe.swpl
run cargo run --quiet -- build examples/gc_root_regressions.swpl
run cargo run --quiet -- build examples/any_bind_first_probe.swpl
run cargo run --quiet -- build examples/with_open_json_probe.swpl
run cargo run --quiet -- build examples/decorator_builtins_probe.swpl
run cargo run --quiet -- build examples/closures.swpl
run cargo run --quiet -- build examples/tuple_python_surface.swpl
if [ -f examples/requests_live.swpl ]; then run cargo run --quiet -- build examples/requests_live.swpl; fi
run cargo run --quiet -- build examples/subprocess_os.swpl
run cargo run --quiet -- build examples/asyncio_tasks.swpl
run cargo run --quiet -- build examples/async_coroutines.swpl
run cargo run --quiet -- build examples/quantum_statevector.swpl
run cargo run --quiet -- build examples/input_prompt.swpl
run cargo run --quiet -- build examples/websocket_probe.swpl
if [ -f examples/rich_console.swpl ]; then run cargo run --quiet -- build examples/rich_console.swpl; fi
if [ -f examples/bs4_soup.swpl ]; then run cargo run --quiet -- build examples/bs4_soup.swpl; fi
run cargo run --quiet -- build examples/foundation_zip.swpl
if [ -d libraries/swplxl ]; then run cargo run --quiet -- build examples/foundation_swplxl.swpl; fi
if [ -d libraries/swplpdf ]; then run cargo run --quiet -- build examples/foundation_swplpdf.swpl; fi
run cargo run --quiet -- build examples/foundation_sqlite3.swpl
run cargo run --quiet -- build examples/foundation_ffi_process.swpl
if [ -d libraries/requests ] && [ -d libraries/bs4 ]; then run cargo run --quiet -- build examples/requests_bs4_snippet.swpl; fi
if [ -f examples/requests_extended.swpl ]; then run cargo run --quiet -- build examples/requests_extended.swpl; fi
run cargo run --quiet -- build examples/typed_field_init.swpl
run cargo run --quiet -- build examples/typed_hir_direct.swpl
run cargo run --quiet -- build examples/typed_hir_exception.swpl
run cargo run --quiet -- build examples/typed_hir_try.swpl
run cargo run --quiet -- build examples/string_key_maps.swpl
run cargo run --quiet -- build examples/string_helpers.swpl
run cargo run --quiet -- build examples/global_imports.swpl
run cargo run --quiet -- build examples/global_init_error.swpl
run cargo run --quiet -- build examples/gc_dynamic_any.swpl
run cargo run --quiet -- build examples/sys_services.swpl
run cargo run --quiet -- build examples/input_eof.swpl
run cargo run --quiet -- build examples/string_equality.swpl
run cargo run --quiet -- build examples/exceptions.swpl
run cargo run --quiet -- build examples/finally_control_flow.swpl
run cargo run --quiet -- build examples/finally_exception.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl --release
if [ -x "$ROOT/examples/build/native_smoke" ]; then run "$ROOT/examples/build/native_smoke"; fi
if [ -x "$ROOT/examples/build/generic_smoke" ]; then run "$ROOT/examples/build/generic_smoke"; fi
if [ -x "$ROOT/examples/build/native_loops" ]; then run "$ROOT/examples/build/native_loops"; fi
if [ -x "$ROOT/examples/build/native_collections" ]; then run "$ROOT/examples/build/native_collections"; fi
if [ -x "$ROOT/examples/build/native_generic_collections" ]; then run "$ROOT/examples/build/native_generic_collections"; fi
if [ -x "$ROOT/examples/build/stdlib_smoke" ]; then run "$ROOT/examples/build/stdlib_smoke"; fi
if [ -x "$ROOT/examples/build/stdlib_io_smoke" ]; then run "$ROOT/examples/build/stdlib_io_smoke"; fi
if [ -x "$ROOT/examples/build/tcp_loopback" ]; then run "$ROOT/examples/build/tcp_loopback"; fi
if [ -x "$ROOT/examples/build/network_binary" ]; then run "$ROOT/examples/build/network_binary"; fi
if [ -x "$ROOT/examples/build/http_client_smoke" ]; then run bash scripts/test-http-smoke.sh examples/build/http_client_smoke; fi
if [ -x "$ROOT/examples/build/http_hv_probe" ]; then run bash scripts/test-http-hv-smoke.sh examples/build/http_hv_probe; fi
if [ -x "$ROOT/examples/build/stdlib_packages" ]; then run "$ROOT/examples/build/stdlib_packages"; fi
if [ -x "$ROOT/examples/build/stdlib_exact_probe" ]; then run "$ROOT/examples/build/stdlib_exact_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_foundations_probe" ]; then run "$ROOT/examples/build/stdlib_foundations_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_base64_probe" ]; then run "$ROOT/examples/build/stdlib_base64_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_namespace_probe" ]; then run "$ROOT/examples/build/stdlib_namespace_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_missing_modules_probe" ]; then run "$ROOT/examples/build/stdlib_missing_modules_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_batch45_probe" ]; then run "$ROOT/examples/build/stdlib_batch45_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_batch6_probe" ]; then run "$ROOT/examples/build/stdlib_batch6_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_calendar_probe" ]; then run "$ROOT/examples/build/stdlib_calendar_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_datetime_probe" ]; then run "$ROOT/examples/build/stdlib_datetime_probe"; fi
if [ -x "$ROOT/examples/build/python_type_alias_probe" ]; then run "$ROOT/examples/build/python_type_alias_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_colorsys_probe" ]; then run "$ROOT/examples/build/stdlib_colorsys_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_errno_stat_probe" ]; then run "$ROOT/examples/build/stdlib_errno_stat_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_fnmatch_probe" ]; then run "$ROOT/examples/build/stdlib_fnmatch_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_glob_probe" ]; then run "$ROOT/examples/build/stdlib_glob_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_ipaddress_probe" ]; then run "$ROOT/examples/build/stdlib_ipaddress_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_misc_probe" ]; then run "$ROOT/examples/build/stdlib_misc_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_shlex_probe" ]; then run "$ROOT/examples/build/stdlib_shlex_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_struct_probe" ]; then run "$ROOT/examples/build/stdlib_struct_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_zlib_probe" ]; then run "$ROOT/examples/build/stdlib_zlib_probe"; fi
if [ -x "$ROOT/examples/build/crypto_probe" ]; then run "$ROOT/examples/build/crypto_probe"; fi
if [ -x "$ROOT/examples/build/cluster_simulation" ]; then run "$ROOT/examples/build/cluster_simulation"; fi
if [ -x "$ROOT/examples/build/tkinter_probe" ]; then run "$ROOT/examples/build/tkinter_probe"; fi
if [ -x "$ROOT/examples/build/customtkinter_probe" ]; then run "$ROOT/examples/build/customtkinter_probe"; fi
if [ -x "$ROOT/examples/build/customtkinter_gui" ]; then run "$ROOT/examples/build/customtkinter_gui"; fi
if [ -x "$ROOT/examples/build/selenium_probe" ]; then run "$ROOT/examples/build/selenium_probe"; fi
if [ -x "$ROOT/examples/build/collections_python_surface" ]; then run "$ROOT/examples/build/collections_python_surface"; fi
if [ -x "$ROOT/examples/build/python_methods_probe" ]; then run "$ROOT/examples/build/python_methods_probe"; fi
if [ -x "$ROOT/examples/build/nested_import_probe" ]; then run "$ROOT/examples/build/nested_import_probe"; fi
if [ -x "$ROOT/examples/build/stdlib_batch7_probe" ]; then run "$ROOT/examples/build/stdlib_batch7_probe"; fi
if [ -x "$ROOT/examples/build/any_alias_probe" ]; then run "$ROOT/examples/build/any_alias_probe"; fi
if [ -x "$ROOT/examples/build/for_literal_probe" ]; then run "$ROOT/examples/build/for_literal_probe"; fi
if [ -x "$ROOT/examples/build/gc_root_regressions" ]; then run "$ROOT/examples/build/gc_root_regressions"; fi
if [ -x "$ROOT/examples/build/any_bind_first_probe" ]; then run "$ROOT/examples/build/any_bind_first_probe"; fi
if [ -x "$ROOT/examples/build/with_open_json_probe" ]; then run "$ROOT/examples/build/with_open_json_probe"; fi
if [ -x "$ROOT/examples/build/decorator_builtins_probe" ]; then run "$ROOT/examples/build/decorator_builtins_probe"; fi
if [ -x "$ROOT/examples/build/closures" ]; then run "$ROOT/examples/build/closures"; fi
if [ -x "$ROOT/examples/build/tuple_python_surface" ]; then run "$ROOT/examples/build/tuple_python_surface"; fi
if [ -x "$ROOT/examples/build/websocket_probe" ]; then run bash scripts/test-websocket-smoke.sh examples/build/websocket_probe; fi
run cargo run --quiet -- run examples/python_batch2.swpl
if [ -x "$ROOT/examples/build/requests_live" ]; then run bash scripts/test-requests-smoke.sh examples/build/requests_live; fi
if [ -x "$ROOT/examples/build/requests_extended" ]; then run bash scripts/test-requests-extended-smoke.sh examples/build/requests_extended; fi
if [ -x "$ROOT/examples/build/rich_console" ]; then run "$ROOT/examples/build/rich_console"; fi
if [ -x "$ROOT/examples/build/bs4_soup" ]; then run "$ROOT/examples/build/bs4_soup"; fi
if [ -x "$ROOT/examples/build/foundation_zip" ]; then run "$ROOT/examples/build/foundation_zip"; fi
if [ -x "$ROOT/examples/build/foundation_swplxl" ]; then run "$ROOT/examples/build/foundation_swplxl"; fi
if [ -x "$ROOT/examples/build/foundation_swplpdf" ]; then run "$ROOT/examples/build/foundation_swplpdf"; fi
if [ -x "$ROOT/examples/build/foundation_sqlite3" ]; then run "$ROOT/examples/build/foundation_sqlite3"; fi
if [ -x "$ROOT/examples/build/foundation_ffi_process" ]; then run "$ROOT/examples/build/foundation_ffi_process"; fi
if [ -x "$ROOT/examples/build/requests_bs4_snippet" ]; then run bash scripts/test-requests-bs4-snippet.sh "$ROOT/target/debug/swpl"; fi
if [ -x "$ROOT/examples/build/subprocess_os" ]; then run "$ROOT/examples/build/subprocess_os"; fi
if [ -x "$ROOT/examples/build/asyncio_tasks" ]; then run "$ROOT/examples/build/asyncio_tasks"; fi
if [ -x "$ROOT/examples/build/async_coroutines" ]; then run "$ROOT/examples/build/async_coroutines"; fi
if [ -x "$ROOT/examples/build/quantum_statevector" ]; then run "$ROOT/examples/build/quantum_statevector"; fi
if [ -x "$ROOT/examples/build/input_prompt" ]; then run bash -c 'printf "Ada\nsecond line\n" | "$1"' _ "$ROOT/examples/build/input_prompt"; fi
run bash -c 'cd examples/pkg_demo && cargo run --quiet --manifest-path ../../Cargo.toml run main.swpl'
if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists openssl && command -v openssl >/dev/null 2>&1; then
  run cargo run --quiet -- build examples/http_tls_smoke.swpl
  run cargo run --quiet -- build examples/http_tls_reject.swpl
  if [ -x "$ROOT/examples/build/http_tls_smoke" ]; then run bash scripts/test-tls-smoke.sh; fi
fi
if [ -x "$ROOT/examples/build/typed_field_init" ]; then run "$ROOT/examples/build/typed_field_init"; fi
if [ -x "$ROOT/examples/build/typed_hir_direct" ]; then run "$ROOT/examples/build/typed_hir_direct"; fi
if [ -x "$ROOT/examples/build/typed_hir_try" ]; then
  run bash -c 'output=$("$1" 2>&1) || exit $?; printf "%s\n" "$output" | grep -q "finally on return"' _ "$ROOT/examples/build/typed_hir_try"
fi
if [ -x "$ROOT/examples/build/typed_hir_exception" ]; then
  run bash -c 'output=$("$1" 2>&1); status=$?; test "$status" -eq 1 && printf "%s\n" "$output" | grep -q ValueError && ! printf "%s\n" "$output" | grep -q 999' _ "$ROOT/examples/build/typed_hir_exception"
fi
if [ -x "$ROOT/examples/build/string_key_maps" ]; then run "$ROOT/examples/build/string_key_maps"; fi
if [ -x "$ROOT/examples/build/string_helpers" ]; then run "$ROOT/examples/build/string_helpers"; fi
if [ -x "$ROOT/examples/build/global_imports" ]; then run "$ROOT/examples/build/global_imports"; fi
if [ -x "$ROOT/examples/build/global_init_error" ]; then
  run bash -c 'output=$("$1" 2>&1); status=$?; test "$status" -eq 1 && printf "%s\n" "$output" | grep -q NameError && ! printf "%s\n" "$output" | grep -q 999' _ "$ROOT/examples/build/global_init_error"
fi
if [ -x "$ROOT/examples/build/gc_dynamic_any" ]; then run "$ROOT/examples/build/gc_dynamic_any"; fi
if [ -x "$ROOT/examples/build/sys_services" ]; then run "$ROOT/examples/build/sys_services"; fi
if [ -x "$ROOT/examples/build/input_eof" ]; then run bash -c '"$1" < /dev/null' _ "$ROOT/examples/build/input_eof"; fi
if [ -x "$ROOT/examples/build/input_eof" ]; then run bash -c 'printf "\n" | "$1"' _ "$ROOT/examples/build/input_eof"; fi
if [ -x "$ROOT/examples/build/string_equality" ]; then run "$ROOT/examples/build/string_equality"; fi
if [ -x "$ROOT/examples/build/exceptions" ]; then run "$ROOT/examples/build/exceptions"; fi
if [ -x "$ROOT/examples/build/finally_control_flow" ]; then run "$ROOT/examples/build/finally_control_flow"; fi
if [ -x "$ROOT/examples/build/finally_exception" ]; then run "$ROOT/examples/build/finally_exception"; fi
if [ -x "$ROOT/examples/build/native_classes_end_to_end" ]; then run "$ROOT/examples/build/native_classes_end_to_end"; fi
run bash scripts/test-package-manager.sh
run bash scripts/test-small-to-large.sh
# DCE size gate: unused imported functions must be pruned from the
# object and runtime section GC must keep hello-world binaries lean
# (Linux/Android; see scripts/test-dce-size.sh).
run bash scripts/test-dce-size.sh
# CPython-vs-SWPL stdlib parity gate: REQUIRED names must exist under exact
# Python names in every SWPL module. BROWSER=/bin/true is belt-and-braces on
# top of the harness's own webbrowser patch (CPython `antigravity` opens a
# browser at import time — never let it launch).
run env BROWSER=/bin/true python3 scripts/check_stdlib_parity.py --strict
# DEFLATE/ZIP_DEFLATED interop pin against CPython zlib/zipfile:
# SWPL streams read by CPython and CPython streams/levels 0/1/6/9 read
# by SWPL, in both zlib-wrapped and raw forms (needs the debug binary
# built above).
run python3 scripts/test_zlib_zip_interop.py
# Perf regression gate: SWPL must not lose to CPython on the bench subset
# (checksum-exact; full table via scripts/bench/run_bench.py 3).
# Best-of-5: the subset cases run in ~0.1-2 s, where best-of-2 timing
# noise alone can flip a >1.0x case below the floor on a loaded host.
run python3 scripts/bench/run_bench.py 5 --no-write --min-ratio=1.0 file_io map_ops loop_sum sieve
run bash scripts/test-installer.sh
printf '\n===== DIAGNOSTIC RUN COMPLETE =====\n' | tee -a "$LOG"
printf 'Log file: %s\n' "$LOG"
if [ "$FAILURES" -ne 0 ]; then printf 'FAILED COMMANDS: %s\n' "$FAILURES" | tee -a "$LOG"; exit 1; fi
printf 'ALL VALIDATION COMMANDS PASSED\n' | tee -a "$LOG"
