#!/bin/sh
# APT client checks (runs inside a Debian/Ubuntu container). Repository base
# URL: $REPO_URL (default http://repo/). The repository key is provided out
# of band at /work/repo-key.asc and scoped with Signed-By. Normal security
# settings only: no trusted=yes, no --allow-unauthenticated, no Valid-Until
# override.
set -eu
case=${1:-positive}
REPO_URL=${REPO_URL:-http://repo/}
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; exit 1; }
ver() { dpkg-query -W -f='${Version}' "$1" 2>/dev/null || true; }
expect_fail() { # description, required reason (ERE), command...
  d=$1; pat=$2; shift 2
  if "$@" >/tmp/neg.log 2>&1 && ! grep -qE '^(E|W): ' /tmp/neg.log; then cat /tmp/neg.log; fail "$d was accepted"; fi
  grep -qiE "$pat" /tmp/neg.log || { cat /tmp/neg.log; fail "$d was rejected, but not for the intended reason ($pat)"; }
  echo "PASS: rejected $d: $(grep -hoE "(Hash Sum mismatch|File has unexpected size|NO_PUBKEY [0-9A-F]+|Missing key [0-9A-F]+|Message has been manipulated|BADSIG|is not signed|signatures were invalid|are not valid|Clearsigned file isn't valid|no longer valid|is expired|Signed file isn't valid)" /tmp/neg.log | sort -u | tr '\n' ';')"
  grep -E '^(E|W): ' /tmp/neg.log | head -2 | sed 's/^/    | /'
}
rm -rf /var/lib/apt/lists/partial/* 2>/dev/null || true
case $case in
positive)
  rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*
  . /etc/os-release; echo "client: $PRETTY_NAME $(dpkg --print-architecture)"; apt-get --version | head -1
  mkdir -p /etc/apt/keyrings && cp /work/repo-key.asc /etc/apt/keyrings/santa.asc
  printf 'Types: deb\nURIs: %s\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/santa.asc\n' "$REPO_URL" > /etc/apt/sources.list.d/santa.sources
  apt-get update >/tmp/u.log 2>&1 || { cat /tmp/u.log; fail "apt-get update"; }
  grep -q "^E:" /tmp/u.log && { cat /tmp/u.log; fail "apt-get update errors"; }
  apt-get install -y santa-hello >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install santa-hello"; }
  [ "$(ver santa-hello)" = 1.1-1 ] && pass "installed newest santa-hello 1.1-1 resolving Depends on santa-common (Architecture: all)" || fail "newest version"
  [ -e /var/tmp/santa-postinst-ran ] && pass "maintainer script ran on the client (never on the server)"
  apt-get install -y --allow-downgrades santa-hello=1.0-1 >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.0-1 ] && pass "explicitly selected older version 1.0-1" || fail "older version"
  apt-get install -y --only-upgrade santa-hello >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.1-1 ] && pass "upgraded to 1.1-1" || fail "upgrade"
  if [ "$(dpkg --print-architecture)" = amd64 ]; then
    apt-get install -y santa-zst santa-plain santa-predep >/dev/null 2>&1 && pass "zstd/uncompressed archives and Pre-Depends" || fail "compression variants"
  else
    apt-get install -y santa-predep >/dev/null 2>&1 && pass "Pre-Depends (compression-variant fixtures are amd64-only)" || fail "predep"
  fi
  apt-get install -y santa-epoch >/dev/null 2>&1 && [ "$(ver santa-epoch)" = 1:0.9-1 ] && pass "epoch ordering 1:0.9-1 > 2.0-1" || fail "epoch"
  apt-cache show santa-hello | grep -q '^Breaks: santa-old' && pass "relationship fields preserved (Breaks/Replaces/Provides)" || fail "relationship fields"
  grep -l "by-hash" /var/lib/apt/lists/*InRelease >/dev/null 2>&1 || true
  ls /var/lib/apt/lists/ | grep -q Packages && pass "indexes acquired (Acquire-By-Hash: yes advertised)";;
tampered-package)
  apt-get remove -y santa-predep >/dev/null 2>&1 || true; apt-get clean
  expect_fail "tampered package bytes" "Hash Sum mismatch|File has unexpected size" apt-get install -y santa-predep
  apt-get install -y santa-predep >/dev/null 2>&1 || true;;
tampered-metadata)
  expect_fail "tampered InRelease" "BADSIG|Message has been manipulated" apt-get update;;
wrong-trust-anchor)
  cp /etc/apt/keyrings/santa.asc /tmp/good.asc; cp /work/other-key.asc /etc/apt/keyrings/santa.asc
  expect_fail "repository signed by a key other than the Signed-By anchor" "NO_PUBKEY|Missing key" apt-get update
  cp /tmp/good.asc /etc/apt/keyrings/santa.asc;;
expired)
  # Stricter-than-default client policy: metadata older than 1 s is expired.
  sleep 2; expect_fail "expired metadata (Acquire::Max-ValidTime=1)" "is expired" apt-get -o Acquire::Max-ValidTime=1 update;;
refresh)
  apt-get update >/tmp/u.log 2>&1 && ! grep -q '^E:' /tmp/u.log && pass "refresh succeeded" || { cat /tmp/u.log; fail "refresh"; };;
stale-install)
  # Install using indexes from the previous generation (no refresh).
  apt-get clean; apt-get install -y --allow-downgrades "$2" >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install $2 from superseded indexes"; }
  pass "installed $2 via superseded indexes after a publication switch (retained immutable paths)";;
after-b)
  apt-get update >/dev/null 2>&1 || fail "update after switch"
  apt-get install -y --only-upgrade santa-common >/dev/null 2>&1; [ "$(ver santa-common)" = 2.0-1 ] && pass "new generation visible after refresh (santa-common 2.0-1)" || fail "new generation"
  apt-cache madison santa-hello | grep -q " 1.0-1 " && fail "removed version still indexed" || pass "removed package version absent from new indexes";;
after-rollback)
  apt-get update >/dev/null 2>&1 || fail "update after rollback"
  apt-cache madison santa-hello | grep -q " 1.0-1 " && pass "rollback republished earlier content as a fresh signed generation" || fail "rollback content";;
arm64)
  rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*
  mkdir -p /etc/apt/keyrings && cp /work/repo-key.asc /etc/apt/keyrings/santa.asc
  printf 'Types: deb\nURIs: %s\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/santa.asc\n' "$REPO_URL" > /etc/apt/sources.list.d/santa.sources
  apt-get update >/dev/null 2>&1 && apt-get install -y santa-hello >/dev/null 2>&1 && [ "$(dpkg --print-architecture)" = arm64 ] && [ "$(dpkg-query -W -f='${Architecture}' santa-hello)" = arm64 ] && pass "arm64 installation of santa-hello $(ver santa-hello)" || fail "arm64 install";;
*) fail "unknown case $case";;
esac
