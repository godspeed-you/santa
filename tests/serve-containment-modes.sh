#!/bin/sh
# Containment under concurrent mutation in BOTH supported modes (MB-2 /
# gate M04): openat2(RESOLVE_BENEATH) on the host, and the canonical-path
# fallback forced in a container whose seccomp profile makes openat2 fail
# with ENOSYS (tests/review/seccomp-no-openat2.json). For each mode, against
# the exact binary:
#   * generic/swapdir is continuously swapped by rename(2) between an
#     in-tree directory (a.txt "inside") and a symlink to a directory outside
#     the published root (a.txt "SECRET"); four renamers run elsewhere;
#   * 8 clients request the swapped path and a channel-symlink path;
#   * then the moved-directory probe and swap variants V1-V4 of the
#     independent review (tests/serve-moved-dir-probe.sh, serve-swap-variants.sh);
#   * no response may ever carry outside content; statuses are only 200,
#     404 or 503; static escape probes are 404; RSS and descriptor counts of
#     the serving process stay bounded and return to the baseline.
#
#   tests/serve-containment-modes.sh <santa-binary> [requests-per-client]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); n=${2:-5000}
W=$(mktemp -d /tmp/santa-cm.XXXXXX); SP=; MUT=; C=santa-cm-$$
trap 'st=$?; [ -z "$SP$MUT" ] || kill $SP $MUT 2>/dev/null; docker rm -f $C >/dev/null 2>&1; rm -rf "$W"; exit $st' EXIT
echo "# binary $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64); host $(uname -m) $(uname -r)"
fails=0
# "<VmRSS KiB> <open descriptors>" of the serving process.
stat_host() { echo "$(awk '/^VmRSS/{print $2}' /proc/$SP/status) $(ls /proc/$SP/fd | wc -l)"; }
stat_docker() { docker exec $C sh -c 'echo "$(awk "/^VmRSS/{print \$2}" /proc/1/status) $(ls /proc/1/fd | wc -l)"'; }
probe() { # probe <port> <mode> <stat-cmd>
  port=$1; mode=$2; stat=$3
  b0=$($stat)
  # Static escape probes on the unmodified tree (before any mutation).
  for p in /generic/swaplink/a.txt /generic/escape-abs/a.txt /generic/%2e%2e/outside/a.txt /generic/../outside/a.txt /.generations/generic/r/c/g1/files/a.txt; do
    s=$(curl -s -o "$W/body" -w '%{http_code}' --path-as-is "http://127.0.0.1:$port$p")
    if [ "$s" = 404 ] && ! grep -q SECRET "$W/body"; then :; else echo "  $mode: FAIL probe $p -> $s"; fails=$((fails + 1)); fi
  done
  ( cd "$W" && python3 -I - <<'PY' ) & MUT=$!
import os, threading
pub = "pub/generic"
def swap():
    while True:
        try:
            os.rename(f"{pub}/swapdir", f"{pub}/swaptmp"); os.rename(f"{pub}/swaplink", f"{pub}/swapdir"); os.rename(f"{pub}/swaptmp", f"{pub}/swaplink")
        except OSError:
            pass
def churn(i):
    d = f"churn{i}"; os.makedirs(d, exist_ok=True); open(f"{d}/x", "w").close()
    while True:
        os.rename(f"{d}/x", f"{d}/y"); os.rename(f"{d}/y", f"{d}/x")
for t in [threading.Thread(target=swap, daemon=True)] + [threading.Thread(target=churn, args=(i,), daemon=True) for i in range(4)]:
    t.start()
threading.Event().wait()
PY
  r=$(python3 -I "$here/tests/review/race_stress.py" "$port" /generic/swapdir/a.txt,/generic/r/c/files/a.txt,/generic/swaplink/a.txt 8 "$n" inside)
  kill $MUT; wait $MUT 2>/dev/null || true; MUT=
  echo "  $mode: $r"
  python3 -I - "$r" "$mode" <<'PY' || fails=$((fails + 1))
import json, sys
r = json.loads(sys.argv[1]); mode = sys.argv[2]
bad = []
if r["non_expected_bodies"]: bad.append(f"outside or unexpected content served: {r['non_expected_bodies']}")
if set(r["statuses"]) - {"200", "404", "503"}: bad.append(f"unexpected statuses {r['statuses']}")
if r["statuses"].get("200", 0) == 0: bad.append("no successful response at all")
print(f"  {mode}: " + ("FAIL " + "; ".join(bad) if bad else "PASS no outside content, statuses within 200/404/503"))
sys.exit(1 if bad else 0)
PY
  sleep 2; b1=$($stat)
  echo "  $mode: serving process before: $b0; after: $b1"
  python3 -I - "$b0" "$b1" "$mode" <<'PY' || fails=$((fails + 1))
import sys
(r0, f0), (r1, f1) = (map(int, x.split()) for x in sys.argv[1:3])
ok = r1 < 64 * 1024 and f1 <= f0 + 4
print(f"  {sys.argv[3]}: " + ("PASS" if ok else "FAIL") + f" bounded resources (RSS {r1} KiB < 64 MiB, descriptors {f1} vs baseline {f0})")
sys.exit(0 if ok else 1)
PY
}
mkenv() {
  rm -rf "$W/pub" "$W/outside" "$W"/churn*
  sh "$here/tests/review/race_env.sh" "$W"
  ln -s "$W/outside" "$W/pub/generic/escape-abs"
  chmod -R a+rX "$W"
}
# 1. openat2 mode on the host.
mkenv; port=$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' "$W" "$port" > "$W/s.toml"
"$bin" serve --config "$W/s.toml" 2> "$W/serve.log" & SP=$!
until curl -fsS -o /dev/null "http://127.0.0.1:$port/healthz" 2>/dev/null; do sleep 0.1; done
grep -q openat2-resolve-beneath "$W/serve.log" && echo "mode openat2-resolve-beneath (host)" || { echo "FAIL: openat2 mode not active: $(cat "$W/serve.log")"; exit 1; }
probe "$port" openat2 stat_host
kill $SP; wait $SP 2>/dev/null || true; SP=
# 2. Forced canonical-path fallback (seccomp: openat2 -> ENOSYS) in a container.
mkenv; port=$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
printf 'config_version = 1\npublished_root = "%s/pub"\nlisten = ["0.0.0.0:8080"]\nallow_writable_root = true\n' "$W" > "$W/s.toml"
docker run -d --name $C --security-opt seccomp="$here/tests/review/seccomp-no-openat2.json" -p "127.0.0.1:$port:8080" \
  -v "$W:$W" -v "$bin:/santa:ro" "$(image_ref debian:12)" /santa serve --config "$W/s.toml" >/dev/null
until curl -fsS -o /dev/null "http://127.0.0.1:$port/healthz" 2>/dev/null; do sleep 0.1; done
docker logs $C 2>&1 | grep -q beneath-walk-fallback && echo "mode beneath-walk-fallback (container, seccomp openat2 -> ENOSYS)" || { echo "FAIL: fallback mode not active: $(docker logs $C 2>&1)"; exit 1; }
probe "$port" fallback stat_docker
docker rm -f $C >/dev/null
# Review NF-5: a directory moved out of the root, and further swap variants.
"$here/tests/serve-moved-dir-probe.sh" "$bin" "${SANTA_PROBE_SECONDS:-15}" || fails=$((fails + 1))
"$here/tests/serve-swap-variants.sh" "$bin" "${SANTA_PROBE_SECONDS:-10}" || fails=$((fails + 1))
[ $fails -eq 0 ] && echo "containment in both modes: PASS" || { echo "containment in both modes: FAIL ($fails)"; exit 1; }
