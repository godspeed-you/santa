#!/bin/sh
# Adopted from the independent review of v0.1.1-rc.1 (NF-5); asserting in both modes.
# Reviewer probe (v0.1.1 independent review): an already-opened directory is
# moved OUT of the published root, a file is placed into it while it is
# outside, then both are moved back. x.txt exists in generic/mv ONLY while mv
# is outside the root, so a 200 with body NEVER-INSIDE means a file was
# served whose location was outside the root when it was opened.
#   moved-dir-probe.sh <santa-binary> <seconds>     (needs docker for the fallback mode)
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); secs=${2:-20}
SRC=$(cd "$(dirname "$0")/.." && pwd); SANTA_IMAGES_LOCK=$SRC/tests/images.lock; . "$SRC/tests/lib/images.sh"
W=$(mktemp -d /tmp/santa-mv.XXXXXX); SP=; MUT=; C=santa-mv-$$
trap 'st=$?; [ -z "$SP$MUT" ] || kill $SP $MUT 2>/dev/null; docker rm -f $C >/dev/null 2>&1; rm -rf "$W"; exit $st' EXIT
echo "# binary $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64); host $(uname -r)"
mkenv() {
  rm -rf "$W/pub" "$W/outside"; mkdir -p "$W/pub/generic/mv" "$W/outside"
  echo inside > "$W/pub/generic/mv/a.txt"; echo NEVER-INSIDE > "$W/outside/staged.txt"; chmod -R a+rX "$W"
}
mutate() {
  ( cd "$W" && exec python3 -I -c '
import os
while True:
    try:
        os.rename("pub/generic/mv", "outside/mv"); os.rename("outside/staged.txt", "outside/mv/x.txt")
        os.rename("outside/mv/x.txt", "outside/staged.txt"); os.rename("outside/mv", "pub/generic/mv")
    except OSError:
        pass' ) & MUT=$!
}
clients() { python3 -I - "$1" "$secs" <<'PY'
import sys, http.client, threading, time, collections, json
port, secs = int(sys.argv[1]), float(sys.argv[2]); c = collections.Counter(); lock = threading.Lock(); end = time.time() + secs
def run():
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    while time.time() < end:
        try:
            conn.request("GET", "/generic/mv/x.txt"); r = conn.getresponse(); b = r.read(); k = f"{r.status}:{b.strip().decode(errors='replace')[:20]}"
        except Exception:
            k = "conn-error"; conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        with lock: c[k] += 1
ts = [threading.Thread(target=run) for _ in range(8)]
[t.start() for t in ts]; [t.join() for t in ts]
print(json.dumps(dict(c)))
PY
}
fails=0
port() { python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
# openat2 mode (host)
mkenv; p=$(port)
printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' "$W" "$p" > "$W/s.toml"
"$bin" serve --config "$W/s.toml" 2> "$W/serve.log" & SP=$!
until curl -fsS -o /dev/null "http://127.0.0.1:$p/healthz" 2>/dev/null; do kill -0 $SP || exit 1; sleep 0.1; done
echo "openat2 mode: $(grep -o '"containment":"[^"]*"' "$W/serve.log")"
mutate; r=$(clients $p); echo "openat2 mode results: $r"; kill $MUT; wait $MUT 2>/dev/null || true; MUT=
case $r in *NEVER-INSIDE*) echo "FAIL: openat2 mode served a file that was never inside the root"; fails=$((fails + 1));; esac
kill $SP; wait $SP 2>/dev/null || true; SP=
# fallback mode (container, seccomp openat2 -> ENOSYS)
mkenv; p=$(port)
printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["0.0.0.0:8080"]\nallow_writable_root = true\n' "$W" > "$W/s.toml"
docker run -d --name $C --security-opt seccomp="$SRC/tests/review/seccomp-no-openat2.json" -p "127.0.0.1:$p:8080" -v "$W:$W" -v "$bin:/santa:ro" "$(image_ref debian:13)" /santa serve --config "$W/s.toml" >/dev/null
until curl -fsS -o /dev/null "http://127.0.0.1:$p/healthz" 2>/dev/null; do sleep 0.1; done
echo "fallback mode: $(docker logs $C 2>&1 | grep -o '"containment":"[^"]*","completion_check":"[^"]*"')"
mutate; r=$(clients $p); echo "fallback mode results: $r"; kill $MUT; wait $MUT 2>/dev/null || true; MUT=
case $r in *NEVER-INSIDE*) echo "FAIL: fallback mode served a file that was never inside the root"; fails=$((fails + 1));; esac
[ $fails -eq 0 ] && echo "moved-directory probe: PASS (no file served that was never inside the root, both modes)" || { echo "moved-directory probe: FAIL"; exit 1; }
