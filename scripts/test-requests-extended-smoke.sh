#!/usr/bin/env bash
# Live smoke for examples/v07/requests_extended.swpl: serves a Python
# echo server on 127.0.0.1:18942 (GET -> "echo-ok", POST -> request
# body echoed back) and runs the built binary against it. The POST leg
# proves real multipart/form-data encoding (files= plus form fields).
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:?usage: test-requests-extended-smoke.sh PATH_TO_NATIVE_BINARY}"
cd "$ROOT"
python3 - << 'PY' &
import http.server

class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, fmt, *args):
        pass
    def _send(self, body):
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        self._send(b"echo-ok")
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length) if length else b""
        ctype = self.headers.get("Content-Type", "")
        echo = ("content-type: " + ctype + "\n").encode() + body
        self._send(echo)

server = http.server.ThreadingHTTPServer(("127.0.0.1", 18942), Handler)
server.daemon_threads = True
server.serve_forever()
PY
SERVER_PID=$!
cleanup() {
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
}
trap cleanup EXIT
sleep 0.5
"$ROOT/$BINARY"
echo "test-requests-extended-smoke: all checks passed"
