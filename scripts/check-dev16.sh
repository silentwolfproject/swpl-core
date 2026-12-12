#!/usr/bin/env bash
# Historical internal-milestone audit gate (pre-public numbering).
# Retained for provenance; for the current release gate use
# scripts/check-all.sh. Public version source of truth: Cargo.toml
# ([workspace.package] version) + CHANGELOG.md.
set -u
mkdir -p logs
run() {
  local name="$1"; shift
  echo "== $name =="
  "$@" >"logs/$name.txt" 2>&1
  local status=$?
  echo "EXIT=$status (logs/$name.txt)"
  return "$status"
}
run fmt cargo fmt --all || exit $?
run fmt-check cargo fmt --all -- --check || exit $?
run check cargo check --workspace --all-targets || exit $?
run test cargo test --workspace --all-targets || exit $?
run runtime-abi cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_test || exit $?
run runtime-abi-run logs/runtime_abi_test || exit $?
run stdlib-smoke cargo run --quiet -- check examples/stdlib_smoke.swpl || exit $?
echo "SWPL dev16 checks passed."
