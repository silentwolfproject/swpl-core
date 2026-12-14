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
run cargo run --quiet -- check examples/v07/stdlib_packages.swpl
run cargo run --quiet -- check examples/v07/stdlib_exact_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_foundations_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_base64_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_namespace_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_missing_modules_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_batch45_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_batch6_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_calendar_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_datetime_probe.swpl
run cargo run --quiet -- check examples/v07/python_type_alias_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_colorsys_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_errno_stat_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_fnmatch_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_glob_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_ipaddress_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_misc_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_shlex_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_struct_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_zlib_probe.swpl
run cargo run --quiet -- check examples/v07/crypto_probe.swpl
run cargo run --quiet -- check examples/v07/cluster_simulation.swpl
run cargo run --quiet -- check examples/v07/tkinter_probe.swpl
if [ -f examples/v07/customtkinter_probe.swpl ]; then run cargo run --quiet -- check examples/v07/customtkinter_probe.swpl; fi
if [ -f examples/v07/customtkinter_gui.swpl ]; then run cargo run --quiet -- check examples/v07/customtkinter_gui.swpl; fi
run cargo run --quiet -- check examples/v07/selenium_probe.swpl
run cargo run --quiet -- check examples/v07/collections_python_surface.swpl
run cargo run --quiet -- check examples/v07/python_methods_probe.swpl
run cargo run --quiet -- check examples/v07/nested_import_probe.swpl
run cargo run --quiet -- check examples/v07/stdlib_batch7_probe.swpl
run cargo run --quiet -- check examples/v07/any_alias_probe.swpl
run cargo run --quiet -- check examples/v07/for_literal_probe.swpl
run cargo run --quiet -- check examples/v07/gc_root_regressions.swpl
run cargo run --quiet -- check examples/v07/any_bind_first_probe.swpl
run cargo run --quiet -- check examples/v07/with_open_json_probe.swpl
run cargo run --quiet -- check examples/v07/decorator_builtins_probe.swpl
run cargo run --quiet -- check examples/v07/closures.swpl
run cargo run --quiet -- check examples/v07/tuple_python_surface.swpl
run cargo run --quiet -- check examples/v07/python_batch2.swpl
run cargo run --quiet -- check examples/v07/requests_live.swpl
run cargo run --quiet -- check examples/v07/subprocess_os.swpl
run cargo run --quiet -- check examples/v07/asyncio_tasks.swpl
run cargo run --quiet -- check examples/v07/async_coroutines.swpl
run cargo run --quiet -- check examples/v07/quantum_statevector.swpl
run cargo run --quiet -- check examples/v07/input_prompt.swpl
run cargo run --quiet -- check examples/v07/websocket_probe.swpl
run cargo run --quiet -- check examples/v07/rich_console.swpl
run cargo run --quiet -- check examples/v07/bs4_soup.swpl
run cargo run --quiet -- check examples/v07/foundation_zip.swpl
run cargo run --quiet -- check examples/v07/foundation_swplxl.swpl
run cargo run --quiet -- check examples/v07/foundation_swplpdf.swpl
run cargo run --quiet -- check examples/v07/foundation_sqlite3.swpl
run cargo run --quiet -- check examples/v07/foundation_ffi_process.swpl
run cargo run --quiet -- check examples/v07/requests_bs4_snippet.swpl
run cargo run --quiet -- check examples/v07/requests_extended.swpl
run cargo run --quiet -- check examples/pkg_demo/main.swpl
run cargo run --quiet -- ast examples/native_smoke.swpl
run cargo run --quiet -- build examples/native_smoke.swpl
run cargo run --quiet -- build examples/generic_smoke.swpl
run cargo run --quiet -- build examples/native_loops.swpl
run cargo run --quiet -- build examples/native_collections.swpl
run cargo run --quiet -- build examples/native_generic_collections.swpl
run cargo run --quiet -- build examples/stdlib_smoke.swpl
run cargo run --quiet -- build examples/v07/stdlib_io_smoke.swpl
run cargo run --quiet -- build examples/v07/tcp_loopback.swpl
run cargo run --quiet -- build examples/v07/network_binary.swpl
run cargo run --quiet -- build examples/v07/http_client_smoke.swpl
run cargo run --quiet -- build examples/v07/http_hv_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_packages.swpl
run cargo run --quiet -- build examples/v07/stdlib_exact_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_foundations_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_base64_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_namespace_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_missing_modules_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_batch45_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_batch6_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_calendar_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_datetime_probe.swpl
run cargo run --quiet -- build examples/v07/python_type_alias_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_colorsys_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_errno_stat_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_fnmatch_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_glob_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_ipaddress_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_misc_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_shlex_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_struct_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_zlib_probe.swpl
run cargo run --quiet -- build examples/v07/crypto_probe.swpl
run cargo run --quiet -- build examples/v07/cluster_simulation.swpl
run cargo run --quiet -- build examples/v07/tkinter_probe.swpl
if [ -f examples/v07/customtkinter_probe.swpl ]; then run cargo run --quiet -- build examples/v07/customtkinter_probe.swpl; fi
if [ -f examples/v07/customtkinter_gui.swpl ]; then run cargo run --quiet -- build examples/v07/customtkinter_gui.swpl; fi
run cargo run --quiet -- build examples/v07/selenium_probe.swpl
run cargo run --quiet -- build examples/v07/collections_python_surface.swpl
run cargo run --quiet -- build examples/v07/python_methods_probe.swpl
run cargo run --quiet -- build examples/v07/nested_import_probe.swpl
run cargo run --quiet -- build examples/v07/stdlib_batch7_probe.swpl
run cargo run --quiet -- build examples/v07/any_alias_probe.swpl
run cargo run --quiet -- build examples/v07/for_literal_probe.swpl
run cargo run --quiet -- build examples/v07/gc_root_regressions.swpl
run cargo run --quiet -- build examples/v07/any_bind_first_probe.swpl
run cargo run --quiet -- build examples/v07/with_open_json_probe.swpl
run cargo run --quiet -- build examples/v07/decorator_builtins_probe.swpl
run cargo run --quiet -- build examples/v07/closures.swpl
run cargo run --quiet -- build examples/v07/tuple_python_surface.swpl
run cargo run --quiet -- build examples/v07/requests_live.swpl
run cargo run --quiet -- build examples/v07/subprocess_os.swpl
run cargo run --quiet -- build examples/v07/asyncio_tasks.swpl
run cargo run --quiet -- build examples/v07/async_coroutines.swpl
run cargo run --quiet -- build examples/v07/quantum_statevector.swpl
run cargo run --quiet -- build examples/v07/input_prompt.swpl
run cargo run --quiet -- build examples/v07/websocket_probe.swpl
run cargo run --quiet -- build examples/v07/rich_console.swpl
run cargo run --quiet -- build examples/v07/bs4_soup.swpl
run cargo run --quiet -- build examples/v07/foundation_zip.swpl
run cargo run --quiet -- build examples/v07/foundation_swplxl.swpl
run cargo run --quiet -- build examples/v07/foundation_swplpdf.swpl
run cargo run --quiet -- build examples/v07/foundation_sqlite3.swpl
run cargo run --quiet -- build examples/v07/foundation_ffi_process.swpl
run cargo run --quiet -- build examples/v07/requests_bs4_snippet.swpl
run cargo run --quiet -- build examples/v07/requests_extended.swpl
run cargo run --quiet -- build examples/v07/typed_field_init.swpl
run cargo run --quiet -- build examples/v07/typed_hir_direct.swpl
run cargo run --quiet -- build examples/v07/typed_hir_exception.swpl
run cargo run --quiet -- build examples/v07/typed_hir_try.swpl
run cargo run --quiet -- build examples/v07/string_key_maps.swpl
run cargo run --quiet -- build examples/v07/string_helpers.swpl
run cargo run --quiet -- build examples/v07/global_imports.swpl
run cargo run --quiet -- build examples/v07/global_init_error.swpl
run cargo run --quiet -- build examples/v07/gc_dynamic_any.swpl
run cargo run --quiet -- build examples/v07/sys_services.swpl
run cargo run --quiet -- build examples/v07/input_eof.swpl
run cargo run --quiet -- build examples/v07/string_equality.swpl
run cargo run --quiet -- build examples/v07/exceptions.swpl
run cargo run --quiet -- build examples/v07/finally_control_flow.swpl
run cargo run --quiet -- build examples/v07/finally_exception.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl --release
if [ -x "$ROOT/examples/build/native_smoke" ]; then run "$ROOT/examples/build/native_smoke"; fi
if [ -x "$ROOT/examples/build/generic_smoke" ]; then run "$ROOT/examples/build/generic_smoke"; fi
if [ -x "$ROOT/examples/build/native_loops" ]; then run "$ROOT/examples/build/native_loops"; fi
if [ -x "$ROOT/examples/build/native_collections" ]; then run "$ROOT/examples/build/native_collections"; fi
if [ -x "$ROOT/examples/build/native_generic_collections" ]; then run "$ROOT/examples/build/native_generic_collections"; fi
if [ -x "$ROOT/examples/build/stdlib_smoke" ]; then run "$ROOT/examples/build/stdlib_smoke"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_io_smoke" ]; then run "$ROOT/examples/v07/build/stdlib_io_smoke"; fi
if [ -x "$ROOT/examples/v07/build/tcp_loopback" ]; then run "$ROOT/examples/v07/build/tcp_loopback"; fi
if [ -x "$ROOT/examples/v07/build/network_binary" ]; then run "$ROOT/examples/v07/build/network_binary"; fi
if [ -x "$ROOT/examples/v07/build/http_client_smoke" ]; then run bash scripts/test-http-smoke.sh examples/v07/build/http_client_smoke; fi
if [ -x "$ROOT/examples/v07/build/http_hv_probe" ]; then run bash scripts/test-http-hv-smoke.sh examples/v07/build/http_hv_probe; fi
if [ -x "$ROOT/examples/v07/build/stdlib_packages" ]; then run "$ROOT/examples/v07/build/stdlib_packages"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_exact_probe" ]; then run "$ROOT/examples/v07/build/stdlib_exact_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_foundations_probe" ]; then run "$ROOT/examples/v07/build/stdlib_foundations_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_base64_probe" ]; then run "$ROOT/examples/v07/build/stdlib_base64_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_namespace_probe" ]; then run "$ROOT/examples/v07/build/stdlib_namespace_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_missing_modules_probe" ]; then run "$ROOT/examples/v07/build/stdlib_missing_modules_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_batch45_probe" ]; then run "$ROOT/examples/v07/build/stdlib_batch45_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_batch6_probe" ]; then run "$ROOT/examples/v07/build/stdlib_batch6_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_calendar_probe" ]; then run "$ROOT/examples/v07/build/stdlib_calendar_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_datetime_probe" ]; then run "$ROOT/examples/v07/build/stdlib_datetime_probe"; fi
if [ -x "$ROOT/examples/v07/build/python_type_alias_probe" ]; then run "$ROOT/examples/v07/build/python_type_alias_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_colorsys_probe" ]; then run "$ROOT/examples/v07/build/stdlib_colorsys_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_errno_stat_probe" ]; then run "$ROOT/examples/v07/build/stdlib_errno_stat_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_fnmatch_probe" ]; then run "$ROOT/examples/v07/build/stdlib_fnmatch_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_glob_probe" ]; then run "$ROOT/examples/v07/build/stdlib_glob_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_ipaddress_probe" ]; then run "$ROOT/examples/v07/build/stdlib_ipaddress_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_misc_probe" ]; then run "$ROOT/examples/v07/build/stdlib_misc_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_shlex_probe" ]; then run "$ROOT/examples/v07/build/stdlib_shlex_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_struct_probe" ]; then run "$ROOT/examples/v07/build/stdlib_struct_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_zlib_probe" ]; then run "$ROOT/examples/v07/build/stdlib_zlib_probe"; fi
if [ -x "$ROOT/examples/v07/build/crypto_probe" ]; then run "$ROOT/examples/v07/build/crypto_probe"; fi
if [ -x "$ROOT/examples/v07/build/cluster_simulation" ]; then run "$ROOT/examples/v07/build/cluster_simulation"; fi
if [ -x "$ROOT/examples/v07/build/tkinter_probe" ]; then run "$ROOT/examples/v07/build/tkinter_probe"; fi
if [ -x "$ROOT/examples/v07/build/customtkinter_probe" ]; then run "$ROOT/examples/v07/build/customtkinter_probe"; fi
if [ -x "$ROOT/examples/v07/build/customtkinter_gui" ]; then run "$ROOT/examples/v07/build/customtkinter_gui"; fi
if [ -x "$ROOT/examples/v07/build/selenium_probe" ]; then run "$ROOT/examples/v07/build/selenium_probe"; fi
if [ -x "$ROOT/examples/v07/build/collections_python_surface" ]; then run "$ROOT/examples/v07/build/collections_python_surface"; fi
if [ -x "$ROOT/examples/v07/build/python_methods_probe" ]; then run "$ROOT/examples/v07/build/python_methods_probe"; fi
if [ -x "$ROOT/examples/v07/build/nested_import_probe" ]; then run "$ROOT/examples/v07/build/nested_import_probe"; fi
if [ -x "$ROOT/examples/v07/build/stdlib_batch7_probe" ]; then run "$ROOT/examples/v07/build/stdlib_batch7_probe"; fi
if [ -x "$ROOT/examples/v07/build/any_alias_probe" ]; then run "$ROOT/examples/v07/build/any_alias_probe"; fi
if [ -x "$ROOT/examples/v07/build/for_literal_probe" ]; then run "$ROOT/examples/v07/build/for_literal_probe"; fi
if [ -x "$ROOT/examples/v07/build/gc_root_regressions" ]; then run "$ROOT/examples/v07/build/gc_root_regressions"; fi
if [ -x "$ROOT/examples/v07/build/any_bind_first_probe" ]; then run "$ROOT/examples/v07/build/any_bind_first_probe"; fi
if [ -x "$ROOT/examples/v07/build/with_open_json_probe" ]; then run "$ROOT/examples/v07/build/with_open_json_probe"; fi
if [ -x "$ROOT/examples/v07/build/decorator_builtins_probe" ]; then run "$ROOT/examples/v07/build/decorator_builtins_probe"; fi
if [ -x "$ROOT/examples/v07/build/closures" ]; then run "$ROOT/examples/v07/build/closures"; fi
if [ -x "$ROOT/examples/v07/build/tuple_python_surface" ]; then run "$ROOT/examples/v07/build/tuple_python_surface"; fi
if [ -x "$ROOT/examples/v07/build/websocket_probe" ]; then run bash scripts/test-websocket-smoke.sh examples/v07/build/websocket_probe; fi
run cargo run --quiet -- run examples/v07/python_batch2.swpl
if [ -x "$ROOT/examples/v07/build/requests_live" ]; then run bash scripts/test-requests-smoke.sh examples/v07/build/requests_live; fi
if [ -x "$ROOT/examples/v07/build/requests_extended" ]; then run bash scripts/test-requests-extended-smoke.sh examples/v07/build/requests_extended; fi
if [ -x "$ROOT/examples/v07/build/rich_console" ]; then run "$ROOT/examples/v07/build/rich_console"; fi
if [ -x "$ROOT/examples/v07/build/bs4_soup" ]; then run "$ROOT/examples/v07/build/bs4_soup"; fi
if [ -x "$ROOT/examples/v07/build/foundation_zip" ]; then run "$ROOT/examples/v07/build/foundation_zip"; fi
if [ -x "$ROOT/examples/v07/build/foundation_swplxl" ]; then run "$ROOT/examples/v07/build/foundation_swplxl"; fi
if [ -x "$ROOT/examples/v07/build/foundation_swplpdf" ]; then run "$ROOT/examples/v07/build/foundation_swplpdf"; fi
if [ -x "$ROOT/examples/v07/build/foundation_sqlite3" ]; then run "$ROOT/examples/v07/build/foundation_sqlite3"; fi
if [ -x "$ROOT/examples/v07/build/foundation_ffi_process" ]; then run "$ROOT/examples/v07/build/foundation_ffi_process"; fi
if [ -x "$ROOT/examples/v07/build/requests_bs4_snippet" ]; then run bash scripts/test-requests-bs4-snippet.sh "$ROOT/target/debug/swpl"; fi
if [ -x "$ROOT/examples/v07/build/subprocess_os" ]; then run "$ROOT/examples/v07/build/subprocess_os"; fi
if [ -x "$ROOT/examples/v07/build/asyncio_tasks" ]; then run "$ROOT/examples/v07/build/asyncio_tasks"; fi
if [ -x "$ROOT/examples/v07/build/async_coroutines" ]; then run "$ROOT/examples/v07/build/async_coroutines"; fi
if [ -x "$ROOT/examples/v07/build/quantum_statevector" ]; then run "$ROOT/examples/v07/build/quantum_statevector"; fi
if [ -x "$ROOT/examples/v07/build/input_prompt" ]; then run bash -c 'printf "Ada\nsecond line\n" | "$1"' _ "$ROOT/examples/v07/build/input_prompt"; fi
run bash -c 'cd examples/pkg_demo && cargo run --quiet --manifest-path ../../Cargo.toml run main.swpl'
if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists openssl && command -v openssl >/dev/null 2>&1; then
  run cargo run --quiet -- build examples/v07/http_tls_smoke.swpl
  run cargo run --quiet -- build examples/v07/http_tls_reject.swpl
  if [ -x "$ROOT/examples/v07/build/http_tls_smoke" ]; then run bash scripts/test-tls-smoke.sh; fi
fi
if [ -x "$ROOT/examples/v07/build/typed_field_init" ]; then run "$ROOT/examples/v07/build/typed_field_init"; fi
if [ -x "$ROOT/examples/v07/build/typed_hir_direct" ]; then run "$ROOT/examples/v07/build/typed_hir_direct"; fi
if [ -x "$ROOT/examples/v07/build/typed_hir_try" ]; then
  run bash -c 'output=$("$1" 2>&1) || exit $?; printf "%s\n" "$output" | grep -q "finally on return"' _ "$ROOT/examples/v07/build/typed_hir_try"
fi
if [ -x "$ROOT/examples/v07/build/typed_hir_exception" ]; then
  run bash -c 'output=$("$1" 2>&1); status=$?; test "$status" -eq 1 && printf "%s\n" "$output" | grep -q ValueError && ! printf "%s\n" "$output" | grep -q 999' _ "$ROOT/examples/v07/build/typed_hir_exception"
fi
if [ -x "$ROOT/examples/v07/build/string_key_maps" ]; then run "$ROOT/examples/v07/build/string_key_maps"; fi
if [ -x "$ROOT/examples/v07/build/string_helpers" ]; then run "$ROOT/examples/v07/build/string_helpers"; fi
if [ -x "$ROOT/examples/v07/build/global_imports" ]; then run "$ROOT/examples/v07/build/global_imports"; fi
if [ -x "$ROOT/examples/v07/build/global_init_error" ]; then
  run bash -c 'output=$("$1" 2>&1); status=$?; test "$status" -eq 1 && printf "%s\n" "$output" | grep -q NameError && ! printf "%s\n" "$output" | grep -q 999' _ "$ROOT/examples/v07/build/global_init_error"
fi
if [ -x "$ROOT/examples/v07/build/gc_dynamic_any" ]; then run "$ROOT/examples/v07/build/gc_dynamic_any"; fi
if [ -x "$ROOT/examples/v07/build/sys_services" ]; then run "$ROOT/examples/v07/build/sys_services"; fi
if [ -x "$ROOT/examples/v07/build/input_eof" ]; then run bash -c '"$1" < /dev/null' _ "$ROOT/examples/v07/build/input_eof"; fi
if [ -x "$ROOT/examples/v07/build/input_eof" ]; then run bash -c 'printf "\n" | "$1"' _ "$ROOT/examples/v07/build/input_eof"; fi
if [ -x "$ROOT/examples/v07/build/string_equality" ]; then run "$ROOT/examples/v07/build/string_equality"; fi
if [ -x "$ROOT/examples/v07/build/exceptions" ]; then run "$ROOT/examples/v07/build/exceptions"; fi
if [ -x "$ROOT/examples/v07/build/finally_control_flow" ]; then run "$ROOT/examples/v07/build/finally_control_flow"; fi
if [ -x "$ROOT/examples/v07/build/finally_exception" ]; then run "$ROOT/examples/v07/build/finally_exception"; fi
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
