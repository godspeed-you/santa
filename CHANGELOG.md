# Changelog

## 0.1.0-rc.1 — unreleased (release candidate)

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
