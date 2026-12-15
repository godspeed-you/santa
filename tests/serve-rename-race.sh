#!/bin/sh
# RP-02: requests through a channel symlink (../../.generations/...) while
# renames happen elsewhere on the system. openat2(RESOLVE_BENEATH) reports
# such races as EAGAIN; v0.1.0-rc.3 and earlier answered them with 404.
#
#   tests/serve-rename-race.sh <santa-binary> [on|off] [requests]
#
# Prints the HTTP status counts; every request must be 200.
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); renamer=${2:-on}; n=${3:-20000}
W=$(mktemp -d /tmp/santa-eag.XXXXXX); trap 'kill $SP ${RP:-} 2>/dev/null || true; rm -rf "$W"' EXIT
P=$W/pub; mkdir -p $P/.generations/generic/r/c/g1/files $P/generic/r
echo hello > $P/.generations/generic/r/c/g1/files/a.txt
ln -s ../../.generations/generic/r/c/g1 $P/generic/r/c
PORT=19$((RANDOM % 900 + 100))
printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' $P $PORT > $W/s.toml
"$bin" serve --config $W/s.toml 2>$W/serve.log & SP=$!
until curl -fsS -o /dev/null http://127.0.0.1:$PORT/healthz 2>/dev/null; do sleep 0.1; done
if [ "$renamer" = on ]; then
  ( mkdir -p $W/rn; touch $W/rn/x; while :; do mv $W/rn/x $W/rn/y; mv $W/rn/y $W/rn/x; done ) & RP=$!
fi
python3 - $PORT $n <<'PY'
import sys, http.client, collections
port, n = int(sys.argv[1]), int(sys.argv[2])
c = collections.Counter()
conn = http.client.HTTPConnection("127.0.0.1", port)
for i in range(n):
    conn.request("GET", "/generic/r/c/files/a.txt"); r = conn.getresponse(); r.read(); c[r.status] += 1
print(dict(c))
sys.exit(0 if set(c) == {200} else 1)
PY
echo "serve log warnings: $(grep -c warn $W/serve.log || true)"
