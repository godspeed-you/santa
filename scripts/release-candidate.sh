#!/bin/sh
# Builds and test-signs a release candidate from the current (clean) commit.
#
#   scripts/release-candidate.sh [output-dir]
#
# 1. Two independent fresh clones of the commit each build x86_64 and
#    aarch64 (scripts/build-release.sh); the artifacts must be byte-identical.
# 2. provenance.json binds the source identity (commit, tree, git-archive and
#    Cargo.lock digests) to the artifact digests and the reproducibility result.
# 3. SPDX SBOMs per artifact, SHA256SUMS over all release files and, in the
#    default mode SANTA_RELEASE_SIGNING=test, a detached signature made with
#    an EPHEMERAL RC TEST KEY (not a production identity; the private key is
#    discarded). With SANTA_RELEASE_SIGNING=external no signature is made:
#    the release key holder signs SHA256SUMS afterwards on their own system
#    (scripts/sign-release.sh, docs/RELEASE-SIGNING.md).
# 4. scripts/verify-provenance.sh verifies the result.
set -eu
signing=${SANTA_RELEASE_SIGNING:-test}
case $signing in test|external) ;; *) echo "SANTA_RELEASE_SIGNING must be test or external" >&2; exit 2 ;; esac
export SANTA_RELEASE_SIGNING=$signing
repo=$(cd "$(dirname "$0")/.." && pwd)
SANTA_IMAGES_LOCK=$repo/tests/images.lock; . "$repo/tests/lib/images.sh"
out=${1:-$repo/dist}
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=all)" ]; then
  echo "release-candidate: working tree is not clean" >&2; exit 3
fi
commit=$(git -C "$repo" rev-parse HEAD)
work=$(mktemp -d /tmp/santa-rc.XXXXXX)
trap 'rm -rf "$work"' EXIT
for n in 1 2; do
  git clone --quiet --no-local "$repo" "$work/clone-$n"
  git -C "$work/clone-$n" checkout --quiet --detach "$commit"
done
for arch in x86_64 aarch64; do
  for n in 1 2; do
    echo "== build $arch from fresh clone $n" >&2
    "$work/clone-$n/scripts/build-release.sh" "$arch" "$work/out-$n" "$commit" >/dev/null
  done
done
rm -rf "$out"; mkdir -p "$out"; out=$(cd "$out" && pwd)
python3 -I - "$work" "$out" <<'PY'
import hashlib, json, shutil, sys, os
work, out = sys.argv[1:]
arts, infos, repro = [], {}, []
for arch in ("x86_64", "aarch64"):
    i1 = json.load(open(f"{work}/out-1/build-info-{arch}.json"))
    i2 = json.load(open(f"{work}/out-2/build-info-{arch}.json"))
    name = i1["artifact"]["name"]
    d1 = hashlib.sha256(open(f"{work}/out-1/{name}", "rb").read()).hexdigest()
    d2 = hashlib.sha256(open(f"{work}/out-2/{name}", "rb").read()).hexdigest()
    same = d1 == d2 and i1["source"] == i2["source"]
    repro.append({"target": i1["build"]["target"], "build_1_sha256": d1, "build_2_sha256": d2, "identical": same})
    if not same:
        sys.exit(f"reproducibility failure for {arch}: {d1} != {d2}")
    shutil.copy(f"{work}/out-1/{name}", f"{out}/{name}")
    shutil.copy(f"{work}/out-1/build-info-{arch}.json", f"{out}/build-info-{arch}.json")
    infos[arch] = i1
    arts.append({"name": name, "target": i1["build"]["target"], "sha256": d1, "size": i1["artifact"]["size"]})
src = infos["x86_64"]["source"]
assert all(i["source"] == src for i in infos.values())
prov = {
    "schema": "santa-provenance/1",
    "version": infos["x86_64"]["version"],
    "source": src,
    "builders": {a: i["builder"] for a, i in infos.items()},
    "builds": {a: i["build"] for a, i in infos.items()},
    "artifacts": arts,
    "reproducibility": {"method": "two independent fresh git clones, git archive extraction, fresh target volumes", "results": repro},
    "signing": ({"mode": "test", "identity": "ephemeral release-candidate TEST key (not a production identity)"}
                if os.environ["SANTA_RELEASE_SIGNING"] == "test" else
                {"mode": "external", "identity": "owner-held production OpenPGP release key; detached signature SHA256SUMS.asc over SHA256SUMS, made after the build by the key holder (docs/RELEASE-SIGNING.md)"}),
}
json.dump(prov, open(f"{out}/provenance.json", "w"), indent=1, sort_keys=True)
PY
version=$(python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$out/provenance.json")
for arch in x86_64 aarch64; do
  ( cd "$work/clone-1" && SBOM_CREATED=$(date -u +%Y-%m-%dT%H:%M:%SZ) python3 -I scripts/sbom.py "$arch-unknown-linux-musl" "$out/santa-$version-$arch-linux-musl" "$commit" ) > "$out/santa-$version-$arch-linux-musl.spdx.json"
done
( cd "$out" && sha256sum santa-* provenance.json build-info-*.json > SHA256SUMS )
if [ "$signing" = external ]; then
  "$repo/scripts/verify-provenance.sh" "$out" "$repo" "$commit" -
  echo "UNSIGNED: SHA256SUMS is to be signed by the release key holder (scripts/sign-release.sh)"
  exit 0
fi
# Test signing in a throwaway container (gnupg is build/test tooling only).
docker run --rm -v "$out:/d" "$(image_ref debian:13)" sh -euc '
  apt-get -qq update >/dev/null && apt-get -qq install -y gnupg >/dev/null 2>&1
  export GNUPGHOME=$(mktemp -d)
  gpg --batch --pinentry-mode loopback --passphrase "" --quick-gen-key "Santa RC TEST signing key - not a production identity <rc-test@example.invalid>" ed25519 sign 30d >/dev/null 2>&1
  gpg --armor --export > /d/RC-TEST-SIGNING-KEY.asc
  gpg --batch --pinentry-mode loopback --passphrase "" --armor --detach-sign -o /d/SHA256SUMS.asc /d/SHA256SUMS
  gpg --list-keys --with-colons | awk -F: "/^fpr/{print \"RC test key fingerprint: \" \$10; exit}"
  rm -rf "$GNUPGHOME"; chown '"$(id -u):$(id -g)"' /d/*'
"$repo/scripts/verify-provenance.sh" "$out" "$repo" "$commit" "$out/RC-TEST-SIGNING-KEY.asc"
