#!/bin/sh
# Reviewer: conflicting pre-existing identities vs rc.2 package scripts. Disposable container, package at /pkg.
set -u
pkg=/pkg/$1; case=$2
case $pkg in *.rpm) inst() { rpm -i "$pkg"; }; st() { rpm -q santa 2>&1 | tail -n1; };; *.deb) inst() { dpkg -i "$pkg"; }; st() { dpkg-query -W -f='${Status}' santa 2>&1; };; esac
NG=$(getent group nogroup >/dev/null && echo nogroup || echo nobody)
nl=$( [ -x /usr/sbin/nologin ] && echo /usr/sbin/nologin || echo /sbin/nologin )
case $case in
  gid0-group) groupadd -o -g 0 santa-serve; useradd --system -M -s $nl -g $NG santa-serve ;;
  primary-nogroup) useradd --system -M -s $nl -g $NG santa-serve ;;
  supplementary) groupadd --system santa-serve; useradd --system -M -s $nl -g santa-serve -G $( getent group adm >/dev/null && echo adm || echo wheel) santa-serve ;;
  manage-extra-group) groupadd --system santa-manage; useradd --system -M -s $nl -g santa-manage -G $( getent group adm >/dev/null && echo adm || echo wheel) santa-manage ;;
  shared-uid) groupadd --system santa-manage; useradd --system -M -s $nl -o -u $(id -u daemon 2>/dev/null || echo 2) -g santa-manage santa-manage ;;
  shared-gid) groupadd -o -g $(getent group daemon | cut -d: -f3) --system santa-serve ;;
  stale-admin-member) groupadd --system santa-admin; sed -i 's/^\(santa-admin:[^:]*:[^:]*:\)$/\1santa-serve/' /etc/group ;;
  leftover-group) groupadd --system santa-serve ;;
  leftover-group-members) groupadd --system santa-serve; sed -i 's/^\(santa-serve:[^:]*:[^:]*:\)$/\1daemon/' /etc/group ;;
  clean) ;;
esac
inst > /tmp/o 2>&1; rc=$?
printf '%-24s exit %s; state: %s; ' "$case" "$rc" "$(st)"
grep -m2 'santa: ERROR' /tmp/o | sed 's/santa: ERROR: //' | tr '\n' ' '
[ $rc -eq 0 ] && { P=; printf '| serve=%s groups=%s manage=%s' "$(id santa-serve 2>&1 | tr ' ' ',')" "$(getent group santa-serve)" "$(id santa-manage 2>&1 | tr ' ' ',')"; }
echo
