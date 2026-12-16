#!/bin/sh
# HISTORICAL: negative tests of the v0.1.0 release format. Santa >= 0.1.1:
# tests/release/verify-negative.sh.
# Negative tests for scripts/verify-provenance.sh on a release(-candidate)
# directory: each manipulation must make verification fail.
#   tests/provenance-negative.sh <dist-dir> <git-repo> <commit> [signing-key.asc | -]
# The key defaults to the RC test key in <dist-dir>; "-" checks an unsigned
# build (all checks except the signature).
set -eu
dist=$1 repo=$2 commit=$3
here=$(cd "$(dirname "$0")/.." && pwd)
key=${4:-$dist/RC-TEST-SIGNING-KEY.asc}
v() { "$here/scripts/verify-provenance.sh" "$1" "$repo" "$2" "$key" >/dev/null 2>&1; }
w=$(mktemp -d /tmp/santa-provneg.XXXXXX); trap 'rm -rf "$w"' EXIT
v "$dist" "$commit" && echo "PASS: unmodified release verifies against $commit" || { echo "FAIL: baseline does not verify"; exit 1; }
other=$(git -C "$repo" rev-parse "$commit~1")
v "$dist" "$other" && { echo "FAIL: verified against a different commit"; exit 1; } || echo "PASS: verification against a different commit ($other) fails"
cp -r "$dist" "$w/a"; f=$(ls "$w"/a/santa-*-x86_64-linux-musl); printf '\001' | dd of="$f" bs=1 seek=1000 conv=notrunc 2>/dev/null
v "$w/a" "$commit" && { echo "FAIL: modified artifact accepted"; exit 1; } || echo "PASS: a modified artifact fails verification"
cp -r "$dist" "$w/b"; sed -i "s/$commit/$other/" "$w/b/provenance.json"; ( cd "$w/b" && sha256sum santa-* provenance.json build-info-*.json > SHA256SUMS )
v "$w/b" "$other" && { echo "FAIL: re-pointed provenance accepted"; exit 1; } || echo "PASS: provenance re-pointed to another commit (checksums recomputed, not re-signed) fails"
cp -r "$dist" "$w/c"; python3 -I -c "import json,sys;p=json.load(open(sys.argv[1]));p['artifacts'][0]['sha256']='0'*64;json.dump(p,open(sys.argv[1],'w'))" "$w/c/provenance.json"
v "$w/c" "$commit" && { echo "FAIL: tampered provenance accepted"; exit 1; } || echo "PASS: tampered provenance fails"
