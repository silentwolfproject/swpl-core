#!/usr/bin/env bash
# Historical internal-milestone audit gate (pre-public numbering).
# Retained for provenance; for the current release gate use
# scripts/check-all.sh. Public version source of truth: Cargo.toml
# ([workspace.package] version) + CHANGELOG.md.
set +e
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
mkdir -p logs/dev14
LOG="$ROOT/logs/dev14/swpl-dev14-audit.log"
: > "$LOG"
FAIL=0
run(){ printf '\n===== %q ' "$@" | tee -a "$LOG"; printf '\n' | tee -a "$LOG"; "$@" >>"$LOG" 2>&1; rc=$?; echo "EXIT=$rc" | tee -a "$LOG"; [ "$rc" -eq 0 ] || FAIL=$((FAIL+1)); }
echo "SWPL v0.7.0-dev.14 audit" >>"$LOG"
run cc -std=c11 -Wall -Wextra -Werror tests/runtime_abi_test.c crates/swpl/runtime/swpl_runtime.c -lm -o logs/dev14/runtime_abi_test
[ -x logs/dev14/runtime_abi_test ] && run logs/dev14/runtime_abi_test
run cargo fmt --all
run cargo fmt --all -- --check
run cargo check --workspace --all-targets
run cargo test --workspace --all-targets
run cargo build --workspace
run cargo run --quiet -- check examples/native_smoke.swpl
run cargo run --quiet -- check examples/generic_smoke.swpl
run cargo run --quiet -- check examples/native_classes_end_to_end.swpl
run bash -n scripts/check-dev14.sh
echo "AUDIT_LOG=$LOG FAILURES=$FAIL" | tee -a "$LOG"
exit "$FAIL"
