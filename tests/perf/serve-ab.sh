#!/bin/bash
# A/B serving throughput: the same published tree served alternately by two
# `santa serve` binaries; 64 concurrent 512 MiB downloads per run, all from
# 127.0.0.1 (so binary B runs with max_connections_per_ip = 0 if it knows
# the setting). Results: JSON lines.
#   tests/perf/serve-ab.sh <binary-A> <binary-B> [rounds]
set -euo pipefail
A=$1 B=$2 rounds=${3:-3}
here=$(cd "$(dirname "$0")/../.." && pwd)
cargo build -q --release --example loadgen --manifest-path "$here/Cargo.toml"
lg=$here/target/release/examples/loadgen
W=$(mktemp -d /tmp/santa-ab.XXXXXX); R=$W/root; mkdir -p $R/run
trap 'kill $MP ${SP:-} 2>/dev/null || true; rm -rf "$W"' EXIT
printf 'config_version = 1\n[paths]\nprivate_root = "%s/private"\npublished_root = "%s/published"\nkeys_dir = "%s/keys"\ntrusted_keys_dir = "%s/trusted"\nsocket = "%s/run/manage.sock"\n' $R $R $R $R $R > $W/manage.toml
"$B" init --config $W/manage.toml >/dev/null
F=$("$B" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
"$B" manage --config $W/manage.toml 2>/dev/null & MP=$!
S() { "$B" --socket $R/run/manage.sock "$@"; }
until S status >/dev/null 2>&1; do sleep 0.1; done
S repo create tools --type generic --signing-key $F >/dev/null; S channel create tools stable >/dev/null
dd if=/dev/urandom of=$W/big.bin bs=1M count=512 status=none
SHA=$(sha256sum $W/big.bin | cut -d' ' -f1)
D=$(S --json artifact import --format generic --name big --pkg-version 1 --variant any --filename big.bin $W/big.bin | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
S draft add tools stable $D >/dev/null
N=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
S publish tools stable --snapshot $N >/dev/null
P=/generic/tools/stable/files/sha256/$SHA/big.bin
PORT=19$((RANDOM % 900 + 100))
for r in $(seq $rounds); do
  for X in A B; do
    bin=${!X}
    printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' "$R/published" $PORT > $W/serve.toml
    if /usr/bin/grep -a -q max_connections_per_ip "$bin"; then printf '[limits]\nmax_connections_per_ip = 0\n' >> $W/serve.toml; fi
    "$bin" serve --config $W/serve.toml 2>/dev/null & SP=$!
    until curl -fsS -o /dev/null http://127.0.0.1:$PORT/healthz 2>/dev/null; do sleep 0.1; done
    o=$($lg download $PORT $P 64 $SHA) || { echo "serve-ab: run failed for $X: $o" >&2; exit 1; }
    hwm=$(awk '/^VmHWM/{print $2}' /proc/$SP/status)
    echo "{\"round\":$r,\"binary\":\"$X\",\"name\":\"$("$bin" --version | cut -d' ' -f1-2)\",$(echo "$o" | tr -d '{}'),\"serve_peak_rss_kb\":$hwm}"
    kill $SP; wait $SP 2>/dev/null || true; SP=
  done
done
