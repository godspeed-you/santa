#!/bin/sh
# Recovery and trust material (review N3-01), with real processes and the
# CLI: a catalog backup taken before a subkey revocation and a repository
# trust withdrawal is restored (a) with backup-age certificates — the
# documented limitation: the revoked key is authorized again — and (b) with
# the procedure of docs/OPERATIONS.md §10a: current certificates installed
# before the first start, trust policy reconciled, authorization verified.
#
#   tests/recovery-trust.sh <santa-binary>
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
F=$repo/tests/fixtures
W=$(mktemp -d /tmp/santa-n301.XXXXXX); R=$W/root; mkdir -p $R/run
trap 'kill ${MP:-} 2>/dev/null || true; rm -rf "$W"' EXIT
echo "# binary: $(basename $bin) sha256 $(sha256sum $bin | cut -c1-64)"
printf 'config_version = 1\n[paths]\nprivate_root = "%s/private"\npublished_root = "%s/published"\nkeys_dir = "%s/keys"\ntrusted_keys_dir = "%s/trusted"\nsocket = "%s/run/manage.sock"\n' $R $R $R $R $R > $W/m.toml
"$bin" init --config $W/m.toml >/dev/null
inst() { rm -f $R/trusted/*.asc; for f in "$@"; do cp $f $R/trusted/; done; chmod 644 $R/trusted/*; }
start() { "$bin" manage --config $W/m.toml 2>>$W/manage.log & MP=$!; until S status >/dev/null 2>&1; do sleep 0.1; done; }
stop() { kill $MP; wait $MP 2>/dev/null || true; MP=; }
S() { "$bin" --socket $R/run/manage.sock "$@"; }
FPR=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
L=$(sed -n 's/^L=//p' $F/rc3/FINGERPRINTS); SA=$(sed -n 's/^SA=//p' $F/rc3/FINGERPRINTS)
P=$(sed -n 's/^P=//p' $F/rc3/FINGERPRINTS)
inst $F/rc3/l-base.asc $F/rc3/p-base.asc; start
S repo create el --type rpm --signing-key $FPR --arch x86_64 --trusted-key $L --trusted-key $P >/dev/null
S channel create el stable >/dev/null
D=$(S --json artifact import --format rpm $F/rc3/l-sa-common-1.0.rpm | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
S draft add el stable $D >/dev/null
S publish el stable --snapshot $(S --json snapshot create el stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1) >/dev/null
stop
"$bin" backup --config $W/m.toml --output $W/backup >/dev/null
echo "1. backup taken while subkey SA is valid and trusted_keys = [L, P]"
# After the backup: SA is revoked (certificate update) and P is withdrawn for the repository.
inst $F/rc3/l-sa-revoked.asc $F/rc3/p-base.asc; start
S repo set-trusted-keys el --trusted-key $L >/dev/null
echo "2. after backup: SA revoked (certificate update), P withdrawn (set-trusted-keys); repo trusted_keys = $(S --json repo show el | tr -d '\n ' | sed -n 's/.*"trusted_keys":\[\([^]]*\)\].*/\1/p')"
S draft add el stable $D >/dev/null 2>&1 && echo "   UNEXPECTED: SA package admitted" || echo "   SA package refused (expected)"
stop
cp -a $R/trusted $W/trusted-current
# Disaster: private root and trust directory lost; both restored from backups of the same age.
rm -rf $R/private; mkdir -p $R/private; chmod 700 $R/private
"$bin" restore --config $W/m.toml --from $W/backup >/dev/null
echo "3a. restored catalog + STALE trust material (backup-age certificates), manage started:"
inst $F/rc3/l-base.asc $F/rc3/p-base.asc; start
echo "    repo trusted_keys = $(S --json repo show el | tr -d '\n ' | sed -n 's/.*"trusted_keys":\[\([^]]*\)\].*/\1/p') (withdrawal of P lost)"
S draft add el stable $D >/dev/null 2>&1 && echo "    SA package ADMITTED again (N3-01 limitation reproduced)" || echo "    SA package refused"
stop
rm -rf $R/private; mkdir -p $R/private; chmod 700 $R/private
"$bin" restore --config $W/m.toml --from $W/backup >/dev/null
echo "3b. documented procedure: restore, install CURRENT trust material BEFORE first start, reconcile policy, verify:"
rm -f $R/trusted/*.asc; cp $W/trusted-current/*.asc $R/trusted/; chmod 644 $R/trusted/*; start
echo "    audit: $(S --json audit --limit 50 | grep -o '"action": "trust.revocation_recorded"' | wc -l) trust.revocation_recorded event(s) after start"
S repo set-trusted-keys el --trusted-key $L >/dev/null
echo "    repo trusted_keys reconciled = $(S --json repo show el | tr -d '\n ' | sed -n 's/.*"trusted_keys":\[\([^]]*\)\].*/\1/p')"
echo "    artifact show with the sha256: prefix: $(S --json artifact show $D 2>&1 | head -1 | cut -c1-70)"
echo "    artifact show with the bare hex digest: $(S --json artifact show ${D#sha256:} | tr -d '\n ' | grep -o '"signer_keys":\[[^]]*\]' | head -1 | cut -c1-260)"
echo "    status: $(S --json status | tr -d '\n ' | sed -n 's/.*"status":"\([a-z]*\)".*/\1/p'); package_trust_warnings: $(S --json status | tr -d '\n ' | grep -o '"package_trust_warnings":\[[^]]*' | cut -c1-160)"
S draft add el stable $D >/dev/null 2>&1 && echo "    UNEXPECTED: SA package admitted" || echo "    SA package refused (expected)"
S publish el stable --refresh >/dev/null 2>&1 && echo "    refresh of the current publication: SUCCEEDED (unexpected)" || echo "    refresh of the current publication (contains SA package) refused until it is removed (expected)"
stop
