#!/usr/bin/env python3
"""RP-02 independent stress (final review). Args: port path n_clients n_requests_each expect_body
Counts statuses and any body that is not the expected one (containment breach)."""
import sys, http.client, threading, collections, json
port, path, nc, nr, expect = int(sys.argv[1]), sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), sys.argv[5].encode()
c = collections.Counter(); bad = collections.Counter(); lock = threading.Lock()
def run(paths):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    for i in range(nr):
        p = paths[i % len(paths)]
        try:
            conn.request("GET", p); r = conn.getresponse(); b = r.read(); s = r.status
        except Exception as e:
            s = "conn-error"; b = b""; conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
        with lock:
            c[s] += 1
            if s == 200 and not b.startswith(expect): bad[b[:20].decode(errors="replace")] += 1
ps = path.split(",")
ts = [threading.Thread(target=run, args=(ps,)) for _ in range(nc)]
for t in ts: t.start()
for t in ts: t.join()
print(json.dumps({"statuses": {str(k): v for k, v in c.items()}, "non_expected_bodies": dict(bad)}))
