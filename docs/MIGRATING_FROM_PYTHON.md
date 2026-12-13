# Migrating from Python to SWPL

SWPL is deliberately close to Python: if you know Python, you already know
most of the vocabulary — `if`, `while`, `for`, `class`, `import`, `try` —
and you can read SWPL code on day one. The differences are not cosmetic.
They come from one decision: **SWPL is a statically typed, compiled
language, not an interpreter.** Every difference below follows from that.

| Python (interpreter) | SWPL (compiled, typed) |
|---|---|
| Bytecode interpreted line by line | Compiled to a native binary (`swpl build`) |
| Types are checked at runtime | Types are checked at compile time |
| Whitespace/indentation defines blocks | `{ }` braces define blocks |
| `def name(args):` | `fn name(args) -> type { ... }` |
| Dynamic objects (`__dict__`, `getattr`) | Declared, typed class fields |
| Scripts are the program | Scripts **compile into** a standalone executable |

---

## 1. Blocks: indentation becomes `{ }`

Python uses indentation and a trailing colon. SWPL uses braces and
semicolons — every statement ends with `;`.

```python
def greet(name):
    if name:
        print("hello")
    return name.upper()
```

```swpl
fn greet(name: str) -> str {
    if len(name) > 0 {
        print("hello");
    }
    return "HI " + name;
}
```

Rules that follow from this:

- `elif` becomes `else if`.
- There is no `pass` block filler; an empty block is just `{ }`.
- One statement per line is the convention, but braces let you put a short
  block on one line: `if ready { start(); }`.

## 2. Functions: `def` becomes `fn`, types are explicit

Python infers parameter and return types at runtime. SWPL requires them in
the signature — this is what buys compile-time checking and native speed.

```python
def add(a, b=10):
    return a + b
```

```swpl
fn add(a: int, b: int) -> int {
    return a + b;
}
```

Consequences:

- **Default arguments and keyword arguments are supported.** A trailing
  parameter may declare a default (`fn add(a: int, b: int = 10)` →
  `add(5)` is `15`, `add(5, 1)` is `6`), and any argument may be passed
  by name in any order (`add(b=2, a=5)` is `7`).
- No `*args` / `**kwargs`. Functions that need a variable count use a
  `List<T>` parameter (`print` itself is the exception: it accepts
  multiple arguments).
- The return type is part of the signature (`-> int`, `-> str`, `-> void`
  when nothing is returned).
- Functions live at module level. The idiomatic shape is small named
  functions plus classes — not nested closures capturing mutable state.

## 3. Variables are typed and declared

```python
count = 0
name = "swpl"
items = []
```

```swpl
var count: int = 0;
var name: str = "swpl";
var items: List<str> = [];
```

- `var` declares a mutable variable; `let` declares a read-only one.
- The type annotation is usually written out. It is the contract the
  compiler checks every assignment against.
- `None`, `True`, `False` (and lowercase `true`/`false`) both spellings
  work; the value `None` is how absence is represented.
- `x = y` without `var`/`let` is not a declaration — declare first.

## 4. Classes: fields are declared, `self` stays

```python
class Bot:
    def __init__(self, name):
        self.name = name

    def greet(self):
        return f"hi {self.name}"
```

```swpl
class Bot {
    var name: str;

    fn __init__(self, name: str) {
        self.name = name;
    }

    fn greet(self) -> str {
        return "hi " + self.name;
    }
}
```

- Every field is declared once with a type: `var name: str;`
- Methods are `fn` definitions inside the class; `self` is the explicit
  first parameter, exactly as in Python.
- Inheritance works positionally: `class Dog(Animal) { ... }`, with
  `super.method()` available in overrides.
- There is no dynamic attribute bag: no `getattr`/`setattr` tricks, no
  monkey-patching. If a field is not declared, it does not exist — and the
  compiler tells you immediately instead of at 3 a.m. in production.

## 5. Core types and collections

| Python | SWPL |
|---|---|
| `int`, `float`, `str`, `bool` | same names |
| `list[int]` | `List<int>` |
| `dict[str, int]` | `Map<str, int>` |
| `tuple` | *(no tuples — use a small class)* |
| set literal `{1, 2}` | `set([1, 2])` / `frozenset([...])` functions |
| `None` | `None` |

Differences that matter:

- **No comprehensions.** `[f(x) for x in xs if ok(x)]` becomes a loop with
  `list_append(out, ...)`. This is also how the reference examples are
  written, so the pattern is easy to copy.
- **No unpacking.** `a, b = pair()` does not exist, because there are no
  tuples. Return a small class instance instead (see the `CompletedProcess`
  class in `stdlib/subprocess.swpl` and the `Path` class in
  `stdlib/pathlib.swpl` for the pattern).
- Heterogeneous literals fail type unification: `[1, "two"]` is an error.
  Use `List<any>` / `Map<str, any>` when a collection truly mixes types
  (typical for JSON payloads), and narrow with `json.kind(...)`.
- Nested generics need a space before the closing bracket:
  `List<List<int> >`, not `List<List<int>>`.

## 6. Strings: methods become functions, no f-strings

Python puts operations on the value: `text.upper()`, `text.split(",")`,
`",".join(parts)`. SWPL has no `str` methods — the same operation is a
free function taking the string first:

| Python | SWPL |
|---|---|
| `text.upper()` / `text.lower()` | `upper_text(text)` / `lower_text(text)` (`strings`), or `upper(text)` (`string`) |
| `text.strip()` | `strip(text)` |
| `text.split(",")` | `split(text, ",")` / builtin `str_split(text, ",")` |
| `",".join(parts)` | `join(",", parts)` / builtin `str_join(",", parts)` — argument order is separator-first |
| `text.replace(a, b)` | `replace(text, a, b)` |
| `text.startswith(p)` | `str_starts_with(text, p)` |
| `text.endswith(p)` | `str_ends_with(text, p)` |
| `a in text` | `str_contains(text, a)` |
| `len(text)` | `len(text)` — counts Unicode code points |

String facts that differ from intuition:

- Indexing `text[i]` (including negative indices) yields a one-character
  `str`. Strings are immutable; `text += part` builds a new string.
- There are **no f-strings and no `%` formatting**. Build text with `+`
  and `str(value)`, or use the format-spec subset: `format(value, spec)`
  (e.g. `format(n, "05d")`, `format(x, ".2f")`).
- Byte-oriented helpers (`str_find_bytes`, `str_slice`) work in UTF-8
  bytes; visible indexing works in code points. Don't mix the two on
  non-ASCII text.

## 7. Lists and maps: spelled-out operations

| Python | SWPL |
|---|---|
| `xs.append(v)` | `list_append(xs, v)` |
| `xs.pop()` | `list_pop(xs)` (raises on empty) |
| `xs[i] = v` | `xs[i] = v;` (works) |
| `xs[0:2]` slicing | *(unsupported — build a new list with a loop)* |
| `m[k]` read | `m[k]` (works; raises `KeyError` if absent) |
| `m[k] = v` | `map_set_str(m, k, v)` for string keys, `map_set(m, k, v)` for int keys |
| `k in m` | `map_contains_str(m, k)` / `map_contains(m, k)` |
| `del m[k]` | `map_remove_str(m, k)` / `map_remove(m, k)` |
| `m.get(k, default)` | check `map_contains_str` first, then read |
| `enumerate(xs)` | `enumerate(xs)` → `List<List<any>>`; read `pair[0]`, `pair[1]` (no unpacking) |
| `zip(a, b)` | `zip(a, b)` → pairs truncated to the shorter input |

Common builtins with the same names as Python: `len`, `sorted`, `reversed`,
`sum`, `min`, `max`, `range`, `str`, `int`, `float`, `bool`, `repr`, `chr`,
`ord`, `hex`, `oct`, `bin`, `pow` (including 3-argument modular power),
`divmod` (returns `[quotient, remainder]` — again, no tuples), `all`, `any`,
`bytes`, `dict`, `set`/`frozenset` (deduplicated lists), `type`/`type_of`,
`isinstance`, `callable`, `hash`, `iter` (identity), `format`.

## 8. Control flow

- `elif` → `else if`. `and`/`or`/`not` and `&&`/`||`/`!` are both accepted;
  the symbolic forms are the house style.
- `for x in xs`, `for i in range(n)`, `for i in range(a, b)` work as in
  Python. `range` is a real loop construct, not a lazy iterator.
- `break` and `continue` exist. There is no conditional *expression*
  (`a if c else b`); assign in an `if`/`else` block instead.
- Equality is `==`/`!=` for values of every type (strings compare by
  content). `is` does not exist — use `id(x)` if you truly need identity.
- Truthiness mirrors Python for `bool(x)`, but conditions on typed values
  should be explicit booleans (`len(name) > 0`, not `if name`).

## 9. Numbers: fixed-width, Python-flavoured semantics

- `/` is true division (`7 / 2 == 3.5`), `**` is power, `%` follows the
  divisor's sign exactly like Python (`-7 % 3 == 2`).
- `int` is a signed 64-bit integer (`sys.maxsize()`), **not** arbitrary
  precision. `float` is IEEE double. `round()` uses banker's rounding,
  like Python.
- Integer division that truncates is `divmod(a, b)[0]`; there is no `//`
  operator — write the floored quotient explicitly when you need it.

## 10. Exceptions

`try` / `except` / `else` / `finally` / `raise` exist with Python's
exception names (`ValueError`, `KeyError`, `OSError`, `EOFError`, ...):

```swpl
try {
    var n: int = str_to_int(text);
    print(n);
} except ValueError as error {
    print("bad number: " + error);
} finally {
    print("done");
}
```

- `raise RuntimeError("message");` raises by name with a message.
- The bound `error` variable is the exception **message string**; the
  exception class is matched by the `except` clause, not recovered at
  runtime.
- Division by zero and invalid conversions raise catchable exceptions
  instead of crashing the process.

## 11. Imports and modules

```python
import os
from json import loads
from .sub import helper as alias
```

```swpl
import os
from json import loads
from .sub import helper as alias
```

The import syntax is Python's, including dotted packages (`import pkg.sub`),
relative imports, `import *`, and packages as directories with
`__init__.swpl` re-exporting names. Two professional caveats:

- Modules share **one flat namespace** once imported. Importing both
  `http` and `requests` collides on `get`/`post`; import one per program
  (private helpers are prefixed, e.g. `_requests_*`, to avoid collisions).
- There is no `if __name__ == "__main__":` guard. The entry point is a
  top-level `fn main()`. Library code should export functions/classes;
  executable code defines `main`.

## 12. Input, output, files, and processes

| Python | SWPL |
|---|---|
| `print(a, b)` | `print(a, b);` (multiple arguments supported) |
| `input(prompt)` | `input_prompt(prompt)` returns the line; `input()` reads without a prompt; EOF raises `EOFError` |
| `open(p).read()` | `read_text(p)` (whole file) or `io.open(p, "r")` returning a `TextFile` |
| `open(p, "w").write(s)` | `write_text(p, s)` / `append_text(p, s)` |
| `with open(...) as f:` | *(no `with` — close explicitly, ideally in `finally`)* |
| `sys.argv[1]` | `sys.argv(1)` — `argv` is a **function**, not a list; `sys.argv_list()` gives the list |
| `os.environ["K"]` | `os.getenv("K")` (alias of `os.get_env`); test presence with `os.env_exists("K")` first |
| `os.system(cmd)` | `os.system(cmd)` → exit code |
| `subprocess.run(cmd, capture_output=True)` | `subprocess.run_capture(cmd)` → `CompletedProcess{stdout, exit_code}` |
| `subprocess.check_output(cmd, text=True)` | `subprocess.check_output(cmd)` → stdout text (raises on failure) |
| `sys.exit(3)` | `from sys import exit; exit(3)` (alias of `exit_with`) |
| `time.sleep(1)` | `from time import sleep; sleep(1.0)` — seconds, always; there is no `sleep_ms` in user code |
| `math.isnan(x)` / `math.isinf(x)` | `from math import isnan, isinf` (aliases of `is_nan`/`is_inf`) |
| `statistics.mean(xs)` | `from statistics import mean` over `List<float>`; use `mean_int` for `List<int>` |
| `datetime.datetime.now()` | `from datetime import now; now()` |

`TextFile` supports `read(count)`, `read_all()`, `readline()`, `write()`,
`seek()`, `tell()`, `flush()`, `close()`, `closed()`. A failed whole-file
read returns an invalid string id rather than raising — check
`fs.exists(path)` (or `os.path_exists(path)`) before consuming the result.

## 13. Building and running: compiled, not interpreted

```sh
swpl run script.swpl            # quick dev run (interpreter-free dev path)
swpl build script.swpl          # native executable next to the source (build/)
swpl build script.swpl --release  # -O3
```

- There is no SWPL interpreter: `run` compiles and executes; `build`
  produces a standalone native binary that needs no Python at runtime.
- Optimized builds are the reference for benchmarks; `-O1` is the default
  for `build`, `--release` selects `-O3`.
- Packages: `swpl init`, `swpl install`, `swpl venv`, `swpl list` mirror the
  familiar pip/venv workflow (`swpl.toml` manifests, `site-packages`).

## 14. What does not (yet) translate

Be deliberately aware of these gaps when porting — each has an idiomatic
SWPL workaround, and none should be papered over with hacks:

| Python feature | SWPL status / workaround |
|---|---|
| Decorators (`@memoize`) | Not supported. Call a helper function explicitly. |
| Lambda / closures | No lambda syntax. Name module-level `fn`s; pass data explicitly. |
| Generators / `yield` | Not supported. Build a `List<T>` eagerly, or chunk work into a class `step()` (§15). |
| `async` / `await` syntax | **Supported natively:** `async fn` + `await coro` (§15). The cooperative `asyncio` scheduler remains for poll-driven chunked work. |
| Threads | Not supported (no preemptive concurrency). Processes via `subprocess` are the parallelism story. |
| Comprehensions | Rewrite as explicit loops with `list_append`. |
| Tuples / unpacking | Return a small class or a `List<any>` (e.g. `divmod`). |
| Default/kw arguments, `*args` | Pass every argument positionally; use a `List<T>` parameter for variable counts. |
| `with` statements | Explicit `close()` in a `finally` block. |
| Walrus `:=`, ternary expressions | Plain assignment in blocks. |
| Dynamic attributes / monkey-patching | Declared, typed fields only. |

## 15. Async: native `async fn` / `await`, plus cooperative tasks

SWPL has real async syntax, modeled on Python's:

```swpl
from time import sleep

async fn fetch_value(x: int) -> int {
    sleep(0.01);
    return x * 2;
}

async fn outer(x: int) -> int {
    let y: int = await fetch_value(x);
    return y + 1;
}

fn main() {
    let v: int = await outer(20);   # 41
    print(v);
}
```

The rules that matter when porting:

- `def` becomes `async fn` (e.g. `async def f(...) -> T:` →
  `async fn f(...) -> T { ... }`). Only top-level functions can be
  async; async methods and generic async fns are rejected
  with a clear error — wrap per-object state in an argument or use a
  top-level helper.
- Calling an async fn does **not** run its body. It spawns a
  `Coroutine<T>` handle and returns immediately. `await handle`
  drives the coroutine to completion and yields its `T` return value.
  `return` inside the body still returns `T`, never `Coroutine<T>`.
- `await` can appear anywhere an expression can — inside `main`, in
  another async fn (nested awaits work), in a `try` block. An
  exception raised inside the coroutine is re-raised at the await
  site, so ordinary `try`/`except` around the `await` catches it.
- `sleep(seconds)` inside a coroutine suspends it until its wake
  deadline instead of blocking the thread. (In plain code it still
  blocks, exactly like Python.) Note there is no event loop to drive
  concurrent coroutines for you: each `await` runs its coroutine to
  the next suspension/completion before returning control.
- Calling an async fn through a variable (indirect call) is rejected;
  call it by name. Store the returned handle in a typed variable
  (`let pending = scale(1.5); let v: float = await pending;`) if you
  need to separate spawn from await.
- `async` and `await` are keywords now. The `asyncio` module name is
  unaffected.

For work that is naturally chunked and poll-driven — or code ported
from a `Task`-class design — `stdlib/asyncio.swpl` still provides the
cooperative scheduler: subclass `Task`, override `step()`, drive with
`run_all`. Import the names you need bare (`from asyncio import Task`)
— qualified class references in base/type positions
(`class C(asyncio.Task)`, `List<asyncio.Task>`) are not supported:

```swpl
from asyncio import Task, run_all

class CountTask(Task) {
    var remaining: int;
    fn __init__(self, n: int) {
        self.remaining = n;
    }
    fn step(self) -> bool {
        if self.remaining <= 0 {
            self.done = true;
            return true;
        }
        self.remaining -= 1;
        return false;
    }
}

fn main() {
    var tasks: List<Task> = [CountTask(3)];
    run_all(tasks);
}
```

Timers are built in: `SleepTask(ms)` completes after a delay, and
`wait(task)` / `run_all(tasks)` poll until completion. Failures inside
`step()` are captured into `task.error` instead of escaping the loop.
Blocking calls inside `step()` block the whole loop — chunk long work
accordingly.

Prefer native `async fn`/`await` for new code: it reads like Python,
keeps the call stack intact, and needs no scheduler boilerplate.
Verified examples: `examples/v07/async_coroutines.swpl` (native) and
`examples/v07/asyncio_tasks.swpl` (cooperative).

## 16. Migration checklist

1. Add braces and semicolons; convert `def` → `fn` with typed parameters
   and an explicit `->` return type.
2. Declare every variable: `var name: Type = value;`.
3. Replace method calls on primitives with free functions (§6, §7).
4. Replace comprehensions, unpacking, f-strings, and `with` blocks with
   loops, small classes, concatenation/`format`, and explicit close.
5. Replace `sys.argv[i]` with `sys.argv(i)`; guard `main` as a plain
   top-level `fn main()`.
6. Split heterogeneous data into typed classes or `Map<str, any>` +
   `json.kind(...)` narrowing.
7. Verify with `swpl check`, iterate with `swpl run`, and measure with a
   `--release` build.

## 17. Common compile errors and what they mean

| Symptom | Cause | Fix |
|---|---|---|
| `expected ';'` | Missing statement terminator | Add `;` — every statement ends with one |
| type mismatch on assignment | Variable declared with a different type | Match the declared `Type`, or convert (`str_to_int`, `int_to_str`) |
| `List<List<int>>` parse error | Nested generics need a space | Write `List<List<int> >` |
| unknown method on `str` | Methods don't exist on primitives | Use the free-function form (§6) |
| heterogeneous literal rejected | `[1, "two"]` can't unify | Use `List<any>` / a small class |
| `KeyError` at runtime | Map read of absent key | Guard with `map_contains_str` |
| invalid string value after read | Failed `read_text` returns a negative id | Check `fs.exists(path)` first |

## 18. Popular Python libraries in SWPL: `requests`, `rich`, `bs4`, `websocket`

SWPL ships Python-shaped surfaces for the libraries below; names and
roles match Python, with SWPL-only extensions called out. The three
third-party packages live in `libraries/` (installable with
`swpl install`, see `libraries/README.md`); `websocket` is stdlib.

### `requests` (Python `requests`, plus extensions)

```swpl
import requests

fn main() {
    var page = requests.get("https://example.com", timeout=10.0);
    var session = requests.session(10000, "");
    var files: Map<str, str> = {};
    files["upload"] = "hello";
    var reply = session.post("https://example.com/up", files=files, data="x=1");
    var async_page = await requests.get_async("https://example.com");
}
```

- Verbs (`get`/`post`/`put`/`patch`/`delete`/`head`/`options`/
  `request`), `Session`, `Response`, `Request`, `PreparedRequest`,
  and `Codes` keep Python's names. `codes.ok`-style lookup is spelled
  `lookup_status_code("not_found")` because SWPL has no dict-attribute
  access on the codes object.
- Typed SWPL spellings: `headers`/`params`/`cookies` are
  `Map<str, str>`, `timeout` is float **seconds**, and `json=` takes a
  pre-serialized JSON string. The default timeout is 30 seconds
  (Python's default is "wait forever") so a hung server cannot block a
  program indefinitely; pass `timeout=` explicitly when you need
  Python's exact behavior.
- `files=` is real `multipart/form-data`: a `Map<str, str>` value is
  raw content (filename = field name), `"@path"` uploads that file,
  and `FilePart(filename, content, content_type)` (via
  `file_part_spec`) sets an explicit filename/content type. A
  form-string `data=` (`"a=1&b=2"`) becomes regular multipart fields,
  like Python's `data={...}` dict.
- SWPL-only supersets (Python `requests` has neither): top-level
  async helpers (`request_async`, `get_async`, ..., and
  `session_get_async(sess, url, ...)` taking the session first —
  async *methods* are rejected by the compiler, §15), and an
  `http_version` parameter (1 = native HTTP/1.1, 0 = auto negotiation,
  2, 3) on every verb, `Session`, `Request`, and `PreparedRequest`.
- `Response` mirrors Python: `status`, `ok()`, `text()`, `json()`,
  `header(name)`, `raise_for_status()`, redirect `history`,
  `req_method`/`req_url`, and timing (`elapsed` seconds float,
  `elapsed_ms` exact) — Python's `rel_url`/`timedelta` shapes become
  strings/numbers in SWPL.

### `rich` (Python `rich`)

`Console(w, h, force_terminal, safe_box, legacy_windows, tab_size,
color_system, quiet, record, markup, highlight, soft_wrap)` keeps
Python's parameter names and order for the common prefix; rendering
methods (`rule`, `panel`, `status_line`, `print`, `print_json`,
`columns`, `status`, `inspect_value`) **return strings** instead of
writing to stdout, which makes them directly testable (use
`export_text()`/`save_text(path)` with recording enabled to capture
output). `Text` carries `spans` (`Span` records from `stylize`) and
the Python helpers `pad`/`pad_left`/`pad_right`, `fit`, `truncate`,
`divide`, `join`, `wrap`, `render`, `cell_len`, and the
`Text.styled()` classmethod. `Panel` supports the named box styles
(`rounded`/`heavy`/`double`/`square`/`normal`/`horizontal`, default
ASCII), `Table` adds footers and `column_count`/`row_count`,
`Progress` exposes the start/update/task lifecycle, and `Status`,
`Spinner`, `Markdown`, `Syntax`, `Live`, and `Columns` renderables
are available as classes and `make_*` factories.

### `bs4` (Python `beautifulsoup4`)

`BeautifulSoup(html)` parses lenient HTML (implied end tags like
`<li>`/`<p>` follow HTML5, unlike Python's `html.parser` nesting).
Navigation mirrors Python: `find`/`find_all`/`find_by_id`, `text`/
`stripped_text()`, `prettify()`, and parent/sibling traversal —
`parent`, `parents()`, `next_sibling`, `previous_sibling`,
`next_element`, `previous_element`, `find_parent(s)`,
`find_next_sibling(s)`, `find_previous_sibling(s)`, `extract()`,
`decompose()`, plus `insert()`/`replace_with()` mutation. Where
Python returns `None`, SWPL returns an empty sentinel `SoupTag`
(test it with `is_missing()`); `parent` of the document root is that
same sentinel. `select()`/`select_one()` implement the soupsieve
subset Python users reach for: selector groups (`p, div`), `>`/`+`/`~`
and descendant combinators, attribute operators (`~= |= ^= $= *= !=`
with optional `i` flag), and pseudo-classes (`:first-child`,
`:nth-child(an+b)`, `:only-of-type`, `:empty`, `:root`, `:not(...)`,
`:is(...)`, `:where(...)`, `:has(...)`, `:contains("...")`).
Subtree `select` still sees ancestors above the search root, exactly
like soupsieve.

### `websocket` (Python `websocket-client`, stdlib)

`import websocket` gives the websocket-client surface plus a server
Python's client package does not have: `create_connection(url)`,
`WebSocket` (`connect`, `send`/`send_text`/`send_binary`, `recv`/
`recv_text`/`recv_bytes`, `ping`/`pong`, `close`, `poll`), hook-driven
`WebSocketApp` (`on_open`/`on_message`/`on_close`/..., `run_forever`),
`OPCODE_*`/`STATUS_*` constants, and `WebSocketServer`/
`WebSocketServerApp` (`accept`, `serve_one`, `serve_forever`) for
serving `ws://`/`wss://` endpoints. Timeouts are milliseconds
(`settimeout(ms)`; `settimeout_s(seconds)` is the Python-shaped
spelling), headers are a `"Name: value\r\n..."` block, and native
async helpers (`ws_connect_async`, `ws_recv_async`, `ws_send_async`,
`ws_close_async`) cover the async case websocket-client lacks.
Fragmented messages are reassembled, ping auto-replies pong, client
frames are masked, and large/binary frames round-trip byte-identical.

SWPL trades Python's runtime flexibility for compile-time certainty and
native speed. Ported code keeps Python's vocabulary and architecture —
functions, classes, modules, exceptions — while making every type, block,
and effect explicit. That explicitness is the migration: once the braces
and types are in, the program you wrote is the program that ships.


## Foundation updates: FFI, processes, bytes, and zip

### Reaching native libraries: `extern fn` (FFI)

Python leans on C extensions; SWPL's equivalent is a generic FFI
declaration — no per-library compiler support:

```swpl
extern fn sqlite3_open(filename: str, ppDb: ptr) -> int link "sqlite3"
extern fn sqlite3_exec(db: ptr, sql: str, cb: ptr, arg: ptr, err: ptr) -> int link "sqlite3"
```

- Boundary types are scalars only: `int/i32/i64/u32/u64`,
  `float/f64/f32`, `bool`, `str`, `ptr` (and `void` return). A
  generated C wrapper marshals SWPL's i64 slots (floats ride as f64
  bits) to real C types; `str` crosses as NUL-terminated `char*`
  (string-id ↔ `const char*` via runtime helpers), `ptr` is the raw
  address (`ffi_null()` is NULL).
- `link "sqlite3"` appends `-lsqlite3` to the link; `as "c_name"`
  renames the C symbol. Out-parameters use `ffi_alloc_ptr`/
  `ffi_alloc_int` cells or `addr_of(local)`; read/write them with
  `ffi_load_ptr`/`ffi_store_int`/… and release with `ffi_free`.
- The stdlib `sqlite3` module (`import sqlite3`, in
  `stdlib/sqlite3.swpl`) is exactly this, wrapped DB-API-style —
  see `docs/FOUNDATION.md`.

### Processes without a shell

`os_system`/`os_popen` keep Python's shell-string convenience (and
its injection risk). The safe foundation primitives take argv lists
and never involve a shell — metacharacters are inert data:

```swpl
var out: str = os_popen_argv(["python3", "-c", "print(1+1)"]);  // "2\n"
var h: int = os_spawn_argv(["cat"]);                            // piped stdin/stdout
os_process_write(h, "hello\n");
var line: str = os_process_read_line(h);                        // "hello"
os_process_kill(h);
var code: int = os_process_wait(h);                             // 143 (SIGTERM)
```

### Bytes are `List<int>`, text is UTF-8 — keep them apart

`file_write_bytes(path, data)`/`file_read_bytes(path)` move raw
`List<int>` (values 0..255) losslessly, NUL bytes included — this is
how PNGs/PDFs/archives round-trip byte-identical. `str` I/O is
UTF-8 text; `bytes_to_str_lossy` is for display only (invalid bytes
and NUL become U+FFFD). Rule of thumb: if it came from the network
or disk as binary, stay in `List<int>` until you mean text.

### ZIP is stdlib now

`import zipfile` (stdlib) reads/writes STORE entries with pure-SWPL
CRC-32 — enough to carry `.xlsx`/`.docx` containers, which the
`swplxl` library builds on. DEFLATE is the known next primitive
(gaps list in `docs/FOUNDATION.md`).

### More Python-named stdlib: traceback, mmap, fileinput, optparse, cmd, socket

Batch-6 parity modules use the exact Python names in both import styles;
each module header lists its divergences. The ones that bite Python
programmers first:

- `traceback`: SWPL exceptions are message-based (no frame/traceback
  objects), so the type name and message travel as strings.
  `format_exception_only` matches CPython byte-for-byte;
  `format_exception` adds CPython's header line. There is no
  `format_tb`/`extract_tb` — nothing to extract frames from.
- `mmap`: bytes live in an in-memory `List<int>` buffer; construct with
  `mmap_file(path)` or `mmap(data)`. Reads after `close()` return empty
  instead of raising.
- `fileinput`: `input(files)` returns a `FileInput` (CPython iterates a
  global instance); files are read eagerly with identical observable
  line order/counters; `inplace=True` raises `ValueError`; `"-"` reads
  stdin until an empty line. Note the known flat-namespace cost: in a
  program that imports `fileinput`, bare `input()` resolves to
  `fileinput.input` — use `input_prompt("")` for the console builtin.
- `optparse`: `OptionParser` returns `Map<str, str>` (like `argparse`
  here); `--name value`, `--name=value`, `-x value`, `-xValue`, and
  flags are supported; `-h`/`--help` and unknown options raise
  `ValueError` carrying the generated help text.
- `cmd`: commands are registered by name (`register_command`) instead of
  Python's `do_*` dispatch (SWPL has no dynamic attribute method
  lookup); `cmdloop(lines)` consumes a scripted list and returns the
  transcript; empty lines repeat the last line, as in CPython.
- `socket`: the `socket` class wraps the `net` intrinsics — IPv4
  stream/datagram only; `setsockopt` accepts only
  `(SOL_SOCKET, SO_REUSEADDR)` as a documented no-op; `getsockname()`
  returns the local port (no host intrinsic); `gethostname()` reads
  `$HOSTNAME` with a `localhost` fallback. `makefile`/`dup`/`fileno`/
  `shutdown` are not provided.

### Snippet-shaped code that just works

The canonical combined snippet — comma imports, aliased from-import,
`with` session, parsed response text — is regression-locked in
`examples/v07/requests_bs4_snippet.swpl` +
`scripts/test-requests-bs4-snippet.sh` (localhost fixture, `check`/
`run`/`build` parity, byte-identical binary downloads). Python-idiom
soup access (`soup.p.get_text()`, `soup.div.text`) works through the
generic `__getattr__` fallback; the one deliberate divergence is
`__exit__(exc)` taking a single argument.
