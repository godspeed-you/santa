# Santa 0.1.1 — release notes

Santa 0.1.1 is a maintenance and distribution release of the minimal
universal package repository manager (SANTA-SPEC-01 Chapter 18). It fixes
the five maintenance items recorded for v0.1.0, ships native DEB and RPM
packages of Santa itself, and replaces the persistent OpenPGP release key
with Sigstore keyless release authentication. The architecture, security
boundaries, resource budgets, catalog schema, configuration grammar, REST
API and CLI are unchanged apart from the listed corrections; v0.1.0 data,
configuration and trust material work unchanged.

## Verify before you install

Release assets are authenticated by `SHA256SUMS.sigstore.json`, a Sigstore
bundle over `SHA256SUMS`, signed by exactly this workflow identity:

```
certificate identity  https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1
OIDC issuer           https://token.actions.githubusercontent.com
```

```sh
cosign verify-blob --bundle SHA256SUMS.sigstore.json \
  --certificate-identity 'https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1' \
  --certificate-oidc-issuer 'https://token.actions.githubusercontent.com' \
  SHA256SUMS
sha256sum --check --strict SHA256SUMS
```

Complete verification (asset inventory, provenance, package payloads, tag
resolution, offline use): `docs/RELEASE-SIGNING.md`. There is no release
key for 0.1.1; the v0.1.0 OpenPGP key
(`7C1903E97925328AB47F5E1CA2CF5A981D6725B6`) authenticates v0.1.0 only.

## Assets

| File | Description |
|---|---|
| `santa-0.1.1-x86_64-linux-musl`, `santa-0.1.1-aarch64-linux-musl` | standalone static executables |
| `santa_0.1.1_amd64.deb`, `santa_0.1.1_arm64.deb` | Debian/Ubuntu packages |
| `santa-0.1.1-1.x86_64.rpm`, `santa-0.1.1-1.aarch64.rpm` | Enterprise Linux / Fedora / openSUSE packages |
| `*.spdx.json` | SPDX SBOMs for every binary and package |
| `build-info-*.json`, `provenance.json` | build records and provenance |
| `SHA256SUMS`, `SHA256SUMS.sigstore.json` | checksum manifest and its Sigstore bundle |

The packages are **natively unsigned** and authenticated by the signed
manifest only. Install them as verified local files; never disable
signature checks. They are not publishable through a Santa RPM repository
without an operator-applied native signature.

## Installation

```sh
sudo apt-get install ./santa_0.1.1_amd64.deb
sudo dnf install ./santa-0.1.1-1.x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./santa-0.1.1-1.x86_64.rpm   # openSUSE Leap 16
```

Installation creates the `santa-manage` and `santa-serve` accounts and the
state directories; it does not enable or start a service, open a
listener, create keys or repositories. Upgrades keep modified
configuration and never restart running services. Bootstrap, upgrade,
adoption of a v0.1.0 standalone installation and removal:
`docs/OPERATIONS.md` §2.0–§2c.

## Fixes

* `santa artifact show sha256:<hex>` works (RP-01).
* `Last-Modified` is never later than `Date`; mutable metadata is
  revalidated by entity tag only, never by a date alone (RP-03).
* Exhausted `openat2` lookup retries answer `503` instead of `404` (MB-2).
* Fallback containment (kernels without `openat2`, seccomp filters,
  qemu-user) is now race-free; in v0.1.0 a concurrent directory/symlink
  swap in the published tree could make `santa serve` return a file
  outside it (F-1; needs write access to the published tree).
* HTTP date parsing hardened against non-ASCII input (F-2).
* Test and CI correctness: the recovery-trust test asserts every outcome
  (MB-1), the release secret scan covers exactly the tested commit's
  history (MB-3), the static-linkage CI check can fail again.

## Compatibility

Tested systems: `docs/COMPATIBILITY.md`. Native arm64 evidence (no
emulation). RHEL and SLES are not claimed.

## Known limitations

* The trust in a release rests on the project's GitHub account and
  workflow administration, protected release tags and Sigstore; keyless
  signing is not post-quantum.
* Standard RPM-MD clients do not enforce metadata freshness (unchanged).
* Inherent finite serving capacity under many slow clients (unchanged,
  `docs/OPERATIONS.md` §11).
* Restoring a catalog backup with backup-age certificates can re-authorize
  later-revoked keys; follow the recovery procedure (unchanged, §10a).
