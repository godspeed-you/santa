#!/bin/sh
# Reviewer reproduction of failed installs (disposable container, package at /pkg).
#   pkg-failure-cases.sh <package-file> <case>
set -u
pkg=/pkg/$1; case=$2
case $pkg in *.rpm) inst() { rpm -i "$pkg"; }; st() { rpm -q santa 2>&1; };; *.deb) inst() { dpkg -i "$pkg"; }; st() { dpkg-query -W -f='${Status}' santa 2>&1; };; esac
nl=$( [ -x /usr/sbin/nologin ] && echo /usr/sbin/nologin || echo /sbin/nologin )
case $case in
  shell) useradd --system --shell /bin/bash santa-serve ;;
  symlink) mkdir -p /srv/elsewhere; mkdir -p /var/lib/santa; ln -s /srv/elsewhere /var/lib/santa/private ;;
  leftover-group) groupadd --system santa-serve ;;
esac
echo "case $case on $(. /etc/os-release; echo $PRETTY_NAME)"
inst > /tmp/o 2>&1; rc=$?
grep -E 'santa: ERROR|error|Fehler|failed' /tmp/o | head -6
echo "package manager exit status: $rc; package state: $(st)"
echo "partial state: /usr/bin/santa=$([ -e /usr/bin/santa ] && echo present || echo absent) units=$(ls /usr/lib/systemd/system/santa-* 2>/dev/null | wc -l) accounts: $(getent passwd santa-manage santa-serve | cut -d: -f1 | tr '\n' ' ') groups: $(getent group santa-admin santa-serve santa-manage | cut -d: -f1 | tr '\n' ' ') dirs: $(ls -d /etc/santa /etc/santa/keys /var/lib/santa/private 2>/dev/null | tr '\n' ' ')"
# recovery: remove the conflict, retry
case $case in shell) userdel santa-serve ;; symlink) rm /var/lib/santa/private ;; leftover-group) groupdel santa-serve ;; esac
case $pkg in *.deb) dpkg --configure -a > /tmp/r 2>&1 || true; inst > /tmp/r2 2>&1; r=$?;; *) inst > /tmp/r2 2>&1; r=$?;; esac
echo "after removing the conflict and retrying: exit $r; state $(st); accounts $(getent passwd santa-manage santa-serve | cut -d: -f1 | tr '\n' ' ')"
