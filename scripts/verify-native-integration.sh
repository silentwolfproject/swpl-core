#!/usr/bin/env bash
# Reproducible verification for the native class/HIR/runtime work.
set +e
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
mkdir -p logs
LOG="$ROOT/logs/native-integration-verification.log"
: > "$LOG"
run() {
  printf '\n===== COMMAND: ' | tee -a "$LOG"
  printf '%q ' "$@" | tee -a "$LOG"
  printf '\n===== START =====\n' | tee -a "$LOG"
  "$@" >>"$LOG" 2>&1
  rc=$?
  printf '\n===== EXIT CODE: %s =====\n' "$rc" | tee -a "$LOG"
  return 0
}
{
  echo 'SWPL native integration verification'
  date -Is 2>/dev/null || date
  uname -a
  rustc --version 2>&1
  cargo --version 2>&1
  cc --version 2>&1 | head -n 1
} >>"$LOG" 2>&1
run cargo fmt --all -- --check
run cargo check --workspace --all-targets
run cargo test --workspace --all-targets
run cargo build --workspace
run cargo run --quiet -- check examples/native_classes_end_to_end.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl
if [ -x examples/build/native_classes_end_to_end ]; then
  run examples/build/native_classes_end_to_end
else
  echo 'Native class executable missing; inspect the build failure above.' >>"$LOG"
fi
run cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/runtime_abi_test
if [ -x logs/runtime_abi_test ]; then run logs/runtime_abi_test; fi
printf '\n===== VERIFICATION COMPLETE =====\n' | tee -a "$LOG"
printf 'Log: %s\n' "$LOG"
