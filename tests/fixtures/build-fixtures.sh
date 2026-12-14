#!/bin/sh
# Builds Santa's package fixtures with independent reference tools inside
# disposable containers. Signing keys are ephemeral: only public keys are
# kept. Requires docker. Not used at Santa runtime.
#
#   tests/fixtures/build-fixtures.sh            # rebuild everything
set -eu
here=$(cd "$(dirname "$0")" && pwd)
DEB_IMAGE=${DEB_IMAGE:-debian:12}
RPM_IMAGE=${RPM_IMAGE:-almalinux:9}
RPM6_IMAGE=${RPM6_IMAGE:-fedora:43}
mkdir -p "$here/deb" "$here/rpm" "$here/keys"

docker run --rm -v "$here:/out" "$DEB_IMAGE" sh -euc '
apt-get -qq update >/dev/null && apt-get -qq install -y zstd xz-utils >/dev/null
dpkg-deb --version | head -1 > /out/deb/TOOLS
mk() { # name version arch compression [extra control lines] [postinst]
  n=$1 v=$2 a=$3 z=$4 extra=$5 post=${6:-}
  d=$(mktemp -d); mkdir -p "$d/DEBIAN" "$d/usr/share/$n"
  printf "%s %s %s\n" "$n" "$v" "$a" > "$d/usr/share/$n/version"
  if [ "$n" = santa-hello ]; then mkdir -p "$d/usr/bin"
    printf "#!/bin/sh\necho \"santa-hello %s\"\n" "$v" > "$d/usr/bin/santa-hello"; chmod 755 "$d/usr/bin/santa-hello"; fi
  { echo "Package: $n"; echo "Version: $v"; echo "Architecture: $a"
    echo "Maintainer: Santa Fixtures <fixtures@example.invalid>"
    echo "Installed-Size: 8"; echo "Section: misc"; echo "Priority: optional"
    [ -n "$extra" ] && printf "%b\n" "$extra"
    echo "Description: Santa test fixture $n"
    echo " Synthetic package used by Santa acceptance tests."
    echo " ."
    echo " Not for production use."; } > "$d/DEBIAN/control"
  if [ -n "$post" ]; then printf "#!/bin/sh\nset -e\n%s\n" "$post" > "$d/DEBIAN/postinst"; chmod 755 "$d/DEBIAN/postinst"; fi
  vv=${v#*:}
  dpkg-deb --root-owner-group -Z"$z" --build "$d" "/out/deb/${n}_${vv}_${a}.deb" >/dev/null
  rm -rf "$d"
}
mk santa-common 1.0-1 all xz "Multi-Arch: foreign\nProvides: santa-common-data (= 1.0)"
mk santa-common 2.0-1 all xz "Multi-Arch: foreign\nProvides: santa-common-data (= 2.0)"
for a in amd64 arm64; do
  mk santa-hello 1.0-1 $a xz "Depends: santa-common (>= 1.0)\nRecommends: santa-extra\nSuggests: santa-docs\nConflicts: santa-legacy\nBreaks: santa-old (<< 0.5)\nReplaces: santa-old (<< 0.5)\nProvides: santa-greeter" "touch /var/tmp/santa-postinst-ran"
  mk santa-hello 1.1-1 $a xz "Depends: santa-common (>= 1.0),\n santa-common (<< 3.0)\nConflicts: santa-legacy\nProvides: santa-greeter" "touch /var/tmp/santa-postinst-ran"
done
mk santa-gz 1.0-1 amd64 gzip ""
mk santa-zst 1.0-1 amd64 zstd ""
mk santa-plain 1.0-1 amd64 none ""
mk santa-epoch 2.0-1 all xz ""
mk santa-epoch 1:0.9-1 all xz ""
mk santa-predep 1.0-1 all xz "Pre-Depends: santa-common (>= 1.0)"
chown -R '"$(id -u):$(id -g)"' /out/deb
'

# RPM fixtures: rpm 4.16 (EL9) signing format.
docker run --rm -v "$here:/out" "$RPM_IMAGE" sh -euc '
dnf -q -y install rpm-build rpm-sign gnupg2 >/dev/null
rpm --version > /out/rpm/TOOLS; gpg --version | head -1 >> /out/rpm/TOOLS
export GNUPGHOME=$(mktemp -d); chmod 700 $GNUPGHOME
gen() { gpg --batch --pinentry-mode loopback --passphrase "" --quick-gen-key "$1" "$2" sign never >/dev/null 2>&1
  gpg --batch --list-keys --with-colons "$1" | awk -F: "/^fpr/{print \$10; exit}"; }
A=$(gen "Santa Fixture Trusted Ed25519 <trusted-ed25519@example.invalid>" ed25519)
C=$(gen "Santa Fixture Trusted RSA <trusted-rsa@example.invalid>" rsa3072)
B=$(gen "Santa Fixture Untrusted <untrusted@example.invalid>" ed25519)
gpg --armor --export $A > /out/keys/rpm-trusted-ed25519.asc
gpg --armor --export $C > /out/keys/rpm-trusted-rsa.asc
gpg --armor --export $B > /out/keys/rpm-untrusted.asc
printf "trusted-ed25519 %s\ntrusted-rsa %s\nuntrusted %s\n" $A $C $B > /out/keys/FINGERPRINTS
top=$(mktemp -d)
spec() { # name epoch version release buildarch requires extra-preamble
cat > $top/$1.spec <<SPEC
%global debug_package %{nil}
%global _build_id_links none
Name: $1
${2:+Epoch: $2}
Version: $3
Release: $4
Summary: Santa test fixture $1
License: Apache-2.0
URL: https://example.invalid/santa-fixtures
${5:+BuildArch: $5}
$6
%description
Synthetic package used by Santa acceptance tests. Not for production use.
%install
mkdir -p %{buildroot}/usr/share/$1 %{buildroot}/usr/bin
echo "$1 $3-$4" > %{buildroot}/usr/share/$1/version
printf "#!/bin/sh\necho %s\n" "$1 $3" > %{buildroot}/usr/bin/$1
chmod 755 %{buildroot}/usr/bin/$1
%post
touch /var/tmp/santa-scriptlet-ran
%files
%dir /usr/share/$1
/usr/share/$1/version
/usr/bin/$1
%changelog
* Mon Dec 14 2026 Santa Fixtures <fixtures@example.invalid> - $3-$4
- Synthetic changelog entry with <xml> & "quotes".
SPEC
}
build() { rpmbuild -bb --quiet --define "_topdir $top" ${3:+--target $3} $top/$1.spec >/dev/null 2>&1; }
spec santa-common "" 1.0 1 noarch "Provides: santa-common-data = 1.0"; build santa-common
spec santa-common "" 2.0 1 noarch "Provides: santa-common-data = 2.0"; build santa-common
for arch in x86_64 aarch64; do
  spec santa-hello "" 1.0 1 "" "Requires: santa-common >= 1.0
Requires: /usr/share/santa-common/version
Recommends: santa-extra
Conflicts: santa-legacy
Obsoletes: santa-old < 0.5
Provides: santa-greeter"; build santa-hello "" $arch
  spec santa-hello "" 1.1 1 "" "Requires: (santa-common >= 1.0 with santa-common < 3.0)
Requires: /usr/share/santa-common/version
Provides: santa-greeter"; build santa-hello "" $arch
done
spec santa-epoch "" 2.0 1 noarch ""; build santa-epoch
spec santa-epoch 1 0.9 1 noarch ""; build santa-epoch
spec santa-untrusted "" 1.0 1 noarch ""; build santa-untrusted
spec santa-unsigned "" 1.0 1 noarch ""; build santa-unsigned
spec santa-rsa "" 1.0 1 noarch ""; build santa-rsa
find $top/RPMS -name "*.rpm" -exec cp {} /out/rpm/ \;
cd /out/rpm
sign() { rpmsign --define "_gpg_name $1" --define "_gpg_sign_cmd_extra_args --pinentry-mode loopback --passphrase \"\"" --addsign $2 >/dev/null; }
for f in santa-common-* santa-hello-* santa-epoch-*; do sign $A $f; done
sign $B santa-untrusted-1.0-1.noarch.rpm
sign $C santa-rsa-1.0-1.noarch.rpm
chown -R '"$(id -u):$(id -g)"' /out/rpm /out/keys
'

# rpm 6 signing format (Fedora), signed by the same ephemeral style of key.
docker run --rm -v "$here:/out" "$RPM6_IMAGE" sh -euc '
dnf -q -y install rpm-build rpm-sign gnupg2 >/dev/null
rpm --version > /out/rpm/TOOLS.rpm6
export GNUPGHOME=$(mktemp -d); chmod 700 $GNUPGHOME
gpg --batch --pinentry-mode loopback --passphrase "" --quick-gen-key "Santa Fixture Trusted rpm6 <trusted-rpm6@example.invalid>" ed25519 sign never >/dev/null 2>&1
F=$(gpg --batch --list-keys --with-colons | awk -F: "/^fpr/{print \$10; exit}")
gpg --armor --export $F > /out/keys/rpm-trusted-rpm6.asc
echo "trusted-rpm6 $F" >> /out/keys/FINGERPRINTS
top=$(mktemp -d); mkdir -p $top/SPECS
cat > $top/santa-rpm6.spec <<SPEC
Name: santa-rpm6
Version: 1.0
Release: 1
Summary: Santa test fixture signed with rpm 6
License: Apache-2.0
BuildArch: noarch
%description
Synthetic package used by Santa acceptance tests.
%install
mkdir -p %{buildroot}/usr/share/santa-rpm6
echo rpm6 > %{buildroot}/usr/share/santa-rpm6/version
%files
/usr/share/santa-rpm6/version
SPEC
rpmbuild -bb --quiet --define "_topdir $top" $top/santa-rpm6.spec >/dev/null 2>&1
cp $top/RPMS/noarch/*.rpm /out/rpm/
rpmsign --define "_gpg_name $F" --define "_gpg_sign_cmd_extra_args --pinentry-mode loopback --passphrase \"\"" --addsign /out/rpm/santa-rpm6-1.0-1.noarch.rpm >/dev/null
chown -R '"$(id -u):$(id -g)"' /out/rpm /out/keys
'
cd "$here" && find deb rpm -type f \( -name '*.deb' -o -name '*.rpm' \) | sort | xargs sha256sum > SHA256SUMS
echo "fixtures built"
