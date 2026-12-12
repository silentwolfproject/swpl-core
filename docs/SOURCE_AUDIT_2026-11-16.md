# SWPL source audit and implementation record

> **Pre-public development note.** This file records internal development history from before the first public release (`v0.1.0`, Semantic Versioning). Its milestone labels, claims, and numbers describe that historical state — not the shipped compiler. For current status see `README.md`, `CHANGELOG.md`, and `docs/ROADMAP.md`.


Audit target: `swpl_foundation_v0_1.zip`  
Audit date: 2026-11-16  
Scope: all 25 archive entries, including Rust source, Cargo manifests, docs, examples, and SWPL library sketches.

## 1. Baseline inventory

The archive contains a single Rust workspace package (`crates/swpl`) and one binary target. The workspace has no external Cargo dependencies. The source is split into lexer, token model, parser, AST, resolver, semantic validation, diagnostics, builtin registry, CLI, and codegen modules.

There is no runtime crate, no Cranelift dependency, no object-file writer, no linker integration, no GC implementation, and no executable runtime ABI in this archive.

## 2. Existing implementation

- Lexer/token model: identifiers, keywords, decimal integer and decimal fraction literals, quoted strings, common operators, punctuation, `#` line comments, and line/column locations.
- Parser/AST: functions, classes, fields, methods, imports, variable declarations, if/else, while/for, return, break/continue, blocks, unary/binary/assignment expressions, calls, member/index access, list literals, and ranges.
- Semantic validation: duplicate top-level names, duplicate parameters/class members, basic lexical scopes, unresolved simple names, and break/continue outside loops.
- Module resolver: path lookup for `module/path.swpl` and `module/path/mod.swpl` in configured roots. It is not integrated into CLI compilation or recursive import graph analysis.
- CLI: `check`, `ast`, `build`, and `version`.
- Codegen: deliberately returns an error. It does not produce a native executable.
- `stdlib/*.swpl`: API sketches, not executable standard-library implementations.

## 3. Gaps against the master specification

The following are not implemented in this foundation:

- Complete grammar, parser recovery, and many requested AST forms (for example enums, traits/interfaces, lambdas/closures, maps/sets/tuples, match, async/await, defer, and richer patterns).
- Static type checking, inference/unification, generic constraints/monomorphization, and mutability enforcement.
- Complete import graph loading, symbol exports/visibility, circular dependency detection, and package management.
- Typed HIR/MIR, optimization passes, Cranelift backend, object emission, and native linking.
- Runtime ABI, allocation, precise tracing GC, root maps/safepoints, strings/collections runtime, panic/error runtime, and FFI.
- Real I/O, filesystem, process, networking, TLS, regex, async scheduler, concurrency, serialization libraries, and cryptography APIs.
- SWPL-authored standard library implementations, formatter, test runner, installer, cross-compilation, and self-hosting.

The master specification is a long-term target; it must not be interpreted as a claim that these capabilities exist in this archive.

## 4. Changes in this handoff

### Lexer correction

The numeric-literal conversion was split into distinct `f64` and `i64` branches. This avoids combining `Result<f64, ParseFloatError>` and `Result<i64, ParseIntError>` in one conditional expression and gives separate diagnostics for floating-point and integer failures.

Additional lexer hardening:
- Reject unknown string escape sequences instead of silently passing them through.
- Recognize `\0` as a NUL escape.
- Reject non-finite parsed floating-point values.
- Remove an unused source field and its unnecessary lifetime parameter.

Regression tests were added for integer/float tokenization, i64 overflow, invalid escapes, Unicode string contents, and line/column tracking.

## 5. Verification status

The execution environment used for this handoff does not contain `cargo`, `rustc`, or `rustup`. Therefore:
- `cargo test --workspace` was attempted but could not start (`cargo: command not found`).
- No Rust build or test result is claimed.
- The new tests are committed as source but remain unexecuted in this environment.
- No native executable has been produced or tested.

Run the following on a machine with a Rust stable toolchain:

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo build --workspace
cargo run -p swpl -- check examples/hello.swpl
cargo run -p swpl -- ast examples/operators.swpl
cargo run -p swpl -- build examples/hello.swpl
```

The last command is expected to fail clearly until a real native backend is implemented.

## 6. Recommended next implementation gate

Before attempting the full language roadmap, establish a green CI baseline on a Rust-enabled machine. Then complete lexer/parser regression coverage and repair parser/semantic correctness. Only after that should the project introduce typed HIR and a real Cranelift backend, followed by a minimal native runtime ABI. Avoid adding broad standard-library APIs before their runtime primitives exist.
