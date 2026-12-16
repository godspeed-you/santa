#!/bin/sh
# Effective service isolation and lifecycle under a real booted systemd
# (SANTA-SPEC-01 §18.5 "Effective systemd acceptance", gate P03).
#
#   sudo tests/packages/systemd-host.sh <santa-0.1.1 package> <older test package> <santa-0.1.0 binary>
#
# Runs as root on a DISPOSABLE booted host or VM (it creates accounts,
# installs and removes packages and starts services). Refuses to run in a
# container or without systemd as PID 1. The older test-only package
# (0.1.1~rc0) contains the published v0.1.0 binary, so the upgrade path is
# a real binary change. Prints exact OS/systemd versions and the effective
# unit properties.
set -u
PKG=$1; OLD=$2; V010=$3
checks=0; failed=0; completed=0
finish() { st=$?
  if [ $completed != 1 ]; then echo "RESULT: FAIL (incomplete, status $st)"; [ $st -ne 0 ] || st=1
  elif [ $failed -ne 0 ]; then echo "RESULT: FAIL ($failed of $checks checks failed)"; st=1
  else echo "RESULT: PASS ($checks checks)"; fi
  exit $st; }
trap finish EXIT
die() { echo "SETUP FAILED: $*"; exit 1; }
ok() { checks=$((checks + 1)); echo "  ok: $*"; }
bad() { checks=$((checks + 1)); failed=$((failed + 1)); echo "  FAIL: $*"; }
check() { d=$1; shift; if "$@" >/tmp/sh.out 2>&1; then ok "$d"; else bad "$d ($(head -c 300 /tmp/sh.out | tr '\n' ' '))"; fi; }
refute() { d=$1; shift; if "$@" >/tmp/sh.out 2>&1; then bad "$d (succeeded: $(head -c 200 /tmp/sh.out | tr '\n' ' '))"; else ok "$d"; fi; }
eq() { if [ "$2" = "$3" ]; then ok "$1 = $2"; else bad "$1: got '$2', expected '$3'"; fi; }
section() { echo "== $*"; }
[ "$(id -u)" = 0 ] || die "must run as root"
[ "$(cat /proc/1/comm)" = systemd ] || die "PID 1 is $(cat /proc/1/comm), not systemd"
virt=$(systemd-detect-virt 2>/dev/null || true)
systemd-detect-virt --container >/dev/null 2>&1 && die "running in a container ($virt): not a booted-systemd proof"
. /etc/os-release
echo "# host: $PRETTY_NAME; kernel $(uname -r) $(uname -m); virtualization: ${virt:-none}"
echo "# systemd: $(systemctl --version | head -1); system state: $(systemctl is-system-running 2>/dev/null)"
if command -v dpkg >/dev/null 2>&1 && [ -f /etc/debian_version ]; then fmt=deb; else fmt=rpm; fi
echo "# package: $(basename $PKG) sha256 $(sha256sum $PKG | cut -c1-64); older test package: $(basename $OLD)"
install_pkg() {
  case $fmt in
    deb) DEBIAN_FRONTEND=noninteractive apt-get install -y -q -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$1" ;;
    rpm) if command -v dnf >/dev/null; then dnf -y --disablerepo='*' install "$1"
         else zypper --non-interactive --no-refresh install --allow-unsigned-rpm "$1"; fi ;;
  esac
}
remove_pkg() {
  case $fmt in
    deb) DEBIAN_FRONTEND=noninteractive apt-get remove -y -q santa ;;
    rpm) if command -v dnf >/dev/null; then dnf -y --disablerepo='*' remove santa; else zypper --non-interactive remove santa; fi ;;
  esac
}
U="santa-manage.service santa-serve.service"
mainpid() { systemctl show -p MainPID --value "$1"; }
status_field() { awk -v k="$2:" '$1==k {print $2}' /proc/$1/status; }
exe_sha() { sha256sum /proc/$1/exe 2>/dev/null | cut -c1-64; }
S() { santa --socket /run/santa/manage.sock "$@"; }
http() { curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:8080$1"; }
content_digest() { find /var/lib/santa /etc/santa/keys /etc/santa/trusted -type f -exec sha256sum {} + 2>/dev/null | sort -k2 | sha256sum | cut -c1-64; }
wait_active() { n=0; until systemctl is-active --quiet "$1"; do n=$((n+1)); [ $n -lt 100 ] || return 1; sleep 0.1; done; }
wait_http() { n=0; until [ "$(http /healthz)" = 200 ]; do n=$((n+1)); [ $n -lt 100 ] || return 1; sleep 0.1; done; }
for u in santa-manage santa-serve santa-test-other; do getent passwd $u >/dev/null && die "$u already exists: use a fresh disposable host"; done
V010SHA=$(sha256sum "$V010" | cut -c1-64)

section "1. installation (older test package with the v0.1.0 binary) does not start or enable anything"
L0=$(ss -ltnH | wc -l)
install_pkg "$OLD" > /tmp/i1.log 2>&1 || { cat /tmp/i1.log; die "install $OLD"; }
for u in $U; do
  eq "$u enabled state after install" "$(systemctl is-enabled $u 2>/dev/null)" disabled
  eq "$u active state after install" "$(systemctl is-active $u 2>/dev/null)" inactive
done
eq "no new listening socket after install" "$(ss -ltnH | wc -l)" "$L0"
eq "/run/santa created by tmpfiles.d" "$(stat -c '%U:%G %a' /run/santa)" "santa-manage:santa-admin 2750"
eq "packaged binary is the v0.1.0 release binary (test package)" "$(sha256sum /usr/bin/santa | cut -c1-64)" "$V010SHA"

section "2. explicit bootstrap and start (operator actions, OPERATIONS.md section 2a)"
runuser -u santa-manage -- santa init --config /etc/santa/manage.toml >/dev/null || die "init"
FPR=$(runuser -u santa-manage -- santa --json key generate --out-dir /etc/santa/keys --uid "booted-systemd test key" | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
[ -n "$FPR" ] || die "key generate"
systemctl start santa-manage.service || die "start manage: $(journalctl -u santa-manage -n 20 --no-pager)"
wait_active santa-manage.service || die "manage not active"
n=0; until S status >/dev/null 2>&1; do n=$((n+1)); [ $n -lt 100 ] || die "socket not ready"; sleep 0.1; done
S repo create tools --type generic --signing-key "$FPR" >/dev/null || die "repo create"
S channel create tools stable >/dev/null || die "channel"
echo "booted-systemd payload" > /tmp/tool.bin
D=$(S --json artifact import --format generic --name tool --pkg-version 1 --variant any --filename tool.bin /tmp/tool.bin | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
S draft add tools stable "$D" >/dev/null && SN=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1) && S publish tools stable --snapshot "$SN" >/dev/null || die "publish"
systemctl start santa-serve.service || die "start serve: $(journalctl -u santa-serve -n 20 --no-pager)"
wait_active santa-serve.service && wait_http || die "serve not ready"
eq "published manifest served" "$(http /generic/tools/stable/manifest.json)" 200
# NF-4: under the packaged unit santa serve must use openat2 on kernels
# >= 5.6 (a seccomp filter of the unit must not force the fallback walk).
mode=$(journalctl -u santa-serve.service --no-pager -o cat 2>/dev/null | grep -o '"containment":"[a-z0-9-]*"' | tail -1)
eq "serve containment mode under the packaged unit (kernel $(uname -r))" "$mode" '"containment":"openat2-resolve-beneath"'

section "3. effective identities and privileges"
MP=$(mainpid santa-manage.service); SP=$(mainpid santa-serve.service)
for p in $MP $SP; do
  u=$(status_field $p Uid); c=$(status_field $p CapEff); b=$(status_field $p CapBnd); nn=$(status_field $p NoNewPrivs); sc=$(status_field $p Seccomp)
  n=$(getent passwd $u | cut -d: -f1)
  [ "$u" != 0 ] && ok "pid $p runs as $n (uid $u), not root" || bad "pid $p runs as root"
  eq "pid $p ($n) CapEff" "$c" 0000000000000000
  eq "pid $p ($n) CapBnd" "$b" 0000000000000000
  eq "pid $p ($n) NoNewPrivs" "$nn" 1
  eq "pid $p ($n) seccomp filter mode" "$sc" 2
done
eq "manage identity" "$(getent passwd $(status_field $MP Uid) | cut -d: -f1):$(getent group $(status_field $MP Gid) | cut -d: -f1)" santa-manage:santa-admin
eq "serve identity" "$(getent passwd $(status_field $SP Uid) | cut -d: -f1):$(getent group $(status_field $SP Gid) | cut -d: -f1)" santa-serve:santa-serve
refute "serve has no supplementary santa-admin group" sh -c "awk '/^Groups:/' /proc/$SP/status | grep -qw $(getent group santa-admin | cut -d: -f3)"
eq "serve listens only on 127.0.0.1:8080" "$(ss -ltnHp | grep "pid=$SP," | awk '{print $4}' | tr '\n' ' ')" "127.0.0.1:8080 "
eq "manage has no TCP sockets" "$(ss -tanHp | grep -c "pid=$MP," || true)" 0

section "4. effective sandbox (inside each service's mount namespace, as root)"
NS() { p=$1; shift; nsenter -t "$p" -m -- "$@"; }
# InaccessiblePaths= overmounts each path with an empty mode-000 node: the
# content is hidden even from root inside the namespace.
check "host view: catalog, signing key and socket exist" sh -c "test -f /var/lib/santa/private/catalog.sqlite3 && ls /etc/santa/keys/*.key >/dev/null && test -S /run/santa/manage.sock"
refute "serve namespace: catalog hidden even from root" NS $SP test -e /var/lib/santa/private/catalog.sqlite3
refute "serve namespace: signing keys hidden even from root" NS $SP sh -c 'ls /etc/santa/keys/*.key'
refute "serve namespace: management socket hidden even from root" NS $SP test -e /run/santa/manage.sock
refute "serve namespace: published tree read-only" NS $SP touch /var/lib/santa/published/x
refute "serve namespace: /etc read-only" NS $SP touch /etc/santa/x
refute "serve namespace: /usr read-only" NS $SP touch /usr/x
touch /tmp/santa-host-marker
refute "serve namespace: private /tmp (host /tmp not visible)" NS $SP test -e /tmp/santa-host-marker
check "serve namespace: published files readable" NS $SP cat /var/lib/santa/published/generic/tools/stable/manifest.json
refute "manage namespace: /etc/santa read-only" NS $MP touch /etc/santa/x
refute "manage namespace: /usr read-only" NS $MP touch /usr/x
touch /root/santa-host-marker
refute "manage namespace: /root content hidden (ProtectHome)" NS $MP test -e /root/santa-host-marker
refute "serve namespace: /root content hidden (ProtectHome)" NS $SP test -e /root/santa-host-marker
rm -f /root/santa-host-marker
check "manage namespace: private root writable" NS $MP sh -c 'touch /var/lib/santa/private/.ns-probe && rm /var/lib/santa/private/.ns-probe'
rm -f /tmp/santa-host-marker
section "4b. file-permission boundary (as the serving identity, outside the namespace)"
SV() { setpriv --reuid=santa-serve --regid="$(id -g santa-serve)" --init-groups --no-new-privs "$@"; }
for path in /var/lib/santa/private /etc/santa/keys /run/santa; do refute "santa-serve cannot list $path" SV ls "$path"; done
refute "santa-serve cannot use the management socket" SV santa --socket /run/santa/manage.sock status
refute "santa-serve cannot modify publications" SV touch /var/lib/santa/published/generic/x
section "4c. management socket authorization"
useradd --system --no-create-home --shell /usr/sbin/nologin santa-test-other
refute "a local user outside santa-admin cannot reach the socket" runuser -u santa-test-other -- santa --socket /run/santa/manage.sock status
usermod -a -G santa-admin santa-test-other
check "a santa-admin member can use the socket" runuser -u santa-test-other -- santa --socket /run/santa/manage.sock status
userdel santa-test-other

section "5. distribution continues with management stopped; manual restart"
systemctl stop santa-manage.service
eq "manage stopped" "$(systemctl is-active santa-manage.service)" inactive
eq "serve still answers with management stopped" "$(http /generic/tools/stable/manifest.json)" 200
systemctl restart santa-serve.service && wait_active santa-serve.service && wait_http
eq "serve restarted without management (needs no management start)" "$(http /generic/tools/stable/manifest.json)" 200
systemctl start santa-manage.service && wait_active santa-manage.service
n=0; until S status >/dev/null 2>&1; do n=$((n+1)); [ $n -lt 100 ] || break; sleep 0.1; done
check "manage restarted" S status
P1=$(mainpid santa-manage.service); systemctl restart santa-manage.service; wait_active santa-manage.service
[ "$(mainpid santa-manage.service)" != "$P1" ] && ok "systemctl restart gives a new manage process" || bad "restart"

section "6. upgrade to 0.1.1 does not restart or enable anything by itself"
systemctl enable santa-manage.service santa-serve.service >/dev/null 2>&1
MP=$(mainpid santa-manage.service); SP=$(mainpid santa-serve.service)
eq "running manage binary before upgrade = v0.1.0" "$(exe_sha $MP)" "$V010SHA"
BEFORE=$(content_digest)
# needrestart (default on Ubuntu 24.04) restarts services whose binary was
# replaced after an apt run, by system policy, outside the package. Suspend
# it for this step to test the package's own behaviour; the operator-side
# opt-out is documented in docs/OPERATIONS.md section 2a.
if command -v needrestart >/dev/null 2>&1; then
  echo "  note: needrestart present ($(needrestart -v 2>&1 | grep -m1 -o 'needrestart v[0-9.]*' || echo unknown version)); suspended for the upgrade (NEEDRESTART_SUSPEND=1)"
  export NEEDRESTART_SUSPEND=1
fi
install_pkg "$PKG" > /tmp/up.log 2>&1 || { cat /tmp/up.log; die "upgrade"; }
unset NEEDRESTART_SUSPEND
grep 'santa:' /tmp/up.log | sed 's/^/    | /'
eq "manage not restarted by the upgrade (same MainPID)" "$(mainpid santa-manage.service)" "$MP"
eq "serve not restarted by the upgrade (same MainPID)" "$(mainpid santa-serve.service)" "$SP"
check "upgrade warns that running services use the previous binary" grep -q 'runs the previous binary' /tmp/up.log
case $(readlink /proc/$SP/exe) in *"(deleted)"*) ok "serve still runs the replaced (old) binary: $(readlink /proc/$SP/exe)" ;; *) bad "serve exe $(readlink /proc/$SP/exe)" ;; esac
for u in $U; do eq "$u still enabled (operator choice kept)" "$(systemctl is-enabled $u)" enabled; done
eq "state unchanged by the upgrade" "$(content_digest)" "$BEFORE"
systemctl restart $U && wait_active santa-manage.service && wait_active santa-serve.service && wait_http
eq "after explicit restart manage runs 0.1.1" "$(exe_sha $(mainpid santa-manage.service))" "$(sha256sum /usr/bin/santa | cut -c1-64)"
eq "after explicit restart serve runs 0.1.1" "$(exe_sha $(mainpid santa-serve.service))" "$(sha256sum /usr/bin/santa | cut -c1-64)"
n=0; until S status >/dev/null 2>&1; do n=$((n+1)); [ $n -lt 100 ] || break; sleep 0.1; done
check "running management version reported as 0.1.1" sh -c "santa --socket /run/santa/manage.sock --json server-version | grep -q '\"version\": \"0.1.1\"'"
eq "publication served by 0.1.1" "$(http /generic/tools/stable/manifest.json)" 200

section "7. effective unit properties (record)"
for u in $U; do
  echo "  -- $u"; systemctl show "$u" -p User -p Group -p NoNewPrivileges -p CapabilityBoundingSet -p AmbientCapabilities \
    -p ProtectSystem -p ProtectHome -p PrivateTmp -p PrivateDevices -p ProtectKernelTunables -p ProtectKernelModules \
    -p ProtectControlGroups -p ProtectProc -p ProcSubset -p RestrictAddressFamilies -p RestrictNamespaces \
    -p MemoryDenyWriteExecute -p LockPersonality -p InaccessiblePaths -p ReadWritePaths -p ReadOnlyPaths \
    -p IPAddressDeny -p IPAddressAllow -p RuntimeDirectory -p RuntimeDirectoryMode -p RuntimeDirectoryPreserve -p UMask | sed 's/^/     /'
  echo "     exposure: $(systemd-analyze security "$u" 2>/dev/null | tail -1)"
done

section "8. removal stops and disables, keeps state; reinstallation needs explicit start"
# Digest after a clean stop (management checkpoints its catalog on shutdown).
systemctl stop $U; BEFORE=$(content_digest); systemctl start $U
wait_active santa-manage.service && wait_active santa-serve.service || die "restart before removal"
UIDS="$(id -u santa-manage) $(id -u santa-serve)"
remove_pkg > /tmp/rm.log 2>&1 || { cat /tmp/rm.log; die "remove"; }
for u in $U; do
  eq "$u inactive after removal" "$(systemctl is-active $u 2>/dev/null)" inactive
  refute "$u not enabled after removal" systemctl is-enabled --quiet $u
done
eq "no santa process after removal" "$(pgrep -x santa | wc -l)" 0
eq "state, keys and trust material preserved" "$(content_digest)" "$BEFORE"
eq "accounts preserved" "$(id -u santa-manage) $(id -u santa-serve)" "$UIDS"
install_pkg "$PKG" > /tmp/re.log 2>&1 || { cat /tmp/re.log; die "reinstall"; }
for u in $U; do eq "$u not started by reinstallation" "$(systemctl is-active $u 2>/dev/null)" inactive; done
systemctl start $U && wait_active santa-manage.service && wait_active santa-serve.service && wait_http
eq "preserved publication served after reinstallation" "$(http /generic/tools/stable/manifest.json)" 200
n=0; until S status >/dev/null 2>&1; do n=$((n+1)); [ $n -lt 100 ] || break; sleep 0.1; done
check "preserved catalog used after reinstallation" sh -c "santa --socket /run/santa/manage.sock --json repo list | grep -q '\"name\": \"tools\"'"
systemctl stop $U
completed=1
