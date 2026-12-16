#!/bin/sh
# HISTORICAL: verifies the v0.1.0 release format (OpenPGP SHA256SUMS.asc).
# Santa >= 0.1.1 releases: scripts/verify-release.sh.
# Independently verifies a release(-candidate) directory against a source
# repository and an expected commit. Exits non-zero on any mismatch.
#
#   scripts/verify-provenance.sh <dist-dir> <git-repo> <expected-commit> <signing-key.asc | ->
#
# With "-" instead of a key the signature check is skipped (unsigned build
# awaiting the release key holder); every other check runs.
#
# Checks: OpenPGP signature over SHA256SUMS (Sequoia sqv, offline container),
# every listed digest, provenance commit == expected commit, provenance tree
# and Cargo.lock digest == the repository's objects for that commit, git
# archive digest, artifact digests and sizes == files, per-arch build-info
# consistency, and the source identity embedded in the x86_64 binary.
set -eu
dist=$(cd "$1" && pwd); repo=$(cd "$2" && pwd); want=$3
if [ "$4" = - ]; then key=-; else key=$(cd "$(dirname "$4")" && pwd)/$(basename "$4"); fi
fail() { echo "VERIFY FAIL: $*" >&2; exit 1; }
here=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$here/tests/images.lock; . "$here/tests/lib/images.sh"
verifier=$(image_ref debian:13)
if [ "$key" = - ]; then
  ( cd "$dist" && sha256sum --quiet -c SHA256SUMS ) || fail "checksum verification failed"
  echo "ok: all digests (signature NOT checked: unsigned build)"
else
  cp "$key" "$dist/.verify-key.asc" 2>/dev/null || true
  docker run --rm --network none -v "$dist:/d:ro" "$verifier" sh -euc 'cd /d; sqv --keyring .verify-key.asc SHA256SUMS.asc SHA256SUMS >/dev/null && sha256sum --quiet -c SHA256SUMS' \
    || { rm -f "$dist/.verify-key.asc"; fail "signature or checksum verification failed"; }
  rm -f "$dist/.verify-key.asc"
  echo "ok: SHA256SUMS signature (sqv) and all digests"
fi
want=$(git -C "$repo" rev-parse --verify "$want^{commit}") || fail "unknown commit"
tree=$(git -C "$repo" rev-parse "$want^{tree}")
lock=$(git -C "$repo" show "$want:Cargo.lock" | sha256sum | cut -c1-64)
arch_sha=$(git -C "$repo" archive --format=tar "$want" | sha256sum | cut -c1-64)
python3 -I - "$dist" "$want" "$tree" "$lock" "$arch_sha" <<'PY' || fail "provenance does not match the source or the artifacts"
import hashlib, json, sys, os
dist, commit, tree, lock, arch_sha = sys.argv[1:]
p = json.load(open(f"{dist}/provenance.json"))
s = p["source"]
problems = []
if s["commit"] != commit: problems.append(f"commit {s['commit']} != expected {commit}")
if s["tree"] != tree: problems.append("tree mismatch")
if s["cargo_lock_sha256"] != lock: problems.append("Cargo.lock digest mismatch")
if s["git_archive_sha256"] != arch_sha: problems.append("git archive digest mismatch")
for a in p["artifacts"]:
    b = open(os.path.join(dist, a["name"]), "rb").read()
    if hashlib.sha256(b).hexdigest() != a["sha256"] or len(b) != a["size"]:
        problems.append(f"artifact {a['name']} does not match provenance")
for arch in p["builds"]:
    bi = json.load(open(f"{dist}/build-info-{arch}.json"))
    if bi["source"] != s: problems.append(f"build-info-{arch} source differs")
    if not any(a["sha256"] == bi["artifact"]["sha256"] for a in p["artifacts"]): problems.append(f"build-info-{arch} artifact unknown")
if not all(r["identical"] for r in p["reproducibility"]["results"]): problems.append("reproducibility not established")
if problems:
    print("\n".join(problems), file=sys.stderr); sys.exit(1)
print(f"ok: provenance binds commit {commit[:12]} tree {tree[:12]} to {len(p['artifacts'])} artifacts")
PY
x=$(ls "$dist"/santa-*-x86_64-linux-musl)
"$x" --version | grep -q "source commit $want, tree $tree" || fail "binary does not embed the expected source identity"
echo "ok: $(basename "$x") --version embeds the source identity"
for a in "$dist"/santa-*-linux-musl; do
  grep -a -q "source commit $want, tree $tree" "$a" || fail "$(basename "$a") does not embed the expected source identity"
done
echo "ok: every artifact embeds commit and tree"
echo "VERIFY OK"
