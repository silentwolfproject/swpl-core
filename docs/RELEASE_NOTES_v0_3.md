# SWPL v0.3 — Integrated Static Semantics

> **Pre-public development note.** This file records internal development history from before the first public release (`v0.1.0`, Semantic Versioning). Its milestone labels, claims, and numbers describe that historical state — not the shipped compiler. For current status see `README.md`, `CHANGELOG.md`, and `docs/ROADMAP.md`.


## Scope of this release

This release replaces the former basic name validator with a whole-module semantic
checker. It collects top-level functions/classes before checking bodies, enabling forward
references to declared functions and classes. It introduces an internal type model and
checks inferred local types, annotations, function signatures, call arity, argument types,
return values, unary/binary operators, boolean conditions, list/map indexing, iterable loops,
class members, and mutability.

## New diagnostics

Examples of newly rejected constructs include:

```swpl
fn main() {
    let count: int = 1;
    count = 2;                 # immutable assignment
    let invalid = 1 + "two";   # incompatible operands
}
```

```swpl
fn greet(name: str) -> str { return name; }
fn main() { greet(42); }      # argument type mismatch
```

## Current limits

This is not a claim of a finished production compiler. Generic type variables are not
unified, imported exports are not loaded into the type environment, inheritance and virtual
dispatch are not checked, control-flow definite assignment is not implemented, and the
native backend/runtime remain unimplemented. The implementation uses `any` for unannotated
function parameters/returns until inference variables are introduced in a later HIR pass.
