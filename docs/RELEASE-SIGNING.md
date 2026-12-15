# Santa release signing and verification

Owner decision O-03 (2026-12-15): Santa release artifacts are authenticated
by an **owner-held OpenPGP Ed25519 release key** that is created and kept
offline by the owner. The key never exists on a build host, in CI, in the
repository or in a release artifact.

## Three separate kinds of keys

| Key | Purpose | Where it lives |
|---|---|---|
| **Release key** (this document) | signs `SHA256SUMS` of a Santa release (binaries, SBOMs, provenance, build-info) | owner's offline system only |
| Repository metadata signing keys | sign APT `InRelease`/`Release.gpg`, `repomd.xml.asc`, generic manifests, export inventories of a *deployment* | the operator's `keys_dir` on the management host (`docs/OPERATIONS.md` §3) |
| Package-signing keys | sign RPM packages (upstream authorities) | the package authors; Santa only holds their public certificates in `trusted_keys_dir` |

The release key is not used for repository metadata or packages, and
neither of those keys may be used to sign releases.

## Release procedure (owner)

1. A clean, explicitly identified release commit is built without signing:
   ```sh
   SANTA_RELEASE_SIGNING=external scripts/release-candidate.sh dist
   ```
   Two independent fresh-clone builds per architecture must be
   byte-identical; `provenance.json` binds commit, tree, `git archive` and
   `Cargo.lock` digests to the artifact digests and records
   `signing.mode = "external"`. No signature is produced.
2. The owner transfers `dist/` (no secrets in it) to the offline signing
   system, verifies it, and signs:
   ```sh
   scripts/sign-release.sh dist <RELEASE-KEY-FINGERPRINT>
   ```
   The script checks every digest, refuses a directory that contains an RC
   test key or an existing signature, requires an Ed25519 key, writes the
   detached ASCII-armored `SHA256SUMS.asc` (SHA-512) and exports the public
   key to `SANTA-RELEASE-KEY.asc` (public material only).
3. The signed directory is verified against the repository and the
   published fingerprint before publication:
   ```sh
   scripts/verify-provenance.sh dist . <release-commit> dist/SANTA-RELEASE-KEY.asc
   tests/provenance-negative.sh dist . <release-commit> dist/SANTA-RELEASE-KEY.asc
   ```

## Trust anchor

Users must not trust a key only because it is shipped next to the release.
The owner publishes the **full fingerprint** of the release key through
independent channels before or with the release (the release notes, this
repository's `README.md`, and the owner's account on the hosting
platform). Users compare the fingerprint of `SANTA-RELEASE-KEY.asc`
against at least one of those channels.

Release key fingerprint: **pending — to be published by the owner (O-03).**

## Verifying a release (users)

```sh
# 1. fingerprint of the shipped public key, compare with the published one
gpg --show-keys --with-fingerprint SANTA-RELEASE-KEY.asc
# 2. signature over the checksum list (gpgv or Sequoia sqv)
gpgv --keyring ./SANTA-RELEASE-KEY.asc SHA256SUMS.asc SHA256SUMS
#    or: sqv --keyring SANTA-RELEASE-KEY.asc SHA256SUMS.asc SHA256SUMS
# 3. digests of the downloaded files
sha256sum -c --ignore-missing SHA256SUMS
# 4. optional: source identity and reproducibility
santa-0.1.0-x86_64-linux-musl --version      # prints the source commit and tree
scripts/verify-provenance.sh <dir> <santa-git-checkout> <commit> SANTA-RELEASE-KEY.asc
```

Anyone can rebuild the release from the tagged commit with
`scripts/release-candidate.sh` and compare the binary digests with
`SHA256SUMS`.

## Rules

* Never commit, upload or log private key material; never pass a
  passphrase on a command line in CI.
* Never sign a release with the RC test key or any undocumented temporary
  key, and never describe a test signature as production authenticity.
* If the release key is lost or compromised, publish a revocation through
  the same independent channels and re-sign with a new key; never reuse a
  compromised key.
