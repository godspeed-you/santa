# Santa v0.1.0-rc.2 — independent remediation verification and release-readiness review

| Field | Value |
|---|---|
| Reviewed RC source commit | `39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f` (SHA-256 object format) |
| Tree | `ae7482620e8548cf0e424a66c0c7d79b3cf3f55ae5453e9f35e3110b99476256` |
| `git archive` / `Cargo.lock` sha256 | `30f23ff6…1e91b2` / `9387f35d…82eedd`, matching `provenance.json` |
| Branch HEAD at review | `27ddabef9401d57af0dbdfef0dc60bbd6334b52b1b1e01818380854b8afd4558` |
| Compared against | rc.1 review commit `abfa226`; preserved original review `dedc039` |
| x86_64 artifact | `santa-0.1.0-rc.2-x86_64-linux-musl`, sha256 `52e03795d7658198c5ba9adcadb151937d7c73e1be956d635191573b124c43e1`, 7,798,544 B |
| aarch64 artifact | `santa-0.1.0-rc.2-aarch64-linux-musl`, sha256 `5c53d28ba9ca260db93424cfd40833cb49c5d9c35b43713cb15998bff0befbc6`, 6,737,024 B |
| Embedded identity | `santa 0.1.0-rc.2 (source commit 39e09b90…, tree ae748262…)` |
| Reviewer | Independent review agent (Claude Code). It is the same reviewer as for rc.1 and is distinct from the implementing agent |
| Date | 2026-12-15 |
| **G19** | **BLOCKED** (§11) |

## 1. Executive summary

**Recommendation: do not release rc.2. G19 stays BLOCKED.**

The remediation is substantial and mostly correct:

- Six of the seven rc.1 release blockers are **verified fixed** by independent reproduction against the rc.2 binary and source: R-01, R-03, R-04 (the reported attack), R-11, R-12 and R-14.
- Every rc.1 LOW and INFORMATIONAL finding is addressed or justifiably deferred.
- I independently rebuilt the candidate from a fresh clone of the exact commit. Both architectures are **byte-identical** to the reported artifacts.
- The full test suite passes three consecutive times (105 tests), with formatting, strict clippy, rustdoc, `cargo deny` and `cargo audit` all clean.
- My own native-client checks pass with verification enabled, and every negative test fails for the intended reason. The clients covered are APT (Debian 12, Ubuntu 24.04), DNF4 (AlmaLinux 9), dnf5 (Fedora 43) and Zypper (openSUSE Leap 16.0).

Two new MEDIUM findings remain:

- **N-01 (MEDIUM, release-blocking): R-02 is only partially fixed.** Revoking a compromised RPM package-signing **subkey** blocks new imports, but it does *not* block RPMs imported earlier. Those can still be added to drafts, snapshotted and published. The documented compromise response (`OPERATIONS.md` §9a, "add its revocation certificate") is therefore ineffective in the most common key layout: a certify-only primary key with a signing subkey.
- **N-02 (MEDIUM, owner decision required): residual capacity exhaustion of `santa serve`.** 128 connections from 4 source addresses (or from one IPv6 /64), each reading 32 KiB/s (about 4 MiB/s in total), keep every slot. Because admission is serialized in the accept loop, concurrent new clients then receive 503 after 10, 20, 30 … s. The reported stalled-reader attack *is* fixed. This variant is a documented residual risk, but the owner has not accepted it.

Owner-controlled items also remain open, and this review does not approve any of them:
- native arm64 evidence (G17 / O-09),
- RHEL and SLES proper (O-06),
- hosted CI execution (O-07),
- a production signing identity (O-03),
- a security contact (O-04),
- publication authorization (O-08).

**Counts:**
- **Original findings (21):**
  - **Verified fixed (17):** R-01, R-03, R-04, R-05, R-06, R-07, R-08, R-09, R-10, R-11, R-12, R-14, R-15, R-16, R-17, R-18, R-20.
  - **Partially fixed (3):** R-02, R-13, R-21.
  - **Verified fixed with a justified deferral (1):** R-19, where only the archive-size part is deferred.
  - None was not fixed, and none introduced a regression.
- **New findings (5):** MEDIUM 2 (N-01, N-02), LOW 1 (N-04), INFORMATIONAL 2 (N-03, N-05).
- **New release blockers:** N-01, plus N-02 unless the owner accepts it.

## 2. Source and artifact identity

| Check | Result |
|---|---|
| Object format | `sha256` (`git rev-parse --show-object-format`); every ID above is a full SHA-256 object name |
| RC commit, tree, archive and lock digests | Recomputed, and they match `provenance.json` and `REMEDIATION-V010-RC2.md` §12 |
| Artifact digests | `sha256sum -c dist/SHA256SUMS` OK; the hashes match the task statement |
| Test signature | `gpgv`: good EdDSA signature from `06B02510499F0311D91EBC460672FDB5BFDC34BC` ("RC TEST signing key - not a production identity") |
| **Independent rebuild** | `scripts/build-release.sh` from a fresh `git clone --no-local` checked out at `39e09b9`, with fresh target volumes. x86_64 and aarch64 are **byte-identical** to `dist/`, and `build-info-*.json` is identical (`docs/evidence/review-rc2/rebuild.log`) |
| Post-RC changes (`39e09b9..27ddabe`) | Only `docs/`, `README.md`, `STATE.md`, `.gitleaksignore`, `tests/perf/{perf.sh,serve-ab.sh}` and `examples/loadgen.rs` (a load generator; not a `[[bin]]` and not in the release). None is a build input: `git diff 39e09b9 HEAD -- src Cargo.toml Cargo.lock build.rs scripts rust-toolchain.toml deny.toml .cargo fuzz .github packaging tests/clients tests/*.rs` is empty except for `tests/perf/*` |
| Preservation of the rc.1 review (`dedc039`) | Its parent is `abfa226`. `docs/INDEPENDENT-REVIEW-V010.md` is unchanged at HEAD (same md5). The evidence and probe scripts are byte-identical to the reviewer's originals, which were still on disk. Between `dedc039` and `39e09b9`, `tests/review_v010.rs` changed only by removing the 8 `#[ignore]` attributes |
| Documented history rewrite | The reflog begins at `bef1c13`. No `refs/original` remain, and no unreachable objects are left. A scan of every reachable blob and every commit message for host paths, user names and unrelated project names found 0 hits. The claim that *only* a path was removed **cannot be verified**, because the pre-rewrite objects no longer exist. The resulting history is clean |
| Remediation report accuracy | Accurate in every point I checked. One exception is the R-02 claim "unrevoked … certificate" (N-01). Its correction of my rc.1 headline counts is right: the rc.1 table lists LOW 11 / INFO 4, not 10 / 5 |

**Evidence integrity:**
- I treat the following as **reconstructed** or **filtered**, not raw:
  - `docs/evidence/rc2/perf-attempt1.log`: console text copied after the original log file was overwritten.
  - `release-candidate*.log`: cargo progress lines removed.
  - `static-gates.log`: recorded at `1ec62c5`, one commit before the RC source. The only difference between the two is a script path fix.
- I did not rely on these. I re-ran the gates, the rebuild and the runtime tests myself against `39e09b9` and the rc.2 binary, and captured the raw output in `docs/evidence/review-rc2/`.

## 3. Methodology and limitations

### Methods

1. **Code review** of the complete production diff `abfa226..39e09b9`: `src/` (+2193/−499 lines including the new `src/conn.rs`), `build.rs`, the release scripts, the CI workflow and the packaging.
2. **Quality gates on a clean clone** at `39e09b9`: fmt, clippy `-D warnings` (all targets, fault-injection), **three consecutive full test runs**, rustdoc `-D warnings`, `cargo deny` and `cargo audit`, both with the policy file and without it.
3. **Original reproductions re-run against the rc.2 binary:** `tests/review/*.py`, the review tests, and the mTLS management setup.
4. **New adversarial tests** in `tests/review_rc2.rs`, with fixtures in `tests/fixtures/review-rc2/` independently generated with GnuPG 2.4.4 and rpmsign 4.18.2 (public material only). New probes in `tests/review/`: `trickle_clients.py`, `mgmt_bodies.py`, `client_503.sh` and `native_clients_rc2.sh`.
5. **Independent rebuild, and provenance verification** with the implementer's scripts plus my own negative checks.
6. **Independent native-client run** with my own harness (`tests/review/native_clients_rc2.sh`) against a fresh rc.2 server, plus a review of every rc.2 matrix log.
7. **Targeted seeded fuzzing** of `rpm_extract` and `rpm_parse`.

### Limitations

- **systemd:** the host runs systemd, but I have no root, so the system units (which use `User=`) could not be installed. The effective sandbox was not verified; only the offline exposure scores were (1.1 / 1.3).
- **arm64:** no native arm64 hardware was used; the implementer's arm64 evidence is emulated (qemu) and is labeled as such.
- **CI:** hosted CI was not executed, because pushing is not authorized.
- **Client matrix:** I did not rerun the implementer's full matrix (8 clients × 5 configurations). My independent run covers 5 clients natively on x86_64.
- **Zypper image:** `opensuse/leap:16.0` now resolves to a newer digest (`4aabe811…`) than the rc.2 evidence (`d6beaafc…`). The matrix harness records digests but pulls by tag.
- **Supersession record:** crash consistency around `.santa-superseded.json` was assessed by code review and by the implementer's interrupted-activation test, not by real power-loss tests.

## 4. Disposition of every original finding

| ID | rc.1 severity | Disposition | Independent basis |
|---|---|---|---|
| R-01 | MEDIUM | **VERIFIED FIXED** | Shared `RetentionPolicy` counted from supersession. On the receiving side, `.santa-superseded.json` is written *before* the switch, generations without a record are kept and recorded, and activation is locked. My rc.1 test passes. The implementer's tests cover consecutive activations, deadline-based cleanup, interrupted activation, and management retention counted from supersession, including the S-062 case (validity 30 d + 24 h grace exceeding 14 d). Repository `valid_days` cannot change after creation, so management-side retention cannot be shortened |
| R-02 | MEDIUM | **PARTIALLY FIXED** | Withdrawal by `set-trusted-keys`, by removal from `trusted_keys_dir`, or by revoking or expiring the *primary* key is enforced at draft, snapshot, promote, publish, refresh, rollback and export, under the writer lock (reviewed; my rc.1 test and the implementer's boundary tests pass). **Not enforced: revocation or expiry of a signing *subkey* after import (N-01).** History is unchanged, and `set-trusted-keys` requires administrator scope |
| R-03 | MEDIUM | **VERIFIED FIXED** | rc.2 binary: 4 reader slow-body clients → local `status` answers in 0.0 s (rc.1: TIMEOUT 60 s). 12 unauthenticated holders → 0.0 s. A reader POST is refused with 403 before any body byte. A publisher's slow JSON body gets 400 at 30 s. The Unix socket has its own registry and import pool (`mgmt-r03-r14.log`) |
| R-04 | MEDIUM | **VERIFIED FIXED** for the reported attack; residual risk **N-02** | Original reproduction: victim 200 OK after 5.0 s (rc.1: TIMEOUT). A single address is capped at 32. Fully stalled connections are evicted after 5 s under pressure, and stalled writes are cut after 30 s. Progressing slow clients from several addresses can still hold capacity (N-02) |
| R-05 | LOW | VERIFIED FIXED | `review_v010::certify_only_primary_key_cannot_sign` passes |
| R-06 | LOW | VERIFIED FIXED | `expired_data_signature_is_rejected` passes |
| R-07 | LOW | VERIFIED FIXED | `rsa_1024_signer_is_rejected` passes. Policy: Ed25519 or RSA ≥ 2048 bits; DSA, ECDSA and Ed448 are refused |
| R-08 | LOW | VERIFIED FIXED | My test `activation_rejects_older_publication_than_active` passes. Expired bundles are refused, and `--allow-older` is an explicit override |
| R-09 | LOW | VERIFIED FIXED | `successive_activations_succeed` passes (the fix uses `utimensat`) |
| R-10 | LOW | VERIFIED FIXED | `idle_timeout_secs` is now the no-progress deadline for writes and uploads. Keep-alive idle connections close at the header timeout (measured: 10 s), as documented |
| R-11 | MEDIUM | **VERIFIED FIXED** | §7. The only private-key path is `SigningKey`, gated by `is_supported_signing_key` (v4 EdDSA Ed25519) in `from_secret`, which covers generation, `from_armored`, `keys_dir` loading and rotation. `--profile` was removed. `unsupported_signing_keys_cannot_be_loaded_or_selected` passes |
| R-12 | MEDIUM | **VERIFIED FIXED** | §8. Independent byte-identical rebuild; commit and tree embedded and recorded in provenance; dirty-tree refusal; the negative tests pass. Authenticity rests on a **test** key only |
| R-13 | LOW | **PARTIALLY FIXED** (execution: OWNER DECISION REQUIRED, O-07) | The workflow now pins actions by SHA and images by digest, scans full history, and runs `cargo audit`, the double build, provenance and the native clients. It has **never executed** on a hosted runner. The aarch64 smoke, isolation and disk-full jobs need only Docker, but are unproven on a hosted runner |
| R-14 | LOW | **VERIFIED FIXED** | rc.2 binary: 100/100 sequential, 80/80 at 8-way concurrency, 30/30 pinned to one CPU with 4 CPU hogs and `ulimit -n 64`, and 20/20 over mTLS all exit 2 with `413 artifact_too_large`. Authorized uploads succeed locally and over mTLS. A reader upload gets 403 (exit 3). Protocol: hyper sends `100 Continue` only when the handler polls the body; the size check precedes that, so an early final response is deterministic. Servers that ignore `Expect` are handled after 5 s, and the whole exchange is bounded by the client timeout |
| R-15 | LOW | VERIFIED FIXED | `expect_fail` now *asserts* a reason pattern per case. In the rc.2 matrix logs every "FAIL" string is quoted client output inside a PASS line |
| R-16 | LOW | VERIFIED FIXED | Seed corpus committed (6 targets), and an `rpm_extract` target reaches post-verification extraction through a `fuzzing`-feature-only entry point that is absent from release builds |
| R-17 | INFO | VERIFIED FIXED | rc.2 binary: the in-tree link into `.staging` gets 404 in **both** modes, and every other probe is unchanged (`serve-probe-*.jsonl`). See N-03 |
| R-18 | LOW | VERIFIED FIXED | My own fixture copy (mode 0664) was correctly refused with `invalid_layout` |
| R-19 | INFO | **VERIFIED FIXED** (attribution); **DEFERRED WITH JUSTIFICATION** (archive size) | All trusted signers are recorded. `archive_size` reaches only `primary.xml` `<size archive=…>`: there is no allocation and no Santa decision based on it, and only the importing publisher, who controls the bytes anyway, can set it. Clients verify the checksum and signature. The deferral is acceptable. See N-05 |
| R-20 | INFO | VERIFIED FIXED | Binary signatures only for detached data, text signatures only for cleartext |
| R-21 | INFO | **PARTIALLY FIXED** | Evidence logs now record the binary hash and label emulation. The unit group was fixed. The booted-systemd sandbox remains unverified (limitation, §3) |

## 5. Before-and-after reproduction evidence

| Finding | rc.1 (`abfa226`, rc.1 binary) | rc.2 (`39e09b9`, rc.2 binary) | Evidence |
|---|---|---|---|
| R-01, R-02, R-05 to R-09 | 7 review tests FAIL | 8/8 pass, none ignored | `review-rc2/review-tests.log` |
| R-03 slow bodies (4 readers) | local `status` TIMEOUT ≥ 60 s | exit 0 after 0.0 s | `mgmt-r03-r14.log` |
| R-03 pre-auth holders | 7–8.5 s delay | 0.0 s | same |
| R-04 stalled readers (4 slots) | victim TIMEOUT 20 s | 200 OK after 5.0 s | `serve-r04.log` |
| R-10 idle keep-alive | closed at 10 s; setting unused | 10 s (documented); setting is now the no-progress deadline | `serve-r04.log` |
| R-14 oversized upload | about 20 % exit 5 | 230/230 exit 2 + 413 | `mgmt-r03-r14.log` |
| R-17 link into `.staging` (`openat2` mode) | 200 | 404 | `serve-probe-openat2.jsonl` |
| R-11 RSA key | generated and loaded | `--profile` removed; RSA/ECDSA keys refused at load | code review + test |

## 6. New findings

### N-01 (MEDIUM, release-blocking): revocation of a package-signing subkey is not re-evaluated after import

- **Location:**
  - `src/openpgp.rs:286` `TrustSet::check_current` checks only `check_primary_usable`, which covers primary revocation and expiry.
  - `src/backend/rpm.rs:599` records only the *primary* fingerprint of each verifying signer.
  - `src/manager/repos.rs:290` `rpm_authorized`.
  - `docs/OPERATIONS.md:276`.
- **Requirement:** S-101 (revocation policy, compromise response). This is the remainder of rc.1 blocker R-02.

**Failure scenario.**
1. An RPM's header is signed by a signing *subkey*. This is GnuPG's default for distribution signing keys, a certify-only primary with an `[S]` subkey.
2. The RPM is imported while the subkey is valid.
3. Following the documented compromise response, the operator replaces the certificate in `trusted_keys_dir` with one that carries the subkey revocation and restarts `santa manage`.
4. New imports are refused (`revoked_key`), but the previously imported RPM is still admitted to a draft. It can be snapshotted and published. `package_trust_warnings` stays empty.

Subkey *expiry* behaves the same way.

**Reproduction.**
- `tests/review_rc2.rs::revoked_signing_subkey_blocks_previously_imported_rpm` (ignored; fails: "RPM signed by a revoked signing subkey was admitted to a draft").
- Control: `subkey_signed_rpm_import_policy` passes.

**Minimal remediation.**
- Record the issuing (sub)key fingerprint with each signer at import.
- In `check_current`, evaluate the usability of that specific key: binding, revocation, expiry and signing flag. Alternatively, re-run header verification at the admission and publication boundaries.
- Then remove the `ignore`.

Until then, the only effective response is withdrawing the whole certificate (`set-trusted-keys` or removing the file), and the documentation should say so.

### N-02 (MEDIUM, OWNER DECISION REQUIRED, release-blocking unless accepted): serving capacity remains exhaustible by slow but progressing clients, and admission is serialized

- **Location:** `src/serve.rs:468-471` and `:491` (`conns.admit(...).await` runs inline in the accept loop for up to `header_timeout_secs`); `src/conn.rs:129-149` (the per-address cap compares the exact `IpAddr`; eviction only considers connections without progress for ≥ `evict_idle_secs`).

**Observation.** This was measured with the rc.2 binary at **default limits** (128 slots, 32 per address), inside a network namespace with `tcp_wmem` capped at 64 KiB (`trickle-steady*.json`):

- 128 connections from 4 loopback source addresses (32 each), each reading 4 KiB every 125 ms (≈ 32 KiB/s, about 4 MiB/s in total), keep every slot indefinitely. This is by design, because progressing transfers are never cut.
- New clients are then refused with 503 after 10 s. **Concurrent** new clients are refused sequentially, after **10, 20, 30, 40, 50 and 60 s**, because one admission attempt blocks the accept loop. The wait grows linearly with the number of queued clients, so package managers time out before they see `Retry-After`. The same serialization affects a server legitimately saturated by 128 long downloads.
- IPv6: the cap is per full address, so a single /64 provides unlimited addresses.
- Trickle rates too low to register write progress (`trickle-default/4096/16384`) were correctly reclaimed. The mitigation works against cheap, near-zero-bandwidth clients.

**Assessment.**
- The inexpensive attack reported in rc.1 (no bandwidth, one address) is mitigated.
- What remains costs the attacker sustained bandwidth (≈ 32 KiB/s per slot) and a few addresses. This is not arbitrary volumetric DDoS, but it is cheap relative to a 128-slot default.
- The remediation documents it as a residual risk.
- No owner acceptance exists for R-04-class risk.

**Minimal remediation (or owner acceptance):**
- Admit connections without blocking the accept loop: spawn admission, or refuse immediately when no slot is evictable.
- Aggregate the per-address cap by IPv6 /64 (and optionally by IPv4 /24).
- Under pressure, consider evicting the address holding the most slots.
- Document sizing guidance for `max_connections`.

**Related evidence (`client-503.log`).** With `max_connections_per_ip = 1`:
- APT succeeds.
- dnf5 fails the install, because it does not retry 503 for parallel fetches, and a 503 on `repomd.xml.asc` surfaces as "Signing key not found" (fail-closed).

This quantifies the NAT/proxy trade-off of the default of 32, which is an owner decision already listed in `REMEDIATION-V010-RC2.md` §13.

### N-03 (INFORMATIONAL): `openat2` containment now depends on `/proc/self/fd`

- **Location:** `src/serve.rs:162`.

R-17 is implemented by `readlink("/proc/self/fd/N")`. If `/proc` is unavailable (an unusual chroot, or a seccomp/LSM policy), every request returns 404. This fails closed, with a single readiness signal. The shipped unit (`ProtectProc=invisible`, `ProcSubset=pid`) keeps `/proc/self` available. Document the prerequisite, or log once at startup when the check cannot run.

### N-04 (LOW, non-blocking): evidence-process gaps

- Some rc.2 evidence is reconstructed or filtered (§2).
- The static gates were recorded at `1ec62c5`, not at the RC commit.
- The client-matrix harness pulls images by tag, so `opensuse/leap:16.0` has already moved.
- The extent of the history rewrite cannot be verified.

None of these invalidates the candidate: I re-established the affected results independently. Recommendation: pin the matrix images by digest, record the gates at the exact RC commit, and never overwrite raw logs.

### N-05 (INFORMATIONAL): signer recording is limited to certificates loaded at import time

- **Location:** `src/backend/rpm.rs:599`.

A signature by a key that becomes trusted later is not recorded, and re-importing identical bytes is idempotent, so it does not refresh the record. This fails closed: the package cannot be authorized through the later-trusted key without operator action. Document it.

## 7. Dependency advisory assessment

`cargo audit` (advisory DB of 2026-12-15, 1,650 advisories; 273 crate dependencies) reports exactly three advisories without the policy file. With `.cargo/audit.toml` it exits 0, and `cargo deny check` gives "advisories ok, bans ok, licenses ok, sources ok". No new crates were added in rc.2: `rsa` and `httparse` were already transitive and are now also direct dependencies. `unsafe_code = "forbid"` is unchanged.

| Advisory | Reachability in rc.2 | Assessment |
|---|---|---|
| RUSTSEC-2023-0071 (`rsa`, Marvin) | Every private-key operation goes through `SigningKey` (`sign_detached`, `sign_cleartext`: `src/openpgp.rs:180-200`; callers `apt.rs:197-198`, `publish.rs:840,884`, `export.rs:105`). `from_secret` refuses any key other than v4 EdDSA Ed25519 before a signing key exists, and that gate covers generation, CLI `key show`/`generate`, `keys_dir` loading and rotation. Santa never decrypts. `rsa` is used for RSA **public-key** verification of external package signatures and for reading the modulus size. TLS uses ring, which is not affected by this advisory | **Exception justified.** An RSA-signed external package (`santa-rsa-1.0-1`) still verifies (matrix and suite) |
| RUSTSEC-2026-0387 (`crypto-bigint`) | No Ed448, X448 or ECDSA *secret* key can be loaded. For verification, `check_verifying_key` refuses those algorithms before any curve arithmetic on data signatures. Binding signatures of such certificates are still verified at `add_certs`, but that is public-key arithmetic, which the timing advisory does not concern | **Exception justified** |
| RUSTSEC-2026-0620 (`curve25519-dalek`, AVX-512) | The backend is selected only with `cfg(nightly)`; the release builds use stable 1.94.0 (`build-info-*.json`) | **Exception justified.** Note: the *fuzz* builds use nightly, but they are not shipped |

## 8. Build provenance and reproducibility

- **Procedure.** `build-release.sh` refuses a dirty or untracked tree (verified with an untracked probe file and with a modified `build.rs`). It builds from `git archive <commit>` in a digest-pinned image with `--locked`, a fresh random target volume, `SOURCE_DATE_EPOCH` from the commit, and path remapping. `release-candidate.sh` performs two fresh `--no-local` clones and compares the results.
- **Independent rebuild.** Byte-identical for both architectures (§2).
- **Binding.** `provenance.json` carries the commit, tree, object format, `git archive` and `Cargo.lock` digests, the builder image digests, `rustc -vV` and the artifact digests. The binary embeds the commit and tree in `--version` and `/v1/version`. `verify-provenance.sh` passes.
- **Negative tests.** All 5 implementer negatives pass (wrong commit, modified artifact, re-pointed provenance, tampered provenance). My own 1-byte modification of the binary fails `sha256sum -c`.
- **Authenticity.** The provenance is authenticated only through `SHA256SUMS.asc`, made with an ephemeral **test** key whose private half was discarded. This proves internal consistency and test-signed candidate integrity. It establishes **no production authenticity**; that requires O-03 (a production signing identity and independently trusted key distribution).
- **Residual.** The shared `santa-cargo-registry` volume is a download cache; crate integrity is enforced by the `Cargo.lock` checksums under `--locked`.

## 9. Performance evidence

The rc.2 perf harness (`tests/perf/perf.sh`, `examples/loadgen.rs`) was inspected:

| Required property | Assessment |
|---|---|
| Failed downloads fail the benchmark | Yes. `loadgen download` classifies each stream (completed / refused 503 / error) and exits non-zero on any error, any digest mismatch, or a 503 not explicitly allowed. `perf.sh` stops on it |
| Rejected connections recorded | Yes (`refused_503`) |
| Downloads integrity-checked | Yes. SHA-256 of every stream is compared with the expected digest |
| 64 simultaneous streams achieved | Yes. 64 threads start at once, and p50 (156 s) ≈ total (157 s), so the streams overlapped for the whole run. Concurrency is not asserted directly |
| Comparable conditions | The A/B rounds alternate rc.1 and rc.2 on one tree (`serve-ab.log`). rc.2 runs with `max_connections_per_ip = 0`, because the load generator simulates 64 clients from one address. This is **recorded**, and the default-limit result (32 served, 32 refused) is reported separately |
| Non-default configuration recorded | Yes (`max_connections_per_ip` in every download line) |
| Idle vs peak RSS | Distinguished: idle is the 30 s median of `VmRSS`; peak is `VmHWM` |
| Binary sizes | Match the artifacts: 7,798,544 / 6,737,024 B |

The ≈ 7 % median throughput difference is within the overlapping ranges (n = 3). The roughly +3 MiB of serve peak RSS comes from per-connection progress state. Neither indicates a correctness or resource problem. `perf-attempt1.log` is reconstructed text (§2) and was not used. I did not re-measure performance.

## 10. Architecture and security regression assessment

All of the following properties are preserved:

- one static executable (static-pie / static, no `PT_INTERP`, no `DT_NEEDED`);
- separate management and serving processes (the serve code path has no management route; registries are per process);
- anonymous GET/HEAD downloads (405 for everything else);
- authenticated management with scope enforced *before* body reads;
- a read-only published root (`check_root`);
- no external runtime tools;
- static publication independence (the export and activation formats are unchanged except for the dot-file `.santa-superseded.json`, which is never served);
- unprivileged operation;
- the existing trust and integrity chains: independent APT/DNF/Zypper checks, and GnuPG `gpgv` 2.4.4 reports a good signature on rc.2 `InRelease`, `Release.gpg` and `repomd.xml.asc` (binary class 0x00, SHA-512; `independent-gpgv.log`).

**New code reviewed for security:**
- `src/conn.rs`: no unsafe code, lock poisoning tolerated, tickets released on drop.
- `src/client.rs` raw HTTP: bounded heads (64 KiB) and bodies (64 MiB).
- `required_scope`: its mapping is consistent with the manager-level `actor.require` checks.

The only new issues found are N-01 to N-05. No unrelated project references, private context or credentials were found in the repository or its history.

### Native-client evidence

**Independent run** (`native-clients.log`, rc.2 binary, verification enabled, distribution sources removed):

| Client | Install with dependency | Tampered package | Tampered metadata | Wrong trust anchor |
|---|---|---|---|---|
| Debian 12 (apt 2.6.2) | PASS | Hash Sum mismatch | BADSIG | NO_PUBKEY |
| Ubuntu 24.04 (apt 2.8.4) | PASS | Hash Sum mismatch | BADSIG | NO_PUBKEY |
| Fedora 43 (dnf5 5.2.18) | PASS | checksum | GPG/PGP signature | — |
| AlmaLinux 9 (dnf 4.14.0, EL9 derivative) | PASS | checksum | GPG signature | — |
| openSUSE Leap 16.0 (zypper 1.14.102) | PASS | checksum / corrupt | gpg signature | — |

A first run was invalidated by a defect in my own harness and is kept, labeled, as `native-clients-run1-INVALID.log`.

**Implementer's rc.2 matrix**, reviewed and not re-run:
- Debian 12 server with 8 x86_64 clients: 142 PASS.
- AlmaLinux 9 server: 53 PASS.
- Debian 13 server: 37 PASS.
- **Emulated** arm64 clients: 88 PASS.
- **Emulated** aarch64 server: 37 PASS.
- Static export: 24 PASS.

There are 0 real failures. Derivatives are labeled (AlmaLinux is not RHEL; Leap is not SLES), and emulation is labeled in every arm64 log.

## 11. Acceptance gate matrix (rc.2 source `39e09b9`, artifacts `52e03795…` / `5c53d28b…`)

| Gate | Status | Basis |
|---|---|---|
| G00 | PASS | Toolchain and lock pinned; review preserved; license Apache-2.0 with a permissive dependency policy (`cargo deny` licenses ok) |
| G01, G02 | PASS | Re-proven by the rc.2 client matrix and the independent client run |
| G03 | PASS (aarch64 **emulated**, labeled) | Static ELF; byte-identical rebuild of both architectures |
| G04 | PASS | Suite ×3 green |
| G05 | PASS (amd64 native; arm64 emulated → G17) | Independent APT run; matrix |
| G06 | **BLOCKED (N-01)** | Package-signing trust lifecycle incomplete for subkey revocation |
| G07 | PASS | Exact-byte signatures, binary-only detached signatures |
| G08 | PASS | Suite |
| G09 | PASS | R-01, R-08 and R-09 verified |
| G10 | PASS | Suite (GC, backup/restore) |
| G11 | PASS | R-03 verified; scope matrix unchanged |
| G12 | PASS | R-14 verified (230/230) |
| G13 | **CONDITIONAL — owner decision on N-02** | Containment verified in both modes; residual availability risk |
| G14 | PASS | Targeted fuzzing with no crashes (§12); adversarial tests |
| G15 | **CONDITIONAL** | Identity isolation evidence (23/0); N-01 open; booted systemd not verified |
| G16 | PASS | Disk-full, crash and unsafe-inventory evidence |
| G17 | **BLOCKED (owner)** | Native arm64 evidence or an owner-approved matrix exception (O-09); RHEL/SLES proper (O-06) |
| G18 | PASS | Budgets met (§9) |
| G19 | **BLOCKED** | N-01 unresolved; N-02 lacks an owner disposition; hosted CI has never run (O-07). The quality evidence is otherwise sufficient |
| G20 | **BLOCKED (owner)** | Production signing identity and key distribution (O-03); publication authorization (O-08); security contact (O-04) |

## 12. Targeted fuzzing

Both targets ran on a clean clone of `39e09b9` under `cargo +nightly fuzz run -O`, seed 11, for 240 s each. The corpora were taken from the committed `fuzz/seeds/`.

| Target | Executions | Coverage | Final corpus |
|---|---|---|---|
| `rpm_extract` (post-verification extraction, new in rc.2) | 618,207 | 4397 | 1075 |
| `rpm_parse` | 2,894,033 | 4048 | 440 |

Neither run produced a crash, leak, timeout or OOM artifact (`fuzz.log`). The implementer's targeted campaign is in `docs/evidence/remediation/fuzz-targeted.log` (not re-run in full).

## 13. Remaining owner decisions

These are not approved by this review:

| ID | Decision |
|---|---|
| N-02 → `STATE.md` O-11 | Accept the residual serving-capacity risk (with sizing documentation), or require non-blocking admission and prefix-aggregated caps |
| O-10 | `max_connections_per_ip` default (NAT/dnf5 trade-off, `client-503.log`) |
| O-03 | Production release signing identity, key bootstrap and independently trusted key distribution |
| O-04 | Security disclosure channel for `SECURITY.md` |
| O-06 | RHEL / SLES proper vs. labeled derivatives |
| O-07 | Push the branch and execute the CI workflow on a hosted runner |
| O-08 | Authorization to merge, tag, push and publish |
| O-09 | Native arm64 hardware evidence, or an owner-approved matrix exception for emulation |
| License | Confirmed as Apache-2.0 (O-01); dependency licenses are compatible per `cargo deny`. No further action unless the owner changes the policy |

## 14. Final release recommendation

**Not ready for release. G19 remains BLOCKED.**

Next steps to close G19:

1. Fix N-01 (record and re-evaluate the issuing subkey) and enable `tests/review_rc2.rs::revoked_signing_subkey_blocks_previously_imported_rpm`.
2. Obtain the owner's decision on N-02: either accept the residual risk and record it in `STATE.md`, or fix it (non-blocking admission, IPv6 /64 aggregation).
3. Execute the CI workflow on a hosted runner (O-07) and keep its logs.
4. Rebuild the candidate (rc.3) from a clean checkout, rerun the gates and the client matrix with images pinned by digest, and have the fixes independently re-verified.

G17 and G20 stay with the owner, as listed in §13.
