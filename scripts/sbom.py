#!/usr/bin/env python3
"""Generate an SPDX 2.3 JSON SBOM for one release artifact (build tooling only).

    scripts/sbom.py <target-triple> <artifact-path> > santa-<ver>-<arch>.spdx.json

Walks the locked normal (non-dev, non-build) dependency graph that Cargo
resolves for the target, records versions, declared licenses and crates.io
checksums, and lists bundled C components (SQLite via libsqlite3-sys,
ring's C/assembly) explicitly. The artifact's SHA-256 is included.
"""
import hashlib, json, os, re, subprocess, sys

target, artifact = sys.argv[1], sys.argv[2]
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
    cwd=root))
lock = open(os.path.join(root, "Cargo.lock")).read()
checksums = {}
for block in lock.split("[[package]]"):
    n = re.search(r'name = "([^"]+)"', block); v = re.search(r'version = "([^"]+)"', block)
    c = re.search(r'checksum = "([0-9a-f]+)"', block)
    if n and v and c:
        checksums[(n.group(1), v.group(1))] = c.group(1)
pkgs = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
root_id = next(i for i, p in pkgs.items() if p["name"] == "santa" and p["source"] is None)
seen, stack = set(), [root_id]
while stack:
    i = stack.pop()
    if i in seen:
        continue
    seen.add(i)
    for d in nodes[i]["deps"]:
        if any(k["kind"] is None for k in d["dep_kinds"]):
            stack.append(d["pkg"])
def spdx_id(p):
    return "SPDXRef-crate-" + re.sub(r"[^A-Za-z0-9.-]", "-", f'{p["name"]}-{p["version"]}')
sha = hashlib.sha256(open(artifact, "rb").read()).hexdigest()
main = pkgs[root_id]
doc = {
    "spdxVersion": "SPDX-2.3", "dataLicense": "CC0-1.0", "SPDXID": "SPDXRef-DOCUMENT",
    "name": f"santa-{main['version']}-{target}",
    "documentNamespace": f"https://spdx.invalid/santa/{main['version']}/{target}/{sha}",
    "creationInfo": {"created": os.environ.get("SBOM_CREATED", "1970-01-01T00:00:00Z"), "creators": ["Tool: santa scripts/sbom.py"]},
    "packages": [], "relationships": [],
}
doc["packages"].append({
    "SPDXID": "SPDXRef-santa", "name": "santa", "versionInfo": main["version"],
    "licenseDeclared": main.get("license") or "NOASSERTION", "licenseConcluded": "NOASSERTION",
    "downloadLocation": "NOASSERTION", "filesAnalyzed": False, "copyrightText": "NOASSERTION",
    "packageFileName": os.path.basename(artifact),
    "checksums": [{"algorithm": "SHA256", "checksumValue": sha}],
    "primaryPackagePurpose": "APPLICATION",
})
doc["relationships"].append({"spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-santa"})
for i in sorted(seen - {root_id}, key=lambda i: (pkgs[i]["name"], pkgs[i]["version"])):
    p = pkgs[i]
    e = {
        "SPDXID": spdx_id(p), "name": p["name"], "versionInfo": p["version"],
        "licenseDeclared": p.get("license") or "NOASSERTION", "licenseConcluded": "NOASSERTION",
        "downloadLocation": f'https://crates.io/api/v1/crates/{p["name"]}/{p["version"]}/download',
        "filesAnalyzed": False, "copyrightText": "NOASSERTION",
        "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": f'pkg:cargo/{p["name"]}@{p["version"]}'}],
    }
    c = checksums.get((p["name"], p["version"]))
    if c:
        e["checksums"] = [{"algorithm": "SHA256", "checksumValue": c}]
    doc["packages"].append(e)
    doc["relationships"].append({"spdxElementId": "SPDXRef-santa", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": spdx_id(p)})
# Bundled native components.
for p in (pkgs[i] for i in seen):
    if p["name"] == "libsqlite3-sys":
        hdr = os.path.join(os.path.dirname(p["manifest_path"]), "sqlite3", "sqlite3.h")
        ver = "NOASSERTION"
        if os.path.exists(hdr):
            m = re.search(r'#define SQLITE_VERSION\s+"([^"]+)"', open(hdr, errors="replace").read())
            ver = m.group(1) if m else ver
        doc["packages"].append({"SPDXID": "SPDXRef-c-sqlite", "name": "SQLite (amalgamation, statically linked)", "versionInfo": ver,
            "licenseDeclared": "LicenseRef-Public-Domain", "licenseConcluded": "NOASSERTION", "downloadLocation": "https://sqlite.org",
            "filesAnalyzed": False, "copyrightText": "NOASSERTION"})
        doc["relationships"].append({"spdxElementId": spdx_id(p), "relationshipType": "CONTAINS", "relatedSpdxElement": "SPDXRef-c-sqlite"})
    if p["name"] == "ring":
        doc["packages"].append({"SPDXID": "SPDXRef-c-ring", "name": "ring C and assembly (BoringSSL-derived, statically linked)", "versionInfo": p["version"],
            "licenseDeclared": "Apache-2.0 AND ISC", "licenseConcluded": "NOASSERTION", "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False, "copyrightText": "NOASSERTION"})
        doc["relationships"].append({"spdxElementId": spdx_id(p), "relationshipType": "CONTAINS", "relatedSpdxElement": "SPDXRef-c-ring"})
doc["hasExtractedLicensingInfos"] = [{"licenseId": "LicenseRef-Public-Domain", "extractedText": "SQLite is in the public domain.", "name": "Public Domain"}]
json.dump(doc, sys.stdout, indent=1, sort_keys=True)
print()
