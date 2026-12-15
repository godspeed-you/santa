#!/usr/bin/env python3
"""Adversarial probes against a running `santa serve` (independent review)."""
import socket, sys, time, json
host, port = sys.argv[1], int(sys.argv[2])
def req(raw, timeout=5):
    s = socket.create_connection((host, port), timeout=timeout)
    s.sendall(raw.encode() if isinstance(raw, str) else raw)
    data = b""
    try:
        while True:
            c = s.recv(65536)
            if not c: break
            data += c
            if len(data) > 4096: break
    except socket.timeout:
        pass
    s.close()
    line = data.split(b"\r\n", 1)[0].decode(errors="replace")
    return line, data
paths = sys.argv[3].split(",")
for p in paths:
    line, data = req(f"GET {p} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
    leak = b"secret-outside" in data or b"santa-inventory" in data.lower() or b"BEGIN PGP PRIVATE" in data
    print(json.dumps({"path": p, "status": line, "leak": leak}))
for m in ["PUT", "POST", "DELETE", "OPTIONS", "TRACE", "CONNECT"]:
    line, _ = req(f"{m} /keys HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    print(json.dumps({"method": m, "status": line}))
