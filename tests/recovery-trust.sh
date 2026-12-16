#!/bin/sh
# Recovery and trust material (review N3-01), with real processes and the
# CLI: a catalog backup taken before a subkey revocation and a repository
# trust withdrawal is restored (a) with backup-age certificates — the
# documented limitation: the revoked key is authorized again — and (b) with
# the procedure of docs/OPERATIONS.md §10a: current certificates installed
# before the first start, trust policy reconciled, authorization verified.
#
#   tests/recovery-trust.sh <santa-binary>
#
# MB-1 (v0.1.1): every required outcome is asserted. The script exits
# non-zero if any check fails (unexpected success, unexpected failure or a
# wrong rejection reason), if any setup step fails, or if it does not run to
# completion; cleanup never masks the original status. The last line is
# "RESULT: PASS (<n> checks)" or "RESULT: FAIL (<k> of <n> checks failed)".
set -u
repo=$(cd "$(dirname "$0")/.." && pwd)
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
F=$repo/tests/fixtures
W=$(mktemp -d /tmp/santa-n301.XXXXXX) || exit 1
R=$W/root; mkdir -p $R/run || exit 1
MP=; checks=0; failed=0; completed=0
finish() {
  st=$?
  [ -n "$MP" ] && { kill $MP 2>/dev/null; wait $MP 2>/dev/null; }
  rm -rf "$W"
  if [ "$completed" != 1 ]; then
    echo "RESULT: FAIL (incomplete: the scenario did not run to completion; status $st)"
    [ "$st" -ne 0 ] || st=1
  elif [ "$failed" -ne 0 ]; then
    echo "RESULT: FAIL ($failed of $checks checks failed)"
    [ "$st" -ne 0 ] || st=1
  else
    echo "RESULT: PASS ($checks checks)"
  fi
  exit $st
}
trap finish EXIT
trap 'exit 130' INT TERM
# Setup steps: any failure aborts (and the EXIT trap reports FAIL).
die() { echo "SETUP FAILED: $*"; exit 1; }
ok() { checks=$((checks + 1)); echo "   ok: $*"; }
bad() { checks=$((checks + 1)); failed=$((failed + 1)); echo "   UNEXPECTED: $*"; }
# expect_eq <description> <actual> <expected>
expect_eq() { if [ "$2" = "$3" ]; then ok "$1 = $2"; else bad "$1: got '$2', expected '$3'"; fi; }
# expect_success <description> <command...>
expect_success() {
  d=$1; shift
  if "$@" >$W/out 2>$W/err; then ok "$d"; else bad "$d failed (exit $?): $(head -c 300 $W/err)"; fi
}
# expect_refused <description> <reason-ERE> <command...>: the command must
# fail, and its diagnostics must name the intended reason.
expect_refused() {
  d=$1; why=$2; shift 2
  if "$@" >$W/out 2>$W/err; then
    bad "$d: succeeded"
  elif grep -Eq "$why" $W/err; then
    ok "$d refused ($(grep -Eo "$why" $W/err | head -1))"
  else
    bad "$d: refused for another reason: $(head -c 300 $W/err)"
  fi
}
echo "# binary: $(basename $bin) sha256 $(sha256sum $bin | cut -c1-64)"
printf 'config_version = 1\n[paths]\nprivate_root = "%s/private"\npublished_root = "%s/published"\nkeys_dir = "%s/keys"\ntrusted_keys_dir = "%s/trusted"\nsocket = "%s/run/manage.sock"\n' $R $R $R $R $R > $W/m.toml || die "config"
"$bin" init --config $W/m.toml >/dev/null || die "init"
inst() { rm -f $R/trusted/*.asc; for f in "$@"; do cp $f $R/trusted/ || die "install $f"; done; chmod 644 $R/trusted/* || die "chmod"; }
start() {
  "$bin" manage --config $W/m.toml 2>>$W/manage.log & MP=$!
  n=0; until S status >/dev/null 2>&1; do
    kill -0 $MP 2>/dev/null || die "santa manage exited: $(tail -c 400 $W/manage.log)"
    n=$((n + 1)); [ $n -lt 300 ] || die "santa manage did not become ready"; sleep 0.1
  done
}
stop() { kill $MP || die "stop manage"; wait $MP 2>/dev/null; MP=; }
S() { "$bin" --socket $R/run/manage.sock "$@"; }
trusted_keys() { S --json repo show el | tr -d '\n ' | sed -n 's/.*"trusted_keys":\[\([^]]*\)\].*/\1/p'; }
FPR=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
[ -n "$FPR" ] || die "key generate"
L=$(sed -n 's/^L=//p' $F/rc3/FINGERPRINTS); SA=$(sed -n 's/^SA=//p' $F/rc3/FINGERPRINTS)
P=$(sed -n 's/^P=//p' $F/rc3/FINGERPRINTS)
[ -n "$L" ] && [ -n "$SA" ] && [ -n "$P" ] || die "fixture fingerprints"
inst $F/rc3/l-base.asc $F/rc3/p-base.asc; start
S repo create el --type rpm --signing-key $FPR --arch x86_64 --trusted-key $L --trusted-key $P >/dev/null || die "repo create"
S channel create el stable >/dev/null || die "channel create"
D=$(S --json artifact import --format rpm $F/rc3/l-sa-common-1.0.rpm | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
[ -n "$D" ] || die "artifact import"
S draft add el stable $D >/dev/null || die "draft add"
SN=$(S --json snapshot create el stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
[ -n "$SN" ] || die "snapshot create"
S publish el stable --snapshot $SN >/dev/null || die "publish"
stop
"$bin" backup --config $W/m.toml --output $W/backup >/dev/null || die "backup"
echo "1. backup taken while subkey SA is valid and trusted_keys = [L, P]"
# After the backup: SA is revoked (certificate update) and P is withdrawn for the repository.
inst $F/rc3/l-sa-revoked.asc $F/rc3/p-base.asc; start
S repo set-trusted-keys el --trusted-key $L >/dev/null || die "set-trusted-keys"
echo "2. after backup: SA revoked (certificate update), P withdrawn (set-trusted-keys)"
expect_eq "repo trusted_keys" "$(trusted_keys)" "\"$L\""
expect_refused "SA package (draft add)" "untrusted_signer.*revoked_key" S draft add el stable $D
stop
cp -a $R/trusted $W/trusted-current || die "copy trust material"
# Disaster: private root and trust directory lost; both restored from backups of the same age.
rm -rf $R/private; mkdir -p $R/private; chmod 700 $R/private || die "private root"
"$bin" restore --config $W/m.toml --from $W/backup >/dev/null || die "restore (3a)"
echo "3a. restored catalog + STALE trust material (backup-age certificates), manage started:"
inst $F/rc3/l-base.asc $F/rc3/p-base.asc; start
expect_eq "repo trusted_keys after stale restore (withdrawal of P lost: documented limitation)" "$(trusted_keys)" "\"$L\",\"$P\""
expect_success "SA package admitted again with stale trust material (N3-01 limitation reproduced)" S draft add el stable $D
stop
rm -rf $R/private; mkdir -p $R/private; chmod 700 $R/private || die "private root"
"$bin" restore --config $W/m.toml --from $W/backup >/dev/null || die "restore (3b)"
echo "3b. documented procedure: restore, install CURRENT trust material BEFORE first start, reconcile policy, verify:"
rm -f $R/trusted/*.asc; cp $W/trusted-current/*.asc $R/trusted/ || die "install current trust material"
chmod 644 $R/trusted/*; start
expect_eq "trust.revocation_recorded audit events after start" \
  "$(S --json audit --limit 50 | grep -o '"action": "trust.revocation_recorded"' | wc -l | tr -d ' ')" 1
S repo set-trusted-keys el --trusted-key $L >/dev/null || die "reconcile set-trusted-keys"
expect_eq "repo trusted_keys reconciled" "$(trusted_keys)" "\"$L\""
pref=$(S --json artifact show $D 2>&1 | tr -d '\n ')
bare=$(S --json artifact show ${D#sha256:} 2>&1 | tr -d '\n ')
case $pref in *"\"sha256\":\"$D\""*) ok "artifact show with the sha256: prefix (RP-01)" ;;
  *) bad "artifact show with the sha256: prefix: $(echo "$pref" | cut -c1-200)" ;; esac
expect_eq "artifact show: prefixed and bare digest results identical (sha256 of JSON)" \
  "$(printf %s "$pref" | sha256sum | cut -c1-16)" "$(printf %s "$bare" | sha256sum | cut -c1-16)"
case $bare in *'"reason":"revoked_key"'*) ok "artifact show reports the revoked signing key" ;;
  *) bad "artifact show does not report revoked_key: $(echo "$bare" | cut -c1-300)" ;; esac
st=$(S --json status | tr -d '\n ')
expect_eq "status" "$(echo "$st" | sed -n 's/.*"status":"\([a-z]*\)".*/\1/p')" degraded
case $st in *'"package_trust_warnings":[{'*'"repository":"el"'*) ok "package_trust_warnings names repository el" ;;
  *) bad "no package_trust_warnings for el: $(echo "$st" | cut -c1-300)" ;; esac
expect_refused "SA package (draft add) after the documented procedure" "untrusted_signer.*revoked_key" S draft add el stable $D
expect_refused "refresh of the current publication (contains the SA package)" "untrusted_signer.*no longer trusted" S publish el stable --refresh
stop
completed=1
