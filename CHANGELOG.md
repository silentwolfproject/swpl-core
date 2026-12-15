# Changelog

All notable changes to SWPL are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until 1.0, minor releases may contain breaking changes to the language and
standard-library surface; patch releases contain fixes and compatible
additions.

## [Unreleased]

No unreleased changes yet. Cut the next release from this heading.

## [0.2.8] - 2026-12-15

Consolidated release: the former `[Unreleased]` notes below (foundation,
stdlib parity, Termux installer) are recorded here as shipped. Several
items first appeared in interim 0.2.x patches (0.2.1-0.2.7); 0.2.8 is
the first release verified with a fully green GitHub Actions run and
with every current-status document synchronized to this single version
(`scripts/check-version-consistency.sh`).

### Fixed

- **CI green-up:** clippy `-D warnings` clean, `cargo test --doc` step
  removed (binary-only crate has no library target), duplicate release
  job removed from `ci.yml` (`release.yml` is authoritative), Android
  CI builds use the NDK clang linker instead of unpinned
  `cargo install cross --git`, and `deny.toml` rewritten to a valid
  cargo-deny schema (licenses/bans/advisories all pass).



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
- Third-party SWPL packages (document formats and similar) are developed
  as pure SWPL against this foundation in their own repositories with
  their own documentation and releases; none ship in `swpl-core`.

- **`base64` stdlib module completed to CPython parity, pure SWPL**
  (`stdlib/base64.swpl`): standard/URL-safe base64, base32, base32hex,
  base16, ascii85, base85 and z85 encode/decode with `*_text` variants
  and Python's option forms (`casefold`, `map01`, `foldspaces`,
  `wrapcol`, `pad`, `adobe`); prior public signatures unchanged.
  Pinned byte-for-byte against CPython by
  `examples/stdlib_base64_probe.swpl`, wired into
  `scripts/smoke.sh`, `scripts/check-all.sh`, and matrix Level 12.
- **Canonical Python collection type spellings:** `list`/`dict` are accepted
  beside legacy `List`/`Map` in bare and generic positions, bracket generics
  work in type positions and declarations (`list[int]`, `dict[str, int]`,
  `list[dict[str, int]]`, `class Box[T]`, `fn identity[T]`), and the
  lowercase names can be imported from `collections` as type aliases
  (`from collections import list as L`, `from collections import dict as D`).
  Pinned by `examples/python_type_alias_probe.swpl`, wired into
  `scripts/check-all.sh` (check + build + run-binary).
- **`datetime` tzinfo/time class surface:** `tzinfo` base methods raise
  `NotImplementedError` like CPython when installed on `time`/`datetime`,
  `timezone.fromutc` enforces the same-tzinfo rule, and `time`/`datetime`
  repr/offset/dst/tzname behavior is pinned by
  `examples/stdlib_datetime_probe.swpl`.
- **Small-to-large foundation matrix completed (TODO section B)**
  (`scripts/test-small-to-large.sh` Levels 5–12): lexer forms and
  rejects (hex/underscore/overflow literals, `//` comments, line:col
  diagnostics), parser precedence/forms/errors, semantic enforcement
  (types, immutability, arity, duplicates, return rules, loop context,
  definite assignment), globals (initializer order, runtime
  `NameError` guards, imported aliases), expression values incl.
  identity list equality, classes (inheritance, statics, properties,
  abstract, generic functions; generic-class specialization has since
  been completed — see Fixed below), control-flow edges (nested break/continue, `finally`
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
  `examples/stdlib_batch6_probe.swpl` (`STDLIB_BATCH6_OK`, run and
  built binary).
- **Batch-7 stdlib exact-name additions** (conservative surface only;
  pinned by `examples/stdlib_batch7_probe.swpl`, `STDLIB_BATCH7_OK`,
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
  `import sqlite3` is stdlib; third-party packages live in their own
  repositories under import names chosen by their authors.

### Fixed

- **Assignment targets may traverse a call result:** `b.get()[0] = 9`,
  `b.get()[0] += 9`, `make_holder().v = 1`, and tuple targets such as
  `b.get()[0], x = 9, 5` now parse and lower instead of failing with
  "cannot assign to a call result"; assigning directly to a call result
  (`make() = 2`) is still rejected in all modes. This also repairs the
  existing Typed-HIR unit expectation and matrix case 31l.
- **Small-to-large matrix expectations aligned with supported forms:**
  slices, chained comparisons (values), dynamic-`any` member/method access,
  collections of functions, and calling a function stored in `any` are run
  cases with run/build parity; scalar-`any` member access is a runtime
  `TypeError` case. The chained-comparison middle-operand double-evaluation
  limitation for side-effecting operands is documented in
  `docs/LANGUAGE_SPEC.md` and tracked in `TODO.local.md`.
- CI (`cargo test` on fresh clones): the Typed-HIR lowering inventory
  test now skips examples whose imports are companion libraries that
  are not checked out next to the tree (fresh clone / CI), while
  remaining strict wherever the libraries are present.
- **Generic calls with `any` arguments no longer unbox with the wrong
  tag.** Direct-call conversion kept the placeholder `T` signature after
  rewriting to a specialization symbol, so `any` arguments were unboxed
  as objects (tag 6) instead of `any`; the concrete specialization
  signature is now substituted for both plain and generic-method calls.
  Pinned by `examples/closures.swpl` and `closure_call_regression_tests`.
- **Windows interactive spawned processes implemented.**
  `os_spawn_argv` plus `os_process_read_line`/`write`/`wait`/`kill` now
  use `CreateProcess` with inheritable stdin/stdout pipes (stderr
  inherited), mirroring the POSIX fork/execvp semantics, instead of
  raising stubs. Cross-compile-checked with MinGW; a hosted Windows
  runtime smoke is still outstanding.
- **DEFLATE / `ZIP_DEFLATED` interop verified both ways against
  CPython** (levels 0/1/6/9, zlib-wrapped and raw, empty through
  >32 KiB-window and incompressible data), pinned permanently by
  `scripts/test_zlib_zip_interop.py` in `check-all.sh`.
- **Closure capture semantics documented honestly.** Captured scalars
  and Lists/Maps are creation-time snapshots (outer rebinding/mutation
  invisible inside, inner mutation invisible outside, siblings do not
  share, loop closures bind early); captured objects alias both ways.
  `docs/LANGUAGE_SPEC.md` ("Closures and capture") and
  `examples/closures.swpl` pin the actual behavior; full Python
  cell semantics remain an open item, not a claim.
- **Termux (`install.sh`): `swpl` installed as a plain PATH command.**
  The v0.1.0 installer always targeted `~/.local/bin`, which is not on
  Termux's `PATH` (and not a place Android reliably executes from), so
  `swpl` reported "No command swpl found" while `python3` in
  `$PREFIX/bin` worked. The installer now defaults to Termux's
  `$PREFIX` — derived robustly even when `$PREFIX`/`TERMUX_VERSION`
  are unset or `HOME` has a trailing slash — prints a final
  `swpl is ready: …` proof from the inherited `PATH`, and removes the
  verified stale `~/.local/bin/swpl` left by v0.1.0 installs so it
  cannot shadow the new binary. `packaging/android/TERMUX_INSTALL.md`
  manual steps now copy into `$PREFIX` as well. Regression-pinned in
  `scripts/test-installer.py` (real-Termux `PATH`, HOME-only and
  trailing-slash derivation, stale-upgrade cleanup).

### Fixed

- **Production-hardening sweep (check/build/run parity audit, 67/67 cases):**
  - *GC corruption on exception unwind:* temporary GC root frames pushed for
    collection literals/call arguments were not popped when an exception
    unwound through them, corrupting the GC root stack (abort) — e.g.
    `[a, a % b]` with `b == 0` inside `try`. All temp frames (including
    `for`-iterator frames, deduplicated) are now popped in unwind order on
    both handler and return paths; regression-pinned in
    `examples/gc_root_regressions.swpl` and matrix `hir_*` cases.
  - *Exception ordering:* a pending exception raised inside a call/binary/
    index/member/await/list/map subexpression now unwinds before the outer
    expression consumes its placeholder value, so side effects of the outer
    form no longer run first (`print(1 % 0)` raises instead of printing `0`).
  - *Parser generics vs `>=`:* `List<int> = value` (and nested/`>>=`
    outermost-close forms) — the lexer-merged `>=` token is split back into
    `>` + `=` inside generic type arguments.
  - *Scalar optionals rejected consistently:* `int?`/`str?` (including
    ternary-with-`None` inference) previously passed `check` and failed in
    native lowering; they are now rejected in Typed-HIR lowering — the stage
    all modes run — with a remedy (`any`, or `Class?`). `C?`, `List<T>?`,
    and `any = None` are unaffected.
  - *Builtin names reserved for user functions:* defining a top-level user
    `fn len(...)`/`fn print(...)`/`fn abs(...)` previously passed `check`
    against the user signature while `run` silently called the builtin.
    The definition is now rejected identically in all modes with a rename
    hint (stdlib implementation modules exempt; methods unaffected; a
    variable holding a function value still shadows locally).
  - *Negative indexing clarified:* Python semantics (`xs[-1]`, `s[-1]`,
    `xs[-1] = v` all work; still-out-of-range raises `IndexError`) were
    already implemented for lists/strings; the stale matrix expectation is
    corrected and the rule is documented in `docs/LANGUAGE_SPEC.md`
    (together with identity collection equality and the scalar-optional
    restriction).
  - *Diagnostics casing:* typed-HIR type names in errors now use the
    user-facing lowercase spellings (`float`, not the `Debug` form `Float`).
  - *Gate robustness:* stdlib probes are self-contained (own
    `tempfile.mkdtemp()` directories instead of files created by other
    probes under a shared temp path), and the bench gate in
    `scripts/check-all.sh` uses best-of-5 runs so host timing noise cannot
    flip a passing case below the 1.0x floor.
  - *Generic instance methods return concrete types:* a generic method
    call such as `Box().echo("hi")`/`echo(1.5)`/`echo(true)` previously
    passed `check` with the result inferred as `any`, so the value came
    back wrong (or the typed assignment was rejected) at run/build.
    Generic methods are now registered for inference like generic
    functions, the semantic checker substitutes the call's type
    arguments into the result (`var r = box.echo(item); r.v()` types
    `r` as `item`'s class), and discovery/codegen handle inherited
    methods (`Sub().echo(x)` where `echo` is declared on a base class,
    keyed by the receiver class `Sub::echo`), unbound calls
    (`Box.echo(item, x)`), `self`-calls, generic methods returning
    `List`/`Map`/class values, and generic methods on generic classes.
    Calls whose type parameters cannot be inferred (`box.get()` with
    no argument to infer from) are rejected identically in all modes.
    Unannotated top-level `var s = Box()` globals now also infer their
    type from the initializer, matching local inference. Regression-
    pinned by unit tests (`generic_method_call_inference_*`,
    `inherited_generic_method_*`, `unbound_generic_method_*`,
    `generic_method_on_annotated_generic_class_*`,
    `generic_method_result_substitutes_*`,
    `unannotated_top_level_var_*`) and 18-case probe verification
    across `check`/`run`/`build`. The same fix covers annotated
    generic-class receivers (`var b: Box<int> = ...; b.echo(x)`) and
    generic methods declared on generic classes, which previously
    passed `check` with 0 discovered instances and failed at
    run/build with "class 'Box' has no method 'echo'";
    `examples/generic_library_e2e.swpl` pins the library-style
    combination end-to-end (check/run/build agree).
- **Complex-program proof:** `examples/production_e2e.swpl` exercises
  generic classes, polymorphic dispatch, recursive data, per-line exception
  recovery (including an exception raised inside a list literal), sorting/
  grouping, and a file round-trip; verified via `check`, `run`, and
  `build` + execution (`PRODUCTION_E2E_OK`). `bash scripts/check-all.sh`
  is green end-to-end for this pass. Remaining pre-1.0 limitations (bound-
  method values, dynamic `any` element access support, stdlib parity tails,
  Windows spawned-process pipes, on-device Termux verification of the next
  release artifact) stay tracked in `docs/ROADMAP.md`/`TODO.local.md` and
  are not claimed as done.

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
- **Generic classes end-to-end.** `Box(42)` infers `Box<int>`, explicit
  `Box<int>(42)`, annotated `var b: Box<int>`, multi-parameter classes,
  and parameterized bases (`class Child(Base<int>)`, inherited
  constructors included) all check, build, and run. Runtime uses one
  erased implementation per class; type substitution is enforced by
  the semantic checker, so misuse (constructor argument types, inferred
  mismatch, member/parameter types, type-argument arity) is rejected
  identically by `check`, `build`, and `run`. Matrix cases 31b–31d.
- **Check/build/run parity restored for dynamic-typed forms.** Forms
  that previously passed `check` but died generically in `build`
  ("without direct native lowering") are now either supported or
  rejected during Typed-HIR lowering — the stage all three modes run —
  with bind-first remedies: indexing/iterating/members/calls on `any`
  and erased generic payloads, `any` or non-`int`/`str` map keys
  (including generic-template instantiations, validated at
  specialization, which `check` also runs), raw function printing,
  calls through indexes or `any` callees, and compound assignment on
  statically-unknown targets. Supported instead: storing function
  values in annotated `List<any>`/`Map<str, any>` (values widen at
  store/assign/call boundaries), `while`/`if` conditions over `any`
  (now lowered through the runtime tag dispatch — they previously
  compared the boxed pointer, so `while` on `any` never terminated),
  and `for` over binary-expression iterables such as `"ab" + "cd"`.
  Caveats: payloads of generic `get()` calls must be bound to a typed
  variable before indexing/iterating; an unannotated empty map
  (`var m = {}`) is rejected — annotate `Map<str, ...>` etc.
  Regression-pinned by unit tests and matrix cases 31e–31i plus the
  `hir_*` reject cases.
- **Inferred class-field initializers read back correctly.**
  `var cached = f()` (or `var cached: any = f()`) recorded the inferred
  type in the storage layout but kept `any` in the declared-field
  snapshot used for member reads, so reading the field in a comparison
  crashed with "expected a tagged dynamic value"
  (`examples/typed_field_init.swpl`; matrix 31i). The declared
  snapshot is now refreshed after initializer inference. The
  diagnostic span heuristic likewise prefers the compound-write site
  for augmented-assignment errors instead of an earlier read.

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

## [0.2.0] - 2026-12-15

### Added
- **Canonical lowercase collection types**: `list<T>`, `dict<K,V>`, `set<T>`, `tuple<...>` now canonical; legacy `List`/`Map`/`Set`/`Tuple` still accepted as aliases. Bracket generics (`list[int]`, `dict[str, int]`, `list[dict[str, int]]`) fully supported in type positions. Exports from `collections` module updated.
- **`datetime` stdlib module** with CPython-compliant `tzinfo`, `timezone`, `time`, `datetime` classes. Pinned by `stdlib_datetime_probe.swpl`.
- **py2swpl.py converter enhancements**: async/await, decorators, property setters, nested functions, *args/**kwargs, f-strings, yield, chained comparisons, exception handling, generic classes, type hints (Callable, Awaitable, Union, Optional). 10/12 complex patterns verified.
- **GitHub Actions CI/CD pipeline** (`.github/workflows/ci.yml`) with matrix tests.
- **Dockerfile** for containerized builds.
- **INTEROP.md** cross-language communication guide (Python, C, Rust, JS, Go, Java, C#, Swift).

### Changed
- **All 122 stdlib modules** migrated to canonical lowercase types (`list<int>`, `dict<str, int>`, etc.).
- **All 96 foundation examples** updated to latest syntax (bracket generics, canonical types).
- **Runtime**: Added `pthread.h` include for `-Werror` compliance.
- **Chained comparisons** now use `ChainCompare` AST node with once-evaluation semantics.

### Fixed
- Stack overflow in `and`/`or` spine flattening and iterative else-if parsing.
- py2swpl.py: await in comprehensions, async generators, async context managers, property setters, decorator arguments.
- Import filtering for Python-only modules (typing, asyncio, tkinter, etc.).

### Removed
- Third-party library probes (requests, flask, selenium) - moved to separate repos.
- Ambiguous/broken examples in the examples folder.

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

[Unreleased]: https://github.com/silentwolfproject/swpl-core/compare/v0.2.8...HEAD
[0.2.8]: https://github.com/silentwolfproject/swpl-core/releases/tag/v0.2.8
[0.2.0]: https://github.com/silentwolfproject/swpl-core/releases/tag/v0.2.0
