#!/usr/bin/env bash
# Keep-alive connection-reuse proof for examples/v07/http_keepalive_probe.swpl:
# a server (port 18993) that keeps one HTTP/1.1 connection open for
# sequential requests and counts accepted connections. The client must
# serve all 3 GETs over exactly 1 TCP connection (TOTAL_CONNECTIONS=1);
# before the runtime pool, this was 3 connections (the facebook_comments
# per-page-connection bottleneck). Usage: test-http-keepalive-smoke.sh BINARY
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:?usage: test-http-keepalive-smoke.sh PATH_TO_NATIVE_BINARY}"
case "$BINARY" in
  /*) BIN="$BINARY" ;;
  *) BIN="$ROOT/$BINARY" ;;
esac
cd "$ROOT"
python3 -c 'import socket, sys
s=socket.socket()
s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
s.bind(("127.0.0.1",18993))
s.listen(5)
s.settimeout(15)
conns=0
try:
    while True:
        c,_=s.accept()
        conns+=1
        stream=c.makefile("rb")
        while True:
            line=stream.readline()
            if not line:
                break
            headers={}
            while True:
                raw=stream.readline()
                if raw in (b"\r\n",b"\n",b""):
                    break
                key,value=raw.decode("ascii").split(":",1)
                headers[key.lower()]=value.strip()
            length=int(headers.get("content-length","0"))
            if length:
                stream.read(length)
            payload=b"hello-keep-alive"
            c.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: "+str(len(payload)).encode()+b"\r\nConnection: keep-alive\r\n\r\n"+payload)
        c.close()
except socket.timeout:
    pass
print(f"TOTAL_CONNECTIONS={conns}")
sys.exit(0 if conns==1 else 1)' > /tmp/opencode/keepalive-server.log 2>&1 &
SERVER_PID=$!
cleanup() {
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
}
trap cleanup EXIT
sleep 0.5
"$BIN"
wait "$SERVER_PID"
SERVER_RC=$?
trap - EXIT
cat /tmp/opencode/keepalive-server.log
grep -q "TOTAL_CONNECTIONS=1" /tmp/opencode/keepalive-server.log
test "$SERVER_RC" -eq 0
echo "http keep-alive reuse ok (3 requests, 1 connection)"
