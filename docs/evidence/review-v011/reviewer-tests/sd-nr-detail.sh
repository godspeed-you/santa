dpkg -i /pkg/santa_0.1.1_amd64.deb >/dev/null 2>&1; systemctl enable --now santa-serve >/dev/null 2>&1; sleep 2
mkdir -p /etc/needrestart/conf.d
echo '$nrconf{override_rc}{qr(^santa-(manage|serve)\.service$)} = 0;' > /etc/needrestart/conf.d/santa.conf
b=$(systemctl show -p MainPID --value santa-serve)
DEBIAN_FRONTEND=noninteractive apt-get install -y -q --reinstall /pkg/santa_0.1.1_amd64.deb 2>&1 | sed -n '/Restarting services/,$p'
a=$(systemctl show -p MainPID --value santa-serve); echo "MainPID $b -> $a; exe $(readlink /proc/$a/exe)"
