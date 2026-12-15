#!/bin/bash
# Resource and scale measurements for both process roles (S-120 / G18).
# Uses the static release binary and examples/loadgen.rs. Results: JSON lines.
set -euo pipefail
here=$(cd "$(dirname "$0")/../.." && pwd)
bin=${SANTA_BIN:-$(ls "$here"/dist/santa-*-x86_64-linux-musl | head -1)}
cargo build -q --release --example loadgen --manifest-path "$here/Cargo.toml"
lg=$here/target/release/examples/loadgen
W=$(mktemp -d /tmp/santa-perf.XXXXXX); R=$W/root; mkdir -p $R/run
trap 'kill $MP $SP 2>/dev/null || true; rm -rf "$W"' EXIT
cat > $W/manage.toml <<CFG
config_version = 1
[paths]
private_root = "$R/private"
published_root = "$R/published"
keys_dir = "$R/keys"
trusted_keys_dir = "$R/trusted"
socket = "$R/run/manage.sock"
[retention]
gc_grace_hours = 0
CFG
"$bin" init --config $W/manage.toml >/dev/null
FPR=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
"$bin" manage --config $W/manage.toml 2>/dev/null & MP=$!
PORT=18$((RANDOM % 900 + 100))
printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n' "$R/published" $PORT > $W/serve.toml
"$bin" serve --config $W/serve.toml 2>/dev/null & SP=$!
S() { "$bin" --socket $R/run/manage.sock "$@"; }
until S status >/dev/null 2>&1; do sleep 0.1; done
rss() { awk '/^VmRSS/{print $2}' /proc/$1/status; }
hwm() { awk '/^VmHWM/{print $2}' /proc/$1/status; }
median_rss() { local p=$1 n=$2 v=(); for i in $(seq $n); do v+=($(rss $p)); sleep 1; done; printf '%s\n' "${v[@]}" | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}'; }
j() { echo "{\"metric\":\"$1\",$2}"; }
j env "\"cpu\":\"$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //')\",\"cpus\":$(nproc),\"mem_kb\":$(awk '/MemTotal/{print $2}' /proc/meminfo),\"fs\":\"$(stat -f -c %T $W)\",\"kernel\":\"$(uname -r)\",\"binary\":\"$(basename $bin)\",\"binary_bytes\":$(stat -c %s $bin),\"profile\":\"release opt-level=s lto codegen-units=1 strip\""
sleep 2
j idle_rss_30s_median_kb "\"manage\":$(median_rss $MP 30),\"serve\":$(median_rss $SP 1)"
j idle_rss_serve_30s_median_kb "\"serve\":$(median_rss $SP 30)"
S repo create tools --type generic --signing-key $FPR >/dev/null; S channel create tools stable >/dev/null
j import_10k "$($lg import-many $R/run/manage.sock 10000 | tr -d '{}')"
j list_10k "$($lg list $R/run/manage.sock | tr -d '{}')"
j draft_10k "$($lg draft-all $R/run/manage.sock tools stable | tr -d '{}')"
t=$(date +%s.%N); SN=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1); S publish tools stable --snapshot $SN >/dev/null
j publish_10k "\"seconds\":$(echo "$(date +%s.%N) - $t" | bc),\"manifest_bytes\":$(stat -L -c %s $R/published/generic/tools/stable/manifest.json)"
j after_10k_rss_kb "\"manage\":$(median_rss $MP 10),\"manage_peak\":$(hwm $MP)"
dd if=/dev/urandom of=$W/big.bin bs=1M count=512 status=none
BIGSHA=$(sha256sum $W/big.bin | cut -d' ' -f1)
t=$(date +%s.%N); S artifact import --format generic --name big --pkg-version 1 --variant any --filename big.bin $W/big.bin >/dev/null
el=$(echo "$(date +%s.%N) - $t" | bc)
j import_512MiB "\"seconds\":$el,\"MiB_s\":$(echo "512 / $el" | bc -l | cut -c1-6),\"manage_peak_rss_kb\":$(hwm $MP)"
# Apparent size after sync: block accounting on copy-on-write filesystems
# (ZFS) lags behind writes and made an earlier before/after pair misleading.
objsize() { sync; du -sk --apparent-size $R/private/objects | cut -f1; }
du0=$(objsize)
for i in 1 2 3; do S artifact import --format generic --name big --pkg-version 1 --variant any --filename big.bin $W/big.bin >/dev/null; done
j repeated_identical_imports "\"repeats\":3,\"objects_kb_apparent_before\":$du0,\"objects_kb_apparent_after\":$(objsize)"
S draft add tools stable sha256:$BIGSHA >/dev/null
t=$(date +%s.%N); SN=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1); S publish tools stable --snapshot $SN >/dev/null
j publish_with_512MiB "\"seconds\":$(echo "$(date +%s.%N) - $t" | bc),\"manage_peak_rss_kb\":$(hwm $MP)"
BIGPATH=/generic/tools/stable/files/sha256/$BIGSHA/big.bin
SMALL=$(cd $R/published && ls generic/tools/stable/files/sha256/*/bulk-1.bin | head -1)
SMALLSHA=$(sha256sum $R/published/$SMALL | cut -d' ' -f1)
# 1. Default limits. The load generator opens every stream from 127.0.0.1, so
#    the per-address cap (max_connections_per_ip, default 32) admits 32 and
#    refuses the rest with 503: recorded as the default-configuration result.
o=$($lg download $PORT $BIGPATH 64 $BIGSHA allow-refusals) || { echo "perf: download (default limits) failed: $o" >&2; exit 1; }
j download_64x512MiB_default_limits "$(echo "$o" | tr -d '{}'),\"max_connections_per_ip\":32"
# 2. Comparable with rc.1 (64/128 distinct clients simulated from one
#    address): restart serve with the per-address cap disabled. Every stream
#    must complete with the correct digest.
kill $SP; wait $SP 2>/dev/null || true
printf '[limits]\nmax_connections_per_ip = 0\n' >> $W/serve.toml
"$bin" serve --config $W/serve.toml 2>/dev/null & SP=$!
until curl -fsS -o /dev/null http://127.0.0.1:$PORT/healthz 2>/dev/null; do sleep 0.1; done
o=$($lg download $PORT $BIGPATH 64 $BIGSHA) || { echo "perf: download_64x512MiB failed: $o" >&2; exit 1; }
j download_64x512MiB "$(echo "$o" | tr -d '{}'),\"max_connections_per_ip\":0,\"serve_peak_rss_kb\":$(hwm $SP),\"serve_rss_after_kb\":$(rss $SP)"
o=$($lg download $PORT /$SMALL 128 $SMALLSHA) || { echo "perf: download_128x_small failed: $o" >&2; exit 1; }
j download_128x_small "$(echo "$o" | tr -d '{}'),\"max_connections_per_ip\":0,\"serve_peak_rss_kb\":$(hwm $SP)"
j storage "\"private_objects_kb\":$(du -sk $R/private/objects | cut -f1),\"catalog_kb\":$(du -sk $R/private/catalog.sqlite3* | awk '{s+=$1} END{print s}'),\"published_kb\":$(du -sk $R/published | cut -f1),\"payload_kb\":$(( (512*1024) + 10000*4 ))"
t=$(date +%s.%N); PL=$(S --json gc plan | sed -n 's/.*"id": "\(gc-[0-9a-f]*\)".*/\1/p' | head -1)
j gc_plan "\"seconds\":$(echo "$(date +%s.%N) - $t" | bc),\"items\":$(S --json gc plan | grep -c '"kind"' || true)"
j final_rss_kb "\"manage\":$(rss $MP),\"manage_peak\":$(hwm $MP),\"serve\":$(rss $SP),\"serve_peak\":$(hwm $SP)"
