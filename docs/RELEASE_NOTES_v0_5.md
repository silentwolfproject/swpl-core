# SWPL v0.5.0 — native compiler integration slice

> **Pre-public development note.** This file records internal development history from before the first public release (`v0.1.0`, Semantic Versioning). Its milestone labels, claims, and numbers describe that historical state — not the shipped compiler. For current status see `README.md`, `CHANGELOG.md`, and `docs/ROADMAP.md`.


## Added
- Generic function type parameters in function declarations and typed generic instantiation.
- Typed expression and statement HIR, with per-function inference diagnostics.
- Cranelift native object backend for scalar function bodies, integer and floating operations, local slots,
  direct calls, `if`, `while`, interned strings, string concatenation, and core builtins.
- Object-file emission and host C linker invocation to produce an executable.
- Native ABI v2 header/runtime, class layout metadata, inherited vtable slot calculation,
  explicit precise-GC roots, descriptor-driven tracing, native list operations, and core runtime.
- C ABI integration test for descriptor tracing, root frames, virtual dispatch, and collections.
- `native_smoke.swpl` and `generic_smoke.swpl` end-to-end source fixtures.
- `scripts/check-all.sh` and `scripts/check-all.ps1` write all validation output and exit codes to
  `logs/swpl_diagnostics.log`.

## Important limitations

This release is not feature-complete for the full language. The Cranelift backend currently
supports a deliberately bounded scalar subset. It does not yet lower float remainder/floor-division/power, collection
literals/indexing, `for`/`break`/`continue`, class constructors/field access/virtual dispatch,
imports into native link units, or GC root maps for inferred/dynamic `any` values. Explicitly
typed class/generic pointer parameters and locals receive native shadow-root frame registration. The C
runtime exposes class/vtable/GC APIs and the Rust class model computes layouts, but those are not
yet emitted/connected automatically by Cranelift. Generic calls use the current erased scalar
ABI, not specialized machine-code monomorphization.

The C runtime test was compiled and run successfully in the authoring environment. Rust/Cargo
are not installed in that environment, so the Rust compiler crate, Cranelift APIs, Cargo tests,
and native SWPL smoke programs have not been built here. Run the diagnostic script and return
`logs/swpl_diagnostics.log` for compiler/API corrections.
