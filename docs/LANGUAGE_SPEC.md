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
