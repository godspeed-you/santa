#!/bin/sh
# Strict verification of a Santa release asset set (SANTA-SPEC-01 §18.8,
# release profile "sigstore-keyless", Santa >= 0.1.1). Fails closed.
#
#   scripts/verify-release.sh [options] <release-dir> <version>
#
#   --trusted-root <file>  Sigstore trusted root obtained independently (offline
#                          verification); default: cosign's TUF-verified root (online)
#   --commit <id>          expected full source commit (e.g. from your own clone)
#   --repo <git-dir>       local clone: tag v<version> must be an annotated tag
#                          resolving to the release commit; tree, Cargo.lock and
#                          git-archive digests must match the provenance
#   --identity-ref <ref>   NON-PRODUCTION: accept the release workflow identity
#                          of <ref> instead of refs/tags/v<version> (candidates)
#   --unsigned             pre-signing check of a build directory: every check
#                          except the signature; the result is NOT authenticated
#
# Requires: cosign v3.1.6 (verified download, docs/RELEASE-SIGNING.md),
# python3 >= 3.8, sha256sum, git (for --repo), zstd or Python >= 3.14 (RPM
# payloads). Order: (1) exact asset inventory, (2) Sigstore authentication of
# SHA256SUMS against the fixed policy below, (3) manifest grammar and every
# digest, (4) authenticated certificate claims, provenance, build-info and
# SBOM bindings, (5) package payload identity, (6) optional tag resolution.
set -eu
REPO_URL=https://github.com/godspeed-you/santa
REPO_SLUG=godspeed-you/santa
WORKFLOW=.github/workflows/release.yml
ISSUER=https://token.actions.githubusercontent.com
COSIGN_VERSION=v3.1.6
here=$(cd "$(dirname "$0")" && pwd)
root=; commit=; repo=; ref=; unsigned=0
while [ $# -gt 2 ]; do
  case $1 in
    --trusted-root) root=$(cd "$(dirname "$2")" && pwd)/$(basename "$2"); shift 2 ;;
    --commit) commit=$2; shift 2 ;;
    --repo) repo=$(cd "$2" && pwd); shift 2 ;;
    --identity-ref) ref=$2; shift 2 ;;
    --unsigned) unsigned=1; shift ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
[ $# -eq 2 ] || { echo "usage: verify-release.sh [options] <release-dir> <version>" >&2; exit 2; }
dir=$(cd "$1" && pwd); version=$2
T=$(mktemp -d /tmp/santa-verify.XXXXXX); trap 'rm -rf "$T"' EXIT
fail() { echo "VERIFY FAIL: $*" >&2; exit 1; }
echo "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || fail "invalid version '$version'"
prod_ref=refs/tags/v$version
production=1
if [ -n "$ref" ] && [ "$ref" != "$prod_ref" ]; then production=0; else ref=$prod_ref; fi
case $ref in refs/tags/v*|refs/heads/*) ;; *) fail "unsupported identity ref $ref" ;; esac
[ "$production" = 1 ] && trigger=push || trigger="push or workflow_dispatch"
identity="$REPO_URL/$WORKFLOW@$ref"
[ -z "$commit" ] || echo "$commit" | grep -Eqx '[0-9a-f]{64}|[0-9a-f]{40}' || fail "--commit must be a full commit id"

# (1) Exact inventory: regular files only, nothing missing, nothing extra.
python3 -I - "$dir" "$version" "$unsigned" <<'PY' || fail "asset inventory"
import os, re, stat, sys
d, v, unsigned = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
payload = []
for a, deb in (("x86_64", "amd64"), ("aarch64", "arm64")):
    payload += [f"santa-{v}-{a}-linux-musl", f"santa-{v}-{a}-linux-musl.spdx.json",
                f"santa_{v}_{deb}.deb", f"santa_{v}_{deb}.deb.spdx.json",
                f"santa-{v}-1.{a}.rpm", f"santa-{v}-1.{a}.rpm.spdx.json", f"build-info-{a}.json"]
payload += ["build-info-packages.json", "provenance.json"]
want = set(payload) | {"SHA256SUMS"} | (set() if unsigned else {"SHA256SUMS.sigstore.json"})
have = set(os.listdir(d))
problems = []
for n in sorted(have):
    st = os.lstat(os.path.join(d, n))
    if not stat.S_ISREG(st.st_mode):
        problems.append(f"{n}: not a regular file")
missing, extra = sorted(want - have), sorted(have - want)
if unsigned and "SHA256SUMS.sigstore.json" in extra:
    extra.remove("SHA256SUMS.sigstore.json")
problems += [f"missing asset {n}" for n in missing] + [f"unexpected file {n}" for n in extra]
if problems:
    print("\n".join(problems), file=sys.stderr); sys.exit(1)
print(f"ok: exact asset inventory ({len(want)} files)")
PY

# (2) Authenticate SHA256SUMS (before trusting any of its contents).
if [ "$unsigned" = 1 ]; then
  echo "NOTE: --unsigned: the Sigstore signature is NOT checked; the result is not authenticated"
else
  command -v cosign >/dev/null || fail "cosign $COSIGN_VERSION is required"
  cv=$(cosign version --json 2>/dev/null | python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("gitVersion",""))' 2>/dev/null || true)
  [ "$cv" = "$COSIGN_VERSION" ] || fail "cosign $COSIGN_VERSION required (found '${cv:-unknown}')"
  set -- verify-blob --bundle "$dir/SHA256SUMS.sigstore.json" \
    --certificate-identity "$identity" --certificate-oidc-issuer "$ISSUER" \
    --certificate-github-workflow-repository "$REPO_SLUG" --certificate-github-workflow-ref "$ref"
  # Production releases come only from a pushed tag; candidates may come
  # from a branch push or a manual dispatch (non-production either way).
  [ "$production" = 0 ] || set -- "$@" --certificate-github-workflow-trigger push
  [ -z "$commit" ] || set -- "$@" --certificate-github-workflow-sha "$commit"
  [ -z "$root" ] || set -- "$@" --trusted-root "$root"
  cosign "$@" "$dir/SHA256SUMS" > "$T/cosign.log" 2>&1 || { sed 's/^/  cosign: /' "$T/cosign.log" >&2; fail "Sigstore verification of SHA256SUMS (identity $identity, issuer $ISSUER)"; }
  echo "ok: SHA256SUMS signed by $identity (issuer $ISSUER, trigger $trigger$( [ -n "$root" ] && echo ", trusted root $(basename "$root"), offline"))"
fi

# (3)-(5) Manifest grammar, digests, claims, provenance, packages.
python3 -I - "$dir" "$version" "$unsigned" "$commit" "$identity" "$ref" "$production" "$here" "$T/commit" <<'PY' || fail "release content"
import base64, hashlib, json, os, re, subprocess, sys
d, v, unsigned, want_commit, identity, ref, production, here, commit_out = sys.argv[1:]
unsigned = unsigned == "1"; production = production == "1"
problems = []
def need(c, m):
    if not c: problems.append(m)
sha = lambda p: hashlib.sha256(open(os.path.join(d, p), "rb").read()).hexdigest()
raw = open(os.path.join(d, "SHA256SUMS"), "rb").read()
if raw.startswith(b"\xef\xbb\xbf") or b"\r" in raw or not raw.endswith(b"\n"):
    sys.exit("SHA256SUMS: byte-order mark, CR or missing final newline")
entries, seen = {}, set()
safe = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+~-]*")
for line in raw.decode("ascii").splitlines():
    m = re.fullmatch(r"([0-9a-f]{64})  (\S+)", line)
    if not m:
        sys.exit(f"SHA256SUMS: malformed line {line!r}")
    h, n = m.groups()
    if not safe.fullmatch(n) or n in (".", ".."):
        sys.exit(f"SHA256SUMS: unsafe file name {n!r}")
    if n in seen:
        sys.exit(f"SHA256SUMS: duplicate entry {n}")
    seen.add(n); entries[n] = h
expected = set(os.listdir(d)) - {"SHA256SUMS", "SHA256SUMS.sigstore.json"}
if set(entries) != expected:
    sys.exit(f"SHA256SUMS covers {sorted(set(entries) ^ expected)} differently from the asset inventory")
for n, h in entries.items():
    if sha(n) != h:
        sys.exit(f"digest mismatch: {n}")
print(f"ok: SHA256SUMS grammar and all {len(entries)} digests")

# Authenticated certificate claims (cosign verified this certificate above).
claims = {}
if not unsigned:
    b = json.load(open(os.path.join(d, "SHA256SUMS.sigstore.json")))
    vm = b["verificationMaterial"]
    cert = vm.get("certificate") or vm["x509CertificateChain"]["certificates"][0]
    der = base64.b64decode(cert["rawBytes"])
    def tlv(buf, i):
        tag = buf[i]; i += 1; l = buf[i]; i += 1
        if l & 0x80:
            k = l & 0x7f; l = int.from_bytes(buf[i:i + k], "big"); i += k
        return tag, buf[i:i + l], i + l
    def children(buf):
        i, out = 0, []
        while i < len(buf):
            t, val, i = tlv(buf, i); out.append((t, val))
        return out
    def oid(b):
        n = [b[0] // 40, b[0] % 40]; x = 0
        for c in b[1:]:
            x = (x << 7) | (c & 0x7f)
            if not c & 0x80: n.append(x); x = 0
        return ".".join(map(str, n))
    _, certseq, _ = tlv(der, 0)
    tbs = children(certseq)[0][1]  # Certificate ::= SEQUENCE { tbsCertificate, ... }
    for t, val in children(tbs):
        if t == 0xa3:
            for _, ext in children(children(val)[0][1]):
                parts = children(ext)
                o = oid(parts[0][1]); octet = parts[-1][1]
                if o.startswith("1.3.6.1.4.1.57264.1.") and int(o.rsplit(".", 1)[1]) >= 8:
                    _, s, _ = tlv(octet, 0); claims[o] = s.decode()
                elif o == "2.5.29.17":
                    claims["san"] = [val2.decode() for t2, val2 in children(children(octet)[0][1]) if t2 == 0x86]
    F = "1.3.6.1.4.1.57264.1."
    need(claims.get("san") == [identity], f"certificate SAN {claims.get('san')} != {identity}")
    need(claims.get(F + "8") == "https://token.actions.githubusercontent.com", "certificate issuer claim")
    need(claims.get(F + "14") == ref, f"certificate source ref {claims.get(F + '14')} != {ref}")
    need(claims.get(F + "12") == "https://github.com/godspeed-you/santa", "certificate source repository")
    cert_commit = claims.get(F + "13", "")
    need(re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", cert_commit or "") is not None, "certificate source digest")
    if want_commit:
        need(cert_commit == want_commit, f"certificate source digest {cert_commit} != expected {want_commit}")
    want_commit = want_commit or cert_commit
p = json.load(open(os.path.join(d, "provenance.json")))
need(p.get("schema") == "santa-provenance/2", "provenance schema")
need(p.get("version") == v and p.get("release") == {"version": v, "tag": f"v{v}"}, f"provenance is for version {p.get('version')}, not {v}")
src = p.get("source", {})
if want_commit:
    need(src.get("commit") == want_commit, f"provenance commit {src.get('commit')} != {want_commit}")
for a in p.get("artifacts", []):
    need(entries.get(a["name"]) == a["sha256"], f"provenance digest of {a['name']}")
    need(os.path.getsize(os.path.join(d, a["name"])) == a["size"], f"provenance size of {a['name']}")
kinds = sorted((a["kind"], a["target"]) for a in p.get("artifacts", []))
need(kinds == sorted([(k, t) for t in ("x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl") for k in ("binary", "deb", "rpm")]), "provenance artifact set")
rep = p.get("reproducibility", {}).get("results", [])
need(len(rep) == 6 and all(r["identical"] and r["build_1_sha256"] == entries.get(r["artifact"]) for r in rep), "reproducibility of all six installable artifacts")
s = p.get("signing", {})
if not unsigned:
    ci = p.get("ci", {})
    need(s.get("mode") == "sigstore-keyless" and s.get("certificate_identity") == identity and s.get("certificate_oidc_issuer") == "https://token.actions.githubusercontent.com", "provenance signing policy")
    need(s.get("production") is production, "provenance production flag")
    need(ci.get("github_repository") == "godspeed-you/santa" and ci.get("github_ref") == ref and ci.get("github_sha") == src.get("commit"), "provenance CI identity")
    need(ci.get("github_workflow_ref") == f"godspeed-you/santa/.github/workflows/release.yml@{ref}", "provenance workflow")
    run = claims.get("1.3.6.1.4.1.57264.1.21", "")
    need(run == f"https://github.com/godspeed-you/santa/actions/runs/{ci.get('github_run_id')}/attempts/{ci.get('github_run_attempt')}", f"certificate run {run} != provenance run")
for arch in ("x86_64", "aarch64"):
    bi = json.load(open(os.path.join(d, f"build-info-{arch}.json")))
    need(bi["source"] == src, f"build-info-{arch} source")
    need(entries.get(bi["artifact"]["name"]) == bi["artifact"]["sha256"], f"build-info-{arch} artifact digest")
bp = json.load(open(os.path.join(d, "build-info-packages.json")))
need(bp.get("source") == src and bp.get("version") == v, "build-info-packages source/version")
bins = {a["target"]: a["sha256"] for a in p["artifacts"] if a["kind"] == "binary"}
for arch, info in bp.get("packaging", {}).items():
    for pk in info["packages"]:
        need(entries.get(pk["name"]) == pk["sha256"], f"build-info-packages digest of {pk['name']}")
        need(pk["embedded_binary_sha256"] == bins.get(f"{arch}-unknown-linux-musl"), f"build-info-packages embedded binary of {pk['name']}")
# Package payload identity and metadata (independent extraction).
for a in p["artifacts"]:
    if a["kind"] == "binary":
        sb = json.load(open(os.path.join(d, a["name"] + ".spdx.json")))
        need(any(c["checksumValue"] == a["sha256"] for pk in sb["packages"] if pk["SPDXID"] == "SPDXRef-santa" for c in pk.get("checksums", [])), f"binary SBOM of {a['name']}")
        continue
    info = json.loads(subprocess.run([sys.executable, "-I", f"{here}/santa_release.py", "inspect", os.path.join(d, a["name"])], stdout=subprocess.PIPE, check=True).stdout)
    emb = hashlib.sha256(subprocess.run([sys.executable, "-I", f"{here}/santa_release.py", "extract", os.path.join(d, a["name"]), "/usr/bin/santa"], stdout=subprocess.PIPE, check=True).stdout).hexdigest()
    need(emb == bins[a["target"]] == a["embedded_binary_sha256"], f"{a['name']}: /usr/bin/santa is not the standalone binary")
    need(info["name"] == "santa" and info["version"] == v, f"{a['name']}: package name/version")
    need(info["architecture"] == a["architecture"], f"{a['name']}: architecture {info['architecture']}")
    need(info["native_signature"] == a["native_signature"] == "none", f"{a['name']}: native signature label")
    if a["kind"] == "rpm":
        need(info["release"] == "1" and info["license"] == "Apache-2.0" and info["payload_digest_ok"], f"{a['name']}: RPM release/license/payload digest")
    sb = json.load(open(os.path.join(d, a["name"] + ".spdx.json")))
    need(sb["packages"][0]["checksums"] == [{"algorithm": "SHA256", "checksumValue": a["sha256"]}], f"package SBOM of {a['name']}")
    need({f["fileName"] for f in sb["files"]} >= {"./usr/bin/santa"} and any(f["fileName"].startswith("(install script)") for f in sb["files"]), f"package SBOM content of {a['name']}")
if problems:
    print("\n".join(problems), file=sys.stderr); sys.exit(1)
print(f"ok: provenance, build-info, SBOMs and package payloads bind commit {src.get('commit')}")
open(commit_out, "w").write(src.get("commit", ""))
PY
rc=$(cat "$T/commit")

# (6) Tag resolution and source digests in an independent clone.
if [ -n "$repo" ]; then
  if [ "$production" = 1 ] && [ "$unsigned" = 1 ] && ! git -C "$repo" rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
    echo "NOTE: no tag v$version in $repo (candidate build): tag resolution not checked"
  elif [ "$production" = 1 ]; then
    [ "$(git -C "$repo" cat-file -t "refs/tags/v$version" 2>/dev/null)" = tag ] || fail "v$version is not an annotated tag in $repo"
    [ "$(git -C "$repo" rev-parse "refs/tags/v$version^{commit}")" = "$rc" ] || fail "tag v$version does not resolve to $rc"
    echo "ok: annotated tag v$version resolves to $rc"
  fi
  git -C "$repo" cat-file -e "$rc^{commit}" || fail "commit $rc not in $repo"
  python3 -I - "$dir" "$(git -C "$repo" rev-parse "$rc^{tree}")" "$(git -C "$repo" show "$rc:Cargo.lock" | sha256sum | cut -c1-64)" "$(git -C "$repo" archive --format=tar "$rc" | sha256sum | cut -c1-64)" <<'PY' || fail "source digests"
import json, sys
d, tree, lock, arch = sys.argv[1:]
s = json.load(open(f"{d}/provenance.json"))["source"]
bad = [k for k, w in (("tree", tree), ("cargo_lock_sha256", lock), ("git_archive_sha256", arch)) if s.get(k) != w]
if bad: sys.exit(f"provenance {bad} differ from the clone")
print("ok: tree, Cargo.lock and git-archive digests match the clone")
PY
fi
if [ "$unsigned" = 1 ]; then echo "UNAUTHENTICATED: all checks except the signature passed (commit $rc)"
elif [ "$production" = 1 ]; then echo "VERIFIED: Santa $version, commit $rc, production identity $identity"
else echo "VERIFIED-NON-PRODUCTION: candidate identity $identity, commit $rc (not a release authentication)"; fi
