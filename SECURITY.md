# Security Policy

## Supported versions

Only the latest release of SWPL core is supported with security fixes.
Pre-1.0 releases receive fixes on the newest 0.x line; older lines are not
patched.

| Version | Supported |
|---------|-----------|
| 0.2.x   | Yes       |
| < 0.2.8 | No        |

Companion libraries (`requests`, `rich`, `bs4`, `numpy`, `selenium`,
`customtkinter`, `swplxl`, `swplpdf`) are separate projects; report vulnerabilities in those
packages in their own repositories.

## Reporting a vulnerability

Please **do not** open a public GitHub issue for a security vulnerability.

Report it privately via GitHub's *Report a vulnerability* feature on this
repository (Security → Advisories → Report a vulnerability), or open a
private advisory. Include:

- a description of the vulnerability and its impact,
- steps to reproduce, ideally a minimal `.swpl` program or test case,
- affected versions and platforms,
- any suggested remediation, if known.

## Disclosure process

1. The report is acknowledged as soon as practical.
2. The issue is investigated and a fix is prepared.
3. A security release is published (tagged on this repository), and the
   vulnerability is disclosed in the release notes / GitHub Advisory once a
   fixed version is available.
4. Reporters are credited in the advisory unless they prefer to remain
   anonymous.

Please allow reasonable time for a fix before any public disclosure.

## Scope notes

- SWPL compiles programs to native executables that run with the privileges
  of the user who launches them; a compiled program is trusted code, in the
  same way a compiled C or Rust program is.
- The `secrets` and `fernet` standard-library modules fail closed when no
  secure randomness source is available.
- Release artifacts are published with SHA-256 checksums
  (per-platform `SHA256SUMS-*.txt` files) alongside each platform archive. Verify downloads
  before installing.
