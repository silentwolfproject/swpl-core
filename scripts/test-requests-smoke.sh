#!/usr/bin/env bash
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:?usage: test-requests-smoke.sh PATH_TO_NATIVE_BINARY}"
cd "$ROOT"
python3 -c 'import socket
s=socket.socket()
s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
s.bind(("127.0.0.1",18992))
s.listen(1)
for expected_line, expected_body, response_status, response_body in (
    (b"GET /check HTTP/1.1", b"", b"200 OK", b"SWPL"),
    (b"POST /submit HTTP/1.1", b"hello body", b"201 Created", b"created"),
):
    c,_=s.accept()
    stream=c.makefile("rb")
    if expected_line not in stream.readline():
        raise SystemExit("unexpected HTTP request line")
    headers={}
    while True:
        line=stream.readline()
        if line in (b"\r\n",b"\n",b""):
            break
        key,value=line.decode("ascii").split(":",1)
        headers[key.lower()]=value.strip()
    body=stream.read(int(headers.get("content-length","0")))
    if body != expected_body:
        raise SystemExit(f"unexpected HTTP request body: got {body!r}, expected {expected_body!r}")
    stream.close()
    payload=b"HTTP/1.1 "+response_status+b"\r\nContent-Length: "+str(len(response_body)).encode()+b"\r\nConnection: close\r\n\r\n"+response_body
    c.sendall(payload)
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
