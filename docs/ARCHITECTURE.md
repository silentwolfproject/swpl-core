# SWPL compiler architecture

## Current pipeline

1. **Source** — UTF-8 source is read from disk.
2. **Lexer** — converts characters to tokens with line/column positions and diagnostics.
3. **Parser** — Pratt expression parser builds the AST in `ast.rs`.
4. **Declaration collection** — semantic analysis registers top-level function/class
   declarations before checking bodies, allowing forward function references.
5. **Static semantics** — lexical scopes and the internal type model validate declarations,
   expressions, calls, returns, operators, assignments, conditions, indexing, and iteration.
6. **CLI** — `check` reports frontend/type errors; `ast` prints the parsed AST.
7. **Native backend boundary** — `build_native` fails explicitly until typed HIR, runtime ABI,
   code generation, and linking exist.

## Design constraints

- Rust is bootstrap/compiler infrastructure, not a Python runtime or wrapper.
- No generated executable may be reported unless actual native code and linking succeed.
- `let` is immutable; `var` is mutable.
- Unknown/unannotated function parameter and return types currently map to `any`.
- Type checking is conservative and intentionally does not claim generic unification,
  inheritance dispatch, definite-assignment analysis, or cross-module export typing.

## Next implementation layers

Typed HIR with explicit coercions and stable symbol IDs; generic inference variables and
unification; import graph/type export resolution; then Cranelift object generation, runtime
ABI, strings/collections/classes, precise tracing GC, and native linking.

## Native module linking boundary

The native linker constructs a dependency-first flattened function unit from `from x import f`
imports. It currently supports imported functions and function aliases. Module namespace
values, imported class declarations, and global-variable initialization are not yet represented
in the native ABI. The backend explicitly rejects class declarations rather than dropping them.
