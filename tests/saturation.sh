#!/bin/sh
# Serving saturation by slow but *progressing* readers (independent rc.2
# re-review N-02), reproducible without host changes: `santa serve` with
# default limits and the reviewer's attacker/victim script
# (tests/review/trickle_clients.py) run inside one container that has its
# own network namespace with the TCP send buffer capped at 64 KiB, so that
# a trickling reader makes visible write progress.
#
#   tests/saturation.sh <santa-binary> [connections addrs chunk period victims]
#
# Defaults reproduce the review: 128 connections from 4 source addresses,
# 4 KiB every 125 ms each (~4 MiB/s in total), then 6 concurrent victims.
# Output: one JSON line (victim status and latency) plus the serve log tail.
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
n=${2:-128} addrs=${3:-4} chunk=${4:-4096} period=${5:-0.125} victims=${6:-6}
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
img=$(image_ref python:3.12-slim)
W=$(mktemp -d /tmp/santa-sat.XXXXXX); R=$W/root; mkdir -p $R/run
trap 'kill $MP 2>/dev/null || true; rm -rf "$W"' EXIT
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64) ($("$bin" --version))"
echo "# harness: $img, --network none, net.ipv4.tcp_wmem=4096 16384 65536; serve default limits; connections=$n addrs=$addrs chunk=$chunk period=$period victims=$victims"
printf 'config_version = 1\n[paths]\nprivate_root = "%s/private"\npublished_root = "%s/published"\nkeys_dir = "%s/keys"\ntrusted_keys_dir = "%s/trusted"\nsocket = "%s/run/manage.sock"\n' $R $R $R $R $R > $W/manage.toml
"$bin" init --config $W/manage.toml >/dev/null
F=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
"$bin" manage --config $W/manage.toml 2>/dev/null & MP=$!
S() { "$bin" --socket $R/run/manage.sock "$@"; }
until S status >/dev/null 2>&1; do sleep 0.1; done
S repo create tools --type generic --signing-key $F >/dev/null; S channel create tools stable >/dev/null
dd if=/dev/urandom of=$W/big.bin bs=1M count=256 status=none
D=$(S --json artifact import --format generic --name big --pkg-version 1 --variant any --filename big.bin $W/big.bin | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
S draft add tools stable $D >/dev/null
N=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
S publish tools stable --snapshot $N >/dev/null
kill $MP; wait $MP 2>/dev/null || true
BIG=/generic/tools/stable/files/sha256/${D#sha256:}/big.bin
docker run --rm --network none --sysctl net.ipv4.tcp_wmem="4096 16384 65536" --user "$(id -u):$(id -g)" \
  -v "$bin:/santa:ro" -v "$R/published:/pub:ro" -v "$here/tests/review/trickle_clients.py:/trickle.py:ro" "$img" sh -c "
printf 'config_version = 1\npublished_root = \"/pub\"\nlisten = [\"127.0.0.1:8080\"]\nallow_writable_root = true\n' > /tmp/s.toml
/santa serve --config /tmp/s.toml 2>/tmp/serve.log &
until python3 -c 'import urllib.request; urllib.request.urlopen(\"http://127.0.0.1:8080/healthz\")' 2>/dev/null; do sleep 0.2; done
python3 /trickle.py 8080 $BIG $n $addrs $chunk $period $victims
echo '# serve log (last 3 lines):'; tail -3 /tmp/serve.log | cut -c1-200"
