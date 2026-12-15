# Santa v0.1.0-rc.3 — targeted remediation of the rc.2 re-review

Scope: the findings of `docs/INDEPENDENT-REVIEW-V010-RC2.md` (N-01 to N-05)
and the follow-ups it lists for R-13 and R-21. No product features were
added. Previous records stay unchanged: `docs/INDEPENDENT-REVIEW-V010.md`,
`docs/REMEDIATION-V010-RC2.md`, `docs/INDEPENDENT-REVIEW-V010-RC2.md`.

**Status: implemented and locally verified. Not independently verified.**
G19 stays BLOCKED until an independent reviewer has verified this
remediation (§13). Owner-controlled gates G17 and G20 stay BLOCKED.

## 1. Starting repository identity

| Item | Value |
|---|---|
| Branch | `implementation-v010` (not pushed) |
| HEAD at start | `27ddabef9401d57af0dbdfef0dc60bbd6334b52b1b1e01818380854b8afd4558` (matches the reported `27ddabe`) |
| Object format | `sha256` |
| rc.2 source commit | `39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f` |
| Working tree at start | reviewer changes: modified `STATE.md`, `docs/ACCEPTANCE.md`; untracked `docs/INDEPENDENT-REVIEW-V010-RC2.md`, `docs/evidence/review-rc2/`, `tests/review_rc2.rs`, `tests/fixtures/review-rc2/`, `tests/review/{client_503.sh,hold_count.py,mgmt_bodies.py,native_clients_rc2.sh,trickle_clients.py}` |
| Private-context check of the reviewer material | no host paths, user names or unrelated project names before committing |

## 2. Preserved independent review

The reviewer's material was committed unchanged, separately and before any
other change, as `acf66960fa5f2f70c62ce7759cd90fcb31782d085321bd6215ba88af274b8649`
("Preserve independent re-review of v0.1.0-rc.2 (as delivered)").
`docs/INDEPENDENT-REVIEW-V010-RC2.md` md5 `53e81d80274777d8161a795e96f839bb`
is identical at HEAD. Since then, the only change to the reviewer's files is
the removal of the single `#[ignore = "N-01: …"]` line in
`tests/review_rc2.rs` (`git diff acf6696 HEAD -- tests/review_rc2.rs`); the
assertions are untouched.

Baseline before any production change (commit `bcde0d2`,
`docs/evidence/remediation-rc3/`):

| Finding | Reproduction | Result on unchanged code / rc.2 binary |
|---|---|---|
| N-01 | `tests/review_rc2.rs::revoked_signing_subkey_blocks_previously_imported_rpm` (`--include-ignored`) | FAIL "RPM signed by a revoked signing subkey was admitted to a draft" (`baseline-review-rc2-tests.log`) |
| N-02 | `tests/saturation.sh` with the reviewer's `trickle_clients.py`: 128 connections from 4 addresses at ≈ 32 KiB/s each, 6 concurrent victims, default limits | victims refused after 10, 20, 30, 40, 50, 60 s (`baseline-n02-saturation-rc2.log`), identical to the review |

Commits of this remediation (all on `implementation-v010`, unpushed):

| Commit | Content |
|---|---|
| `acf6696` | preserved re-review |
| `bcde0d2` | baseline reproductions (N-01, N-02) and `tests/saturation.sh` |
| `96f7c94` | N-01, N-05: signer trust lifecycle |
| `33f7173` | N-02, N-03: bounded admission; `/proc` requirement |
| `e961771` | N-04: digest-pinned images |
| `387a5c8` | version 0.1.0-rc.3, gate runner, `trust_material` fuzz target — **rc.3 source commit** |
| later | evidence, documentation, `STATE.md`, `.gitleaksignore` only (§11) |

## 3. N-01 — root cause and remediation

**Root cause.** Two independent defects combined:

1. *Signer identity was incomplete.* `TrustSet::verify_typed` returned
   only the primary fingerprint of the certificate whose key verified, and
   `src/backend/rpm.rs` stored only that (`signers`). The identity of the
   key that actually made the signature (typically a signing subkey under a
   certify-only primary key) was lost.
2. *Current trust was evaluated for the primary key only.*
   `TrustSet::check_current` checked `check_primary_usable` (primary
   revocation and expiry). A revoked or expired signing subkey was therefore
   invisible after import.

A third, related gap was found while reviewing certificate handling:
`TrustSet::add_certs` kept the **first** copy of a certificate and silently
dropped later copies with the same fingerprint, so an updated certificate
carrying a revocation next to an older copy could be ignored depending on
file order, and replacing a certificate by an older copy (or restoring one
from a backup) resurrected a revoked key.

**Remediation** (`96f7c94`):

* `src/openpgp.rs`
  * `SignerIdentity { primary, key, signature_created }` is the result of
    a successful verification (`verify_signature_identity`). Both
    fingerprints come from the key that verified, never from issuer hints.
  * `TrustSet::check_current_key(id, now)` re-evaluates exactly that key:
    certificate loaded; primary key unrevoked and unexpired; for a subkey:
    still part of the certificate, valid binding, signing flag, algorithm
    policy, not revoked, not expired; for the primary key: signing flag and
    algorithm policy. All checks use rPGP's signature verification; no
    cryptography is implemented in Santa.
  * `add_certs` merges copies of one certificate (`merge_cert`: signatures,
    user IDs and subkeys are only added) and re-verifies the merged bindings.
  * `revocations()` / `apply_revocation()` extract and re-attach verified
    revocation signature packets.
* `src/catalog.rs`: schema v2, table `key_revocations` (never deleted;
  migration with automatic v1 backup).
* `src/manager/trust.rs` (new): at startup, recorded revocations are
  re-applied to the loaded certificates (audit `trust.revocation_reapplied`)
  and new ones recorded (audit `trust.revocation_recorded`); RPM records
  without key identity are re-verified from the stored header (audit
  `artifact.signers_reverified`) or stay incomplete.
* `src/backend/rpm.rs`: `header_signers` collects all verified identities
  (`signer_keys`); `verify_header_signers` re-verifies a stored object's
  header signatures without reading the payload.
* `src/manager/repos.rs`: `rpm_authorized` requires per-key evidence and
  evaluates `check_current_key` for each recorded identity whose
  certificate is in the repository's `trusted_keys`; incomplete evidence
  is refused (`signer_evidence_incomplete`). Used unchanged at every
  boundary of rc.2: draft, snapshot, promotion, publication, refresh,
  rollback, export, status warnings.
* `src/manager/artifacts.rs`: artifact view shows per-key current
  usability; re-import of identical RPM bytes adds identities that verify
  now (N-05).

## 4. Signer identity and trust-policy semantics

| Question | rc.3 behaviour |
|---|---|
| What is recorded at import? | For every header signature that verifies: primary certificate fingerprint, fingerprint of the signing key, signature creation time. The import verification record is never rewritten. |
| What authorizes new use (draft, snapshot, promote, publish, refresh, rollback, export)? | At least one recorded identity whose certificate is in the repository's `trusted_keys`, is loaded from `trusted_keys_dir`, has a usable primary key, and whose signing key is currently usable (binding, signing flag, policy, not revoked, not expired). Evaluated at the time of the operation, under the writer lock. |
| Signature creation time vs. revocation | Any verified revocation of the signing key or its primary key withdraws authorization for every signature by that key, regardless of signature time and revocation reason. Santa deliberately does not apply the OpenPGP "soft revocation" rule (signatures before a *superseded*/*retired* revocation stay valid) to new publication. |
| Expiry | Evaluated at the time of the operation. A key that has expired since signing authorizes nothing new until its expiry is extended. |
| Sibling subkeys | Revoking one subkey does not affect signatures by other valid subkeys of the same certificate. |
| Records without key identity (written by rc.1/rc.2) | Re-verified from the stored bytes at startup against the loaded certificates; if that fails they are refused (`signer_evidence_incomplete`). Never inferred. |
| A key trusted only after import (N-05) | Not recorded automatically (fail-closed: the package is not authorized through that key). Re-import of the identical bytes verifies again and *adds* the identity. Re-import cannot remove identities or bypass current trust, because authorization is still evaluated per key at every boundary. |
| Certificate updates | Copies are merged; revocations once seen are persisted and re-applied; an older copy cannot resurrect a revoked key. Revocation is permanent. |
| Key rotation | Add the new key (subkey or certificate) and restart; for a new certificate also `set-trusted-keys`. Old-key packages stay authorized until that key is revoked, expires or is withdrawn. |
| Repository-scoped withdrawal | `set-trusted-keys` (administrator, audited) takes effect immediately; serialized with publication by the writer lock. |
| Trust changes vs. publication | Certificate material changes only at startup (exclusive root lock); repository-scoped changes are serialized with publication (`trust_updates_cannot_race_publication_of_subkey_signed_packages`). |

**Existing publications and S-062.** Published generations are never
rewritten; superseded generations stay reachable for the retention window
(at least `retention.min_days` and validity + client grace). Santa does not
shorten retention on compromise: doing so would break clients in the middle
of an update and would violate S-062. Status reports the affected current
publications (`package_trust_warnings`); the operator publishes a
generation without the affected packages. Taking the serving tree offline
earlier is an explicit operational decision outside Santa's guarantees
(`docs/OPERATIONS.md` §9a). Revocation cannot reach packages already
downloaded, installed, mirrored or exported, nor clients' own keyrings. No
irreconcilable normative conflict was found.

## 5. N-02 — root cause and remediation

**Root cause.** `santa serve` (and both management listeners) called
`Registry::admit(…).await` inline in the accept loop, waiting up to
`header_timeout_secs` (10 s) for a slot. While one connection waited, no
other connection was accepted, so concurrent new clients were refused one
after another (10, 20, 30 … s). The per-address cap compared exact
addresses, so one IPv6 /64 provided unlimited "addresses".

**Remediation** (`33f7173`, `src/conn.rs`, `src/serve.rs`, `src/api.rs`,
`src/limits.rs`):

* `Registry::try_admit` never waits. It returns *Ready* (slot free),
  *Refused* (per-address cap reached, or wait queue full → immediate `503`),
  or *Wait* (a place in a bounded queue, `max_pending_connections`,
  default 64). A waiter is resolved by its own task within
  `admission_wait_secs` (default 10 s), reclaiming stalled connections
  meanwhile; it then gets a slot or `503`. Waits are independent; the
  accept loop continues immediately.
* Resource bounds: at most `max_connections` serving connections (each a
  socket and at most one open file) plus `max_pending_connections` waiting
  sockets; waiter tasks are bounded by the queue; queue places and slots
  are released on drop, including cancellation and disconnect.
* Per-address accounting counts admitted and waiting connections; IPv6 by
  /64 prefix; IPv4-mapped IPv6 as IPv4.
* Accept errors (e.g. `EMFILE`) back off for 50 ms instead of spinning.
* Unchanged: defaults of 128 slots and 32 per address; no-progress write
  deadline; eviction of the stalest non-progressing connection; no
  minimum download speed; no total-duration limit for serving.

**After (rc.3 code):**

| Run | Binary | Victims (6 concurrent, default limits) |
|---|---|---|
| rc.2 baseline (`remediation-rc3/baseline-n02-saturation-rc2.log`) | `52e03795…` | 503 after **10, 20, 30, 40, 50, 60 s** |
| rc.3 (`rc3/saturation.log`) | `c93e2172…` | 503 after **10.0 s each** (all six) |

The attacker connections (128, from 4 addresses, ≈ 4 MiB/s in total) keep
all slots in both runs: they make progress and are, by design, not cut
(§6). The reviewer's original R-04 reproduction on the rc.3 binary still
yields `200 OK` after 5.0 s; local administration under reader slow-body
and pre-auth holders answers in 0.0 s (`rc3/availability-review.log`).

## 6. Remaining inherent availability limitations

* Finite capacity: connections that keep making progress — however slowly —
  are legitimate by design and never cut, so enough of them (for example
  128 connections from four addresses or four IPv6 /64 prefixes at about
  32 KiB/s each, ≈ 4 MiB/s in total) hold every slot. New clients then get a
  bounded, predictable `503` after `admission_wait_secs` instead of a
  growing delay. This is documented in `docs/OPERATIONS.md` §11 and is
  **not** treated as accepted: the residual risk remains an owner decision
  (O-11).
* The per-address cap is not a complete denial-of-service defense; no
  reputation, banning or external infrastructure was added.
* `Retry-After` does not guarantee recovery by package managers (§7, N-02
  package-manager behaviour).
* Behind a reverse proxy all clients share the proxy's address; the cap must
  be disabled there (`max_connections_per_ip = 0`) and enforced in the
  proxy.

**Package-manager behaviour** (`tests/clients/overload.sh`, digest-pinned
fedora:43 / debian:12, verification enabled, 5 runs per configuration):

| Configuration (rc.3 binary, `rc3/overload.log`) | dnf5 5.2.18 (fedora:43): makecache + install with dependency | 503 seen by dnf5 | APT 2.6.2 (debian:12): update + install | 503 seen by APT |
|---|---|---|---|---|
| A defaults (128 / 32 per address / 64 waiting / 10 s) | 5 / 5 succeeded | 0 | 5 / 5 succeeded | 0 |
| B `max_connections_per_ip = 1` | 5 / 5 succeeded | 6 (retried) | 5 / 5 succeeded | 0 |
| C `max_connections = 1`, per-address off (requests wait) | 5 / 5 succeeded | 0 | 5 / 5 succeeded | 0 |
| D as C, `max_pending_connections = 0` (immediate 503) | 5 / 5 succeeded | 5 (retried) | 5 / 5 succeeded | 0 |
| Reviewer's unchanged `tests/review/client_503.sh` (per-address 1), 5 runs | 5 / 5 succeeded | 5 | 5 / 5 succeeded | 0 |
| Same reviewer procedure against the **rc.2** binary, 5 runs (`remediation-rc3/overload-reviewer-procedure-rc2.log`) | 5 / 5 succeeded | 6 | 5 / 5 succeeded | 0 |

Assessment:
* **The reviewer's dnf5 failure (install rc=1 after 503s on
  `repomd.xml.asc` and packages, `review-rc2/client-503.log`) was not
  reproduced** on this host in 35 dnf5 runs with refusals (rc.2 and rc.3).
  The refused requests here were mostly package downloads, which dnf5
  retried; a refused `repomd.xml.asc` makes dnf5 fail closed ("Signing key
  not found"). The behaviour is timing dependent, so a successful retry is
  **not** guaranteed and Santa does not claim it.
* With bounded waiting (C), a saturated single-slot server served both
  clients without any 503: waiting instead of immediate refusal is what
  helps package managers. Immediate refusal (D) produced 503s that dnf5
  had to retry.
* APT opened one connection at a time and never hit a refusal.
* Verification was never weakened: every run used `gpgcheck=1`,
  `repo_gpgcheck=1` and `Signed-By`.

## 7. Disposition of N-03 to N-05 and deferred findings

| Finding | Disposition | Basis |
|---|---|---|
| N-03 (INFO) `/proc/self/fd` dependency | **FIXED (documented, fail-closed at startup)** | In `openat2` mode `santa serve` checks at startup that `/proc/self/fd` resolves the published root (`check_fd_resolution`) and refuses to start with `containment_unverifiable` instead of answering every request with 404. No additional fallback was introduced. Requirement documented in `docs/OPERATIONS.md` §2. Unit test `serve::tests::fd_resolution_is_required_in_openat2_mode`. |
| N-04 (LOW) evidence process | **FIXED** | Every acceptance and verification image is pinned by digest (`tests/images.lock`, `tests/lib/images.sh`; scripts refuse unpinned names); matrix logs record readable name, image reference, platform, native/emulated execution and the full binary digest; `opensuse/leap:16.0` is pinned to `4aabe811…` (rc.2 used `d6beaafc…`). `tests/run-gates.sh` runs the static gates and five suite runs in a fresh clone at the exact RC commit and writes raw, unfiltered logs into a new directory, refusing to overwrite. Earlier evidence is not modified. Filtered or corrected material is labeled (§9). The history rewrite of rc.2 remains unverifiable; no history was rewritten in rc.3. |
| N-05 (INFO) signer recording | **FIXED with N-01** | Records hold all verified identities; incomplete records are re-verified or refused; re-import adds identities. Remaining limitation: a key that becomes trusted later is not recorded until the bytes are re-imported — this fails closed and cannot bypass current trust (authorization is per key, at every boundary). |
| R-19 archive size | **DEFERRED (unchanged)** | No new evidence contradicts the rc.2 justification (informational field, no Santa decision depends on it). |
| R-13 CI | Implementation unchanged since rc.2 apart from the image pins; **hosted execution not performed** (O-07). No CI result is claimed. |
| R-21 systemd | Unit definitions validated offline (`tests/isolation.sh`); **booted-systemd sandbox not verified** (no root, no booted systemd in the test environment). No result is claimed. |

## 8. Regression tests and actual results

New and enabled tests:

| Test | Covers |
|---|---|
| `review_rc2::revoked_signing_subkey_blocks_previously_imported_rpm` | the reviewer's N-01 test, now un-ignored, assertions unchanged |
| `remediation_rc3::signer_identity_names_the_actual_signing_key` | (1) trusted primary-key signer, (2) trusted subkey signers; exact key recorded |
| `remediation_rc3::subkey_revocation_after_import_is_enforced_at_every_boundary` | (3) subkey revocation after import, (5) existing drafts and snapshots, (6) draft, snapshot, promotion, publication, refresh, rollback, export, status, (7) sibling subkey unaffected, history unchanged |
| `remediation_rc3::primary_revocation_after_import_withdraws_all_its_keys` | (4) primary revocation after import; import refused |
| `remediation_rc3::stale_certificate_material_cannot_resurrect_a_revoked_key` | (8) stale copy after revocation, both copies in both load orders, audit records |
| `remediation_rc3::certificate_copies_are_merged_not_replaced` | merging, foreign key, certify-only primary |
| `remediation_rc3::incomplete_signer_evidence_is_reverified_or_refused` | (9) legacy records: re-verified / refused / refused after revocation |
| `remediation_rc3::reimport_extends_signer_evidence` | N-05 |
| `remediation_rc3::trust_updates_cannot_race_publication_of_subkey_signed_packages` | (10) concurrency |
| `catalog::tests::migrates_v1_catalog_to_v2_with_backup` | schema migration |
| `conn::tests::ipv6_peers_are_aggregated_by_64`, `conn::tests::bounded_independent_waiting` | N-02 admission model |
| `availability::concurrent_admission_waits_do_not_accumulate`, `full_wait_queue_refuses_immediately`, `waiting_client_receives_freed_slot` | N-02 against the real binary |
| `serve::tests::fd_resolution_is_required_in_openat2_mode` | N-03 |

The RPM fixtures for these tests (`tests/fixtures/rc3/`) were generated
independently of Santa with GnuPG 2.4.4 and rpmsign 4.18.2
(`build-fixtures.sh`; secret keys discarded).

Actual results at the rc.3 source commit (fresh clone, `rc3/suite-*.log`):
five consecutive complete runs of `cargo test --locked --features
fault-injection`, each **122 passed, 0 failed, 0 ignored** (rc.2: 105). No
security regression test is ignored. Before committing the code, the same
suite was green in the working tree, and the reviewer's N-01 test failed on
the unchanged code (`remediation-rc3/baseline-review-rc2-tests.log`).

Targeted fuzzing at the RC commit (`remediation-rc3/fuzz-targeted.log`,
path-redacted raw output in `fuzz-raw/`): `trust_material` (new; merging,
revocation records, per-key trust) 600 s / 1,506,434 runs; `rpm_extract`
300 s / 660,512; `rpm_parse` 300 s / 2,523,914; `manifest_inventory`
300 s / 1,344,329; `serve_path` 120 s / 5,768,288. **No crash, leak,
timeout or OOM.**

## 9. Gate status (rc.3)

Every gate below was run for rc.3 (`docs/evidence/rc3/gates-status.txt`:
all 29 gate steps exit 0). No rc.2 result is reused.

| Gate | Status | rc.3 basis |
|---|---|---|
| G00 | PASS | review material preserved (`acf6696`); toolchain/lock pinned; `cargo deny` ok |
| G01, G02 | PASS | client matrix on rc.3 binaries |
| G03 | PASS (aarch64 **emulated**) | static ELF, offline smoke, aarch64 smoke, aarch64 server matrix |
| G04 | PASS | suite ×5 at the RC commit, 122/0/0 |
| G05 | PASS (arm64 emulated) | matrix: Debian 12 server 142/0, AlmaLinux 9 53/0, Debian 13 37/0, emulated arm64 clients 88/0, emulated aarch64 server 37/0 |
| G06 | PASS **locally** (N-01 fix awaits independent verification) | matrix (RPM clients) + `remediation_rc3`, `review_rc2` |
| G07 | PASS | suite, offline `santa verify`, aarch64 `gpgv` |
| G08–G12 | PASS | suite (incl. trust boundaries, schema migration, CLI) |
| G13 | PASS locally; residual O-11 (owner) | suite, `tests/availability.rs`, reviewer harness, `saturation.log`, `overload.log` |
| G14 | PASS | targeted fuzzing (§8), negative tests |
| G15 | PASS (identity separation); booted systemd not verified | `isolation.log` 23/0 |
| G16 | PASS | `diskfull.log` 10/0, crash tests |
| G17 | **BLOCKED** (owner) | arm64 emulated (O-09); RHEL/SLES proper not tested (O-06) |
| G18 | PASS (budgets met) | `perf.log`, `serve-ab.log` (§10) |
| G19 | **BLOCKED** | fmt, clippy, rustdoc, deny, audit, gitleaks (37 commits, no leaks), private-context scan (0 hits), SBOM and provenance PASS; **independent re-verification of rc.3 outstanding**; hosted CI never executed (O-07) |
| G20 | **BLOCKED** (owner) | reproducible double build, provenance and its negative tests, test-signed checksums PASS; production signing (O-03), publication authorization (O-08) |

## 10. Performance and resource comparison

Same host and scripts as rc.2. rc.3 values: `rc3/perf.log`; rc.2 values:
`rc2/perf.log`, except the A/B row, where both binaries were measured
alternately in the same run (`rc3/serve-ab.log`, rc.2 binary `52e03795…`).

| Metric | Budget | rc.2 | rc.3 | Change |
|---|---|---|---|---|
| Binary x86_64 / aarch64 | < 20 MiB | 7,798,544 / 6,737,024 B | 7,991,056 / 6,933,632 B | +192,512 B (+2.5 %) / +196,608 B (+2.9 %) |
| Idle RSS manage (30 s median) | < 30 MiB | 5,144 KiB | 5,104 KiB | none |
| Idle RSS serve (30 s median) | < 30 MiB | 2,996 KiB | 2,984 KiB | none |
| Manage peak (10k publish + 512 MiB) | — | 33,288 KiB | 33,268 KiB | none |
| 10,000 imports | — | 46.3 s, p95 7.99 ms | 38.8 s, p95 6.54 ms | within variation |
| Publish 10,000 members | — | 17.0 s | 13.3 s | within variation |
| 512 MiB streamed import | — | 72.2 MiB/s | 69.9 MiB/s | within variation |
| 64 × 512 MiB, A/B on one tree, 3 rounds each (per-address cap off) | correct, bounded | rc.2 228.7 / 210.3 / 208.5 MiB/s (median 210.3), serve peak 16.9–17.2 MiB | rc.3 214.4 / 209.3 / 224.4 MiB/s (median 214.4), serve peak 17.9–18.5 MiB | throughput unchanged; ≈ +1 MiB serve peak |
| 64 × 512 MiB from one address, default limits | — | 32 served, 32 refused | 32 served, 32 refused (immediately, cap counts waiting), 0 errors | as designed |
| 128 small downloads | correct | p95 0.02 s | p95 0.01 s | none |

All budgets are met. The binary grew by about 190 KiB (trust lifecycle,
admission queue). No material regression was found; no new performance
targets were introduced.

## 11. Release artifact identity and provenance

| Item | Value |
|---|---|
| Version | `0.1.0-rc.3` |
| Source commit | `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808` |
| Tree | `87550af2711ad9e848405bd896519efc7a7e455e19722edac2c238b2f289a2e6` |
| `git archive` / `Cargo.lock` sha256 | `63fd623c2ca1d4cfc584d29ff37401d6a0180f022a43777e12063fafaca48f74` / `a3041f8b45976759351bf11b9b94ef8e5255c82dcda0adb2de6393248d8c2137` |
| `santa-0.1.0-rc.3-x86_64-linux-musl` | sha256 `c93e21723e5041e7d5889b9afc1f8334869f2035c05800cfd6ff9e0ced584839`, 7,991,056 B, static-pie |
| `santa-0.1.0-rc.3-aarch64-linux-musl` | sha256 `8af6a6c29ce29c70d0fcc722cc171520f4b2476549ecc404723c1838159c7e3c`, 6,933,632 B, static |
| `provenance.json` | sha256 `78a730948cebc64412750b74c987bbcd9dbe61398a453832ab0656a3f2e26618` |
| SBOMs (SPDX 2.3) | x86_64 `2050e935476da8ca99cf311b914877e5ed7f04d6d4cd81a8b53370ceb1967a93`, aarch64 `0c791d5cd63f9a828458010cfec14c9dec3e5900e6212e3970e8aa7d2a5b8591` |
| Build | `scripts/release-candidate.sh`: two independent `git clone --no-local` checkouts, `git archive` input, fresh target volumes, digest-pinned builder images, rustc 1.94.0 |
| Reproducibility | both architectures **byte-identical** across the two builds |
| Embedded identity | `santa 0.1.0-rc.3 (source commit 387a5c8…, tree 87550af…)` in `--version`, `/v1/version` and every artifact |
| Signature | `SHA256SUMS.asc` by an ephemeral **RC test key** `31346E4B5A3236510F8B2F84DAF37E7B28353BE0` (private key discarded). **Test signature only; no production authenticity is claimed.** |
| Verification | `verify-provenance.sh` (sqv in a digest-pinned `debian:13`, `--network none`): VERIFY OK; `provenance-negative.sh`: 5 / 5 manipulations rejected |
| Evidence | `docs/evidence/rc3/artifacts/` (provenance, build-info, SBOMs, SHA256SUMS, signature, test key); raw build log `remediation-rc3/release-candidate-raw.log` (unfiltered) |

## 12. Remaining owner decisions

| ID | Decision |
|---|---|
| G19 / O-05 | Independent verification of this remediation (§13) |
| O-11 | Residual serving-capacity risk: progressing clients from a few addresses can hold all slots (now with bounded, predictable refusal). Accept with the documented sizing guidance, or require further measures. Not accepted by this remediation |
| O-10 | Default `max_connections_per_ip` = 32 (NAT and proxy trade-off; measured in §6) |
| O-03 / G20 | Production signing identity and key distribution |
| O-08 / G20 | Authorization to merge, tag, push and publish |
| O-07 | Hosted CI execution |
| O-09 / G17 | Native arm64 evidence or acceptance of emulation |
| O-06 | RHEL / SLES proper vs. labeled derivatives |
| O-04 | Security contact |
| Compatibility | The catalog schema is now v2; an rc.2 binary refuses an rc.3 catalog (`catalog_too_new`). Downgrade requires the automatic pre-migration backup (`private/backups/catalog-v1-*.sqlite3`). Acceptable for a release candidate; confirm |

## 13. Independent re-review handoff

See `docs/REVIEW-HANDOFF.md` (focused on N-01 to N-05, the changed code and
the preserved properties). Exact source and artifacts: §11.
