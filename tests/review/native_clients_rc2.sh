#!/bin/sh
# Independent native-client check (rc.2 re-review). Not the implementer's
# matrix harness: own repository setup, own client configuration, own
# negative cases whose rejection reason is asserted.
#
#   tests/review/native_clients_rc2.sh <published-root> <client-dir> <port>
#
# <client-dir> holds repo.asc (repository key), pkg.asc (trusted RPM package
# key) and other.asc (an unrelated key). Clients use --network host and reach
# only 127.0.0.1:<port>; distribution sources are removed. Client security
# verification is never disabled.
set -u
pub=$1; cdir=$2; port=$3
url=http://127.0.0.1:$port
fails=0
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fails=$((fails + 1)); }
# expect <description> <required-reason-ERE> <container> <command>
expect_reject() {
  d=$1; pat=$2; c=$3; shift 3
  if docker exec "$c" sh -c "$*" >/tmp/rc2-neg.log 2>&1 && ! grep -qE '^(E|W): ' /tmp/rc2-neg.log; then
    bad "$d was accepted"; return
  fi
  if grep -qiE "$pat" /tmp/rc2-neg.log; then
    ok "rejected $d: $(grep -oiE "$pat" /tmp/rc2-neg.log | sort -u | head -2 | tr '\n' ';')"
  else
    bad "$d rejected for an unexpected reason: $(tail -3 /tmp/rc2-neg.log | tr '\n' ' ')"
  fi
}
bak=$(mktemp -d /tmp/rc2-bak.XXXXXX)
flip() { # flip one byte in the middle of a published file, keep a verified backup
  f=$(readlink -f "$pub/$1"); b=$bak/$(echo "$1" | sha256sum | cut -c1-16)
  cp "$f" "$b" && chmod u+w "$b" && cmp -s "$f" "$b" || { echo "ABORT: backup of $1 failed"; exit 2; }
  sha256sum "$f" | cut -c1-64 > "$b.sha"; chmod u+w "$f"
  python3 -I -c 'import sys;p=sys.argv[1];b=bytearray(open(p,"rb").read());b[len(b)//2]^=1;open(p,"wb").write(b)' "$f"
}
restore() {
  f=$(readlink -f "$pub/$1"); b=$bak/$(echo "$1" | sha256sum | cut -c1-16)
  cp "$b" "$f" && chmod a-w "$f"
  [ "$(sha256sum "$f" | cut -c1-64)" = "$(cat "$b.sha")" ] || { echo "ABORT: restore of $1 failed"; exit 2; }
}

# ---------------------------------------------------------------- APT
for img in debian:12 ubuntu:24.04; do
  c=rc2-apt-$(echo $img | tr ':.' '__')
  docker rm -f $c >/dev/null 2>&1
  docker run -d --rm --name $c --network host -v "$cdir:/c:ro" $img sleep 1800 >/dev/null
  echo "== APT client $img ($(docker image inspect --format '{{index .RepoDigests 0}}' $img)) $(docker exec $c sh -c 'apt-get --version | head -1')"
  docker exec $c sh -c "rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*; mkdir -p /etc/apt/keyrings; cp /c/repo.asc /etc/apt/keyrings/santa.asc
    printf 'Types: deb\nURIs: $url/apt/deb/stable/\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/santa.asc\n' > /etc/apt/sources.list.d/santa.sources"
  if docker exec $c sh -c 'apt-get update 2>&1 | tee /tmp/u; ! grep -q "^[EW]:" /tmp/u' >/dev/null; then ok "apt-get update (signed InRelease, Signed-By)"; else bad "apt-get update"; fi
  if docker exec $c sh -c 'DEBIAN_FRONTEND=noninteractive apt-get install -y santa-hello >/dev/null 2>&1 && dpkg -s santa-common >/dev/null'; then ok "install santa-hello with dependency santa-common"; else bad "install"; fi
  deb=$(cd "$pub" && ls apt/deb/stable/pool/sha256/*/santa-hello_*.deb)
  flip "$deb"
  expect_reject "tampered package bytes" "Hash Sum mismatch|unexpected size" $c 'apt-get clean; apt-get install -y --reinstall santa-hello'
  restore "$deb"
  flip apt/deb/stable/dists/stable/InRelease
  expect_reject "tampered InRelease" "BADSIG|manipulated|not valid|invalid|Clearsigned" $c 'rm -rf /var/lib/apt/lists/*; apt-get update'
  restore apt/deb/stable/dists/stable/InRelease
  docker exec $c sh -c 'cp /c/other.asc /etc/apt/keyrings/santa.asc'
  expect_reject "repository signed by a key other than Signed-By" "NO_PUBKEY|Missing key|not signed|no longer valid|signatures couldn't be verified" $c 'rm -rf /var/lib/apt/lists/*; apt-get update'
  docker exec $c sh -c 'cp /c/repo.asc /etc/apt/keyrings/santa.asc'
  if docker exec $c sh -c 'rm -rf /var/lib/apt/lists/*; apt-get update 2>&1 | tee /tmp/u; ! grep -q "^[EW]:" /tmp/u' >/dev/null; then ok "refresh after restoring the trust anchor"; else bad "refresh after restore"; fi
  docker rm -f $c >/dev/null
done

# ---------------------------------------------------------------- RPM (DNF, Zypper)
for img in fedora:43 almalinux:9 opensuse/leap:16.0; do
  c=rc2-rpm-$(echo $img | tr ':./' '___')
  docker rm -f $c >/dev/null 2>&1
  docker run -d --rm --name $c --network host -v "$cdir:/c:ro" $img sleep 1800 >/dev/null
  if docker exec $c sh -c 'command -v zypper' >/dev/null; then pm=zypper; else pm=dnf; fi
  echo "== RPM client $img ($(docker image inspect --format '{{index .RepoDigests 0}}' $img)) $pm $(docker exec $c sh -c "$pm --version | head -1")"
  if [ $pm = dnf ]; then
    docker exec $c sh -c "rm -f /etc/yum.repos.d/*; printf '[santa]\nname=santa\nbaseurl=$url/rpm/el/stable/\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\ngpgkey=file:///c/repo.asc file:///c/pkg.asc\nskip_if_unavailable=False\n' > /etc/yum.repos.d/santa.repo"
    refresh='dnf -y clean all >/dev/null; dnf -y makecache'
    install='dnf -y install santa-hello'
    reinstall='dnf -y clean all >/dev/null; dnf -y reinstall santa-hello'
  else
    docker exec $c sh -c "rm -f /etc/zypp/repos.d/*; rpm --import /c/repo.asc /c/pkg.asc; printf '[santa]\nname=santa\nbaseurl=$url/rpm/el/stable/\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\npkg_gpgcheck=1\nautorefresh=1\n' > /etc/zypp/repos.d/santa.repo"
    refresh='zypper -n clean -a >/dev/null; zypper -n refresh'
    install='zypper -n install santa-hello'
    reinstall='zypper -n clean -a >/dev/null; zypper -n install -f santa-hello'
  fi
  if docker exec $c sh -c "$refresh" >/tmp/rc2-r.log 2>&1; then ok "refresh (signed repomd.xml)"; else bad "refresh: $(tail -2 /tmp/rc2-r.log | tr '\n' ' ')"; fi
  if docker exec $c sh -c "$install && rpm -q santa-common" >/tmp/rc2-r.log 2>&1; then ok "install santa-hello with dependency santa-common (gpgcheck on)"; else bad "install: $(tail -3 /tmp/rc2-r.log | tr '\n' ' ')"; fi
  rpmf=$(cd "$pub" && ls rpm/el/stable/packages/sha256/*/santa-hello-*.rpm)
  flip "$rpmf"
  expect_reject "tampered package bytes" "checksum|digest|signature|does not verify|mismatch|corrupt" $c "$reinstall"
  restore "$rpmf"
  flip rpm/el/stable/repodata/repomd.xml
  expect_reject "tampered repomd.xml" "signature|gpg|pgp|verif" $c "$refresh"
  restore rpm/el/stable/repodata/repomd.xml
  docker rm -f $c >/dev/null
done
echo "== result: $fails failure(s)"
[ $fails -eq 0 ]
