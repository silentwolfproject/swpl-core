# SWPL native ABI v5

The public C declarations are in `crates/swpl/runtime/swpl_runtime.h`; the implementation is
`crates/swpl/runtime/swpl_runtime.c`. `SWPL_ABI_VERSION` is currently 4. This is an internal
compiler/runtime ABI and is not yet a stable external FFI compatibility promise.

The native backend lowers Typed HIR directly (`compile_typed_stmts` for
function bodies; globals, signatures, result kinds, and vtable thunks
derived from `TypedModule`). The former AST materialization bridge is
not used by the native pipeline (tests/tooling only); unsupported
Typed-HIR constructs are a hard error during lowering, never a silent
fallback. The compiled C runtime object is cached content-addressed
per user (`SWPL_CACHE_DIR`, opt-out `SWPL_NO_CACHE=1`).

## Scalar representation

The current Cranelift backend uses a uniform `i64` machine value for integer values, booleans,
floating-point bit patterns, interned-string IDs, and opaque native pointers. This is a limited
scalar ABI, not a complete tagged dynamic-value representation. List and map runtime functions
store `int64_t` values; maps support integer keys and string-ID keys (hashed and compared by
string contents), but not arbitrary Python-style objects or arbitrary SWPL values.

## Object layout and dispatch

Every native object begins with a runtime header and has a maximally aligned payload. `SwplClass`
contains the type ID, class name, payload size, precise pointer descriptor, vtable, and optional
base descriptor. Class registration copies runtime metadata into owned storage. Inherited field
offsets and vtable implementations are emitted by the native backend. Generated executables
register classes before calling `main`; constructors allocate objects, initialize fields in
base-to-derived order, field reads/writes use computed offsets, and instance method calls dispatch
through native vtable thunks. Overrides are checked for matching declared signatures.

## Precise GC and ownership

Generated frames register explicit root arrays with `swpl_gc_push_frame` and remove them in strict
LIFO order. The non-moving mark/sweep collector follows only descriptor-declared pointer fields.
Native object field writes retain incoming object references and release replaced references.
Unreachable object cycles are reclaimed by explicit `swpl_gc_collect` and collection is also
attempted when managed allocation crosses the runtime threshold. Typed root maps include `any`
slots and native list/map values; the collector validates candidate pointers against its object
and container registries before tracing. This integration is not a proof of complete compiler
root coverage or ownership safety for every escape path.
The runtime's explicit reference ownership and tracing collector are an integration substrate,
not evidence that compiler-wide RAII/ownership analysis is complete.

The native regression `examples/v07/gc_dynamic_any.swpl` retains an object through both an `any`
class field and an `any` function parameter while repeated allocations trigger automatic
collection, then calls the retained objects. It validates these dynamic edges on the current
host, but not every inferred `any` value, foreign call, or future lowering path.

The separate Rust `runtime::Heap` model also provides descriptor-based tracing. Its new `try_alloc`
API validates descriptor IDs, pointer alignment, payload bounds, and allocation accounting. It is
a Rust-side model/test surface and is not the allocator currently used by generated C runtime
objects.

## Exceptions

The runtime stores a thread-local pending exception. `swpl_exception_raise` preserves the first
pending exception and can unwind to an active `swpl_exception_invoke` trampoline using the native
stack. Generated language-level handlers also use explicit pending-exception checks and dispatch.
This is not yet a complete exception ABI across arbitrary foreign libraries or every OS thread.

## Module globals

Generated executables allocate one runtime slot per linked global and run global initializers
before user `main`. Initializers follow dependency-first module order and source declaration order
within each module. Global reads before assignment raise `NameError`; the first pending
initialization exception is reported and prevents user code from running. Imported names and
namespace member reads resolve to the original slot, so assignments through an imported alias
are shared. The runtime rejects repeated global-storage initialization.

## Runtime collections and errors

Native list/map APIs currently use signed 64-bit scalar elements and integer or string map keys.
Each map is fixed to the key kind of its first operation; mixing integer and string keys raises
`TypeError`. String keys are retained as runtime string IDs and compared by their UTF-8 byte
contents. Map membership does not raise for a missing key. Map removal returns false when the
key is absent and repairs open-addressing probe chains when it succeeds. Invalid list indices,
popping an empty list, missing map lookups, invalid map iteration indices, integer
absolute-value overflow, invalid string IDs, and selected allocation failures raise SWPL runtime
exceptions instead of deliberately aborting the process. Memory exhaustion in every possible C
runtime path is not yet fully recoverable; internal root-frame stack corruption remains fatal.
First-class integer ranges are materialized as native `List<int>` values: `start..end` excludes
the stop value, `start..=end` includes it, and descending ranges are empty. This initial
representation has no step parameter and allocates storage proportional to the range length.
Printing an integer range uses its list representation (`[1, 2, 3]`), not Python's `range(...)`
representation.
Function values can be called indirectly using the uniform native `i64` argument/return ABI;
capturing closures and function-type declarations are not part of this lowering.

## Native standard library and platform boundary

The C runtime provides scalar printing, input, string IDs/concatenation, integer/floating math,
list/map operations, file text I/O, environment access, process metadata, directory operations,
and wall/monotonic clocks. Clock read failures and unrepresentable nanosecond values raise
`OSError`/`OverflowError`; invalid sleep durations raise `ValueError`, and OS sleep failures
raise `OSError`. Long sleeps are split into bounded intervals on POSIX targets to avoid
overflowing narrow `time_t` values. The compiler connects only a subset of these APIs to
source-level builtins. This is not yet a complete cross-platform standard library.
The generated executable injects its Cargo package version into the runtime before user `main`,
so `sys.version` reports the compiler version used for that build rather than a stale C literal.
`input()` distinguishes an empty line from end-of-file (`EOFError`), strips the line ending,
and raises explicit `MemoryError`/`OSError`/`OverflowError` for input-buffer failures.
String `len`, indexing (including negative indices), and iteration operate on Unicode code
points rather than UTF-8 bytes. Indexing outside the string raises `IndexError`. This does not
perform grapheme-cluster segmentation: a visually combined character may contain multiple code
points. Invalid UTF-8 encountered by `len` or indexing raises `UnicodeError`; binary payloads
must use byte lists instead of strings.
Floating modulo follows Python's divisor-sign rule and raises `ZeroDivisionError` for a zero
divisor. String relational comparisons use Unicode code-point lexicographic order and reject malformed
UTF-8 with `UnicodeError`. Integer exponentiation requires a non-negative exponent and raises
`OverflowError` on signed-integer overflow; floating exponentiation validates domain and overflow
and raises `ValueError` or `OverflowError` accordingly.
Nullable class/list/map pointers (`T?`) use a null pointer representation and can be compared with
`None`; nullable scalar values are not represented by this ABI slice.
Native `try`/`except` dispatches by exception type, runs `else` only after a normal try-body exit,
and runs `finally` for normal, exceptional, return, break, and continue exits. An exception raised
by `finally` supersedes the pending exception; bare `raise` inside an active handler re-raises its
original type and message. These paths are exercised through direct Typed-HIR lowering in
`examples/v07/typed_hir_try.swpl`.
String equality and inequality compare UTF-8 byte contents, not intern-table IDs; see
`examples/v07/string_equality.swpl` for the native regression.
Native maps expose `swpl_map_set_str` and `swpl_map_get_str` for string keys. They hash and
compare UTF-8 bytes, preserve the string ID as the iterated key, and reject mixing integer and
string keys in the same map. `examples/v07/string_key_maps.swpl` covers native lowering and the
`collections.set_str` source wrapper.
The source `strings` module exposes byte-sequence containment, prefix/suffix checks, and
`find_bytes`; the latter returns a UTF-8 byte offset (or `-1`), not a Unicode code-point index.
It also exposes literal-separator `split`, list-based `join`, and non-overlapping literal
`replace`. `split` preserves empty fields and rejects an empty separator; `replace` rejects an
empty search string. These operations are byte-sequence based and do not yet implement Python's
whitespace-splitting default or full Unicode normalization/case-folding behavior.

The `io` source module also provides a managed text-file handle foundation: `open(path, mode)`
returns a `TextFile` wrapper with `read`, `read_all`, `readline`, `write`, `seek`, `tell`,
`flush`, `close`, and `closed`. The C runtime validates opaque monotonically assigned handle IDs,
raises `OSError`/`ValueError` for failures, and closes unclosed streams during process shutdown.
Supported modes are `r`, `w`, `a`, `r+`, `w+`, and `a+`; explicit-size reads count bytes, NUL
bytes are rejected, and binary modes/context-manager cleanup are not supported. This does not yet
provide Python's complete `io` object protocol or guarantee automatic cleanup at lexical scope
exit.

The `net` module provides blocking TCP `connect`, `listen`, `accept`, `send`, `recv`, `local_port`,
`close`, binary `send_bytes`/`recv_bytes`, connect/read/write timeouts, plus UDP bind/send-to/
receive-from and last-peer address accessors. Binary payloads are represented as `List<int>` with
values constrained to 0..255; sends can be partial. UDP remains datagram-oriented and blocking.
`examples/v07/network_binary.swpl` exercises TCP and UDP with NUL and high-bit bytes.

The `http` module implements a deliberately small HTTP/1.1 request primitive for `http` and
`https`: GET/POST wrappers accept byte lists, a timeout and an optional CA file, and return the
entire raw response as `List<int>` (status line, headers and body) with a 16 MiB response cap.
TLS is client-only, requires TLS 1.2+, verifies certificate chains and the DNS/IP hostname, and
uses system trust roots when `ca_file` is empty. Native builds detect OpenSSL through pkg-config;
`SWPL_OPENSSL_CFLAGS` and `SWPL_OPENSSL_LIBS` can specify explicit compile/link flags. If OpenSSL
is unavailable, the build prints a warning and TLS calls fail explicitly at runtime. HTTP currently
does not parse responses, decode chunked transfer/content encodings, follow redirects, accept
custom headers, provide proxy/session/cookie support, or implement a server. TLS client
certificates, ALPN and a TLS server are also not implemented.

The C ABI test covers binary TCP, timeout failures, and UDP peer metadata. Native Linux/macOS CI
exercises text and binary loopback; a Linux TLS job verifies a trusted local certificate and
rejects a hostname mismatch. Windows socket runtime and TLS linking are not validated.

The generated executable is linked with the host C compiler selected by `CC` (default `cc`), `-lm`,
and detected TLS dependencies when available. Rust workspace checks/builds also run on Windows.
Android/Termux native execution and Windows runtime linking are not yet exercised by CI.
