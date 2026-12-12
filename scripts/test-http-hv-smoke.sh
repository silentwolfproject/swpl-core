#!/usr/bin/env bash
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:?usage: test-http-hv-smoke.sh PATH_TO_NATIVE_BINARY}"
python3 -c 'import socket
s=socket.socket()
s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
s.bind(("127.0.0.1",18992))
s.listen(1)
for expected, expected_body, expected_header in ((b"GET /check HTTP/1.1", b"", None), (b"GET /check HTTP/1.1", b"", None), (b"POST /submit HTTP/1.1", b"hi", b"x-probe")):
    c,_=s.accept()
    stream=c.makefile("rb")
    if expected not in stream.readline():
        raise SystemExit("unexpected HTTP request line")
    headers={}
    while True:
        line=stream.readline()
        if line in (b"\r\n",b"\n",b""):
            break
        key,value=line.decode("ascii").split(":",1)
        headers[key.lower()]=value.strip()
    if expected_header is not None and headers.get(expected_header.decode()) != "hv":
        raise SystemExit(f"missing custom header: {headers!r}")
    body=stream.read(int(headers.get("content-length","0") or 0))
    if body != expected_body:
        raise SystemExit(f"unexpected HTTP request body: got {body!r}, expected {expected_body!r}")
    stream.close()
    c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nSWPL")
    c.close()
s.close()' &
SERVER_PID=$!
cleanup() {
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
}
trap cleanup EXIT
sleep 0.5
"$ROOT/$BINARY"
