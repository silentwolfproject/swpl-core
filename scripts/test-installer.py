#!/usr/bin/env python3
"""End-to-end test for install.sh download verification.

Serves fake release archives over a localhost HTTP server and runs a
standalone copy of install.sh against them:

  * a good archive with a correct SHA256SUMS entry installs;
  * an archive with a '../' traversal member is rejected pre-extraction;
  * an archive containing a hard link is rejected pre-extraction;
  * a mismatched checksum is rejected;
  * a root install prefix is rejected;
  * PREFIX/bin is persisted to the shell startup files (idempotently), so
    a fresh interactive/login shell resolves `swpl` as a PATH command;
  * SWPL_NO_MODIFY_RC=1 skips the startup-file edit;
  * on Termux (fake uname/PREFIX env) the default prefix is $PREFIX;
  * in a faithful Termux session ($PREFIX/bin already on PATH, the
    python3 situation) the install needs no rc edit at all and bare
    `swpl` resolves in the same environment;
  * with $PREFIX/TERMUX_VERSION unset the Termux prefix is still
    derived from HOME (including a trailing-slash HOME);
  * upgrading the broken v0.1.0 Termux install removes the verified
    stale ~/.local/bin/swpl (and leaves a non-SWPL file untouched).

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
# The installer persists PREFIX/bin into the user's shell startup files;
# point HOME at a fake home so the test never touches the developer's rc.
FAKE_HOME = ROOT / "home"
FAKE_HOME.mkdir(parents=True, exist_ok=True)
env["HOME"] = str(FAKE_HOME)
env["SHELL"] = "/bin/bash"
env.pop("SWPL_PREFIX", None)
env.pop("SWPL_NO_MODIFY_RC", None)


def run_install(prefix=None, extra_env=None, unset=()):
    if prefix is not None and pathlib.Path(prefix).exists() and str(prefix) != "/":
        shutil.rmtree(prefix)
    e = dict(env)
    for k in unset:
        e.pop(k, None)
    if prefix is not None:
        e["SWPL_PREFIX"] = str(prefix)
    if extra_env:
        e.update(extra_env)
    return subprocess.run(
        ["bash", str(standalone)], env=e, capture_output=True, text=True, timeout=120
    )


def fresh_shell_path(home, mode):
    """PATH lookup of `swpl` in a fresh shell that only sees `home`'s rc
    files (-i reads .bashrc, -l reads .profile) and a PATH that does NOT
    contain the install prefix. Returns stdout of `command -v swpl`."""
    bash = shutil.which("bash") or "/bin/bash"
    e = dict(os.environ)
    e["HOME"] = str(home)
    e["PATH"] = "/usr/local/bin:/usr/bin:/bin"
    e.pop("SWPL_PREFIX", None)
    e.pop("PREFIX", None)
    r = subprocess.run(
        [bash, mode, "-c", "command -v swpl"],
        env=e, capture_output=True, text=True, timeout=60,
    )
    return r.stdout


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
check("SetEnvironmentVariable('Path'" in ps_text and "'User'" in ps_text,
      "install.ps1 persists bin on the user PATH")
check("SWPL_NO_MODIFY_RC" in sh_text, "install.sh supports SWPL_NO_MODIFY_RC opt-out")
check("Added by SWPL installer" in sh_text, "install.sh persists PATH with a marked rc line")
check("IS_TERMUX" in sh_text, "install.sh detects Termux before deriving the prefix")

prefix = ROOT / "prefix-good"
r = run_install(prefix)
check(r.returncode == 0, "good archive installs", r)
check((prefix / "bin/swpl").is_file(), "binary installed", r)
check((prefix / "share/swpl/stdlib/core.swpl").is_file(), "stdlib installed", r)

# PATH persistence: the install prefix's bin/ (not on the inherited PATH)
# must land in the fake home's startup files, and a fresh interactive or
# login shell must then resolve `swpl` without any manual export.
for rc_name in (".bashrc", ".profile"):
    rc_file = FAKE_HOME / rc_name
    check(rc_file.is_file() and f"{prefix}/bin" in rc_file.read_text(),
          f"{rc_name} gained the install bin dir", r)
check(str(prefix / "bin/swpl") in fresh_shell_path(FAKE_HOME, "-i"),
      "fresh interactive shell resolves swpl on PATH")
check(str(prefix / "bin/swpl") in fresh_shell_path(FAKE_HOME, "-l"),
      "fresh login shell resolves swpl on PATH")

# Reinstalling (upgrade path) must not duplicate the rc line.
r = run_install(prefix)
check(r.returncode == 0, "reinstall installs", r)
for rc_name in (".bashrc", ".profile"):
    rc_text = (FAKE_HOME / rc_name).read_text()
    check(rc_text.count(f"{prefix}/bin") == 1, f"{rc_name} PATH line is idempotent", r)

# SWPL_NO_MODIFY_RC=1: install succeeds but startup files stay untouched.
home_norc = ROOT / "home-norc"
home_norc.mkdir(parents=True, exist_ok=True)
prefix_norc = ROOT / "prefix-norc"
r = run_install(prefix_norc, extra_env={
    "HOME": str(home_norc), "SWPL_NO_MODIFY_RC": "1"})
check(r.returncode == 0, "SWPL_NO_MODIFY_RC install succeeds", r)
check((prefix_norc / "bin/swpl").is_file(), "SWPL_NO_MODIFY_RC binary installed", r)
check(not (home_norc / ".bashrc").exists() and not (home_norc / ".profile").exists(),
      "SWPL_NO_MODIFY_RC leaves startup files untouched", r)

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

# Termux: fake uname reports Android/aarch64 and the environment carries
# Termux's own $PREFIX; with SWPL_PREFIX unset the installer must default
# to $PREFIX (whose bin/ is on PATH in a real Termux session), exactly
# like python3. A fake uname shim keeps this host-independent.
stage("android-aarch64", good=True)
fakebin = ROOT / "fakebin"
fakebin.mkdir(parents=True, exist_ok=True)
(fakebin / "uname").write_text(
    "#!/bin/sh\n"
    "case \"${1:-}\" in\n"
    "  -o) echo Android ;;\n"
    "  -m) echo aarch64 ;;\n"
    "  -s) echo Linux ;;\n"
    "  *) echo Linux ;;\n"
    "esac\n"
)
(fakebin / "uname").chmod(0o755)
termux_prefix = ROOT / "data" / "com.termux" / "files" / "usr"
termux_home = ROOT / "data" / "com.termux" / "files" / "home"
termux_home.mkdir(parents=True, exist_ok=True)
r = run_install(extra_env={
    "HOME": str(termux_home),
    "PREFIX": str(termux_prefix),
    "TERMUX_VERSION": "0.118.0",
    "PATH": str(fakebin) + os.pathsep + env["PATH"],
}, unset=("SWPL_PREFIX",))
check(r.returncode == 0, "termux default-prefix install succeeds", r)
check((termux_prefix / "bin/swpl").is_file(),
      "termux install lands in $PREFIX/bin", r)
check((termux_prefix / "share/swpl/stdlib/core.swpl").is_file(),
      "termux stdlib lands under $PREFIX/share/swpl", r)
check(str(termux_prefix / "bin/swpl") in fresh_shell_path(termux_home, "-i"),
      "fresh termux shell resolves swpl on PATH")

# Real Termux session: $PREFIX/bin is ALREADY on PATH (exactly like
# python3), so no startup-file edit may be needed and bare `swpl` must
# resolve in the very environment the installer ran in — this is the
# "command not found" report from the v0.1.0 ~/.local install.
t1_prefix = ROOT / "t1" / "data" / "com.termux" / "files" / "usr"
t1_home = ROOT / "t1" / "data" / "com.termux" / "files" / "home"
t1_home.mkdir(parents=True, exist_ok=True)
r = run_install(extra_env={
    "HOME": str(t1_home),
    "PREFIX": str(t1_prefix),
    "TERMUX_VERSION": "0.118.0",
    "PATH": os.pathsep.join([str(fakebin), str(t1_prefix / "bin"), "/usr/bin:/bin"]),
}, unset=("SWPL_PREFIX",))
check(r.returncode == 0, "real-termux-PATH install succeeds", r)
check((t1_prefix / "bin" / "swpl").is_file(), "real-termux install lands in $PREFIX/bin", r)
check(not (t1_home / ".bashrc").exists() and not (t1_home / ".profile").exists(),
      "real-termux install needs no rc edit ($PREFIX/bin already on PATH)", r)
check("swpl is ready" in r.stdout and str(t1_prefix / "bin" / "swpl") in r.stdout,
      "installer reports swpl ready on PATH", r)
e1 = dict(os.environ)
e1["HOME"] = str(t1_home)
e1["PATH"] = os.pathsep.join([str(t1_prefix / "bin"), "/usr/bin:/bin"])
e1.pop("SWPL_PREFIX", None)
same_env = subprocess.run(["bash", "-c", "command -v swpl; swpl version"],
                          env=e1, capture_output=True, text=True, timeout=60)
check(str(t1_prefix / "bin" / "swpl") in same_env.stdout and "Swpl 0.1.0" in same_env.stdout,
      "bare `swpl` resolves + runs in the same Termux environment")

# Termux derivation with neither $PREFIX nor TERMUX_VERSION exported:
# detection must come from HOME alone and the prefix from …/files/home.
t2_home = ROOT / "t2" / "data" / "com.termux" / "files" / "home"
t2_home.mkdir(parents=True, exist_ok=True)
t2_prefix = ROOT / "t2" / "data" / "com.termux" / "files" / "usr"
r = run_install(extra_env={
    "HOME": str(t2_home),
    "PATH": str(fakebin) + os.pathsep + env["PATH"],
}, unset=("SWPL_PREFIX", "PREFIX", "TERMUX_VERSION"))
check(r.returncode == 0, "termux HOME-only install succeeds", r)
check((t2_prefix / "bin" / "swpl").is_file(),
      "termux HOME-only detection derives $PREFIX from HOME", r)
check(not (t2_home / ".local" / "bin" / "swpl").exists(),
      "termux HOME-only install does not use ~/.local", r)

# Same, but HOME carries a trailing slash (wrapper-exported HOME).
t3_home = ROOT / "t3" / "data" / "com.termux" / "files" / "home"
t3_home.mkdir(parents=True, exist_ok=True)
t3_prefix = ROOT / "t3" / "data" / "com.termux" / "files" / "usr"
r = run_install(extra_env={
    "HOME": str(t3_home) + "/",
    "PATH": str(fakebin) + os.pathsep + env["PATH"],
}, unset=("SWPL_PREFIX", "PREFIX", "TERMUX_VERSION"))
check(r.returncode == 0, "termux trailing-slash HOME install succeeds", r)
check((t3_prefix / "bin" / "swpl").is_file(),
      "trailing-slash HOME still derives $PREFIX", r)
check(not (t3_home / ".local" / "bin" / "swpl").exists(),
      "trailing-slash HOME does not fall back to ~/.local", r)


def make_stale(home, banner):
    stale = home / ".local" / "bin" / "swpl"
    stale.parent.mkdir(parents=True, exist_ok=True)
    stale.write_text(f"#!/bin/sh\necho '{banner}'\n")
    stale.chmod(0o755)
    return stale


# Upgrade path for the broken v0.1.0 install (~/.local/bin/swpl): the
# verified stale SWPL copy is removed so it cannot shadow $PREFIX/bin.
t4_home = ROOT / "t4" / "data" / "com.termux" / "files" / "home"
t4_home.mkdir(parents=True, exist_ok=True)
t4_prefix = ROOT / "t4" / "data" / "com.termux" / "files" / "usr"
stale = make_stale(t4_home, "Swpl 0.1.0")
r = run_install(extra_env={
    "HOME": str(t4_home),
    "PREFIX": str(t4_prefix),
    "TERMUX_VERSION": "0.118.0",
    "PATH": str(fakebin) + os.pathsep + env["PATH"],
}, unset=("SWPL_PREFIX",))
check(r.returncode == 0, "termux upgrade install succeeds", r)
check((t4_prefix / "bin" / "swpl").is_file(), "upgrade lands in $PREFIX/bin", r)
check(not stale.exists() and "removed stale" in r.stderr,
      "stale ~/.local/bin/swpl from v0.1.0 removed on upgrade", r)

# Negative control: a non-SWPL file at that path is never deleted.
t5_home = ROOT / "t5" / "data" / "com.termux" / "files" / "home"
t5_home.mkdir(parents=True, exist_ok=True)
t5_prefix = ROOT / "t5" / "data" / "com.termux" / "files" / "usr"
stale = make_stale(t5_home, "hello there")
r = run_install(extra_env={
    "HOME": str(t5_home),
    "PREFIX": str(t5_prefix),
    "TERMUX_VERSION": "0.118.0",
    "PATH": str(fakebin) + os.pathsep + env["PATH"],
}, unset=("SWPL_PREFIX",))
check(r.returncode == 0, "termux install beside foreign file succeeds", r)
check(stale.exists(), "non-SWPL ~/.local/bin/swpl is left untouched", r)

srv.shutdown()
shutil.rmtree(ROOT, ignore_errors=True)
if fails:
    print(f"INSTALL_TEST_FAILS {len(fails)}")
    sys.exit(1)
print("INSTALL_OK")
