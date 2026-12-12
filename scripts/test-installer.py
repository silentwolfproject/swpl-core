#!/usr/bin/env python3
"""End-to-end test for install.sh download verification.

Serves fake release archives over a localhost HTTP server and runs a
standalone copy of install.sh against them:

  * a good archive with a correct SHA256SUMS entry installs;
  * an archive with a '../' traversal member is rejected pre-extraction;
  * an archive containing a hard link is rejected pre-extraction;
  * a mismatched checksum is rejected;
  * a root install prefix is rejected.

Also statically asserts that install.ps1 uses the published
per-platform SHA256SUMS file (not the never-published '<asset>.sha256')
and carries a zip-slip guard. The .ps1 itself cannot run here (no
PowerShell on Linux CI hosts); it is exercised on Windows runners.
"""
import hashlib
import io
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import http.server
import socketserver

REPO = pathlib.Path(__file__).resolve().parent.parent
ROOT = pathlib.Path(tempfile.mkdtemp(prefix="swpl-install-test-"))
WWW = ROOT / "www"
DL = WWW / "download" / "v0.1.0"
DL.mkdir(parents=True)


def make_tar(path, members):
    with tarfile.open(path, "w:gz") as t:
        for name, data, mode, typ in members:
            if typ == "link":
                info = tarfile.TarInfo(name)
                info.type = tarfile.LNKTYPE
                info.linkname = data
                info.mode = 0o777
                t.addfile(info)
            else:
                buf = io.BytesIO(data.encode())
                info = tarfile.TarInfo(name)
                info.size = len(buf.getvalue())
                info.mode = mode
                t.addfile(info, buf)


def fake_bin():
    return "#!/bin/sh\necho 'Swpl 0.1.0'\n"


def stage(name, good=True, evil=None):
    asset = f"swpl-0.1.0-{name}.tar.gz"
    members = [
        ("bin/swpl", fake_bin(), 0o755, "file"),
        ("share/swpl/stdlib/core.swpl", "fn t() -> int { return 1; }\n", 0o644, "file"),
    ]
    if evil == "traversal":
        members.append(("../evil.txt", "pwned\n", 0o644, "file"))
    if evil == "link":
        members.append(("bin/evil_link", "bin/swpl", 0o777, "link"))
    p = DL / asset
    make_tar(str(p), members)
    h = hashlib.sha256(p.read_bytes()).hexdigest()
    expected = h if good else "0" * 64
    (DL / f"SHA256SUMS-{name}.txt").write_text(f"{expected}  {asset}\n")
    return asset


stage("linux-x86_64", good=True)
stage("android-aarch64", good=False)


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=str(WWW), **k)

    def log_message(self, *a):
        pass


srv = socketserver.TCPServer(("127.0.0.1", 0), Handler)
port = srv.server_address[1]
threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{port}"

standalone = ROOT / "install.sh"
shutil.copy(REPO / "install.sh", standalone)

env = dict(os.environ)
env["SWPL_RELEASE_BASE"] = base
env["SWPL_VERSION"] = "0.1.0"


def run_install(prefix):
    if pathlib.Path(prefix).exists() and str(prefix) != "/":
        shutil.rmtree(prefix)
    e = dict(env)
    e["SWPL_PREFIX"] = str(prefix)
    return subprocess.run(
        ["bash", str(standalone)], env=e, capture_output=True, text=True, timeout=120
    )


fails = []


def check(cond, msg, r=None):
    print(("ok: " if cond else "FAIL: ") + msg)
    if not cond:
        fails.append(msg)
        if r is not None:
            print("  stdout:", r.stdout[-1500:])
            print("  stderr:", r.stderr[-1500:])


# Static checks on the installers themselves.
sh_text = (REPO / "install.sh").read_text()
check("SHA256SUMS-${TARGET}.txt" in sh_text, "install.sh uses published SHA256SUMS-<target>.txt")
check("$ASSET.sha256" not in sh_text and '"$URL.sha256"' not in sh_text,
      "install.sh does not fetch a never-published per-asset .sha256")
ps_text = (REPO / "install.ps1").read_text()
check("SHA256SUMS-windows-$Arch.txt" in ps_text, "install.ps1 uses published SHA256SUMS-windows-<arch>.txt")
check("$Asset.sha256" not in ps_text, "install.ps1 does not fetch a never-published per-asset .sha256")
check("unsafe zip entry path" in ps_text, "install.ps1 has a zip-slip guard")

prefix = ROOT / "prefix-good"
r = run_install(prefix)
check(r.returncode == 0, "good archive installs", r)
check((prefix / "bin/swpl").is_file(), "binary installed", r)
check((prefix / "share/swpl/stdlib/core.swpl").is_file(), "stdlib installed", r)

stage("linux-x86_64", good=True, evil="traversal")
prefix2 = ROOT / "prefix-evil"
r = run_install(prefix2)
check(r.returncode != 0 and "unsafe archive member" in r.stderr, "traversal rejected", r)
check(not (ROOT / "evil.txt").exists(), "no evil file written", r)
check(not (prefix2 / "bin/swpl").exists(), "traversal install wrote nothing", r)

stage("linux-x86_64", good=True, evil="link")
prefix3 = ROOT / "prefix-link"
r = run_install(prefix3)
check(r.returncode != 0 and "hard links" in r.stderr, "hardlink rejected", r)
check(not (prefix3 / "bin/swpl").exists(), "link install wrote nothing", r)

stage("linux-x86_64", good=False)
prefix4 = ROOT / "prefix-badsum"
r = run_install(prefix4)
check(r.returncode != 0 and "SHA256 mismatch" in r.stderr, "bad checksum rejected", r)
check(not (prefix4 / "bin/swpl").exists(), "bad checksum install wrote nothing", r)

r = run_install("/")
check(r.returncode != 0 and "refusing" in r.stderr, "root prefix rejected", r)

srv.shutdown()
shutil.rmtree(ROOT, ignore_errors=True)
if fails:
    print(f"INSTALL_TEST_FAILS {len(fails)}")
    sys.exit(1)
print("INSTALL_OK")
