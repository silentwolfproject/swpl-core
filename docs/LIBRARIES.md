# SWPL libraries and packages

SWPL has three kinds of libraries. Keeping the kinds separate is what
makes the ecosystem predictable:

| Kind | Where it lives | How you get it |
| --- | --- | --- |
| **Standard library** | `stdlib/` inside the SWPL installation itself | Built in. `import` it directly; the package manager never touches it. |
| **Companion libraries** | One separate GitHub repository per library (for example `requests`, `rich`, `bs4`) | `swpl install git+https://github.com/<owner>/<library>@<version>`, or clone the repo and `swpl install -e <path>`. Each companion library is its own repository with its own releases; it is *not* part of the `swpl-core` repository. |
| **Your own / third-party packages** | Any directory with a valid `swpl.toml`, or any `git+` repository that has one | `swpl install <path>`, `swpl install git+<url>[@<ref>][#subdir=<path>]`, `swpl install -r requirements.txt` |

Every installable package — local or from git — goes through the
**same validation** before anything is written. If a package does not
follow the format below, the install is rejected with a specific error;
there is no "just copy the folder" back door. (The single exception is
installing one loose `.swpl` *file*, documented at the end.)

## The package format: `swpl.toml`

A package is a directory whose root contains a `swpl.toml` manifest.
This is the SWPL equivalent of Python's `pyproject.toml`:

```toml
[package]
name = "mylib"            # required, see rules below
version = "0.1.0"         # required, SemVer x.y.z
description = "What mylib does"   # optional, non-empty when present
license = "MIT"           # optional, non-empty when present
packages = ["mylib"]      # optional: importable top-level modules/packages
dependencies = ["requests"]       # optional: plain package names (see note)
```

Generate a starter manifest with:

```sh
swpl init myproj          # writes myproj/swpl.toml (+ main.swpl) and prints it
```

### Validation rules (all enforced at install time)

- `name` is required and must be a plain package name: it starts with a
  letter or `_`, then contains only letters, digits, `_`, or `-`
  (at most 64 characters). No path separators, dots, or leading digits.
- `version` is required and must be SemVer: `x.y.z` with optional
  `-prerelease` and `+build` suffixes (for example `1.2.3-beta.1`).
  `1.0`, `v1.0.0`, and `01.0.0` are rejected.
- `description` and `license`, when present, must be non-empty strings.
- `packages` entries must be plain module identifiers (letters, digits,
  `_`; not starting with a digit). Every declared package must actually
  exist in the tree as `<name>.swpl` or `<name>/` — a typo in the
  manifest fails the install instead of silently installing half a
  library. When `packages` is omitted, the top level is discovered:
  every `*.swpl` file and every directory containing `__init__.swpl`
  or `mod.swpl` becomes importable.
- `dependencies` entries must be plain package names.
  **Current honesty note:** dependencies are parsed, validated, and
  reported, but they are *not* resolved or fetched automatically yet.
  Install them separately (`swpl install requests`, …). A lockfile and
  real resolution are future work; until then the installer says so.
- Unknown keys inside `[package]` are a hard error — `versoin = "2"`
  will not silently pass. Unknown keys/tables *outside* `[package]`
  produce a warning and are ignored. Duplicate keys are an error.
- The tree must contain regular files and directories only. Symbolic
  links anywhere inside an installed package are rejected, so a cloned
  repository cannot smuggle content from outside the package into
  site-packages. `.git/`, `build/`, and `__pycache__/` are never copied.

### Layout example

```text
mylib/
├── swpl.toml
├── mylib/
│   └── __init__.swpl
└── extra.swpl
```

```sh
swpl install ./mylib               # copy into the active prefix/venv
swpl install -e ./mylib            # editable: a .pth points at the source tree
swpl install --dry-run ./mylib     # validate + print the plan, write nothing
swpl list                          # show installed packages
swpl uninstall mylib               # remove by package (or module) name
```

## Installing from git: `git+` specs

```sh
swpl install git+https://github.com/owner/mylib@v0.1.0
swpl install git+https://github.com/owner/repo.git@main#subdir=packages/mylib
swpl install git+file:///path/to/local/repo@v1
swpl install git+git@github.com:owner/mylib.git@v1.0.0
swpl install -e git+https://github.com/owner/mylib   # persistent editable checkout
```

Format: `git+<url>[@<ref>][#subdir=<relative/path>]`.

Safety properties, all enforced before install:

- The clone runs `git` directly with an argument vector (never a shell
  string), and `--` precedes the URL, so the URL can never be parsed as
  a git option. URLs starting with `-`, containing `--upload-pack` /
  `--config`, whitespace, or control characters are rejected outright.
- Only `https://`, `http://`, `git://`, `ssh://`, `file://`, and
  scp-like `git@host:path` URLs are accepted. The `ext::` transport
  (which executes arbitrary commands) and every other scheme are
  rejected.
- Embedded credentials are rejected: `https://user:password@host/…`
  and any http(s) userinfo. Use a git credential helper or SSH instead,
  so secrets never appear in process lists or error messages.
- `@<ref>` (branch, tag, or SHA) is validated — no leading `-`, no
  `..`, no whitespace or refspec metacharacters — and checked out
  *fatally*: if the ref does not exist the install fails. SWPL never
  silently installs HEAD when you asked for `v0.1.0`.
- `#subdir=` must be a relative path inside the repository (`#subdir=.`
  means the repository root). Absolute paths and `..` traversal are
  rejected. Any other `#fragment` is rejected.
- After cloning (into a temp directory, or a persistent source
  directory for editable installs), the clone root — or the `#subdir`
  directory — must contain a valid `swpl.toml`. **No manifest, no
  install**, with an error that shows exactly what was missing.

Copy-mode `git+` installs are validated from the clone and then the
clone is deleted. Editable `git+` installs (like pip) keep a persistent
checkout under `~/.local/share/swpl/src/<repo>-<hash of url+ref>`
(override with `SWPL_SRC_DIR`); reinstalling refreshes it with
`git fetch` + checkout. Uninstalling an editable git package removes
the `.pth` and marker but leaves the checkout in place for you to
delete or reuse.

### Dry runs

`--dry-run` performs the full validation (including cloning a `git+`
spec and checking its manifest) and prints exactly what *would* be
installed, without creating site-packages or writing any file:

```sh
swpl install --dry-run git+https://github.com/owner/mylib@v0.1.0
```

## Requirements files

```sh
swpl install -r requirements.txt    # one spec per line; "-e <spec>" = editable
```

Lines starting with `-e ` are editable installs. A ` #` starts a
comment; a bare `#` is preserved so `git+…#subdir=…` lines work.

## Where things land

- Prefix installs (default `~/.local`, or `--prefix <dir>`):
  `<prefix>/share/swpl/site-packages/`
- Virtualenv installs (`swpl venv <dir>`, or `--venv <dir>`):
  `<venv>/lib/swpl/site-packages/` (`Lib` on Windows)
- Each installed top-level module/package gets a `<name>.swplpkg`
  marker recording package name, version, source, editable/copy mode,
  and the installed files. `swpl list` reads these markers;
  `swpl uninstall <name>` removes exactly the recorded files (paths
  recorded in a marker that would escape site-packages are refused).

`swpl pip install`, `swpl pip uninstall`, and `swpl pip list` are
aliases for these same SWPL commands — SWPL's own package manager, for
SWPL packages. There is no PyPI access and no Python package is ever
installed through them. `swpl -m pip …` mirrors the same alias.

## The one exception: a single loose `.swpl` file

```sh
swpl install ./helper.swpl
```

installs that one module without requiring a manifest (version is
recorded as `0.1.0`, or taken from a sibling `swpl.toml` when one is
present and valid). This is a convenience for ad-hoc modules. Anything
meant to be *distributed* — a library other people will install — must
use a directory with `swpl.toml` as described above; `git+` installs
always require one.

## Publishing checklist (package authors)

1. Root has `swpl.toml` with valid `name` and SemVer `version`.
2. `packages = [...]` matches the importable modules you ship, or omit
   it and keep the top level clean (only `.swpl` files and packages
   with `__init__.swpl`/`mod.swpl` are installed).
3. No symlinks in the tree; no build output you would not ship.
4. Tag the release: `git tag v0.1.0` — consumers install with
   `git+<url>@v0.1.0`.
5. Verify locally before publishing:
   `swpl install --dry-run git+<url>@<tag>`, then a real install into a
   throwaway venv (`swpl venv /tmp/v && /tmp/v/bin/swpl install …`).
6. Ship a `LICENSE` file (MIT for SWPL's own companion libraries)
   and set `license = "MIT"` in `swpl.toml` to match.

## Companion library repositories (`swpl-*`)

Each SWPL companion library is its own git repository named
`swpl-<import-name>` under the project owner (for example
`silentwolfproject/swpl-requests`), while the *import* name stays the
familiar Python-ecosystem one (`import requests`). The core repo
(`swpl-core`) never vendors library sources — `libraries/*` is
gitignored except `libraries/README.md`, which indexes the ecosystem.

Current companion libraries: `swpl-requests`, `swpl-bs4`,
`swpl-selenium`, `swpl-rich`, `swpl-numpy`, `swpl-customtkinter`,
`swplxl`, and `swplpdf` (for those two, repository and import
name are both the maintainer-chosen SWPL-native name). Import
names are otherwise always the original
Python library names — invented names (`database`, `excel`, `pdf`)
are not Python import names and are not used. SQLite is **not** a
companion library: `import sqlite3` is stdlib (see
`docs/FOUNDATION.md` positioning). The proof set for the generic
foundation (see `docs/FOUNDATION.md`) is built only on core
primitives — stdlib `sqlite3` over FFI, stdlib `zipfile` + XML
scanning for `swplxl`, and bytes/file I/O for `swplpdf` — with
zero library-specific core changes. Libraries are published one at
a time, after the core foundation is mature (requests first); each
repo gets its own detailed README and assets before its push.
