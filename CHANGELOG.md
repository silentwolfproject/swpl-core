# Changelog

All notable changes to SWPL are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until 1.0, minor releases may contain breaking changes to the language and
standard-library surface; patch releases contain fixes and compatible
additions.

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
