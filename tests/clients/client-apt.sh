#!/bin/sh
# Runs inside an APT client container. Repository is http://repo/ ; the
# repository key is distributed out of band (mounted at /work/repo-key.asc).
set -eu
case=${1:-positive}
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; exit 1; }
expect_fail() { # description, command...
  d=$1; shift
  if "$@" >/tmp/neg.log 2>&1 && ! grep -qE '^(E|W): ' /tmp/neg.log; then cat /tmp/neg.log; fail "$d was accepted"; fi
  echo "PASS: rejected $d: $(grep -hoE "(Hash Sum mismatch|Missing key [0-9A-F]+|Message has been manipulated|File has unexpected size|NO_PUBKEY [0-9A-F]+|BADSIG|is not signed|signatures were invalid|are not valid|Clearsigned file isn't valid|no longer valid|expired|Signed file isn't valid)" /tmp/neg.log | sort -u | tr '\n' ';')"
  grep -vE '^(Reading|Building|Get:|Hit:|Ign:|Fetched|Selecting|Preparing|Unpacking|Setting up|The following|  |Need to get|After this|0 upgraded|Retrieving|Loading|Repository|Reading)' /tmp/neg.log | tail -4 | sed 's/^/    | /'
}
rm -rf /var/lib/apt/lists/partial/* 2>/dev/null || true
case $case in
tampered-package)
  apt-get remove -y santa-zst >/dev/null 2>&1; apt-get clean
  expect_fail "tampered package bytes" apt-get install -y santa-zst
  exit 0;;
tampered-metadata)
  expect_fail "tampered InRelease" apt-get update
  dpkg-query -W santa-hello >/dev/null; exit 0;;
wrong-key)
  expect_fail "metadata signed by untrusted key" apt-get update; exit 0;;
expired)
  expect_fail "expired metadata (Valid-Until in the past)" apt-get update; exit 0;;
esac
rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*
. /etc/os-release; echo "client: $PRETTY_NAME"; apt-get --version | head -1
mkdir -p /etc/apt/keyrings && cp /work/repo-key.asc /etc/apt/keyrings/santa.asc
cat > /etc/apt/sources.list.d/santa.sources <<SRC
Types: deb
URIs: http://repo/
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/santa.asc
SRC
apt-get update 2>&1 | tail -3
apt-get install -y santa-hello >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install santa-hello"; }
[ "$(dpkg-query -W -f='${Version}' santa-hello)" = 1.1-1 ] && pass "installed newest santa-hello 1.1-1 with dependency santa-common"
dpkg-query -W santa-common >/dev/null && pass "dependency santa-common (Architecture: all) installed"
[ -e /var/tmp/santa-postinst-ran ] && pass "client-side maintainer script ran on client"
apt-get install -y --allow-downgrades santa-hello=1.0-1 >/dev/null 2>&1 && [ "$(dpkg-query -W -f='${Version}' santa-hello)" = 1.0-1 ] && pass "explicit older version selected"
apt-get install -y --only-upgrade santa-hello >/dev/null 2>&1 && [ "$(dpkg-query -W -f='${Version}' santa-hello)" = 1.1-1 ] && pass "upgrade to 1.1-1"
apt-get install -y santa-zst santa-gz santa-plain santa-predep >/dev/null 2>&1 && pass "zstd/gzip/uncompressed packages and Pre-Depends install"
apt-get install -y santa-epoch >/dev/null 2>&1 && [ "$(dpkg-query -W -f='${Version}' santa-epoch)" = 1:0.9-1 ] && pass "epoch ordering 1:0.9-1 > 2.0-1"
grep -rq by-hash /var/lib/apt/lists 2>/dev/null || true
echo "verification: $(apt-config dump | grep -i 'Acquire::By-Hash' || echo default)"
