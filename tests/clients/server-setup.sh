#!/bin/sh
# Runs as root inside a disposable Santa server container (Debian- or
# EL-family). Provisions separate service identities, starts `santa manage`
# and `santa serve` as distinct non-root users and creates/publishes the test
# repositories through the CLI (management API over the Unix socket).
# The repository public key is handed to clients via /exchange (out of band).
set -eu
T=/santa-tests
log() { echo "[server] $*"; }
. /etc/os-release; log "server OS: $PRETTY_NAME ($(uname -m))"
command -v setpriv >/dev/null || { log "setpriv missing"; exit 1; }
for u in santa-manage santa-serve santa-operator; do useradd --system --no-create-home --shell /usr/sbin/nologin "$u" 2>/dev/null || true; done
groupadd --system santa-admin 2>/dev/null || true
usermod -a -G santa-admin santa-operator
usermod -a -G santa-admin santa-manage
install -d -o root -g root -m 0755 /etc/santa /etc/santa/trusted
install -d -o santa-manage -g santa-manage -m 0700 /etc/santa/keys
install -d -o root -g root -m 0755 /var/lib/santa
install -d -o santa-manage -g santa-manage -m 0700 /var/lib/santa/private
install -d -o santa-manage -g santa-manage -m 0755 /var/lib/santa/published
install -d -o santa-manage -g santa-admin -m 2750 /run/santa
cp $T/fixtures/keys/rpm-trusted-*.asc /etc/santa/trusted/ && chmod 0644 /etc/santa/trusted/*
cat > /etc/santa/manage.toml <<CFG
config_version = 1
[paths]
private_root = "/var/lib/santa/private"
published_root = "/var/lib/santa/published"
keys_dir = "/etc/santa/keys"
trusted_keys_dir = "/etc/santa/trusted"
socket = "/run/santa/manage.sock"
[socket]
mode = "0660"
CFG
cat > /etc/santa/serve.toml <<CFG
config_version = 1
published_root = "/var/lib/santa/published"
listen = ["0.0.0.0:8080"]
CFG
chmod 0644 /etc/santa/*.toml
AS_MANAGE="setpriv --reuid=santa-manage --regid=santa-manage --init-groups --no-new-privs --inh-caps=-all --bounding-set=-all"
AS_SERVE="setpriv --reuid=santa-serve --regid=santa-serve --clear-groups --no-new-privs --inh-caps=-all --bounding-set=-all"
AS_OP="setpriv --reuid=santa-operator --regid=santa-operator --init-groups --no-new-privs --inh-caps=-all --bounding-set=-all"
FPR=$($AS_MANAGE santa --json key generate --out-dir /etc/santa/keys --uid "Santa matrix test repository key" | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
log "repository key $FPR"
$AS_MANAGE santa init --config /etc/santa/manage.toml >/dev/null
$AS_MANAGE sh -c 'umask 077; exec santa manage --config /etc/santa/manage.toml' > /var/log/santa-manage.log 2>&1 &
echo $! > /run/santa-manage.pid
$AS_SERVE santa serve --config /etc/santa/serve.toml > /var/log/santa-serve.log 2>&1 &
echo $! > /run/santa-serve.pid
i=0; until $AS_OP santa status >/dev/null 2>&1; do i=$((i+1)); [ $i -gt 100 ] && { cat /var/log/santa-manage.log; exit 1; }; sleep 0.2; done
S="$AS_OP santa"
ex() { $S --json "$@"; }
dg() { ex artifact import --format "$1" "$2" | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1; }
F=$T/fixtures
# APT
$S repo create deb --type apt --signing-key "$FPR" --origin "Santa Matrix" --label "Santa Matrix" --suite stable --component main --arch amd64 --arch arm64 >/dev/null
$S channel create deb stable >/dev/null; $S channel create deb testing >/dev/null
D=""; for f in santa-common_1.0-1_all santa-hello_1.0-1_amd64 santa-hello_1.1-1_amd64 santa-hello_1.0-1_arm64 santa-hello_1.1-1_arm64 \
  santa-zst_1.0-1_amd64 santa-gz_1.0-1_amd64 santa-plain_1.0-1_amd64 santa-epoch_2.0-1_all santa-epoch_0.9-1_all santa-predep_1.0-1_all; do
  D="$D $(dg deb $F/deb/$f.deb)"; done
$S draft add deb testing --component main $D >/dev/null
SNAP_A=$(ex snapshot create deb testing | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
$S promote deb testing stable --snapshot "$SNAP_A" >/dev/null
$S publish deb stable --snapshot "$SNAP_A" >/dev/null
# State B: santa-gz and santa-hello 1.0-1 removed, santa-common 2.0 added (transitions).
C2=$(dg deb $F/deb/santa-common_2.0-1_all.deb); GZ=$(dg deb $F/deb/santa-gz_1.0-1_amd64.deb)
H10A=$(dg deb $F/deb/santa-hello_1.0-1_amd64.deb); H10R=$(dg deb $F/deb/santa-hello_1.0-1_arm64.deb)
$S draft add deb testing --component main "$C2" >/dev/null; $S draft remove deb testing "$GZ" "$H10A" "$H10R" >/dev/null
SNAP_B=$(ex snapshot create deb testing | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
# RPM
TR=""; for k in trusted-ed25519 trusted-rsa trusted-rpm6; do TR="$TR --trusted-key $(awk -v n=$k '$1==n{print $2}' $F/keys/FINGERPRINTS)"; done
$S repo create el --type rpm --signing-key "$FPR" --arch x86_64 --arch aarch64 $TR >/dev/null
$S channel create el stable >/dev/null
R=""; for f in santa-common-1.0-1.noarch santa-hello-1.0-1.x86_64 santa-hello-1.1-1.x86_64 santa-hello-1.0-1.aarch64 santa-hello-1.1-1.aarch64 \
  santa-epoch-2.0-1.noarch santa-epoch-0.9-1.noarch santa-rsa-1.0-1.noarch santa-rpm6-1.0-1.noarch; do R="$R $(dg rpm $F/rpm/$f.rpm)"; done
$S draft add el stable $R >/dev/null
RSNAP_A=$(ex snapshot create el stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
$S publish el stable --snapshot "$RSNAP_A" >/dev/null
RC2=$(dg rpm $F/rpm/santa-common-2.0-1.noarch.rpm); RRSA=$(dg rpm $F/rpm/santa-rsa-1.0-1.noarch.rpm)
$S draft add el stable "$RC2" >/dev/null; $S draft remove el stable "$RRSA" >/dev/null
RSNAP_B=$(ex snapshot create el stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
# Untrusted / unsigned RPMs are refused at import.
for f in santa-untrusted-1.0-1.noarch santa-unsigned-1.0-1.noarch; do
  if $S artifact import --format rpm $F/rpm/$f.rpm >/dev/null 2>&1; then log "FAIL: $f was accepted"; exit 1; fi
  log "PASS: import of $f refused"; done
# Generic
$S repo create tools --type generic --signing-key "$FPR" >/dev/null; $S channel create tools stable >/dev/null
printf 'synthetic generic artifact\n' > /tmp/santa-tool-1.0.tar.gz
G=$(ex artifact import --format generic --name santa-tool --pkg-version 1.0 --variant linux-amd64 --filename santa-tool-1.0.tar.gz /tmp/santa-tool-1.0.tar.gz | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
$S draft add tools stable "$G" >/dev/null
GS=$(ex snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
$S publish tools stable --snapshot "$GS" >/dev/null
mkdir -p /exchange
cp /var/lib/santa/published/keys/$FPR.asc /exchange/repo-key.asc
mkdir -p /exchange/pkgkeys && cp $F/keys/rpm-trusted-*.asc /exchange/pkgkeys/
printf 'SNAP_A=%s\nSNAP_B=%s\nRSNAP_A=%s\nRSNAP_B=%s\nFPR=%s\n' "$SNAP_A" "$SNAP_B" "$RSNAP_A" "$RSNAP_B" "$FPR" > /exchange/state
chmod -R a+rX /exchange
log "ready"; touch /exchange/ready
