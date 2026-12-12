# Changelog

All notable changes to SWPL are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until 1.0, minor releases may contain breaking changes to the language and
standard-library surface; patch releases contain fixes and compatible
additions.

## [Unreleased]

Post-0.1.0 hardening pass (to be included in the next tagged release;
`v0.1.0` remains as originally published).

### Fixed

- **Silent-drop bug fixed at every layer.** Executable statements at
  top level (outside `fn main()`) used to be type-checked and then
  silently discarded by Typed-HIR lowering, so e.g. a top-level
  `author = "Juan";` compiled and did nothing while stale output was
  printed. Top-level statements are now rejected in semantic
  validation, Typed-HIR lowering, and the module linker (for imported
  modules), with the offending statement kind/target named
  (`assignment to 'author'`, `call to 'print'`, …), a source underline,
  and help text. Definite-assignment analysis now also recurses into
  `await` and ternary expressions. Top-level `var` declarations remain
  legal (they are globals). Permanent regression matrix:
  `scripts/test-small-to-large.sh` (also run by `check-all.sh`).

### Changed

- **Direct Typed-HIR lowering completed.** The native backend no
  longer calls `materialize_native_ast`: globals, function/method
  signatures, result kinds, and vtable thunks are derived directly
  from `TypedModule`, and function bodies already compiled only from
  Typed HIR. The AST bridge remains for tests/tooling only.
- **Package manager now enforces the canonical package format**
  (`docs/LIBRARIES.md`): directory and `git+` installs require a valid
  `swpl.toml` (`[package]` name + SemVer version; optional
  `description`/`license`/`packages`/`dependencies`). Unknown
  `[package]` keys and duplicates are errors; unknown top-level
  tables warn; declared `packages` must exist; symlinks inside a
  package are refused; `git+` URLs reject option injection
  (`--upload-pack`, leading `-`), `ext::` transports, embedded
  credentials, and traversal `#subdir=` values; a missing ref checkout
  is fatal instead of silently installing HEAD; editable `git+`
  installs clone persistently (like pip) instead of pointing at a
  deleted temp dir; `uninstall` rejects path-traversal names and
  unsafe marker paths; `swpl init` sanitizes the package name and
  documents the optional keys. New: `swpl install --dry-run`.
  Existing valid packages (including `libraries/*` and
  `examples/pkg_demo`, which gained a `swpl.toml`) are unaffected.
- **Build speed:** the C runtime object is cached content-addressed
  per user (overlapping Cranelift codegen on a background thread), so
  repeat builds drop from ~9–11 s to ~0.2 s (`--release` from
  ~18–22 s to ~0.2 s) on the reference machine. `SWPL_CACHE_DIR`
  overrides the location, `SWPL_NO_CACHE=1` opts out, and any cache
  failure falls back to compiling the runtime at link time.

### Documentation

- `docs/LIBRARIES.md`: the complete, enforced package format and
  `git+` rules.
- `docs/ROADMAP.md`: SemVer alignment (retired internal milestone
  labels), direct-lowering completion, and an honest per-platform
  validation matrix (CI-verified vs device-verified vs goals).
- `README.md`: platform validation levels, strict package-format
  summary, runtime-cache note, and benchmark methodology disclaimer
  (best-of-3 microbenchmarks with verified checksums; not a blanket
  performance claim).

## [0.1.0] - 2026-12-12

First public release of SWPL core.

### Added

- Compiler (`swpl` CLI) written in Rust with a Cranelift native backend and a
  C runtime: `check`, `ast`, `build`, `run`, and `version` commands.
- Typed language surface: functions, classes with inheritance and virtual
  dispatch, generics, list/map/range collections, exceptions
  (`try`/`except`/`finally`/`raise`), Python-style imports, and native
  `async fn`/`await` coroutines.
- Standard library shipped in `stdlib/`: `collections`, `fs`, `io`, `math`,
  `net`, `os`, `strings`, `sys`, `testing`, `time`, `datetime`, `random`,
  `base64`, `urllib`, `statistics`, `string`, `re`, `json`, `pathlib`,
  `http`, `websocket`, `subprocess`, `asyncio`, `quantum`, `hashlib`,
  `hmac`, `secrets`, `fernet`, `tkinter`, `itertools`, `functools`, `queue`,
  `logging`, `csv`, `textwrap`, `enum`, `copy`, `array`, `unittest`,
  `bisect`, `heapq`, `fractions`, and `decimal`.
- Package manager and virtual environments: `swpl init`, `swpl venv`,
  `swpl install` (local, editable, `git+` URLs, and requirements files),
  `swpl pip ...` aliases, `swpl list`, and `swpl uninstall`.
- Multi-platform release artifacts built with GitHub Actions for every tag:
  Windows installer (`.exe`) and portable `.zip`, Linux `.deb` and `.tar.gz`,
  macOS `.dmg` and `.tar.gz`, and Android (Termux) `.tar.gz`, each with
  SHA-256 checksums.
- One-line installers: `install.sh` (Linux, macOS, Termux/Android) and
  `install.ps1` (Windows).

### Performance

- Native code generation with `-O1` by default and `-O3` for `--release`
  builds; the reference benchmark suite (`scripts/bench/run_bench.py`) runs
  ahead of CPython 3.14 on every case, with identical output checksums.
  See [scripts/bench/BENCHMARK_RESULTS.md](scripts/bench/BENCHMARK_RESULTS.md).

### Notes

- Companion libraries (`requests`, `rich`, `bs4`, `numpy`, `selenium`,
  `customtkinter`) are separate repositories with independent versioning and
  are not included in this repository or its releases. See
  [libraries/README.md](libraries/README.md).
- SWPL is pre-1.0 software: the language and standard library are functional
  and tested, but APIs may still change between 0.x releases. See
  [docs/ROADMAP.md](docs/ROADMAP.md).

[0.1.0]: https://github.com/silentwolfproject/swpl-core/releases/tag/v0.1.0
