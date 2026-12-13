# libraries/ — development checkouts only (separation stub)

This file is the only tracked file in `libraries/`. Everything else in
this directory is gitignored: a SWPL maintainer may keep local checkouts
of third-party SWPL packages here for development convenience, but they
are **separate projects** — each with its own repository under its
author's name (maintainer convention when published: one repository per
package), its own documentation, releases, versioning and readiness.

- Checkouts here are never vendored into `swpl-core` and never pushed
  with it (the maintainer also keeps each package as its own local git
  repository, so a stray `git add -f` can never smuggle its sources in).
- Core documentation (`README.md`, `docs/`) does not enumerate
  third-party packages or claim their readiness; it documents only the
  SWPL language, the standard library, and the generic package
  mechanism (`docs/LIBRARIES.md`). Consult each package's own
  repository for its API, documentation and maturity.
- Python-shaped names that belong to the **standard library** live in
  `stdlib/` inside swpl-core instead (shipped with the toolchain, no
  install step) — see `docs/FOUNDATION.md` positioning. Nothing
  third-party belongs under `stdlib/`.
