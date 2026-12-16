#!/bin/sh
# Native package lifecycle in disposable containers (gate P02; no service
# manager: tests/packages/systemd-host.sh covers booted systemd, P03).
#
#   tests/packages/lifecycle.sh <pkg-dir> <image-name> <scenario> [arch]
#
# <pkg-dir>: santa 0.1.1 DEB/RPM, test-only 0.1.1~rc0 packages and the
# standalone binary santa-0.1.1-<arch>-linux-musl. scenario: lifecycle |
# adoption | conflicts | all. arch defaults to the host architecture (native
# execution; the run is labeled with the kernel's machine name).
# The published v0.1.0 binary (adoption) comes from $SANTA_V010_DIR or is
# downloaded from the v0.1.0 release and checked against its published
# digest. Test tools (setpriv, findutils) are added to a local copy of the
# pinned image; the package installation itself runs with --network none.
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
pkgdir=$(cd "$1" && pwd); name=$2; scenario=$3; arch=${4:-$(uname -m)}
case $arch in x86_64) plat=linux/amd64; v010=45091f5257cda3c85b76fb6af800fe8954bf79c9d97eefc2f07157faca0cb881 ;;
  aarch64) plat=linux/arm64; v010=0ae544dd3cdd258b1ea898e6577fcc6d84b7afa40e29eebe16bfc4214ad7756b ;; *) exit 2 ;; esac
[ "$(uname -m)" = "$arch" ] && method=native || method="EMULATED ($arch on $(uname -m))"
image=$(image_ref "$name" "$plat")
W=$(mktemp -d /tmp/santa-pkgtest.XXXXXX); tag=santa-pkgtest-$$
trap 'rm -rf "$W"; docker rmi -f $tag >/dev/null 2>&1 || true' EXIT
mkdir "$W/pkgs"
cp "$pkgdir"/santa*_"$( [ $arch = x86_64 ] && echo amd64 || echo arm64 )".deb "$W/pkgs/" 2>/dev/null || true
cp "$pkgdir"/santa-*."$arch".rpm "$W/pkgs/" 2>/dev/null || true
cp "$pkgdir/santa-0.1.1-$arch-linux-musl" "$W/pkgs/"
f=santa-0.1.0-$arch-linux-musl
if [ -n "${SANTA_V010_DIR:-}" ]; then cp "$SANTA_V010_DIR/$f" "$W/pkgs/$f"
else curl -fsSL --retry 4 -o "$W/pkgs/$f" "https://github.com/godspeed-you/santa/releases/download/v0.1.0/$f"; fi
[ "$(sha256sum "$W/pkgs/$f" | cut -c1-64)" = "$v010" ] || { echo "v0.1.0 binary digest mismatch" >&2; exit 1; }
chmod 0755 "$W/pkgs"/santa-*-linux-musl
mkdir "$W/pkgs/v010-packaging"
git -C "$here" archive v0.1.0 packaging | tar -x -C "$W/pkgs/v010-packaging" --strip-components=1
# Local test image: pinned base + test-only tools (not package prerequisites).
docker run --platform $plat --name $tag-prep "$image" sh -c '
  if command -v apt-get >/dev/null; then :;
  elif command -v dnf >/dev/null; then dnf -y -q install util-linux findutils >/dev/null 2>&1;
  else zypper -n -q in findutils util-linux >/dev/null 2>&1; fi
  for c in useradd groupadd usermod getent awk stat; do command -v $c >/dev/null || echo "package prerequisite $c missing in the base image"; done' >&2
docker commit $tag-prep $tag >/dev/null; docker rm $tag-prep >/dev/null
run() {
  echo "### $name ($image) arch $arch, $method, scenario $1, $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  docker run --rm --platform $plat --network none -v "$W/pkgs:/pkgs:ro" -v "$here/tests/packages/in-container.sh:/t.sh:ro" $tag sh /t.sh "$1" "$arch"
}
st=0
for s in $( [ "$scenario" = all ] && echo lifecycle adoption conflicts || echo "$scenario" ); do run $s || st=1; done
exit $st
