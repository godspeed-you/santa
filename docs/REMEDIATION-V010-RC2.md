# Santa v0.1.0-rc.2 — remediation of the independent review

This document records the remediation of `docs/INDEPENDENT-REVIEW-V010.md`
(kept unchanged as historical evidence). It is written by the implementing
agent; it is **not** an independent approval. G19 stays BLOCKED until an
independent reviewer re-verifies (§14).

## 1. Starting point and reviewed source identity

| Item | Value |
|---|---|
| Branch | `implementation-v010` |
| HEAD at start | `abfa226` (`abfa2264f2b7bd2f…`), as stated in the task |
| Working tree at start | reviewer additions untracked (`docs/INDEPENDENT-REVIEW-V010.md`, `docs/evidence/review/`, `tests/review/`, `tests/review_v010.rs`, `tests/fixtures/review/`) and reviewer edits to `STATE.md`, `docs/ACCEPTANCE.md` |
| Preservation | committed unchanged as `dedc039` before any production change |
| rc.1 binaries | built from `7798997`; x86_64 `da63ece5…865a65`, aarch64 `64c71cf4…0a0c0f` |
| Reviewed code = rc.1 code | confirmed: `git diff 71f6611 7798997 abfa226 -- src Cargo.toml Cargo.lock rust-toolchain.toml scripts/build-release.sh` is empty |

## 2. Finding reconciliation

The review reports MEDIUM 6, LOW 10, INFORMATIONAL 5 (21 findings), 7
release-blocking. The §6 table lists exactly R-01…R-21 with those
severities: MEDIUM = R-01, R-02, R-03, R-04, R-11, R-12; LOW = R-05, R-06,
R-07, R-08, R-09, R-10, R-13, R-14, R-15, R-16, R-18 (11 entries) and
INFORMATIONAL = R-17, R-19, R-20, R-21 (4 entries). **Discrepancy:** the
headline counts (LOW 10 / INFO 5) do not match the table (LOW 11 / INFO 4);
the totals (21) agree. The table is used as authoritative; every finding
below is dispositioned individually regardless of class.

### Baseline reproduction (before any change; `docs/evidence/remediation/`)

| Finding | Reproduction | Result on `abfa226` / rc.1 binary |
|---|---|---|
| R-01 | `review_v010::activation_retains_superseded_generation_after_switch` | FAIL "superseded generation deleted at supersession" (`baseline-review-tests.log`) |
| R-02 | `review_v010::withdrawn_package_signing_key_blocks_membership` | FAIL "artifact signed by a withdrawn package-signing key was admitted" |
| R-03 | `tests/review/availability.sh` (reviewer `mgmt_slowbody.py`, 4 reader slow-body clients) | local `santa status` TIMEOUT after 60 s (`baseline-availability-rc1.log`) |
| R-04 | same harness (reviewer `slow_clients.py`, 4 stalled readers) | fresh `/healthz` TIMEOUT after 20 s |
| R-10 | same harness (idle keep-alive) | closed after 10 s; configured 30 s has no effect |
| R-11 | rc.1 `key generate --profile rsa4096`; RSA key loaded by `manage` | RSA signing key generated and loaded (`baseline-r11-r12.log`); `rsa` reachable via `pgp` |
| R-12 | `scripts/build-release.sh` | mounts the working tree; `--version` prints no source identity |
| R-14 | 40 isolated runs of `e2e::oversized_upload_gets_structured_error` | 29 pass, 11 fail with exit 5 "error writing a body to connection" (`baseline-r14.log`) |
| R-05, R-06, R-07, R-08, R-09 | ignored review tests | all FAIL as described |
| Full suite | `cargo test --locked --features fault-injection` | green in this run (R-14 is intermittent) |

## 3. Remediation summary

All seven release blockers (R-01, R-02, R-03, R-04, R-11, R-12, R-14) are
fixed; every LOW/INFORMATIONAL finding is dispositioned in §7. No product
scope was added; no runtime service or dependency was introduced (one
crate already in the graph, `rsa` 0.9.10, is now also a direct dependency
for reading public-key sizes; `httparse`, already used by hyper, is used by
the CLI). The independent review document is unchanged; its regression
tests run in the default suite with **no** `#[ignore]` left.

Commits (on `implementation-v010`, after the preserved review `dedc039`):

| Commit | Scope |
|---|---|
| `336ebc5` | Baseline reproduction evidence, availability harness |
| `144541d` | R-01, R-08, R-09 retention / activation |
| `7660d77` | R-02, R-19 package-signing trust lifecycle |
| `d280733` | R-03, R-04, R-10 connection management |
| `bde438b` | R-11, R-05, R-06, R-07, R-20 cryptography |
| `bef1c13` | R-14 CLI upload protocol |
| `44035ed` | R-12 provenance; version `0.1.0-rc.2` |
| `baf8d9c` | R-13, R-16 CI, fuzz depth |
| `c4e44a0` | R-15, R-17, R-18, R-21 |
| later | release-candidate evidence and documentation (§12) |

History note: the unpushed remediation commits after `dedc039` were
rewritten once with `git filter-branch` restricted to `dedc039..HEAD` to remove a
local filesystem path that `cargo tree` had written into
`docs/evidence/remediation/baseline-r11-r12.log`; no other content
changed, the preserved review commit and all earlier history are
untouched, and a scan of every reachable object finds no private path.

## 4. Root causes

| Finding | Root cause |
|---|---|
| R-01 | The receiving side had no record of *when* a generation was superseded and used directory mtimes (≈ activation time) for carry-over and cleanup, a second, divergent retention model. |
| R-02 | Trust was evaluated once, at import; membership compared a stored signer string with the repository's creation-time `trusted_keys`, which no API could change. Publication, promotion, rollback and export never re-evaluated trust. |
| R-03 | One connection semaphore was shared by the Unix socket and the remote listener; scope was enforced inside the manager *after* `read_json` had buffered the body; bodies had no deadline; import slots were shared. |
| R-04 | `santa serve` had only a 1 h per-connection deadline and a global semaphore: a client that stops reading held a slot for the full hour. |
| R-10 | `idle_timeout_secs` was defined but never wired. |
| R-11 | An RSA key profile existed and any secret-key type was accepted from `keys_dir`; rPGP signs RSA without blinding, so the advisory justification ("verification only") was false. |
| R-12 | The build mounted the working tree (including untracked files), reused a persistent target volume, and recorded the source only in prose; the binary carried no source identity. |
| R-14 | On an early 413 the server (correctly) did not read the body and closed the connection; hyper's client then reported the body write failure instead of the already-sent response, depending on timing. |

## 5. Findings → changes → regression tests

| Finding | Change (files) | Regression tests |
|---|---|---|
| R-01 | `RetentionPolicy::retain_until` shared by catalog and activation; `.santa-superseded.json` record written before the switch; carry-over/cleanup by record; activation lock and stale-staging cleanup (`src/manager/publish.rs`, `src/manager/export.rs`) | `review_v010::activation_retains_superseded_generation_after_switch`; `remediation_rc2::{consecutive_activations_keep_retained_paths_reachable, receiving_cleanup_respects_supersession_deadline, interrupted_activation_recovers, management_retention_counts_from_supersession}` |
| R-02 | `rpm_authorized`/`unauthorized_members` at draft, snapshot, promote, publish/refresh/rollback, export under the writer lock; `PUT /v1/repositories/{repo}/trusted-keys`; status `package_trust_warnings`; `TrustSet::check_current` (`src/manager/repos.rs`, `publish.rs`, `export.rs`, `mod.rs`, `src/openpgp.rs`, `src/api.rs`, `src/cli.rs`, `docs/openapi.yaml`) | `review_v010::withdrawn_package_signing_key_blocks_membership`; `remediation_rc2::{trust_withdrawal_is_enforced_at_every_boundary, trust_anchor_removed_from_keys_dir_is_enforced_after_restart, revoked_certificate_is_not_currently_trusted, trust_withdrawal_cannot_race_publication}` |
| R-03 | Separate connection registries and import pools per transport; `required_scope` before any body read; JSON body deadline; upload no-progress deadline (`src/api.rs`, `src/conn.rs`) | `availability::{reader_slow_bodies_cannot_lock_out_local_admin, slow_authorized_bodies_are_bounded, unauthorized_and_cancelled_uploads_release_resources}`; reviewer harness `tests/review/availability.sh` |
| R-04 | `conn::Registry`: progress tracking, no-progress write deadline, eviction of the stalest connection under pressure, per-address cap with 503; no total-duration cap for serving (`src/conn.rs`, `src/serve.rs`, `src/limits.rs`) | `availability::{stalled_readers_cannot_monopolize_serving, write_stall_deadline_closes_stalled_transfer, legitimate_downloads_survive_adversarial_clients, per_ip_connection_cap, bounded_fds_and_memory_under_stalled_clients}`; `conn::tests::per_ip_cap_and_eviction`; reviewer harness |
| R-11 | Ed25519-only `SigningKey` (generation and load), `--profile` removed, verification key policy (`src/openpgp.rs`, `src/cli.rs`), `deny.toml`, `.cargo/audit.toml` | `remediation_rc2::unsupported_signing_keys_cannot_be_loaded_or_selected` |
| R-12 | `build.rs`, `scripts/build-release.sh`, `scripts/release-candidate.sh`, `scripts/verify-provenance.sh`, `scripts/sbom.py` | `tests/provenance-negative.sh` |
| R-14 | `Expect: 100-continue` upload, early-response handling (`src/client.rs`); bounded server drain (`src/api.rs`) | `e2e::{oversized_upload_gets_structured_error, rejected_large_upload_is_deterministic}`; loop evidence §6 |
| R-05/06/07/20 | `src/openpgp.rs` | `review_v010::{certify_only_primary_key_cannot_sign, expired_data_signature_is_rejected, rsa_1024_signer_is_rejected}`, `remediation_rc2::detached_data_requires_binary_signatures` |
| R-08/09 | `src/manager/export.rs`, `publish.rs` (`utimensat`) | `review_v010::{activation_rejects_older_publication_than_active, successive_activations_succeed}`, `remediation_rc2::activation_freshness_and_override` |
| R-17 | `src/serve.rs` | `serve::tests::containment_both_modes` |
| R-18 | `src/manager/mod.rs` | `remediation_rc2::trusted_keys_dir_permissions_are_validated` |

## 6. Before/after reproduction evidence (`docs/evidence/remediation/`)

| Finding | Before (`abfa226` / rc.1 binary) | After (remediated code) |
|---|---|---|
| R-01, R-02, R-05…R-09 | 7 review tests FAIL (`baseline-review-tests.log`) | 8/8 review tests pass, none ignored |
| R-03 slow body | local `status` TIMEOUT after 60 s | `exit 0` after 0.0 s (`after-availability.log`); reader POST answered 403 before the body |
| R-03 pre-auth | 8.5 s delay | 0.0 s (separate local capacity) |
| R-04 | victim TIMEOUT after 20 s | victim `200 OK` after 5.0 s (stalest connection reclaimed) |
| R-10 | idle closed at 10 s; 30 s setting had no effect | `idle_timeout_secs` is the no-progress deadline (tested at 2 s); keep-alive idle remains `header_timeout_secs` (10 s), documented |
| R-11 | RSA key generated and loaded (`baseline-r11-r12.log`) | `--profile` rejected (exit 2); RSA/ECDSA/v6 keys refused at load and by `Manager::open` |
| R-14 | 11/40 isolated failures | 100/100 sequential, 80/80 at 8-way concurrency, 30/30 on one CPU with 4 CPU hogs, 30/30 with `ulimit -n 256` (`after-r14.log`) |

## 7. LOW and INFORMATIONAL dispositions

| Finding | Disposition | Notes |
|---|---|---|
| R-05 | FIXED | primary key needs the signing flag |
| R-06 | FIXED | signature expiration enforced |
| R-07 | FIXED | Ed25519 or RSA ≥ 2048 only; documentation aligned |
| R-08 | FIXED | expired metadata refused; older/equal revision needs `--allow-older` |
| R-09 | FIXED | `utimensat` |
| R-10 | FIXED | defined as no-progress deadline; documented |
| R-13 | FIXED (execution BLOCKED, O-07) | workflow updated and pinned; it has still never run on a CI host |
| R-15 | FIXED | reason patterns per case |
| R-16 | FIXED | seed corpus committed, `rpm_extract` target, policy fuzzing |
| R-17 | FIXED | identical rule in both containment modes |
| R-18 | FIXED | ownership/mode validation |
| R-19 | FIXED (attribution); DEFERRED WITH JUSTIFICATION (archive size) | all trusted signers recorded; the RPM-MD `archive` size still comes from the unauthenticated signature header: it is informational, clients verify the package checksum and signature, and no Santa decision depends on it |
| R-20 | FIXED | binary-only detached, text-only cleartext |
| R-21 | FIXED (traceability, unit group); limitation remains | systemd sandbox still validated offline only (no booted systemd) |
| §4.2 global scopes | NOT A FINDING / OWNER DECISION if per-repository scopes are wanted | S-080 defines global scopes; per-repository authorization would be a scope change |

## 8. Dependency advisory assessment

| Advisory | Status | Basis |
|---|---|---|
| RUSTSEC-2023-0071 (`rsa`) | exception kept, **justification corrected** | No RSA private-key operation is reachable: `SigningKey` is the only signing path and accepts only v4 Ed25519 at generation and load (`r11-reachability.txt` lists every private-key call site); RSA is used for public-key verification of external signatures and modulus-size checks; TLS uses ring's RSA, not this crate |
| RUSTSEC-2026-0387 (`crypto-bigint`) | exception kept, justification corrected | Only Ed25519 secret keys are loaded; ECDSA/ECDH/Ed448/X448 signing keys are refused by the verification policy before any curve arithmetic |
| RUSTSEC-2026-0620 (`curve25519-dalek`) | exception kept (was accurate) | AVX-512 backend only on nightly; release toolchain is stable 1.94.0 |

Policies are version-controlled and consistent: `deny.toml` and
`.cargo/audit.toml` ignore exactly these three IDs; `cargo deny check` and
`cargo audit` pass; no other advisories (database of 2026-12-15).

## 9. Security and architectural impact

* No new runtime service, process, network dependency or file format
  outside Santa; one static binary remains.
* Trust: a successful import is now only historical evidence; current
  authorization is re-derived at every boundary. Trust changes and
  publications are serialized by the existing writer lock.
* Availability: management authorization precedes body processing;
  local administration capacity is isolated from remote clients; serving
  reclaims stalled capacity without cutting progressing transfers.
* Cryptography: Santa's private-key operations are Ed25519 only.
* Provenance: binaries carry their source identity; release material is
  machine-verifiable and test-signed (no production identity, O-03).
* New on-disk element: `.santa-superseded.json` inside receiving-side
  generation directories (dot file, never served).

