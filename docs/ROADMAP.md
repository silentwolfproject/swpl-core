# SWPL implementation roadmap

This roadmap separates syntax presence, source integration, and verified execution.

## Stage A — language correctness (current priority)
- [x] Lexer/parser/AST coverage for the current grammar slice.
- [x] Typed HIR and generic inference foundations.
- [x] Basic semantic checks, mutability, calls, loop context and definite-assignment pass.
- [x] v0.5.6 return context/type/all-visible-path validation.
- [ ] CFG-based definite assignment and return analysis; unreachable code; diagnostics with spans.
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
- [x] JSON and regex foundations: native `json_*` parser/dumper and POSIX-ERE `re_*` engine with `stdlib/json.swpl` and `stdlib/re.swpl` wrappers; CSV, XML, TOML and broader serialization remain open. Regex is POSIX ERE, not PCRE (no lookaround/backreferences).
- [x] HTTP client foundation beyond the raw primitive: the `requests` package (`libraries/requests/`, third-party) adds Python-exact `Response`/`Session`/`Request`/`PreparedRequest`, the verb helpers, form-encoded posts with custom headers (`post_form`/`Session.post_form` over `http_request_bytes_h`), real `multipart/form-data` uploads (`files=`, `FilePart`, `@path`), top-level `*_async` helpers, an `http_version` parameter (1 native HTTP/1.1, 0 auto, 2, 3) threaded through verbs/`Session`/`Request`, redirect history, `Response.json()`/`raise_for_status()`/`elapsed`, and `http` keeps the raw GET/POST primitive with OpenSSL certificate/hostname verification. Transfer-Encoding chunk decoding is implemented in the runtime HTTP reader (verified against chunked servers, including abrupt TLS close after a complete body); server APIs, TLS server/client certificates, and broader cross-platform TLS validation remain open.
- [x] WebSocket client and server (RFC 6455): native runtime framing (`ws_connect`/`ws_accept`/`ws_poll`, masking, fragmentation reassembly, ping/pong, close codes, `ws://`/`wss://` with verified `Sec-WebSocket-Accept`) behind the `stdlib/websocket.swpl` facade (`WebSocket`, `create_connection`, hook-driven `WebSocketApp`, `WebSocketServer`/`WebSocketServerApp`, opcode/status constants, native async helpers). Interop-verified SWPL↔SWPL and against Python peers (websocket-client and raw-socket servers) including 200 KB binary frames; see `scripts/test-websocket-smoke.sh`.
- [x] Third-party Python-parity libraries in `libraries/`: `rich` (Console recording/export/`print_json`/`columns`/`status`/`inspect_value`, `Text` spans and pad/fit/truncate/divide/join/wrap helpers, Panel box styles, Table footers/counts, Progress lifecycle, Tree, aligned Rule, Status/Spinner/Markdown/Syntax/Live/Columns renderables) and `bs4` (lenient HTML parsing, Python-style parent/sibling navigation and mutation, soupsieve-style `select` with groups, sibling combinators, attribute operators, and structural pseudo-classes). Remaining gaps are breadth (full rich cell/ANSI styling fidelity, HTML5 tree-construction adoption-agency fixups) rather than the core APIs.
- [x] Native `async fn`/`await` coroutines (stackful cooperative runtime; top-level async fns, await anywhere, exceptions re-raised at the await site, `sleep()` yields) plus the cooperative `asyncio` scheduler (`Task`/`SleepTask`/`Future`). Cancellation, true nonblocking async I/O (the `requests`/`websocket` `*_async` helpers wrap the blocking transports), synchronization primitives, generators/`yield`, and threads remain open; the runtime is single-threaded (global heap/GC roots, longjmp exceptions).

## Stage D — ecosystem and portability
- [ ] Package manifest, dependency resolution/cache, version constraints and lockfile.
- [ ] CLI `run`, `test`, `fmt`, `clean`, `doctor`, release/profile/target flags.
- [ ] Cross-platform ABI/linker/SDK/runtime support and CI matrix for each claimed target.
- [ ] Installer/distribution repository, reproducible artifacts and upgrade/uninstall.
- [ ] SWPL-written standard library and compiler bootstrap/self-hosting stages.

## Current backend boundaries

The native backend is an initial execution slice, not a complete implementation of the AST.
It still materializes an AST compatibility form from Typed HIR before Cranelift lowering;
dynamic/`any` root safety and cross-target validation remain open. See `README.md` and
`docs/NATIVE_ABI.md` for current runtime and backend boundaries.

## Direct Typed-HIR lowering acceptance

- [ ] Lower `TypedExpr` and `TypedStmt` directly into Cranelift IR without materializing AST
  expressions or statements.
- [ ] Preserve typed value kinds through calls, globals, collections, methods, and generic
  specialization; reject unsupported HIR variants before object emission.
- [ ] Keep AST only for parsing, diagnostics, and any source metadata not yet represented in HIR.
- [ ] Run parity tests comparing native results/errors against the existing compatibility path
  until the direct path covers every currently supported native construct; then remove the
  compatibility path.

The current compiler does not satisfy this acceptance contract. Native codegen has an incremental
direct path that lowers scalar literals/names, unary, numeric/comparison, string concatenation,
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
remaining arguments and the callee execute. Functions containing any other unsupported
statement/expression still use the compatibility backend. Focused selector and native execution
regressions protect the direct subset. Class metadata and module structures still depend on the AST
compatibility bridge; the bridge has not been removed and the direct-lowering acceptance criteria
remain open.

## Platform support policy

Linux x86_64/AArch64, Windows x86_64/ARM64, macOS Intel/Apple Silicon, Android/Termux AArch64,
and potentially FreeBSD are target goals, not blanket support claims. Each target requires a
verified target triple, object format, ABI, linker/SDK/sysroot, runtime build, and native smoke test.
Current CI exercises generated native binaries and the strict C runtime ABI on Linux and macOS;
Windows currently has Rust-only checks, and Android/Termux is not part of the hosted native matrix.

- [ ] Publish a signed APT repository (e.g. via GitHub Pages) so Debian/Ubuntu users can
  `apt install swpl` and receive updates through `apt upgrade`. Until then, the `.deb`
  release asset installs directly with
  `sudo apt install ./swpl-<version>-linux-x86_64.deb`.

## v0.6.0 implementation work started
- [x] Implement an initial Cranelift CFG lowering path for `break` and `continue` in `while` loops.
- [x] Implement ascending integer-range `for` lowering (`..` and `..=`) with `break`/`continue` targets.
- [ ] Verify `examples/native_loops.swpl` through check, native build, and execution on Termux and Linux.
- [x] Extend direct `for` lowering to list/string/map iterators with explicit rooting for collection and object-valued loop items.
