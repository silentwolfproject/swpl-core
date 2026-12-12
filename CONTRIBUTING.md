# Contributing to SWPL

Thank you for your interest in SWPL. This document describes how to set up a
development environment, run the verification suites, and submit changes.

## Scope of this repository

This repository contains SWPL core: the compiler, the C runtime, the shipped
standard library (`stdlib/`), tooling, packaging, and documentation.

Companion libraries (`requests`, `rich`, `bs4`, `numpy`, `selenium`,
`customtkinter`, `swplxl`, `swplpdf`) are **separate repositories** with independent versioning.
Please open issues and pull requests for those packages in their own
repositories, not here. See [libraries/README.md](libraries/README.md).

## Prerequisites

- Rust stable with Cargo.
- A host C compiler (`cc` or Clang on Linux/macOS; MinGW-w64 GCC on Windows).
  `swpl build` invokes `$CC` (default: `cc`).

Optional, for the native TLS/HTTP/Tk feature probes:

- `pkg-config` with OpenSSL, libcurl, and/or Tcl-Tk development files.
  When these are absent, the affected probes degrade gracefully.

## Development setup

```sh
git clone https://github.com/silentwolfproject/swpl-core.git
cd swpl-core
cargo build --workspace
cargo run -- build examples/native_smoke.swpl --release
```

## Verification

Run these before submitting a change:

```sh
cargo fmt --all -- --check
cargo test --workspace
bash scripts/smoke.sh
bash scripts/check-all.sh
```

- `cargo test --workspace` runs the Rust test suite.
- `scripts/smoke.sh` builds the compiler and runs the core and standard
  library examples. Steps that need a companion library are skipped
  automatically when that library is not present next to the checkout.
- `scripts/check-all.sh` runs the full diagnostic bundle and writes logs
  under `logs/` (not tracked by git).

Benchmarks, when a change touches the runtime or code generation:

```sh
python3 scripts/bench/run_bench.py 3
```

Compare checksums as well as timings: optimized output must be identical.

## Style and expectations

- Keep changes focused; one logical change per pull request.
- Match the surrounding code style. Rust code must be `cargo fmt`-clean.
- New language or standard-library surface needs a smoke-test example under
  `examples/` (standard-library-only examples belong in this repository;
  examples that need a companion library belong with that library).
- Do not commit build artifacts, logs, or generated binaries. See
  `.gitignore`.
- Document user-visible changes in `CHANGELOG.md` under an *Unreleased*
  section.

## Reporting issues

Please use the issue templates. Include:

- the SWPL version (`swpl version`),
- your operating system and C compiler,
- a minimal, self-contained reproducer (a single `.swpl` file is ideal),
- the expected and actual behavior, including full error output.

For security vulnerabilities, do **not** open a public issue — follow
[SECURITY.md](SECURITY.md).

## Licensing of contributions

By submitting a contribution, you agree that your contribution is licensed
under the [MIT License](LICENSE) and that you have the right to submit it
under those terms.
