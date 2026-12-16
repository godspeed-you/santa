#!/bin/sh
# Offline install and smoke test of a release binary in a container without
# network interfaces (only loopback): verify checksums, then initialize,
# generate a key, run santa manage, publish a generic artifact and verify it
# with santa verify.   tests/offline-smoke.sh <dist-dir> [x86_64|aarch64]
# The architecture defaults to x86_64; aarch64 runs natively on arm64 hosts.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
dist=$(cd "$1" && pwd); arch=${2:-x86_64}
echo "# binary under test: $(ls "$dist"/santa-*-$arch-linux-musl | xargs basename) sha256 $(sha256sum "$dist"/santa-*-$arch-linux-musl | cut -c1-64); host $(uname -m)"
docker run --rm --network none -e ARCH="$arch" -v "$dist:/d:ro" "$(image_ref debian:12)" sh -euc '
cd /d && sha256sum --quiet -c SHA256SUMS && echo "ok: checksums"
cp santa-*-$ARCH-linux-musl /tmp/santa && chmod +x /tmp/santa
R=/tmp/r; mkdir -p $R/run
printf "config_version = 1\n[paths]\nprivate_root = \"$R/private\"\npublished_root = \"$R/published\"\nkeys_dir = \"$R/keys\"\ntrusted_keys_dir = \"$R/trusted\"\nsocket = \"$R/run/manage.sock\"\n" > /tmp/m.toml
/tmp/santa --version
/tmp/santa init --config /tmp/m.toml >/dev/null
F=$(/tmp/santa --json key generate --out-dir $R/keys | sed -n "s/.*\"fingerprint\": \"\([0-9A-F]*\)\".*/\1/p")
/tmp/santa manage --config /tmp/m.toml 2>/dev/null &
until /tmp/santa --socket $R/run/manage.sock status >/dev/null 2>&1; do sleep 0.1; done
S="/tmp/santa --socket $R/run/manage.sock"
$S repo create tools --type generic --signing-key $F >/dev/null; $S channel create tools stable >/dev/null
echo offline > /tmp/tool.bin
D=$($S --json artifact import --format generic --name tool --pkg-version 1 --variant any --filename tool.bin /tmp/tool.bin | sed -n "s/.*\"sha256\": \"\(sha256:[0-9a-f]*\)\".*/\1/p" | head -1)
$S draft add tools stable $D >/dev/null
N=$($S --json snapshot create tools stable | sed -n "s/.*\"id\": \"\(snap-[0-9a-f]*\)\".*/\1/p" | head -1)
$S publish tools stable --snapshot $N >/dev/null
P=$R/published/generic/tools/stable
/tmp/santa verify --manifest $P/manifest.json --signature $P/manifest.json.asc --key $R/published/keys/$F.asc --artifact $P/files/sha256/${D#sha256:}/tool.bin
echo "offline install + smoke: OK (network interfaces: $(ls /sys/class/net | tr "\n" " "))"
'
