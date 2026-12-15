# Changelog

## 0.1.0 — unreleased (release in preparation)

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
