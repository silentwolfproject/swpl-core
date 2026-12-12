# SWPL diagnostic scripts

Run `bash scripts/check-all.sh` or `powershell -ExecutionPolicy Bypass -File scripts/check-all.ps1`.
The scripts default `RUST_MIN_STACK` to 128 MiB (override by setting it before invocation),
use one Cargo build job, and capture the Cranelift feature tree plus Rust toolchain/target
information. Both scripts create/overwrite `logs/swpl_diagnostics.log`, record environment details, run the
runtime C ABI test, run formatting/tests/build/frontend examples, attempt native smoke builds,
and record each command's stdout/stderr and exit code. Send that one log file back for fixes.
