#!/usr/bin/env bash
set -eu
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMPDIR_TLS="$(mktemp -d)"
SERVER_PID=""
cleanup() {
  if [ -n "$SERVER_PID" ]; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -f "$TMPDIR_TLS/ca.pem" "$TMPDIR_TLS/key.pem"
  rmdir "$TMPDIR_TLS"
}
trap cleanup EXIT
openssl req -x509 -newkey rsa:2048 -nodes -days 1 \
  -keyout "$TMPDIR_TLS/key.pem" -out "$TMPDIR_TLS/ca.pem" \
  -subj '/CN=127.0.0.1' -addext 'subjectAltName=IP:127.0.0.1'
SWPL_TLS_CERT="$TMPDIR_TLS/ca.pem" SWPL_TLS_KEY="$TMPDIR_TLS/key.pem" python3 -c 'import os,socket,ssl
context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(os.environ["SWPL_TLS_CERT"],os.environ["SWPL_TLS_KEY"])
listener=socket.socket()
listener.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
listener.bind(("0.0.0.0",18992))
listener.listen(2)
for _ in range(2):
    client,_=listener.accept()
    try:
        secure=context.wrap_socket(client,server_side=True)
        secure.recv(8192)
        secure.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nSWPL")
        secure.unwrap().close()
    except ssl.SSLError:
        client.close()
listener.close()' &
SERVER_PID=$!
sleep 0.5
SWPL_TLS_TEST_CA="$TMPDIR_TLS/ca.pem" "$ROOT/examples/v07/build/http_tls_smoke"
SWPL_TLS_TEST_CA="$TMPDIR_TLS/ca.pem" "$ROOT/examples/v07/build/http_tls_reject"
