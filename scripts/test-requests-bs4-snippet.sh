#!/usr/bin/env bash
# Regression for the canonical user snippet (examples/v07/
# requests_bs4_snippet.swpl): comma import + Session `with` +
# BeautifulSoup(text) against a LOCAL fixture server, with byte-exact
# PNG/PDF downloads through Response.content / file_write_bytes.
# Exercises `check`, `run`, and `build`+exec parity, then cmp()s the
# downloaded binaries against the served fixtures.
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
BIN="${1:-$ROOT/target/debug/swpl}"
PORT=18994
export SWPL_PATH="${SWPL_PATH:+$SWPL_PATH:}$ROOT/libraries/requests:$ROOT/libraries/rich:$ROOT/libraries/bs4:$ROOT/libraries/numpy:$ROOT/libraries/selenium:$ROOT/libraries/customtkinter:$ROOT/libraries/database:$ROOT/libraries/excel:$ROOT/libraries/pdf"
export SWPL_SNIPPET_URL="http://127.0.0.1:$PORT"
WWW="$(mktemp -d /tmp/opencode/swpl-snippet-www.XXXXXX)"
cleanup() {
  kill "${SERVER_PID:-}" 2>/dev/null || true
  rm -rf "$WWW" snippet_out.png snippet_out.pdf snippet_run.png snippet_run.pdf
}
trap cleanup EXIT

python3 - "$WWW" <<'EOF'
import sys, random
root = sys.argv[1]
open(root + "/index.html", "w").write(
    "<html><head><title>Snippet Title</title></head>"
    "<body><p class=\"x\">Para from localhost</p></body></html>")
# Binary fixtures with NULs and every byte value: byte identity is the
# whole point (text APIs would lossy-decode these).
rng = random.Random(20261212)
open(root + "/img.png", "wb").write(bytes(rng.randrange(256) for _ in range(4096)))
open(root + "/doc.pdf", "wb").write(b"%PDF-1.4 fake\n" + bytes(range(256)) * 4)
EOF

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$WWW" >/dev/null 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 50); do
  if python3 -c "import socket; s=socket.socket(); s.settimeout(0.2); s.connect(('127.0.0.1', $PORT)); s.close()" 2>/dev/null; then
    break
  fi
  sleep 0.1
done

EXAMPLE=examples/v07/requests_bs4_snippet.swpl

"$BIN" check "$EXAMPLE" >/dev/null
echo "snippet: check OK"

RUN_OUT="$("$BIN" run "$EXAMPLE" 2>/dev/null)"
printf '%s\n' "$RUN_OUT" | grep -q 'title=Snippet Title'
printf '%s\n' "$RUN_OUT" | grep -q 'para=Para from localhost'
printf '%s\n' "$RUN_OUT" | grep -q 'SNIPPET_OK'
cmp snippet_out.png "$WWW/img.png"
cmp snippet_out.pdf "$WWW/doc.pdf"
mv snippet_out.png snippet_run.png
mv snippet_out.pdf snippet_run.pdf
echo "snippet: run OK (byte-identical PNG/PDF)"

"$BIN" build "$EXAMPLE" >/dev/null
BUILD_OUT="$(./examples/v07/build/requests_bs4_snippet 2>/dev/null)"
printf '%s\n' "$BUILD_OUT" | grep -q 'title=Snippet Title'
printf '%s\n' "$BUILD_OUT" | grep -q 'SNIPPET_OK'
cmp snippet_out.png "$WWW/img.png"
cmp snippet_out.pdf "$WWW/doc.pdf"
cmp snippet_out.png snippet_run.png
cmp snippet_out.pdf snippet_run.pdf
echo "snippet: build parity OK (byte-identical PNG/PDF)"
echo "REQUESTS_BS4_SNIPPET_OK"
