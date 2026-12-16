#!/bin/sh
# Native DEB and RPM packages of Santa itself (SANTA-SPEC-01 §18.4-18.6).
#
#   SOURCE_DATE_EPOCH=<t> packaging/native/build-packages.sh <x86_64|aarch64> <santa-binary> <out-dir> [source-dir]
#
# Packages exactly <santa-binary> (the verified standalone release binary;
# its bytes are not modified: no strip, no build-id, no debuginfo) together
# with the units, tmpfiles entry, configuration templates and documents of
# <source-dir> (default: this checkout; release builds pass a clean
# `git archive` extraction). Writes santa_<v>_<amd64|arm64>.deb and
# santa-<v>-1.<arch>.rpm. Timestamps, owners, modes, file order and
# compression are normalized; tools are pinned (packaging/native/toolchain.lock).
set -eu
arch=$1; bin=$2; out=$3
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "${4:-$here/../..}" && pwd)
: "${SOURCE_DATE_EPOCH:?SOURCE_DATE_EPOCH must be set (release builds: the commit time)}"
case $arch in x86_64) debarch=amd64; elf=62 ;; aarch64) debarch=arm64; elf=183 ;; *) echo "unsupported arch $arch" >&2; exit 2 ;; esac
lock() { awk -v k="$1" '!/^#/ && $1==k {print $2}' "$src/packaging/native/toolchain.lock"; }
SANTA_IMAGES_LOCK=$src/tests/images.lock; . "$src/tests/lib/images.sh"
image=$(image_ref "$(lock image)" linux/amd64 2>/dev/null || image_ref "$(lock image)")
snapshot=$(lock snapshot); dpkgv=$(lock dpkg); rpmv=$(lock rpm)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$src/Cargo.toml" | head -1)
# Test-only packages for upgrade tests (never used for release assets): a
# lower version with a different configuration template.
test_version=${SANTA_PKG_TEST_VERSION:-}
[ -z "$test_version" ] || version=$test_version
[ -f "$bin" ] || { echo "no binary $bin" >&2; exit 2; }
# The binary must be a static ELF for the requested architecture.
python3 -I - "$bin" "$elf" <<'PY'
import struct, sys
b = open(sys.argv[1], "rb").read(64)
if b[:4] != b"\x7fELF" or b[4] != 2 or b[5] != 1:
    sys.exit("not a 64-bit little-endian ELF file")
if struct.unpack_from("<H", b, 18)[0] != int(sys.argv[2]):
    sys.exit("ELF machine does not match the requested architecture")
PY
bsha=$(sha256sum "$bin" | cut -c1-64)
mkdir -p "$out"; out=$(cd "$out" && pwd)
W=$(mktemp -d /tmp/santa-pkg.XXXXXX); trap 'rm -rf "$W"' EXIT
umask 022
R=$W/stage/root
install -d "$R/usr/bin" "$R/usr/lib/systemd/system" "$R/usr/lib/tmpfiles.d" "$R/etc/santa" "$R/usr/share/doc/santa/examples"
cp "$bin" "$R/usr/bin/santa"; chmod 0755 "$R/usr/bin/santa"
for u in santa-manage santa-serve; do
  sed 's#/usr/local/bin/santa#/usr/bin/santa#g' "$src/packaging/systemd/$u.service" > "$R/usr/lib/systemd/system/$u.service"
  grep -q '^ExecStart=/usr/bin/santa ' "$R/usr/lib/systemd/system/$u.service" || { echo "unit $u: ExecStart not rewritten" >&2; exit 1; }
done
cp "$src/packaging/tmpfiles/santa.conf" "$R/usr/lib/tmpfiles.d/santa.conf"
cp "$src/packaging/config/manage.toml" "$src/packaging/config/serve.toml" "$R/etc/santa/"
if [ -n "$test_version" ]; then
  for c in manage serve; do echo "# TEST-ONLY package $test_version template" >> "$R/etc/santa/$c.toml"; done
fi
docs="README.md CHANGELOG.md SECURITY.md docs/OPERATIONS.md docs/COMPATIBILITY.md docs/RELEASE-SIGNING.md"
for d in $docs; do cp "$src/$d" "$R/usr/share/doc/santa/"; done
cp "$src/LICENSE" "$R/usr/share/doc/santa/LICENSE"
cp "$src/packaging/clients/santa.sources" "$src/packaging/clients/santa.repo" "$R/usr/share/doc/santa/examples/"
find "$R" -type d -exec chmod 0755 {} +
find "$R" -type f ! -path "$R/usr/bin/santa" -exec chmod 0644 {} +
cmp -s "$bin" "$R/usr/bin/santa" || { echo "staged binary differs" >&2; exit 1; }
# Maintainer scripts: the common library inlined into each script/scriptlet.
python3 -I - "$src/packaging/native" "$W" "$version" "$debarch" "$arch" "$R" "$docs" <<'PY'
import os, sys
nd, w, version, debarch, arch, root, docs = sys.argv[1:]
common = open(f"{nd}/common.sh").read()
def script(body):
    return "#!/bin/sh\nset -e\n" + common + "\n# --- package-specific part ---\n" + body + "\nexit 0\n"
deb = f"{w}/stage/DEBIAN"; os.makedirs(deb)
for n in ("preinst", "postinst", "prerm", "postrm"):
    p = f"{deb}/{n}"; open(p, "w").write(script(open(f"{nd}/deb/{n}").read())); os.chmod(p, 0o755)
size = 0
for dp, dns, fns in os.walk(root):
    size += len(dns)
    for f in fns:
        size += (os.lstat(os.path.join(dp, f)).st_size + 1023) // 1024
ctl = open(f"{nd}/deb/control.in").read().replace("@VERSION@", version).replace("@DEB_ARCH@", debarch).replace("@INSTALLED_SIZE@", str(size))
open(f"{deb}/control", "w").write(ctl)
open(f"{deb}/conffiles", "w").write("/etc/santa/manage.toml\n/etc/santa/serve.toml\n")
cr = open(f"{nd}/deb/copyright").read().replace("@VERSION@", version).replace("@ARCH@", arch)
open(f"{root}/usr/share/doc/santa/copyright", "w").write(cr)
import hashlib
lines = []
for dp, dns, fns in os.walk(root):
    dns.sort()
    for f in sorted(fns):
        p = os.path.join(dp, f); rel = os.path.relpath(p, root)
        if rel.startswith("etc/"):
            continue  # conffiles are not listed in md5sums
        lines.append(f"{hashlib.md5(open(p, 'rb').read()).hexdigest()}  {rel}\n")
open(f"{deb}/md5sums", "w").write("".join(sorted(lines, key=lambda l: l[34:])))
os.chmod(f"{deb}/md5sums", 0o644); os.chmod(f"{deb}/control", 0o644); os.chmod(f"{deb}/conffiles", 0o644)
def rpm(body):  # RPM expands %; the shell code must keep literal percent signs.
    # RPM scriptlets do not stop on errors by themselves: set -e, as in the
    # DEB maintainer scripts, so a failing step (e.g. useradd in %pre)
    # aborts the transaction instead of installing a half-provisioned package.
    return ("set -e\n" + common + "\n# --- package-specific part ---\n" + body).replace("%", "%%")
spec = open(f"{nd}/rpm/santa.spec.in").read().replace("@VERSION@", version)
spec = spec.replace("@PRE@", rpm('santa_preflight\nsanta_create_accounts'))
spec = spec.replace("@POST@", rpm('santa_create_dirs\nsanta_daemon_reload\nsanta_tmpfiles\nsanta_adoption_hints\nif [ "$1" -gt 1 ]; then santa_upgrade_notice; else santa_install_notice; fi'))
spec = spec.replace("@PREUN@", rpm('if [ "$1" -eq 0 ]; then santa_stop_disable; fi'))
spec = spec.replace("@POSTUN@", rpm('santa_daemon_reload\nif [ "$1" -eq 0 ]; then santa_removal_notice; fi'))
doclines = [f"%attr(0644,root,root) /usr/share/doc/santa/{os.path.basename(d)}" for d in docs.split()]
doclines += ["%attr(0644,root,root) /usr/share/doc/santa/copyright",
             "%attr(0644,root,root) /usr/share/doc/santa/examples/santa.sources",
             "%attr(0644,root,root) /usr/share/doc/santa/examples/santa.repo"]
spec = spec.replace("@DOCS@", "\n".join(doclines))
open(f"{w}/stage/santa.spec", "w").write(spec)
PY
chmod 0644 "$R/usr/share/doc/santa/copyright"
find "$W/stage" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
deb=santa_${version}_${debarch}.deb; rpm=santa-${version}-1.${arch}.rpm
docker run --rm --network bridge -v "$W/stage:/in:ro" -v "$out:/out" \
  -e SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" -e TZ=UTC -e LC_ALL=C.UTF-8 \
  "$image" sh -euc '
umask 022
cat > /etc/apt/sources.list.d/debian.sources <<S
Types: deb
URIs: http://snapshot.debian.org/archive/debian/'"$snapshot"'
Suites: trixie
Components: main
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg
S
rm -f /etc/apt/sources.list
apt-get -o Acquire::Retries=5 -qq update >/dev/null
apt-get -o Acquire::Retries=5 -qq install -y --no-install-recommends rpm='"$rpmv"' >/dev/null
[ "$(dpkg-query -W -f="\${Version}" dpkg)" = '"$dpkgv"' ] || { echo "dpkg version differs from toolchain.lock" >&2; exit 1; }
[ "$(dpkg-query -W -f="\${Version}" rpm)" = '"$rpmv"' ] || { echo "rpm version differs from toolchain.lock" >&2; exit 1; }
mkdir -p /work/deb
cp -a /in/root/. /work/deb/; cp -a /in/DEBIAN /work/deb/DEBIAN
find /work/deb -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
dpkg-deb --root-owner-group --threads-max=1 -Zxz -z6 --build /work/deb /out/'"$deb"' >/dev/null
rpmbuild -bb --quiet --target '"$arch"' \
  --define "_topdir /work/rpm" --define "_sourcedir /in" \
  --define "_buildhost reproducible" --define "_vendor unknown" \
  --define "use_source_date_epoch_as_buildtime 1" \
  --define "build_mtime_policy clamp_to_source_date_epoch" \
  --define "source_date_epoch_from_changelog 0" \
  --define "_binary_payload w19.zstdio" --define "_binary_filedigest_algorithm 8" \
  --define "_build_id_links none" --define "debug_package %{nil}" \
  --define "__os_install_post %{nil}" \
  /in/santa.spec >/dev/null
cp /work/rpm/RPMS/'"$arch"'/'"$rpm"' /out/
chown '"$(id -u):$(id -g)"' /out/'"$deb"' /out/'"$rpm"'
'
python3 -I - "$out" "$arch" "$debarch" "$deb" "$rpm" "$bsha" "$version" "$image" "$snapshot" "$dpkgv" "$rpmv" "$SOURCE_DATE_EPOCH" "$test_version" <<'PY2'
import hashlib, json, sys
out, arch, debarch, deb, rpm, bsha, version, image, snapshot, dpkgv, rpmv, epoch, test = sys.argv[1:]
d = lambda f: hashlib.sha256(open(f"{out}/{f}", "rb").read()).hexdigest()
info = {
    "schema": "santa-packaging-info/1", "arch": arch, "version": version, "test_only": bool(test),
    "toolchain": {"image": image, "debian_snapshot": snapshot, "dpkg": dpkgv, "rpm": rpmv,
                  "lock": "packaging/native/toolchain.lock"},
    "source_date_epoch": int(epoch),
    "options": {
        "deb": "dpkg-deb --root-owner-group --threads-max=1 -Zxz -z6 --build",
        "rpm": "rpmbuild -bb --target <arch> _buildhost=reproducible _vendor=unknown use_source_date_epoch_as_buildtime=1 "
               "build_mtime_policy=clamp_to_source_date_epoch _binary_payload=w19.zstdio _binary_filedigest_algorithm=8 "
               "_build_id_links=none debug_package=%{nil} __os_install_post=%{nil}",
        "normalization": "files 0644, directories 0755, /usr/bin/santa 0755, owner root:root, mtimes = SOURCE_DATE_EPOCH, umask 022",
    },
    "packages": [
        {"name": deb, "format": "deb", "architecture": debarch, "sha256": d(deb), "embedded_binary": "/usr/bin/santa", "embedded_binary_sha256": bsha},
        {"name": rpm, "format": "rpm", "architecture": arch, "sha256": d(rpm), "embedded_binary": "/usr/bin/santa", "embedded_binary_sha256": bsha},
    ],
}
json.dump(info, open(f"{out}/packaging-info-{arch}.json", "w"), indent=1, sort_keys=True)
PY2
for f in "$deb" "$rpm"; do echo "$(sha256sum "$out/$f" | cut -c1-64)  $out/$f"; done
echo "binary: $bsha"
