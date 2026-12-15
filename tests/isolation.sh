#!/bin/sh
# Actual role-separation proof (G15/S-104) on a provisioned server: santa
# manage and santa serve run as different non-root users with no-new-privs
# and no capabilities (tests/clients/server-setup.sh). Every check below is
# executed AS the serving identity against the real filesystem and socket.
# Also validates the systemd units offline (verify + security exposure).
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
bin=${SANTA_BIN:-$(ls "$here"/dist/santa-*-x86_64-linux-musl | head -1)}
echo "# binary under test: $(basename "$bin") sha256 $(sha256sum "$bin" | cut -c1-64)"
image=$(image_ref "${1:-debian:12}")
work=$(mktemp -d /tmp/santa-iso.XXXXXX); mkdir -p "$work/ex"; chmod 777 "$work/ex"
c=santa-iso-$$
trap 'docker exec $c sh -c "rm -rf /exchange/*" >/dev/null 2>&1; docker rm -f $c >/dev/null 2>&1; docker network rm $c-net >/dev/null 2>&1; rm -rf "$work"' EXIT
docker network create --internal $c-net >/dev/null
docker run -d --name $c --network $c-net -v "$bin:/usr/local/bin/santa:ro" -v "$here/tests:/santa-tests:ro" -v "$here/packaging:/packaging:ro" -v "$work/ex:/exchange" "$image" sleep 3600 >/dev/null
docker exec $c sh /santa-tests/clients/server-setup.sh >/dev/null
docker exec $c sh -eu -c '
pass() { echo "PASS: $*"; }; fail() { echo "FAIL: $*"; exit 1; }
SERVE="setpriv --reuid=santa-serve --regid=santa-serve --clear-groups --no-new-privs"
MPID=$(cat /run/santa-manage.pid); SPID=$(cat /run/santa-serve.pid)
for p in $MPID $SPID; do
  u=$(awk "/^Uid:/{print \$2}" /proc/$p/status); ce=$(awk "/^CapEff:/{print \$2}" /proc/$p/status); nnp=$(awk "/^NoNewPrivs:/{print \$2}" /proc/$p/status)
  [ "$u" != 0 ] && [ "$ce" = 0000000000000000 ] && [ "$nnp" = 1 ] && pass "pid $p ($(cat /proc/$p/comm)) runs as uid $u ($(getent passwd $u | cut -d: -f1)), CapEff=0, NoNewPrivs=1" || fail "process $p privileges"
done
[ "$(stat -c %U /proc/$MPID)" != "$(stat -c %U /proc/$SPID)" ] && pass "manage and serve run under different users"
deny() { d=$1; shift; if $SERVE "$@" >/dev/null 2>&1; then fail "serve identity could: $d"; else pass "serve identity cannot $d"; fi; }
deny "list the private root" ls /var/lib/santa/private
deny "read the catalog" cat /var/lib/santa/private/catalog.sqlite3
deny "read CAS objects" sh -c "cat /var/lib/santa/private/objects/sha256/*/*"
deny "list signing keys" ls /etc/santa/keys
deny "read a signing key" sh -c "cat /etc/santa/keys/*.key"
deny "reach the management socket directory" ls /run/santa
deny "connect to the management socket" santa --socket /run/santa/manage.sock status
deny "create files in the published root" touch /var/lib/santa/published/x
deny "write published metadata" sh -c "echo x >> /var/lib/santa/published/apt/deb/stable/dists/stable/InRelease"
deny "replace the channel pointer" ln -sfn /tmp /var/lib/santa/published/apt/deb/stable
deny "delete published files" rm -f /var/lib/santa/published/keys/*.asc
deny "read the management process environment" cat /proc/$MPID/environ
$SERVE cat /var/lib/santa/published/apt/deb/stable/dists/stable/InRelease >/dev/null && pass "serve identity can read published files"
# Published tree contains no private material.
if find /var/lib/santa/published -type f \( -name "*.key" -o -name "*.sqlite3*" \) | grep -q .; then fail "private material under published root"; else pass "no keys or catalog under the published root"; fi
grep -rl "PRIVATE KEY" /var/lib/santa/published >/dev/null 2>&1 && fail "private key block published" || pass "no private key material in published files"
# Management (as santa-manage) cannot be reached anonymously over TCP: only the socket.
# Socket ownership from /proc/net/tcp{,6} (uid column), readable without ptrace.
tcp_of() { awk -v u=$(id -u $1) "NR>1 && \$8==u {print \$4, \$2}" /proc/net/tcp /proc/net/tcp6 2>/dev/null; }
m=$(tcp_of santa-manage); s=$(tcp_of santa-serve)
[ -z "$m" ] && pass "management identity owns no TCP sockets (local Unix socket only)" || fail "manage TCP sockets: $m"
echo "$s" | grep -q "^0A .*:1F90$" && [ "$(echo "$s" | grep -vc "^0A ")" = 0 ] && pass "serve identity has only its public listener (:8080), no outbound connections" || fail "serve sockets: $s"
# Serving continues while management is stopped.
sh /santa-tests/clients/server-ctl.sh stop-manage && pass "management stopped"
st=$(bash -c "exec 3<>/dev/tcp/127.0.0.1/8080; printf \"GET /apt/deb/stable/dists/stable/InRelease HTTP/1.0\\r\\nHost: x\\r\\n\\r\\n\" >&3; head -1 <&3")
case "$st" in *" 200 "*) pass "serve still answers HTTP 200 after management shutdown";; *) fail "serve after shutdown: $st";; esac

'
# systemd unit validation (offline; no systemd PID 1 is booted).
docker run --rm -v "$here/packaging/systemd:/u:ro" -v "$bin:/usr/local/bin/santa:ro" "$(image_ref debian:12)" sh -c '
apt-get -qq update >/dev/null; apt-get -qq install -y systemd >/dev/null 2>&1
useradd -r santa-manage; useradd -r santa-serve; groupadd -r santa-admin
cp /u/*.service /etc/systemd/system/
systemd-analyze --version | head -1
for u in santa-manage santa-serve; do systemd-analyze verify /etc/systemd/system/$u.service && echo "PASS: systemd-analyze verify $u.service"; done
for u in santa-manage santa-serve; do systemd-analyze security --offline=true /etc/systemd/system/$u.service 2>/dev/null | tail -1 | sed "s/^/$u: /"; done'
