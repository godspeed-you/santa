#!/bin/sh
# Production release signing — run by the RELEASE KEY HOLDER on their own
# system, never on a build host or in CI (owner decision O-03).
#
#   scripts/sign-release.sh <dist-dir> <release-key-fingerprint>
#
# Requires GnuPG with the owner-held OpenPGP release key (Ed25519). The
# script verifies every digest in SHA256SUMS first, then writes a detached
# ASCII-armored signature SHA256SUMS.asc and exports the public key to
# SANTA-RELEASE-KEY.asc. It never exports or copies secret key material.
#
# HISTORICAL (v0.1.0 only). From v0.1.1 on, releases are authenticated by
# Sigstore keyless signing in .github/workflows/release.yml (SANTA-SPEC-01
# §18.7); no persistent release key is used. This script refuses any other
# version so that the v0.1.0 key is never used for later releases.
set -eu
dist=$(cd "$1" && pwd); fpr=$(echo "$2" | tr -d ' ' | tr a-f A-F)
python3 -I -c 'import json,sys; v=json.load(open(sys.argv[1]))["version"]; sys.exit(0 if v=="0.1.0" else f"refusing: version {v}; only the historical v0.1.0 used OpenPGP release signing")' "$dist/provenance.json"
[ ${#fpr} -eq 40 ] || [ ${#fpr} -eq 64 ] || { echo "give the full key fingerprint" >&2; exit 2; }
cd "$dist"
[ ! -e SHA256SUMS.asc ] || { echo "SHA256SUMS.asc already exists; refusing to overwrite" >&2; exit 3; }
[ ! -e RC-TEST-SIGNING-KEY.asc ] || { echo "dist contains an RC test key; a release directory must not" >&2; exit 3; }
sha256sum --quiet -c SHA256SUMS
python3 -I -c 'import json,sys; s=json.load(open("provenance.json"))["signing"]; sys.exit(0 if s.get("mode")=="external" else "provenance.json was not built for external signing")'
algo=$(gpg --with-colons --list-keys "$fpr" | awk -F: '$1=="pub"{print $4; exit}')
[ "$algo" = 22 ] || [ "$algo" = 27 ] || { echo "release key $fpr is not an Ed25519 signing key (algorithm $algo)" >&2; exit 4; }
gpg --armor --detach-sign --digest-algo SHA512 --local-user "$fpr!" --output SHA256SUMS.asc SHA256SUMS
gpg --armor --export --export-options export-minimal "$fpr" > SANTA-RELEASE-KEY.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
echo "signed: $dist/SHA256SUMS.asc by $fpr; public key: $dist/SANTA-RELEASE-KEY.asc"
