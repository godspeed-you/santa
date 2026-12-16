#!/bin/sh
# Negative-test fixtures with REAL signatures (SANTA-SPEC-01 §18.8): copies
# of a candidate asset set whose SHA256SUMS is deliberately malformed and
# keyless-signed by the current NON-PRODUCTION release-workflow identity
# (release.yml@refs/heads/<branch>), so the verifier's checks after
# authentication are exercised. Run only in the candidate signing job.
#
#   tests/release/make-signed-negatives.sh <signed-dist> <out-dir>
set -eu
case ${GITHUB_REF:-} in refs/heads/*) ;; *) echo "refusing: negative fixtures are signed only on candidate (branch) runs" >&2; exit 2 ;; esac
dist=$(cd "$1" && pwd); out=$2; mkdir -p "$out"; out=$(cd "$out" && pwd)
variant() { # variant <name> <python transformation of the manifest lines>
  d="$out/$1"; mkdir "$d"; cp "$dist"/* "$d/"; rm -f "$d/SHA256SUMS.sigstore.json"
  python3 -I -c "$2" "$d/SHA256SUMS"
  cosign sign-blob --yes --bundle "$d/SHA256SUMS.sigstore.json" "$d/SHA256SUMS" >/dev/null 2>&1
  echo "signed malformed manifest: $1"
}
variant duplicate-entry 'import sys; p=sys.argv[1]; l=open(p).read().splitlines(); open(p,"w").write("\n".join(l+[l[0]])+"\n")'
variant unsafe-name 'import sys; p=sys.argv[1]; l=open(p).read().splitlines(); open(p,"w").write("\n".join(l+["0"*64+"  ../santa-escape"])+"\n")'
variant missing-entry 'import sys; p=sys.argv[1]; l=[x for x in open(p).read().splitlines() if not x.endswith("  provenance.json")]; open(p,"w").write("\n".join(l)+"\n")'
variant extra-entry 'import sys; p=sys.argv[1]; l=open(p).read().splitlines(); open(p,"w").write("\n".join(sorted(l+["0"*64+"  santa-unlisted-extra"]))+"\n")'
