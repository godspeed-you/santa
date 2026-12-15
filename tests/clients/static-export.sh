#!/bin/sh
# Static export served by a non-Santa HTTP server (nginx) with no Santa,
# catalog or keys present; real APT and DNF clients install from it with
# full verification. Also verifies a bundle offline-activated on a
# separate distribution host served by santa serve.
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=${SANTA_BIN:-$(ls "$here"/dist/santa-*-x86_64-linux-musl | head -1)}
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
work=$(mktemp -d /tmp/santa-static.XXXXXX); mkdir -p "$work/ex" "$work/www"; chmod 777 "$work/ex" "$work/www"
n=santa-static-$$
trap 'docker exec $n-srv sh -c "rm -rf /exchange/* /www/*" >/dev/null 2>&1; docker rm -f $n-srv $n-web $n-dist >/dev/null 2>&1; docker network rm $n >/dev/null 2>&1; rm -rf "$work"' EXIT
docker network create --internal $n >/dev/null
docker run -d --name $n-srv --network $n -v "$bin:/usr/local/bin/santa:ro" -v "$here/tests:/santa-tests:ro" -v "$work/ex:/exchange" -v "$work/www:/www" "$(image_ref debian:12)" sleep 3600 >/dev/null
docker exec $n-srv sh /santa-tests/clients/server-setup.sh >/dev/null
docker exec $n-srv sh -eu -c '
S="setpriv --reuid=santa-operator --regid=santa-operator --init-groups santa"
for r in "deb stable" "el stable"; do set -- $r
  P=$($S --json publications $1 $2 | sed -n "s/.*\"id\": \"\(pub-[0-9a-f]*\)\".*/\1/p" | head -1)
  $S export $P --output /tmp/$1.tar >/dev/null; cp /tmp/$1.tar /exchange/$1.tar
  tar -C /www -xf /tmp/$1.tar
done
rm -f /www/santa-export.json /www/santa-export.json.asc
find /www -type l | grep -q . && { echo "FAIL: symlinks in export"; exit 1; } || echo "PASS: exported trees contain only regular files and directories"
chmod -R a+rX /www /exchange'
docker run -d --name $n-web --network $n --network-alias web -v "$work/www:/usr/share/nginx/html:ro" "$(image_ref nginx:alpine)" >/dev/null
sleep 1
cp "$here/tests/fixtures/keys/rpm-untrusted.asc" "$work/ex/other-key.asc"; chmod a+r "$work/ex/other-key.asc"
echo "== APT client (debian:13) against nginx-served static export"
docker run --rm --network $n -e REPO_URL=http://web/apt/deb/stable/ -v "$work/ex:/work:ro" -v "$here/tests/clients:/c:ro" "$(image_ref debian:13)" sh /c/client-apt.sh positive
echo "== DNF client (almalinux:10) against nginx-served static export"
docker run --rm --network $n -e REPO_URL=http://web/rpm/el/stable/ -v "$work/ex:/work:ro" -v "$here/tests/clients:/c:ro" "$(image_ref almalinux:10)" sh /c/client-rpm.sh positive
echo "== receiving distribution host: santa activate + santa serve (no catalog, no signing key)"
docker run -d --name $n-dist --network $n --network-alias dist -v "$bin:/usr/local/bin/santa:ro" -v "$work/ex:/exchange:ro" "$(image_ref debian:12)" sleep 3600 >/dev/null
docker exec $n-dist sh -eu -c '
useradd -r santa-serve; mkdir -p /srv/pub
santa activate --bundle /exchange/deb.tar --root /srv/pub --key /exchange/repo-key.asc
santa activate --bundle /exchange/el.tar --root /srv/pub --key /exchange/repo-key.asc
if santa activate --bundle /exchange/deb.tar --root /srv/pub --key /exchange/other-key.asc 2>/dev/null; then echo "FAIL: wrong key accepted"; exit 1; else echo "PASS: activation with an untrusted key refused"; fi
chmod -R a+rX /srv/pub
printf "config_version = 1\npublished_root = \"/srv/pub\"\nlisten = [\"0.0.0.0:8080\"]\n" > /srv/serve.toml
setpriv --reuid=santa-serve --regid=santa-serve --clear-groups --no-new-privs santa serve --config /srv/serve.toml >/tmp/serve.log 2>&1 &
sleep 1; ls /srv/pub'
docker run --rm --network $n -e REPO_URL=http://dist:8080/apt/deb/stable/ -v "$work/ex:/work:ro" -v "$here/tests/clients:/c:ro" "$(image_ref ubuntu:24.04)" sh /c/client-apt.sh positive
