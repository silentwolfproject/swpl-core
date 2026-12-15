<p align="center">
  <img src="assets/banner.png" alt="SWPL — Silent Wolf Project Language" width="100%">
</p>

<h1 align="center">SWPL</h1>

<p align="center"><strong>Silent Wolf Project Language</strong></p>

<p align="center">
  <strong>A typed, Python-familiar programming language that compiles to native executables.</strong>
</p>

<p align="center">
  <a href="https://github.com/silentwolfproject/swpl-core/actions/workflows/ci.yml"><img src="https://github.com/silentwolfproject/swpl-core/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/silentwolfproject/swpl-core/releases"><img src="https://img.shields.io/github/v/release/silentwolfproject/swpl-core" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green.svg" alt="License: MIT"></a>
</p>

<p align="center">
  <strong>Version 0.2.8</strong> ·
  <a href="LICENSE">MIT License</a> — free for anyone to use, including commercially ·
  <a href="https://github.com/silentwolfproject/swpl-core">github.com/silentwolfproject/swpl-core</a>
</p>

---

SWPL programs are compiled ahead of time to standalone binaries — they do not
require Python or CPython at runtime. The compiler is bootstrapped in Rust
with a Cranelift native backend and a C runtime, is statically checked, and
aims to make Python-shaped code fast and deployable as a single executable.

**Contents:** [Why SWPL](#why-swpl) · [Installation](#installation) ·
[Language overview](#language-overview) · [Standard library](#standard-library) ·
[Third-party packages](#third-party-packages-separate-repositories) ·
[Performance](#performance) · [Project layout](#project-layout) ·
[Verification](#verification) · [Versioning and roadmap](#versioning-and-roadmap) ·
[Contributing and security](#contributing-and-security) · [License](#license)

```swpl
from re import findall

fn main() {
    var numbers: list<str> = findall("\\d+", "a1 b22 c333");
    print(numbers);          // ['1', '22', '333']
    print(sum_ints(numbers)); // helper below
}

fn sum_ints(values: list<str>) -> int {
    var total: int = 0;
    for value in values {
        total += str_to_int(value);
    }
    return total;
}
```

## Why SWPL

Python is unmatched for development speed, but every deployment carries an
interpreter, version matrices, and per-machine environments. SWPL keeps the
part developers love — familiar syntax, a practical standard library, and a
package ecosystem — and removes the interpreter:

| Pain point | SWPL answer |
|---|---|
| "Works on my machine" environment drift | Programs compile to one native executable per target; stdlib ships with the toolchain, not with a separate install. |
| Interpreter overhead on hot loops | Typed HIR + Cranelift codegen; numeric kernels run several times faster than CPython (see [Performance](#performance)). |
| Reshipping a Python install with every app | A built SWPL program is a standalone binary (plus the C runtime linked into it). |
| Rewriting proven Python logic in a stricter language | Python-familiar syntax, imports, exceptions, and stdlib names; many Python APIs are mirrored deliberately. |
| Long-lived data-processing scripts | Typed collections, native `async`, and C-backed crypto/HTTP/JSON paths keep bulk work in compiled code. |

### Typical use cases

- **Automation and internal tools** — command-line utilities and batch jobs
  shipped as a single binary to Windows, macOS, Linux, or Android (Termux).
- **Data processing and ETL** — parsing, transforming, and validating large
  text/JSON/CSV workloads at native speed.
- **API clients and integrations** — HTTP, WebSocket, and JSON-heavy
  services without an interpreter in the deployment unit.
- **Simulations and numeric workloads** — loops, recursion, sorting, and
  matrix-style kernels that benefit directly from compiled code.
- **Python ports** — existing Python logic ported incrementally, keeping the
  structure while gaining a native executable. See
  [docs/MIGRATING_FROM_PYTHON.md](docs/MIGRATING_FROM_PYTHON.md).

SWPL is pre-1.0 software: the language and stdlib are functional and tested,
but APIs may still change between 0.x releases. See the
[roadmap](#versioning-and-roadmap).

## Installation

### Prebuilt releases

Download the artifact for your platform from
[GitHub Releases](https://github.com/silentwolfproject/swpl-core/releases):

| Platform | Installer / archive |
|---|---|
| Windows (x86_64) | `swpl-<version>-windows-x86_64-setup.exe` (Inno Setup installer; adds `bin` to PATH), or the portable `.zip` |
| Windows (ARM64) | portable `.zip` (or the one-line `install.ps1` below) |
| Linux (x86_64) | `.deb` package, or the `.tar.gz` archive |
| Linux (ARM64) | ARM64 `.deb` package, or the `.tar.gz` archive |
| macOS (Apple Silicon) | `.dmg` disk image, or the `.tar.gz` archive |
| macOS (Intel) | `.dmg` disk image, or the `.tar.gz` archive |
| Android (aarch64, Termux) | `.tar.gz` archive — see [packaging/android/TERMUX_INSTALL.md](packaging/android/TERMUX_INSTALL.md) |

Every archive contains `bin/swpl` and `share/swpl/stdlib/`.

Validation levels differ per platform and are stated honestly rather
than implied: Linux x86_64 and macOS (Apple Silicon) run native SWPL
program smoke tests plus the strict C runtime ABI test in hosted CI;
Windows builds and tests the compiler in CI (MinGW) with release
installers; Android/Termux cross-builds in CI and was verified by
running and building programs on a physical Termux device. The Linux
ARM64, macOS Intel, and Windows ARM64 artifacts are built by release
CI (cross-build / native ARM runner) and every installer verifies the
SHA256 checksum and runs `swpl version` on the installed binary
before reporting success, but they do not yet run the full native
smoke suite. The full per-target matrix is in
[docs/ROADMAP.md](docs/ROADMAP.md#platform-support-policy).

One-line install (Linux, macOS, Termux/Android):

```sh
curl -fsSL https://raw.githubusercontent.com/silentwolfproject/swpl-core/v0.2.8/install.sh | bash
```

The installer puts `swpl` on your PATH permanently, like Python: on
Termux/Android it installs into `$PREFIX` (whose `bin/` is already on
PATH); on Linux/macOS it installs into `~/.local` and adds `~/.local/bin`
to your shell startup files (`~/.bashrc`/`~/.profile`,
`~/.zshrc`/`~/.zprofile`, or the fish config). Set `SWPL_NO_MODIFY_RC=1`
to skip the startup-file edit, or `SWPL_PREFIX` to choose another prefix.

Windows (PowerShell, x86_64 and ARM64): one line from any terminal —
the installer downloads the verified prebuilt zip for your
architecture and adds `bin` to your persistent user PATH, so `swpl`
is a plain command in new terminals with nothing to export by hand:

```powershell
irm https://raw.githubusercontent.com/silentwolfproject/swpl-core/v0.2.8/install.ps1 | iex
```

Equivalent from a checkout:

```powershell
.\install.ps1
```

Manual install from an archive:

```sh
tar -xzf swpl-<version>-linux-x86_64.tar.gz
mkdir -p ~/.local
cp -r bin share ~/.local/
~/.local/bin/swpl version
```

The one-line installer above is the recommended path because it also
persists `~/.local/bin` on your PATH via your shell startup files, so
`swpl` works as a plain command in every new terminal (like `python3`)
with nothing left for you to export by hand. If you install from an
archive manually, invoke `~/.local/bin/swpl` by that full path until
`~/.local/bin` is on your PATH through your shell startup file.

### Build from source

Requirements: Rust stable (Cargo) and a host C compiler (`cc`/Clang on
Linux/macOS; MinGW-w64 GCC on Windows — `swpl build` invokes `$CC`, default
`cc`). Optional native feature probes (`pkg-config` + OpenSSL / libcurl /
Tcl-Tk development files) enable TLS, HTTP/2–3, and the native tkinter
backend when present; absence degrades gracefully with a warning.

```sh
git clone https://github.com/silentwolfproject/swpl-core.git
cd swpl-core
cargo build --release --workspace
cargo run -- build examples/native_smoke.swpl --release
```

Compiled programs use `-O1` by default and `-O3` with `--release`, so runtime
speed is native-code speed, not interpreter speed. The C runtime is
compiled once into a content-addressed per-user object cache
(`$SWPL_CACHE_DIR`, or the platform cache dir under a `swpl/`
subdirectory) and reused across builds — the cache compile overlaps
Cranelift codegen on a background thread, so repeat builds typically
take well under a second for small programs. Set `SWPL_NO_CACHE=1` to
opt out; any cache failure transparently falls back to compiling the
runtime at link time.

### Module resolution and install layout

The compiler searches (in order) next to the source file, in `SWPL_PATH`, in
the active venv's and install prefix's `site-packages` (including `*.pth`
entries), in `SWPL_STDLIB`, in `<exe-dir>/../share/swpl/stdlib` and
`<exe-dir>/../stdlib` (the installed layout), and in `./stdlib` relative to
the working directory.

```text
PREFIX (~/.local default, /usr/local, or a venv)
├── bin/swpl
├── share/swpl/
│   ├── stdlib/            <- shipped with SWPL, never touched by the pm
│   └── site-packages/     <- `swpl install` outside a venv
└── lib/swpl/site-packages/  <- venv installs (highest resolver priority)
```

### Package manager and virtual environments

```sh
swpl venv .venv                      # copy exe + activate scripts; stdlib via swplvenv.cfg home=
. .venv/bin/activate                 # or just call .venv/bin/swpl directly (no activation needed)
swpl install .                       # install into the venv (prefix ~/.local outside a venv)
swpl install -e ../mylib             # editable: writes a .pth pointing at the source tree
swpl install git+https://example.com/lib.git@v1.0#subdir=pkg
swpl install --dry-run git+https://example.com/lib.git@v1.0   # validate + plan, write nothing
swpl install -r requirements.txt
swpl list                            # installed packages (also: swpl pip list)
swpl uninstall mylib
swpl init myapp                      # starter swpl.toml (+ main.swpl) for a new project
```

A package is a directory with a `swpl.toml` manifest (`[package] name`,
SemVer `version`, optional `description`/`license`/`packages`/
`dependencies`) next to top-level `*.swpl` modules and/or package
directories containing `__init__.swpl`/`mod.swpl`. The format is strict
and identical for local, editable, `git+`, and requirements-file
installs: a directory or git repository **without** a valid manifest
is rejected (no manifest, no install), unknown `[package]` keys are
errors, declared `packages` must exist, symlinks are refused, and
`git+` URLs reject option injection, `ext::` transports, and embedded
credentials. Use `--dry-run` to audit an install before it writes
anything. `swpl pip …` is an alias for this same SWPL package manager —
it installs SWPL packages, never Python/PyPI packages. The full format
(like Python's `pyproject.toml` rules) is documented in
[docs/LIBRARIES.md](docs/LIBRARIES.md); see
`scripts/test-package-manager.sh` for an end-to-end exercise including
the rejection cases.

## Language overview

- Functions, classes with inheritance, `__init__`, `self`, `super`, virtual
  method dispatch, field initializers, generics, list/map/range collections,
  exceptions (`try`/`except`/`finally`/`raise`), and Unicode-aware string
  indexing/iteration.
- Native async: `async fn name(...) -> T { ... }` returns a `Coroutine<T>`
  handle when called (the body does not run yet); `await coro` drives it to
  completion and yields `T`. Async functions can await other async functions,
  `sleep()` suspends instead of blocking, and exceptions raised inside a
  coroutine are re-raised at the await site. Example:
  `examples/async_coroutines.swpl`.
- Python-style imports, all verified end-to-end:
  `import pkg`, `import pkg.sub`, `import pkg.sub as s`,
  `from pkg import name`, `from pkg.sub import name as alias`,
  relative imports (`from . import sub`), packages via `__init__.swpl`
  re-export, and `import *`.
- CPython-faithful parsing for `int()`/`float()` (bases 0 and 2–36,
  `0x`/`0o`/`0b` prefixes, underscore rules, overflow and `ValueError`
  wording), `"{}".format(...)`, and %-formatting.

Documented dialect differences from Python (deliberate):

- No binary `in` operator — use `.contains()` on strings/collections.
- No `var (a, b) = ...`; declare variables, then unpack.
- Digits in `int()`/`float()` parsing are ASCII-only.

## Standard library

Shipped in `stdlib/` — **122 modules**, one `.swpl` file per
module in the `stdlib/` directory: `abc`, `antigravity`, `argparse`, `array`, `asyncio`, `atexit`, `base64`, `binascii`, `bisect`, `calendar`, `cmath`, `cmd`, `codecs`, `codeop`, `collections`, `colorsys`, `configparser`, `contextlib`, `contextvars`, `copy`, `copyreg`, `csv`, `datetime`, `dbm`, `decimal`, `difflib`, `enum`, `errno`, `fcntl`, `fernet`, `filecmp`, `fileinput`, `fnmatch`, `fractions`, `fs`, `functools`, `gc`, `genericpath`, `getopt`, `getpass`, `gettext`, `glob`, `graphlib`, `grp`, `gzip`, `hashlib`, `heapq`, `hmac`, `html`, `http`, `io`, `ipaddress`, `itertools`, `json`, `keyword`, `linecache`, `locale`, `logging`, `math`, `mimetypes`, `mmap`, `net`, `netrc`, `ntpath`, `nturl2path`, `numbers`, `opcode`, `operator`, `optparse`, `os`, `pathlib`, `platform`, `posixpath`, `pprint`, `pwd`, `quantum`, `queue`, `quopri`, `random`, `re`, `reprlib`, `resource`, `sched`, `secrets`, `shlex`, `shutil`, `signal`, `socket`, `sqlite3`, `sre_constants`, `stat`, `statistics`, `string`, `strings`, `struct`, `subprocess`, `sys`, `syslog`, `tempfile`, `termios`, `testing`, `textwrap`, `this`, `time`, `timeit`, `tkinter`, `token`, `tomllib`, `traceback`, `tty`, `types`, `unicodedata`, `unittest`, `urllib`, `uuid`, `warnings`, `wave`, `webbrowser`, `websocket`, `zipfile`, `zlib`, `zoneinfo`.

Highlights:

- **`re`** — POSIX ERE wrappers over native `re_*` builtins: `search`,
  `match`, `fullmatch`, `find`, `findall`, `groups`, `sub`, `split`,
  `escape`, plus `compile()` returning a `Pattern`. (No lookahead/lookbehind:
  POSIX ERE has none.)
- **`json`** — `loads`/`dumps`/`dumps_indent` over the native
  recursive-descent parser, path forms `load(path)`/`dump(value, path)`,
  `validate`/`is_valid`, `has_key`/`object_keys`, plus typed accessors
  (`get_str`, `get_int`, `get_list`, ...) and fallback forms.
- **`pathlib`** — `Path` with `name/parent/suffix/stem/join/with_name/
  with_suffix/is_absolute/relative_to/match/glob/rglob/read_text/
  write_text/read_bytes/...` and `Path.cwd()`/`Path.home()` (`resolve()` is
  lexical, no symlink following).
- **`os` / `sys`** — environment, cwd, pid, mkdir/chdir/rmdir/rename,
  `path_join`, `basename`, `dirname`, sorted `listdir`, `system(cmd)`,
  `popen(cmd)`; `argc`, `argv`, `platform`, `version`, `exit(code)`.
- **`time` / `datetime`** — clocks, `sleep`, `localtime`/`gmtime`, `mktime`,
  `strftime`/`strptime_iso`, and a `DateTime` class
  (`now`/`utcnow`/`fromtimestamp`, `timestamp()`, `iso()`, `strftime()`).
- **`math`** — trig/hyperbolics, `exp`/`log`, `pow`, `hypot`, `gcd`, `lcm`,
  `factorial`, constants, `is_nan`/`is_inf`.
- **`random`** — seeded `randint`/`randrange`/`uniform`, choices/samples,
  distributions (`gauss`, `expovariate`, `triangular`), and an isolated
  `Random(seed)` class. Seeded streams use SWPL's native generator, not
  CPython's Mersenne Twister values.
- **`collections`** — typed `append`/`pop`/`insert`/`extend` helpers, map
  `get`/`setdefault`/`pop`, plus `Counter` and `IntDeque`/`StrDeque`.
- **`hashlib` / `hmac` / `secrets` / `fernet`** — native C cryptography:
  MD5/SHA-1/SHA-2/SHA-3/BLAKE2b one-shots and incremental `Hash`,
  `pbkdf2_hmac`, HMAC, OS-seeded secrets, and Fernet-compatible encryption
  (AES-128-CBC + HMAC-SHA256, byte-compatible with Python `cryptography`).
  Secure randomness fails closed.
- **`tkinter`** (stdlib) — SWPL-native headless widget toolkit (`Tk`,
  `Frame`, `Label`, `Button`, `Entry`, `Text`, variables, `Command`
  callbacks, pack/grid recording, `mainloop()`, text `render()`) — no
  X11/Tk linkage required.
- **`base64`**, **`urllib`** (`urlparse`/`urljoin`/`parse_qs`/...),
  **`statistics`**, **`subprocess`** (Python-shaped `run`/`CompletedProcess`),
  **`websocket`** (RFC 6455 client and server, `ws://` and `wss://`),
  **`asyncio`** (native coroutines plus a cooperative `Task` scheduler),
  **`quantum`** (statevector simulator, up to ~20 qubits), **`string`**
  (Python constants), and core builtins (`input()`/`input_prompt()`,
  number/byte conversions).

Method-level parity is extensive: Python-style `str` methods
(case/strip/split/find families, tuple `startswith`/`endswith`,
`removeprefix`/`removesuffix`, `replace(count=)`) and `list` methods
(`copy`, `extend`, `pop`, `insert`, `remove`, `index`, `count`, `clear`,
`reverse`, `sort(reverse=)`).

## Third-party packages (separate repositories)

SWPL packages written for the ecosystem live **outside** this
repository, each in its own repository with its own documentation,
versioning and readiness. They are not vendored into `swpl-core`, not
covered by this repository's releases, and not documented here — this
repository documents only the language, the standard library, and the
generic package mechanism. Install a package with the SWPL package
manager (`swpl install -e <checkout>` for a local editable checkout, or
`swpl install git+<url>@<ref>`), or add its checkout to `SWPL_PATH`;
see [docs/LIBRARIES.md](docs/LIBRARIES.md) for the package format
(`swpl.toml`) and install rules every package follows.

Note: modules share one flat namespace — if two imported modules export
the same flat name, import only one of them in a program.

## Performance

Latest run (`python3 scripts/bench/run_bench.py 3`, best of 3, CPython 3.14,
checksums verified equal; full table in
[scripts/bench/BENCHMARK_RESULTS.md](scripts/bench/BENCHMARK_RESULTS.md)):

| Case | CPython (s) | SWPL (s) | Python / SWPL |
|---|---|---|---|
| mandelbrot | 4.939 | 0.155 | 31.86x |
| loop_sum | 5.679 | 0.393 | 14.43x |
| fib_recursive | 0.231 | 0.027 | 8.66x |
| sort_lcg | 1.658 | 0.259 | 6.39x |
| sieve | 1.102 | 0.187 | 5.88x |
| matrix_mul | 1.204 | 0.368 | 3.28x |
| string_join | 0.037 | 0.018 | 2.04x |
| regex_scan | 0.163 | 0.083 | 1.96x |
| json_big | 0.093 | 0.047 | 1.95x |
| map_ops | 0.662 | 0.361 | 1.83x |
| file_io | 0.172 | 0.136 | 1.27x |

Every benchmark case is ahead of CPython on the reference machine; rerun
locally for hardware-specific numbers. These are best-of-3
microbenchmarks of compute-bound kernels with verified-equal output
checksums — they show where compiled code removes interpreter overhead
(the 31.86x Mandelbrot figure is a pure numeric loop), not a blanket
"SWPL is N× faster than Python" claim. Full methodology, per-case
checksums, and caveats are in
[scripts/bench/BENCHMARK_RESULTS.md](scripts/bench/BENCHMARK_RESULTS.md).

## Project layout

```text
crates/swpl/          compiler (Rust frontend + Cranelift backend), runtime (C)
stdlib/               shipped standard library (.swpl modules)
examples/             core examples that need only the stdlib
tests/                native runtime ABI tests
scripts/              smoke, check-all, benchmarks, installer helpers
packaging/            platform packaging (Linux .deb, macOS .dmg,
                      Windows Inno Setup, Android/Termux)
docs/                 architecture, language spec, migration guides, roadmap
.github/workflows/    CI and multi-platform release builds
```

## Verification

```sh
cargo test --workspace
bash scripts/smoke.sh        # build + workspace tests + core/stdlib examples
bash scripts/check-all.sh    # full diagnostic bundle (logs/)
```

See [CHANGELOG.md](CHANGELOG.md) for release notes and
[docs/ROADMAP.md](docs/ROADMAP.md) for what remains open.

## Versioning and roadmap

SWPL uses [Semantic Versioning](https://semver.org). Until 1.0, the 0.x
series means the public API (language surface and stdlib) is functional but
may still change between minor releases; patch releases are for fixes and
compatible additions. The 1.0 milestone is reserved for a stabilized language
and stdlib contract.

Feature status in the current release (see
[docs/ROADMAP.md](docs/ROADMAP.md) for what remains open):

| Area | Status |
|---|---|
| Native compiler (Cranelift, direct Typed-HIR lowering) | Shipped |
| `swpl check` / `run` / `build` | Shipped |
| Classes, inheritance, virtual dispatch | Shipped |
| Generics | Shipped via specialization; unsupported forms hard-error instead of falling back |
| `async fn` / `await` coroutines | Shipped |
| Standard library (`stdlib/`) | Shipped subset, growing |
| Companion libraries | Separate GitHub repositories (see [Third-party packages](#third-party-packages-separate-repositories)) |
| Package manager | Shipped with the strict `swpl.toml` format; dependency resolution/lockfile planned |
| Cross-language interop | Shipped: FFI (`extern fn ... link`), shell-free subprocesses (e.g. calling CPython and exchanging JSON), sockets/HTTP — see [docs/INTEROP.md](docs/INTEROP.md) |
| Platforms | Validation level varies per target — see the matrix in [docs/ROADMAP.md](docs/ROADMAP.md#platform-support-policy) |

Planned direction:

- stabilize the language/stdlib surface towards 1.0 (tracked in
  [docs/ROADMAP.md](docs/ROADMAP.md));
- complete generic monomorphization and `any`/GC rooting hardening;
- continued Python-parity coverage;
- continue verified multi-platform release builds (Windows, Linux, macOS,
  Android) on every tagged release via GitHub Actions;
- grow the companion-library ecosystem in its separate repositories.

## Contributing and security

Contributions are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) for setup,
testing, and style expectations, and [SECURITY.md](SECURITY.md) for how to
report vulnerabilities privately. Please do not open public issues for
security vulnerabilities.

## License

MIT — see [LICENSE](LICENSE). SWPL is free for anyone to use, modify, and
redistribute, including commercially. See [LICENSING.md](LICENSING.md) for a
plain-language summary, including how companion libraries are licensed
separately.

---

Copyright (c) 2026 silentwolfproject. SWPL is not affiliated with the Python
Software Foundation; Python and CPython are trademarks of their respective
owners. Compatibility described above refers to behavioral parity, not to
running CPython itself.
