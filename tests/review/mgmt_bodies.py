import socket, ssl, sys, time, json
host, port, tls = sys.argv[1], int(sys.argv[2]), sys.argv[3]
def conn(who):
    ctx = ssl.create_default_context(cafile=f"{tls}/ca.pem"); ctx.load_cert_chain(f"{tls}/{who}.pem", f"{tls}/{who}.key")
    return ctx.wrap_socket(socket.create_connection((host, port)), server_hostname="localhost")
# 1. reader POST with a declared 1 MB body, no body bytes sent: answered before the body?
s = conn("reader"); t0 = time.time(); s.settimeout(20)
s.sendall(b"POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 1000000\r\n\r\n")
r = s.recv(300).split(b"\r\n")[0].decode()
print(json.dumps({"test": "reader POST, body withheld", "response": r, "after_s": round(time.time()-t0, 1)}))
# 2. publisher slow JSON body (1 byte / 2 s) to an authorized route
s = conn("publisher"); t0 = time.time(); s.settimeout(90)
s.sendall(b"PUT /v1/repositories/tools/channels/stable/draft HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 100000\r\n\r\n")
r = b""
while time.time() - t0 < 80:
    try:
        s.sendall(b" "); s.settimeout(2); d = s.recv(300)
        if d: r = d; break
        else: r = b"closed"; break
    except socket.timeout:
        continue
    except OSError as e:
        r = str(e).encode(); break
print(json.dumps({"test": "publisher slow JSON body (1 B / 2 s)", "response": r.split(b"\r\n")[0].decode(), "after_s": round(time.time()-t0, 1)}))
