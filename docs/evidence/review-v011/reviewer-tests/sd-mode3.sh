dpkg -i /pkg/santa_0.1.1_amd64.deb >/dev/null 2>&1
mkdir -p /var/lib/santa/published/generic; echo x > /var/lib/santa/published/generic/a
n=0
grep -E '^[A-Z][A-Za-z]+=' /usr/lib/systemd/system/santa-serve.service | grep -vE '^(Type|User|Group|ExecStart|Restart|RestartSec|Description|Documentation|After|WantedBy)=' | while IFS= read -r prop; do
  n=$((n+1)); port=$((18100+n))
  printf 'config_version = 1\npublished_root = "/var/lib/santa/published"\nlisten = ["127.0.0.1:%s"]\n' $port > /tmp/c$n.toml; chmod 644 /tmp/c$n.toml
  systemd-run --quiet --unit=rv$n -p User=santa-serve -p Group=santa-serve -p "$prop" /usr/bin/santa serve --config /tmp/c$n.toml 2>/dev/null; sleep 1.2
  m=$(journalctl -u rv$n --no-pager -o cat | grep -o '"containment":"[^"]*"' | head -1); [ -n "$m" ] || m="(no start: $(journalctl -u rv$n --no-pager -o cat | tail -n 1 | cut -c1-80))"
  echo "$prop -> $m"; systemctl stop rv$n 2>/dev/null
done
