#!/bin/sh
# Builds the complete, UNSIGNED release asset set of the current (clean)
# commit (SANTA-SPEC-01 §18.4, §18.6). Signing is not done here: the
# authorized release workflow signs SHA256SUMS keyless (§18.7,
# .github/workflows/release.yml).
#
#   scripts/release-candidate.sh [output-dir]
#
# 1. Two independent fresh clones of the commit each build the x86_64 and
#    aarch64 binaries (scripts/build-release.sh) and the four native
#    packages from those binaries (packaging/native/build-packages.sh, with
#    SOURCE_DATE_EPOCH = commit time). All six installable files must be
#    byte-identical between the clones.
# 2. Independent extraction (scripts/santa_release.py) proves that
#    /usr/bin/santa in every package is the standalone binary.
# 3. SPDX SBOMs per binary and per package (payload files and install
#    scripts), build-info for binaries and packages, provenance.json
#    (santa-provenance/2) and SHA256SUMS over every payload asset.
# 4. scripts/verify-release.sh --unsigned checks the result.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$repo/dist}
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=all)" ]; then
  echo "release-candidate: working tree is not clean" >&2; exit 3
fi
commit=$(git -C "$repo" rev-parse HEAD)
epoch=$(git -C "$repo" log -1 --format=%ct "$commit")
created=$(date -u -d "@$epoch" +%Y-%m-%dT%H:%M:%SZ)
work=$(mktemp -d /tmp/santa-rc.XXXXXX)
trap 'rm -rf "$work"' EXIT
for n in 1 2; do
  git clone --quiet --no-local "$repo" "$work/clone-$n"
  git -C "$work/clone-$n" checkout --quiet --detach "$commit"
done
for n in 1 2; do
  for arch in x86_64 aarch64; do
    echo "== clone $n: build $arch binary" >&2
    "$work/clone-$n/scripts/build-release.sh" "$arch" "$work/out-$n" "$commit" >/dev/null
  done
  version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$work/clone-$n/Cargo.toml" | head -1)
  for arch in x86_64 aarch64; do
    echo "== clone $n: build $arch packages" >&2
    SOURCE_DATE_EPOCH=$epoch "$work/clone-$n/packaging/native/build-packages.sh" "$arch" \
      "$work/out-$n/santa-$version-$arch-linux-musl" "$work/out-$n" "$work/clone-$n" >/dev/null
  done
done
rm -rf "$out"; mkdir -p "$out"; out=$(cd "$out" && pwd)
python3 -I - "$work" "$out" "$version" "$repo" <<'PY'
import hashlib, json, os, shutil, subprocess, sys
work, out, version, repo = sys.argv[1:]
sha = lambda p: hashlib.sha256(open(p, "rb").read()).hexdigest()
arts, infos, repro = [], {}, []
installables = []
for arch, debarch in (("x86_64", "amd64"), ("aarch64", "arm64")):
    installables += [f"santa-{version}-{arch}-linux-musl", f"santa_{version}_{debarch}.deb", f"santa-{version}-1.{arch}.rpm"]
for name in installables:
    d1, d2 = sha(f"{work}/out-1/{name}"), sha(f"{work}/out-2/{name}")
    repro.append({"artifact": name, "build_1_sha256": d1, "build_2_sha256": d2, "identical": d1 == d2})
    if d1 != d2:
        sys.exit(f"reproducibility failure for {name}: {d1} != {d2}")
    shutil.copy(f"{work}/out-1/{name}", f"{out}/{name}")
pk = {}
for arch in ("x86_64", "aarch64"):
    i1 = json.load(open(f"{work}/out-1/build-info-{arch}.json"))
    i2 = json.load(open(f"{work}/out-2/build-info-{arch}.json"))
    if i1 != i2:
        sys.exit(f"build-info differs between the clones for {arch}")
    p1 = json.load(open(f"{work}/out-1/packaging-info-{arch}.json"))
    if p1 != json.load(open(f"{work}/out-2/packaging-info-{arch}.json")):
        sys.exit(f"packaging-info differs between the clones for {arch}")
    shutil.copy(f"{work}/out-1/build-info-{arch}.json", f"{out}/build-info-{arch}.json")
    infos[arch], pk[arch] = i1, p1
    arts.append({"name": i1["artifact"]["name"], "kind": "binary", "target": i1["build"]["target"],
                 "sha256": i1["artifact"]["sha256"], "size": i1["artifact"]["size"]})
    for p in p1["packages"]:
        f = f"{out}/{p['name']}"
        embedded = hashlib.sha256(subprocess.run([sys.executable, "-I", f"{repo}/scripts/santa_release.py", "extract", f, "/usr/bin/santa"],
                                                 stdout=subprocess.PIPE, check=True).stdout).hexdigest()
        if embedded != i1["artifact"]["sha256"] or embedded != p["embedded_binary_sha256"]:
            sys.exit(f"{p['name']}: /usr/bin/santa ({embedded}) is not the standalone binary")
        arts.append({"name": p["name"], "kind": p["format"], "target": i1["build"]["target"], "architecture": p["architecture"],
                     "sha256": p["sha256"], "size": os.path.getsize(f), "embedded_binary": "/usr/bin/santa",
                     "embedded_binary_sha256": embedded, "native_signature": "none"})
src = infos["x86_64"]["source"]
assert all(i["source"] == src for i in infos.values())
json.dump({"schema": "santa-build-info-packages/1", "version": version, "source": src,
           "packaging": {a: {k: v for k, v in p.items() if k != "schema"} for a, p in pk.items()}},
          open(f"{out}/build-info-packages.json", "w"), indent=1, sort_keys=True)
env = os.environ
ci = None
if env.get("GITHUB_ACTIONS") == "true":
    ci = {k.lower(): env.get(k) for k in ("GITHUB_REPOSITORY", "GITHUB_WORKFLOW_REF", "GITHUB_REF", "GITHUB_SHA",
                                         "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_EVENT_NAME", "RUNNER_OS", "RUNNER_ARCH")}
    ci["server_url"] = env.get("GITHUB_SERVER_URL")
    if ci["github_sha"] != src["commit"]:
        sys.exit("GITHUB_SHA is not the built commit")
mode = env.get("SANTA_RELEASE_SIGNING", "unsigned")
if mode not in ("unsigned", "sigstore-keyless"):
    sys.exit("SANTA_RELEASE_SIGNING must be unsigned or sigstore-keyless")
signing = {"mode": "unsigned", "note": "local build; no release signature"}
if mode == "sigstore-keyless":
    if not ci:
        sys.exit("sigstore-keyless provenance is only produced by the release workflow")
    wf = ci["github_workflow_ref"]  # <owner>/<repo>/.github/workflows/<file>@<ref>
    signing = {"mode": "sigstore-keyless", "bundle": "SHA256SUMS.sigstore.json", "signed_file": "SHA256SUMS",
               "certificate_identity": f"{ci['server_url']}/{wf}",
               "certificate_oidc_issuer": "https://token.actions.githubusercontent.com",
               "production": ci["github_ref"] == f"refs/tags/v{version}"}
prov = {
    "schema": "santa-provenance/2", "version": version,
    "release": {"version": version, "tag": f"v{version}"},
    "source": src,
    "builders": {a: i["builder"] for a, i in infos.items()},
    "builds": {a: i["build"] for a, i in infos.items()},
    "packaging": {a: {"toolchain": p["toolchain"], "options": p["options"], "source_date_epoch": p["source_date_epoch"]} for a, p in pk.items()},
    "artifacts": arts,
    "reproducibility": {"method": "two independent fresh git clones of the commit; binaries from git-archive extractions with fresh target volumes; packages from each clone's binaries and sources with the pinned toolchain",
                        "results": repro},
    "ci": ci or {"note": "not built by a CI workflow"},
    "signing": signing,
}
json.dump(prov, open(f"{out}/provenance.json", "w"), indent=1, sort_keys=True)
PY
for arch in x86_64 aarch64; do
  ( cd "$work/clone-1" && SBOM_CREATED=$created python3 -I scripts/sbom.py "$arch-unknown-linux-musl" "$out/santa-$version-$arch-linux-musl" "$commit" ) > "$out/santa-$version-$arch-linux-musl.spdx.json"
done
for p in "santa_${version}_amd64.deb:x86_64" "santa-${version}-1.x86_64.rpm:x86_64" "santa_${version}_arm64.deb:aarch64" "santa-${version}-1.aarch64.rpm:aarch64"; do
  f=${p%%:*}; a=${p#*:}
  python3 -I "$repo/scripts/santa_release.py" sbom "$out/$f" "$out/santa-$version-$a-linux-musl.spdx.json" "$created" > "$out/$f.spdx.json"
done
( cd "$out" && LC_ALL=C ls | grep -v '^SHA256SUMS' | xargs sha256sum > SHA256SUMS )
"$repo/scripts/verify-release.sh" --unsigned --commit "$commit" --repo "$repo" "$out" "$version"
