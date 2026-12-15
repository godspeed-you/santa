#!/usr/bin/env python3
"""Connection-slot exhaustion probes (independent review). Args: host port bigpath n"""
import socket, sys, time, json
host, port, big, n = sys.argv[1], int(sys.argv[2]), sys.argv[3], int(sys.argv[4])
held = []
for i in range(n):
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
    s.connect((host, port))
    s.sendall(f"GET {big} HTTP/1.1\r\nHost: x\r\n\r\n".encode())
    s.recv(1024)            # read only the first bytes, then stop reading
    held.append(s)
t0 = time.time()
v = socket.create_connection((host, port), timeout=20)
v.sendall(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
try:
    r = v.recv(100); res = r.split(b"\r\n")[0].decode()
except socket.timeout:
    res = "TIMEOUT (no response in 20 s)"
print(json.dumps({"test": "slow-read", "slow_clients": n, "victim": res, "elapsed_s": round(time.time()-t0, 1)}))
for s in held: s.close()
time.sleep(1)
# Idle keep-alive: one completed request, then silence.
s = socket.create_connection((host, port))
s.sendall(b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n"); s.recv(1000)
t0 = time.time(); s.settimeout(90)
try:
    d = s.recv(10); closed = (d == b"")
except socket.timeout:
    closed = False
print(json.dumps({"test": "idle-keepalive", "closed_by_server": closed, "after_s": round(time.time()-t0, 1), "configured_idle_timeout_secs": 30}))
