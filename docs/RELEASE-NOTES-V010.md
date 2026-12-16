# Santa v0.1.0 — release notes

Santa is a single static executable that imports already-built packages,
verifies and stores them by SHA-256, generates native repository metadata,
publishes signed static repository generations and serves them to standard
package managers. It has no external runtime dependencies.

Status: **released** (first release). Release commit
`b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`, tag
`v0.1.0`.

## What is included

* **APT** binary repositories (`.deb`): signed `InRelease`,
  `Release`/`Release.gpg`, `Acquire-By-Hash`, `Valid-Until`.
* **RPM-MD** repositories (`.rpm`) for DNF, dnf5 and Zypper: packages must be
  natively signed by an explicitly trusted key; `repomd.xml` is signed.
* **Generic** immutable artifacts with an exact-byte signed JSON manifest and
  `santa verify`.
* Revisioned drafts, immutable snapshots, promotion, atomic publication,
  refresh, rollback, retention, garbage collection, static exports with
  verified offline activation, backup and restore.
* `santa manage` (authenticated management: local Unix socket, optional
  mTLS with reader/publisher/administrator scopes) and `santa serve`
  (anonymous, read-only GET/HEAD distribution) as separate processes and
  identities.

## Platforms

Tested systems only (owner decision O-06); details and versions in
`docs/COMPATIBILITY.md`:

* Server: Linux x86_64 (Debian 12/13, AlmaLinux 9 — native), Linux aarch64
  (Debian 12 — **emulated** with qemu user mode).
* Clients: Debian 12/13, Ubuntu 22.04/24.04 (APT); AlmaLinux 9/10 (DNF,
  Enterprise Linux derivative); Fedora 43 (dnf5); openSUSE Leap 16.0
  (Zypper). x86_64 natively; arm64/aarch64 **emulated**.
* **arm64 exception:** the owner accepted emulated arm64/aarch64 evidence
  **for v0.1.0 only** (O-09). It is not a native-client result.
* **No RHEL or SLES claim:** AlmaLinux and openSUSE Leap results are not
  evidence for Red Hat Enterprise Linux or SUSE Linux Enterprise.

## Installation and verification

1. Download the binary for your architecture, `SHA256SUMS`,
   `SHA256SUMS.asc` and `SANTA-RELEASE-KEY.asc`.
2. Check the release key fingerprint
   **`7C19 03E9 7925 328A B47F  5E1C A2CF 5A98 1D67 25B6`** ("Santa release signing key (v0.1.x)") and verify the
   signature and digests (`docs/RELEASE-SIGNING.md`).

| Artifact | SHA-256 |
|---|---|
| `santa-0.1.0-x86_64-linux-musl` | `45091f5257cda3c85b76fb6af800fe8954bf79c9d97eefc2f07157faca0cb881` |
| `santa-0.1.0-aarch64-linux-musl` | `0ae544dd3cdd258b1ea898e6577fcc6d84b7afa40e29eebe16bfc4214ad7756b` |

3. Install and set up the two roles as described in `docs/OPERATIONS.md`
   §2 (directory ownership, users, systemd units in `packaging/`).

## Trust bootstrap

Repository signing keys are Santa-generated OpenPGP v4 Ed25519 keys (the
only supported signing profile). Clients receive the repository public key
out of band and compare its fingerprint before trusting it (`Signed-By`
for APT, `gpgkey` with `gpgcheck=1` and `repo_gpgcheck=1` for DNF/Zypper).
RPM package-signing certificates are placed explicitly in
`trusted_keys_dir` and listed per repository (`--trusted-key`); current
authorization is re-evaluated per signing key at every lifecycle boundary
(`docs/OPERATIONS.md` §3, §9a).

## Operational notes and known limitations

* **Backup and recovery:** backups contain the catalog and objects, not
  signing keys and not `trusted_keys_dir`. Restoring an old catalog together
  with old certificate files can re-authorize keys revoked after the backup.
  Follow the recovery procedure (`docs/OPERATIONS.md` §10a): keep
  publication disabled, install current trust material from an independent
  channel before the first start, reconcile and verify before publishing.
* **Connection limits and overload:** 128 connections per listener class,
  32 per client address (IPv6 per /64), a bounded wait queue of 64 for at
  most 10 s, then `503` with `Retry-After: 5`. Clients that keep reading,
  however slowly, are never cut; enough of them can hold every slot (an
  accepted finite-capacity limitation, O-11). The per-address limit is not
  a complete denial-of-service defense.
* **NAT and reverse proxies:** clients behind one address share the
  per-address limit; behind a reverse proxy set `max_connections_per_ip = 0`
  and enforce limits in the proxy (`docs/OPERATIONS.md` §11).
* **Package managers and HTTP 503:** retries are limited; a package manager
  can fail an operation when requests keep being refused. `Retry-After` does
  not guarantee recovery. Verification is never weakened by a 503.
* **`/proc` requirement:** `santa serve` in `openat2` mode needs procfs at
  `/proc` (`/proc/self/fd`) and refuses to start without it.
* **Metadata freshness:** APT metadata expires (default 7 days); schedule
  `santa publish <repo> <channel> --refresh`. RPM-MD has no expiry.
* **Revocation reach:** withdrawing trust stops future admission and
  publication; it cannot recall packages already downloaded, installed,
  mirrored or exported.
* **Known issue RP-01:** `santa artifact show sha256:<hex>` answers 404;
  pass the 64-hex digest without the prefix. Fix planned for v0.1.1 (O-13).
* **Known issue RP-03:** after more than one publication per second,
  `Last-Modified` of mutable metadata can be later than `Date` (RFC 9110
  deviation) until the clock catches up; no effect on verification. Fix
  planned for v0.1.1 (O-15).
* Not verified: systemd sandboxing under a booted systemd (validated
  offline only); native arm64 hardware; RHEL/SLES.
* Not supported: source packages, RPM delta/module/advisory metadata, APT
  `Contents` indexes, other or post-quantum signature profiles, Windows
  hosts (artifact consumer only).

## Fixed since the reviewed candidate rc.3

* **RP-02:** intermittent `404` for existing files on busy hosts. `openat2`
  with `RESOLVE_BENEATH` reports a concurrent rename anywhere on the system
  as `EAGAIN` while resolving the relative channel symlinks; `santa serve`
  now retries the unchanged lookup (at most 32 times). Package managers
  could previously fail an installation on such a 404.

## Upgrading from pre-releases

Catalogs written by `0.1.0-rc.1`/`rc.2` (schema v1) migrate automatically to
schema v2 at the first start; a consistent copy of the old catalog is kept
in `private/backups/`. Older binaries refuse a v2 catalog; going back
requires restoring that copy (accepted by the owner, O-12). Records of RPMs
imported before rc.3 are re-verified from the stored packages at startup.

## Evidence

`docs/ACCEPTANCE.md` (gates G00–G20), `docs/RELEASE-READINESS-V010.md`
(final release state), `docs/INDEPENDENT-REVIEW-V010*.md` (independent
reviews) and `docs/evidence/`.
