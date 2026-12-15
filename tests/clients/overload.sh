#!/bin/sh
# Real package-manager behaviour when `santa serve` limits admission
# (re-review N-02 / O-10): dnf5 and APT install a package with a
# dependency, with verification enabled, against four serve
# configurations:
#   A  default limits (128 slots, 32 per address, 64 waiting, 10 s wait)
#   B  max_connections_per_ip = 1            (per-address refusal)
#   C  max_connections = 1, per-address off  (saturated; bounded waiting)
#   D  as C with max_pending_connections = 0 (saturated; immediate 503)
#
#   tests/clients/overload.sh <santa-binary> [repeats]
#
# Each client run is repeated `repeats` times (default 5) per configuration
# because client retry behaviour is timing dependent.
#
# Client images are pinned by digest. Output: one line per client and
# configuration with the exit codes and the 503-related client messages.
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
rep=${2:-5}
here=$(cd "$(dirname "$0")/../.." && pwd)
F=$here/tests/fixtures
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
FED=$(image_ref fedora:43); DEB=$(image_ref debian:12)
W=$(mktemp -d /tmp/santa-ovl.XXXXXX); R=$W/root; mkdir -p $R/run $W/c
cleanup() { kill ${MP:-} ${SP:-} 2>/dev/null || true; docker rm -f santa-ovl-dnf santa-ovl-apt >/dev/null 2>&1 || true; rm -rf "$W"; }
trap cleanup EXIT
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64) ($("$bin" --version))"
echo "# clients: dnf5 in $FED (fedora:43, native x86_64), apt in $DEB (debian:12, native x86_64); --network host; distribution repositories removed"
printf 'config_version = 1\n[paths]\nprivate_root = "%s/private"\npublished_root = "%s/published"\nkeys_dir = "%s/keys"\ntrusted_keys_dir = "%s/trusted"\nsocket = "%s/run/manage.sock"\n' $R $R $R $R $R > $W/manage.toml
"$bin" init --config $W/manage.toml >/dev/null
cp $F/keys/rpm-trusted-ed25519.asc $R/trusted/; chmod 644 $R/trusted/*
FPR=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
"$bin" manage --config $W/manage.toml 2>/dev/null & MP=$!
S() { "$bin" --socket $R/run/manage.sock "$@"; }
until S status >/dev/null 2>&1; do sleep 0.1; done
dg() { S --json artifact import --format "$1" "$2" | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1; }
snap() { S --json snapshot create "$1" stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1; }
S repo create deb --type apt --signing-key $FPR --origin Santa --label Santa --suite stable --component main --arch amd64 >/dev/null
S channel create deb stable >/dev/null
S draft add deb stable --component main $(dg deb $F/deb/santa-common_1.0-1_all.deb) $(dg deb $F/deb/santa-hello_1.1-1_amd64.deb) >/dev/null
S publish deb stable --snapshot $(snap deb) >/dev/null
TK=$(awk '$1=="trusted-ed25519"{print $2}' $F/keys/FINGERPRINTS)
S repo create el --type rpm --signing-key $FPR --arch x86_64 --trusted-key $TK >/dev/null
S channel create el stable >/dev/null
S draft add el stable $(dg rpm $F/rpm/santa-common-1.0-1.noarch.rpm) $(dg rpm $F/rpm/santa-hello-1.1-1.x86_64.rpm) >/dev/null
S publish el stable --snapshot $(snap el) >/dev/null
cp $R/published/keys/$FPR.asc $W/c/repo.asc; cp $F/keys/rpm-trusted-ed25519.asc $W/c/pkg.asc; chmod a+r $W/c/*
kill $MP; wait $MP 2>/dev/null || true; MP=
PORT=18$((RANDOM % 900 + 100)); url=http://127.0.0.1:$PORT
docker run -d --name santa-ovl-dnf --network host -v "$W/c:/c:ro" $FED sleep 3600 >/dev/null
docker run -d --name santa-ovl-apt --network host -v "$W/c:/c:ro" $DEB sleep 3600 >/dev/null
echo "# dnf5: $(docker exec santa-ovl-dnf rpm -q dnf5); apt: $(docker exec santa-ovl-apt dpkg-query -W -f '${Version}' apt)"
for cfg in "A|" "B|max_connections_per_ip = 1" "C|max_connections = 1\nmax_connections_per_ip = 0" "D|max_connections = 1\nmax_connections_per_ip = 0\nmax_pending_connections = 0"; do
  name=${cfg%%|*}; lim=${cfg#*|}
  printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n[limits]\n%b\n' "$R/published" $PORT "$lim" > $W/serve.toml
  "$bin" serve --config $W/serve.toml 2>$W/serve-$name.log & SP=$!
  until curl -fsS -o /dev/null $url/healthz 2>/dev/null; do sleep 0.1; done
  echo "== config $name: [limits] $(printf '%b' "${lim:-(defaults)}" | tr '\n' ';')"
  for i in $(seq $rep); do
  docker exec santa-ovl-dnf sh -c "rm -rf /etc/yum.repos.d/* /var/cache/libdnf5 /var/cache/dnf; rpm -e santa-hello santa-common >/dev/null 2>&1; printf '[santa]\nname=santa\nbaseurl=$url/rpm/el/stable/\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\ngpgkey=file:///c/repo.asc file:///c/pkg.asc\nskip_if_unavailable=False\n' > /etc/yum.repos.d/santa.repo
    dnf -y makecache >/tmp/o 2>&1; m=\$?; dnf -y install santa-hello >>/tmp/o 2>&1; i=\$?
    echo \"  run $i dnf5: makecache rc=\$m install rc=\$i; 503 seen: \$(grep -c 'Status code: 503' /tmp/o)\"; grep -E 'Status code: 503|Error:|Failed' /tmp/o | cut -c1-110 | sort | uniq -c | head -3 | sed 's/^/      /'"
  docker exec santa-ovl-apt sh -c "rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*; rm -rf /var/lib/apt/lists/*; dpkg -P santa-hello santa-common >/dev/null 2>&1; mkdir -p /etc/apt/keyrings; cp /c/repo.asc /etc/apt/keyrings/santa.asc
    printf 'Types: deb\nURIs: $url/apt/deb/stable/\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/santa.asc\n' > /etc/apt/sources.list.d/santa.sources
    apt-get update >/tmp/o 2>&1; u=\$?; DEBIAN_FRONTEND=noninteractive apt-get install -y santa-hello >>/tmp/o 2>&1; i=\$?
    echo \"  run $i apt:  update rc=\$u install rc=\$i; 503 lines: \$(grep -c 503 /tmp/o)\"; grep -iE '503|^E:' /tmp/o | cut -c1-110 | head -3 | sed 's/^/      /'"
  done
  echo "  serve log: $(grep -c '"status":200' $W/serve-$name.log) responses with 200"
  kill $SP; wait $SP 2>/dev/null || true; SP=
done
# The reviewer's original procedure (tests/review/client_503.sh, unchanged)
# against this binary with max_connections_per_ip = 1, repeated.
printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n[limits]\nmax_connections_per_ip = 1\n' "$R/published" $PORT > $W/serve.toml
"$bin" serve --config $W/serve.toml 2>/dev/null & SP=$!
until curl -fsS -o /dev/null $url/healthz 2>/dev/null; do sleep 0.1; done
for i in $(seq $rep); do
  echo "== reviewer procedure tests/review/client_503.sh, run $i (images by tag as in the original: fedora:43 -> $(docker image inspect --format '{{index .RepoDigests 0}}' fedora:43), debian:12 -> $(docker image inspect --format '{{index .RepoDigests 0}}' debian:12))"
  sh "$here/tests/review/client_503.sh" "$W/c" $PORT 2>&1 | sed 's/^/  /'
done
