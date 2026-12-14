#!/bin/sh
# Runs inside a DNF or Zypper client container with full native verification.
set -eu
case=${1:-positive}
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; exit 1; }
expect_fail() {
  d=$1; shift
  if "$@" >/tmp/neg.log 2>&1; then cat /tmp/neg.log; fail "$d was accepted"; fi
  echo "PASS: rejected $d: $(grep -hoiE "(signature verification failed|bad signature|gpg check failed|bad gpg signature|checksum mismatch|checksum doesn.t match|digest.{0,20}mismatch|Signature verification failed[^.]*|public key.{0,40}not installed|NOKEY|Downloading successful, but checksum doesn't match|File .* doesn't match the expected checksum|failed to verify|is not signed|Signing key not trusted|GPG signature verification error|Invalid signature|BADSIG|digests? do not match|Package header is not signed|Bad GPG signature)" /tmp/neg.log | sort -u | head -3 | tr '\n' ';')"
  tail -4 /tmp/neg.log | sed 's/^/    | /'
}
if [ "$case" != positive ]; then
  if command -v zypper >/dev/null 2>&1; then
    case $case in
    tampered-metadata|wrong-key) zypper -n clean -a >/dev/null 2>&1; expect_fail "$case" zypper -n refresh -f santa;;
    tampered-package) rpm -e santa-rsa >/dev/null 2>&1 || true; zypper -n clean -a >/dev/null 2>&1; expect_fail "$case" zypper -n install santa-rsa;;
    esac
  else
    case $case in
    tampered-metadata|wrong-key) dnf clean all >/dev/null 2>&1; expect_fail "$case" dnf -y makecache;;
    tampered-package) rpm -e santa-rsa >/dev/null 2>&1 || true; dnf clean packages >/dev/null 2>&1; expect_fail "$case" dnf -y install santa-rsa;;
    esac
  fi
  exit 0
fi
. /etc/os-release; echo "client: $PRETTY_NAME"
ver() { rpm -q --qf '%{EPOCH}:%{VERSION}-%{RELEASE}' "$1" | sed 's/^(none)://'; }
if command -v zypper >/dev/null 2>&1; then
  rpm -q zypper rpm
  rm -f /etc/zypp/repos.d/* /etc/zypp/services.d/*
  rpm --import /work/repo-key.asc   # metadata key, distributed out of band
  for k in /work/pkgkeys/*.asc; do rpm --import "$k"; done
  cat > /etc/zypp/repos.d/santa.repo <<SRC
[santa]
name=santa
baseurl=http://repo/
enabled=1
gpgcheck=1
repo_gpgcheck=1
pkg_gpgcheck=1
autorefresh=1
SRC
  zypper -n refresh 2>&1 | tail -2
  zypper -n install santa-hello >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install"; }
  INST="zypper -n install --oldpackage" UP="zypper -n update"
else
  rpm -q dnf rpm 2>/dev/null || rpm -q dnf5 rpm
  rm -f /etc/yum.repos.d/*
  cat > /etc/yum.repos.d/santa.repo <<SRC
[santa]
name=santa
baseurl=http://repo/
enabled=1
gpgcheck=1
repo_gpgcheck=1
skip_if_unavailable=False
gpgkey=file:///work/repo-key.asc $(for k in /work/pkgkeys/*.asc; do printf 'file://%s ' "$k"; done)
SRC
  dnf -y makecache 2>&1 | tail -2
  dnf -y install santa-hello >/tmp/i.log 2>&1 || { cat /tmp/i.log; fail "install"; }
  INST="dnf -y install" UP="dnf -y upgrade"
fi
[ "$(ver santa-hello)" = 1.1-1 ] && pass "installed newest santa-hello 1.1-1 (rich + file dependency on santa-common)"
rpm -q santa-common >/dev/null && pass "noarch dependency installed"
[ -e /var/tmp/santa-scriptlet-ran ] && pass "scriptlet ran on client"
rpm -e santa-hello >/dev/null && $INST santa-hello-1.0-1 >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.0-1 ] && pass "explicit older version selected"
$UP santa-hello >/dev/null 2>&1 && [ "$(ver santa-hello)" = 1.1-1 ] && pass "upgrade to 1.1-1"
$INST santa-epoch >/dev/null 2>&1 && [ "$(ver santa-epoch)" = 1:0.9-1 ] && pass "epoch ordering 1:0.9-1 > 2.0-1"
$INST santa-rsa santa-rpm6 >/dev/null 2>&1 && pass "RSA-signed and rpm6-signed packages installed"
rpm -qa gpg-pubkey* --qf '%{NAME}-%{VERSION}-%{RELEASE} %{SUMMARY}\n'
