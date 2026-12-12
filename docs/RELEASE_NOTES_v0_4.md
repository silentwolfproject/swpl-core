# SWPL v0.4.0 — compiler infrastructure milestone

> **Pre-public development note.** This file records internal development history from before the first public release (`v0.1.0`, Semantic Versioning). Its milestone labels, claims, and numbers describe that historical state — not the shipped compiler. For current status see `README.md`, `CHANGELOG.md`, and `docs/ROADMAP.md`.


This release advances the frontend/runtime architecture and does not claim a production native compiler.

## Integrated
- Typed HIR data model and structural type unifier (including occurs check, generic variables, collections, optionals and function types).
- Runtime ABI value/handle declarations and a precise non-moving mark/sweep heap. Pointer fields are traced only from explicit descriptors; roots are explicit handles.
- Module graph loader with recursive imports, export tables, duplicate export checks, missing imported-name checks and import-cycle detection.
- Class metadata model with inheritance-cycle validation, base-class checks, subclass queries and inherited method lookup.
- Definite-assignment pass with branch intersection and conservative loop handling.
- `check` pipeline invokes semantic, definite-assignment and class-model validation.

## Not yet complete (do not treat as implemented)
- Cranelift machine-code emission, object-file generation and system linker invocation.
- End-to-end Typed HIR lowering from every AST expression and generic function instantiation.
- Runtime integration with generated machine code, stack-map/root registration, write barriers and automatic GC safe points.
- Executable standard-library implementations and complete cross-module symbol/type import integration.
- Full virtual method call lowering, vtables, object layout, constructors and field initialization semantics.

The current environment did not provide `cargo` or `rustc`; this source snapshot could not be compiled or tested here. Validate with `cargo test` and `cargo build` before relying on it.
