#!/usr/bin/env bash
# Installer verification: install.sh checksum/zip-slip behaviour against
# fake localhost release archives (see test-installer.py), plus shell
# syntax. install.ps1 is covered by static assertions in the Python
# test and by Windows runners when PowerShell is available.
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bash -n "$ROOT/install.sh"
python3 "$ROOT/scripts/test-installer.py"
