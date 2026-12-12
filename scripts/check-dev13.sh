#!/usr/bin/env bash
# Historical internal-milestone audit gate (pre-public numbering).
# Retained for provenance; for the current release gate use
# scripts/check-all.sh. Public version source of truth: Cargo.toml
# ([workspace.package] version) + CHANGELOG.md.
# Full dev.13 gate. Every command's stdout/stderr and exit code go to one log.
set +e
FAILURES=0
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
mkdir -p logs/dev13 logs
LOG="$ROOT/logs/dev13/swpl-dev13-audit.log"
: > "$LOG"
run() {
  printf '\n\n===== COMMAND: ' | tee -a "$LOG"
  printf '%q ' "$@" | tee -a "$LOG"
  printf '\n===== START =====\n' | tee -a "$LOG"
  "$@" >>"$LOG" 2>&1
  rc=$?
  printf '\n===== EXIT CODE: %s =====\n' "$rc" | tee -a "$LOG"
  if [ "$rc" -ne 0 ]; then FAILURES=$((FAILURES+1)); fi
}
{
  echo 'SWPL v0.7.0-dev.13 audit'
  echo "Date: $(date -Is 2>/dev/null || date)"
  echo "OS: $(uname -a 2>&1)"
  echo "Rust: $(rustc --version 2>&1)"
  echo "Cargo: $(cargo --version 2>&1)"
  echo "CC: $(cc --version 2>&1 | head -n 1)"
} >>"$LOG" 2>&1
run cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/dev13/runtime_abi_test
if [ -x logs/dev13/runtime_abi_test ]; then run logs/dev13/runtime_abi_test; fi
run cc -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -fno-omit-frame-pointer tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/dev13/runtime_abi_sanitized
if [ -x logs/dev13/runtime_abi_sanitized ]; then run env ASAN_OPTIONS=detect_leaks=0 logs/dev13/runtime_abi_sanitized; fi
run cargo fmt --all
run cargo fmt --all -- --check
run cargo check --workspace --all-targets
run cargo test --workspace --all-targets
run cargo test --workspace diagnostic::tests::warning_metadata_formats_code_help_and_notes
run cargo build --workspace
run cargo run --quiet -- check examples/classes.swpl
run cargo run --quiet -- build examples/classes.swpl
run cargo run --quiet -- check examples/native_classes_end_to_end.swpl
run cargo run --quiet -- build examples/native_classes_end_to_end.swpl
if [ -x examples/build/native_classes_end_to_end ]; then run examples/build/native_classes_end_to_end; fi
run cargo run --quiet -- check examples/native_smoke.swpl
run cargo run --quiet -- build examples/native_smoke.swpl
run bash -n scripts/check-all.sh
run bash -n scripts/check-dev13.sh
printf '\n===== AUDIT COMPLETE =====\n' | tee -a "$LOG"
printf 'Log: %s\n' "$LOG"
if [ "$FAILURES" -ne 0 ]; then printf 'FAILED COMMANDS: %s\n' "$FAILURES" | tee -a "$LOG"; exit 1; fi
printf 'ALL VALIDATION COMMANDS PASSED\n' | tee -a "$LOG"
