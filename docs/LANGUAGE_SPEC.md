# SWPL language foundation — draft (implementation status: v0.1.0)

> This spec describes the shipped compiler at the version declared in
> `Cargo.toml` (currently `v0.1.0`). Internal pre-public milestone labels
> were retired at the first public release; see `docs/ROADMAP.md`.

## Lexical rules
- UTF-8 source; identifiers currently ASCII `[A-Za-z_][A-Za-z0-9_]*`.
- `#` starts a line comment.
- Strings use single or double quotes with `\\n`, `\\r`, `\\t`, `\\\\`, `\\"`, `\\'`.
- Semicolons are optional statement terminators where the parser can determine boundaries.
- Blocks use `{` and `}`.

## Declarations
```swpl
let immutable_value: int = 10;
var mutable_value = 20;
fn add(a: int, b: int) -> int { return a + b; }
class Point { var x: float; var y: float; }
```
`let` is immutable and `var` is mutable. The current frontend enforces immutable assignment,
checks declared/inferred expression types, and checks explicit function return contracts. A
non-void function with an explicit return type must return on every statically visible path.

## Imports
```swpl
import math
from collections import List as ArrayList
```
The resolver maps `a.b` to `a/b.swpl` under project and stdlib roots. `check` recursively
resolves imports and validates exports/cycles. `build` flattens supported dependencies
dependency-first; imported functions/classes, aliases, namespace members, and built-in
`List`/`Map` type imports are supported, as are imported globals and aliases. Global
initializers execute dependency-first and in source order before `main`; reading a global before
its initializer runs raises `NameError`. Imported aliases share the original global storage.

## Operators and precedence (high to low)
| Level | Operators |
|---:|---|
| 14 | call `f(x)`, member `.`, index `[i]` |
| 13 | `**` (right associative) |
| 12 | `* / // %` |
| 11 | `+ -` |
| 10 | `.. ..=` |
| 9 | `<< >>` |
| 8 | `< <= > >=` |
| 7 | `== !=` |
| 6 | `&` |
| 5 | `^` |
| 4 | `|` |
| 3 | `and`, `&&` |
| 2 | `or`, `||` |
| 1 | `= += -= *= /= %=` (right associative) |

Unary operators: `+`, `-`, `not`, `!`, `~`.
The lexer recognizes all listed tokens. The parser supports expression forms listed above.
Compound assignment is represented as assignment AST nodes.

## Indexing, equality, optionals, and builtin names
- **Negative indexing (Python semantics):** `xs[-1]` is the last element and
  `xs[-len(xs)]` the first, for lists and strings alike, in reads and writes
  (`xs[-1] = v`). An index that is still out of range after this adjustment
  raises `IndexError` at run time.
- **Slices:** `value[start:stop:step]` works on strings and lists, with any
  part omitted and negative bounds/steps following Python. An assignment may
  also traverse a call result to reach the mutated container or field, as in
  `box.get()[0] = 9` or `make_holder().v = 1`; assigning directly to a call
  result (`make() = 1`) is rejected with a clear diagnostic.
- **Chained comparisons:** `a < b < c` has the usual comparison value. The
  parser currently desugars the middle operand into both comparisons, so a
  side-effecting middle operand may be evaluated twice when the first
  comparison is true; this limitation is tracked in `TODO.local.md`, not a
  language-level recommendation to rely on side effects there.
- **Dynamic `any` access:** length, indexing, iteration, member reads,
  method calls, and calling a stored function dispatch on the runtime tag.
  Member access on a scalar `any` (for example `var a: any = 1; a.value`)
  raises a `TypeError` in both `run` and the built
  binary. Indexing a typed collection with an `any` key and `any` range
  bounds remain bind-first (see `TODO.local.md`).
- **Collection equality is identity:** two distinct lists/maps with equal
  contents compare `False` with `==`; a collection equals only itself.
  Compare contents element-wise (or via `sorted(...)`/lengths) when that is
  what you mean. Strings compare by content.
- **`Optional<T>` (`T?`) holds reference types only in the native backend:**
  classes, `list<...>`/`List<...>`, `dict<...>`/`Map<...>` and applied
  generic types may be optional (`C?`, `List<int>?`, `list[int]?`). A scalar
  optional (`int?`, `str?`, `float?`, `bool?`),
  including a ternary with a `None` branch inferred as one, is rejected
  identically by `check`, `build`, and `run`. Use `any` for a scalar-or-`None`
  value (bind it to a typed variable to narrow), or an optional class type.
- **Builtin names are reserved:** a top-level `fn` in user code may not be
  named after a builtin (`len`, `print`, `abs`, `min`, `input`, ...); the
  definition is rejected with a rename hint in all modes. This never applies
  to methods, and a local/global *variable* holding a function value may
  still be called by a builtin spelling (`var len = f; len(x)` calls `f`).
  Stdlib implementation modules may define builtin-named wrappers
  (`math.abs`, `fileinput.input`).

## Generics
- **Canonical collection type names:** `list` and `dict` are the Python
  spellings for the native list/map types. Both bracket and angle generic
  syntax are accepted in type positions (`list[int]`, `list<int>`,
  `dict[str, int]`, `dict<str, int>`), nested forms such as
  `list[dict[str, int]]` included, and the legacy `List<...>`/`Map<...>`
  spellings remain accepted as aliases. Bare `list`/`dict` (and `List`/`Map`)
  are the dynamic collection types. They can also be imported as type
  aliases, for example `from collections import list as L` followed by
  `var xs: L[int] = [1, 2];`. Runtime `type_of` reports `list`/`dict`.
- **Bracket generic declarations** are accepted wherever angle declarations
  are: `class Box[T] { ... }` and `fn identity[T](value: T) -> T`.
- **Generic functions** (`fn ident<T>(value: T) -> T`), **generic classes**
  (`class Box<T> { ... }`, with inferred `Box(42)` and explicit
  `Box<int>(42)` construction), and **generic methods** all compile to
  concrete specializations inferred from the receiver and argument types:
  ```swpl
  class Box {
      fn echo<T>(self, value: T) -> T { return value; }
  }
  fn main() {
      var s: str = Box().echo("hi");    // result type is str
      print(Box().echo(1.5));           // 1.5
  }
  ```
- Generic methods work declared, inherited (`Sub().echo(x)` where `echo`
  is declared on a base class), overridden, called on `self` inside other
  methods, unbound with an explicit receiver (`Box.echo(item, x)`), and on
  generic classes. The call result type is the substituted type argument,
  so `var r = box.echo(item); r.v()` types `r` as `item`'s class.
- Type parameters that cannot be inferred from receiver+arguments
  (e.g. `fn get<T>(self) -> T` called as `box.get()`) are rejected
  identically by `check`, `build`, and `run` with a "cannot infer all
  generic type parameters" diagnostic.
- Top-level `var` globals without an annotation infer their type from
  the initializer, exactly like local variables (`var s = Box();`
  gives `s` the `Box` type in every function).

## Safety goals
- Static types and checked conversions.
- Bounds-checked indexing by default.
- No null pointer values in safe SWPL; use `T?`/`None`.
- Precise tracing GC for reference objects; primitive values remain unboxed.
- Deterministic resource cleanup for files, locks, and sockets.
- FFI isolated behind explicit unsafe declarations and C-compatible layouts.
- No claim of Rust-equivalent safety until type checking, runtime, FFI, and concurrency
  rules have been fully implemented and tested.


## Function return rules
- `return` is valid only inside a function or method.
- `return value` must be compatible with the declared return type.
- `return;` is valid for `void` functions.
- `void` functions cannot return a value.
- A function with an explicit non-void return type must return on all statically
  visible paths. A loop body alone is not considered guaranteed to execute.
- Functions without an explicit return type remain dynamically inferred as `any`
  for compatibility; this is a known weaker contract.

## Closures and capture
- Lambdas (`lambda x: expr`), fn-expressions (`fn(x: int) -> int { ... }`),
  nested `fn` declarations, and plain top-level functions are all callable
  values. `.call(...)` works on each of them (and on bound methods) and is
  arity-checked like a direct call; a wrong argument count is rejected by
  `check`, `build`, and `run` identically. Nested functions and lambdas may
  call themselves recursively.
- A closure may mutate its own captured variables (a counter closure works),
  and captured **objects alias in both directions**: assigning a field inside
  the closure is visible outside, and vice versa.
- **Documented divergence from Python — captured variables are snapshots.**
  A closure captures the *values* of its free variables at creation time,
  not shared cells:
  - rebinding an outer scalar after creation is invisible inside the closure;
  - closures created in a loop capture the loop variable's value at creation
    (early binding: `0, 1, 2`, not Python's late-bound `3, 3, 3`);
  - a captured `List`/`Map` is snapshotted: element mutation or insertion
    after creation is invisible inside, mutations made inside are invisible
    outside, and `list_append` on a captured list is rejected at build time;
  - sibling closures over the same variable do not share it — each keeps its
    own copy (only a closure's own writes to its own copy persist).
  Portable code should therefore share mutable state through an object's
  fields, which do alias. Full Python cell semantics are not claimed; see
  `examples/v07/closures.swpl`, which pins both the working semantics and
  these snapshot behaviors.

## File I/O status
`io.open(path, mode)` returns a `TextFile` object with `read(count)`, `read_all()`,
`readline()`, `write(text)`, `seek(offset, whence)`, `tell()`, `flush()`, `close()`,
and `closed()` methods. Supported text modes are `r`, `w`, `a`, `r+`, `w+`, and `a+`.
Use `close()` explicitly; process shutdown closes any remaining runtime handles.
Invalid/closed handles, invalid modes, and I/O failures raise SWPL exceptions.

This is a text-only foundation, not full Python `open()` compatibility: reads with an
explicit count are byte-counted, binary modes, context managers, buffered iterator
protocols, and deterministic scope-exit cleanup are not yet implemented. `readline()`
includes the newline when present and returns an empty string at EOF.

Interactive spawned processes (`os_spawn_argv(argv)` with
`os_process_read_line`/`os_process_write`/`os_process_wait`/`os_process_kill`)
pipe the child's stdin/stdout and inherit its stderr. The POSIX implementation
(fork/execvp) is runtime-tested on Linux; the Windows implementation
(CreateProcess with inheritable pipes) is cross-compile-checked with MinGW but
is **not yet runtime-tested on a Windows host** — no hosted Windows
build-and-run smoke exists yet (see the platform policy in `docs/ROADMAP.md`).
