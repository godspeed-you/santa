#!/bin/sh
# Native-client acceptance against the Santa release binary.
#
#   tests/clients/matrix.sh <server-image> <client-image>...
#
# A server container runs `santa manage` and `santa serve` as separate
# non-root users (tests/clients/server-setup.sh). Clients run on an internal
# Docker network without Internet access. Results go to stdout.
set -eu
server=$1; shift
here=$(cd "$(dirname "$0")/../.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=${SANTA_BIN:-$(ls "$here"/dist/santa-*-x86_64-linux-musl | head -1)}
platform=${SANTA_PLATFORM:-}            # server container platform (e.g. linux/arm64)
cplatform=${SANTA_CLIENT_PLATFORM:-}    # client container platform
work=$(mktemp -d /tmp/santa-matrix.XXXXXX)
net=santa-mx-$$
trap 'docker exec "$net-srv" rm -rf /exchange/pkgkeys /exchange/state /exchange/ready /exchange/repo-key.asc >/dev/null 2>&1; docker rm -f "$net-srv" >/dev/null 2>&1; for c in $(docker ps -aq --filter name=$net-cli); do docker rm -f $c >/dev/null; done; docker network rm "$net" >/dev/null 2>&1; rm -rf "$work"' EXIT
mkdir -p "$work/exchange"; chmod 777 "$work/exchange"
docker network create --internal "$net" >/dev/null
case $(uname -m) in x86_64) hostp=linux/amd64 ;; aarch64) hostp=linux/arm64 ;; *) hostp=unknown ;; esac
for p in "$platform" "$cplatform"; do
  [ -n "$p" ] && [ "$p" != "$hostp" ] && { echo "# execution method: EMULATED - containers for $p run under qemu user-mode emulation (binfmt) on a $hostp host"; break; }
done
echo "# host $(uname -m) ($hostp); server platform ${platform:-native}; client platform ${cplatform:-native}; images resolved through tests/images.lock; clients on an internal network without Internet"
sref=$(image_ref "$server" "$platform")
echo "== server $server [${platform:-native}] image $sref, binary $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
docker run -d --name "$net-srv" --network "$net" --network-alias repo ${platform:+--platform $platform} \
  -v "$bin:/usr/local/bin/santa:ro" -v "$here/tests:/santa-tests:ro" -v "$work/exchange:/exchange" "$sref" sleep 7200 >/dev/null
# Minimal server prerequisites only (users/setpriv); no Santa runtime dependencies.
docker exec "$net-srv" sh -c 'command -v useradd >/dev/null || (command -v dnf >/dev/null && dnf -q -y install shadow-utils util-linux >/dev/null 2>&1) || true'
docker exec "$net-srv" sh /santa-tests/clients/server-setup.sh
gpgkey=$here/tests/fixtures/keys/rpm-untrusted.asc
cp "$gpgkey" "$work/exchange/other-key.asc"; chmod a+r "$work/exchange/other-key.asc"
. "$work/exchange/state"
srv() { docker exec "$net-srv" sh /santa-tests/clients/server-ctl.sh "$@"; }
failed=""
for img in "$@"; do
  ref=$(image_ref "$img" "$cplatform")
  name=$net-cli-$(echo "$img" | tr ':/.' '___')
  # Client kind from the image itself; a failing container is an error, never "rpm".
  kind=$(docker run --rm ${cplatform:+--platform $cplatform} --entrypoint sh "$ref" -c 'if command -v apt-get >/dev/null; then echo apt; elif command -v dnf >/dev/null || command -v zypper >/dev/null; then echo rpm; fi' 2>/dev/null) || kind=""
  case $kind in
    apt) url=http://repo:8080/apt/deb/stable/ ;;
    rpm) url=http://repo:8080/rpm/el/stable/ ;;
    *) echo "== client $img [${cplatform:-native}] image $ref: cannot start the client image"; failed="$failed $img"; echo "RESULT: $img FAILED"; continue ;;
  esac
  if ! (
  set -e
  echo "== client $img [${cplatform:-native}] image $ref kind=$kind"
  docker run -d --name "$name" --network "$net" ${cplatform:+--platform $cplatform} -e REPO_URL=$url -v "$work/exchange:/work:ro" -v "$here/tests/clients:/c:ro" "$ref" sleep 3600 >/dev/null || exit 1
  # set -e is ignored inside `if ! ( ... )`, so failures exit explicitly.
  cx() { docker exec -e REPO_URL=$url "$name" sh /c/client-$kind.sh "$@" || exit 1; }
  srv() { docker exec "$net-srv" sh /santa-tests/clients/server-ctl.sh "$@" || exit 1; }
  cx positive
  if [ $kind = apt ]; then
    f=$(docker exec "$net-srv" sh -c 'cd /var/lib/santa/published && ls apt/deb/stable/pool/sha256/*/santa-predep_*.deb')
    srv tamper-pkg "$f"; cx tampered-package; srv restore-pkg "$f"
    srv tamper-meta apt/deb/stable/dists/stable/InRelease 's/^Label: .*/Label: Tampered/'; cx tampered-metadata; srv restore-meta apt/deb/stable/dists/stable/InRelease
    cx refresh; cx wrong-trust-anchor; cx refresh; cx expired; cx refresh
    # Publication transition during client refresh; then rollback.
    srv publish-b-apt; cx stale-install santa-hello=1.0-1; cx after-b
    srv rollback-a-apt; cx after-rollback
    srv publish-b-apt
  else
    f=$(docker exec "$net-srv" sh -c 'cd /var/lib/santa/published && ls rpm/el/stable/packages/sha256/*/santa-rsa-*.rpm')
    srv tamper-pkg "$f"; cx tampered-package; srv restore-pkg "$f"
    srv tamper-meta rpm/el/stable/repodata/repomd.xml 's#<revision>\([0-9]*\)</revision>#<revision>9\1</revision>#'; cx tampered-metadata; srv restore-meta rpm/el/stable/repodata/repomd.xml
    cx refresh; cx wrong-trust-anchor "$FPR"; cx untrusted-package-key "$(awk '$1=="trusted-rsa"{print $2}' "$here/tests/fixtures/keys/FINGERPRINTS")"; cx refresh
    cx refresh; srv publish-b-rpm; cx stale-install santa-rsa; cx after-b
    srv rollback-a-rpm; cx after-rollback
    srv publish-b-rpm
  fi
  ); then failed="$failed $img"; echo "RESULT: $img FAILED"; else echo "RESULT: $img passed"; fi
  # Return to state A for the next client.
  if [ $kind = apt ]; then srv rollback-a-apt; else srv rollback-a-rpm; fi
  docker rm -f "$name" >/dev/null
done
echo "== server logs (tail)"; docker exec "$net-srv" sh -c 'tail -n 3 /var/log/santa-manage.log; tail -n 2 /var/log/santa-serve.log'
# Every 404 by path (content digests shortened). Clients probe optional files
# (APT Translation/compression variants, Zypper media.1/media and
# repomd.xml.key) and the harness probes traversal paths; any other 404 for a
# published file is a defect.
echo "== serve 404 responses by path: $(docker exec "$net-srv" sh -c 'grep -c "\"status\":404" /var/log/santa-serve.log' || true)"
docker exec "$net-srv" sh -c 'grep "\"status\":404" /var/log/santa-serve.log | sed -n "s/.*\"path\":\"\([^\"]*\)\".*/\1/p" | sed "s#sha256/[0-9a-f]\{64\}#sha256/<digest>#" | sort | uniq -c' || true
[ -z "$failed" ] || { echo "FAILED clients:$failed"; exit 1; }
