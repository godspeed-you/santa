#!/usr/bin/env python3
"""Release tooling for Santa's native packages (build/verification only,
never part of Santa itself). Python standard library only; RPM payloads
need Python >= 3.14 (compression.zstd) or the `zstd` command.

Independent of Santa's own Rust parsers, so it can check Santa's release
packages without trusting the code under test.

    santa_release.py inspect <package>                 JSON: metadata, files, scripts, signature status
    santa_release.py extract <package> <path>          bytes of one payload file to stdout
    santa_release.py sbom <package> <binary-sbom> <created>   SPDX 2.3 package SBOM to stdout
"""
import hashlib, io, json, lzma, os, struct, subprocess, sys, tarfile


# ------------------------------------------------------------------ DEB --
def _ar_members(data):
    if not data.startswith(b"!<arch>\n"):
        raise ValueError("not an ar archive")
    off, out = 8, []
    while off + 60 <= len(data):
        hdr = data[off:off + 60]
        if hdr[58:60] != b"`\n":
            raise ValueError("bad ar member header")
        name = hdr[:16].decode().strip().rstrip("/")
        size = int(hdr[48:58].decode().strip())
        body = data[off + 60:off + 60 + size]
        if len(body) != size:
            raise ValueError("truncated ar member")
        out.append((name, body))
        off += 60 + size + (size & 1)
    if off != len(data):
        raise ValueError("trailing bytes after the last ar member")
    return out


def _tar_open(name, body):
    if name.endswith(".xz"):
        body = lzma.decompress(body)
    elif name.endswith(".tar"):
        pass
    else:
        raise ValueError(f"unsupported member compression: {name}")
    return tarfile.open(fileobj=io.BytesIO(body), mode="r:")


def _deb(data):
    members = _ar_members(data)
    names = [n for n, _ in members]
    if names[:1] != ["debian-binary"] or members[0][1] != b"2.0\n":
        raise ValueError("not a version 2.0 Debian binary package")
    ctl = next(b for n, b in members if n.startswith("control.tar"))
    dname = next(n for n, _ in members if n.startswith("data.tar"))
    dat = next(b for n, b in members if n == dname)
    control, scripts = {}, {}
    with _tar_open(next(n for n in names if n.startswith("control.tar")), ctl) as t:
        for m in t.getmembers():
            if not m.isfile():
                continue
            b = t.extractfile(m).read()
            n = m.name.lstrip("./")
            if n == "control":
                key = None
                for line in b.decode().splitlines():
                    if line.startswith((" ", "\t")) and key:
                        control[key] += "\n" + line.strip()
                    elif ":" in line:
                        key, v = line.split(":", 1)
                        control[key] = v.strip()
            scripts[n] = b
    files = []
    with _tar_open(dname, dat) as t:
        for m in t.getmembers():
            path = "/" + m.name.lstrip("./") if m.name not in (".", "./") else "/"
            e = {"path": path, "mode": f"{m.mode:04o}", "owner": f"{m.uname or m.uid}:{m.gname or m.gid}",
                 "type": "dir" if m.isdir() else "file" if m.isfile() else "symlink" if m.issym() else "other"}
            if m.isfile():
                b = t.extractfile(m).read()
                e["sha256"] = hashlib.sha256(b).hexdigest()
                e["sha1"] = hashlib.sha1(b).hexdigest()
                e["size"] = len(b)
            files.append(e)
    conffiles = scripts.get("conffiles", b"").decode().split()
    return {
        "format": "deb", "name": control.get("Package"), "version": control.get("Version"),
        "architecture": control.get("Architecture"), "license": None, "control": control,
        "files": files, "config_files": conffiles,
        "scripts": {k: v.decode() for k, v in scripts.items() if k in ("preinst", "postinst", "prerm", "postrm")},
        "native_signature": "none" if not any(n.startswith("_gpg") for n in names) else "present",
        "members": names,
    }


def _deb_file(data, path):
    for n, b in _ar_members(data):
        if n.startswith("data.tar"):
            with _tar_open(n, b) as t:
                for m in t.getmembers():
                    if m.isfile() and "/" + m.name.lstrip("./") == path:
                        return t.extractfile(m).read()
    raise KeyError(path)


# ------------------------------------------------------------------ RPM --
def _rpm_header(data, off):
    if data[off:off + 4] != b"\x8e\xad\xe8\x01":
        raise ValueError("bad RPM header magic")
    n, size = struct.unpack(">II", data[off + 8:off + 16])
    idx = off + 16
    store = idx + 16 * n
    end = store + size
    if end > len(data):
        raise ValueError("truncated RPM header")
    tags = {}
    for i in range(n):
        tag, typ, o, cnt = struct.unpack(">iiii", data[idx + 16 * i: idx + 16 * i + 16])
        p = store + o
        if typ in (6, 8, 9):  # STRING, STRING_ARRAY, I18NSTRING
            vals, q = [], p
            for _ in range(cnt if typ != 6 else 1):
                z = data.index(b"\0", q)
                vals.append(data[q:z].decode("utf-8", "replace"))
                q = z + 1
            tags[tag] = vals[0] if typ == 6 else vals
        elif typ == 4:  # INT32
            tags[tag] = list(struct.unpack(f">{cnt}I", data[p:p + 4 * cnt]))
        elif typ == 3:  # INT16
            tags[tag] = list(struct.unpack(f">{cnt}H", data[p:p + 2 * cnt]))
        elif typ == 7:  # BIN
            tags[tag] = data[p:p + cnt]
        else:
            tags[tag] = None
    return tags, end


def _zstd(b):
    try:
        from compression import zstd  # Python >= 3.14
        return zstd.decompress(b)
    except ImportError:
        return subprocess.run(["zstd", "-dc"], input=b, stdout=subprocess.PIPE, check=True).stdout


def _rpm_parts(data):
    if data[:4] != b"\xed\xab\xee\xdb":
        raise ValueError("not an RPM package (lead)")
    sig, end = _rpm_header(data, 96)
    end += (-end) % 8
    hdr, pend = _rpm_header(data, end)
    return sig, hdr, data[pend:]


def _cpio_files(payload):
    off = 0
    while True:
        h = payload[off:off + 110]
        if h[:6] != b"070701":
            raise ValueError("unsupported cpio format")
        f = [int(h[6 + 8 * i: 14 + 8 * i], 16) for i in range(13)]
        mode, fsize, nsize = f[1], f[6], f[11]
        name = payload[off + 110: off + 110 + nsize - 1].decode()
        off += 110 + nsize
        off += (-off) % 4
        body = payload[off:off + fsize]
        off += fsize
        off += (-off) % 4
        if name == "TRAILER!!!":
            return
        yield "/" + name.lstrip("./"), mode, body


def _rpm(data):
    sig, h, comp = _rpm_parts(data)
    if h.get(1124) != "cpio" or h.get(1125) != "zstd":
        raise ValueError(f"unsupported payload {h.get(1124)}/{h.get(1125)}")
    payload_sha = hashlib.sha256(comp).hexdigest()
    digests = h.get(5092) or []
    dirs, bases, didx = h.get(1118, []), h.get(1117, []), h.get(1116, [])
    names = [dirs[d] + b for d, b in zip(didx, bases)]
    modes, users, groups, flags = h.get(1030, []), h.get(1039, []), h.get(1040, []), h.get(1037, [])
    content = {n: (m, b) for n, m, b in _cpio_files(_zstd(comp))}
    files, config = [], []
    for i, n in enumerate(names):
        m = modes[i]
        e = {"path": n, "mode": f"{m & 0o7777:04o}", "owner": f"{users[i]}:{groups[i]}",
             "type": {0o040000: "dir", 0o100000: "file", 0o120000: "symlink"}.get(m & 0o170000, "other")}
        if flags[i] & 1:
            config.append(n)
        if e["type"] == "file":
            b = content[n][1]
            e["sha256"] = hashlib.sha256(b).hexdigest()
            e["sha1"] = hashlib.sha1(b).hexdigest()
            e["size"] = len(b)
        files.append(e)
    scripts = {k: h[t] for k, t in (("pre", 1023), ("post", 1024), ("preun", 1025), ("postun", 1026)) if t in h}
    signed = any(t in sig for t in (267, 268, 1002, 1005))
    return {
        "format": "rpm", "name": h.get(1000), "version": h.get(1001), "release": h.get(1002),
        "architecture": h.get(1022), "license": h.get(1014), "summary": h.get(1004),
        "requires": h.get(1049, []), "files": files, "config_files": config, "scripts": scripts,
        "native_signature": "present" if signed else "none",
        "payload_sha256": payload_sha, "payload_digest_ok": payload_sha in digests,
        "header_sha256_present": 273 in sig,
    }


def _rpm_file(data, path):
    _, h, comp = _rpm_parts(data)
    for n, _m, b in _cpio_files(_zstd(comp)):
        if n == path:
            return b
    raise KeyError(path)


def inspect(path):
    data = open(path, "rb").read()
    info = _deb(data) if path.endswith(".deb") else _rpm(data)
    info["file"] = os.path.basename(path)
    info["sha256"] = hashlib.sha256(data).hexdigest()
    info["size"] = len(data)
    return info


def extract(path, member):
    data = open(path, "rb").read()
    return _deb_file(data, member) if path.endswith(".deb") else _rpm_file(data, member)


def sbom(path, binary_sbom, created):
    """SPDX 2.3 document for one native package: the package, every payload
    file and every install script, and a reference to the binary SBOM."""
    i = inspect(path)
    bs = json.load(open(binary_sbom))
    bsb = open(binary_sbom, "rb").read()
    def fid(p):
        return "SPDXRef-file" + "".join(c if c.isalnum() or c in ".-" else "-" for c in p)
    ver = i["version"] + (f"-{i['release']}" if i.get("release") else "")
    doc = {
        "spdxVersion": "SPDX-2.3", "dataLicense": "CC0-1.0", "SPDXID": "SPDXRef-DOCUMENT",
        "name": i["file"],
        "documentNamespace": f"https://spdx.invalid/santa/{i['version']}/{i['file']}/{i['sha256']}",
        "creationInfo": {"created": created, "creators": ["Tool: santa scripts/santa_release.py"]},
        "externalDocumentRefs": [{
            "externalDocumentId": "DocumentRef-santa-binary", "spdxDocument": bs["documentNamespace"],
            "checksum": {"algorithm": "SHA1", "checksumValue": hashlib.sha1(bsb).hexdigest()}}],
        "packages": [{
            "SPDXID": "SPDXRef-package", "name": i["name"], "versionInfo": ver,
            "packageFileName": i["file"], "downloadLocation": "NOASSERTION", "filesAnalyzed": True,
            "licenseDeclared": "Apache-2.0", "licenseConcluded": "NOASSERTION", "copyrightText": "NOASSERTION",
            "primaryPackagePurpose": "INSTALL",
            "checksums": [{"algorithm": "SHA256", "checksumValue": i["sha256"]}],
            "comment": (f"native {i['format'].upper()} package for {i['architecture']}; native package signature: "
                        f"{i['native_signature']} (authenticated by the release SHA256SUMS and its Sigstore bundle); "
                        f"configuration files: {', '.join(i['config_files'])}; statically linked components of "
                        f"/usr/bin/santa: see DocumentRef-santa-binary"),
            "packageVerificationCode": {"packageVerificationCodeValue": hashlib.sha1(
                "".join(sorted(f["sha1"] for f in i["files"] if f["type"] == "file")).encode()).hexdigest()},
        }],
        "files": [],
        "relationships": [{"spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-package"}],
    }
    for f in i["files"]:
        if f["type"] != "file":
            continue
        doc["files"].append({
            "SPDXID": fid(f["path"]), "fileName": "." + f["path"],
            "checksums": [{"algorithm": "SHA1", "checksumValue": f["sha1"]}, {"algorithm": "SHA256", "checksumValue": f["sha256"]}],
            "licenseConcluded": "NOASSERTION", "copyrightText": "NOASSERTION",
            "comment": f"mode {f['mode']}, owner {f['owner']}" + (", configuration file" if f["path"] in i["config_files"] else ""),
        })
        doc["relationships"].append({"spdxElementId": "SPDXRef-package", "relationshipType": "CONTAINS", "relatedSpdxElement": fid(f["path"])})
    for name, text in sorted(i["scripts"].items()):
        b = text.encode()
        sid = fid(f"-install-script-{name}")
        doc["files"].append({
            "SPDXID": sid, "fileName": f"(install script) {name}",
            "checksums": [{"algorithm": "SHA1", "checksumValue": hashlib.sha1(b).hexdigest()},
                          {"algorithm": "SHA256", "checksumValue": hashlib.sha256(b).hexdigest()}],
            "fileTypes": ["SOURCE"], "licenseConcluded": "Apache-2.0", "copyrightText": "NOASSERTION",
            "comment": "maintainer script / scriptlet executed by the package manager as root",
        })
        doc["relationships"].append({"spdxElementId": "SPDXRef-package", "relationshipType": "CONTAINS", "relatedSpdxElement": sid})
    doc["relationships"].append({"spdxElementId": fid("/usr/bin/santa"), "relationshipType": "DESCRIBED_BY", "relatedSpdxElement": "DocumentRef-santa-binary:SPDXRef-santa"})
    return doc


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "inspect":
        json.dump(inspect(sys.argv[2]), sys.stdout, indent=1, sort_keys=True); print()
    elif cmd == "extract":
        sys.stdout.buffer.write(extract(sys.argv[2], sys.argv[3]))
    elif cmd == "sbom":
        json.dump(sbom(sys.argv[2], sys.argv[3], sys.argv[4]), sys.stdout, indent=1, sort_keys=True); print()
    else:
        sys.exit(f"unknown command {cmd}")
