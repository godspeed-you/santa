#!/usr/bin/env python3
"""Generate an SPDX 2.3 JSON SBOM for one release artifact (build tooling only).

    scripts/sbom.py <target-triple> <artifact-path> [<commit>] > santa.spdx.json

The package set is exactly what Cargo links into the release binary for the
target: `cargo tree -e normal,no-proc-macro --target <t>` (no dev, build or
proc-macro crates, no features unified from other targets). Versions,
licenses and crates.io checksums come from cargo metadata and Cargo.lock.
Bundled C components (SQLite amalgamation, ring's C/assembly) are listed with
digests of their sources. The artifact digest and the source commit/tree are
recorded for the santa package.
"""
import hashlib, json, os, re, subprocess, sys

target, artifact = sys.argv[1], sys.argv[2]
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
commit = sys.argv[3] if len(sys.argv) > 3 else subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
tree = subprocess.check_output(["git", "rev-parse", f"{commit}^{{tree}}"], cwd=root, text=True).strip()
tree_out = subprocess.check_output(
    ["cargo", "tree", "--locked", "-p", "santa", "-e", "normal,no-proc-macro", "--target", target,
     "--prefix", "none", "--format", "{p}"], cwd=root, text=True)
linked = set()
for line in tree_out.splitlines():
    m = re.match(r"^(\S+) v(\S+)", line.strip())
    if m and m.group(1) != "santa":
        linked.add((m.group(1), m.group(2)))
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root))
pkgs = {(p["name"], p["version"]): p for p in meta["packages"]}
lock = open(os.path.join(root, "Cargo.lock")).read()
checksums = {}
for block in lock.split("[[package]]"):
    n = re.search(r'name = "([^"]+)"', block); v = re.search(r'version = "([^"]+)"', block)
    c = re.search(r'checksum = "([0-9a-f]+)"', block)
    if n and v and c:
        checksums[(n.group(1), v.group(1))] = c.group(1)
def sid(n, v):
    return "SPDXRef-crate-" + re.sub(r"[^A-Za-z0-9.-]", "-", f"{n}-{v}")
sha = hashlib.sha256(open(artifact, "rb").read()).hexdigest()
santa = next(p for p in meta["packages"] if p["name"] == "santa" and p["source"] is None)
doc = {
    "spdxVersion": "SPDX-2.3", "dataLicense": "CC0-1.0", "SPDXID": "SPDXRef-DOCUMENT",
    "name": f"santa-{santa['version']}-{target}",
    "documentNamespace": f"https://spdx.invalid/santa/{santa['version']}/{target}/{sha}",
    "creationInfo": {"created": os.environ.get("SBOM_CREATED", "1970-01-01T00:00:00Z"), "creators": ["Tool: santa scripts/sbom.py"]},
    "packages": [{
        "SPDXID": "SPDXRef-santa", "name": "santa", "versionInfo": santa["version"],
        "licenseDeclared": santa.get("license") or "NOASSERTION", "licenseConcluded": "NOASSERTION",
        "downloadLocation": "NOASSERTION", "filesAnalyzed": False, "copyrightText": "NOASSERTION",
        "packageFileName": os.path.basename(artifact), "primaryPackagePurpose": "APPLICATION",
        "checksums": [{"algorithm": "SHA256", "checksumValue": sha}],
        "sourceInfo": f"built from git commit {commit} (tree {tree}); see provenance.json",
    }],
    "relationships": [{"spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-santa"}],
}
for (n, v) in sorted(linked):
    p = pkgs.get((n, v), {})
    e = {
        "SPDXID": sid(n, v), "name": n, "versionInfo": v,
        "licenseDeclared": p.get("license") or "NOASSERTION", "licenseConcluded": "NOASSERTION",
        "downloadLocation": f"https://crates.io/api/v1/crates/{n}/{v}/download",
        "filesAnalyzed": False, "copyrightText": "NOASSERTION",
        "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": f"pkg:cargo/{n}@{v}"}],
    }
    if (n, v) in checksums:
        e["checksums"] = [{"algorithm": "SHA256", "checksumValue": checksums[(n, v)]}]
    doc["packages"].append(e)
    doc["relationships"].append({"spdxElementId": "SPDXRef-santa", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": sid(n, v)})
for (n, v) in sorted(linked):
    p = pkgs.get((n, v))
    if not p:
        continue
    base = os.path.dirname(p["manifest_path"])
    if n == "libsqlite3-sys":
        c = os.path.join(base, "sqlite3", "sqlite3.c")
        h = os.path.join(base, "sqlite3", "sqlite3.h")
        ver = re.search(r'#define SQLITE_VERSION\s+"([^"]+)"', open(h, errors="replace").read()).group(1)
        doc["packages"].append({"SPDXID": "SPDXRef-c-sqlite", "name": "SQLite amalgamation (statically linked)", "versionInfo": ver,
            "licenseDeclared": "LicenseRef-Public-Domain", "licenseConcluded": "NOASSERTION", "downloadLocation": "https://sqlite.org",
            "filesAnalyzed": False, "copyrightText": "NOASSERTION",
            "checksums": [{"algorithm": "SHA256", "checksumValue": hashlib.sha256(open(c, "rb").read()).hexdigest()}],
            "comment": "checksum of sqlite3.c as bundled in libsqlite3-sys"})
        doc["relationships"].append({"spdxElementId": sid(n, v), "relationshipType": "CONTAINS", "relatedSpdxElement": "SPDXRef-c-sqlite"})
    if n == "ring":
        hs = hashlib.sha256()
        for d, _, fs in sorted(os.walk(base)):
            for f in sorted(fs):
                if f.endswith((".c", ".h", ".S", ".pl", ".inl")):
                    hs.update(os.path.relpath(os.path.join(d, f), base).encode() + b"\0")
                    hs.update(open(os.path.join(d, f), "rb").read())
        doc["packages"].append({"SPDXID": "SPDXRef-c-ring", "name": "ring C and assembly (BoringSSL-derived, statically linked)", "versionInfo": v,
            "licenseDeclared": "Apache-2.0 AND ISC", "licenseConcluded": "NOASSERTION", "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False, "copyrightText": "NOASSERTION",
            "checksums": [{"algorithm": "SHA256", "checksumValue": hs.hexdigest()}],
            "comment": "SHA-256 over (relative path NUL contents) of all C/asm/perl sources in the crate, sorted"})
        doc["relationships"].append({"spdxElementId": sid(n, v), "relationshipType": "CONTAINS", "relatedSpdxElement": "SPDXRef-c-ring"})
doc["hasExtractedLicensingInfos"] = [{"licenseId": "LicenseRef-Public-Domain", "extractedText": "SQLite is in the public domain.", "name": "Public Domain"}]
json.dump(doc, sys.stdout, indent=1, sort_keys=True)
print()
