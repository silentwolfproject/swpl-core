# SWPL standard library status

The standard library is being split between SWPL source modules and a small native runtime
boundary. Public convenience functions should live in `.swpl` source; C is reserved for OS,
ABI, allocation, and other low-level operations. The native boundary is declared in
`crates/swpl/runtime/swpl_runtime.h` and implemented in `swpl_runtime.c`.

## Implemented native boundary (development status)

- Core output: `print` for integer, boolean, floating-point, and interned string values.
- Input/string: `input()` (one line as an interned string ID; raises `EOFError` at end of input),
  `len` for strings currently reports UTF-8 bytes (not Unicode code points),
  string concatenation, substring containment, prefix/suffix checks, and byte-offset search.
- Testing: `assert`.
- Math: integer `abs`, `min`, `max`; floating helpers `sqrt`, `floor`, `ceil`.
- Lists: literal construction, append during literal lowering, length, checked indexing,
  checked indexed mutation, and native iteration.
- Maps: integer- and string-key map literal construction, lookup, update, length, and key
  iteration. String keys use content equality even when equal text has different string IDs.
  A native map consistently uses one key type (`int` or `str`) and raises `TypeError` if an
  operation mixes key kinds. Key membership and removal are available through the
  `collections` module; removing a missing key returns false. Removal preserves open-addressing
  lookup invariants and releases managed values owned by the removed entry.
- File/environment services: `read_text`, `write_text`, `append_text`, `file_exists`,
  `remove_file`, `env_get`, and `env_set`.

The C runtime ABI test exercises the collection and file/environment functions. It is compiled
with strict warnings and also run with AddressSanitizer/UndefinedBehaviorSanitizer in the
Round 2 development environment. Rust/Cranelift integration still requires validation on the
Termux target.

## SWPL source modules

- `io.swpl` exposes SWPL-level `read_file`, `write_file`, and `append_file`
- filesystem queries and mutations (`exists`, `is_directory`, `size`, `copy`, and `remove`) are exposed by `fs.swpl`
  wrappers over the low-level I/O intrinsics.
- `os.swpl` exposes SWPL-level environment, process, and directory wrappers.
- `math.swpl` and `collections.swpl` provide native-backed numeric and collection helpers;
  their APIs remain narrower than Python's corresponding modules.
- `strings.swpl` provides `contains`, `starts_with`, `ends_with`, and `find_bytes`. Search offsets
  are UTF-8 byte offsets, not Python Unicode code-point indices. `len(str)` currently has the
  same byte-count limitation and is not CPython-compatible for non-ASCII text.

These modules are linked as source modules into a single native unit. The compiler supports
imported functions, classes, and global values; function/class/global aliases; namespace member
references; and built-in `List`/`Map` type imports. `examples/stdlib_smoke.swpl` exercises native
imports from `fs`, `os`, `testing`, `collections`, `math`, `strings`, `sys`, and `time`.
`examples/v07/stdlib_io_smoke.swpl` exercises `io` text operations alongside `fs` file queries
and removal, guarding against cross-module symbol collisions, and
`examples/v07/global_imports.swpl` exercises global initialization and shared imported storage.

## Explicitly incomplete foundations

Typed HIR is produced for diagnostics/type inference but is not yet the authoritative input to
Cranelift codegen; native codegen still passes through an AST compatibility representation.
Native class construction, field access, constructor initialization, and virtual method
dispatch are implemented, but compiler-wide ownership and complete GC root safety are not.
String indexing/iteration, arbitrary-object map keys, map deletion by arbitrary-object keys,
robust error values, and a
complete `sys`/`re` implementation remain incomplete.

## Import search paths

The compiler searches the project root, `SWPL_PATH`, `SWPL_STDLIB`, executable-relative
installation directories, and the working-directory `stdlib`. A package may use `mod.swpl`
or `__init__.swpl` as its entry point. `check` validates import graphs, exports, and cycles;
`build` flattens supported imports dependency-first before native codegen. Global initializers
execute once before user `main`, dependency-first and in source order. A read before
initialization raises `NameError`; an initialization error is reported and prevents `main` from
running. Aliases refer to the original global slot, so writes through an imported alias are
visible through other imports.

## Expanded integration notes

- Native list slots carry the compiler's uniform 64-bit representation, so homogeneous
  lists of integers, floats, booleans, and interned strings are supported by literal
  construction, indexing, indexed assignment, and local-variable iteration.
- Integer-key and string-key maps carry the same 64-bit value representation and support scalar
  values. String keys are hashed and compared by contents; arbitrary object keys are not yet
  supported by the native map.
- `len` is lowered for strings, lists, and maps. `collections.swpl` exposes generic
  `list_length` and integer-key `map_length` wrappers.
- Native build flattens imported modules dependency-first. Aliased functions are emitted as
  wrappers, aliased classes are lowered under the local name, namespace member references are
  resolved statically, built-in collection type imports are rewritten, and imported global
  aliases share the original global storage.


## Native OS and time additions

`os.swpl` now exposes `getcwd`, `getpid`, `mkdir`, and `rename` over portable runtime
primitives. `time.swpl` exposes nanosecond wall-clock time, monotonic nanosecond time,
and `sleep(seconds)` (use this, not the raw millisecond forms, in user code). Wall-clock
values are suitable for timestamps; elapsed-time measurement must use the monotonic
clock. These are deliberately explicit APIs and are not yet a claim of complete CPython
`os`/`time` module compatibility.


## Expanded filesystem and testing modules

`fs.swpl` now exposes file existence, directory classification, byte size, file
copy, and removal. The native runtime implements `file_size`, `is_dir`, and
`copy_file`; copying uses a fixed-size buffer rather than loading the complete
source file into memory. `os.swpl` additionally exposes `chdir` and removal of
empty directories. `testing.swpl` adds ordinary SWPL assertion helpers.

The corresponding native ABI declarations and Cranelift builtin dispatch are
registered together. Runtime ABI tests cover file creation, exact byte size,
streaming copy, directory lifecycle, rename, and removal. The APIs return
boolean/status values for expected filesystem failures; they do not silently
raise an exception for a missing file.


## Native collection mutation

`collections.swpl` exposes generic `append<T>(List<T>, T)` and `pop<T>(List<T>)`,
integer-keyed
`set<V>(Map<int, V>, int, V)`, and string-keyed
`set_str<V>(Map<str, V>, str, V)` helpers. Generic `contains_key` supports integer and string
keys; typed `contains_str`, `remove_int`, and `remove_str` wrappers are also available.
String-key lookups and updates compare text content, not interned string IDs. Arbitrary
reference-type keys are not yet supported. Popping an empty list raises `IndexError`.

## Python-familiar modules

These SWPL-source modules mirror the corresponding Python modules and are
imported like any other stdlib module (`import time`, `from time import
sleep`). Because SWPL has no generics over arbitrary lists and no keyword
arguments or defaults, several APIs use explicit typed variants or
positional arguments instead of Python's overloaded forms:

- `time.swpl` — Python-shaped `time()`/`monotonic()`/`perf_counter()`/
  `perf_counter_ns()`/`sleep(seconds: float)`/`localtime`/`gmtime`/
  `local_parts`/`gmtime_parts`/`mktime`/`ctime`, plus the nanosecond
  forms, `process_time*`/`thread_time*`, `asctime`, `strftime`, `timegm`. `localtime`/`mktime` use local time; use `gmtime` for
  deterministic UTC.
- `datetime.swpl` — `DateTime` class (year..second, weekday with Monday=0,
  yearday), `now()`/`utcnow()`/`fromtimestamp()`/`utcfromtimestamp()`
  (also `datetime_now`/`datetime_utcnow`/`datetime_from_timestamp`/
  `datetime_utcfromtimestamp`/`make_datetime`), and `timestamp()`/`iso()`/
  `strftime()` methods (`%Y %m %d %H %M %S %y %j %a %A %b %B %p %I %%`).
- `math.swpl` — trig/hyperbolic functions, `exp`, `log`/`log10`/`log2`,
  `pow`, `hypot`, `degrees`/`radians`, `gcd`, `lcm`, `factorial`,
  `pi()`/`e()`/`tau()`, `is_nan`/`is_inf` (Python aliases `isnan`/
  `isinf`/`fabs`).
- `random.swpl` — `seed`, `randint`, `randrange`, `random`, `uniform`,
  `choice_str`/`choice_int`/`choice_float`,
  `shuffle_str`/`shuffle_int`/`shuffle_float`, plus `getrandbits`,
  `randbytes`, `choices_*`, `sample_*`, `gauss`/`normalvariate`,
  `expovariate`, `triangular`, and an isolated `Random(seed)` class
  (SWPL generator stream, not CPython Mersenne Twister values).
- `hashlib.swpl` / `hmac.swpl` / `secrets.swpl` / `fernet.swpl` —
  native C crypto (MD5/SHA-1/SHA-2/SHA-3/BLAKE2b, HMAC, OS secure
  randomness that fails closed, AES-128-CBC + HMAC-SHA256 Fernet with
  TTL and `MultiFernet` rotation), byte-compatible with Python
  `hashlib`/`hmac`/`secrets`/`cryptography`; see
  `examples/v07/crypto_probe.swpl`.
- `tkinter.swpl` — SWPL-native headless widget foundation (`Tk`,
  widgets, variables, `Command` callbacks, pack/grid/place, bindings,
  event queue, text `render()`); the `customtkinter` library layers
  themes/widgets on top of it.
- `base64.swpl` — full CPython `base64` parity, pure SWPL:
  `b64encode`/`b64decode`, `standard_b64encode`/`standard_b64decode`,
  `urlsafe_b64encode`/`urlsafe_b64decode`, `encodebytes`/`decodebytes`,
  `b32encode`/`b32decode`, `b32hexencode`/`b32hexdecode`, `b16encode`/
  `b16decode`, `a85encode`/`a85decode`, `b85encode`/`b85decode`,
  `z85encode`/`z85decode`, each with `*_text` variants and Python's
  option forms (`casefold`, `map01`, `foldspaces`, `wrapcol`, `pad`,
  `adobe`) as explicit `*_opts`/`*_casefold`/`*_map01` functions; the
  legacy unpadded URL-safe text helpers are kept exactly.
- `urllib.swpl` — `quote` (Python default `safe='/'`)/`unquote`,
  `quote_plus`/`unquote_plus`, `urlencode`/`urlencode_map`/
  `urlencode_any_map`, `parse_query` (used by `requests`), plus
  `urlparse`/`urlsplit` → `ParseResult`, `urljoin`, and
  `parse_qs`/`parse_qsl`.
- `statistics.swpl` — Python-shaped `mean`/`median`/`variance`/
  `pvariance`/`stdev`/`pstdev` over `List<float>`, plus typed variants
  `mean_int`/`mean_float`, `median_*`, `variance_*`/`pvariance_*`,
  `stdev_*`/`pstdev_*`, `minimum_*`/`maximum_*` (prefixed to avoid
  colliding with `math.min_int`/`max_int` in the flat module namespace).
  Note: a `List<int>` is not element-wise converted; use the `*_int`
  variants for integer lists.
- `string.swpl` — `ascii_lowercase`/`ascii_uppercase`/`ascii_letters`/
  `digits`/`hexdigits`/`octdigits`/`whitespace`/`punctuation`/`printable`
  globals plus `capwords`, `upper`, `lower`.
- `os.swpl` additions — sorted `listdir` and `separator`. There is
  deliberately no `os.replace`: `rename` already overwrites the
  destination atomically on POSIX, and the flat-namespace name `replace`
  belongs to `strings.replace`.
- `os.swpl` Python names — `getenv`/`putenv`/`unsetenv` (aliases of
  `get_env`/`set_env`/`unset_env`), `system(cmd)`, `popen(cmd)` +
  `popen_exit()`, `env_exists`, `get_env_or`. `sys.swpl` adds `exit`
  (alias of `exit_with`).
- `subprocess.swpl` — `run(cmd)`, `run_capture(cmd)` →
  `CompletedProcess{command, stdout, stderr, exit_code}`,
  `run_checked`, `check_output` (raises on failure), `capture_text`,
  plus Python names `run_process`, `call`, `check_call`, `getoutput`,
  `shell_join`, `PIPE`/`DEVNULL`/`STDOUT`, and
  `CompletedProcess.returncode()`/`args`.
- `json.swpl` — `loads`/`dumps`/`dumps_indent`, path forms
  `load(path)`/`dump(value, path)`, `validate`, and `get_*_or` safe
  accessors. `pathlib.swpl` — `Path` with the Python pure-path surface
  (`parts`/`anchor`/`suffixes`/`with_name`/`with_suffix`/`with_stem`/
  `is_relative_to`/`relative_to`/`match`/`absolute`/`resolve`/`glob`/
  `rglob`/`iterdir`/`mkdir`/`unlink`/...) and `cwd()`/`home()`.
- `time.swpl` additions — `process_time`/`thread_time` (+ `_ns`, aliased
  to the monotonic clock), `asctime`, `strftime(fmt, parts)`, `timegm`,
  `strptime_iso`.
- `collections.swpl` additions — `Counter` and `IntDeque`/`StrDeque`
  classes alongside the typed free-function helpers.
- Full exact-pass coverage probe: `examples/v07/stdlib_exact_probe.swpl`.
- `asyncio.swpl` — cooperative scheduler: `Task` (`step()`, `done`,
  `error`), `SleepTask(ms)`, `Future`, `run_all(tasks)`, `wait(task)`.
  Native `async fn`/`await` coroutines (language level) are the primary
  async syntax; see `docs/MIGRATING_FROM_PYTHON.md` §15.
- `quantum.swpl` — `QuantumState(n)` statevector simulator:
  H/X/Y/Z/S/T, Rx/Ry/Rz, CX/CZ/swap, `measure`/`sample`,
  `probabilities`, `statevector` (~20 qubit practical ceiling).
- `requests/` form API — `post_form(url, data: Map<str, any>, headers:
  Map<str, str>, timeout_ms, ca_file)`, `post_data`, `request_form`,
  `request_h`, `*_str` variants, and `Session` counterparts;
  `Response.json()` and `Response.raise_for_status()` (raising
  `RuntimeError` on HTTP >= 400; there is no `RequestException` type).

Native builtins backing these modules are registered in `stdlib.rs`
(catalogue), `semantic.rs` (result types), `typed_hir.rs` (inference),
`codegen.rs` (direct lowering), and the C runtime — new builtins must be
added at all of those sites. `input_prompt(prompt)` also lives at the
native layer next to `input()`.
- `zipfile.swpl` provides ZIP archive reading/writing (STORE entries,
  pure-SWPL CRC-32) modeled on Python's `zipfile`: `ZipFile(path, "w"/"r")`
  with `writestr`/`write`/`read`/`read_text`/`namelist`/`close`, plus
  `crc32(data)`. It is the container primitive under `.xlsx` support
  (see `libraries/swplxl`); DEFLATE compression is a known gap.
- `sqlite3.swpl` provides SQLite3 database access modeled on
  Python's stdlib `sqlite3`, built on the generic core FFI
  (`extern fn ... link "sqlite3"`): `connect(path)` returning a
  `Connection` with `execute`/`query` (bound `?` parameters),
  `executescript`, `close`, and context-manager support. Errors
  report via `last_error_msg()` plus sentinel returns — the
  documented SWPL divergence from Python exceptions (see the module
  header). Requires libsqlite3 at link time.

## Batch-6 parity modules (CPython 3.14, exact Python names)

These modules use the exact Python public names, callable both qualified
(`import mod` + `mod.name(...)`) and flat (`from mod import name`), and are
pinned by `examples/v07/stdlib_batch6_probe.swpl` plus the REQUIRED map in
`scripts/check_stdlib_parity.py` (122 stdlib modules, `--strict` gate in
`scripts/check-all.sh`). Each header documents its divergences honestly:

- `traceback.swpl` — `format_exception_only` byte-exact vs CPython;
  `format_exception` prepends CPython's
  `Traceback (most recent call last):` header. SWPL exceptions are
  message-based (no frame/traceback objects), so `format_tb`/
  `extract_tb`/`StackSummary` have no counterpart and are not faked.
- `mmap.swpl` — in-memory `List<int>` buffer with CPython read/seek/write
  semantics; constructor is `mmap_file(path)` (plus `mmap(data)`);
  `ACCESS_*`/`PROT_*`/`SEEK_*` constants; reads after `close()` return empty.
- `fileinput.swpl` — `FileInput`/`input(files)` with CPython counters and
  `nextfile()`; files are read eagerly (same observable line sequence);
  `inplace=True` raises `ValueError`; `-` reads stdin via `input_prompt("")`
  until an empty line.
- `optparse.swpl` — `OptionParser` returning `Map<str, str>`;
  `--name value`, `--name=value`, `-x value`, `-xValue`, and flags;
  `-h`/`--help` and unknown options raise `ValueError` with help text.
- `cmd.swpl` — `Cmd` with a name registry (`register_command`), `parseline`,
  `onecmd`, and scripted `cmdloop(lines)` returning the transcript; empty
  lines repeat the last line; `EOF`/`exit`/`quit` stop the loop.
- `socket.swpl` — `socket` class over the `net` runtime intrinsics;
  IPv4 (`AF_INET`) stream/datagram only; `setsockopt` accepts only
  `(SOL_SOCKET, SO_REUSEADDR)` as a documented no-op; `getsockname()`
  returns the local port; `gethostname()` from `$HOSTNAME`.
