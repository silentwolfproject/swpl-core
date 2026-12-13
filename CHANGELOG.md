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

### Added

- **Generic low-level foundation, added once to the core** (see
  `docs/FOUNDATION.md`): FFI via `extern fn ... link "lib" [as "c_name"]`
  with generated C marshaling for all scalar types; shell-free argv
  processes (`os_*_argv`); binary-safe bytes I/O (`List<int>` values
  0..255, UTF-8 text kept separate); generic `__getattr__` fallback;
  comma-separated imports. New stdlib modules on that foundation:
  `zipfile` (STORE entries + pure-SWPL CRC-32) and `sqlite3`
  (Python-stdlib-named, in `stdlib/` over the FFI — stdlib ships with
  the toolchain, it is not a companion library).
- Companion libraries `swplxl` (.xlsx, modeled on Python `openpyxl`)
  and `swplpdf` (PDF, modeled on Python `pypdf`/`fpdf2`): SWPL-native
  names with no `py` element, each its own repository when published.

- **`base64` stdlib module completed to CPython parity, pure SWPL**
  (`stdlib/base64.swpl`): standard/URL-safe base64, base32, base32hex,
  base16, ascii85, base85 and z85 encode/decode with `*_text` variants
  and Python's option forms (`casefold`, `map01`, `foldspaces`,
  `wrapcol`, `pad`, `adobe`); prior public signatures unchanged.
  Pinned byte-for-byte against CPython by
  `examples/v07/stdlib_base64_probe.swpl`, wired into
  `scripts/smoke.sh`, `scripts/check-all.sh`, and matrix Level 12.
- **Small-to-large foundation matrix completed (TODO section B)**
  (`scripts/test-small-to-large.sh` Levels 5–12): lexer forms and
  rejects (hex/underscore/overflow literals, `//` comments, line:col
  diagnostics), parser precedence/forms/errors, semantic enforcement
  (types, immutability, arity, duplicates, return rules, loop context,
  definite assignment), globals (initializer order, runtime
  `NameError` guards, imported aliases), expression values incl.
  identity list equality, classes (inheritance, statics, properties,
  abstract, generic functions; generic-class specialization pinned as
  a known gap), control-flow edges (nested break/continue, `finally`
  on break/continue/return), and a stdlib smoke level that checks
  every `stdlib/*.swpl` and runs the permanent runtime probes.
- **Performance gate**: `scripts/check-all.sh` now runs a
  checksum-exact SWPL-vs-CPython bench subset (`file_io`, `map_ops`,
  `loop_sum`, `sieve`) with a hard floor — SWPL must never lose to
  CPython; full table in `scripts/bench/BENCHMARK_RESULTS.md`.
- **Batch-6 stdlib parity modules** (exact Python names, both qualified
  and flat import styles; divergences documented in each module header):
  `traceback` (message-based; `format_exception_only` byte-exact, no
  frame objects), `mmap` (in-memory `List<int>` buffer, `mmap_file(path)`),
  `fileinput` (`FileInput`/`input(files)`, eager read, `inplace` raises),
  `optparse` (`OptionParser` → `Map<str, str>`), `cmd` (`Cmd` registry +
  scripted `cmdloop(lines)` transcript), and `socket` (`socket` class over
  the `net` intrinsics, IPv4 stream/datagram only). Pinned by
  `examples/v07/stdlib_batch6_probe.swpl` (`STDLIB_BATCH6_OK`, run and
  built binary).
- **Batch-7 stdlib exact-name additions** (conservative surface only;
  pinned by `examples/v07/stdlib_batch7_probe.swpl`, `STDLIB_BATCH7_OK`,
  wired into `scripts/check-all.sh`, and added to the parity REQUIRED
  map): `abc.abstractmethod`; `cmath.inf/nan/infj/nanj` (flat
  `List<float>` pairs — documented form) plus sign fixes for
  `cmath.asin`/`cmath.atan` verified against CPython; `colorsys.ONE_*`;
  `errno.errorcode` as the full 132-entry CPython table
  (`Map<int, str>`); constructible `zlib.error`/`struct.error`/
  `tomllib.TOMLDecodeError`/`zoneinfo.InvalidTZPathWarning` classes
  (existing `ValueError` raises unchanged — documented);
  `queue.ShutDown`; `io.SEEK_*`/`DEFAULT_BUFFER_SIZE`; exact
  `keyword.iskeyword`/`issoftkeyword`/`softkwlist` spellings
  (`softkwlist()` returns `[]` — SWPL has no soft keywords);
  `secrets.choice<T>`/`compare_digest`/`DEFAULT_ENTROPY` (+
  `compare_digest_bytes` for byte lists); `uuid.uuid3`/`uuid5`
  (name-based, known-vector pinned); `stat.S_IMODE`/`S_IS*`/`filemode`;
  `genericpath`/`posixpath`/`ntpath` `ALLOW_MISSING`/`lexists`/
  `isjunction` (+ `ntpath.devnull="nul"`, `supports_unicode_filenames`);
  `token.tok_name`/`EXACT_TOKEN_TYPES`/`ISEOF`/`ISTERMINAL`/
  `ISNONTERMINAL`; `opcode.opmap`/`cmp_op`/`has*` tables;
  `time.CLOCK_*`/`clock_gettime`/`clock_gettime_ns`/`clock_getres`/
  `get_clock_info` (documented clock approximations); `quopri`
  `MAXLINESIZE`/`EMPTYSTRING`/`ESCAPE`/`HEX`/`quote`/`unhex`/
  `needsquoting`/`a2b_qp`/`b2a_qp` with CPython 76-column soft
  wrapping; `glob.escape`/`translate` (CPython default port,
  fuzz-verified against live CPython). `binascii.b2a_qp`/`a2b_qp`
  keep their existing str-returning, no-wrap forms (documented
  divergence, pinned — not silently redefined).
- **CPython 3.14 parity harness gate**: `scripts/check_stdlib_parity.py
  --strict` now covers all 122 stdlib modules and runs in
  `scripts/check-all.sh` (with `BROWSER=/bin/true`; the harness also
  patches CPython's `webbrowser` openers before importing `antigravity`,
  which otherwise opens a browser page at import time). The namespace,
  missing-modules, batch-4/5, and batch-6 probes plus the ten per-module
  probes (calendar, colorsys, errno/stat, fnmatch, glob, ipaddress,
  misc/operator/uuid/tempfile, shlex, struct, zlib) and the batch-7
  probe are likewise wired into `check-all.sh` (check + build +
  run-binary) — 18 stdlib probes gated in total.

### Changed

- Naming/positioning corrected: invented placeholder names
  (`database`, `excel`, `pdf` — none are Python import names) retired.
  `import sqlite3` is stdlib; third-party import names are the
  original Python library names, except the maintainer-chosen
  SWPL-native `swplxl`/`swplpdf` above.

### Fixed

- CI (`cargo test` on fresh clones): the Typed-HIR lowering inventory
  test now skips examples whose imports are companion libraries that
  are not checked out next to the tree (fresh clone / CI), while
  remaining strict wherever the libraries are present.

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
- **Qualified stdlib call colliding with a builtin name** (e.g.
  `fileinput.input(files)` vs builtin `input()`): the direct-call lowering
  now resolves a user `input` function ahead of the runtime ref (arity
  differs), and the builtin-dispatch guard defers only for that
  arity-incompatible collision. All other same-named stdlib wrappers
  (`math.sqrt`/`abs`/`floor`/..., `statistics`) keep delegating to the
  runtime intrinsic from their own bodies — a general user-first rule
  made those wrappers recursive (stack-overflow segfault), which the
  namespace probe now guards against.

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
- `docs/FOUNDATION.md`: generic-foundation capability inventory,
  stdlib-vs-third-party positioning, and honest remaining gaps.
- `scripts/check-version-consistency.sh`: guards that every
  current-status document and release artifact (README, CHANGELOG,
  SECURITY, ROADMAP, LANGUAGE_SPEC, `install.sh`, Windows installer)
  agrees with the single version source of truth in `Cargo.toml`.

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
