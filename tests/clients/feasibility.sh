#!/bin/sh
# Phase 0 feasibility: build signed repositories with the Rust spike and
# install from them with real native clients served by a non-Santa static
# HTTP server (nginx). Clients run on an internal docker network without
# Internet access and with all native verification enabled.
#
#   tests/clients/feasibility.sh apt debian:12
#   tests/clients/feasibility.sh rpm almalinux:9
set -eu
kind=$1 image=$2
here=$(cd "$(dirname "$0")/../.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
work=$(mktemp -d /tmp/santa-feas.XXXXXX)
net=santa-feas-$$
trap 'docker rm -f "$net-web" "$net-cli" >/dev/null 2>&1 || true; docker network rm "$net" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
cd "$here"
fx=tests/fixtures
export SANTA_TEST_KEY=$work/test-key.secret
if [ "$kind" = apt ]; then
  cargo run -q --example feasibility -- apt "$work" $fx/deb/santa-common_1.0-1_all.deb $fx/deb/santa-hello_1.0-1_amd64.deb \
    $fx/deb/santa-hello_1.1-1_amd64.deb $fx/deb/santa-hello_1.0-1_arm64.deb $fx/deb/santa-zst_1.0-1_amd64.deb \
    $fx/deb/santa-gz_1.0-1_amd64.deb $fx/deb/santa-plain_1.0-1_amd64.deb $fx/deb/santa-epoch_2.0-1_all.deb \
    $fx/deb/santa-epoch_0.9-1_all.deb $fx/deb/santa-predep_1.0-1_all.deb > "$work/fpr"
else
  cargo run -q --example feasibility -- rpm "$work" $fx/keys/rpm-trusted-ed25519.asc,$fx/keys/rpm-trusted-rsa.asc,$fx/keys/rpm-trusted-rpm6.asc \
    $fx/rpm/santa-common-1.0-1.noarch.rpm $fx/rpm/santa-hello-1.0-1.x86_64.rpm $fx/rpm/santa-hello-1.1-1.x86_64.rpm \
    $fx/rpm/santa-hello-1.0-1.aarch64.rpm $fx/rpm/santa-epoch-2.0-1.noarch.rpm $fx/rpm/santa-epoch-0.9-1.noarch.rpm \
    $fx/rpm/santa-rsa-1.0-1.noarch.rpm $fx/rpm/santa-rpm6-1.0-1.noarch.rpm > "$work/fpr"
fi
cp "$work/repo-key.asc" "$work/repo/"
chmod -R a+rX "$work"
docker network create --internal "$net" >/dev/null
docker run -d --name "$net-web" --network "$net" --network-alias repo -v "$work/repo:/usr/share/nginx/html:ro" "$(image_ref nginx:alpine)" >/dev/null
sleep 1
mkdir -p "$work/pkgkeys"; cp $fx/keys/rpm-trusted-*.asc "$work/pkgkeys/"; chmod -R a+rX "$work"
cp tests/clients/client-$kind.sh "$work/client.sh"
echo "== client $image (repo key $(cat "$work/fpr"))"
docker run -d --name "$net-cli" --network "$net" -v "$work:/work:ro" "$image" sleep 3600 >/dev/null
cx() { docker exec "$net-cli" sh /work/client.sh "$@"; }
cx positive
r=$work/repo
# --- Negative cases: mutate the served tree, expect native rejection. ---
if [ "$kind" = apt ]; then
  f=$(ls $r/pool/sha256/*/santa-zst_*.deb); cp "$f" "$work/orig.deb"
  python3 -c "import sys;p=sys.argv[1];b=bytearray(open(p,'rb').read());b[-10]^=1;open(p,'wb').write(b)" "$f"
  cx tampered-package; cp "$work/orig.deb" "$f"
  cp $r/dists/stable/InRelease "$work/InRelease"; cp $r/dists/stable/Release.gpg "$work/Release.gpg"
  sed -i 's/^Label: .*/Label: Tampered/' $r/dists/stable/InRelease; rm $r/dists/stable/Release.gpg
  cx tampered-metadata; cp "$work/InRelease" "$work/Release.gpg" $r/dists/stable/
  # Re-sign with a different (untrusted) key.
  w2=$(mktemp -d); SANTA_TEST_KEY= cargo run -q --example feasibility -- apt "$w2" tests/fixtures/deb/santa-gz_1.0-1_amd64.deb >/dev/null
  cp $w2/repo/dists/stable/InRelease $w2/repo/dists/stable/Release $w2/repo/dists/stable/Release.gpg $r/dists/stable/
  cp -r $w2/repo/dists/stable/main $r/dists/stable/; chmod -R a+rX $r
  cx wrong-key
  rm -rf "$w2"
  # Correctly signed by the trusted key, but Valid-Until is in the past.
  w3=$(mktemp -d); SANTA_ISSUED_AT=$(( $(date +%s) - 10*86400 )) SANTA_VALID_DAYS=7 \
    cargo run -q --example feasibility -- apt "$w3" tests/fixtures/deb/santa-gz_1.0-1_amd64.deb >/dev/null
  cp $w3/repo/dists/stable/InRelease $w3/repo/dists/stable/Release $w3/repo/dists/stable/Release.gpg $r/dists/stable/
  cp -r $w3/repo/dists/stable/main $r/dists/stable/; chmod -R a+rX $r
  cx expired; rm -rf "$w3"
fi
if [ "$kind" = rpm ]; then
  cp $r/repodata/repomd.xml "$work/repomd.xml"
  sed -i 's#<revision>1</revision>#<revision>2</revision>#' $r/repodata/repomd.xml
  cx tampered-metadata; cp "$work/repomd.xml" $r/repodata/repomd.xml
  f=$(ls $r/packages/sha256/*/santa-rsa-*.rpm); cp "$f" "$work/orig.rpm"
  python3 -c "import sys;p=sys.argv[1];b=bytearray(open(p,'rb').read());b[-10]^=1;open(p,'wb').write(b)" "$f"
  cx tampered-package; cp "$work/orig.rpm" "$f"
  w2=$(mktemp -d); SANTA_TEST_KEY= cargo run -q --example feasibility -- rpm "$w2" tests/fixtures/keys/rpm-trusted-rsa.asc tests/fixtures/rpm/santa-rsa-1.0-1.noarch.rpm >/dev/null
  cp $w2/repo/repodata/repomd.xml.asc $r/repodata/repomd.xml.asc; chmod -R a+rX $r
  cx wrong-key; rm -rf "$w2"
fi
