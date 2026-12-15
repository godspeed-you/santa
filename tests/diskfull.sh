#!/bin/sh
# Disk exhaustion (G16/S-112) on a size-limited tmpfs inside a disposable
# container: imports beyond capacity and publications under ENOSPC fail
# explicitly, staging is cleaned, the last valid publication stays intact,
# and operation resumes once space is freed.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=${SANTA_BIN:-$(ls "$here"/dist/santa-*-x86_64-linux-musl | head -1)}
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
docker run --rm --tmpfs /data:size=64m,mode=0755 -v "$bin:/santa:ro" "$(image_ref debian:12)" sh -eu -c '
pass() { echo "PASS: $*"; }; fail() { echo "FAIL: $*"; exit 1; }
R=/data/santa; mkdir -p $R/run
cat > /cfg.toml <<CFG
config_version = 1
[paths]
private_root = "$R/private"
published_root = "$R/published"
keys_dir = "$R/keys"
trusted_keys_dir = "$R/trusted"
socket = "$R/run/manage.sock"
[limits]
disk_reserve_bytes = 4194304
CFG
/santa init --config /cfg.toml >/dev/null
FPR=$(/santa --json key generate --out-dir $R/keys | sed -n "s/.*\"fingerprint\": \"\([0-9A-F]*\)\".*/\1/p")
/santa manage --config /cfg.toml 2>/tmp/m.log & 
until /santa --socket $R/run/manage.sock status >/dev/null 2>&1; do sleep 0.1; done
S="/santa --socket $R/run/manage.sock"
$S repo create tools --type generic --signing-key $FPR >/dev/null; $S channel create tools stable >/dev/null
head -c 1048576 /dev/urandom > /tmp/a.bin
D=$($S --json artifact import --format generic --name a --pkg-version 1 --variant x --filename a.bin /tmp/a.bin | sed -n "s/.*\"sha256\": \"\(sha256:[0-9a-f]*\)\".*/\1/p" | head -1)
$S draft add tools stable $D >/dev/null
SN=$($S --json snapshot create tools stable | sed -n "s/.*\"id\": \"\(snap-[0-9a-f]*\)\".*/\1/p" | head -1)
$S publish tools stable --snapshot $SN >/dev/null && pass "baseline publication"
M0=$(sha256sum $R/published/generic/tools/stable/manifest.json | cut -d" " -f1)
df -k /data | tail -1
head -c 83886080 /dev/urandom > /tmp/big.bin
set +e; out=$($S artifact import --format generic --name big --pkg-version 1 --variant x --filename big.bin /tmp/big.bin 2>&1); rc=$?; set -e
[ $rc -ne 0 ] && echo "$out" | grep -qE "insufficient_storage|507" && pass "import larger than free space refused explicitly (rc=$rc: $(echo $out | cut -c1-120))" || fail "big import: rc=$rc $out"
[ -z "$(ls -A $R/private/staging)" ] && pass "staging cleaned after refused import"
# Fill the filesystem (leave ~1 MiB).
dd if=/dev/zero of=/data/filler bs=1M 2>/dev/null || true; rm -f /data/filler.tmp
avail=$(df -k /data | tail -1 | awk "{print \$4}"); dd if=/dev/zero of=/data/filler2 bs=1k count=$((avail > 1100 ? avail - 1024 : 0)) 2>/dev/null || true
rm -f /data/filler; head -c $(( ($(df -k /data | tail -1 | awk "{print \$4}") - 1024) * 1024 )) /dev/zero > /data/filler 2>/dev/null || true
df -k /data | tail -1
head -c 2097152 /dev/urandom > /tmp/small.bin
set +e; out=$($S artifact import --format generic --name s --pkg-version 1 --variant x --filename s.bin /tmp/small.bin 2>&1); rc=$?; set -e
[ $rc -ne 0 ] && pass "import refused when the disk reserve would be violated (rc=$rc: $(echo $out | cut -c1-100))" || fail "small import accepted: $out"
set +e; out=$($S publish tools stable --refresh 2>&1); rc=$?; set -e
[ $rc -ne 0 ] && pass "publication refused under disk exhaustion (rc=$rc: $(echo $out | cut -c1-100))" || fail "publish succeeded under exhaustion"
[ "$(sha256sum $R/published/generic/tools/stable/manifest.json | cut -d" " -f1)" = "$M0" ] && pass "last valid publication unchanged"
[ -z "$(ls -A $R/published/.staging)" ] && pass "no partial staging left in the published tree"
$S status >/dev/null && pass "management still healthy"
rm -f /data/filler /data/filler2
$S publish tools stable --refresh >/dev/null && pass "publication succeeds after space is freed"
$S --json artifact import --format generic --name s --pkg-version 1 --variant x --filename s.bin /tmp/small.bin >/dev/null && pass "import succeeds after space is freed"
'
