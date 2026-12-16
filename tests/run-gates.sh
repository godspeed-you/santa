#!/bin/sh
# Runs every locally executable acceptance gate against a release-candidate
# directory and the exact source commit recorded in its provenance
# (review N-04). Raw output of every gate goes, unfiltered, into a NEW
# directory; the runner refuses to reuse or overwrite existing evidence.
#
#   tests/run-gates.sh <dist-dir> <out-dir> [previous-x86_64-binary] [private-patterns-file] [test-packages-dir]
#
# v0.1.1: <dist-dir> is an unsigned or signed v0.1.1 asset set
# (scripts/release-candidate.sh); <test-packages-dir> holds the test-only
# 0.1.1~rc0 packages and the published v0.1.0 binaries (package gates).
# arm64 gates run natively in hosted CI (no local emulation).
#
# * Static gates and five consecutive full test-suite runs execute in a
#   fresh `git clone --no-local` checked out at the provenance commit.
# * Runtime gates use the binaries in <dist-dir>.
# * The optional previous binary enables the A/B serving comparison.
# * The optional patterns file (kept OUTSIDE the repository, one fixed
#   string per line) drives a private-context scan of all reachable blobs
#   and commit messages; only counts are written to the evidence.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
dist=$(cd "$1" && pwd)
out=$2
prev=${3:-}
patterns=${4:-}
testpkgs=${5:-}
mkdir "$out" || { echo "run-gates: refusing to write into existing $out" >&2; exit 3; }
out=$(cd "$out" && pwd)
set -C
X=$(ls "$dist"/santa-*-x86_64-linux-musl); A=$(ls "$dist"/santa-*-aarch64-linux-musl)
commit=$(python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1]))["source"]["commit"])' "$dist/provenance.json")
st=$out/gates-status.txt
{
  echo "# gate run $(date -u +%FT%TZ)"
  echo "# source commit (provenance): $commit"
  echo "# x86_64:  $(basename "$X") sha256 $(sha256sum "$X" | cut -c1-64)"
  echo "# aarch64: $(basename "$A") sha256 $(sha256sum "$A" | cut -c1-64)"
  echo "# host: $(uname -m), $(nproc) CPUs, kernel $(uname -r), docker $(docker version --format '{{.Server.Version}}' 2>/dev/null)"
} > "$st"
run() {
  n=$1; shift
  echo "== $n start $(date -u +%H:%M:%S)"
  { echo "# gate $n, commit $commit, $(date -u +%FT%TZ)"; echo "# command: $*"; "$@"; } > "$out/$n.log" 2>&1
  rc=$?
  echo "$n rc=$rc" >> "$st"
  echo "== $n rc=$rc $(date -u +%H:%M:%S)"
}
clone=$(mktemp -d /tmp/santa-gates.XXXXXX)
trap 'rm -rf "$clone"' EXIT
git clone --quiet --no-local "$here" "$clone/src"
git -C "$clone/src" checkout --quiet --detach "$commit"
C="cd $clone/src && CARGO_TARGET_DIR=$clone/target"
# --- static gates at the exact commit
run fmt sh -c "$C cargo fmt --all --check"
run clippy sh -c "$C cargo clippy --locked --all-targets --features fault-injection -- -D warnings"
for i in 1 2 3 4 5; do
  run suite-$i sh -c "$C cargo test --locked --features fault-injection"
done
run rustdoc sh -c "$C RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps"
run deny sh -c "$C cargo deny check"
run audit sh -c "$C cargo audit"
gl=$(grep -o 'ghcr.io/gitleaks/gitleaks@sha256:[0-9a-f]*' "$clone/src/.github/workflows/ci.yml" | head -1)
# MB-3: history reachable from exactly the tested commit, configuration of
# that commit's tree; the all-ref audit is a separately scoped gate.
run secret-scan-history sh -c "cd $clone/src && GITLEAKS_IMAGE=$gl scripts/secret-scan.sh history $commit ."
run secret-scan-tree sh -c "cd $clone/src && GITLEAKS_IMAGE=$gl scripts/secret-scan.sh tree $commit ."
run secret-scan-assets env GITLEAKS_IMAGE="$gl" "$here/scripts/secret-scan.sh" files "$dist" "release assets"
run secret-scan-history-regression sh -c "cd $clone/src && tests/secret-scan-history.sh"
run secret-audit-all-refs env GITLEAKS_IMAGE="$gl" "$here/scripts/secret-scan.sh" all-refs "$here"
if [ -n "$patterns" ]; then
  run private-context-scan sh -c '
    n=0; k=0
    while IFS= read -r p; do
      [ -z "$p" ] && continue; k=$((k+1))
      c=$(git -C "$1" grep -I -l -F -e "$p" $(git -C "$1" rev-list --all) 2>/dev/null | wc -l)
      m=$(git -C "$1" log --all --format=%B | grep -c -F -e "$p")
      n=$((n+c+m))
    done < "$2"
    echo "patterns: $k (kept outside the repository); hits in reachable blobs and commit messages: $n"
    [ "$n" -eq 0 ]' sh "$here" "$patterns"
fi
# --- release verification (v0.1.1 profile; signature only if the set is signed)
version=$(python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$dist/provenance.json")
if [ -e "$dist/SHA256SUMS.sigstore.json" ]; then
  run release-verify "$here/scripts/verify-release.sh" ${SANTA_VERIFY_REF:+--identity-ref "$SANTA_VERIFY_REF"} --commit "$commit" --repo "$here" "$dist" "$version"
else
  echo "# release verification: unsigned set (signature not checked)" >> "$st"
  run release-verify "$here/scripts/verify-release.sh" --unsigned --commit "$commit" --repo "$here" "$dist" "$version"
fi
# --- runtime gates on the release binaries
export SANTA_BIN="$X"
run offline-smoke "$here/tests/offline-smoke.sh" "$dist"
run matrix-server-debian12 "$here/tests/clients/matrix.sh" debian:12 debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 almalinux:9 almalinux:10 fedora:43 opensuse/leap:16.0
run matrix-server-almalinux9 "$here/tests/clients/matrix.sh" almalinux:9 debian:13 almalinux:9 opensuse/leap:16.0
run matrix-server-debian13 "$here/tests/clients/matrix.sh" debian:13 ubuntu:24.04 fedora:43
run static-export "$here/tests/clients/static-export.sh"
run isolation "$here/tests/isolation.sh"
run diskfull "$here/tests/diskfull.sh"
run recovery-trust "$here/tests/recovery-trust.sh" "$X"
run recovery-trust-selftest "$here/tests/recovery-trust-selftest.sh" "$X"
run serve-rename-race "$here/tests/serve-rename-race.sh" "$X" on 20000
run serve-containment-modes "$here/tests/serve-containment-modes.sh" "$X"
if [ -n "$testpkgs" ]; then
  P=$(mktemp -d /tmp/santa-gate-pkgs.XXXXXX); cp "$dist"/* "$testpkgs"/* "$P/"
  for img in debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 almalinux:9 almalinux:10 fedora:43 opensuse/leap:16.0; do
    run "packages-$(echo "$img" | tr ':/' '__')" env SANTA_V010_DIR="$P" "$here/tests/packages/lifecycle.sh" "$P" "$img" all x86_64
  done
  rm -rf "$P"
fi
run availability-review "$here/tests/review/availability.sh" "$X" 4
run saturation "$here/tests/saturation.sh" "$X"
run overload "$here/tests/clients/overload.sh" "$X" 5
run perf "$here/tests/perf/perf.sh"
if [ -n "$prev" ]; then
  run serve-ab "$here/tests/perf/serve-ab.sh" "$prev" "$X" 3
fi
echo done >> "$st"
cat "$st"
