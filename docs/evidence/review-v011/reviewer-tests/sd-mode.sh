systemd-analyze syscall-filter @system-service | grep -E '^\s+@file-system' | head -1
dpkg -i /pkg/santa_0.1.1_amd64.deb >/dev/null 2>&1; systemctl start santa-serve; sleep 2
journalctl -u santa-serve --no-pager -o cat | grep -o '"containment":"[^"]*"' | head -1
