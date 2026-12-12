#!/usr/bin/env bash
# WebSocket interop smoke for a built websocket_probe binary:
#   1. RFC 6455 accept-key vector (no network).
#   2. SWPL client <-> SWPL server (same binary, two processes).
#   3. Python websocket-client -> SWPL server (text, binary,
#      fragmented message reassembly, 200_000-byte binary, ping/pong)
#      -- skipped with a notice when websocket-client is unavailable.
#   4. SWPL client -> independent stdlib-only Python raw server.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:?usage: test-websocket-smoke.sh PATH_TO_WEBSOCKET_PROBE_BINARY}"
case "$BINARY" in
  /*) ;;
  *) BINARY="$ROOT/$BINARY" ;;
esac
FAILURES=0
note() { printf '\n== %s ==\n' "$1"; }
fail() { echo "FAIL: $1"; FAILURES=$((FAILURES + 1)); }

note "accept-key vector"
if timeout 10 "$BINARY" key; then echo "accept-key ok"; else fail "accept-key probe"; fi

note "SWPL client <-> SWPL server"
PORT=18931
timeout 30 "$BINARY" server "$PORT" > /tmp/swpl-ws-server.log 2>&1 &
SRV=$!
sleep 1
if timeout 20 "$BINARY" client "ws://127.0.0.1:$PORT/chat"; then echo "swpl<->swpl client ok"; else fail "swpl<->swpl client"; fi
wait "$SRV"; rc=$?
if [ "$rc" -eq 0 ]; then echo "swpl<->swpl server ok"; else fail "swpl<->swpl server (exit $rc)"; cat /tmp/swpl-ws-server.log; fi

note "Python websocket-client -> SWPL server"
if python3 -c 'import websocket' 2>/dev/null; then
  PORT=18932
  timeout 30 "$BINARY" server "$PORT" > /tmp/swpl-ws-server.log 2>&1 &
  SRV=$!
  sleep 1
  if timeout 25 python3 - "ws://127.0.0.1:$PORT/" <<'PY'
import sys, websocket
from websocket import ABNF
ws = websocket.create_connection(sys.argv[1], timeout=15)
ws.send("hello from python")
got = ws.recv()
print("py got:", got); assert got == "echo:hello from python", got
ws.send_binary(bytes([0, 255, 1, 65]))
data = ws.recv()
print("py got binary:", list(data)); assert list(data) == [0, 255, 1, 65]
# Fragmented text message must be reassembled by the SWPL server.
ws.send_frame(ABNF.create_frame("frag", opcode=ABNF.OPCODE_TEXT, fin=0))
ws.send_frame(ABNF.create_frame("mented", opcode=ABNF.OPCODE_CONT, fin=1))
got = ws.recv()
print("py frag got:", got); assert got == "echo:fragmented", got
big = bytes((i % 251) for i in range(200000))
ws.send_binary(big)
back = ws.recv()
print("py big len:", len(back), "match:", back == big); assert back == big
ws.ping(b"hi")
opcode, payload = ws.recv_data(control_frame=True)
print("py pong opcode:", opcode, "payload:", payload)
assert opcode == ABNF.OPCODE_PONG and payload == b"hi", (opcode, payload)
ws.close(status=1000, reason="bye from py")
print("py client ok")
PY
  then echo "python->swpl client ok"; else fail "python->swpl client"; fi
  wait "$SRV"; rc=$?
  if [ "$rc" -eq 0 ]; then echo "python->swpl server ok"; else fail "python->swpl server (exit $rc)"; cat /tmp/swpl-ws-server.log; fi
else
  echo "SKIP: python websocket-client not installed"
fi

note "SWPL client -> Python raw server (stdlib only)"
PORT=18933
timeout 30 python3 - "$PORT" <<'PY' > /tmp/swpl-ws-pyserver.log 2>&1 &
import sys, socket, hashlib, base64, struct
port = int(sys.argv[1])
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", port)); srv.listen(1)
conn, addr = srv.accept()
data = b""
while b"\r\n\r\n" not in data:
    chunk = conn.recv(4096)
    if not chunk: sys.exit(1)
    data += chunk
head, rest = data.split(b"\r\n\r\n", 1)
key = None
for line in head.decode().split("\r\n"):
    if line.lower().startswith("sec-websocket-key:"):
        key = line.split(":", 1)[1].strip()
accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
conn.sendall(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode())
buf = rest
def read_exact(n):
    global buf
    while len(buf) < n:
        chunk = conn.recv(65536)
        if not chunk: raise EOFError
        buf += chunk
    out, buf = buf[:n], buf[n:]
    return out
def send_frame(opcode, payload):
    hdr = bytes([0x80 | opcode]); l = len(payload)
    if l < 126: hdr += bytes([l])
    elif l < 65536: hdr += bytes([126]) + struct.pack("!H", l)
    else: hdr += bytes([127]) + struct.pack("!Q", l)
    conn.sendall(hdr + payload)
frag = b""; frag_op = None
while True:
    b0, b1 = read_exact(2)
    fin = b0 >> 7; op = b0 & 0x0f; masked = b1 >> 7; ln = b1 & 0x7f
    if ln == 126: ln = struct.unpack("!H", read_exact(2))[0]
    elif ln == 127: ln = struct.unpack("!Q", read_exact(8))[0]
    mask = read_exact(4) if masked else None
    payload = bytearray(read_exact(ln))
    if masked:
        for i in range(ln): payload[i] ^= mask[i % 4]
    payload = bytes(payload)
    if op == 9:
        send_frame(10, payload); continue
    if op == 8:
        send_frame(8, payload); break
    if op == 0:
        frag += payload
        if fin: payload, op = frag, frag_op; frag = b""; frag_op = None
        else: continue
    elif not fin:
        frag_op = op; frag = payload; continue
    if op == 2: send_frame(2, payload)
    elif op == 1: send_frame(1, ("echo:" + payload.decode()).encode())
conn.close(); srv.close()
print("py raw server ok", flush=True)
PY
SRV=$!
sleep 1
if timeout 20 "$BINARY" client "ws://127.0.0.1:$PORT/chat"; then echo "swpl->python client ok"; else fail "swpl->python client"; fi
wait "$SRV"; rc=$?
if [ "$rc" -eq 0 ]; then echo "swpl->python server ok"; else fail "swpl->python server (exit $rc)"; cat /tmp/swpl-ws-pyserver.log; fi

if [ "$FAILURES" -ne 0 ]; then
  echo "test-websocket-smoke: $FAILURES failure(s)"
  exit 1
fi
echo "test-websocket-smoke: all checks passed"
