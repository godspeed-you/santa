set -u
P=/pkg/santa-0.1.1-1.x86_64.rpm; OLD=/old/santa-0.1.1~rc0-1.x86_64.rpm
s() { stat -c '%U:%G %a' /etc/santa 2>/dev/null || echo absent; }
case $1 in
fresh) rpm -i $P >/dev/null 2>&1; echo "fresh install: rc=$? /etc/santa $(s); config files: $(ls /etc/santa | tr '\n' ' ')";
       rpm -V santa | grep -E '/etc/santa$' | sed 's/^/  rpm -V: /'
       rpm -e santa >/dev/null 2>&1; echo "after erase: /etc/santa $(s) ($(ls /etc/santa 2>/dev/null | tr '\n' ' '))" ;;
existing) mkdir -m 0750 /etc/santa; chgrp daemon /etc/santa; echo "before: $(s)"; rpm -i $P >/tmp/o 2>&1; echo "install rc=$?; after: $(s)"; grep -m2 WARNING /tmp/o | sed 's/^/  /' ;;
upgrade) rpm -i $OLD >/dev/null 2>&1; chmod 0750 /etc/santa; chgrp daemon /etc/santa; echo "older test package 0.1.1~rc0 installed, set to $(s)"; rpm -U $P >/dev/null 2>&1; echo "upgrade to rc.2 rc=$?; after: $(s)" ;;
esac
