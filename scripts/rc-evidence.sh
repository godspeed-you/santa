#!/bin/sh
# Release-candidate evidence for the binaries in dist/ (build tooling only):
# checksums, SBOMs, ELF inspection, an RC checksum signature made with an
# EPHEMERAL TEST KEY (not a production identity; private key discarded),
# and independent verification plus an offline smoke test in a container
# without network access.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here/dist"
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)
for a in x86_64 aarch64; do
  SBOM_CREATED=$(date -u +%Y-%m-%dT%H:%M:%SZ) python3 -I "$here/scripts/sbom.py" $a-unknown-linux-musl santa-$ver-$a-linux-musl > santa-$ver-$a-linux-musl.spdx.json
done
sha256sum santa-$ver-*-linux-musl santa-$ver-*.spdx.json > SHA256SUMS
docker run --rm -v "$PWD:/d" debian:12 sh -euc '
apt-get -qq update >/dev/null; apt-get -qq install -y gnupg file binutils >/dev/null 2>&1
cd /d
for f in santa-*-linux-musl; do echo "== $f"; file -b "$f"; readelf -l "$f" | grep -q INTERP && echo "PT_INTERP present" || echo "no PT_INTERP"; n=$(readelf -d "$f" 2>/dev/null | grep -c NEEDED || true); echo "DT_NEEDED entries: $n"; done
export GNUPGHOME=$(mktemp -d)
gpg --batch --pinentry-mode loopback --passphrase "" --quick-gen-key "Santa RC TEST signing key - not a production identity <rc-test@example.invalid>" ed25519 sign 30d >/dev/null 2>&1
gpg --armor --export > RC-TEST-SIGNING-KEY.asc
gpg --batch --pinentry-mode loopback --passphrase "" --armor --detach-sign -o SHA256SUMS.asc SHA256SUMS
gpg --list-keys --with-colons | awk -F: "/^fpr/{print \"RC test key fingerprint: \" \$10; exit}"
rm -rf "$GNUPGHOME"
chown '"$(id -u):$(id -g)"' /d/*
'
echo "== offline install and smoke test (docker --network none)"
docker run --rm --network none -v "$PWD:/d:ro" -v "$here/tests/fixtures:/fx:ro" debian:12 sh -euc '
cd /d
sha256sum -c SHA256SUMS
cp santa-*-x86_64-linux-musl /tmp/santa && chmod +x /tmp/santa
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
echo "offline install + smoke: OK (no network interfaces besides loopback: $(ls /sys/class/net | tr "\n" " "))"
'
echo "== RC signature verification with an independent OpenPGP implementation"
docker run --rm --network none -v "$PWD:/d:ro" debian:13 sh -euc 'cd /d; if command -v sqv >/dev/null; then sqv --keyring RC-TEST-SIGNING-KEY.asc SHA256SUMS.asc SHA256SUMS >/dev/null && echo "sqv: SHA256SUMS signature valid ($(sqv --version))"; else echo "sqv not present"; exit 1; fi'
