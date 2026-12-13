# SWPL implementation roadmap

This roadmap separates syntax presence, source integration, and verified execution.

SWPL releases follow Semantic Versioning from `v0.1.0` (the first
public release). Earlier milestone labels from internal development
were retired at `v0.1.0`; items below describe the shipped compiler,
not internal checkpoint numbers. The authoritative shipped-version
record is `CHANGELOG.md`.

## Stage A — language correctness (current priority)
- [x] Lexer/parser/AST coverage for the current grammar slice.
- [x] Typed HIR and generic inference foundations.
- [x] Basic semantic checks, mutability, calls, loop context and definite-assignment pass.
- [x] Return context/type/all-visible-path validation.
- [x] Top-level executable statement rejection (semantic + Typed-HIR +
  module-linker), with kind/target diagnostics and source underlines;
  regression matrix in `scripts/test-small-to-large.sh`.
- [ ] CFG-based definite assignment and return analysis; unreachable code; full source spans on every AST node (today diagnostics locate the line by name search).
- [ ] Complete operator semantics and backend parity, including short-circuit boolean operators (now supported by direct scalar lowering).
- [ ] Consistent type inference, optional types, generic constraints and class method typing.

## Stage B — complete native execution foundations
- [ ] Complete native lowering for `for`, `break`, `continue`, list/map literals, indexing and mutation; the direct Typed-HIR slice now supports recursively nested lists/maps with int/string map keys and scalar/class/container values, alongside integer ranges, indexing, iteration (including `for x in obj.field`, `for x in xs[i]`, and `for x in make()`), parameter passing, and function returns. Other collection key types and iterator forms remain unsupported.
- [ ] Native class allocation, constructors, field access, class descriptors, vtables and virtual thunks.
- [x] Import graph resolution and dependency-first native linking for functions/classes, aliases, namespace members, and built-in collection types.
- [x] Native integer- and string-key map operations, membership, and removal; string keys use content equality and are regression-tested through stdlib wrappers.
- [x] Imported global values, shared aliases, and dependency-first/source-order module initialization in native codegen.
- [ ] Automatic GC root maps/safepoints, inferred/dynamic roots, allocation stress and sanitizer tests.
- [x] Native text-file handle core (`open`, read/readline/write/seek/tell/flush/close) with validated opaque handles, structured runtime exceptions, and process-shutdown cleanup; binary modes, context managers, and scope-exit cleanup remain open.
- [x] Blocking TCP/UDP foundation with opaque handles, byte-list I/O, read/write/connect timeouts, peer metadata, and native loopback regressions; nonblocking sockets and Windows runtime validation remain open.
- [ ] Stable runtime ABI, calling convention, stack alignment, panic/error boundary and FFI contracts.

## Stage C — production standard library and language facilities
- [ ] `Result<T,E>`, `Option<T>`, error propagation, panic and source-aware stack traces.
- [x] String foundations: Unicode-codepoint `len`, indexing, and iteration with strict UTF-8 validation; byte-sequence search, split/join/replace and source-level wrappers remain distinct APIs, and broader Python-compatible Unicode behavior is still open.
- [x] Filesystem/path, process, environment, time, collections and strings foundations (`fs`, `pathlib`, `os`, `sys`, `time`, `datetime`, `collections`, `strings`, `string`, `random`, `base64`, `urllib`, `statistics`, and `math` modules exist and are smoke-tested, with explicit typed variants where generics are unavailable); broader Python-module parity (e.g. `os.replace` naming, `datetime` tzinfo, `random` choice over arbitrary lists) remains open.
- [x] CPython 3.14 stdlib parity harness (`scripts/check_stdlib_parity.py --strict`, wired into `scripts/check-all.sh`): 122 SWPL stdlib modules classified exact/renamed/missing against CPython public names, with a REQUIRED map that fails the gate when a closable Python name is absent under its exact spelling. Batch-6 added `traceback`, `mmap`, `fileinput`, `optparse`, `cmd`, and `socket` (IPv4 subset over `net`) with documented divergences; the full CPython surface (297 top-level modules, most private/platform/tooling) remains honestly open per `TODO.local.md` sections O/Q/R — a missing REQUIRED name fails, a documented divergence does not pretend to be parity.
- [x] JSON and regex foundations: native `json_*` parser/dumper and POSIX-ERE `re_*` engine with `stdlib/json.swpl` and `stdlib/re.swpl` wrappers; CSV, XML, TOML and broader serialization remain open. Regex is POSIX ERE, not PCRE (no lookaround/backreferences).
- [x] HTTP client foundation beyond the raw primitive: the `requests` package (`libraries/requests/`, third-party) adds Python-exact `Response`/`Session`/`Request`/`PreparedRequest`, the verb helpers, form-encoded posts with custom headers (`post_form`/`Session.post_form` over `http_request_bytes_h`), real `multipart/form-data` uploads (`files=`, `FilePart`, `@path`), top-level `*_async` helpers, an `http_version` parameter (1 native HTTP/1.1, 0 auto, 2, 3) threaded through verbs/`Session`/`Request`, redirect history, `Response.json()`/`raise_for_status()`/`elapsed`, and `http` keeps the raw GET/POST primitive with OpenSSL certificate/hostname verification. Transfer-Encoding chunk decoding is implemented in the runtime HTTP reader (verified against chunked servers, including abrupt TLS close after a complete body); server APIs, TLS server/client certificates, and broader cross-platform TLS validation remain open.
- [x] WebSocket client and server (RFC 6455): native runtime framing (`ws_connect`/`ws_accept`/`ws_poll`, masking, fragmentation reassembly, ping/pong, close codes, `ws://`/`wss://` with verified `Sec-WebSocket-Accept`) behind the `stdlib/websocket.swpl` facade (`WebSocket`, `create_connection`, hook-driven `WebSocketApp`, `WebSocketServer`/`WebSocketServerApp`, opcode/status constants, native async helpers). Interop-verified SWPL↔SWPL and against Python peers (websocket-client and raw-socket servers) including 200 KB binary frames; see `scripts/test-websocket-smoke.sh`.
- [x] Third-party Python-parity libraries in `libraries/`: `rich` (Console recording/export/`print_json`/`columns`/`status`/`inspect_value`, `Text` spans and pad/fit/truncate/divide/join/wrap helpers, Panel box styles, Table footers/counts, Progress lifecycle, Tree, aligned Rule, Status/Spinner/Markdown/Syntax/Live/Columns renderables) and `bs4` (lenient HTML parsing, Python-style parent/sibling navigation and mutation, soupsieve-style `select` with groups, sibling combinators, attribute operators, and structural pseudo-classes). Remaining gaps are breadth (full rich cell/ANSI styling fidelity, HTML5 tree-construction adoption-agency fixups) rather than the core APIs.
- [x] Native `async fn`/`await` coroutines (stackful cooperative runtime; top-level async fns, await anywhere, exceptions re-raised at the await site, `sleep()` yields) plus the cooperative `asyncio` scheduler (`Task`/`SleepTask`/`Future`). Cancellation, true nonblocking async I/O (the `requests`/`websocket` `*_async` helpers wrap the blocking transports), synchronization primitives, generators/`yield`, and threads remain open; the runtime is single-threaded (global heap/GC roots, longjmp exceptions).

## Stage D — ecosystem and portability
- [x] Package manifest: strict `swpl.toml` (`[package]` name/version/
  description/license/packages/dependencies), validated identically for
  local, editable, `git+`, and requirements-file installs, with
  `--dry-run`. See `docs/LIBRARIES.md`.
- [ ] Dependency resolution/cache, version constraints and lockfile
  (today `dependencies` entries are validated and reported, not fetched).
- [ ] CLI `run`, `test`, `fmt`, `clean`, `doctor`, release/profile/target flags.
- [ ] Cross-platform ABI/linker/SDK/runtime support and CI matrix for each claimed target
  (current validation levels are tabulated under "Platform support policy").
- [x] Installer/distribution artifacts for the first release (`.deb`,
  `.dmg`, Windows installer, Termux tarball, SHA256SUMS per platform).
- [ ] Signed APT repository so `apt install swpl` works (see below).
- [ ] SWPL-written standard library and compiler bootstrap/self-hosting stages.

## Current backend boundaries

The native backend compiles Typed HIR directly: function bodies lower
with `compile_typed_stmts`, and globals, function/method signatures,
result kinds, and vtable thunks are derived from `TypedModule`
descriptors. The former AST materialization bridge
(`materialize_native_ast`) is **no longer used by the native pipeline**;
it remains only for tests/tooling. Unsupported Typed-HIR constructs
hard-error during lowering instead of falling back. Dynamic/`any` root
safety and cross-target validation remain open. See `README.md` and
`docs/NATIVE_ABI.md` for current runtime and backend boundaries.

## Direct Typed-HIR lowering acceptance

- [x] Lower `TypedExpr` and `TypedStmt` directly into Cranelift IR without materializing AST
  expressions or statements in the native pipeline.
- [x] Preserve typed value kinds through calls, globals, collections, methods, and generic
  specialization; reject unsupported HIR variants before object emission.
- [x] Keep AST only for parsing, diagnostics, and any source metadata not yet represented in HIR.
- [x] Remove the compatibility bridge from native codegen (retained for
  tests/tooling only); parity is protected by `cargo test`, the native
  CI smoke programs, `scripts/smoke.sh`, `scripts/check-all.sh`, and
  `scripts/test-small-to-large.sh`.

The direct path lowers scalar literals/names, unary, numeric/comparison, string concatenation,
boolean short-circuit operators, supported scalar-returning runtime builtins, local/global scalar
assignments including numeric compound assignment to local/global names, collection indices, and
class fields, Unicode-scalar string indexing, iteration, and lexicographic relational comparisons, integer/floating exponentiation (`**`, `**=`), named scalar function calls and
concrete scalar generic specializations, returns,
local declarations, blocks, `if`/`while`, integer ranges, loop `break`/`continue`, recursively
nested list operations, int/string-key map operations with recursively nested values, nullable
class/container pointer values (`T?` with `None`), class construction/field access/field mutation/
virtual method calls, exception raising, and supported typed `try`/`except`/`else`/`finally`
directly from Typed HIR. Typed `finally` blocks are lowered for normal completion,
handled/unhandled exceptions, return, break, and continue exits when the body itself is in the
supported direct subset. List/map collection arguments are kept in temporary GC root frames while
remaining arguments and the callee execute. Remaining gaps are breadth
(unsupported HIR variants hard-error) rather than a compatibility
fallback.

## Platform support policy

Linux x86_64/AArch64, Windows x86_64/ARM64, macOS Intel/Apple Silicon, Android/Termux AArch64,
and potentially FreeBSD are target goals, not blanket support claims. Each target requires a
verified target triple, object format, ABI, linker/SDK/sysroot, runtime build, and native smoke test.

Validation levels as of `v0.1.0` (check the workflows before relying on
this table after adding CI jobs):

| Target | Hosted CI | Release artifact | Runtime smoke |
| --- | --- | --- | --- |
| Linux x86_64 | Rust fmt/check/test/build; native SWPL program build+run smoke tests; strict C runtime ABI test | `.deb` + tarball | **CI-verified** |
| macOS (Apple Silicon runners) | Rust fmt/check/test/build; native SWPL program build+run smoke tests; strict C runtime ABI test | `.dmg` + tarball | **CI-verified** (Apple Silicon) |
| Windows x86_64 | Rust fmt/check/test/build with MinGW `cc` on PATH | zip + Inno Setup installer | Compiler builds/tests in CI; a hosted `swpl build && run` smoke of a SWPL program is **not yet** in CI |
| Android/Termux AArch64 | Cross-build of the compiler for `aarch64-linux-android` | Termux tarball | Not in the hosted matrix; `run`/`build` verified on a physical Termux device for `v0.1.0` |
| Linux AArch64, Windows ARM64, macOS Intel, FreeBSD | — | — | Target goals only; no claim |

- [ ] Add a hosted Windows `swpl build && run` native smoke test.
- [ ] Add a hosted Android/Termux runtime smoke (emulator or device lab).
- [ ] Publish a signed APT repository (e.g. via GitHub Pages) so Debian/Ubuntu users can
  `apt install swpl` and receive updates through `apt upgrade`. Until then, the `.deb`
  release asset installs directly with
  `sudo apt install ./swpl-<version>-linux-x86_64.deb`.

## Native loop lowering (shipped in v0.1.0)
- [x] Implement an initial Cranelift CFG lowering path for `break` and `continue` in `while` loops.
- [x] Implement ascending integer-range `for` lowering (`..` and `..=`) with `break`/`continue` targets.
- [ ] Verify `examples/native_loops.swpl` through check, native build, and execution on Termux and Linux.
- [x] Extend direct `for` lowering to list/string/map iterators with explicit rooting for collection and object-valued loop items.
