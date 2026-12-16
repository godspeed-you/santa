rpm -i /pkg/santa-0.1.1-1.x86_64.rpm >/dev/null 2>&1
mkdir -p /var/lib/santa/published/generic; echo x > /var/lib/santa/published/generic/a
echo "# $(systemctl --version | head -1); kernel $(uname -r)"
for p in "RestrictSUIDSGID=no" "RestrictSUIDSGID=yes"; do
  mkdir -p /run/systemd/system/santa-serve.service.d; printf '[Service]\n%s\n' "$p" > /run/systemd/system/santa-serve.service.d/rv.conf
  systemctl daemon-reload; systemctl restart santa-serve; sleep 2
  echo "packaged santa-serve.service with $p: $(journalctl -u santa-serve --no-pager -o cat | grep -o '"containment":"[^"]*"' | tail -n 1) (active: $(systemctl is-active santa-serve))"
done
