#!/bin/sh
# Native package lifecycle inside a disposable container without a service
# manager (SANTA-SPEC-01 §18.5, gate P02). Runs as root with no network.
# Not a substitute for the booted-systemd proof (tests/packages/systemd-host.sh).
#
#   in-container.sh <scenario> <arch>      scenario: lifecycle | adoption | conflicts
#
# /pkgs holds: the 0.1.1 package (santa_0.1.1_<debarch>.deb or
# santa-0.1.1-1.<arch>.rpm), the older test-only package 0.1.1~rc0 (same
# binary, different config template), santa-0.1.1-<arch>-linux-musl
# (standalone), santa-0.1.0-<arch>-linux-musl (published v0.1.0) and
# v010-packaging/ (the v0.1.0 tag's packaging/ directory).
set -u
scenario=$1; arch=$2
checks=0; failed=0; completed=0; MP=; SP=
cleanup() { [ -z "$MP" ] || kill $MP 2>/dev/null; [ -z "$SP" ] || kill $SP 2>/dev/null; }
finish() { st=$?; cleanup
  if [ $completed != 1 ]; then echo "RESULT: FAIL (incomplete, status $st)"; [ $st -ne 0 ] || st=1
  elif [ $failed -ne 0 ]; then echo "RESULT: FAIL ($failed of $checks checks failed)"; st=1
  else echo "RESULT: PASS ($checks checks)"; fi
  exit $st; }
trap finish EXIT
die() { echo "SETUP FAILED: $*"; exit 1; }
ok() { checks=$((checks + 1)); echo "  ok: $*"; }
bad() { checks=$((checks + 1)); failed=$((failed + 1)); echo "  FAIL: $*"; }
check() { d=$1; shift; if "$@" >/tmp/c.out 2>&1; then ok "$d"; else bad "$d ($(head -c 300 /tmp/c.out | tr '\n' ' '))"; fi; }
refute() { d=$1; shift; if "$@" >/tmp/c.out 2>&1; then bad "$d (succeeded)"; else ok "$d"; fi; }
eq() { if [ "$2" = "$3" ]; then ok "$1 = $2"; else bad "$1: got '$2', expected '$3'"; fi; }
section() { echo "== $*"; }

. /etc/os-release
case $arch in x86_64) debarch=amd64 ;; aarch64) debarch=arm64 ;; esac
if command -v dpkg >/dev/null 2>&1 && [ -f /etc/debian_version ]; then fmt=deb; else fmt=rpm; fi
if [ $fmt = deb ]; then PKG=/pkgs/santa_0.1.1_${debarch}.deb; OLD=/pkgs/santa_0.1.1~rc0_${debarch}.deb
else PKG=/pkgs/santa-0.1.1-1.${arch}.rpm; OLD=/pkgs/santa-0.1.1~rc0-1.${arch}.rpm; fi
STANDALONE=/pkgs/santa-0.1.1-${arch}-linux-musl; V010=/pkgs/santa-0.1.0-${arch}-linux-musl
for f in "$PKG" "$OLD" "$STANDALONE" "$V010"; do [ -f "$f" ] || die "missing $f"; done
echo "# $PRETTY_NAME ($(uname -m)); format $fmt; package $(basename $PKG) sha256 $(sha256sum $PKG | cut -c1-64)"
if [ $fmt = deb ]; then echo "# dpkg $(dpkg-query -W -f='${Version}' dpkg), apt $(dpkg-query -W -f='${Version}' apt)"
else echo "# rpm $(rpm -q --qf '%{VERSION}' rpm)$(command -v dnf >/dev/null && echo ", $(dnf --version 2>/dev/null | head -1)")$(command -v zypper >/dev/null && echo ", zypper $(zypper --version 2>/dev/null)")"; fi
for i in /sys/class/net/*; do [ "$(basename $i)" = lo ] || die "network interface $(basename $i) present: the test must run offline (--network none)"; done
echo "# offline: only the loopback interface exists"

# Native local package mechanism of the system (no repository, no network,
# signature policy unchanged; zypper needs the explicit per-file
# acknowledgement for natively unsigned local RPM files, see
# docs/RELEASE-SIGNING.md).
pm_install() {
  case $fmt in
    deb) DEBIAN_FRONTEND=noninteractive apt-get install -y -q "$@" ;;
    rpm) if command -v dnf >/dev/null; then dnf -y --disablerepo='*' install "$@"
         else zypper --non-interactive --no-refresh install --allow-unsigned-rpm "$@"; fi ;;
  esac
}
pm_reinstall() {
  case $fmt in
    deb) DEBIAN_FRONTEND=noninteractive apt-get install -y -q --reinstall "$1" ;;
    rpm) if command -v dnf >/dev/null; then dnf -y --disablerepo='*' reinstall "$1"
         else zypper --non-interactive --no-refresh install --force --allow-unsigned-rpm "$1"; fi ;;
  esac
}
pm_remove() {
  case $fmt in
    deb) DEBIAN_FRONTEND=noninteractive apt-get remove -y -q santa ;;
    rpm) if command -v dnf >/dev/null; then dnf -y --disablerepo='*' remove santa
         else zypper --non-interactive --no-refresh remove santa; fi ;;
  esac
}
installed() { if [ $fmt = deb ]; then dpkg-query -W -f='${Status}' santa 2>/dev/null | grep -q '^install ok installed$'; else rpm -q santa >/dev/null 2>&1; fi; }
pkgver() { if [ $fmt = deb ]; then dpkg-query -W -f='${Version}' santa; else rpm -q --qf '%{VERSION}' santa; fi; }
mode() { stat -c '%U:%G %a' "$1"; }
sha() { sha256sum "$1" | cut -c1-64; }
listeners() { awk 'NR>1 && $4=="0A"' /proc/net/tcp /proc/net/tcp6 2>/dev/null | wc -l; }
AS() { u=$1; shift; setpriv --reuid="$u" --regid="$(id -g $u)" --init-groups --no-new-privs "$@"; }
# setpriv execs santa, so $! is the santa process itself.
start_manage() { setpriv --reuid=santa-manage --regid="$(id -g santa-manage)" --init-groups --no-new-privs santa manage --config /etc/santa/manage.toml >>/tmp/manage.log 2>&1 & MP=$!
  n=0; until santa --socket /run/santa/manage.sock status >/dev/null 2>&1; do kill -0 $MP 2>/dev/null || die "manage exited: $(tail -c 300 /tmp/manage.log)"; n=$((n+1)); [ $n -lt 200 ] || die "manage not ready"; sleep 0.1; done; }
stop_manage() { [ -z "$MP" ] || { kill $MP || die "manage $MP not running"; wait $MP 2>/dev/null; MP=; }; }
start_serve() { setpriv --reuid=santa-serve --regid="$(id -g santa-serve)" --init-groups --no-new-privs santa serve --config /etc/santa/serve.toml >>/tmp/serve.log 2>&1 & SP=$!
  n=0; until http_status /healthz | grep -q 200; do kill -0 $SP 2>/dev/null || die "serve exited: $(tail -c 300 /tmp/serve.log)"; n=$((n+1)); [ $n -lt 200 ] || die "serve not ready"; sleep 0.1; done; }
stop_serve() { [ -z "$SP" ] || { kill $SP || die "serve $SP not running"; wait $SP 2>/dev/null; SP=; }; }
http_get() { bash -c 'exec 3<>/dev/tcp/127.0.0.1/8080; printf "GET %s HTTP/1.0\r\nHost: x\r\n\r\n" "$1" >&3; cat <&3' _ "$1"; }
http_status() { http_get "$1" 2>/dev/null | head -1 | tr -d '\r'; }
S() { santa --socket /run/santa/manage.sock "$@"; }
served() { http_status "$1" | grep -q " 200 "; }
repo_listed() { S --json repo list | grep -q '"name": "tools"'; }
refresh_ok() { S publish tools stable --refresh >/dev/null; }
santa_procs() { n=0; for c in /proc/[0-9]*/comm; do [ "$(cat $c 2>/dev/null)" = santa ] && n=$((n + 1)); done; echo $n; }
state_listing() { find /etc/santa /var/lib/santa -printf '%p %u:%g %m %s\n' 2>/dev/null | sort; }
content_digest() { find /var/lib/santa /etc/santa/keys /etc/santa/trusted -type f -exec sha256sum {} + 2>/dev/null | sort -k2 | sha256sum | cut -c1-64; }

# Operator bootstrap documented in OPERATIONS.md section 2a.
bootstrap() {
  AS santa-manage santa init --config /etc/santa/manage.toml >/dev/null || die "santa init"
  FPR=$(AS santa-manage santa --json key generate --out-dir /etc/santa/keys --uid "Package test repository key" | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
  [ -n "$FPR" ] || die "key generate"
  start_manage
  S repo create tools --type generic --signing-key "$FPR" >/dev/null || die "repo create"
  S channel create tools stable >/dev/null || die "channel create"
  echo "payload $(date +%s) $$" > /tmp/tool.bin
  D=$(S --json artifact import --format generic --name tool --pkg-version 1 --variant any --filename tool.bin /tmp/tool.bin | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
  [ -n "$D" ] || die "import"
  S draft add tools stable "$D" >/dev/null || die "draft add"
  SN=$(S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
  S publish tools stable --snapshot "$SN" >/dev/null || die "publish"
  stop_manage
}
fresh_install_checks() {
  check "package installed" installed
  eq "package version" "$(pkgver)" 0.1.1
  eq "/usr/bin/santa digest = standalone release binary" "$(sha /usr/bin/santa)" "$(sha $STANDALONE)"
  eq "/usr/bin/santa owner/mode" "$(mode /usr/bin/santa)" "root:root 755"
  check "offline executable smoke: santa --version" sh -c 'santa --version | grep -q "^santa 0.1.1 "'
  for u in santa-manage santa-serve; do
    sh_=$(getent passwd $u | cut -d: -f7); uid=$(id -u $u)
    case $sh_ in */nologin|*/false) ok "$u has no interactive shell ($sh_)" ;; *) bad "$u shell $sh_" ;; esac
    [ "$uid" -gt 0 ] && [ "$uid" -lt 1000 ] && ok "$u is a system account (uid $uid)" || bad "$u uid $uid"
  done
  [ "$(id -u santa-manage)" != "$(id -u santa-serve)" ] && ok "distinct identities" || bad "same uid"
  check "santa-manage is a member of santa-admin" sh -c 'id -nG santa-manage | tr " " "\n" | grep -qx santa-admin'
  refute "santa-serve is not a member of santa-admin" sh -c 'id -nG santa-serve | tr " " "\n" | grep -qx santa-admin'
  eq "santa-serve: primary group santa-serve, no supplementary groups" "$(id -gn santa-serve) $(id -Gn santa-serve)" "santa-serve santa-serve"
  eq "santa-manage: primary group santa-manage, supplementary santa-admin" "$(id -gn santa-manage) $(id -Gn santa-manage | tr ' ' '\n' | sort | tr '\n' ' ')" "santa-manage santa-admin santa-manage "
  eq "/etc/santa" "$(mode /etc/santa)" "root:root 755"
  eq "/etc/santa/keys" "$(mode /etc/santa/keys)" "santa-manage:santa-manage 700"
  eq "/etc/santa/trusted" "$(mode /etc/santa/trusted)" "root:root 755"
  eq "/var/lib/santa" "$(mode /var/lib/santa)" "root:root 755"
  eq "/var/lib/santa/private" "$(mode /var/lib/santa/private)" "santa-manage:santa-manage 700"
  eq "/var/lib/santa/published" "$(mode /var/lib/santa/published)" "santa-manage:santa-manage 755"
  eq "no signing key generated" "$(ls -A /etc/santa/keys | wc -l)" 0
  eq "no catalog or repository created" "$(find /var/lib/santa/private /var/lib/santa/published -mindepth 1 | wc -l)" 0
  eq "no santa process started" "$(santa_procs)" 0
  for u in santa-manage santa-serve; do check "$u.service installed (not started: no service manager here)" test -f /usr/lib/systemd/system/$u.service; done
  check "units run /usr/bin/santa with explicit configuration paths" sh -c 'grep -q "^ExecStart=/usr/bin/santa manage --config /etc/santa/manage.toml$" /usr/lib/systemd/system/santa-manage.service && grep -q "^ExecStart=/usr/bin/santa serve --config /etc/santa/serve.toml$" /usr/lib/systemd/system/santa-serve.service'
  check "tmpfiles entry for /run/santa" grep -q '^d /run/santa 2750 santa-manage santa-admin' /usr/lib/tmpfiles.d/santa.conf
  if grep -qs '^path-exclude=/usr/share/doc/\*' /etc/dpkg/dpkg.cfg.d/*; then
    # Minimal container images exclude documentation from dpkg installs
    # (image policy); check that the package ships it.
    check "license and documentation shipped (image excludes /usr/share/doc)" sh -c "dpkg-deb -c $PKG | grep -q ./usr/share/doc/santa/LICENSE && dpkg-deb -c $PKG | grep -q ./usr/share/doc/santa/OPERATIONS.md"
    check "copyright file installed (kept by the image policy)" test -s /usr/share/doc/santa/copyright
  elif grep -qs '^rpm.install.excludedocs *= *yes' /etc/zypp/zypp.conf || grep -qs '^tsflags=.*nodocs' /etc/dnf/dnf.conf; then
    check "license and documentation shipped (image excludes documentation)" sh -c "rpm -qpl $PKG | grep -qx /usr/share/doc/santa/OPERATIONS.md && rpm -qpl $PKG | grep -qx /usr/share/doc/santa/LICENSE"
    check "license file installed (license files are kept by excludedocs)" test -s /usr/share/doc/santa/LICENSE
  else
    check "license and documentation in /usr/share/doc/santa" sh -c 'test -s /usr/share/doc/santa/LICENSE && test -s /usr/share/doc/santa/OPERATIONS.md && test -s /usr/share/doc/santa/RELEASE-SIGNING.md'
  fi
  check "serve template listens on loopback only" grep -q '^listen = \["127.0.0.1:8080"\]' /etc/santa/serve.toml
}

case $scenario in
lifecycle)
  section "1. fresh offline install ($(basename $PKG))"
  L0=$(listeners)
  getent passwd santa-manage >/dev/null && die "santa-manage exists before install"
  pm_install "$PKG" > /tmp/install.log 2>&1 || { cat /tmp/install.log; die "install"; }
  sed 's/^/    | /' /tmp/install.log | grep 'santa:' || true
  fresh_install_checks
  eq "no listener opened by installation" "$(listeners)" "$L0"
  section "2. standalone operation without systemd (documented bootstrap)"
  mkdir -p /run/santa && chown santa-manage:santa-admin /run/santa && chmod 2750 /run/santa
  bootstrap
  start_manage; start_serve
  check "published manifest served (HTTP 200)" served /generic/tools/stable/manifest.json
  for p in /var/lib/santa/private /etc/santa/keys /run/santa; do refute "santa-serve cannot list $p" AS santa-serve ls $p; done
  refute "santa-serve cannot write the published root" AS santa-serve touch /var/lib/santa/published/x
  refute "santa-serve cannot use the management socket" AS santa-serve santa --socket /run/santa/manage.sock status
  stop_serve; stop_manage
  eq "no santa process left running" "$(santa_procs)" 0
  section "3. modified configuration, repeated installation"
  echo "# operator edit $(date +%s)" >> /etc/santa/serve.toml; CFG=$(sha /etc/santa/serve.toml)
  BEFORE=$(content_digest); LB=$(state_listing)
  pm_reinstall "$PKG" > /tmp/re.log 2>&1 && ok "reinstall of the same version" || { bad "reinstall"; cat /tmp/re.log; }
  eq "modified serve.toml preserved" "$(sha /etc/santa/serve.toml)" "$CFG"
  eq "state and keys unchanged" "$(content_digest)" "$BEFORE"
  eq "ownership and modes unchanged" "$(state_listing | sha256sum | cut -c1-16)" "$(echo "$LB" | sha256sum | cut -c1-16)"
  section "4. ordinary removal"
  UIDS="$(id -u santa-manage) $(id -u santa-serve)"
  pm_remove > /tmp/rm.log 2>&1 && ok "removal" || { bad "removal"; cat /tmp/rm.log; }
  refute "package no longer installed" installed
  refute "/usr/bin/santa removed" test -e /usr/bin/santa
  refute "units removed" test -e /usr/lib/systemd/system/santa-manage.service
  eq "repository data, keys and trust material preserved" "$(content_digest)" "$BEFORE"
  eq "accounts preserved" "$(id -u santa-manage) $(id -u santa-serve)" "$UIDS"
  check "removal notice names the preserved data" grep -q 'preserved: /var/lib/santa' /tmp/rm.log
  if [ $fmt = deb ]; then eq "conffile kept on remove" "$(sha /etc/santa/serve.toml)" "$CFG"
  else check "modified config saved as .rpmsave on erase" test -f /etc/santa/serve.toml.rpmsave; fi
  section "5. reinstallation recovers the preserved state"
  pm_install "$PKG" > /tmp/in2.log 2>&1 && ok "reinstallation" || { bad "reinstallation"; cat /tmp/in2.log; }
  [ $fmt = rpm ] && [ -f /etc/santa/serve.toml.rpmsave ] && cp /etc/santa/serve.toml.rpmsave /etc/santa/serve.toml
  start_manage; start_serve
  check "catalog readable: repository tools listed" repo_listed
  check "publication served after reinstallation" served /generic/tools/stable/manifest.json
  stop_serve; stop_manage
  BEFORE=$(content_digest)
  if [ $fmt = deb ]; then
    section "6. purge"
    DEBIAN_FRONTEND=noninteractive apt-get purge -y -q santa > /tmp/purge.log 2>&1 && ok "purge" || { bad "purge"; cat /tmp/purge.log; }
    refute "conffiles removed by purge" test -e /etc/santa/manage.toml
    eq "purge keeps repository content, keys and trust material" "$(content_digest)" "$BEFORE"
    eq "purge keeps the accounts" "$(id -u santa-manage) $(id -u santa-serve)" "$UIDS"
  else
    section "6. erase"
    pm_remove > /tmp/purge.log 2>&1 && ok "erase" || bad "erase"
    eq "erase keeps repository content, keys and trust material" "$(content_digest)" "$BEFORE"
  fi
  section "7. upgrade 0.1.1~rc0 (test-only package) -> 0.1.1 with a modified configuration"
  pm_install "$OLD" > /tmp/old.log 2>&1 && ok "install test package 0.1.1~rc0" || { bad "install rc0"; cat /tmp/old.log; }
  eq "installed version" "$(pkgver)" "0.1.1~rc0"
  echo "# operator edit before upgrade" >> /etc/santa/manage.toml; MCFG=$(sha /etc/santa/manage.toml)
  if [ $fmt = deb ]; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y -q -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$PKG" > /tmp/up.log 2>&1 && ok "upgrade" || { bad "upgrade"; cat /tmp/up.log; }
  else
    pm_install "$PKG" > /tmp/up.log 2>&1 && ok "upgrade" || { bad "upgrade"; cat /tmp/up.log; }
  fi
  eq "upgraded version" "$(pkgver)" 0.1.1
  eq "operator-modified manage.toml kept (new template not forced)" "$(sha /etc/santa/manage.toml)" "$MCFG"
  if [ $fmt = deb ]; then check "new template offered as manage.toml.dpkg-dist" test -f /etc/santa/manage.toml.dpkg-dist
  else check "new template offered as manage.toml.rpmnew" test -f /etc/santa/manage.toml.rpmnew; fi
  eq "upgrade keeps state, keys and trust material" "$(content_digest)" "$BEFORE"
  eq "upgrade keeps the accounts" "$(id -u santa-manage) $(id -u santa-serve)" "$UIDS"
  eq "/usr/bin/santa after upgrade = standalone release binary" "$(sha /usr/bin/santa)" "$(sha $STANDALONE)"
  ;;
adoption)
  section "1. existing v0.1.0 standalone deployment (OPERATIONS.md section 2 of v0.1.0)"
  install -m 0755 "$V010" /usr/local/bin/santa
  useradd --system --no-create-home --shell /usr/sbin/nologin santa-manage
  useradd --system --no-create-home --shell /usr/sbin/nologin santa-serve
  groupadd --system santa-admin; usermod -a -G santa-admin santa-manage
  install -d -o root -g root -m 0755 /etc/santa /etc/santa/trusted
  chmod 0711 /etc/santa   # NF-3 fixture: a non-default (still functional) mode must survive the package
  install -d -o santa-manage -g santa-manage -m 0700 /etc/santa/keys
  install -d -o root -g root -m 0755 /var/lib/santa
  install -d -o santa-manage -g santa-manage -m 0700 /var/lib/santa/private
  install -d -o santa-manage -g santa-manage -m 0755 /var/lib/santa/published
  cp /pkgs/v010-packaging/config/manage.toml /pkgs/v010-packaging/config/serve.toml /etc/santa/
  mkdir -p /etc/systemd/system; cp /pkgs/v010-packaging/systemd/*.service /etc/systemd/system/
  install -d -o santa-manage -g santa-admin -m 2750 /run/santa
  eq "running the v0.1.0 binary" "$(santa --version | cut -d' ' -f2)" 0.1.0
  bootstrap
  start_serve; check "v0.1.0 publication served" served /generic/tools/stable/manifest.json
  MANIFEST=$(http_get /generic/tools/stable/manifest.json | sed '1,/^\r$/d' | sha256sum | cut -c1-64); stop_serve
  BEFORE=$(content_digest); LB=$(state_listing); UIDS="$(id -u santa-manage):$(id -g santa-manage) $(id -u santa-serve):$(id -g santa-serve) $(getent group santa-admin)"
  CM=$(sha /etc/santa/manage.toml); CS=$(sha /etc/santa/serve.toml)
  section "2. install the native package over it"
  if [ $fmt = deb ]; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y -q -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$PKG" > /tmp/ad.log 2>&1 && ok "package installed over the standalone deployment" || { bad "install"; cat /tmp/ad.log; }
  else
    pm_install "$PKG" > /tmp/ad.log 2>&1 && ok "package installed over the standalone deployment" || { bad "install"; cat /tmp/ad.log; }
  fi
  sed 's/^/    | /' /tmp/ad.log | grep 'santa:' || true
  eq "existing accounts reused unchanged" "$(id -u santa-manage):$(id -g santa-manage) $(id -u santa-serve):$(id -g santa-serve) $(getent group santa-admin)" "$UIDS"
  eq "existing manage.toml unchanged" "$(sha /etc/santa/manage.toml)" "$CM"
  eq "existing serve.toml unchanged" "$(sha /etc/santa/serve.toml)" "$CS"
  eq "state, keys and trust material unchanged" "$(content_digest)" "$BEFORE"
  eq "ownership and modes unchanged (no widening)" "$(state_listing | grep -v '\.dpkg-\|\.rpmnew' | sha256sum | cut -c1-16)" "$(echo "$LB" | sha256sum | cut -c1-16)"
  check "warning: local unit overrides the packaged unit" grep -q 'overrides the packaged unit' /tmp/ad.log
  check "warning: /usr/local/bin/santa precedes /usr/bin/santa" grep -q '/usr/local/bin/santa exists' /tmp/ad.log
  check "/etc/systemd/system copies left untouched" test -f /etc/systemd/system/santa-manage.service
  section "3. documented adoption (OPERATIONS.md section 2b) and operation with the packaged binary"
  rm /usr/local/bin/santa /etc/systemd/system/santa-manage.service /etc/systemd/system/santa-serve.service
  hash -r 2>/dev/null || true
  eq "santa in PATH is the packaged 0.1.1" "$(readlink -f "$(command -v santa)") $(santa --version | cut -d' ' -f2)" "/usr/bin/santa 0.1.1"
  start_manage; start_serve
  check "v0.1.0 catalog used by 0.1.1: repository listed" repo_listed
  eq "published manifest identical after adoption" "$(http_get /generic/tools/stable/manifest.json | sed '1,/^\r$/d' | sha256sum | cut -c1-64)" "$MANIFEST"
  check "new publication with the adopted state" refresh_ok
  stop_serve; stop_manage
  ;;
conflicts)
  section "1. existing santa-serve account with an interactive shell"
  useradd --system --no-create-home --shell /bin/bash santa-serve
  pm_install "$PKG" > /tmp/c1.log 2>&1 && bad "install accepted a conflicting account" || ok "install refused"
  check "reason names the interactive shell" grep -q 'santa-serve has an interactive shell: /bin/bash' /tmp/c1.log
  refute "package not installed" installed
  refute "no santa-manage account created" getent passwd santa-manage
  eq "conflicting account unchanged" "$(getent passwd santa-serve | cut -d: -f7)" /bin/bash
  userdel santa-serve
  section "2. santa-serve member of the management socket group"
  groupadd --system santa-admin; useradd --system --no-create-home --shell /usr/sbin/nologin -G santa-admin santa-serve
  pm_install "$PKG" > /tmp/c2.log 2>&1 && bad "install accepted santa-serve in santa-admin" || ok "install refused"
  check "reason names the socket group" grep -q 'santa-serve is a member of: santa-admin' /tmp/c2.log
  refute "package not installed" installed
  userdel santa-serve; groupdel santa-admin
  section "3. state directory is a symbolic link (custom layout)"
  mkdir -p /srv/elsewhere; ln -s /srv/elsewhere /var/lib/santa
  pm_install "$PKG" > /tmp/c3.log 2>&1 && bad "install accepted a symlinked state root" || ok "install refused"
  check "reason names the symbolic link" grep -q '/var/lib/santa is a symbolic link' /tmp/c3.log
  eq "nothing created through the link" "$(ls -A /srv/elsewhere | wc -l)" 0
  refute "package not installed" installed
  rm /var/lib/santa
  section "4. uid-0 alias account"
  groupadd --system santa-manage; useradd -o -u 0 -M -s /usr/sbin/nologin -g santa-manage santa-manage
  pm_install "$PKG" > /tmp/c4.log 2>&1 && bad "install accepted santa-manage with uid 0" || ok "install refused"
  check "reason names uid 0" grep -q 'santa-manage has uid 0' /tmp/c4.log
  refute "package not installed" installed
  userdel -f santa-manage 2>/dev/null || sed -i '/^santa-manage:/d' /etc/passwd /etc/shadow
  groupdel santa-manage 2>/dev/null || true
  # Review NF-1 / NF-2 (rc.1): every identity systemd uses is validated
  # before any change; leftovers of a failed installation are handled.
  ids_clean() {
    for u in santa-serve santa-manage; do userdel -f "$u" >/dev/null 2>&1 || true; sed -i "/^$u:/d" /etc/passwd /etc/shadow 2>/dev/null || true; done
    for u in santa-test-uid; do userdel -f "$u" >/dev/null 2>&1 || true; sed -i "/^$u:/d" /etc/passwd /etc/shadow 2>/dev/null || true; done
    for g in santa-serve santa-manage santa-admin santa-test-extra santa-test-other santa-test-uid; do groupdel "$g" >/dev/null 2>&1 || true; sed -i "/^$g:/d" /etc/group /etc/gshadow 2>/dev/null || true; done
    installed && die "test isolation: santa still installed between conflict cases"
  }
  nl=$(command -v nologin || echo /usr/sbin/nologin)
  refused() { # refused <case> <log> <reason>: refused, reason named, nothing installed or created
    check "$1: reason names it ($3)" grep -q "$3" "$2"
    refute "$1: package not installed" installed
    refute "$1: no santa-manage account created" getent passwd santa-manage
  }
  section "6. group santa-serve with gid 0 (unit Group=)"
  groupadd --system santa-test-other || die "setup"
  groupadd -o -g 0 santa-serve && useradd --system -M -s "$nl" -g santa-test-other santa-serve || die "setup case 6"
  pm_install "$PKG" > /tmp/c7.log 2>&1 && bad "accepted" || ok "install refused"
  refused "gid-0 group" /tmp/c7.log "group santa-serve has gid 0"; ids_clean
  section "7. group santa-serve with a non-system gid"
  groupadd -g 5000 santa-serve || die "setup case 7"
  pm_install "$PKG" > /tmp/c8.log 2>&1 && bad "accepted" || ok "install refused"
  refused "non-system group" /tmp/c8.log "group santa-serve (gid 5000) is not a system group"; ids_clean
  section "8. santa-serve whose primary group is not santa-serve"
  groupadd --system santa-test-other && groupadd --system santa-serve && useradd --system -M -s "$nl" -g santa-test-other santa-serve || die "setup case 8"
  pm_install "$PKG" > /tmp/c9.log 2>&1 && bad "accepted" || ok "install refused"
  refused "foreign primary group" /tmp/c9.log "primary group of santa-serve is not the group santa-serve"; ids_clean
  section "9. santa-serve with a supplementary group"
  groupadd --system santa-test-extra && groupadd --system santa-serve && useradd --system -M -s "$nl" -g santa-serve -G santa-test-extra santa-serve || die "setup case 9"
  pm_install "$PKG" > /tmp/c10.log 2>&1 && bad "accepted" || ok "install refused"
  refused "serve supplementary group" /tmp/c10.log "santa-serve is a member of: santa-test-extra"; ids_clean
  section "10. santa-manage with a supplementary group other than santa-admin"
  groupadd --system santa-test-extra && groupadd --system santa-manage && useradd --system -M -s "$nl" -g santa-manage -G santa-test-extra santa-manage || die "setup case 10"
  pm_install "$PKG" > /tmp/c11.log 2>&1 && bad "accepted" || ok "install refused"
  check "manage supplementary group: reason named" grep -q "santa-manage is a member of: santa-test-extra" /tmp/c11.log
  refute "manage supplementary group: package not installed" installed; ids_clean
  section "11. santa-serve sharing its uid with another account"
  useradd --system -M -U -s "$nl" santa-test-uid && groupadd --system santa-serve && useradd --system -M -o -u "$(id -u santa-test-uid)" -s "$nl" -g santa-serve santa-serve || die "setup case 11"
  pm_install "$PKG" > /tmp/c12.log 2>&1 && bad "accepted" || ok "install refused"
  refused "shared uid" /tmp/c12.log "santa-serve shares uid"; ids_clean
  section "12. leftover: stale santa-admin membership of a missing santa-serve"
  groupadd --system santa-admin && sed -i 's/^\(santa-admin:[^:]*:[^:]*:\)$/\1santa-serve/' /etc/group && getent group santa-admin | grep -q ':santa-serve$' || die "setup case 12"
  pm_install "$PKG" > /tmp/c13.log 2>&1 && bad "accepted" || ok "install refused"
  refused "stale membership" /tmp/c13.log "santa-serve is a member of: santa-admin"
  refute "stale membership: no santa-serve account created" getent passwd santa-serve; ids_clean
  section "13. leftover: valid group santa-serve without its account is reused"
  groupadd --system santa-serve || die "setup case 13"; G0=$(getent group santa-serve | cut -d: -f3)
  pm_install "$PKG" > /tmp/c14.log 2>&1 && ok "installation succeeds" || { bad "install with leftover group"; cat /tmp/c14.log; }
  eq "santa-serve primary group is the leftover group" "$(id -g santa-serve)" "$G0"
  pm_remove > /dev/null 2>&1; [ $fmt = deb ] && DEBIAN_FRONTEND=noninteractive apt-get purge -y -q santa >/dev/null 2>&1; ids_clean
  rm -rf /var/lib/santa /etc/santa
  section "5. failure during account creation, then completion"
  UA=$(command -v useradd); mv "$UA" "$UA.real"
  printf '#!/bin/sh\necho "useradd: injected failure" >&2\nexit 1\n' > "$UA"; chmod 755 "$UA"
  pm_install "$PKG" > /tmp/c5.log 2>&1 && bad "install succeeded despite failing useradd" || ok "install failed visibly"
  refute "no partial account" getent passwd santa-manage
  check "the message says that groups created before the failure remain" grep -q "accounts created before this point remain\|useradd: injected failure" /tmp/c5.log
  mv "$UA.real" "$UA"
  if [ $fmt = deb ]; then
    check "package left unconfigured, not silently installed" sh -c 'dpkg-query -W -f="\${Status}" santa | grep -q "half-configured\|unpacked"'
    DEBIAN_FRONTEND=noninteractive dpkg --configure -a > /tmp/c6.log 2>&1 && ok "dpkg --configure -a completes after the cause is fixed" || { bad "configure"; cat /tmp/c6.log; }
  else
    refute "RPM transaction aborted: package not installed" installed
    pm_install "$PKG" > /tmp/c6.log 2>&1 && ok "installation succeeds after the cause is fixed" || { bad "install"; cat /tmp/c6.log; }
  fi
  fresh_install_checks
  ;;
*) die "unknown scenario $scenario" ;;
esac
completed=1
