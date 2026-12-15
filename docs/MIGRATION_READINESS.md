# Python → SWPL migration readiness audit (2026-12-14)

> **Snapshot note (updated for v0.2.8):** this audit is a dated snapshot;
> its headline numbers were measured on 2026-12-14 and are not recomputed
> here. One named gap has since been closed: `datetime` now provides
> CPython-style `date`/`time`/`timedelta`/`datetime`/`timezone`/`tzinfo`
> classes (2,483-line `stdlib/datetime.swpl`), verified end-to-end by
> `examples/stdlib_datetime_probe.swpl`. Everything else below stands as
> measured.

Question answered: is the current SWPL compiler + stdlib ready to migrate
Python programs wholesale? **No — a large, useful subset is ready; full
Python-program migration is blocked by specific, named gaps below.**

## Method

1. `python3 struct_list.py` with `SUPER_IMPORTANT` set to 67 core CPython
   modules. Dump: 8,843 lines of `module → class/func/obj (signature) →
   method (signature)` structure (regenerate any time; the script is a
   local, gitignored tool).
2. Every public CPython name (3,396 total) mapped against the actual
   definitions in `stdlib/<module>.swpl` (`fn`/`class`/`var`): exact /
   prefixed-renamed / missing, plus approximate class-method coverage.
3. Runtime probes with the current compiler (`target/debug/swpl`):
   11 existing stdlib probes run check+run, 4 syntax micro-probes
   (comprehension, slice, walrus, `*args`), and one combined
   json+re+math+collections+pathlib+datetime program check+run+build.

## Headline numbers

- 67 modules audited; **10 have no SWPL stdlib file at all**: `ssl`,
  `tarfile`, `threading`, `multiprocessing`, `pickle`, `dataclasses`,
  `typing`, `inspect`, `importlib`, `weakref`.
- Of 3,396 public CPython names: **893 exact (26%)**, 2,503 missing
  (0 prefixed-renamed — SWPL's convention is exact-name wrappers plus
  adapted flat functions, e.g. `datetime_now()` next to class `DateTime`).
- 11 modules at 100% exact names; ~30 modules ≥50% exact.
- Caveat: exact-% both over- and under-counts. Constants inflate
  "missing" (`os` carries 189 non-callable names), while adapted flat
  functions (`pathlib`'s `Path` methods, `datetime`'s `now()`) cover
  real usage without exact Python names. The tiering below used
  function/class evidence, not percentages alone.

## Tier A — ready to migrate (core APIs present, probes pass)

`math`, `cmath`, `random`, `operator`, `re`, `struct`, `zlib`,
`binascii`, `base64`, `bisect`, `hashlib`, `hmac`, `secrets`, `string`,
`textwrap`, `time`, `datetime`, `tomllib`, `pprint`, `abc`, `fnmatch`, `statistics`,
`itertools`, `calendar`, `platform`, `warnings`, `tempfile`.

Evidence this session: struct/zlib/base64/calendar/fnmatch probes PASS;
json+re+math+collections+pathlib+datetime combined smoke PASS
check+run+build+binary. `zlib` additionally verified byte-exact against
CPython both directions (`scripts/test_zlib_zip_interop.py`).
Modules marked by name-parity only (no runtime probe run this session):
`cmath`, `tomllib`, `pprint`, `abc`, `random`, `secrets`, `hashlib`.

## Tier B — partial: usable subset, migration needs adaptation

- `json` — `loads/dumps/load/dump` exact and working, but no
  `JSONEncoder`/`JSONDecoder` classes and no hooks
  (`object_pairs_hook`, `parse_float`, …); hook-style code is fail-closed.
- `os` / `sys` — core path/env/process functions present (211 exact in
  `os`); long tails missing (e.g. `statvfs`-family, many constants).
- `pathlib` — `Path` class with roughly half its methods, but Python
  properties become methods (`p.name()` not `p.name`); `Pure*Path`
  family and most constants absent.
- `datetime` — closed since this snapshot (see note at top): separate
  `date`/`time`/`timedelta`/`datetime`/`timezone`/`tzinfo` classes plus
  the legacy flat helpers; `strftime` and tz-aware arithmetic verified
  by `examples/stdlib_datetime_probe.swpl`.
- `collections` — `Counter` (str keys only), `IntDeque`, `StrDeque`;
  no `defaultdict`, `OrderedDict`, `namedtuple`, generic `deque`.
- `sqlite3` — `connect` + `Connection.execute/query/commit` over FFI
  with `list<str>` params; no `Cursor` object, no fetch-iteration idiom.
- `subprocess` — string-command capture API (`run_capture`,
  `check_output`, …) verified; **no `Popen` class**, no argv-list +
  kwargs form, so `Popen.communicate()` patterns cannot migrate as-is.
- `csv` — string-based `reader`/`writer` + `DictReader`; no
  file-object reader, dialect handling is a subset.
- `configparser` — `ConfigParser` class present, method surface ~22%.
- `zipfile` — `ZipFile` STORE + DEFLATED read/write verified against
  CPython; long tail (77% of public names) missing.
- `io` — handle-based file API + `TextFile`; class surface partial.
- `http` / `urllib` — flat `http.get/post` byte fetches and
  `urllib` quote/parse subset; **no `urllib.request.urlopen`, no
  `Request`, no `http.client` classes**, no streaming/context-manager
  fetch idiom.
- `logging`, `argparse`, `shutil`, `glob`, `heapq`, `queue`, `enum`,
  `fractions`, `traceback`, `contextlib`, `copy`, `uuid` — functional
  cores present, tails missing (details in the appendix table).

## Tier C — not ready (no stdlib file / idiom absent)

`ssl`, `tarfile`, `threading`, `multiprocessing`, `pickle`,
`dataclasses`, `typing`, `inspect`, `importlib`, `weakref` — no SWPL
stdlib file exists. `asyncio` has a file but only foundation-level
surface (3% exact, ~1% of its 460 methods); Python `async`/`await`
program idioms are **not verified**. `decimal` lacks faithful
`Decimal` semantics for exact-arithmetic code.

`threading` and `pickle` are the hardest blockers: most concurrent or
serialization-heavy Python programs cannot migrate at all today.

## Compiler / language readiness (fresh probes this session)

Ready: lambda + fn-expressions + nested fn (creation-time snapshot
capture — see `docs/LANGUAGE_SPEC.md` "Closures and capture" for the
honest divergence), **list comprehensions, slices, walrus `:=`, and
`*args` — all four PASS check+run** (correcting stale note §0 text),
generics (incl. direct calls with `any` args), bound-method values
(core forms), dynamic-`any` member/call forms.

Still fail-closed or unverified: full Python closure cells (outer
rebinding/mutation invisible inside closures; objects alias),
generic-method-as-value, `any` index-keys / `range(any)` bounds /
`print(fn)`, map keys of float/bool/`any`, Windows runtime behavior
(cross-compile-checked only), fresh-device Termux verification.

## Probe evidence (this session, current binary)

| Probe | Result |
|---|---|
| `stdlib_struct_probe`, `stdlib_zlib_probe`, `stdlib_base64_probe`, `stdlib_calendar_probe`, `stdlib_fnmatch_probe`, `with_open_json_probe`, `foundation_sqlite3`, `collections_python_surface`, `sys_services`, `runtime_services` | check+run PASS |
| `subprocess_os` | PASS from repo root (cwd-sensitive probe: asserts `stdlib/os.swpl` exists relative to cwd) |
| `mathx.swpl` | check PASS; file has no `main()` (library-style probe, not runnable) |
| `http_client_smoke` | unverified here — requires a local server fixture on 127.0.0.1:18991 |
| micro: comprehension / slice / walrus / `*args` | PASS check+run (outputs 6 / 3 / 5 / 6) |
| combined json+re+math+collections+pathlib+datetime smoke | PASS check+run+build, built binary prints `MIGRATION_SMOKE_OK` |

## Recommended order to close the migration gap

1. `threading` (blocks concurrent programs wholesale) + `queue` polish.
2. `tarfile` (pure-SWPL feasible, like `zipfile` over `zlib`).
3. `subprocess.Popen` interactive class over the existing spawn handles.
4. `pickle` protocol subset or documented binary-format alternative.
5. JSON encoder/decoder classes + hooks; `urllib.request.urlopen` +
   `http.client` classes over the flat `http` transport.
6. `sqlite3.Cursor` fetch idiom. (`datetime` classes shipped in v0.2.8.)
7. `dataclasses` codegen sugar; `typing` is mostly annotation rewrite
   guidance, not runtime work.

## Appendix — full 67-module mapping

Generated by mapping `struct_list.py`'s CPython surface against
`stdlib/*.swpl` definitions ("method covered~" = method name present as
an `fn` definition anywhere in the SWPL file; approximate by design).
| Modul | API publik Py | exact | renamed | missing | exact% | class+method Py | method covered~ | file SWPL | probe |
|---|---|---|---|---|---|---|---|---|---|
| datetime | 10 (cls 6/fn 0/lain 4) | 0 | 0 | 10 | 0% | 6 cls / 60 mtd | 9/60 (15%) | YA 2.483 baris (v0.2.8) | stdlib_datetime_probe.swpl |
| ssl | 132 (cls 23/fn 12/lain 97) | 0 | 0 | 132 | 0% | 22 cls / 187 mtd | 0/187 (0%) | **TIDAK ADA** | - |
| urllib | 0 (cls 0/fn 0/lain 0) | 0 | 0 | 0 | - | 0 cls / 0 mtd | 0/0 (-) | YA 700 baris | - |
| http | 4 (cls 4/fn 0/lain 0) | 0 | 0 | 4 | 0% | 4 cls / 108 mtd | 0/108 (0%) | YA 30 baris | http_client_smoke.swpl, http_hv_probe.swpl, http_keepalive_probe.swpl |
| tarfile | 81 (cls 21/fn 13/lain 47) | 0 | 0 | 81 | 0% | 21 cls / 105 mtd | 0/105 (0%) | **TIDAK ADA** | - |
| threading | 31 (cls 13/fn 17/lain 1) | 0 | 0 | 31 | 0% | 12 cls / 63 mtd | 0/63 (0%) | **TIDAK ADA** | - |
| multiprocessing | 43 (cls 5/fn 31/lain 7) | 0 | 0 | 43 | 0% | 5 cls / 16 mtd | 0/16 (0%) | **TIDAK ADA** | - |
| pickle | 98 (cls 9/fn 9/lain 80) | 0 | 0 | 98 | 0% | 6 cls / 14 mtd | 0/14 (0%) | **TIDAK ADA** | - |
| dataclasses | 23 (cls 3/fn 9/lain 11) | 0 | 0 | 23 | 0% | 1 cls / 2 mtd | 0/2 (0%) | **TIDAK ADA** | - |
| typing | 120 (cls 26/fn 76/lain 18) | 0 | 0 | 120 | 0% | 10 cls / 109 mtd | 0/109 (0%) | **TIDAK ADA** | - |
| inspect | 131 (cls 19/fn 70/lain 42) | 0 | 0 | 131 | 0% | 17 cls / 53 mtd | 0/53 (0%) | **TIDAK ADA** | - |
| importlib | 6 (cls 0/fn 3/lain 3) | 0 | 0 | 6 | 0% | 0 cls / 0 mtd | 0/0 (-) | **TIDAK ADA** | - |
| weakref | 16 (cls 10/fn 3/lain 3) | 0 | 0 | 16 | 0% | 4 cls / 42 mtd | 0/42 (0%) | **TIDAK ADA** | - |
| pathlib | 167 (cls 11/fn 11/lain 145) | 1 | 0 | 166 | 1% | 11 cls / 226 mtd | 114/226 (50%) | YA 540 baris | - |
| sqlite3 | 210 (cls 19/fn 9/lain 182) | 2 | 0 | 208 | 1% | 18 cls / 120 mtd | 8/120 (7%) | YA 199 baris | foundation_sqlite3.swpl |
| asyncio | 119 (cls 48/fn 38/lain 33) | 3 | 0 | 116 | 3% | 46 cls / 460 mtd | 5/460 (1%) | YA 228 baris | asyncio_tasks.swpl |
| decimal | 39 (cls 17/fn 4/lain 18) | 1 | 0 | 38 | 3% | 17 cls / 152 mtd | 8/152 (5%) | YA 324 baris | - |
| configparser | 33 (cls 23/fn 0/lain 10) | 1 | 0 | 32 | 3% | 22 cls / 127 mtd | 28/127 (22%) | YA 254 baris | - |
| socket | 515 (cls 13/fn 35/lain 467) | 19 | 0 | 496 | 4% | 13 cls / 127 mtd | 28/127 (22%) | YA 192 baris | websocket_probe.swpl |
| argparse | 19 (cls 12/fn 1/lain 6) | 1 | 0 | 18 | 5% | 10 cls / 59 mtd | 13/59 (22%) | YA 251 baris | - |
| collections | 11 (cls 8/fn 1/lain 2) | 1 | 0 | 10 | 9% | 8 cls / 133 mtd | 29/133 (22%) | YA 544 baris | collections_python_surface.swpl |
| enum | 36 (cls 18/fn 9/lain 9) | 4 | 0 | 32 | 11% | 11 cls / 179 mtd | 2/179 (1%) | YA 340 baris | - |
| gzip | 23 (cls 2/fn 5/lain 16) | 3 | 0 | 20 | 13% | 2 cls / 23 mtd | 4/23 (17%) | YA 177 baris | - |
| fractions | 7 (cls 1/fn 0/lain 6) | 1 | 0 | 6 | 14% | 1 cls / 7 mtd | 2/7 (29%) | YA 210 baris | - |
| csv | 23 (cls 9/fn 7/lain 7) | 4 | 0 | 19 | 17% | 4 cls / 24 mtd | 4/24 (17%) | YA 265 baris | - |
| traceback | 32 (cls 4/fn 17/lain 11) | 6 | 0 | 26 | 19% | 2 cls / 19 mtd | 3/19 (16%) | YA 75 baris | - |
| io | 26 (cls 18/fn 3/lain 5) | 5 | 0 | 21 | 19% | 17 cls / 226 mtd | 84/226 (37%) | YA 174 baris | asyncio_tasks.swpl, cluster_simulation.swpl, collections_python_surface.swpl |
| logging | 71 (cls 19/fn 25/lain 27) | 14 | 0 | 57 | 20% | 18 cls / 159 mtd | 48/159 (30%) | YA 269 baris | - |
| functools | 24 (cls 10/fn 11/lain 3) | 6 | 0 | 18 | 25% | 3 cls / 9 mtd | 2/9 (22%) | YA 287 baris | - |
| zipfile | 59 (cls 12/fn 3/lain 44) | 15 | 0 | 44 | 25% | 12 cls / 93 mtd | 19/93 (20%) | YA 353 baris | - |
| sys | 79 (cls 0/fn 40/lain 39) | 21 | 0 | 58 | 27% | 0 cls / 0 mtd | 0/0 (-) | YA 73 baris | stdlib_colorsys_probe.swpl, sys_services.swpl |
| glob | 18 (cls 0/fn 7/lain 11) | 5 | 0 | 13 | 28% | 0 cls / 0 mtd | 0/0 (-) | YA 590 baris | global_config.swpl, global_imports.swpl, global_init_error.swpl |
| shutil | 36 (cls 5/fn 22/lain 9) | 11 | 0 | 25 | 31% | 5 cls / 10 mtd | 0/10 (0%) | YA 100 baris | - |
| json | 12 (cls 3/fn 5/lain 4) | 4 | 0 | 8 | 33% | 3 cls / 7 mtd | 2/7 (29%) | YA 169 baris | with_open_json_probe.swpl |
| subprocess | 30 (cls 5/fn 7/lain 18) | 10 | 0 | 20 | 33% | 5 cls / 13 mtd | 0/13 (0%) | YA 239 baris | subprocess_os.swpl |
| copy | 6 (cls 2/fn 3/lain 1) | 2 | 0 | 4 | 33% | 2 cls / 4 mtd | 0/4 (0%) | YA 121 baris | - |
| contextlib | 22 (cls 16/fn 3/lain 3) | 8 | 0 | 14 | 36% | 3 cls / 27 mtd | 8/27 (30%) | YA 100 baris | - |
| fnmatch | 10 (cls 0/fn 5/lain 5) | 5 | 0 | 5 | 50% | 0 cls / 0 mtd | 0/0 (-) | YA 280 baris | stdlib_fnmatch_probe.swpl |
| uuid | 27 (cls 5/fn 9/lain 13) | 14 | 0 | 13 | 52% | 2 cls / 49 mtd | 0/49 (0%) | YA 197 baris | - |
| os | 404 (cls 13/fn 202/lain 189) | 211 | 0 | 193 | 52% | 11 cls / 35 mtd | 1/35 (3%) | YA 531 baris | closures.swpl, subprocess_os.swpl |
| heapq | 13 (cls 0/fn 13/lain 0) | 7 | 0 | 6 | 54% | 0 cls / 0 mtd | 0/0 (-) | YA 254 baris | - |
| queue | 13 (cls 8/fn 3/lain 2) | 7 | 0 | 6 | 54% | 8 cls / 56 mtd | 33/56 (59%) | YA 616 baris | - |
| calendar | 60 (cls 13/fn 19/lain 28) | 33 | 0 | 27 | 55% | 11 cls / 133 mtd | 9/133 (7%) | YA 395 baris | stdlib_calendar_probe.swpl |
| hmac | 7 (cls 1/fn 3/lain 3) | 4 | 0 | 3 | 57% | 1 cls / 4 mtd | 4/4 (100%) | YA 78 baris | - |
| warnings | 14 (cls 3/fn 7/lain 4) | 8 | 0 | 6 | 57% | 0 cls / 0 mtd | 0/0 (-) | YA 58 baris | - |
| platform | 36 (cls 3/fn 27/lain 6) | 21 | 0 | 15 | 58% | 3 cls / 6 mtd | 0/6 (0%) | YA 85 baris | - |
| statistics | 58 (cls 11/fn 41/lain 6) | 39 | 0 | 19 | 67% | 7 cls / 99 mtd | 9/99 (9%) | YA 496 baris | - |
| itertools | 20 (cls 19/fn 1/lain 0) | 14 | 0 | 6 | 70% | 1 cls / 1 mtd | 0/1 (0%) | YA 794 baris | - |
| base64 | 28 (cls 0/fn 23/lain 5) | 20 | 0 | 8 | 71% | 0 cls / 0 mtd | 0/0 (-) | YA 901 baris | stdlib_base64_probe.swpl |
| tempfile | 14 (cls 2/fn 9/lain 3) | 10 | 0 | 4 | 71% | 2 cls / 21 mtd | 0/21 (0%) | YA 140 baris | - |
| textwrap | 7 (cls 1/fn 5/lain 1) | 5 | 0 | 2 | 71% | 1 cls / 2 mtd | 2/2 (100%) | YA 225 baris | - |
| time | 38 (cls 1/fn 26/lain 11) | 28 | 0 | 10 | 74% | 1 cls / 2 mtd | 0/2 (0%) | YA 443 baris | runtime_services.swpl |
| hashlib | 20 (cls 2/fn 16/lain 2) | 15 | 0 | 5 | 75% | 2 cls / 8 mtd | 8/8 (100%) | YA 235 baris | - |
| secrets | 10 (cls 1/fn 7/lain 2) | 8 | 0 | 2 | 80% | 1 cls / 24 mtd | 1/24 (4%) | YA 163 baris | - |
| re | 36 (cls 6/fn 11/lain 19) | 31 | 0 | 5 | 86% | 6 cls / 28 mtd | 13/28 (46%) | YA 196 baris | closures.swpl, gc_coroutine_stress.swpl, gc_root_regressions.swpl |
| operator | 57 (cls 3/fn 54/lain 0) | 53 | 0 | 4 | 93% | 0 cls / 0 mtd | 0/0 (-) | YA 366 baris | - |
| math | 62 (cls 0/fn 57/lain 5) | 62 | 0 | 0 | 100% | 0 cls / 0 mtd | 0/0 (-) | YA 382 baris | mathx.swpl |
| cmath | 30 (cls 0/fn 23/lain 7) | 30 | 0 | 0 | 100% | 0 cls / 0 mtd | 0/0 (-) | YA 177 baris | - |
| random | 33 (cls 2/fn 25/lain 6) | 33 | 0 | 0 | 100% | 2 cls / 48 mtd | 48/48 (100%) | YA 652 baris | - |
| tomllib | 3 (cls 1/fn 2/lain 0) | 3 | 0 | 0 | 100% | 1 cls / 2 mtd | 0/2 (0%) | YA 475 baris | - |
| zlib | 29 (cls 1/fn 6/lain 22) | 29 | 0 | 0 | 100% | 1 cls / 2 mtd | 0/2 (0%) | YA 698 baris | stdlib_zlib_probe.swpl |
| binascii | 14 (cls 2/fn 12/lain 0) | 14 | 0 | 0 | 100% | 2 cls / 4 mtd | 0/4 (0%) | YA 330 baris | - |
| struct | 8 (cls 2/fn 6/lain 0) | 8 | 0 | 0 | 100% | 2 cls / 7 mtd | 5/7 (71%) | YA 830 baris | stdlib_struct_probe.swpl |
| bisect | 6 (cls 0/fn 6/lain 0) | 6 | 0 | 0 | 100% | 0 cls / 0 mtd | 0/0 (-) | YA 151 baris | - |
| string | 12 (cls 2/fn 1/lain 9) | 12 | 0 | 0 | 100% | 2 cls / 12 mtd | 4/12 (33%) | YA 401 baris | string_equality.swpl, string_helpers.swpl, string_key_maps.swpl |
| pprint | 7 (cls 1/fn 6/lain 0) | 7 | 0 | 0 | 100% | 1 cls / 5 mtd | 4/5 (80%) | YA 245 baris | - |
| abc | 8 (cls 5/fn 3/lain 0) | 8 | 0 | 0 | 100% | 2 cls / 5 mtd | 5/5 (100%) | YA 75 baris | - |
