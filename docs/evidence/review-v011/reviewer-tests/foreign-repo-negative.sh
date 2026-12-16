#!/bin/sh
# Reviewer negative test (v0.1.1 independent review): a REAL GitHub Actions
# Sigstore bundle with the same issuer, the same workflow file name
# (.github/workflows/release.yml) and a tag ref, from ANOTHER repository,
# must be rejected by scripts/verify-release.sh under the production policy.
#   foreign-repo-negative.sh <verify-release.sh> <signed-candidate-dir> <foreign-blob> <foreign-bundle> <foreign-version>
set -u
V=$1; dist=$2; blob=$3; bundle=$4; fv=$5
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
mkdir "$W/c"; for f in "$dist"/*; do n=$(basename "$f"); cp "$f" "$W/c/$(echo "$n" | sed "s/0\.1\.1/$fv/")"; done
cp "$blob" "$W/c/SHA256SUMS"; cp "$bundle" "$W/c/SHA256SUMS.sigstore.json"
rc=0
for args in "" "--identity-ref refs/tags/v$fv"; do
  # shellcheck disable=SC2086
  if "$V" $args "$W/c" "$fv" > "$W/o" 2>&1; then echo "FAIL: foreign-repository signature accepted (args '$args')"; cat "$W/o"; rc=1
  elif grep -q 'VERIFY FAIL: Sigstore verification' "$W/o"; then echo "PASS: foreign repository rejected at Sigstore step (args '$args'): $(grep -o 'expected SAN value[^,]*' "$W/o" | head -1)"
  else echo "FAIL: rejected for another reason (args '$args')"; tail -n 5 "$W/o"; rc=1; fi
done
exit $rc
