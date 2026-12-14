#!/usr/bin/env python3
"""DEFLATE / ZIP_DEFLATED interop pin: SWPL <-> CPython, both ways.

Verifies, against the system CPython zlib/zipfile:
  * SWPL `zlib_compress`/`zlib_deflate` output decompresses in CPython
    (zlib-wrapped and raw RFC 1951 forms).
  * SWPL `zlib_decompress`/`zlib_inflate` reads CPython streams at
    compression levels 0, 1, 6 and 9 (stored, fixed and dynamic blocks).
  * A ZIP_DEFLATED archive written by SWPL `zipfile` passes CPython
    `testzip()`, carries method 8 on every entry, and reads back equal.
  * SWPL `zipfile` reads CPython ZIP_DEFLATED archives at levels
    0, 1, 6 and 9 byte-for-byte.

Datasets cover empty, 1-byte, small text, all-byte-values, highly
repetitive (>32 KiB window), patterned and incompressible random data.

Requires a built compiler at target/debug/swpl (check-all.sh builds
first). Exits non-zero on any mismatch.
"""

import json
import pathlib
import random
import subprocess
import sys
import tempfile
import zipfile
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[1]
SWPL = ROOT / "target" / "debug" / "swpl"
LEVELS = [0, 1, 6, 9]

rng = random.Random(20261214)
DATASETS = {
    "empty": b"",
    "one": b"A",
    "hello": b"Hello, World! " * 20,
    "range": bytes(range(256)) * 4,
    "repeat": b"The quick brown fox jumps over the lazy dog. " * 1600,
    "pattern": bytes((i * 37 + 11) % 256 for i in range(70000)),
    "random": bytes(rng.getrandbits(8) for _ in range(50000)),
}
ENTRY_SRC = {
    "empty.txt": "empty.bin",
    "one.bin": "one.bin",
    "hello.txt": "hello.bin",
    "repeat.txt": "repeat.bin",
    "pattern.bin": "pattern.bin",
    "random.bin": "random.bin",
    "range.bin": "range.bin",
}
ZIP_NAMES = list(ENTRY_SRC)
failures = []
passes = 0


def check(name, ok, detail=""):
    global passes
    if ok:
        passes += 1
    else:
        failures.append(f"{name} {detail}".strip())
        print(f"FAIL: {name} {detail}")


def q(path):
    return json.dumps(str(path))


def run_swpl(src_path, work, label):
    r = subprocess.run(
        [str(SWPL), "run", str(src_path)],
        capture_output=True, text=True, cwd=str(work), timeout=600,
    )
    check(f"swpl {label}", r.returncode == 0,
          f"rc={r.returncode} out={r.stdout[:500]!r} err={r.stderr[:1000]!r}")
    return r.returncode == 0


def main():
    if not SWPL.exists():
        print(f"error: {SWPL} not built; run `cargo build --workspace` first",
              file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="swpl-zlib-zip-") as td:
        work = pathlib.Path(td)

        for name, data in DATASETS.items():
            (work / f"{name}.bin").write_bytes(data)
            for level in LEVELS:
                (work / f"{name}.pyz{level}").write_bytes(zlib.compress(data, level))
                co = zlib.compressobj(level, zlib.DEFLATED, -15)
                (work / f"{name}.pyraw{level}").write_bytes(
                    co.compress(data) + co.flush())

        # SWPL: compress/deflate every dataset; decompress/inflate CPython's.
        lines = [
            "from zlib import zlib_compress, zlib_decompress, zlib_deflate, zlib_inflate",
            "fn main() {",
        ]
        for i, name in enumerate(DATASETS):
            lines.append(f"    var data{i}: List<int> = file_read_bytes({q(work / (name + '.bin'))});")
            lines.append(f"    assert(file_write_bytes({q(work / (name + '.swplz'))}, zlib_compress(data{i})));")
            lines.append(f"    assert(file_write_bytes({q(work / (name + '.swplraw'))}, zlib_deflate(data{i})));")
        idx = 0
        for name in DATASETS:
            for level in LEVELS:
                lines.append(f"    var cz{idx}: List<int> = file_read_bytes({q(work / f'{name}.pyz{level}')});")
                lines.append(f"    assert(file_write_bytes({q(work / f'{name}.swpl_frompyz{level}')}, zlib_decompress(cz{idx})));")
                lines.append(f"    var cr{idx}: List<int> = file_read_bytes({q(work / f'{name}.pyraw{level}')});")
                lines.append(f"    assert(file_write_bytes({q(work / f'{name}.swpl_frompyraw{level}')}, zlib_inflate(cr{idx})));")
                idx += 1
        lines.append('    print("ZLIB_OK");')
        lines.append("}")
        zlib_src = work / "zlib_probe.swpl"
        zlib_src.write_text("\n".join(lines) + "\n")

        # SWPL: write a ZIP_DEFLATED archive.
        swpl_zip = work / "swpl_deflated.zip"
        zlines = [
            "from zipfile import ZipFile, ZIP_DEFLATED",
            "fn main() {",
            f"    var z: ZipFile = ZipFile({q(swpl_zip)}, \"w\", ZIP_DEFLATED);",
        ]
        for entry in ZIP_NAMES:
            zlines.append(
                f"    z.write({q(entry)}, file_read_bytes({q(work / ENTRY_SRC[entry])}));")
        zlines.append("    assert(z.close());")
        zlines.append('    print("SWPL_ZIP_OK");')
        zlines.append("}")
        zip_write_src = work / "zip_write_probe.swpl"
        zip_write_src.write_text("\n".join(zlines) + "\n")

        # CPython: ZIP_DEFLATED archives at every level; SWPL reads them.
        rlines = ["from zipfile import ZipFile", "fn main() {"]
        for ridx, level in enumerate(LEVELS):
            zp = work / f"py_deflated_l{level}.zip"
            with zipfile.ZipFile(zp, "w", compression=zipfile.ZIP_DEFLATED,
                                 compresslevel=level) as zf:
                for entry in ZIP_NAMES:
                    zf.writestr(entry, DATASETS[ENTRY_SRC[entry][:-4]])
            rlines.append(f"    var z{ridx}: ZipFile = ZipFile({q(zp)}, \"r\");")
            for entry in ZIP_NAMES:
                rlines.append(
                    f"    assert(file_write_bytes({q(work / f'pyzip_l{level}_{entry}')}, z{ridx}.read({q(entry)})));")
        rlines.append('    print("SWPL_READ_OK");')
        rlines.append("}")
        zip_read_src = work / "zip_read_probe.swpl"
        zip_read_src.write_text("\n".join(rlines) + "\n")

        ok = run_swpl(zlib_src, work, "zlib interop program")
        okz = run_swpl(zip_write_src, work, "zip write program")
        okr = run_swpl(zip_read_src, work, "zip read program")

        if ok:
            for name, data in DATASETS.items():
                comp = (work / f"{name}.swplz").read_bytes()
                try:
                    check(f"CPython decompress SWPL zlib {name}",
                          zlib.decompress(comp) == data)
                except Exception as e:  # noqa: BLE001
                    check(f"CPython decompress SWPL zlib {name}", False, repr(e))
                raw = (work / f"{name}.swplraw").read_bytes()
                try:
                    check(f"CPython inflate SWPL raw {name}",
                          zlib.decompress(raw, wbits=-15) == data)
                except Exception as e:  # noqa: BLE001
                    check(f"CPython inflate SWPL raw {name}", False, repr(e))
                for level in LEVELS:
                    check(f"SWPL decompress CPython lvl{level} {name}",
                          (work / f"{name}.swpl_frompyz{level}").read_bytes() == data)
                    check(f"SWPL inflate CPython raw lvl{level} {name}",
                          (work / f"{name}.swpl_frompyraw{level}").read_bytes() == data)

        if okz:
            try:
                with zipfile.ZipFile(swpl_zip) as zf:
                    check("CPython testzip SWPL zip", zf.testzip() is None)
                    check("SWPL zip entry order", zf.namelist() == ZIP_NAMES,
                          str(zf.namelist()))
                    check("SWPL zip methods DEFLATED",
                          all(i.compress_type == zipfile.ZIP_DEFLATED
                              for i in zf.infolist()))
                    for entry in ZIP_NAMES:
                        check(f"CPython reads SWPL zip {entry}",
                              zf.read(entry) == DATASETS[ENTRY_SRC[entry][:-4]])
            except Exception as e:  # noqa: BLE001
                check("CPython reads SWPL zip", False, repr(e))

        if okr:
            for level in LEVELS:
                for entry in ZIP_NAMES:
                    check(f"SWPL reads CPython zip lvl{level} {entry}",
                          (work / f"pyzip_l{level}_{entry}").read_bytes()
                          == DATASETS[ENTRY_SRC[entry][:-4]])

    print(f"zlib/zip interop: {passes} passed, {len(failures)} failed")
    for f in failures:
        print(" -", f)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
