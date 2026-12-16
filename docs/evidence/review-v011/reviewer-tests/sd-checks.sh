#!/bin/sh
# Reviewer checks under a booted systemd (PID 1) in a disposable privileged container.
#   sd-checks.sh needrestart|gid0
set -u
DEB=/pkg/santa_0.1.1_amd64.deb
echo "# PID1=$(cat /proc/1/comm) $(systemctl --version | head -1); state $(systemctl is-system-running 2>/dev/null); virt $(systemd-detect-virt 2>/dev/null)"
case $1 in
needrestart)
  dpkg -i $DEB >/dev/null 2>&1 || { echo "install failed"; exit 1; }
  systemctl enable --now santa-serve.service >/dev/null 2>&1; sleep 2
  echo "serve active: $(systemctl is-active santa-serve) MainPID $(systemctl show -p MainPID --value santa-serve) uid/gid $(awk '/^Uid|^Gid/{printf "%s %s ", $1, $2}' /proc/$(systemctl show -p MainPID --value santa-serve)/status) CapEff $(awk '/^CapEff/{print $2}' /proc/$(systemctl show -p MainPID --value santa-serve)/status) NoNewPrivs $(awk '/^NoNewPrivs/{print $2}' /proc/$(systemctl show -p MainPID --value santa-serve)/status)"
  P=$(systemctl show -p MainPID --value santa-serve); n=$(nsenter -t $P -m ls /var/lib/santa/private 2>&1 | head -1); echo "serve mount ns, /var/lib/santa/private: ${n:-<empty>}"
  for round in without-override with-override; do
    [ $round = with-override ] && { mkdir -p /etc/needrestart/conf.d; echo '$nrconf{override_rc}{qr(^santa-(manage|serve)\.service$)} = 0;' > /etc/needrestart/conf.d/santa.conf; }
    before=$(systemctl show -p MainPID --value santa-serve)
    DEBIAN_FRONTEND=noninteractive apt-get install -y -q --reinstall $DEB > /tmp/apt.log 2>&1; rc=$?
    sleep 2; after=$(systemctl show -p MainPID --value santa-serve)
    echo "$round: apt exit $rc; MainPID $before -> $after; $( [ "$before" = "$after" ] && echo 'NOT restarted' || echo 'RESTARTED by system policy'); exe: $(readlink /proc/$after/exe)"
    grep -iE 'restarting|santa-serve|needrestart' /tmp/apt.log | head -4 | sed 's/^/    | /'
    systemctl restart santa-serve; sleep 1
  done
  echo "needrestart conf.d content: $(cat /etc/needrestart/conf.d/santa.conf)"
  echo "other needrestart settings untouched: $(ls /etc/needrestart/conf.d/)"
  ;;
gid0)
  groupadd -o -g 0 santa-serve; useradd --system --no-create-home --shell /usr/sbin/nologin -g nogroup santa-serve
  dpkg -i $DEB > /tmp/i.log 2>&1; echo "dpkg exit $?"
  systemctl start santa-serve.service; sleep 2
  P=$(systemctl show -p MainPID --value santa-serve)
  echo "serve active: $(systemctl is-active santa-serve); /proc/$P/status: $(awk '/^Uid|^Gid|^Groups/{printf "%s %s ", $1, $2}' /proc/$P/status)"
  ;;
esac
