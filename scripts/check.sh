#!/usr/bin/env bash
set -u
mkdir -p logs
run() {
  name="$1"; shift
  "$@" >"logs/${name}.txt" 2>&1
  status=$?
  printf '%s\n' "$status" >"logs/${name}.exit"
  echo "${name}: EXIT=${status}"
  return 0
}
run cargo-check cargo check --workspace --all-targets
run cargo-test cargo test --workspace --all-targets
run cargo-build cargo build --workspace
run c-runtime-test cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_test
if [ -x logs/runtime_abi_test ]; then run c-runtime-run logs/runtime_abi_test; fi
