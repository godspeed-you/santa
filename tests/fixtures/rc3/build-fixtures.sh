#!/bin/sh
# Generates the rc.3 signer-lifecycle fixtures (review N-01) with GnuPG and
# rpmsign, independently of Santa. Run inside a disposable container:
#
#   docker run --rm -v "$PWD/tests/fixtures:/f" ubuntu:24.04 sh /f/rc3/build-fixtures.sh
#
# Certificate L: Ed25519 certify-only primary with two Ed25519 signing
#   subkeys SA and SB (the usual distribution-key layout).
# Certificate P: Ed25519 primary key with signing capability, no subkeys.
# RPMs are copies of existing fixture packages with their signatures
# removed and re-signed (header signature) by exactly one key each:
#   l-sa-common-1.0.rpm   santa-common-1.0-1  signed by SA
#   l-sa-epoch-0.9.rpm    santa-epoch-0.9-1   signed by SA
#   l-sb-common-2.0.rpm   santa-common-2.0-1  signed by SB
#   p-epoch-2.0.rpm       santa-epoch-2.0-1   signed by P's primary key
# Certificate states (public material only; all secret keys are discarded):
#   l-base.asc, l-sa-revoked.asc (only SA revoked), l-primary-revoked.asc,
#   p-base.asc, p-revoked.asc.
set -eu
apt-get -qq update >/dev/null && apt-get -qq install -y gnupg rpm >/dev/null 2>&1
out=/f/rc3; src=/f/rpm
export GNUPGHOME=$(mktemp -d); chmod 700 $GNUPGHOME
q="--batch --pinentry-mode loopback --passphrase="
gpg $q --quick-gen-key "Santa rc3 fixture L (certify only)" ed25519 cert never 2>/dev/null
L=$(gpg --list-keys --with-colons "fixture L" | awk -F: '/^fpr/{print $10; exit}')
gpg $q --quick-add-key $L ed25519 sign never 2>/dev/null
gpg $q --quick-add-key $L ed25519 sign never 2>/dev/null
SA=$(gpg --list-keys --with-colons $L | awk -F: '/^fpr/{n++; if(n==2) print $10}')
SB=$(gpg --list-keys --with-colons $L | awk -F: '/^fpr/{n++; if(n==3) print $10}')
gpg $q --quick-gen-key "Santa rc3 fixture P (signing primary)" ed25519 cert,sign never 2>/dev/null
P=$(gpg --list-keys --with-colons "fixture P" | awk -F: '/^fpr/{print $10; exit}')
sign() { # <src.rpm> <dst.rpm> <key>
  cp "$src/$1" "$out/$2"; rpmsign --delsign "$out/$2" >/dev/null
  rpmsign --define "__gpg /usr/bin/gpg" --define "_gpg_name $3!" --define "_gpg_path $GNUPGHOME" --addsign "$out/$2" >/dev/null
}
sign santa-common-1.0-1.noarch.rpm l-sa-common-1.0.rpm $SA
sign santa-epoch-0.9-1.noarch.rpm l-sa-epoch-0.9.rpm $SA
sign santa-common-2.0-1.noarch.rpm l-sb-common-2.0.rpm $SB
sign santa-epoch-2.0-1.noarch.rpm p-epoch-2.0.rpm $P
gpg --armor --export $L > $out/l-base.asc
gpg --armor --export $P > $out/p-base.asc
# Revoke only subkey SA (reason 1 = key compromised).
printf 'y\n1\n\ny\n' > /tmp/ans
gpg $q --command-file /tmp/ans --edit-key $L "key $SA" revkey save 2>/dev/null
gpg --armor --export $L > $out/l-sa-revoked.asc
# Revoke the primary keys with the revocation certificates GnuPG generated
# at key creation (openpgp-revocs.d; the leading ':' guards are removed).
for k in $L $P; do
  sed 's/^://' $GNUPGHOME/openpgp-revocs.d/$k.rev > /tmp/rev-$k.asc
  gpg $q --import /tmp/rev-$k.asc 2>/dev/null
done
gpg --armor --export $L > $out/l-primary-revoked.asc
gpg --armor --export $P > $out/p-revoked.asc
printf '%s\n' "L=$L" "SA=$SA" "SB=$SB" "P=$P" > $out/FINGERPRINTS
{ gpg --version | head -1; rpm --version; } > $out/TOOLS
for f in $out/*.rpm; do rpm -Kv --nosignature "$f" >/dev/null; done
rm -rf "$GNUPGHOME"
( cd $out && sha256sum *.rpm *.asc FINGERPRINTS > SHA256SUMS )
