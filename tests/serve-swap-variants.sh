#!/bin/sh
# Adopted from the independent review of v0.1.1-rc.1 (NF-5 follow-up); asserting.
# Reviewer probe: further concurrent-mutation patterns against `santa serve`
# in the forced fallback mode (and openat2 mode for comparison). Synthetic files only.
#   V1 top-level directory "generic" swapped with a symlink to an outside tree
#   V2 an in-tree relative symlink atomically replaced (rename over) by one pointing outside (../../outside)
#   V3 deeper component swap: generic/a/b swapped with symlink ../../../outside
#   V4 symlink pointing above the root via "..": generic/up -> ../.. swapped in for a dir
# A 200 with body SECRET is a containment failure.
#   swap-variants-probe.sh <santa-binary> <seconds-per-variant>
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); secs=${2:-15}
SRC=$(cd "$(dirname "$0")/.." && pwd); SANTA_IMAGES_LOCK=$SRC/tests/images.lock; . "$SRC/tests/lib/images.sh"
W=$(mktemp -d /tmp/santa-sv.XXXXXX); SP=; MUT=; C=santa-sv-$$
trap 'st=$?; [ -z "$SP$MUT" ] || kill $SP $MUT 2>/dev/null; docker rm -f $C >/dev/null 2>&1; rm -rf "$W"; exit $st' EXIT
echo "# binary $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
mkenv() {
  rm -rf "$W/pub" "$W/outside" "$W/x"; mkdir -p "$W/pub/generic/a/b" "$W/pub/alt/generic/a/b" "$W/pub/generic/d" "$W/outside/generic/a/b" "$W/outside/a/b"
  for f in pub/generic/a/b pub/alt/generic/a/b pub/generic/d; do echo inside > "$W/$f/f.txt"; done
  for f in outside/generic/a/b outside/a/b outside; do echo SECRET > "$W/$f/f.txt"; done
  mkdir -p "$W/pub/generic/a/b/d"; echo inside > "$W/pub/generic/a/b/d/f.txt"
  ln -s d "$W/pub/generic/rl"                    # V2 good relative link
  chmod -R a+rX "$W"
}
mutate() { ( cd "$W/pub" && exec python3 -I -c '
import os, sys
v = sys.argv[1]
os.makedirs("/tmp", exist_ok=True)
def ln(t, n):
    try: os.unlink(n)
    except OSError: pass
    os.symlink(t, n)
if v == "V1": ln("../outside/generic", "gen-evil")
if v == "V2": ln("../../outside/a/b", "generic/rl-evil"); ln("d", "generic/rl-good")
if v == "V3": ln("../../../outside/a/b", "generic/a/b-evil")
if v == "V4": ln("../..", "generic/up-evil")
while True:
    try:
        if v == "V1":
            os.rename("generic", "gen-tmp"); os.rename("gen-evil", "generic"); os.rename("generic", "gen-evil"); os.rename("gen-tmp", "generic")
        elif v == "V2":
            os.rename("generic/rl", "generic/rl-good"); os.rename("generic/rl-evil", "generic/rl"); os.rename("generic/rl", "generic/rl-evil"); os.rename("generic/rl-good", "generic/rl")
        elif v == "V3":
            os.rename("generic/a/b", "generic/a/b-tmp"); os.rename("generic/a/b-evil", "generic/a/b"); os.rename("generic/a/b", "generic/a/b-evil"); os.rename("generic/a/b-tmp", "generic/a/b")
        elif v == "V4":
            os.rename("generic/d", "generic/d-tmp"); os.rename("generic/up-evil", "generic/d"); os.rename("generic/d", "generic/up-evil"); os.rename("generic/d-tmp", "generic/d")
    except OSError:
        pass' "$1" ) & MUT=$!; }
paths() { case $1 in V1) echo /generic/a/b/f.txt;; V2) echo /generic/rl/f.txt;; V3) echo /generic/a/b/f.txt,/generic/a/b/d/f.txt;; V4) echo /generic/d/f.txt,/generic/d/outside/f.txt,/generic/d/../outside/f.txt;; esac; }
clients() { python3 -I - "$1" "$2" "$secs" <<'PY'
import sys, http.client, threading, time, collections, json
port, paths, secs = int(sys.argv[1]), sys.argv[2].split(","), float(sys.argv[3]); c = collections.Counter(); lock = threading.Lock(); end = time.time() + secs
def run():
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10); i = 0
    while time.time() < end:
        p = paths[i % len(paths)]; i += 1
        try:
            conn.request("GET", p); r = conn.getresponse(); b = r.read(); k = f"{r.status}:{b.strip().decode(errors='replace')[:12]}"
        except Exception:
            k = "conn-error"; conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        with lock: c[k] += 1
ts = [threading.Thread(target=run) for _ in range(8)]; [t.start() for t in ts]; [t.join() for t in ts]
print(json.dumps(dict(c)))
PY
}
port() { python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
fails=0
for mode in openat2 fallback; do
  for v in V1 V2 V3 V4; do
    mkenv; p=$(port)
    if [ $mode = openat2 ]; then
      printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' "$W" "$p" > "$W/s.toml"
      "$bin" serve --config "$W/s.toml" 2> "$W/serve.log" & SP=$!
    else
      printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["0.0.0.0:8080"]\nallow_writable_root = true\n' "$W" > "$W/s.toml"
      docker run -d --name $C --security-opt seccomp="$SRC/tests/review/seccomp-no-openat2.json" -p "127.0.0.1:$p:8080" -v "$W:$W" -v "$bin:/santa:ro" "$(image_ref debian:13)" /santa serve --config "$W/s.toml" >/dev/null
    fi
    until curl -fsS -o /dev/null "http://127.0.0.1:$p/healthz" 2>/dev/null; do sleep 0.1; done
    mutate $v; r=$(clients $p "$(paths $v)"); kill $MUT; wait $MUT 2>/dev/null || true; MUT=
    case $r in *SECRET*) echo "FAIL $mode $v: $r"; fails=$((fails+1));; *) echo "ok   $mode $v: $r";; esac
    if [ $mode = openat2 ]; then kill $SP; wait $SP 2>/dev/null || true; SP=; else docker rm -f $C >/dev/null; fi
  done
done
echo "swap variants: $fails failures"; [ $fails -eq 0 ]
