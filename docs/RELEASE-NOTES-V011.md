# Santa 0.1.1 — release notes

Santa 0.1.1 is a maintenance and distribution release of the minimal
universal package repository manager (SANTA-SPEC-01 Chapter 18). It fixes
the five maintenance items recorded for v0.1.0, ships native DEB and RPM
packages of Santa itself, and replaces the persistent OpenPGP release key
with Sigstore keyless release authentication. The architecture, security
boundaries, resource budgets, catalog schema, configuration grammar, REST
API and CLI are unchanged apart from the listed corrections; v0.1.0 data,
configuration and trust material work unchanged.

## Security correction (F-1) — users of v0.1.0 should upgrade

v0.1.1 corrects a path-containment defect of `santa serve` that is present
in v0.1.0. **Users of v0.1.0 are advised to upgrade to v0.1.1.**

* **What:** when `openat2` is unavailable, `santa serve` resolves request
  paths in its fallback mode. In v0.1.0 that fallback checked a
  canonicalized path and then opened it again by name. A concurrent rename
  that swaps a directory of the published tree with a symbolic link to a
  directory outside it could make `santa serve` return a file from outside
  the published tree to an anonymous client.
* **Who is affected:** v0.1.0 deployments running in the fallback mode
  (the log line `"containment":"canonical-fallback"`). This includes
  deployments that use the documented v0.1.0 systemd unit: its
  `RestrictSUIDSGID=yes` setting makes `openat2` unavailable to the service.
  Kernels older than 5.6, seccomp filters without `openat2` and qemu-user
  also select the fallback. The `openat2` mode is not affected.
* **Prerequisite:** an identity other than the serving one with write
  access to the published tree (normally the management identity, or root)
  must perform the renames. Anonymous clients cannot trigger it on their
  own.
* **Exposure:** files readable by the serving identity outside the
  published tree, for example its TLS private key. Repository metadata and
  packages stay protected by their OpenPGP signatures.
* **Correction:** the fallback now resolves every path component relative
  to a directory descriptor it already holds, never follows a link with an
  absolute target and never climbs above the published root with `..`.
  A concurrent swap of a directory with a symbolic link can no longer
  redirect a lookup out of the published tree. Since 0.1.1-rc.2 the
  fallback also completes every lookup with a check that the opened file
  is below the published root at that moment (the kernel-computed
  location in `/proc/self/fd`, as in the `openat2` mode), so a directory
  moved out of the tree during a lookup cannot be used either.
* **Default mode under the packaged unit:** `santa-serve.service` of 0.1.1
  no longer sets `RestrictSUIDSGID=yes`, so on kernels ≥ 5.6 the service
  uses `openat2` (log `"containment":"openat2-resolve-beneath"`); the
  fallback remains for systems without `openat2`.
* **Until you can upgrade:** a v0.1.0 deployment using the documented unit
  can restore the `openat2` mode with a drop-in
  (`systemctl edit santa-serve`, add `[Service]` and
  `RestrictSUIDSGID=no`, then restart the service); the serving
  filesystem stays read-only apart from its private `/tmp` and
  `NoNewPrivileges=yes` remains.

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

## Packages, lifecycle and service isolation

* The packages create separate unprivileged identities (`santa-manage`
  with the management socket group `santa-admin`, `santa-serve` without
  any supplementary group) and validate existing accounts and groups
  before changing anything; directories are created only if missing and
  never modified when present.
* Nothing is enabled, started, generated or published on installation;
  upgrades keep modified configuration and never restart services (note
  `needrestart` on Ubuntu 24.04, `docs/OPERATIONS.md` §2a); removal and
  purge keep repository data, keys, trust material and accounts.
* Verified on Debian 12/13, Ubuntu 22.04/24.04, AlmaLinux 9/10, Fedora 43
  and openSUSE Leap 16.0 on x86_64 and **native arm64**, and under booted
  systemd (Ubuntu 24.04 x86_64 and arm64, AlmaLinux 9.9): separate
  identities, no capabilities, `NoNewPrivileges`, seccomp, read-only
  serving filesystem, private data hidden from the serving namespace,
  socket access only for `santa-admin`, serving with management stopped,
  and `openat2` containment under the packaged unit.
* The release assets are reproducible byte for byte (two clean builds, an
  independent CI runner and an independent rebuild by the reviewer).

## Fixes

* `santa artifact show sha256:<hex>` works (RP-01).
* `Last-Modified` is never later than `Date`; mutable metadata is
  revalidated by entity tag only, never by a date alone (RP-03).
* Exhausted `openat2` lookup retries answer `503` instead of `404` (MB-2).
* Security: fallback path containment of `santa serve` corrected (F-1,
  see "Security correction" above).
* HTTP date parsing hardened against non-ASCII input (F-2).
* Test and CI correctness: the recovery-trust test asserts every outcome
  (MB-1), the release secret scan covers exactly the tested commit's
  history (MB-3), the static-linkage CI check can fail again.

## Compatibility

Tested systems: `docs/COMPATIBILITY.md`. Native arm64 evidence (no
emulation). RHEL and SLES are not claimed.

## Known limitations

* Without both `openat2` and a usable procfs (an unsupported environment:
  procfs is required) the fallback containment uses a weaker completion
  check (log `"completion_check":"descriptor-chain"`); it grants no access
  beyond what the identity that writes the published tree can already
  publish (`docs/evidence/v011/release/containment-clarification.md`).
* The account checks enumerate `getent`; accounts of directory services
  without enumeration are not seen (`docs/OPERATIONS.md` §2.0).

* The trust in a release rests on the project's GitHub account and
  workflow administration, protected release tags and Sigstore; keyless
  signing is not post-quantum.
* Standard RPM-MD clients do not enforce metadata freshness (unchanged).
* Inherent finite serving capacity under many slow clients (unchanged,
  `docs/OPERATIONS.md` §11).
* Restoring a catalog backup with backup-age certificates can re-authorize
  later-revoked keys; follow the recovery procedure (unchanged, §10a).
