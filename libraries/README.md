# SWPL third-party libraries (not stdlib)

These packages mirror Python's ecosystem split: the standard library
(`../stdlib/`, shipped with SWPL and never touched by the package
manager) versus separately installed third-party libraries, which live
in site-packages (a venv's `lib/swpl/site-packages`, or the install
prefix's `share/swpl/site-packages`) exactly like Python packages
installed with pip.

| Directory          | Import name | Modeled on            |
| ------------------ | ----------- | --------------------- |
| `requests/requests` | `requests`  | Python `requests`     |
| `rich/rich`         | `rich`      | Python `rich`         |
| `bs4/bs4`           | `bs4`       | Python `beautifulsoup4` |
| `numpy/numpy`       | `numpy`     | Python `numpy`        |
| `selenium/selenium` | `selenium`  | Python `selenium`     |
| `customtkinter/customtkinter` | `customtkinter` | Python `customtkinter` |
| `swplxl/swplxl`     | `swplxl`          | SWPL-native, modeled on Python `openpyxl` |
| `swplpdf/swplpdf`   | `swplpdf`         | SWPL-native, modeled on Python `pypdf`/`fpdf2` |

SQLite is deliberately absent from this table: `import sqlite3` is
**stdlib** (shipped in swpl-core, `stdlib/sqlite3.swpl`), not a
third-party library. Everything listed here is third-party: the
import name is always the original Python library's name, and the
SWPL library is its own repository (`swpl-<name>`), published
independently — one at a time, requests first, once mature.

Each directory here is an installable source tree (`swpl.toml` plus the
importable package) AND its own git repository, so it can be maintained,
versioned, and pushed independently of the swpl-core repository. The
swpl-core `.gitignore` excludes `libraries/<name>/`, so pushing
swpl-core never includes the library sources; users get them like
Python users get PyPI packages.

Coverage notes (SWPL surfaces are Python-exact where Python defines
the API; extensions are SWPL-only supersets):

- `requests` — Python `requests` verbs/`Session`/`Response`/
  `Request`/`PreparedRequest`/`Codes`, plus `files=` multipart uploads
  (raw content, `@path`, or `FilePart`), top-level `*_async` helpers
  (`get_async`, ..., `session_*_async` — Python requests has no async
  API), and an `http_version` parameter (0 auto, 1 HTTP/1.1, 2, 3).
- `rich` — `Console` (rule/panel/status_line/print_json/export_text/
  columns/status/inspect_value, recording and quiet modes), `Text`
  with spans and Python helpers (pad/fit/truncate/divide/join/wrap/
  render), `Panel` box styles, `Table` headers/footers/counts,
  `Progress` lifecycle, `Tree`, aligned `Rule`, and `Status`/
  `Spinner`/`Markdown`/`Syntax`/`Live`/`Columns` renderables.
  Renders return strings for testability.
- `bs4` — BeautifulSoup4-style parsing/navigation (`find_all`,
  `find_by_id`, `parent`/`parents()`, siblings, `find_parent(s)`,
  `find_next_siblings`, `extract()`/`decompose()`) and soupsieve-style
  `select` (groups, `>`/`+`/`~`, attribute operators, structural
  pseudo-classes such as `:nth-child`, `:not`, `:is`, `:has`,
  `:contains`). `find()` returns an empty sentinel tag
  (`is_missing()`) where Python returns `None`.

- `selenium` — `webdriver` (`Chrome`/`Firefox`/`Edge`/`Safari`/
  `RemoteWebDriver`), unified `WebDriverOptions` with per-browser
  factories and W3C capabilities (`pageLoadStrategy`,
  `acceptInsecureCerts`, vendor extensions), `By` locators,
  waits/`expected_conditions`, cookies, windows, alerts, frames.
- `customtkinter` — theme layer over stdlib `tkinter`:
  appearance-mode/color-theme state, `CTk` widgets (`CTkButton`,
  `CTkEntry`, `CTkCheckBox`, `CTkSlider`, `CTkProgressBar`,
  `CTkOptionMenu`, `CTkScrollableFrame`, `CTkTabview`, ...), `CTkFont`.

The full package format — the `swpl.toml` schema every installable
tree must follow (including the companion libraries here), the
`git+` URL/ref/`#subdir` rules, and the installer safety checks — is
documented in [`docs/LIBRARIES.md`](../docs/LIBRARIES.md). In short:
each directory here is a complete package (`swpl.toml` + the importable
package), versioned and released from its own repository.

Install one with the SWPL package manager:

```sh
swpl install libraries/requests          # copy into the active prefix/venv
swpl install -e libraries/bs4            # editable (.pth to this checkout)
swpl install git+https://github.com/<owner>/requests@v0.1.0   # from its own repo
swpl list                                # show installed packages
swpl uninstall requests                  # remove it again
```

For local development, clone each library repository into
`libraries/<name>/` (that layout is what `SWPL_PATH` in
`scripts/check-all.sh` expects), or install the checkouts editable
with `swpl install -e <path>` and drop `SWPL_PATH` entirely.

From a source checkout (this repository) you do not need to install
anything: put the library roots on `SWPL_PATH`, e.g. for all of them:

```sh
export SWPL_PATH="$PWD/libraries/requests:$PWD/libraries/rich:$PWD/libraries/bs4:$PWD/libraries/numpy:$PWD/libraries/selenium:$PWD/libraries/customtkinter:$PWD/libraries/swplxl:$PWD/libraries/swplpdf"
./target/release/swpl run examples/v07/bs4_soup.swpl --release
```

`scripts/check-all.sh` and `scripts/smoke.sh` set `SWPL_PATH`
this way. Note the flat-namespace linker shared with stdlib modules
(see `requests/requests/__init__.swpl`): import one of `http` /
`requests` per program, and library helpers are prefixed (`_html_*`,
`_numeric_*`, `_requests_*`, ...) to avoid collisions.

- `swplxl` — minimal `.xlsx` writer/reader: `Workbook`/`Sheet`
  rows, inline-string cells, built on stdlib `zipfile`. Round-trips
  its own files; shared-strings tables are not decoded (see library
  header for the exact scope).
- `swplpdf` — minimal PDF writer (`PdfDocument.add_page([...])`,
  correct xref) and text extractor for uncompressed streams.
  FlateDecode streams are skipped (no zlib primitive yet; see
  swpl-core `docs/FOUNDATION.md`).
- (stdlib, not a library) `sqlite3` — `import sqlite3` ships with
  swpl-core: pure SWPL over the core FFI, `connect(path)` ->
  `Connection` with `execute`/`query` (bound `?` TEXT parameters),
  `executescript`, `close`, context-manager support. Errors report
  via `last_error_msg()` + sentinel returns instead of exceptions
  (documented divergence in the module header). Needs libsqlite3.
- `selenium` — W3C/Remote webdriver surface; the fake-transport
  probe (`examples/v07/selenium_probe.swpl`) is the CI proof, and a
  real browser needs a matching driver binary (e.g. geckodriver),
  launchable through the shell-free `os_spawn_argv` core primitive.
