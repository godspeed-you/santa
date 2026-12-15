#!/usr/bin/env python3
"""Hold N unauthenticated TCP connections to the mTLS port (re-opened every 8 s),
then time a local Unix-socket admin request via the santa CLI."""
import socket, subprocess, sys, time, json, threading
host, port, n, cli, sock = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5]
stop = False
def holder():
    while not stop:
        s = socket.create_connection((host, port)); time.sleep(9.5); s.close()
ts = [threading.Thread(target=holder, daemon=True) for _ in range(n)]
for t in ts: t.start()
time.sleep(1)
t0 = time.time()
try:
    p = subprocess.run([cli, "--socket", sock, "--json", "status"], capture_output=True, timeout=40)
    res = f"exit {p.returncode}"
except subprocess.TimeoutExpired:
    res = "TIMEOUT after 40 s"
print(json.dumps({"test": "mgmt-preauth-exhaustion", "unauthenticated_tcp_holders": n, "local_admin_status": res, "elapsed_s": round(time.time()-t0, 1)}))
stop = True
