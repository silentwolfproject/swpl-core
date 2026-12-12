#!/usr/bin/env bash
set -euo pipefail
mkdir -p logs
cargo fmt --all
cargo fmt --all -- --check > logs/dev17-fmt.txt 2>&1
cargo check --workspace --all-targets > logs/dev17-check.txt 2>&1
cargo test --workspace --all-targets > logs/dev17-test.txt 2>&1
cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_test
./logs/runtime_abi_test > logs/dev17-runtime.txt 2>&1
printf 'All dev17 verification commands passed. Logs: logs/dev17-*.txt\n'
