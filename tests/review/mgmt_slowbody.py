#!/usr/bin/env python3
"""Reader-scoped mTLS clients send POST bodies 1 byte / 5 s; time a local admin request."""
import socket, ssl, subprocess, sys, time, json, threading
host, port, n, cli, sock, tls = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5], sys.argv[6]
ctx = ssl.create_default_context(cafile=f"{tls}/ca.pem"); ctx.load_cert_chain(f"{tls}/reader.pem", f"{tls}/reader.key")
conns = []
for _ in range(n):
    s = ctx.wrap_socket(socket.create_connection((host, port)), server_hostname="localhost")
    s.sendall(b"POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 1000000\r\n\r\n")
    conns.append(s)
def drip():
    for _ in range(20):
        for s in conns:
            try: s.sendall(b" ")
            except Exception: pass
        time.sleep(5)
threading.Thread(target=drip, daemon=True).start()
time.sleep(1); t0 = time.time()
try:
    p = subprocess.run([cli, "--socket", sock, "--json", "status"], capture_output=True, timeout=60); res = f"exit {p.returncode}"
except subprocess.TimeoutExpired:
    res = "TIMEOUT after 60 s"
print(json.dumps({"test": "mgmt-reader-slow-body", "reader_connections": n, "local_admin_status": res, "elapsed_s": round(time.time()-t0, 1)}))
