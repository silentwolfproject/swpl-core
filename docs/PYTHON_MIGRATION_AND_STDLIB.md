# Python migration and SWPL standard-library contract

## Product goal

SWPL aims to make migration familiar to Python programmers while remaining a statically
checked, native-compiled language. Compatibility is an API and ergonomics goal; SWPL does
not embed CPython and does not promise that arbitrary Python packages can run unchanged.
The intended differences include braces instead of indentation-delimited blocks, explicit
block terminators, SWPL declaration/type syntax, and native ownership/runtime semantics.

## Import and package contract

The resolver supports dotted module names, project-local modules, `mod.swpl` package
entry points, and `__init__.swpl` package entry points. Search roots are ordered as follows:

1. The importing project's root.
2. Entries in `SWPL_PATH` (the platform path-list separator is used).
3. `SWPL_STDLIB`, when set.
4. Executable-relative installed locations (`../share/swpl/stdlib` and `stdlib`).
5. `stdlib` under the current working directory.

`swpl check` recursively resolves modules, checks exports, and detects import cycles.
`swpl build` flattens the graph dependency-first before semantic validation and native code
generation. The current native linker supports imported functions, classes, and global values;
function/class/global aliases; namespace member references; and built-in `List`/`Map` type
imports. Native global slots are initialized before user `main`, in dependency-first and then
source declaration order. Imported aliases refer to the same storage, so reads and writes are
shared. Reading a global before its initializer runs raises `NameError`, and a failed initializer
prevents `main` from running. Duplicate declarations, missing exports, ambiguous namespace
aliases, and import cycles are diagnosed rather than silently omitted.

## Python-familiar package roadmap

The public naming/API direction is to provide familiar modules where they make sense:

- `requests`: HTTP client, sessions, headers, query parameters, body encoders, timeouts,
  TLS verification, streaming, and structured response errors.
- `bs4`: HTML parsing tree, selectors/navigation, text extraction, and parser backends.
- `json`: parse/stringify, typed decoding, streaming where practical.
- `pathlib` / `fs`: path values, metadata, directory traversal, safe file operations.
- `re`, `datetime`, `time`, `random`, `csv`, `sqlite`, `logging`, `argparse`, `subprocess`.
- `asyncio`-like async tasks, cancellation, timers, synchronization and async I/O.

Of these, `re`, `datetime`, `time`, `random`, and `subprocess` ship in
(see `stdlib/README.md`), as do native `async fn`/`await`
coroutines and the cooperative `asyncio` scheduler (`Task`/`SleepTask`/
`Future`, `run_all`/`wait`); `csv`, `sqlite`, `logging`, and `argparse`
remain targets. Each module must have source-level declarations, a
native implementation or explicitly documented backend, tests, error
semantics, platform behavior, and API documentation before it is marked
stable. Public stdlib names mirror Python's wherever SWPL previously
used invented spellings (`os.getenv`, `sys.exit`, `math.isnan`,
`time.sleep`, `statistics.mean`, `datetime.now`, ...); the older SWPL
spellings remain as compatibility aliases and are never renamed away.
The native collections foundation currently includes integer- and string-key maps; string keys
compare by UTF-8 contents and provide the key/value lookup needed for HTTP headers and parser
attributes. This is a prerequisite surface, not an implementation of `requests` or `bs4`.
The source `strings` module also exposes byte-sequence substring and prefix/suffix operations;
its `find_bytes` offset is explicitly not Python's Unicode code-point index. Literal-separator
`split`, list-based `join`, and literal `replace` are available; empty split separators and empty
replace targets are rejected, and Python's whitespace-split default is not implemented yet.
Core string `len`, indexing (including negative indices), and iteration count Unicode code points;
malformed UTF-8 raises `UnicodeError` in `len` and indexing. This does not yet provide grapheme
cluster handling or the full Unicode behavior of Python's string library.
The source `io` module provides `open(path, mode)` returning a `TextFile` wrapper with explicit
read/write/seek/flush/close methods. It is currently text-only, explicit-close oriented, byte-counted
for sized reads, and not a full Python file-object or context-manager implementation.
The source `net` module wraps blocking TCP and UDP sockets, byte-list payloads (`List<int>` values
0..255), per-socket I/O timeouts, connect timeouts, and explicit close. TCP sends may be partial;
UDP receive records the last peer address for replies. The source `http` module implements a
minimal HTTP/1.1 GET/POST primitive over TCP or verified OpenSSL-backed TLS and returns the raw
response bytes. It has fixed headers, a 16 MiB response limit, and no response parser, chunk
decoder, redirects, sessions, proxies, or custom headers. This is a working transport/protocol
foundation, not yet the full `requests` API.

## Low-level completeness contract

A production native compiler must explicitly implement and test: calling conventions and
symbol mangling; stack alignment and register preservation; object/data layout and alignment;
integer overflow and float semantics; relocations and object formats; linker/SDK/sysroot
selection; FFI safety; TLS and thread-local state; allocator and precise-GC roots/safepoints;
panic/unwind policy; atomics and memory ordering; signal/exception boundaries; dynamic
libraries; process startup/exit; and platform-specific filesystem, sockets and clocks.

The current development source does **not** implement all of these. In particular, native
codegen still passes through an AST compatibility bridge instead of consuming Typed HIR
directly, dynamic/`any` GC roots and compiler-wide ownership are incomplete, and cross-OS targets
are not verified. No feature should be described as complete solely because a data structure or
C ABI stub exists. Unsupported operations must fail with a diagnostic rather than silently
degrade.

## Compatibility levels

- **API-compatible:** same conceptual names and behavior, implemented natively by SWPL.
- **Syntax-familiar:** common Python workflows have concise equivalents in SWPL syntax.
- **Interop-compatible:** optional FFI/bridge to existing native libraries, with explicit ABI,
  ownership and error boundaries.
- **Python-runtime-compatible:** arbitrary CPython modules/bytecode run unchanged. This is
  explicitly not a current goal and would require a separate compatibility runtime.

The first three levels can be delivered incrementally without making CPython a runtime
requirement. Python C-extension compatibility, if ever pursued, must be an opt-in bridge and
must not compromise standalone native deployment.

## Native compatibility primitives added in dev.6

The SWPL runtime now exposes a small process-information surface (`sys.argv`,
`sys.platform`, `sys.version`), selected filesystem/process operations (`getcwd`,
`getpid`, `mkdir`, `rename`, `system`, `popen`), and time primitives (`time_ns`,
`monotonic_ns`, `sleep`). These are compatibility foundations, not a claim of complete
CPython module parity. Platform-dependent edge cases and the remaining documented APIs
still require conformance tests.
