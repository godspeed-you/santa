# Santa v0.1.0-rc.3 — final independent remediation verification

| Field | Value |
|---|---|
| RC source commit | `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808` (SHA-256 object format) |
| Tree | `87550af2711ad9e848405bd896519efc7a7e455e19722edac2c238b2f289a2e6` |
| Branch HEAD at review | `943ee59d50cd712d014e101987a5741ac4024ffbc8108fb7b6eb33b9f72b2b7c`. Commits after the RC commit change only `docs/`, `STATE.md` and `.gitleaksignore`; `git diff 387a5c8 HEAD -- src build.rs Cargo.toml Cargo.lock scripts rust-toolchain.toml deny.toml .cargo fuzz .github packaging tests` is empty |
| Preserved rc.2 review | `acf66960…8b4649`: `docs/INDEPENDENT-REVIEW-V010-RC2.md` is unchanged at HEAD (md5 `53e81d80…`). The only change to the rc.2 reviewer material is removing the single `#[ignore = "N-01: …"]` line from `tests/review_rc2.rs`; the assertions are unchanged |
| x86_64 artifact | `santa-0.1.0-rc.3-x86_64-linux-musl`, sha256 `c93e21723e5041e7d5889b9afc1f8334869f2035c05800cfd6ff9e0ced584839` |
| aarch64 artifact | `santa-0.1.0-rc.3-aarch64-linux-musl`, sha256 `8af6a6c29ce29c70d0fcc722cc171520f4b2476549ecc404723c1838159c7e3c` |
| License | Apache-2.0; `cargo deny` reports licenses ok |
| Reviewer / date | Independent review agent (Claude Code), the same reviewer as for rc.1 and rc.2, distinct from the implementing agent; 2026-12-15 |
| **G19** | **PASS** (§9) |

## Summary

**G19 passes.**

All five rc.2 findings, N-01 to N-05, are **verified fixed** by independent reproduction against the rc.3 source and binaries:

- My original N-01 test now passes, and so do new tests for certificate merging and disaster recovery.
- The rc.2 saturation reproduction no longer serializes admission.
- Resource use stays bounded, and the server recovers on its own once load drops.
- Both architectures rebuild **byte-identically** from a fresh clone.
- Two full suite runs (122 tests) and every gate are green.
- My own APT, DNF and Zypper checks pass with verification enabled.

One new **LOW, non-blocking** documentation finding remains (**N3-01**). The backup and recovery procedure does not require operators to reconcile current trust material before publication resumes. If both the catalog *and* the trusted certificates are restored from a backup taken before a revocation, the revoked key is authorized again. That is an inherent limit of historical backups, and I reproduced it. It should be documented before publication.

**Release is still not authorized.**
- **G17** stays BLOCKED: native arm64 evidence (O-09) and RHEL/SLES proper (O-06).
- **G20** stays BLOCKED: production signing (O-03) and publication authorization (O-08).
- Hosted CI (O-07) and a security contact (O-04) are separate prerequisites.
- The residual serving-capacity item (O-11) and the per-address default (O-10) remain owner acknowledgements. This review does not grant them.

## 1. Identity verification

| Check | Result |
|---|---|
| Object format, commit, tree | `sha256`; the RC commit resolves to the tree above; HEAD and `acf6696` resolve as stated |
| Artifact digests | `sha256sum -c dist/SHA256SUMS` OK; the digests match the task statement |
| Embedded identity | `santa 0.1.0-rc.3 (source commit 387a5c8c…, tree 87550af2…)` |
| Independent rebuild | `scripts/build-release.sh` from a fresh `git clone --no-local` at `387a5c8`, with fresh target volumes. x86_64 and aarch64 are **byte-identical** to `dist/`, and `build-info-*.json` is identical (`review-rc3/rebuild.log`) |
| Dependencies and unsafe code | `Cargo.lock` / `Cargo.toml` changed only by the version bump; no new crates; `unsafe_code = "forbid"` is unchanged |

## 2. Disposition of N-01 to N-05

| ID | rc.2 severity | Disposition | Independent basis |
|---|---|---|---|
| **N-01** | MEDIUM, blocking | **VERIFIED FIXED** | §2.1 |
| **N-02** | MEDIUM, owner decision | **VERIFIED FIXED** (the avoidable amplification is removed); the remaining finite-capacity limit is inherent (§4) | §4 |
| **N-03** | INFO | **VERIFIED FIXED** (code and unit test; runtime limitation recorded) | `run_serve` calls `check_fd_resolution` in `openat2` mode before listening. Any read failure or mismatch returns `containment_unverifiable`, and startup aborts. No new fallback was introduced, because the canonical-path fallback is still selected only by `openat2` availability. Unit test `serve::tests::fd_resolution_is_required_in_openat2_mode` passes. I could not run the binary without `/proc`: Docker refuses to mask `/proc`, and unprivileged user namespaces are blocked on this host |
| **N-04** | LOW | **VERIFIED FIXED** | §5.3 |
| **N-05** | INFO | **VERIFIED FIXED** (together with N-01) | On a duplicate import, the bytes have just been verified again. Only identities from that verification are *appended* (`artifacts.rs`); existing identities are never removed. Authorization is still evaluated per key at every boundary, so re-import cannot bypass a revocation. Records without key evidence are refused with `signer_evidence_incomplete` (`rpm_authorized`), or re-verified from the stored bytes at startup |

### 2.1 N-01 — signer identity, revocation and certificate material

**Code review (production diff `39e09b9..387a5c8`):**

| Requirement | Assessment |
|---|---|
| Identity comes from successful verification | `verify_typed` returns `SignerIdentity { primary, key }` built from the key whose `sig.verify` succeeded (primary key or subkey), never from issuer hints |
| Per-key current authorization | `check_current_key`: certificate loaded, primary key usable, and the *specific* key still present, validly bound, signing-capable, within policy, unrevoked and unexpired. `rpm_authorized` uses it for every recorded identity whose certificate is in `trusted_keys`, at every boundary of rc.2 (draft, snapshot, promote, publish, refresh, rollback, export, status) |
| Sibling subkeys | Revocation is evaluated per key, so siblings are unaffected (implementer test `subkey_revocation_after_import_is_enforced_at_every_boundary`) |
| Wrong-key association | rPGP `verify_bindings`, run at `add_certs` and again on every merged certificate, requires the embedded back-signature for every signing-capable subkey binding. A subkey therefore cannot be attached to a foreign certificate, so a signature cannot be attributed to another certificate's copy of the key |
| Merging | `merge_cert` only adds signatures, user IDs and subkeys, and the merged result is re-verified. A revocation present in any copy survives. Fuzz invariant: "merging dropped a revocation" (§5.2) |
| Persisted revocations | Catalog `key_revocations` (never deleted). Recorded revocations are re-applied at startup **before** use, after re-verification of each packet. Audit events: `trust.revocation_recorded` and `trust.revocation_reapplied` |
| Stale material after revocation | Re-applying persisted revocations covers a stale certificate file on an unchanged catalog (implementer test `stale_certificate_material_cannot_resurrect_a_revoked_key`). For stale material combined with a restored older catalog, see §3 |
| Restart and reload | Certificates are read only at startup, under the exclusive root lock. `set-trusted-keys` and publication are serialized by the writer lock (implementer concurrency test) |
| Fail-closed handling of missing evidence | `rpm_authorized(None, …)` returns `signer_evidence_incomplete`; nothing is inferred |

**Independent tests:**

| Test | Result on rc.3 |
|---|---|
| `review_rc2::revoked_signing_subkey_blocks_previously_imported_rpm` (my original N-01 reproduction; ignore marker removed, assertions unchanged) | **PASS** (failed on rc.2) |
| `review_rc2::subkey_signed_rpm_import_policy` (control) | PASS |
| `review_rc3::stale_and_revoking_copies_merge_in_both_orders`: a stale copy and the revoking copy side by side, in both file orders, on a catalog that has never seen the revocation | PASS: refused (`untrusted_signer`) in both orders |
| `review_rc3::restore_with_current_trust_material_keeps_subkey_revoked`: catalog restored from a pre-revocation backup, with current certificate material | PASS: stays revoked |
| `review_rc3::restore_with_stale_trust_material_reauthorizes_revoked_subkey` (ignored; demonstrates N3-01) | Behaves as described in §3 |
| Full suite: `remediation_rc3` (9 tests: primary and subkey revocation, every boundary, stale material, merging, incomplete evidence, re-import, concurrency), `catalog::tests::migrates_v1_catalog_to_v2_with_backup` | PASS (part of 122/122) |

The fixtures are independent: GnuPG 2.4.4 and rpmsign 4.18.2, a certify-only primary key, an Ed25519 signing subkey, and an RPM signed by that subkey (`tests/fixtures/review-rc2/`).

## 3. Catalog migration and recovery

| Item | Assessment |
|---|---|
| v1 → v2 migration | Each step runs `execute_batch` and the version bump in **one transaction**. An interruption leaves the catalog at v1 or at v2, never partial |
| Automatic pre-migration backup | Written with the SQLite backup API (`catalog-v1-<ts>.sqlite3` in `private/backups/`, inside a 0700 directory) before any migration step |
| Unsupported versions | Newer versions are refused (`catalog_too_new`); an rc.2 binary refuses the v2 catalog (documented) |
| Real historical data | I started rc.3 `manage` on a **real catalog written by rc.2**. It migrated to v2, kept the v1 backup (4 artifacts), and re-verified both legacy RPM records from the stored headers (`artifact.signers_reverified`; identities recorded with `signer_keys_source`). `PRAGMA integrity_check` returns ok. Publications were then refreshed by rc.3 and installed by real clients (`review-rc3/migration-rc2-catalog.log`, `native-clients.log`) |
| Incomplete evidence | A record that cannot be re-verified keeps no key identity and is refused at every boundary. The re-verification attempt is repeated at each start and logged, not audited |

**N3-01 (LOW, non-blocking; documentation of an inherent limitation)**

- **Location:** `docs/OPERATIONS.md` §10 (backup and recovery) and §9a.

**Observation.** A catalog backup contains exactly the revocations recorded up to the backup time; trust certificates are not part of `santa backup`. The behaviour depends on which trust material is installed after a restore:

- **With current certificates** (carrying the revocation): the revocation is re-recorded at startup and the revoked subkey stays withdrawn. Verified by `restore_with_current_trust_material_keeps_subkey_revoked`.
- **With stale certificates**, for example `/etc/santa/trusted` restored from a backup of the same age: no material on the host knows the revocation, and the revoked subkey is **authorized again**. Reproduced by the ignored `restore_with_stale_trust_material_reauthorizes_revoked_subkey`.

Santa cannot recover information that is absent from the restored material, so this is not a code defect. However:

- §10 does not require reconciling current certificates and revocations before publication resumes.
- §9a's sentence "restoring an old file from a backup … cannot resurrect a revoked key" holds only while the catalog that recorded the revocation is kept.

**Minimal remediation (documentation only).** In §10, before `santa manage` is started on a restored root:

1. install the *current* trusted certificates, including every revocation received since the backup;
2. check `santa keys` and `santa status` (`package_trust_warnings`);
3. only then refresh or publish.

Also qualify the §9a sentence accordingly.

## 4. Availability (N-02)

### Code review

- `Registry::try_admit` never waits; the accept loops call it and continue immediately.
- A waiting connection is resolved by its own task, with its own deadline (`admission_wait_secs`, default 10 s).
- The wait queue is a semaphore (`max_pending_connections`, default 64). Places and slots are released on `Drop`, including on cancellation and disconnect.
- The per-address cap counts admitted and waiting connections atomically. IPv6 is aggregated per /64, and IPv4-mapped addresses count as IPv4.
- Accept errors back off for 50 ms instead of spinning.
- The R-04 mechanisms are unchanged: the no-progress write deadline and eviction of the stalest non-progressing connection.

### Runtime against the rc.3 binary

The same namespace setup as in rc.2 was used (`tcp_wmem` capped at 64 KiB, default limits):

| Scenario | rc.2 | rc.3 |
|---|---|---|
| 128 progressing readers from 4 addresses (≈ 4 MiB/s total), 6 **concurrent** victims | 503 after 10, 20, 30, 40, 50, 60 s | **503 after 10.0 s each** (independent deadlines) |
| Server file descriptors during the attack | — | 273 (≈ 128 sockets + 128 open files + waiters + base): bounded |
| After the attackers disconnect | — | file descriptors back to 11; a new client gets **200 OK** (automatic recovery) |
| Original R-04 reproduction (4 slots, 4 stalled readers) | 200 after 5.0 s | **200 after 5.0 s** (mitigation preserved) |
| Implementer evidence (`rc3/saturation.log`, `rc3/overload.log`) | — | Consistent with the above; dnf5 and APT under four admission configurations |

### Boundary assessment

| Category | rc.3 |
|---|---|
| Unbounded resource consumption | **None found.** Connections ≤ `max_connections` + `max_pending_connections`; one open file per slot; waiter tasks bounded by the queue. Excess connections are refused immediately with 503 and closed |
| Avoidable admission amplification | **Removed** (the serialized accept loop is gone) |
| Failure to reclaim | **None.** Stalled connections are evicted or cut by the no-progress deadline; expired waits and disconnects release their place |
| Cross-boundary denial of service | **None.** Management runs in a separate process with its own registries, and the Unix socket has separate capacity. Re-verified on the rc.3 binary: 4 reader slow-body clients and 12 unauthenticated holders leave local `status` answering in 0.0 s; a reader POST gets 403 before its body; a publisher's slow body gets 400 at 30 s (`mgmt-r03-r14.log`) |
| Exhaustion of configured capacity by progressing transfers | **Inherent operational limitation**, not a defect. Progressing clients are legitimate by design. The queue cannot amplify it: one address can hold at most 32 slots plus waiting places, and a full queue produces an immediate 503. Documented in `OPERATIONS.md` §11, which covers sizing, NAT, the reverse-proxy advice (`max_connections_per_ip = 0`, enforce limits in the proxy) and the limits of IPv6 /64 aggregation. It remains an **owner acknowledgement (O-11)** and is not accepted by this review |

### Package managers under 503

- `OPERATIONS.md` §11 states that `Retry-After` does **not** guarantee recovery, and that retries are limited.
- `REMEDIATION-V010-RC3.md` §6 records that the dnf5 failure observed in rc.2 was not reproduced in 35 runs and is **timing-dependent**.
- Successful retries on one host do not show reliable behaviour across package managers, and the documentation correctly does not claim that.

## 5. Tests performed and results

### 5.1 Gates on a clean clone at `387a5c8` (`review-rc3/gates.log`)

| Gate | Result |
|---|---|
| `cargo fmt --check` | PASS |
| `cargo clippy --all-targets --features fault-injection -D warnings` | PASS |
| `cargo test --locked --features fault-injection`, 2 consecutive full runs | **122 tests, 0 failed, 0 ignored** in each run; no `#[ignore]` attribute in the suite |
| `RUSTDOCFLAGS=-D warnings cargo doc` | PASS |
| `cargo deny check` | advisories ok, bans ok, licenses ok, sources ok |
| `cargo audit` with the policy file | exit 0 |
| `cargo audit` without the policy file | exactly RUSTSEC-2023-0071, -2026-0387 and -2026-0620. Their justifications from the rc.2 review are unchanged and still valid: Ed25519-only signing and no dependency change |
| Independent review tests: `review_v010` (8), `review_rc2` (2), `review_rc3` (3, including the ignored limitation demonstration) | all pass (`review-rc3/review-tests.log`) |
| R-14 against the rc.3 binary | 50 sequential and 40 concurrent oversized CLI uploads: 90/90 exit 2 with `413 artifact_too_large` |

### 5.2 Targeted fuzzing

Both targets ran on a clean clone of `387a5c8` under `cargo +nightly fuzz run -O`, seed 23, from the committed seeds.

| Target | Duration | Executions | Coverage | Final corpus |
|---|---|---|---|---|
| `trust_material` (new: certificate parsing and merging, revocation extraction and re-application, per-key current trust; invariant "merging never drops a revocation") | 300 s | 1,160,633 | 10058 | 2683 |
| `rpm_parse` (changed signer collection) | 120 s | 1,726,895 | 3872 | 362 |

Neither run produced a crash, leak, timeout, OOM or invariant violation (0 artifacts, `review-rc3/fuzz.log`). The implementer's longer campaign (`remediation-rc3/fuzz-targeted.log`: 5 targets, 1,620 s) was reviewed, not re-run.

### 5.3 Artifacts, provenance and evidence

| Check | Result |
|---|---|
| `scripts/verify-provenance.sh` | VERIFY OK: commit and tree binding; sqv signature; every artifact embeds the identity |
| `tests/provenance-negative.sh` | 5/5 manipulations rejected |
| Independent `gpgv` of `SHA256SUMS.asc` | good EdDSA signature by the RC **test** key `31346E4B5A3236510F8B2F84DAF37E7B28353BE0` (not a production identity) |
| Static ELF | x86_64 static-pie, aarch64 static; 0 `INTERP`, 0 `NEEDED` |
| Offline execution | x86_64 binary: `--version` and `key generate` in a digest-pinned `debian:12` with `--network none` |
| Secret and history scan | All reachable blobs and commit messages scanned for host paths, user names, unrelated project names, private-key armor and token patterns. The only hit is the detection string inside the reviewer's own `tests/review/serve_probe.py`. The implementer's gitleaks run over 37 commits is in `rc3/gitleaks-history.log` |
| **N-04 image pinning** | Every acceptance and verification script resolves images through `tests/images.lock` (`image_ref` fails for unpinned names). The only tag-based `docker run` calls left are in the reviewer's own preserved rc.2 scripts (`tests/review/client_503.sh`) |
| **N-04 evidence identity** | Every rc.3 matrix, export, isolation, disk-full and aarch64 log records the full binary digest and the image digest. Emulated runs are labeled `[linux/arm64]` or qemu |
| **N-04 non-overwriting collection** | `tests/run-gates.sh` creates a new output directory (`mkdir` fails if it exists) and writes with `set -C` |
| **N-04 redaction** | I compared each of the 29 `docs/evidence/rc3/*.log` files with its write-protected raw original outside the repository. All 29 are **identical after exactly the documented path substitutions**, with 0 other differences (`review-rc3/redaction-check.log`). The repository copies are redacted copies, labeled as such; the originals are evidence only as long as that host directory is preserved |
| **rc.3 execution steps** | All 29 steps in `rc3/gates-status.txt` exit 0, and they are local execution steps, not acceptance gates. For example, the Debian 12 server with 8 clients gives 142 PASS / 0 FAIL, and the emulated arm64 clients give 88 / 0. §9 maps them to G00–G20 |

### 5.4 Native clients (independent harness, rc.3 binary)

The repository was migrated from an rc.2 catalog and refreshed by rc.3. Verification was always enabled; results are in `review-rc3/native-clients.log`.

| Client | Install with dependency | Tampered package | Tampered metadata | Wrong anchor |
|---|---|---|---|---|
| Debian 12 (apt 2.6.2) | PASS | Hash Sum mismatch | BADSIG | NO_PUBKEY |
| Ubuntu 24.04 (apt 2.8.4) | PASS | Hash Sum mismatch | BADSIG | NO_PUBKEY |
| Fedora 43 (dnf5 5.2.18) | PASS | checksum | GPG/PGP signature | — |
| AlmaLinux 9 (dnf 4.14.0; EL9 derivative) | PASS | checksum | GPG signature | — |
| openSUSE Leap 16.0 (zypper 1.14.102) | PASS | checksum / corrupt | gpg signature | — |

## 6. Reproducibility and provenance

The rc.3 release is reproducible (an independent byte-identical rebuild of both architectures) and machine-verifiably bound to commit `387a5c8` and tree `87550af2`. Its checksums are authenticated only by an ephemeral **test** key. That establishes candidate integrity, **not** production authenticity, which requires O-03.

## 7. Newly discovered material findings

None. N3-01 (§3) is LOW and documentation-only.

Unchanged limitations:
- arm64 evidence is emulated;
- the booted-systemd sandbox is not verified (no root);
- hosted CI has never run;
- N-03 could not be exercised at runtime on this host;
- the `max_connections_per_ip` default is a NAT/proxy trade-off (O-10).

## 8. Remaining owner decisions

None of these is approved by this review.

| ID | Decision |
|---|---|
| O-11 | Acknowledge the inherent finite-capacity limit (progressing clients can hold all slots; now with bounded, immediate refusal) |
| O-10 | Default `max_connections_per_ip` (32) for NAT and proxy deployments |
| O-09 / G17 | Native arm64 evidence, or an approved exception for emulation |
| O-06 / G17 | RHEL / SLES proper vs. labeled derivatives |
| O-07 | Hosted CI execution |
| O-03 / G20 | Production signing identity and independently trusted key distribution |
| O-04 | Security disclosure channel |
| O-08 / G20 | Authorization to merge, tag, push and publish |
| Compatibility | The catalog schema is v2 and an rc.2 binary refuses it; downgrade goes through the automatic v1 backup |

## 9. Acceptance gate status (rc.3 source `387a5c8`, artifacts `c93e2172…` / `8af6a6c2…`)

| Gate | Status | Basis |
|---|---|---|
| G00 | PASS | toolchain and lock pinned; review material preserved; Apache-2.0; `cargo deny` |
| G01, G02 | PASS | client matrix and the independent client run on rc.3 |
| G03 | PASS (aarch64 **emulated**, labeled) | static ELF; byte-identical rebuild; offline execution |
| G04 | PASS | suite ×2 (122/0/0); real v1 → v2 migration |
| G05 | PASS (amd64 native; arm64 emulated → G17) | independent APT run; matrix |
| G06 | **PASS** | N-01 verified fixed; RPM clients; merging and recovery tests |
| G07 | PASS | suite; signatures |
| G08–G12 | PASS | suite (trust boundaries, migration, CLI); R-03 and R-14 re-verified on the rc.3 binary, since `src/api.rs` changed for N-02 (`mgmt-r03-r14.log`) |
| G13 | PASS (inherent capacity limit O-11 acknowledged by owner pending) | N-02 verified; containment unchanged |
| G14 | PASS | targeted fuzzing (§5.2); adversarial tests |
| G15 | PASS (identity separation; booted systemd not verified) | `rc3/isolation.log` 23/0; per-key trust lifecycle |
| G16 | PASS | `rc3/diskfull.log` 10/0; crash tests |
| G17 | **BLOCKED (owner)** | O-09, O-06 |
| G18 | PASS | `rc3/perf.log`: budgets met (binary 7.6 / 6.6 MiB, idle RSS 5.0 / 2.9 MiB); no material regression |
| **G19** | **PASS** | All mandatory findings of the rc.1 and rc.2 reviews are independently verified as resolved (§2); formatting, linting, tests, docs, dependency and license policy, SBOM, reproducibility, secret scan and independent review are complete. N3-01 (LOW) is a non-blocking documentation item. Hosted CI (O-07) is a separate release prerequisite |
| G20 | **BLOCKED (owner)** | O-03, O-08 (and O-04) |

## 10. Final release recommendation

**G19 is closed (PASS). The release is not yet authorized.**

rc.3 is technically ready as the release candidate. Remaining before publication:

1. **Documentation:** fix N3-01 (`OPERATIONS.md` §10 and §9a). This is recommended before publication. It changes no code, but rebuilding the release from a new commit requires re-verifying the artifact identity.
2. **Owner decisions:** O-11 and O-10 (acknowledgements), O-09 and O-06 (G17), O-07 (hosted CI), O-03 and O-04, and O-08 (G20).

No further independent security review is needed for these items, unless production code changes.
