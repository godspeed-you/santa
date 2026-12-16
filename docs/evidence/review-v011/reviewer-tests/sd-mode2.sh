dpkg -i /pkg/santa_0.1.1_amd64.deb >/dev/null 2>&1
mkdir -p /srv/p/generic; echo x > /srv/p/generic/a; chmod -R a+rX /srv/p
printf 'config_version = 1\npublished_root = "/srv/p"\nlisten = ["127.0.0.1:18%s"]\n' > /dev/null
run() { name=$1; port=$2; shift 2; printf 'config_version = 1\npublished_root = "/srv/p"\nlisten = ["127.0.0.1:%s"]\n' $port > /tmp/$name.toml
  systemd-run --quiet --unit=rv-$name -p User=nobody "$@" /usr/bin/santa serve --config /tmp/$name.toml; sleep 1.5
  echo "$name: $(journalctl -u rv-$name --no-pager -o cat | grep -o '"containment":"[^"]*"' | head -1) $(journalctl -u rv-$name --no-pager -o cat | grep -io 'error[^"]*' | head -1)"; systemctl stop rv-$name 2>/dev/null; }
run nofilter 18001
run sysservice 18002 -p SystemCallFilter=@system-service
run filesystem 18003 -p SystemCallFilter=@file-system -p SystemCallFilter=@system-service
run unitset 18004 -p SystemCallFilter=@system-service -p 'SystemCallFilter=~@privileged @resources'
echo "openat2 in @file-system: $(systemd-analyze syscall-filter @file-system | grep -cw openat2); in expanded @system-service: $(systemd-analyze syscall-filter @system-service | grep -cw openat2)"
systemd-analyze syscall-filter @system-service | sed -n 1,12p
