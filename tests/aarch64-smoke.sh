#!/bin/sh
# Functional smoke test of the aarch64 release binary under qemu user-mode
# emulation, invoked explicitly (no binfmt registration, no host changes).
# Santa spawns no subprocesses, so every Santa process runs under qemu.
# Independent verification of the result uses gpgv (amd64) in the container.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=${1:-$(ls "$here"/dist/santa-*-aarch64-linux-musl | head -1)}
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
echo "# execution method: qemu-aarch64 user-mode emulation (explicit invocation)"
docker run --rm -v "$bin:/santa-aarch64:ro" -v "$here/tests/fixtures:/fx:ro" "$(image_ref debian:12)" sh -euc '
apt-get -qq update >/dev/null && apt-get -qq install -y qemu-user curl gpgv >/dev/null 2>&1
q() { qemu-aarch64 /santa-aarch64 "$@"; }
echo "qemu: $(qemu-aarch64 --version | head -1)"; file_arch=$(od -An -tx1 -j18 -N2 /santa-aarch64 | tr -d " "); echo "ELF e_machine: $file_arch (b700 = aarch64)"
q --version
R=/srv/santa; mkdir -p $R/run && chmod 0755 $R
cat > $R/manage.toml <<CFG
config_version = 1
[paths]
private_root = "$R/private"
published_root = "$R/published"
keys_dir = "$R/keys"
trusted_keys_dir = "$R/trusted"
socket = "$R/run/manage.sock"
CFG
q init --config $R/manage.toml >/dev/null
cp /fx/keys/rpm-trusted-*.asc $R/trusted/
FPR=$(q --json key generate --out-dir $R/keys | sed -n "s/.*\"fingerprint\": \"\([0-9A-F]*\)\".*/\1/p")
q manage --config $R/manage.toml 2>/tmp/m.log & 
for i in $(seq 1 100); do q --socket $R/run/manage.sock status >/dev/null 2>&1 && break; sleep 0.3; done
S="q --socket $R/run/manage.sock"
$S repo create deb --type apt --signing-key $FPR --suite stable --component main --arch arm64 >/dev/null
$S channel create deb stable >/dev/null
D=$($S --json artifact import --format deb /fx/deb/santa-hello_1.0-1_arm64.deb | sed -n "s/.*\"sha256\": \"\(sha256:[0-9a-f]*\)\".*/\1/p" | head -1)
D2=$($S --json artifact import --format deb /fx/deb/santa-common_1.0-1_all.deb | sed -n "s/.*\"sha256\": \"\(sha256:[0-9a-f]*\)\".*/\1/p" | head -1)
$S draft add deb stable --component main $D $D2 >/dev/null
SN=$($S --json snapshot create deb stable | sed -n "s/.*\"id\": \"\(snap-[0-9a-f]*\)\".*/\1/p" | head -1)
$S publish deb stable --snapshot $SN
TR=$(awk "\$1==\"trusted-ed25519\"{print \$2}" /fx/keys/FINGERPRINTS)
$S repo create el --type rpm --signing-key $FPR --arch aarch64 --trusted-key $TR >/dev/null
$S channel create el stable >/dev/null
R1=$($S --json artifact import --format rpm /fx/rpm/santa-hello-1.0-1.aarch64.rpm | sed -n "s/.*\"sha256\": \"\(sha256:[0-9a-f]*\)\".*/\1/p" | head -1)
$S draft add el stable $R1 >/dev/null
SN2=$($S --json snapshot create el stable | sed -n "s/.*\"id\": \"\(snap-[0-9a-f]*\)\".*/\1/p" | head -1)
$S publish el stable --snapshot $SN2
if $S artifact import --format rpm /fx/rpm/santa-untrusted-1.0-1.noarch.rpm 2>/dev/null; then echo "FAIL: untrusted accepted"; exit 1; fi
echo "PASS: aarch64 manage rejected untrusted RPM signature"
printf "config_version = 1\npublished_root = \"$R/published\"\nlisten = [\"127.0.0.1:18080\"]\nallow_writable_root = true\n" > $R/serve.toml
q serve --config $R/serve.toml 2>/tmp/s.log &
for i in $(seq 1 100); do curl -sf http://127.0.0.1:18080/healthz >/dev/null && break; sleep 0.3; done
curl -sf http://127.0.0.1:18080/apt/deb/stable/dists/stable/InRelease -o /tmp/InRelease
curl -sf http://127.0.0.1:18080/rpm/el/stable/repodata/repomd.xml -o /tmp/repomd.xml
curl -sf http://127.0.0.1:18080/rpm/el/stable/repodata/repomd.xml.asc -o /tmp/repomd.xml.asc
curl -sf http://127.0.0.1:18080/keys/$FPR.asc -o /tmp/key.asc
gpg_k=/tmp/k.gpg; apt-get -qq install -y gpg >/dev/null 2>&1; gpg --batch --dearmor < /tmp/key.asc > $gpg_k
gpgv --keyring $gpg_k /tmp/InRelease && echo "PASS: InRelease served by aarch64 santa verifies with gpgv"
gpgv --keyring $gpg_k /tmp/repomd.xml.asc /tmp/repomd.xml && echo "PASS: repomd.xml signature verifies with gpgv"
grep -q "santa-hello" /tmp/InRelease || grep -q "binary-arm64" /tmp/InRelease && echo "PASS: arm64 index present"
code=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:18080/apt/deb/stable/%2e%2e/%2e%2e/private/catalog.sqlite3"); [ "$code" = 404 ] && echo "PASS: traversal refused ($code)"
kill %2 %1 2>/dev/null || true
echo "aarch64 functional smoke: OK"
'
