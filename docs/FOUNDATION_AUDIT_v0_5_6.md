# SWPL Foundation Audit — v0.5.6

> **Pre-public development note.** This file records internal development history from before the first public release (`v0.1.0`, Semantic Versioning). Its milestone labels, claims, and numbers describe that historical state — not the shipped compiler. For current status see `README.md`, `CHANGELOG.md`, and `docs/ROADMAP.md`.


This document distinguishes syntax/front-end presence from complete runtime/native behavior.

| Foundation | Current source status | Remaining acceptance requirement |
|---|---|---|
| Lexer | UTF-8 strings, identifiers, numeric literals, operators, comments and source positions | Exhaustive malformed-token, escape, overflow and fuzz/property tests |
| Parser / AST | Functions, classes, fields, methods, imports, variables, return, if/else, while, for, break/continue, lists, maps, calls, member/index, ranges and operators | Newline/semicolon edge cases, parser recovery, complete grammar specification and fuzzing |
| Names / scopes | Top-level declarations and local scopes | Duplicate/import namespace rules, shadowing policy, complete symbol identity |
| Types | Primitive, list/map/range, optional, class/applied and generic representations | Soundness, coercions, inference constraints, optional/null flow, variance and generic class checks |
| Definite assignment | Basic local read-before-initialization checks | Correct branch/loop/control-flow dataflow; currently top-level globals are treated as initialized too eagerly |
| Return | v0.5.6 validates function context, declared type and visible all-path return | Full CFG-based analysis, unreachable-code diagnostics, inferred return types and backend parity |
| Loops | `while` and `for` syntax and semantic iterable checks | Native `for`, `break`, `continue`, loop scopes and edge-case tests |
| Functions | Direct scalar function calls and generic scalar ABI erasure | First-class/indirect calls, closures, ABI validation, recursion stress and full generic monomorphization |
| Classes | Class model calculates inherited field offsets and vtable slot metadata | Constructor semantics, native allocation, field load/store, emitted descriptors, virtual dispatch thunks |
| Collections | List/map AST and semantic types; C list primitives exist | SWPL native lowering, map runtime, ownership, bounds checks and collection GC tracing |
| Strings | Interned literal IDs, concatenation and selected string functions | UTF-8 indexing semantics, full string API, lifetime and allocation tests |
| Runtime / GC | C runtime ABI, explicit root frames and descriptor mark/sweep test | Compiler-generated descriptors, automatic safepoints/stack maps, dynamic roots, stress/concurrency tests |
| `open` / file I/O | Not implemented as SWPL builtin | File handle type, modes, open/read/write/seek/flush/close, errors, RAII/defer and leak tests |
| Errors / panic | Compiler diagnostics and C assertion primitive | `Result<T,E>`, `Option<T>`, propagation, panic boundary, stack traces and error context |
| Modules | Resolver, recursive module graph, exports and cycle detection | Import names in semantic environments, module initialization and multi-object native link |
| FFI | C runtime ABI exists | Source-level extern declarations, layout guarantees, callbacks, ownership and safe boundary |
| CLI | `version`, `check`, `ast`, `build` | `run`, `test`, `fmt`, `clean`, `doctor`, flags, package management and stable exit contract |
| Stdlib | Small core/math/collections source and C primitives | File/path, process, time, env, networking, HTTP/TLS, regex, JSON/CSV/XML/TOML and broad tests |
| Async/concurrency | Not implemented | Scheduler, task lifecycle/cancellation, synchronization, memory model and race tests |
| Portability | Cranelift host ISA and host C linker path | Per-target ABI/object/linker/SDK/runtime CI; Windows/macOS/Linux/Android cross-target verification |
| Distribution | Not implemented in this source archive | Installer, package layout, update/uninstall, checksums and reproducible releases |
| Self-hosting | Not implemented | SWPL-written compiler subset, bootstrap stages and reproducible self-host test |

## Release policy

A syntax node is not considered a completed feature until it has semantic rules, typed HIR,
backend lowering, runtime behavior where required, diagnostics, positive and negative tests,
and native end-to-end execution. Unsupported constructs must fail explicitly rather than emit
partial or misleading executables.

## v0.6.0 development update — native loop lowering slice

The development branch now contains an initial native lowering implementation for:
- `while` loops with nested `break` and `continue` control-flow targets;
- ascending integer range loops using `for name in start..end` and `for name in start..=end`;
- `break` and `continue` inside nested conditionals within those loops.

This is deliberately a limited, explicit slice. Range iteration is ascending with step 1; descending ranges, custom steps, list/string iteration, and collection-backed iterators are not implemented by this change. The new `examples/native_loops.swpl` is an end-to-end acceptance fixture to run on the user's Rust/Termux toolchain. This environment has no `cargo` or `rustc`, so Rust compilation and native execution are not claimed as verified here.

## Round 2 native collection/iteration work (development)

The Round 2 working tree adds a native `List<T>` value path using the C runtime
list ABI: list construction, append during literal lowering, length, checked
index reads, checked index writes, and list iteration. Integer range lowering
now chooses an ascending or descending step from the endpoints and supports
`break`/`continue` through the loop target stack. `examples/native_collections.swpl`
exercises list mutation, list iteration, and descending inclusive ranges.

This is not yet a claim that the full collection or object model is complete.
Maps, string indexing/iteration, generic element representation, GC integration
for native containers, typed-HIR-driven code generation, class construction and
field/method lowering, and multi-module native linking remain explicit gaps.
The C runtime ABI test is compiled with `-Wall -Wextra -Werror` in this working
container; the Rust/Cranelift build still requires validation on the Termux
Rust toolchain.

The current native map ABI stores `int64` keys and values; the frontend still
models generic `Map<K,V>`, but native codegen rejects non-`int` keys rather than
silently applying incorrect string-key identity semantics. Map literals, lookup,
update, length, and key iteration are implemented for integer keys. Native
container ownership/reclamation is not yet connected to the tracing collector.
