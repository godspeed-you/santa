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
| `0e357fa` | offline smoke test, five consecutive suite runs |
| `1ec62c5` | targeted fuzzing evidence |
| `39e09b9` | `release-candidate.sh` output-path fix — **rc.2 source commit** |
| after `39e09b9` | rc.2 evidence, perf harness fixes (`tests/perf/`, `examples/loadgen.rs`), documentation (§10–§14) |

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

## 10. Compatibility and performance compared with rc.1

Compatibility (same matrix, same images by digest, rc.2 binaries, logs in
`docs/evidence/rc2/`):

| Run | rc.1 PASS / FAIL | rc.2 PASS / FAIL |
|---|---|---|
| Server Debian 12, 8 clients (x86_64) | 142 / 0 | 142 / 0 |
| Server AlmaLinux 9 (EL9 derivative), 3 clients | 53 / 0 | 53 / 0 |
| Server Debian 13, 2 clients | 37 / 0 | 37 / 0 |
| Server Debian 12, 5 **emulated** arm64 clients | 88 / 0 | 88 / 0 |
| **Emulated** aarch64 server + 2 emulated arm64 clients | 37 / 0 | 37 / 0 |
| Static export (nginx) + receiving-side activation | 24 / 0 | 24 / 0 |
| Isolation (as the serving identity) | 23 / 0 | 23 / 0 |
| Disk exhaustion | 10 / 0 | 10 / 0 |

(PASS counts include the two server-side import refusals per matrix run.)

Interface changes visible to operators (all documented in
`docs/OPERATIONS.md`): `santa key generate --profile` is removed (Ed25519
only); existing RSA/ECDSA signing keys in `keys_dir` now make `santa
manage` refuse to start (`unsupported_signing_key`); `santa activate` gains
`--client-grace-hours` and `--allow-older` and refuses expired or older
bundles by default; `trusted_keys_dir` must be owned by root or the
management user and not group/world-writable; new `PUT
/v1/repositories/{repo}/trusted-keys` and `santa repo set-trusted-keys`;
status gains `package_trust_warnings`; new limits `max_connections_per_ip`,
`evict_idle_secs`, `body_timeout_secs`; `idle_timeout_secs` is now the
no-progress deadline; `request_timeout_secs` applies to management only;
the CLI sends uploads with `Expect: 100-continue`. Catalog schema
unchanged.

Performance: see the table below (`docs/evidence/rc2/perf.log`, same
script and host as rc.1).

| Metric (same host, release binaries) | rc.1 | rc.2 | Change |
|---|---|---|---|
| Binary x86_64 / aarch64 | 7,687,952 / 6,671,488 B | 7,798,544 / 6,737,024 B | +110,592 B (+1.4 %) / +65,536 B (+1.0 %); budget < 20 MiB |
| Idle RSS manage (30 s median) | 4,592 KiB | 5,192 / 5,144 KiB (two runs) | +0.6 MiB; budget < 30 MiB |
| Idle RSS serve (30 s median) | 2,760 KiB | 3,044 / 2,996 KiB | +0.3 MiB; budget < 30 MiB |
| 10,000 imports (socket) | 44.3 s, p95 8.45 ms | 41.1 / 46.3 s, p95 7.35 / 7.99 ms | within run-to-run variation |
| Publish 10,000 members | 16.2 s | 12.5 / 17.0 s | within variation |
| 512 MiB streamed import | 66 MiB/s, manage peak 30.4 MiB | 70.6 / 72.2 MiB/s, peak 31.1 / 31.0 MiB | none |
| Manage peak (all perf steps) | 32,816 KiB | 33,388 / 33,288 KiB | +0.5 MiB |
| 3 identical 512 MiB imports | dedup (object store unchanged) | dedup: apparent size 524,522 → 524,522 KiB | measurement corrected (below) |
| 64 × 512 MiB downloads, A/B on one tree, 3 rounds each (`serve-ab.log`) | 209.2 / 220.3 / 219.2 MiB/s (median 219.2), serve peak 13.4–16.1 MiB | 202.5 / 225.2 / 203.4 MiB/s (median 203.4), serve peak 18.3–19.0 MiB | throughput −7 % at the median, ranges overlap (n = 3); peak RSS ≈ +3 MiB from per-connection progress state |
| 64 × 512 MiB from **one address, default limits** | all 64 served | 32 served, 32 refused with 503 + `Retry-After`, 0 errors | intended per-address cap (R-04); see owner decision in §13 |
| 128 small downloads | all correct, p95 0.01 s | all correct, p95 0.02 s (cap disabled) | none |

Two harness defects were found and fixed while measuring rc.2, without
weakening any check: (1) `tests/perf/perf.sh` reported success although the
load generator had panicked (the first rc.2 perf run, in which every
stream beyond the 32nd from 127.0.0.1 was refused, ended with rc=0). The
load generator now classifies each stream (completed / refused 503 / error)
and exits non-zero on any error or unexpected refusal, and `perf.sh` stops
on that. (2) The dedup check compared `du` block usage, which lags behind
writes on ZFS (the first rc.2 run showed 282,011 → 583,243 KiB although no
object was added); it now compares the apparent size after `sync`. The
download comparison with rc.1 disables the per-address cap because the
load generator simulates 64 or 128 distinct clients from one address. The
default-limit result is reported separately above.

## 11. Gate status (rc.2, evidence from this candidate only)

All gates were re-run for rc.2; no rc.1 result is reused. Detail and
log references: `docs/ACCEPTANCE.md` §Gate status.

| Gate | rc.1 | rc.2 | rc.2 basis |
|---|---|---|---|
| G00 | PASS | PASS | toolchain/lock pinned, `cargo deny`, review preserved unchanged |
| G01, G02 | PASS (*spike*) | PASS | re-proven by the rc.2 client matrix |
| G03 | PASS (aarch64 emulated) | PASS (aarch64 emulated) | static ELF, `FROM scratch`, offline smoke, aarch64 smoke and server matrix |
| G04 | PASS | PASS | suite ×5: 105 / 0 / 0 |
| G05, G06 | PASS (arm64 emulated) | PASS (arm64 emulated) | 5 matrix runs, 357 PASS / 0 FAIL |
| G07 | PASS | PASS | offline `santa verify`, `gpgv`, binary-only detached signatures |
| G08–G12 | PASS | PASS | suite incl. 22 new tests and the 8 review tests (7 of them failed on rc.1) |
| G13 | PASS | PASS | suite, `tests/availability.rs`, reviewer harness on the rc.2 binary |
| G14 | PASS | PASS | targeted fuzzing 1,080 s, 0 crashes; negative tests |
| G15 | PASS | PASS | isolation 23 / 0 on the rc.2 binary |
| G16 | PASS | PASS | disk full 10 / 0; crash tests; unsafe inventory |
| G17 | BLOCKED | **BLOCKED** | owner disposition of emulated arm64 evidence (O-09) |
| G18 | PASS | PASS | budgets met (§10) |
| G19 | BLOCKED | **BLOCKED** | independent re-review of rc.2 outstanding (owner decision 8); CI not executed (O-07) |
| G20 | BLOCKED | **BLOCKED** | production signing (O-03), publication authorization (O-08) |

New tests in rc.2: 12 in `tests/remediation_rc2.rs`, 8 in
`tests/availability.rs`, `e2e::rejected_large_upload_is_deterministic` and
`conn::tests::per_ip_cap_and_eviction` (22); the 8 review tests in
`tests/review_v010.rs` now run un-ignored. Total 105 (`cargo test --locked
--features fault-injection -- --list`).

## 12. Release artifact provenance

| Item | Value |
|---|---|
| Source commit / tree | `39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f` / `ae7482620e8548cf0e424a66c0c7d79b3cf3f55ae5453e9f35e3110b99476256` |
| `git archive` / `Cargo.lock` sha256 | `30f23ff64e566819fa5efe8fa1c5accca5c1f2b34636cb10e1b9c5e91b1e91b2` / `9387f35d6accbcd1e8d5a52c83f7c632e8b432d0bbbd8fc23d37737b7882eedd` |
| x86_64 binary | `santa-0.1.0-rc.2-x86_64-linux-musl`, sha256 `52e03795d7658198c5ba9adcadb151937d7c73e1be956d635191573b124c43e1`, 7,798,544 B |
| aarch64 binary | `santa-0.1.0-rc.2-aarch64-linux-musl`, sha256 `5c53d28ba9ca260db93424cfd40833cb49c5d9c35b43713cb15998bff0befbc6`, 6,737,024 B |
| `provenance.json` | sha256 `9cb7ca435473879b77d099f4154f9ee866d933671025e38c6e0b58e605960e09` |
| SBOMs (SPDX 2.3, 178 packages) | x86_64 `ea24b94fa3f1f0f06cad64fde9be02bab2da2e6b2ca6f46fb193914da366475e`, aarch64 `e93e9488b9e305ca248ed0cb471d08ba54cec120dab7ab9c3a69c3e4bbf3f08f` |
| Reproducibility | two fresh `git clone --no-local` checkouts, `git archive` input, fresh target volumes: byte-identical for both architectures |
| Embedded identity | `santa 0.1.0-rc.2 (source commit 39e09b9…, tree ae74826…)` in `--version`, `/v1/version` and every artifact |
| Signature | `SHA256SUMS.asc`, ephemeral **RC test key** `06B02510499F0311D91EBC460672FDB5BFDC34BC`, private key discarded. **Test signature only; no production authenticity is claimed.** |
| Verification | `scripts/verify-provenance.sh`: VERIFY OK; `tests/provenance-negative.sh`: 5 / 5 (other commit, modified artifact, re-pointed provenance, tampered provenance rejected) |
| Copies in the repository | `docs/evidence/rc2/artifacts/` (provenance, build-info, SBOMs, SHA256SUMS, signature, test key); the binaries themselves are in `dist/` (not versioned) and reproducible from the commit |

## 13. Remaining owner decisions

| ID | Decision | Why it is the owner's |
|---|---|---|
| G19 / O-05 | Commission the **independent re-review** of rc.2 (§14) | S-142: the implementing agent's self-assessment does not count; G19 stays BLOCKED (owner decision 8) |
| O-03 / G20 | Production release signing identity, key bootstrap and disclosure channel | rc.2 is signed with an ephemeral test key only |
| O-08 / G20 | Authorization to merge, tag, push and publish v0.1.0 | not granted (owner decision 9) |
| O-07 | Push the branch / run the CI workflow on a hosting platform | the workflow has never executed on a CI host |
| O-09 / G17 | Accept emulated arm64/aarch64 evidence or provide native arm64 hardware | S-141: emulation is not a native-client result |
| O-06 | RHEL / SLES proper vs. the labeled derivatives used (AlmaLinux, openSUSE Leap) | S-130 |
| O-04 | Security contact for `SECURITY.md` | not a technical decision |
| Optional | Default `max_connections_per_ip` = 32 (rc.2, R-04). Clients behind one NAT gateway or proxy share it; beyond 32 concurrent connections they receive `503` + `Retry-After` (measured in §10). Keep, raise, or default to 0 (unlimited, relying on progress-aware eviction only)? | availability vs. NAT-heavy deployments trade-off; operator-tunable either way |
| Optional | Per-repository authorization scopes (review §4.2) | scope change beyond S-080 |

## 14. Independent re-review handoff

**Exact source under review:** commit
`39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f`, tree
`ae7482620e8548cf0e424a66c0c7d79b3cf3f55ae5453e9f35e3110b99476256` (SHA-256
object format), branch `implementation-v010`, not pushed. The rc.2
binaries are built from exactly this commit. Commits after it change only
`docs/`, `README.md`, `STATE.md`, `.gitleaksignore`, `tests/perf/` and the
load generator `examples/loadgen.rs`
(`git diff 39e09b9 HEAD -- src Cargo.toml Cargo.lock build.rs scripts` is
empty; check this).

**Compare against:** the reviewed commit `abfa226` (`git diff abfa226
39e09b9`). The independent review is unchanged in `dedc039`.

**Security-sensitive code changed (review these first):**

| Area | Location |
|---|---|
| Connection management (R-03, R-04, R-10) | `src/conn.rs` (whole file: `Registry::admit`, `evict_stalest`, `Guarded`), `src/serve.rs` (accept loop, `refuse`), `src/api.rs` (`required_scope`, `route`, `read_json`, upload streaming, `run_manage`), `src/limits.rs` |
| Package-signing trust lifecycle (R-02, R-19) | `src/openpgp.rs` `TrustSet::check_current`; `src/manager/repos.rs` `rpm_authorized`, `unauthorized_members`, `validate_members`, `promote`, `set_trusted_keys`; `src/manager/publish.rs` (re-check under the writer lock, `untrusted_signer`); `src/manager/export.rs` `export_prepare`; `src/manager/mod.rs` status warnings; `src/backend/rpm.rs` signer collection |
| Retention and activation (R-01, R-08, R-09) | `src/manager/publish.rs` `RetentionPolicy`, `inventory_validity`, `monotonic_mtime`; `src/manager/export.rs` `activate_bundle_with` (lock, staging recovery, freshness, superseded records, carry-over, cleanup) |
| Cryptography (R-11, R-05, R-06, R-07, R-20) | `src/openpgp.rs` `is_supported_signing_key`, `check_verifying_key`, `verify_typed`, `check_primary_can_sign`, `SigningKey` generation/load; `src/cli.rs` key generation |
| CLI upload protocol (R-14) | `src/client.rs` `upload_expect_continue`, `read_head`, `read_final`, `interpret`; server-side bounded drain in `src/api.rs` |
| Containment and trust directory (R-17, R-18) | `src/serve.rs` `dot_component_outside_generations`; `src/manager/mod.rs` `check_trust_dir` |
| Provenance (R-12) | `build.rs`, `scripts/build-release.sh`, `scripts/release-candidate.sh`, `scripts/verify-provenance.sh`, `scripts/sbom.py`, `.github/workflows/ci.yml` |

**The seven blockers and their tests:** see §5. All run in the default
suite (`cargo test --locked --features fault-injection`); none is
`#[ignore]`d. Reviewer harness: `tests/review/availability.sh <binary> 4`.

**Trust semantics to challenge:** an RPM is authorized only while one of
its recorded OpenPGP signers is in the repository's `trusted_keys` *and*
is a currently loaded, unrevoked, unexpired certificate in
`trusted_keys_dir`. This is evaluated at draft change, snapshot,
promotion, publication, refresh, rollback and export, under the writer
lock for the last four. Withdrawal never deletes catalog history; it
blocks future use and surfaces `package_trust_warnings`. Already
distributed packages cannot be recalled (documented limitation).

**Retention semantics to challenge:** a generation superseded at `T` stays
reachable until `T + max(retention.min_days, validity + retention.client_grace_hours)` (`santa activate --retain-days` / `--client-grace-hours` on receiving hosts),
both on the management host and on receiving hosts. Receiving hosts record
`T` in `.santa-superseded.json` before switching. Unrecorded old
generations are recorded, never deleted on first sight. Activation refuses
expired bundles and revisions not newer than the active one unless
`--allow-older` is given.

**Known residual risks:** many-address slow-read clients can still
consume serving capacity up to `max_connections` (`docs/OPERATIONS.md`
availability model); keep-alive idle connections are closed by
`header_timeout_secs` (10 s), not by `idle_timeout_secs`; systemd
sandboxing is validated offline only; arm64 evidence is emulated; the CI
workflow has not run; the RPM-MD `archive` size comes from the
unauthenticated signature header (R-19 deferred part).

**Artifact identities:** §12.

**Reproduction:**

```sh
git checkout --detach 39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f
cargo test --locked --features fault-injection        # 105 tests
cargo clippy --locked --all-targets --features fault-injection -- -D warnings
cargo deny check && cargo audit
scripts/release-candidate.sh /tmp/rc2                 # rebuild twice, compare with §12 digests
scripts/verify-provenance.sh <dist> . 39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f <dist>/RC-TEST-SIGNING-KEY.asc
tests/provenance-negative.sh <dist> . 39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f
tests/review/availability.sh <dist>/santa-0.1.0-rc.2-x86_64-linux-musl 4
for i in $(seq 100); do cargo test --locked --features fault-injection --test e2e rejected_large_upload_is_deterministic -q || break; done
```

Expected output: findings with severity, location, failure scenario and
fix, an explicit statement of what was re-verified, and the reviewer
identity and date recorded under G19 in `docs/ACCEPTANCE.md`.
