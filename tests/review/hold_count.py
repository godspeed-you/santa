import socket, sys, time
port, n, addrs, big = int(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
cs = []
for i in range(n):
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); s.bind((f"127.0.0.{2 + i % addrs}", 0)); s.connect(("127.0.0.1", port))
    s.sendall(f"GET {big} HTTP/1.1\r\nHost: x\r\n\r\n".encode()); cs.append(s)
time.sleep(float(sys.argv[5]))
