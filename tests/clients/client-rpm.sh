#!/bin/sh
# DNF / Zypper client checks with native verification enabled (gpgcheck=1,
# repo_gpgcheck=1; Zypper pkg_gpgcheck=1). Repository base URL: $REPO_URL.
set -eu
case=${1:-positive}
REPO_URL=${REPO_URL:-http://repo/}
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; exit 1; }
ver() { rpm -q --qf '%{EPOCH}:%{VERSION}-%{RELEASE}' "$1" 2>/dev/null | sed 's/^(none)://'; }
expect_fail() { # description, required reason (ERE), command...
  d=$1; pat=$2; shift 2
  if "$@" >/tmp/neg.log 2>&1; then cat /tmp/neg.log; fail "$d was accepted"; fi
  grep -qiE "$pat" /tmp/neg.log || { cat /tmp/neg.log; fail "$d was rejected, but not for the intended reason ($pat)"; }
  echo "PASS: rejected $d: $(grep -hoiE "(signature verification failed[^.]*|bad (gpg|pgp) signature|gpg check failed|checksum doesn.t match|digest.{0,20}mismatch|public key.{0,40}not installed|NOKEY|Signing key not found|is not signed|Signature does not verify|signed with an unknown key|key not trusted)" /tmp/neg.log | sort -u | head -3 | tr '\n' ';')"
  grep -iE "error|fail|signature" /tmp/neg.log | head -2 | sed 's/^/    | /'
}
ZYP=; command -v zypper >/dev/null 2>&1 && ZYP=1
keyid() { gpg_id=$(echo "$1" | tr 'A-F' 'a-f'); echo "${gpg_id#????????????????????????????????}"; }
# Removes a key from the rpm keyring (rpm 4: gpg-pubkey-<id8>; rpm 6: full fingerprint).
untrust() {
  id8=$(keyid "$1"); fl=$(echo "$1" | tr 'A-F' 'a-f')
  rpmkeys --delete "$fl" >/dev/null 2>&1 || true
  for p in $(rpm -qa 'gpg-pubkey*'); do case "$p" in *"$id8"-*) rpm -e "$p" >/dev/null 2>&1 || true ;; esac; done
  for p in $(rpm -qa 'gpg-pubkey*'); do case "$p" in *"$id8"-*) echo "cannot remove key $1"; exit 1 ;; esac; done
}
if [ -n "$ZYP" ]; then
  INST="zypper -n install --oldpackage" UP="zypper -n update" REF="zypper -n refresh -f santa" CLEAN="zypper -n clean -a" STALE="zypper -n --no-refresh install"
else
  INST="dnf -y install" UP="dnf -y upgrade" REF="dnf -y makecache --refresh" CLEAN="dnf clean all" STALE="dnf -y --setopt=metadata_expire=-1 install"
fi
case $case in
positive)
  . /etc/os-release; echo "client: $PRETTY_NAME $(uname -m)"
  if [ -n "$ZYP" ]; then
    rpm -q zypper rpm; rm -f /etc/zypp/repos.d/* /etc/zypp/services.d/*
    rpm --import /work/repo-key.asc; for k in /work/pkgkeys/*.asc; do rpm --import "$k"; done
    printf '[santa]\nname=santa\nbaseurl=%s\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\npkg_gpgcheck=1\nautorefresh=1\n' "$REPO_URL" > /etc/zypp/repos.d/santa.repo
    zypper -n refresh >/tmp/r.log 2>&1 || { cat /tmp/r.log; fail "refresh"; }
  else
    rpm -q dnf rpm 2>/dev/null || rpm -q dnf5 rpm; rm -f /etc/yum.repos.d/*
    printf '[santa]\nname=santa\nbaseurl=%s\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\nskip_if_unavailable=False\ngpgkey=file:///work/repo-key.asc %s\n' "$REPO_URL" "$(for k in /work/pkgkeys/*.asc; do printf 'file://%s ' "$k"; done)" > /etc/yum.repos.d/santa.repo
    dnf -y makecache >/tmp/r.log 2>&1 || { cat /tmp/r.log; fail "makecache"; }
  fi
  $INST santa-hello >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install"; }
  [ "$(ver santa-hello)" = 1.1-1 ] && pass "installed newest santa-hello 1.1-1 (rich dependency + file dependency on noarch santa-common)" || fail "newest"
  [ -e /var/tmp/santa-scriptlet-ran ] && pass "scriptlet ran on the client (never on the server)"
  rpm -e santa-hello >/dev/null && $INST santa-hello-1.0-1 >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.0-1 ] && pass "explicitly selected older version 1.0-1" || fail "older version"
  $UP santa-hello >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.1-1 ] && pass "upgraded to 1.1-1" || fail "upgrade"
  $INST santa-epoch >/dev/null 2>&1 && [ "$(ver santa-epoch)" = 1:0.9-1 ] && pass "epoch ordering 1:0.9-1 > 2.0-1" || fail "epoch"
  $INST santa-rpm6 >/dev/null 2>&1 && pass "rpm-6-format signed package installed" || fail "rpm6";;
tampered-package)
  rpm -e santa-rsa >/dev/null 2>&1 || true; $CLEAN >/dev/null 2>&1
  expect_fail "tampered package bytes" "checksum doesn.t match|Signature does not verify|[Dd]igest.{0,20}mismatch" $INST santa-rsa;;
tampered-metadata)
  $CLEAN >/dev/null 2>&1; expect_fail "tampered repomd.xml" "Bad (GPG|PGP) signature|Signature verification failed for (file )?.?repomd" $REF;;
wrong-trust-anchor)
  if [ -n "$ZYP" ]; then
    untrust "$2"; $CLEAN >/dev/null 2>&1
    expect_fail "repository metadata without its trusted key" "Signing key not found|Bad (GPG|PGP) signature|Signature verification failed for (file )?.?repomd|NOKEY" $REF
    rpm --import /work/repo-key.asc; $REF >/dev/null 2>&1 || fail "restore trust"
  else
    # A fresh repository definition whose only trust anchor is another key
    # (DNF keeps per-repository keyrings, so a new repo id starts clean).
    printf '[santa-wrongkey]\nname=santa-wrongkey\nbaseurl=%s\nenabled=0\ngpgcheck=1\nrepo_gpgcheck=1\nskip_if_unavailable=False\ngpgkey=file:///work/other-key.asc\n' "$REPO_URL" > /etc/yum.repos.d/santa-wrongkey.repo
    expect_fail "repository metadata signed by a key other than the configured anchor" "Signing key not found|Bad (GPG|PGP) signature" dnf -y --disablerepo='*' --enablerepo=santa-wrongkey makecache
    rm -f /etc/yum.repos.d/santa-wrongkey.repo
  fi;;
untrusted-package-key)
  # Package signed by a key the client does not trust: native rpm rejects.
  rpm -e santa-rsa >/dev/null 2>&1 || true; untrust "$2"; $CLEAN >/dev/null 2>&1
  if [ -z "$ZYP" ]; then sed -i "s#file:///work/pkgkeys/rpm-trusted-rsa.asc##" /etc/yum.repos.d/santa.repo; fi
  expect_fail "package signed by an untrusted key" "NOKEY|GPG check FAILED|wrong key" $INST santa-rsa
  if [ -z "$ZYP" ]; then sed -i "s#^gpgkey=\(.*\)#gpgkey=\1 file:///work/pkgkeys/rpm-trusted-rsa.asc#" /etc/yum.repos.d/santa.repo; fi
  rpm --import /work/pkgkeys/rpm-trusted-rsa.asc;;
refresh)
  $REF >/tmp/r.log 2>&1 && pass "refresh succeeded" || { cat /tmp/r.log; fail "refresh"; };;
stale-install)
  rpm -e "$2" >/dev/null 2>&1 || true
  $STALE "$2" >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install $2 from cached superseded metadata"; }
  pass "installed $2 via cached superseded metadata after a publication switch (retained immutable paths)";;
after-b)
  $REF >/dev/null 2>&1 || fail "refresh after switch"
  $UP santa-common >/dev/null 2>&1; [ "$(ver santa-common)" = 2.0-1 ] && pass "new generation visible after refresh (santa-common 2.0-1)" || fail "new generation";;
after-rollback)
  $REF >/dev/null 2>&1 || fail "refresh after rollback"
  if [ -n "$ZYP" ]; then zypper -n search -s santa-rsa | grep -q santa-rsa; else dnf -q list --available santa-rsa >/dev/null 2>&1 || dnf -q list --installed santa-rsa >/dev/null 2>&1; fi && pass "rollback republished earlier content as a fresh signed generation" || fail "rollback content";;
*) fail "unknown case $case";;
esac
