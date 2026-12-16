# Published v0.1.0 binary under systemd with the v0.1.0 unit's hardening (RestrictSUIDSGID=yes etc.),
# swap race by root (stands in for any identity with write access to the published tree). Synthetic files.
P=/srv/pub; O=/srv/outside
mkdir -p $P/generic/swapdir $O; echo inside > $P/generic/swapdir/a.txt; echo SECRET > $O/a.txt; ln -s ../../outside $P/generic/swaplink
chmod -R a+rX /srv
printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:18200"]\n' $P > /tmp/s.toml; chmod 644 /tmp/s.toml
systemd-run --quiet --unit=rv011 -p User=nobody -p NoNewPrivileges=yes -p RestrictSUIDSGID=yes -p ProtectSystem=strict -p SystemCallFilter=@system-service -p 'SystemCallFilter=~@privileged @resources' /bin011/santa-0.1.1-x86_64-linux-musl serve --config /tmp/s.toml
sleep 2; echo "v0.1.1 candidate under systemd: $(journalctl -u rv011 --no-pager -o cat | grep -o '"containment":"[^"]*"' | head -1)"
/rt/swapper $P/generic & M=$!
s=0; i=0; n=0
for c in 1 2 3 4; do ( k=0; while [ $k -lt 3000 ]; do curl -s http://127.0.0.1:18200/generic/swapdir/a.txt; echo; k=$((k+1)); done > /tmp/out.$c ) & done; wait $(jobs -p | grep -v "^$M$") 2>/dev/null
sleep 1; kill $M
cat /tmp/out.* | sort | uniq -c
