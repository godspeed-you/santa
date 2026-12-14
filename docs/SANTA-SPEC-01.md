# SANTA-SPEC-01 — Minimal Universal Package Repository

| Field | Value |
|---|---|
| Product | Santa |
| Specification | SANTA-SPEC-01 |
| Status | Proposed baseline; owner-approved requirements become binding |
| Target release | v0.1.0 |
| Implementation | Rust |
| Deployment target | Linux, x86_64 and aarch64 |
| Primary interfaces | CLI, versioned REST API, static HTTP(S) repository distribution |
| License | Owner decision; do not infer a license from dependencies |

> One binary. Multiple package formats. Zero external runtime dependencies.

## 0. Reading and governing this specification

This is the single normative product specification for the initial release. Implementation phases are checkpoints within this specification, not separate feature specifications. `STATE.md` records progress, decisions and blockers; `docs/ACCEPTANCE.md` records evidence against the requirement and gate IDs in this document. Neither may silently change the product contract.

**MUST** denotes a release requirement; **SHOULD** denotes a strong default whose deviation must be justified; **MAY** denotes optional behavior. Numerical resource targets identified as budgets require measurement; they are not claims of achieved performance. A mandatory requirement may only be changed by an explicit owner-approved specification amendment. Do not convert a failing test into a waiver, or treat a missing test as a pass.

The initial release is intended for real, bounded software repositories, not distribution-scale archival infrastructure. No external project, product or integration is required to build, test, operate or understand Santa.

## 1. Product definition and scope

### S-001 — Product purpose

Santa imports already-built software packages, verifies and stores them, generates native repository metadata, publishes signed repository views and distributes those views to standard clients. It provides a small, independently deployable alternative to running several format-specific repository tools and a separate web server.

The product is suitable for public open-source distribution, internal networks, disconnected installations, CI/CD publishing and static mirrors. It does not decide which software a client should install.

### S-002 — Design principles

1. **Native implementation.** Repository operations use linked libraries and Santa-owned code, not subprocess wrappers around system repository tools.
2. **Minimal dependencies.** One self-contained executable per supported target. No separately installed application runtime, database server or mandatory reverse proxy.
3. **Public by default.** Published packages and metadata are anonymously readable. Administrative operations are never anonymous.
4. **Separate authorities.** Public serving, administrative mutation and signing have explicit trust boundaries. A download request cannot invoke import, publication, signing or arbitrary file access.
5. **Immutable content.** Artifact bytes are identified by SHA-256; a published version is not silently replaced.
6. **Static publication.** Published repositories work on a conventional static file server without Santa, its database or its signing keys.
7. **Standards first.** APT, DNF and Zypper are the compatibility authorities. No custom client is required for native packages.
8. **Operational simplicity.** No required distributed services. Prefer narrow, documented contracts and bounded resource use over speculative extensibility.
9. **API parity.** Remote and local CLI administration use the same management API and authorization semantics.
10. **Failure is explicit.** Invalid inputs, unverifiable artifacts, exhausted resources and failed publication must be observable and must not corrupt the last valid repository.

### S-003 — In scope for v0.1.0

- APT binary repositories for DEB packages; RPM-MD binary repositories for RPM packages; generic immutable artifacts with signed manifests.
- Upload/import, listing, draft membership, release channels, immutable content snapshots, publication, promotion, repository rollback, retention and garbage collection.
- Native metadata generation, artifact verification, OpenPGP signing of repository metadata, public-key distribution and documented rotation.
- Local management via Unix domain socket, opt-in HTTPS management with mutual TLS, CLI parity, OpenAPI description and anonymous static HTTP(S) serving.
- Embedded SQLite management state, filesystem content-addressable storage, portable publication export/import, backup and recovery.
- Linux standalone release binaries, service examples, real native-client acceptance tests, security tests and resource measurements.

### S-004 — Explicit non-goals

No package building, dependency solver, client package installation, host identity or assignment, configuration management, agent orchestration, package execution, arbitrary hook scripts, web UI, full user-management system, multi-tenancy, per-client download authentication, billing, telemetry, upstream pull-through proxy, automatic upstream fetching, full distribution mirror, source package repositories, delta RPMs, RPM module metadata, advisory generation, OCI registry, language package registries, distributed consensus, clustering or extension runtime in v0.1.0.

Santa is not a CA and does not issue arbitrary third-party code-signing certificates. Generic hosting of MSI/EXE does not imply a Windows update protocol or a Windows installer. Installation and Authenticode validation of such files remain the client's responsibility. Native package signing during build is outside the core repository workflow; Santa must verify signed RPM inputs, not silently rewrite them.

## 2. Architecture and deployment

### S-010 — One executable, three operational roles

```text
                      MANAGEMENT TRUST BOUNDARY
 CLI (local) -- Unix socket --+
                             +--> santa manage --> SQLite catalog
 CLI / API client -- mTLS ---+        |           private CAS / staging
                                      |           signing authority
                                      v
                              verified publication
                                      |
                                      v
                          published read-only files
                                      |
                      DISTRIBUTION TRUST BOUNDARY
                                      v
                                santa serve
                                      |
                             anonymous HTTP(S)
                                      |
                         APT / DNF / Zypper / HTTP
```

The same executable provides `santa manage`, `santa serve` and management CLI subcommands. A separate local-only signing/export workflow may use the same executable. A separately installed Santa client, agent or signing daemon is not required.

- `manage` owns catalog mutations, imports, publication staging, metadata generation and optional local signing. It runs as a dedicated non-root user.
- `serve` exposes only the published file tree. It runs as a different non-root user with no access to the private CAS, database, staging directories, management credentials or repository signing keys. It has read access only to published files. Its own TLS key, if configured, is a distinct transport credential.
- CLI subcommands are API clients, not a second implementation of management logic. Bootstrap commands that create local configuration/keys before the API exists are explicitly documented exceptions.

A single machine may host both server roles. Separate machines are supported by transferring a complete publication bundle. Do not require a colocated management process or a shared database for serving. Do not implement an all-in-one privileged server mode that defeats this boundary.

### S-011 — Runtime and portability

Release artifacts MUST be self-contained Linux executables for x86_64 and aarch64. The release build SHOULD use static musl targets; ELF inspection and execution in a minimal root filesystem MUST prove no dynamic userspace library dependencies. Linked libraries (including embedded SQLite and crypto implementations) are allowed and must be inventoried in the SBOM. No runtime shell invocation, `reprepro`, `aptly`, `createrepo_c`, `dpkg`, `rpm`, GnuPG, Python, JVM, Redis, PostgreSQL, container engine or system package manager is required on a Santa server.

The Linux kernel, filesystem, clock, networking and operator-provisioned certificates/trust roots/configuration are environment prerequisites, not bundled services. Use unprivileged ports by default. Port 443 may be delegated by the operating system or an optional external proxy. Do not require elevated privileges during normal operation.

The installation documentation may use OS utilities to provision users, directories and systemd services. Build/CI tools, reference package managers and external format/signature utilities may be used for independent acceptance testing only, not for shipping functionality.

### S-012 — Suggested internal organization

Use a small cohesive Rust workspace or crate layout, selected after feasibility testing. Keep core catalog/lifecycle logic independent of transports and use a narrow internal backend boundary: parse/verify artifact, validate membership, build metadata, verify publication. Backend dispatch is compiled in; no dynamic plugin loading or generic framework is required. Reuse mature libraries for crypto, TLS, compression, XML, HTTP and database operations. Prefer fewer direct dependencies where comparable correctness and maintainability are available.

### S-013 — Configuration and filesystem layout

Use a documented, versioned configuration format (TOML is the initial default) with strict validation and explicit absolute roots. CLI flags may override non-secret configuration; secrets must not be passed in command-line arguments. A possible deployment layout is:

```text
/etc/santa/                 # config, public trust material, private credentials as permitted
/var/lib/santa/private/     # manage-only
    catalog.sqlite3
    objects/sha256/
    staging/
    audit/
/var/lib/santa/published/   # serve-readable, management-writable
    apt/
    rpm/
    generic/
    snapshots/
/run/santa/manage.sock      # local control socket
```

Actual locations are configurable. Private keys MUST NOT reside under any published root. Use restrictive ownership and modes, safe file creation, bounded temporary storage and separate service identities. Startup validates directories, permissions, schema version, configured keys and listeners; unsafe layouts fail clearly. Avoid symlink-following outside explicitly trusted roots and reject path aliases that defeat role separation.

## 3. Catalog and artifact storage

### S-020 — Data model

The embedded catalog records at least:

| Entity | Required information |
|---|---|
| Artifact | SHA-256, byte length, format, validated metadata, original display name, import time, verification result and relevant signer fingerprint |
| Repository | Stable ID, name, format, target settings, metadata policy, signing/trust policy |
| Channel | Repository ID, name, desired draft revision, current publication ID |
| Membership | Artifact digest, validated package coordinate and backend-specific placement |
| Snapshot | Immutable snapshot ID, ordered/canonical membership, repository settings relevant to content interpretation, creation time |
| Publication | Immutable generation ID, snapshot ID, generated metadata hashes, signing fingerprint, issue/expiry where applicable, lifecycle state, retained paths |
| Audit event | Timestamp, actor, action, target, request ID, result and relevant digests/revisions |

An artifact may appear in multiple repositories, channels and snapshots. A snapshot identifies a logical set of package bytes, not a particular signature or metadata timestamp. A publication is a materialization of a snapshot with concrete metadata, signatures and issue time. Both have immutable identities. Channel pointers and drafts are mutable and revisioned.

### S-021 — Content-addressed storage

Stream incoming bytes into an exclusive temporary file, enforcing size and capacity limits while computing SHA-256. Validate the complete file before making it available for repository membership. Commit verified content under a digest-derived path. Identical bytes deduplicate globally; a duplicate import is idempotent and never changes the object. File names supplied by a caller are display metadata, not trusted paths. Reject malformed hashes and use checked arithmetic for sizes and offsets.

Objects MUST NOT be modified in place. Verify stored bytes against their recorded digest at publication/export or through a documented equivalent integrity guarantee with explicit scrub support. Imported package payloads are never extracted to arbitrary system paths or executed. Temporary files and unreferenced objects from failed imports must be recoverable or safely collectible.

### S-022 — Package identity and collision rules

For APT, a coordinate includes package name, full Debian version and package architecture. For RPM, include name, normalized epoch, version, release and architecture (NEVRA). For generic files, include logical name, version and a validated variant/filename. The same coordinate in a repository must not resolve to different bytes across its publication history. Reject conflicts; require a new version/release. Distinct repositories may represent distinct build targets with legitimately different artifacts, even if a package coordinate is the same. Never infer target compatibility from filename alone.

Multiple versions of a package may coexist. APT components and architecture selections must not create ambiguous duplicate coordinates for the same target. Architecture-independent packages (`all` / `noarch`) must be indexed correctly without copying artifact bytes. Native package metadata is authoritative for coordinate extraction. Santa does not implement its own version solver.

### S-023 — Transaction and concurrency model

A single management writer owns each catalog/storage root. Use an exclusive process lock and SQLite transactions, schema migrations and foreign-key checks. A small serialized mutation model is acceptable initially; downloads are independent. Expose a draft revision / expected-revision check for conflicting mutations. Concurrent upload of the same digest must yield one durable object. Do not hold database locks during unbounded network I/O. Use a documented lock order, durable write/rename semantics and startup reconciliation of filesystem/database state. Never claim a cross-filesystem rename or a database transaction alone makes the whole publication atomic.

## 4. APT backend

### S-030 — Repository layout and configuration

Generate standard binary APT repositories with configurable repository identity, suite, codename, components and target Debian architectures. Each channel has its own stable base URL; distribution identity within that URL stays stable through releases. Support at least amd64, arm64 and `Architecture: all` packages. An illustrative tree is:

```text
apt/<repo>/<channel>/
  dists/<suite>/InRelease
  dists/<suite>/Release
  dists/<suite>/Release.gpg
  dists/<suite>/<component>/binary-<arch>/Packages.gz
  dists/<suite>/<component>/binary-<arch>/by-hash/SHA256/<digest>
  pool/sha256/<digest>/<safe-name>.deb
```

The exact safe URL naming convention may be refined in Phase 0. Paths referenced in metadata must be relative to the repository root, URL-safe and exportable without server-specific routing logic. No custom APT transport.

### S-031 — DEB import and index generation

Parse Debian binary packages and their control metadata using bounded native libraries. Validate required control fields, archive structure and supported compression formats. Phase 0 must verify gzip, xz and zstd control/data archive handling relevant to the target distributions (unneeded payload decompression is not required). Support standard multiline fields and architecture-independent packages. Reject malformed or ambiguous control records and unsafe metadata values.

Generate correct `Packages` records including native dependency and relationship fields (e.g. Depends, Pre-Depends, Recommends, Conflicts, Breaks, Replaces, Provides, Multi-Arch where present), description and other valid control fields required by clients. Santa computes Filename, Size and SHA-256 from the actual object, overriding or rejecting conflicting supplied values. Preserve semantics; do not reconstruct dependency expressions from an incomplete parser. Generate valid compressed indexes and corresponding release hashes and sizes. An empty repository must be valid.

### S-032 — APT trust and freshness

Generate a signed cleartext `InRelease`, plus consistent `Release` and detached `Release.gpg`. Include strong hashes, Origin, Label, Suite, Codename, Architectures, Components, Date and `Valid-Until`. Enable `Acquire-By-Hash: yes` and serve corresponding immutable index paths. Default metadata validity is seven days, configurable per repository with explicit operator responsibility for refresh. `publish` may regenerate fresh signed metadata for an unchanged snapshot without mutating older generations; provide a refresh command and status warning before expiry. No client-side disabling of expiry or signature checks in supported examples.

Use a repository-specific trust anchor configured with `Signed-By` (Deb822 `.sources` examples preferred). APT must validate the signed metadata chain to the package bytes. Individual DEB signatures are not required by the APT trust chain. Document authenticated public-key bootstrap and fingerprint verification independent of unauthenticated package download. Legacy digest fields may be emitted for compatibility only where required; SHA-256 or stronger is mandatory for verification. Never rely on MD5 or SHA-1 for trust.

### S-033 — APT acceptance behavior

Real clients must successfully refresh, resolve dependencies, install a package, upgrade it, select an explicitly available older version and reject tampered bytes, invalid signatures and expired metadata. Test `all`, multiple versions, package relationships and a publication transition during a client refresh. Tests use an explicitly scoped key and normal security checks, never `trusted=yes`, `--allow-unauthenticated` or disabling `Valid-Until`.

## 5. RPM backend

### S-040 — Repository layout and compatibility

Generate standard RPM-MD repositories usable by DNF and Zypper, with independently configured target distribution/release/architecture and `noarch` inclusion. Initial architecture targets are x86_64 and aarch64. Typical layout:

```text
rpm/<repo>/<channel>/
  repodata/repomd.xml
  repodata/repomd.xml.asc
  repodata/<checksum>-primary.xml.gz
  repodata/<checksum>-filelists.xml.gz
  repodata/<checksum>-other.xml.gz
  packages/sha256/<digest>/<safe-name>.rpm
```

Repository paths and metadata locations must be standard, relative and statically exportable. No custom package-manager extension. A `.repo` example specifies an appropriate `baseurl`, trusted key and signature policy.

### S-041 — RPM import and metadata

Parse validated package headers and relevant file/dependency metadata without executing or extracting payloads. Validate header/payload bounds, signature structure, architecture, full NEVRA and checksums. Emit correct primary, filelists and other metadata, using proper RPM-MD namespaces and XML escaping. Include dependencies, provides, conflicts, obsoletes, file entries, epoch, version, release, sizes, timestamps and changelog data as applicable. Preserve rich dependency semantics when supported; reject unsupported relevant encodings rather than silently omit information. Emit `repomd.xml` with correct locations, SHA-256 checksums, compressed/uncompressed sizes and checksums where applicable, timestamps and revision. Metadata filenames are checksum-addressed. Empty repositories must work.

### S-042 — RPM trust

Published RPM packages MUST already carry a valid native signature from an explicitly trusted package-signing key. Santa verifies package signatures and integrity at import or before publication using linked libraries; it must not confuse a valid header digest with a verified payload or trust an arbitrary embedded key. Unsupported signatures, missing signatures or untrusted signers fail closed. No runtime `rpm`/`rpmsign`/GnuPG execution. Package signing is performed upstream and artifact bytes remain unchanged. Phase 0 must prove complete verification with real clients and independently generated fixtures; lack of support is a blocker, not a reason to disable checking.

Sign `repomd.xml` with a trusted repository key and publish its detached signature. Provide public keys as explicitly identified static files if configured. DNF test configuration must enable `gpgcheck=1` and `repo_gpgcheck=1`; equivalent Zypper checks must be verified with its native behavior. Document independent key bootstrap, key trust and separation of package-signing and metadata-signing authorities. Only advertise algorithms and key profiles actually proven across the supported client matrix.

### S-043 — RPM freshness and acceptance

Standard RPM-MD signatures do not by themselves guarantee latest-publication freshness or universal rollback protection. Do not claim otherwise. Document client cache expiry, transport security, operational monitoring and signed revision information as mitigations with limits. A mutable channel may intentionally point to older package content. Santa's internal revisions must still be auditable and monotonic; do not require standard clients to interpret a proprietary revision extension.

Real DNF and Zypper clients must refresh, resolve dependencies (including file-based dependencies), install, upgrade, explicitly select available earlier versions and reject corrupted packages, untrusted signatures and tampered metadata with native verification enabled. Test `noarch`, epochs, rich dependencies where supported, multi-version selection and publication transitions. No `--nogpgcheck`, unsigned packages or bypass of metadata verification to achieve acceptance.

## 6. Generic artifacts

### S-050 — Generic repository

Support arbitrary opaque files such as archives, installers and standalone executables. Do not execute, unpack or infer a package-manager protocol from them. Require an explicit logical name, version, variant and safe display filename. Store content by digest, provide stable relative download paths, and expose an immutable UTF-8 JSON manifest with schema version, repository/channel, snapshot/publication identity, issue/expiry timestamps, names, versions, variants, byte lengths, SHA-256 digests and relative artifact URLs. Sort records deterministically and serialize a documented exact byte representation. Detached OpenPGP signature covers the exact manifest bytes. Use a tested signature profile; no bespoke crypto or ad hoc canonicalization of caller-supplied JSON.

### S-051 — Verification and consumers

Provide a CLI verification operation for a downloaded manifest and artifact using an explicitly trusted key, validating signature, expiry, schema, size and digest. It may operate locally without the management daemon because it is a consumer-side verification utility, not management. Generic clients may use ordinary HTTP downloads and independent verification tools. No automatic verification is implied for clients that ignore the manifest. Authenticode and other pre-existing artifact signatures are preserved, not re-signed or asserted valid unless explicitly verified by the consumer. Tampered and expired manifests must be rejected by Santa's verifier.

## 7. Repository lifecycle and publication

### S-060 — Drafts, snapshots and promotion

An import places verified bytes in the catalog; it does not automatically publish them. Create a repository and one or more channels (names such as stable, testing and canary are conventions only). A draft is a set of digest references and target placements. Membership changes are explicit, revision-checked and audited. Creating a snapshot freezes the draft and interpretation settings. Promotion copies a selected immutable snapshot's content into an eligible target channel draft; cross-repository promotion is permitted only with explicit backend/target compatibility validation or may be excluded in v0.1.0. Promotion is not an implicit authorization to sign or publish. Publish is explicit.

### S-061 — Publication transaction and client consistency

Publication must implement a recoverable stage/validate/commit protocol:

1. Capture exact snapshot and expected channel revision; record a durable operation ID.
2. Generate metadata and signatures into a private staging generation on the publication filesystem; verify metadata references, signature validity, sizes and digests before exposure.
3. Materialize all required public paths including still-retained content-addressed paths needed by older indexes. Flush completed files and relevant directories where durability requires it.
4. Atomically switch the channel's visible generation using a same-filesystem mechanism; record the committed generation and reconcile the catalog with that authoritative publication pointer after a crash.
5. Keep previous valid generations and their referenced data for a documented grace period. A failure before commit leaves the old publication available. A failure after commit must converge to the fully validated new generation or a documented recovery decision; no ambiguous silent success.

Concurrent client requests may straddle a generation change. A directory switch alone does NOT provide a client-wide transaction. APT by-hash indexes, RPM checksum-addressed metadata and immutable payload paths must remain reachable through the mutable channel URL for the configured retention window. Mutable entrypoints and signatures are served with revalidation/no-cache semantics. Detached signatures fetched on opposite sides of a switch can produce a temporary mismatch; verify fail-closed and document retry behavior. A supported client must never accept mixed or corrupted content; tests must demonstrate successful subsequent refresh and bounded old-reference availability. Do not promise zero transient errors for every native client across separate requests.

### S-062 — Rollback, refresh and retention

Rollback selects an existing immutable content snapshot and creates a **new** publication with fresh metadata/signatures under the currently authorized key and a new audit/revision record. It does not re-expose stale metadata as if fresh. A rollback of repository content does not automatically downgrade packages already installed by clients. Clients and administrators control actual installed versions.

Old publications are retained by a documented policy; default retention is at least 14 days after supersession for referenced metadata and payload paths, and never shorter than the superseded APT metadata validity interval plus configured client grace (default 24 hours). Extend retention for longer configured validity; RPM/client caching has no universal maximum, so expose a configurable window and document the support boundary. Pinned snapshots remain until explicitly unpinned/deleted under policy. If storage is insufficient, refuse publication or GC rather than violate active references. Expired immutable publication bundles are historical artifacts; refresh via a new publication instead of modifying them.

### S-063 — Export and replication

Export a complete, self-contained publication as an ordinary static directory tree plus a versioned integrity inventory containing relative paths, lengths and SHA-256 digests. Authenticate the inventory with a trusted publication/export signature or verify the native signed metadata chain and all required files before activation. Export must not include private keys, credentials, the database, staging data, audit records or unrelated objects. A static export must work on a generic HTTP server without Santa and without custom symlink resolution. Materialize portable regular files or safe in-tree links with documented export behavior; no links outside the export.

Support local import/activation of a verified publication bundle on a receiving distribution installation without requiring a management database there. This is a local administrative file operation, not a public upload endpoint. Transfer is outside Santa (file copy, offline media or operator-controlled tooling). Verify trust anchors obtained independently, reject malicious paths, unexpected files and corrupted content, and activate atomically with retention of old referenced paths. No automatic sync protocol or remote proxy is required.

### S-064 — Garbage collection

Provide dry-run and explicit apply. Mark live objects and public paths from drafts, pinned snapshots, active publications, retained generations, pending operations and other documented references. Sweep only proven unreachable data after a safety grace period. Serialize GC against reference-changing operations; revalidate before deletion. Never delete an object based solely on age or filename. Report reclaimed bytes and audit destructive actions. GC must not remove data required by an in-flight client within the stated retention contract. Deleted content cannot be recovered without a retained snapshot/object or backup.

## 8. Public distribution

### S-070 — Static HTTP(S)

`santa serve` serves only published files and explicitly allowed public key material. Accept anonymous GET and HEAD; support standard byte-range requests, Content-Length, correct MIME types, cache validators and conditional GET. No directory listing by default, no writes, no multipart handling, no archive parsing, no dynamic repository generation, no database access and no admin route. Return correct status for absent files, malformed ranges and unsupported methods. Do not expose private paths, stack traces or configuration. Reject traversal, encoded traversal, ambiguous path decoding and access outside the publication root, including symlink escapes. File serving must be streaming and bounded in memory.

Provide HTTPS with operator-supplied certificates and private transport key; ordinary HTTP is allowed for local/offline networks and optional external TLS termination. HTTPS is recommended for public deployments and key distribution; package verification remains mandatory regardless of transport. No mandatory ACME client or certificate authority. Use configurable connection, header, idle and request limits, bounded concurrency and timeouts. Avoid unbounded queues, buffered downloads and untrusted filesystem discovery. Content-addressed objects and index paths may use long immutable cache lifetimes; mutable metadata entrypoints must revalidate. Static mirrors must use equivalent cache and retention rules; document their limitations.

### S-071 — Network separation

Public and management listeners use distinct endpoints and processes. The public process cannot access the Unix management socket or remote administrative client credentials. No route forwarding from the serving process to management. The management listener is local-only by default; enabling a remote listener requires explicit configuration and TLS/mTLS. Both roles have independently configurable limits and structured logs. Public health checks, if provided, disclose only minimal readiness, not catalog/keys/paths. No phone-home traffic or default external network access.

## 9. Management API

### S-080 — Contract and authorization

Version the REST API under `/v1`. Publish a maintained OpenAPI 3.x description checked against implementation, and JSON request/response schemas as applicable. Use predictable resource identifiers, consistent pagination, stable error codes, HTTP status semantics and request IDs. Use UTF-8 JSON except streamed binary import. Validate content types, body/header sizes, identifiers and all unknown or malformed fields that affect security. Return structured errors with `code`, `message`, `request_id` and optional safe details. Never expose raw package data, secrets, file paths or stack traces in errors.

Local API: HTTP over a Unix domain socket with owner/group permissions as the OS authorization boundary; record peer UID/GID where available. Remote API: HTTPS with mutual TLS, disabled by default; validate client certificates against configured trust anchors and an explicit authorized fingerprint/identity mapping. Map identities to simple `reader`, `publisher` or `administrator` scopes. Local socket writers are trusted administrators unless configured more narrowly. Readers cannot mutate, publishers cannot change trust anchors or destructive global policy, and administrative credentials cannot be obtained through the public listener. Explicitly document revocation/rotation and behavior for existing connections. No SSO, password database, bearer-token service or external identity system is required. Private key provisioning and trust-anchor changes are local privileged-in-application administrative operations, not public API uploads.

### S-081 — Minimum API surface

The following capabilities and method semantics are normative. Exact schema field names and URL encodings are finalized during implementation and documented in OpenAPI; changes must retain these capabilities. Use stable IDs rather than arbitrary filesystem paths.

| Method | Path | Purpose |
|---|---|---|
| GET | `/v1/health` | Management readiness |
| GET | `/v1/version` | Version and supported capabilities |
| GET, POST | `/v1/repositories` | List / create repositories |
| GET, DELETE | `/v1/repositories/{repo}` | Inspect / delete if unreferenced and policy permits |
| GET, POST | `/v1/repositories/{repo}/channels` | List / create channels |
| GET | `/v1/repositories/{repo}/channels/{channel}` | Draft revision, publication and expiry |
| GET, POST | `/v1/artifacts` | List / stream binary import with explicit format and metadata |
| GET | `/v1/artifacts/{sha256}` | Artifact metadata and verification result |
| GET, PUT | `/v1/repositories/{repo}/channels/{channel}/draft` | Inspect / replace draft using expected revision |
| GET, POST | `/v1/repositories/{repo}/snapshots` | List / create immutable snapshot |
| GET, DELETE | `/v1/repositories/{repo}/snapshots/{snapshot}` | Inspect / remove only when safe |
| POST | `/v1/repositories/{repo}/channels/{channel}/promote` | Select snapshot into draft |
| POST | `/v1/repositories/{repo}/channels/{channel}/publish` | Publish explicit snapshot / refresh |
| POST | `/v1/repositories/{repo}/channels/{channel}/rollback` | Republish retained snapshot |
| GET | `/v1/repositories/{repo}/channels/{channel}/publications` | Publication history |
| GET | `/v1/operations/{id}` | Durable result / recovery state |
| POST | `/v1/publications/{id}/export` | Produce a portable publication bundle |
| GET | `/v1/publications/{id}/export` | Retrieve prepared bundle or manifest through authenticated management |
| POST | `/v1/gc/plan` | Non-destructive GC plan |
| POST | `/v1/gc/apply` | Apply an explicit, revalidated plan |
| GET | `/v1/audit` | Paginated management audit history |
| GET | `/v1/keys` | Public fingerprints, trust purpose and expiry only |

Artifact uploads use a streaming request body, not unbounded JSON/base64. Format and generic coordinates are provided through documented headers/query fields or a bounded import initiation record. No endpoint may fetch a caller-supplied remote URL, execute a command or read/write a caller-chosen filesystem path. Export destinations are server-owned IDs; CLI writes a downloaded bundle to a local caller-selected path safely. Destructive operations require explicit confirmation/intent and appropriate authorization. No automatic cascading removal of active content.

### S-082 — Operation semantics

Mutations report a committed result or explicit failure; for long-running work an accepted operation ID may be returned and polled. A durable operation record must distinguish pending/running, succeeded, failed and interrupted/recovered. A bounded internal executor is sufficient; a general-purpose job queue is not required. Use expected revisions for state conflicts (409 or equivalent documented semantics). Repeated imports deduplicate; publish/promote/rollback accept idempotency keys or an equivalent retry-safe operation identity. A timeout does not imply rollback or success; callers can query the result. HTTP 401/403/413/422/429/503 and relevant 4xx/5xx behavior must be documented and tested as applicable.

## 10. CLI

### S-090 — Usability and parity

One binary provides server commands and administration commands. Example grammar (final spellings may be refined without changing capabilities):

```sh
santa manage --config /etc/santa/manage.toml
santa serve --config /etc/santa/serve.toml
santa --socket /run/santa/manage.sock repo create debian --type apt
santa repo create enterprise-linux --type rpm
santa channel create debian stable
santa artifact import --format deb ./example_1.0_amd64.deb
santa draft add debian stable sha256:<digest> --component main
santa snapshot create debian stable
santa publish debian stable --snapshot <id>
santa promote debian testing stable --snapshot <id>
santa rollback debian stable --snapshot <id>
santa export <publication-id> --output ./publication.tar
santa gc plan
santa gc apply --plan <id> --yes
santa --endpoint https://repo-admin.example.org:8443 --client-cert ./cert.pem --client-key ./key.pem repo list --json
```

CLI draft add/remove are convenience operations over the same revision-checked API, not direct catalog writes. Local socket is default. Remote mode validates server identity and uses configured client TLS credentials. Do not offer insecure verification bypasses as normal operation. Human output is concise; `--json` has a documented machine-readable shape. Stable exit codes distinguish success, invalid input, authorization, conflicts, remote/unavailable and operation failure. Progress and diagnostics go to stderr; JSON stays clean on stdout. CLI does not buffer whole uploads/downloads. Include `--help`, `--version`, shell-friendly noninteractive behavior and explicit destructive confirmation.

### S-091 — Local-only operations

Document bootstrap/config validation, signing key provisioning/rotation, generic verification, backup/restore and receiving-side bundle activation commands. These operate only on operator-controlled local paths, not on server-selected paths provided by an unauthenticated caller. Backup/restore and trust changes coordinate with management locks and are not shortcuts around remote authorization. CLI/API parity applies to ordinary repository management; the narrow local-only exceptions are listed explicitly.

## 11. Security and supply-chain requirements

### S-100 — Threat model

| Threat | Required mitigation |
|---|---|
| Anonymous network attacker | Read-only process, protocol/path validation, limits, optional HTTPS, no management reachability |
| Malicious or compromised artifact publisher | Authenticated scoped writes, format validation, import limits, immutable coordinates, trusted RPM verification, separate release/signing policy |
| Malformed archive or metadata | Bounds, no execution, safe parsing, fuzzing, checked arithmetic, no arbitrary extraction, fail closed |
| Filesystem traversal / symlink attack | Controlled roots, safe file creation/opening, no path injection, tested containment |
| Compromised distribution process | No database, signing keys, staging, management credentials or write permissions; native client trust remains independent |
| Compromised management/signing authority | Explicit blast-radius documentation, key separation, offline backup, rotation/revocation, narrow scopes; no claim that validly signed malicious content is prevented |
| Replay or stale content | APT and generic expiry, revision/audit records, retained metadata and documented RPM/native-client limitations |
| Interrupted mutation / disk exhaustion | Staging, durable commit/reconciliation, quotas, recoverability, old publication preserved |
| Dependency compromise | Locked dependency graph, audits, SBOM, review, verified build/release provenance |

Out of scope: a fully compromised kernel/root account, a compromised client trust store, guaranteed prevention of volumetric denial of service, and prevention of all malicious code signed by an authorized publisher. State these boundaries prominently. Open source availability is not evidence that an artifact is benign.

### S-101 — Cryptography and key custody

Use established audited/maintained libraries, OS entropy and tested OpenPGP key/signature profiles. No home-grown cryptography. Phase 0 chooses a modern interoperable key profile and verifies it against the real APT, DNF and Zypper matrix; prefer SHA-256 or stronger and current accepted key sizes/algorithms. Distinguish repository signing, upstream RPM signing and TLS identities. A valid signature from an untrusted key is insufficient. Verify exact signed bytes and applicable trust purpose, fingerprint, expiry and revocation policy. Never publish private key material.

Management may hold a dedicated repository signing key in a restricted file or operator-supplied supported key source. Default key access is local; remote management credentials are not themselves signing keys. Design a narrow signing boundary so a future isolated/offline signer is possible without changing the public format. For v0.1.0, require local key provisioning, explicit per-repository key selection, least-privilege storage, public fingerprint display, rotation procedure and offline backup. A separate online signing daemon/HSM is not required. The recommended stronger deployment keeps signing and public serving on different machines, exporting signed static files. Document that a management process with signing-key access is part of the signing trust boundary.

Rotation requires adding the new trust anchor to clients through an authenticated channel before using it, overlapping retained content as appropriate, and removing old trust deliberately. Do not automatically trust a key merely because downloaded from the same repository. Document compromise response, revocation limitations for offline clients, and explicit publication refresh. Key generation/import/export commands must not log secrets or include private material in ordinary backups/export; protected key backups are separate and operator-controlled.

### S-102 — Resource and input safety

Every attacker-influenced dimension has a bound: upload bytes, total staging bytes, catalog query page size, decompressed control/header metadata, archive entries, XML/control field lengths, path/name lengths, manifest size, concurrent connections/imports, timeouts and disk reserve. Defaults MUST be documented and measured; initial suggested limits: 2 GiB artifact, 32 MiB decoded metadata per package, 1000 list entries per page maximum, 4 concurrent imports, 1 publication writer, 16 KiB HTTP header budget, 128 serving connections, and configurable staging/disk quota. Limits may be adjusted with explicit operator configuration. Handle decompression bombs, integer overflow, malformed UTF-8/XML, duplicate fields and unsupported compression safely. Avoid unbounded reads and unbounded per-request task creation. Reject input with actionable errors, without secret leakage.

Only necessary archive/header content is parsed. Disable unsafe XML external entities and networking. Never execute package maintainer scripts, RPM scriptlets, uploaded files or user-provided hooks. The shipping binary must not spawn external repository tools or a shell. Review any unavoidable transitive `unsafe`; forbid unsafe code in Santa-owned production modules unless explicitly owner-reviewed with safety documentation and targeted tests. Avoid new C dependencies where a suitable maintained native alternative exists; embedded SQLite is an allowed linked exception, subject to static build and audits.

### S-103 — Audit and observability

Record authenticated mutating actions, failed authorization, imports/rejections, publication IDs, rotation, deletion, GC and recovery with actor/time/request ID/result. Audit records are local durable operational evidence, not tamper-proof against a compromised management account. Do not log keys, credentials, bearer material, full certificate private data, or sensitive raw headers. Provide structured service logs, meaningful health/readiness and local operational status, including expiry warnings and capacity. No mandatory telemetry, external log service or metrics backend. A minimal local status interface is enough; avoid a monitoring platform inside Santa.

### S-104 — Service hardening

Supply example systemd units with separate users, restrictive filesystem access, `NoNewPrivileges`, limited capabilities, private temp where compatible, and explicit writable paths for management only. Test the actual service isolation, not just unit syntax. Run serving with no write access to publication contents, no access to private directories and no management socket. Use a dedicated process environment and sanitized error output. A proxy may be deployed by an operator but is never necessary for baseline operation.

## 12. Operations, durability and support

### S-110 — Installation and upgrades

Provide verified standalone release binaries, checksums, signatures and documented install/start/stop/status examples. Initial server support: Linux x86_64 and aarch64, with tested Debian-family and Enterprise Linux-family hosts. A container image or DEB/RPM package for Santa itself is optional, not a runtime prerequisite. No root required for normal application processes. Document minimum kernel/filesystem assumptions, directory ownership, listener setup, certificate provisioning and offline deployment. Define supported state schema versions, migrations and downgrade limitations. Do not auto-modify an incompatible catalog. Back up before destructive schema migrations and make migration failure recoverable.

### S-111 — Backup, restore and recovery

Document a consistent backup of catalog, referenced private objects, configuration and audit evidence with management quiesced or an equivalent consistent snapshot mechanism. SQLite files must be backed up using a correct SQLite backup/checkpoint procedure, not a live uncoordinated database file copy. Private signing keys are separately protected and explicitly backed up. Published trees may be exported independently; explain that static exports alone do not preserve administrative draft/audit history. Restore to a new root, verify content and schema, reconstruct publication pointers as needed, and test that native clients can use the restored repository. Provide a dry-run integrity check and actionable diagnostics. Recovery never silently trusts missing or corrupted objects.

### S-112 — Lifecycle and failure cases

Tests and docs cover interrupted imports, duplicate uploads, full disk, failed signing, invalid keys, expired metadata, failed generation, crash before/after pointer swap, corrupt catalog/object, unavailable management, unavailable public server, deletion of referenced objects, concurrent operations and restoration. Serving must continue during management shutdown or failure, subject to public data availability and metadata validity. No automatic external fallback or fetching. Fail closed on integrity/trust errors and preserve the last valid publication when possible. A stopped management service cannot refresh expiring metadata; state this operational obligation.

## 13. Resource budgets and scale

### S-120 — Budgets (initial engineering targets)

| Metric | Initial target / test |
|---|---|
| Stripped release executable | < 20 MiB per architecture |
| Idle RSS, management | < 30 MiB per process |
| Idle RSS, serving | < 30 MiB per process |
| Runtime dependencies | 0 separately installed repository/application tools or libraries; hard requirement |
| Large downloads | Streaming; no allocation proportional to artifact size |
| Catalog baseline | 10,000 package/artifact records, multiple channels, deduplication and pagination verified |
| Concurrent downloads | At least 64 simultaneous streams in a local load test, correct hashes and no unbounded memory growth |

Record exact platform, CPU, RAM, filesystem, build profile, test dataset, package sizes and measurement method. Measure RSS after stabilization (e.g. median over 30 seconds), peak RSS during load, binary byte size, upload/publish/download throughput, p50/p95 latencies, storage amplification and GC behavior. Run idle/representative load separately for both server roles. Include a large artifact streaming test (at least 512 MiB) and repeated identical imports. Do not require a specific throughput or p95 until baseline evidence supports a sensible hardware-independent target. Avoid flaky CI timing assertions; correctness and boundedness are mandatory. The size/RSS targets are provisional budgets, not license to weaken crypto, validation or isolation. Exceeding them requires documented cause, attempted optimization and explicit owner disposition before release. Do not silently relax the budgets.

## 14. Compatibility and reference material

### S-130 — Minimum initial support matrix

Use current supported patch releases in each family, recording exact image/VM identifiers, package-manager versions and architecture. Pin fixtures and container image digests where practical. The following is the initial minimum acceptance target, not a claim of existing support:

| Layer | Required coverage |
|---|---|
| Santa server x86_64 | Debian 12/13 and an Enterprise Linux 9 environment; minimal static-runtime smoke test |
| Santa server aarch64 | Native or emulated target execution with a documented method; real functional smoke test |
| APT clients | Debian 12 and 13, Ubuntu 22.04 and 24.04; amd64 plus at least one actual arm64 installation |
| RPM clients | Enterprise Linux 9 and 10 (compatible derivatives acceptable when labeled), a supported Fedora with DNF5, and openSUSE Leap 16 or an owner-approved supported Zypper environment; x86_64 plus at least one actual aarch64 installation |
| Generic clients | CLI verifier and independent OpenPGP verification |
| Static export | At least one ordinary non-Santa HTTP server and a disconnected/local deployment |

RHEL-specific claims require actual RHEL evidence; a derivative test must be labeled as such. SUSE enterprise compatibility is not inferred solely from an openSUSE test. Confirm target availability and exact versions in Phase 0. Do not advertise untested distributions, architectures, key profiles or cryptographic modes. If real targets are inaccessible, report the blocker and obtain owner approval for a matrix amendment rather than substituting a mocked result. Windows is an artifact consumer only in the initial scope.

### S-131 — Protocol references and feasibility candidates

Use primary client behavior and current documentation as the authority. These references are starting points, not proof of library fitness:

- Debian repository format: https://wiki.debian.org/DebianRepository/Format
- Third-party APT repository trust: https://wiki.debian.org/DebianRepository/UseThirdParty
- APT sources and freshness: https://manpages.debian.org/unstable/apt/sources.list.5.en.html
- RPM-MD reference implementation (test oracle only): https://github.com/rpm-software-management/createrepo_c
- RPM client configuration: https://developers.redhat.com/articles/2022/10/07/whats-inside-rpm-repo-file
- OpenPGP: https://www.rfc-editor.org/rfc/rfc9580.html
- OpenPGP interoperability tests: https://sequoia-pgp.gitlab.io/openpgp-interoperability-test-suite/
- Candidate Rust libraries: https://docs.rs/debian-packaging/ ; https://docs.rs/rpm/ ; https://docs.rs/createrepo_rs/ ; https://docs.rs/rpmrepo_metadata/ ; https://docs.rs/pgp/ ; https://docs.rs/sequoia-openpgp/ .

Candidate libraries are NOT mandatory dependencies. Evaluate maintenance, licensing, API completeness, static build behavior, security posture, transitive size, signature verification semantics, compression support and interoperability. Use independent reference tools in CI to generate/verify fixtures. A library advertising format support does not establish correct behavior for the required feature set.

## 15. Implementation phases

Every phase has explicit evidence and acceptance gates. The implementation order may be adjusted for dependency reasons if recorded, without weakening requirements. Maintain one implementation branch and small coherent commits; do not create multiple product specifications.

| Phase | Deliverable | Exit gates |
|---|---|---|
| 0 — Feasibility | Minimal static native APT/RPM prototypes, real signature/import tests, library/license assessment, client matrix and baseline risks | G00–G03 |
| 1 — Foundation | Config, artifact storage, catalog, immutable identities, limits and recovery foundations | G04 |
| 2 — Native backends | APT, RPM, generic metadata and verifiers | G05–G07 |
| 3 — Lifecycle | Drafts, snapshots, promotion, publication, rollback, export/import, GC | G08–G10 |
| 4 — Interfaces | Local/remote REST, CLI, public static serving, role separation | G11–G13 |
| 5 — Security and durability | Adversarial tests, isolation, trust rotation, crash/recovery and fuzzing | G14–G16 |
| 6 — Release readiness | Complete client matrix, budgets, documentation, release/provenance checks | G17–G20 |

Phase 0 is an engineering gate, not a paper exercise. Produce working minimal repositories using the chosen libraries and use real clients to install from them with full verification. If a candidate library fails, evaluate a maintained alternative or a small auditable missing implementation. Do not fall back to external runtime tools. A gap requiring a material contract, license, platform or security change is an owner decision. Stop the blocked workstream and retain evidence; unrelated safe work may continue.

## 16. Acceptance and release gates

### S-140 — Required gates

| ID | Required evidence / pass condition |
|---|---|
| G00 | Repository initialized without overwriting existing owner files; toolchain pinned; dependency/license candidates and owner decisions recorded; scope traceable to this spec |
| G01 | Static Rust prototype creates signed APT repository; real APT installs fixture; independent signature/digest verification; no external runtime subprocess |
| G02 | Static Rust prototype verifies complete trusted RPM signatures, creates signed RPM-MD repository, real DNF and Zypper install; negative signature and payload tamper test; no external runtime subprocess |
| G03 | x86_64 and aarch64 static build/inspection; minimal-root execution; actual crypto/client profile, architecture matrix and dependency/license feasibility recorded |
| G04 | CAS dedup, streaming limits, immutable coordinate collisions, metadata transactions, concurrent imports, schema checks and interrupted import recovery |
| G05 | APT positive/negative fixture suite; dependency/architecture/multiple-version coverage; by-hash, expiry, key scoping, real install/upgrade |
| G06 | RPM positive/negative fixture suite; signed input verification, metadata signature, epoch/noarch/file dependencies, real install/upgrade and native security settings |
| G07 | Generic manifest exact-byte signing and independent verification; corrupted/expired manifest and artifact rejected |
| G08 | Immutable snapshots, revision conflicts, promotion, rollback as fresh publication, deterministic content membership and retry-safe mutations |
| G09 | Publication fault injection before/after commit, concurrent downloads, retained references, static export served independently, verified receiving-side activation |
| G10 | GC plan/apply and race tests; pinned/active/retained/in-flight references preserved; backup and restore validated |
| G11 | Management API schema/contract tests; Unix socket permissions; mTLS positive/negative identity tests; scope denial, malformed requests, no anonymous writes |
| G12 | CLI/API parity, JSON output, exit codes, streaming, remote verification, timeout and operation reconciliation |
| G13 | Anonymous serving with native clients; GET/HEAD/ranges/cache headers; path containment, no management endpoint, no private paths, independent server operation |
| G14 | Threat model coverage; parser fuzz targets; bounded adversarial corpus, malformed archive/XML/control metadata, decompression/oversize limits, authorization and traversal tests |
| G15 | Actual service isolation proof; serving cannot write/read private state or access management; key rotation and trust bootstrap tests; no secret leakage |
| G16 | Disk exhaustion, interrupted operations, tamper detection and recovery; offline operation with no default egress; unsafe code review |
| G17 | Complete declared server/client matrix with actual package-manager commands and exact versions, both architectures, documented limitations and all negative trust tests |
| G18 | Recorded binary/RSS/scale/streaming/concurrency measurements; budget pass or explicit owner disposition for provisional numerical budgets; no security waiver |
| G19 | Formatting, linting, tests, docs, dependency vulnerability/license policy, SBOM, reproducibility assessment, independent review and secrets scan; all mandatory findings resolved |
| G20 | Clean-checkout verified release build, signed checksums/provenance, independent artifact verification and offline install/smoke test; release candidate evidence complete; owner authorizes publication |

### S-141 — Testing rules

Use unit/property tests for parsing and model invariants, integration tests for persistence and API semantics, real package-manager tests for compatibility, fault injection for crash/disk conditions and adversarial tests for security boundaries. Fuzz targets cover DEB/RPM parsing, path normalization, manifest and metadata parsing/validation. Run bounded reproducible fuzz smoke tests in CI and document a longer local/nightly campaign. Record corpus, duration, seed where available and results; fix discovered crashes or unsafe behavior. Use generated synthetic fixtures and isolated test keys. Test fixtures never contain real private signing keys, real tokens or customer data. Test package maintainer scripts/scriptlets may prove that server-side import never executes them, within isolated disposable test systems.

Independently verify expected package metadata and signatures rather than generating and validating every fixture with the same code under test. Negative tests must fail for the intended reason; an unavailable network or unrelated error is not proof of signature rejection. Client security verification may not be disabled to get green tests. Do not treat compilation, emulation-only checks or mocks as a real native-client installation result. Clearly label execution method and environment.

### S-142 — Build and supply-chain quality

Pin Rust toolchain and `Cargo.lock`; choose and document a minimum supported Rust version. Use `cargo fmt --check`, strict Clippy for supported targets/features, tests, rustdoc with warnings treated appropriately, dependency vulnerability/license policy checks and secret scanning. Audit direct and relevant transitive dependencies; reject prohibited licensing once owner chooses the project license. Generate an SBOM per release artifact (SPDX or CycloneDX), SHA-256 checksums and signed release evidence. Assess reproducibility by independently building from the same pinned inputs; require byte-identical unsigned release binaries or an explicit owner-approved, evidence-backed exception to the reproducibility target. Record any nondeterministic signing timestamps separately. Release verification does not require the Santa server to install these build tools.

Require an independent security/code review by a reviewer distinct from the implementing agent where available. Do not claim independent review when only a self-review was performed. Unavailable reviewer, inaccessible matrix targets, unresolved material vulnerabilities or missing signing authority are release blockers. Document actual evidence, commands and results, including unsuccessful tests and remediation. A release must never be published simply because a CI workflow returned green if mandatory acceptance evidence is missing.

## 17. Repository artifacts and owner decisions

### S-150 — Minimal repository structure

```text
santa/
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  README.md
  LICENSE                 # owner-selected; do not invent if absent
  SECURITY.md
  CHANGELOG.md
  STATE.md
  docs/
    SANTA-SPEC-01.md       # this single normative specification
    ACCEPTANCE.md         # traceability and evidence, not another specification
    openapi.yaml          # machine-readable interface contract
  src/                    # or small workspace crates justified by implementation
  tests/
  fuzz/
  packaging/              # service/config examples
  .github/workflows/      # if GitHub is the selected CI host
```

Keep operator instructions in README and concise supporting documents as needed; do not create an ADR hierarchy or a duplicate requirements tree. Acceptance evidence may be linked from `docs/ACCEPTANCE.md` if long. Security disclosure instructions must describe a real available private contact/reporting route, or be explicitly pending owner configuration; never invent a contact address.

### S-151 — Decisions to confirm before release

- Project license and dependency-license policy. If a license is already present, preserve it and verify compatibility; if absent, obtain owner selection before public distribution. Do not infer a particular license.
- Exact supported client patch versions, tested crypto/key profile and selected libraries (Phase 0 evidence).
- Public signing identity, key bootstrap/disclosure channel, release signing method and security contact.
- Numerical budget exceptions, if any, and any changes to the compatibility matrix or requirements.

Other technical defaults in this specification (SQLite, TOML, mTLS, initial limits, phase ordering) are proposed implementation decisions chosen to reduce operational complexity. They may be refined through evidence and explicitly recorded without silently changing a MUST. No production credentials, public release, tag, repository visibility change or remote infrastructure action is authorized by this specification alone.

### S-152 — Definition of done

v0.1.0 is a production-oriented initial release candidate only when G00–G20 have evidence, the source and user-facing contract match this specification, all mandatory security/compatibility requirements pass and owner-controlled decisions are resolved. It must be possible to deploy the same self-contained executable in separate management and serving roles, upload an already-built package, publish a signed repository, install from it using a real native package manager without weakened security, roll back repository content, export a static mirror and recover from an interrupted publication. No external repository tools are necessary at runtime.
