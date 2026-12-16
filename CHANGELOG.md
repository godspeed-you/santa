# Changelog

## 0.1.1 — unreleased (candidate v0.1.1-rc.2)

Maintenance and distribution release (SANTA-SPEC-01 Chapter 18). No new
executable feature, API surface, catalog schema or dependency; v0.1.0
data, configuration and trust material stay compatible.

Security:

* **F-1 — path containment of `santa serve` in the fallback mode (present
  since v0.1.0; found by the v0.1.1 containment probes).** Without
  `openat2`, v0.1.0 checked a canonicalized path and then opened it again
  by name; a concurrent rename that swaps a directory of the published tree
  with a symbolic link to an outside directory could make `santa serve`
  return the outside file to anonymous clients. Affected: v0.1.0 in the
  fallback mode (log `"containment":"canonical-fallback"`), which includes
  deployments using the documented v0.1.0 systemd unit (`RestrictSUIDSGID=yes`
  makes `openat2` unavailable to the service), kernels older than 5.6,
  seccomp filters without `openat2` and qemu-user. The `openat2` mode is not
  affected. Prerequisite: an identity other than the serving one with write
  access to the published tree (normally management, or root). Exposure:
  files readable by the serving identity, such as its TLS private key. The
  fallback now resolves each component relative to a held directory
  descriptor, refuses absolute link targets and never climbs above the
  root; since rc.2 it accepts `..` only back to the directory it came
  from and completes each lookup with a check that the opened file is
  below the root (review NF-5). **Users of v0.1.0 should upgrade to
  v0.1.1.**
* **Packaged serving unit uses `openat2` (review NF-4):**
  `santa-serve.service` no longer sets `RestrictSUIDSGID=yes`, whose
  seccomp filter also rejected `openat2` and forced the fallback walk.
* **Account validation of the packages (review NF-1, found in rc.1, never
  released):** installation now validates every identity the services run
  with (groups `santa-serve`, `santa-manage`, `santa-admin` and both
  users: system ids, uniqueness, primary groups, no unexpected
  supplementary groups) before changing anything. rc.1 accepted, for
  example, an existing group `santa-serve` with gid 0.

Fixes:

* **RP-01:** `santa artifact show` accepts the documented `sha256:<hex>`
  form as well as the bare digest; other input is rejected locally
  (exit 2) before any request.
* **RP-03:** `Last-Modified` is never later than `Date`. Mutable
  entrypoints are validated by their entity tag only (no `Last-Modified`,
  `If-Modified-Since` alone never yields `304`); immutable content keeps
  date validation. Publication no longer writes future modification times
  (v0.1.0 decision D-11 removed).
* **MB-1:** `tests/recovery-trust.sh` asserts every outcome and fails on
  unexpected results, failed setup or incomplete runs.
* **MB-2:** exhaustion of the bounded `openat2` retry answers `503`
  (`no-store`, `Retry-After: 1`, no validators) instead of `404`.
* **MB-3:** the CI secret scan covers exactly the history of the tested
  commit; an all-ref audit remains a separately scoped job.
* **F-2 (found by fuzzing):** the HTTP date parser could panic on
  non-ASCII input; not reachable from requests (header values are ASCII).
* `santa serve` refuses to start if the `openat2` probe fails for a reason
  other than `ENOSYS`, `EPERM` or `EOPNOTSUPP` instead of selecting the
  fallback (review NF-13); the fallback walk holds one directory
  descriptor at any depth (NF-12).
* CI: the v0.1.0 static-linkage step could fail only through the last
  file's dynamic-section check (the program-interpreter check could not
  fail a `bash -e` step); both checks are explicit conditions now (F-3).

Distribution:

* Native packages `santa_0.1.1_{amd64,arm64}.deb` and
  `santa-0.1.1-1.{x86_64,aarch64}.rpm` containing exactly the standalone
  binary as `/usr/bin/santa`; separate unprivileged accounts; nothing is
  enabled, started, generated or published on installation; upgrades never
  restart services; removal keeps all state (`docs/OPERATIONS.md` §2).
* Reproducible: two independent fresh-clone builds and an independent
  rebuild must produce byte-identical binaries and packages (pinned
  toolchains, `SOURCE_DATE_EPOCH`).
* Release authentication by Sigstore keyless signing in the release
  workflow, replacing the persistent OpenPGP release key; strict verifier
  `scripts/verify-release.sh` (`docs/RELEASE-SIGNING.md`).
* Example configuration: `serve.toml` listens on `127.0.0.1:8080` until the
  operator chooses a public address; `santa-manage.service` keeps
  `/run/santa` after stop (also created at boot by `tmpfiles.d`) so that
  `santa-serve.service` starts independently.
* Packages (rc.2): an existing `/etc/santa` keeps its mode and owner also
  with RPM (NF-3); leftovers of a failed installation are detected before
  any change and a valid leftover group is reused (NF-2); DEB depends on
  `awk`, RPM declares `cut`, `awk` and `getent` for its scriptlets.

## 0.1.0 — 2026-12-16

First release. Based on `0.1.0-rc.3`, which passed the final independent
review (`docs/INDEPENDENT-REVIEW-V010-RC3.md`), plus one production fix
found by the first hosted CI run, released for targeted re-verification as
`0.1.0-rc.4`:

* **RP-02:** `santa serve` answered a small fraction of legitimate requests
  with 404 when a rename happened anywhere on the host during the lookup
  (`openat2` reports that race as `EAGAIN`). The lookup is now retried
  (bounded, unchanged containment).

Highlights since rc.1:

* Package-signing trust lifecycle: per-signing-key authorization at every
  boundary (draft, snapshot, promotion, publication, refresh, rollback,
  export), certificate merging, persisted revocations, re-verification of
  older records (rc.2, rc.3).
* Retention and activation: supersession-based retention on management and
  receiving hosts, activation freshness checks (rc.2).
* Availability: progress-aware connection management, non-blocking bounded
  admission, per-address limits with IPv6 /64 aggregation, management
  authorization before body reads (rc.2, rc.3).
* Cryptography: Santa signs with OpenPGP v4 Ed25519 only; RSA ≥ 2048 bits
  remains accepted for verifying external package signatures (rc.2).
* Supply chain: reproducible static builds from `git archive` of an exact
  commit, embedded source identity, machine-readable provenance, SPDX SBOMs,
  digest-pinned test images (rc.2, rc.3).
* Catalog schema v2 (`key_revocations`); pre-release catalogs migrate
  automatically with a backup; older binaries refuse v2.
* Documentation: recovery procedure that reconciles current trust material
  (N3-01), overload and NAT/proxy guidance, compatibility matrix, release
  signing and verification.

## 0.1.0-rc.3, 0.1.0-rc.2 — release candidates (not published)

See `docs/REMEDIATION-V010-RC2.md` and `docs/REMEDIATION-V010-RC3.md`.

## 0.1.0-rc.1 — release candidate (not published)

First release candidate implementing SANTA-SPEC-01:

* Native APT, RPM-MD and generic repository backends with bounded parsers,
  RPM header-signature + header-digest + payload-digest verification against
  explicitly trusted keys, and OpenPGP signing (v4 Ed25519) via rPGP.
* SQLite catalog, content-addressed storage, streaming bounded imports,
  revisioned drafts, immutable snapshots, coordinate history, promotion,
  publication with stage/validate/commit and atomic pointer switch,
  retention of immutable paths, refresh, rollback as a fresh generation,
  crash recovery, signed export bundles with verified activation, GC
  plan/apply, local backup/restore.
* Versioned REST management API over a Unix socket and opt-in mTLS with
  reader/publisher/administrator scopes; OpenAPI 3.1 description.
* Anonymous read-only server: GET/HEAD, ranges, validators, cache policy,
  `openat2(RESOLVE_BENEATH)` containment with a canonical-path fallback.
* CLI with JSON output and stable exit codes; local-only key, verify,
  backup/restore, activation and check commands.
* systemd units, example configuration, real-client acceptance scripts,
  fuzz targets.
