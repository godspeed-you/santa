# Santa — acceptance evidence (v0.1.1 current, v0.1.0 historical)

## v0.1.1 (SANTA-SPEC-01 §18.9) — CURRENT

Status values: `PASS`, `FAIL`, `BLOCKED`, `NOT RUN`, `PENDING` (running or
not yet executed). Local = development host (x86_64, Ubuntu 26.04, 8 vCPU,
no KVM); hosted = GitHub Actions runs listed below. Evidence files:
`docs/evidence/v011/`. Implementation record: `docs/IMPLEMENTATION-V011.md`.
The v0.1.0 sections below are history, not evidence for v0.1.1.

## v0.1.1 — RELEASED 2026-12-16 (final gate status)

**Release:** <https://github.com/godspeed-you/santa/releases/tag/v0.1.1>,
annotated tag `v0.1.1` (object `0f7fef39e1ee5ed137ecc30063da4746f4e5593f834dbb71afd24df10b9cd43d`)
on commit `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`
(= candidate rc.2, unchanged), tree `c253dd40…`. Production release
workflow run **49868303048** (policy, build, rebuild, compare, sign-release,
publish, verify-published success; both protected steps approved by the
owner). Production identity
`https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1`,
issuer `https://token.actions.githubusercontent.com`, Rekor log index
4440822804. Evidence: `docs/evidence/v011/release/`
(`post-publication-verification.md`). The six installables are the rc.2
artifacts listed below (same digests).

| Gate | Final status | Evidence |
|---|---|---|
| G00–G18 | PASS | rc.2 evidence below (unchanged release commit) |
| G19 | **PASS** (independent) | re-verification of `5a4f0f6` (`docs/INDEPENDENT-REVIEW-V011.md` §16); reviewer arrangement accepted by the owner (O-21) |
| G20 | **PASS** | clean-checkout reproducible build (two builds in run 49868303048, identical to rc.2 and the tag CI build); signed checksums and provenance; independent download and verification online and offline; offline install and smoke; all new gates PASS; owner authorization O-18 (`release/post-publication-verification.md`) |
| M01–M05 | PASS | rc.2 evidence; M05 release gate on the tag: history of exactly `5a4f0f6` and its tree, assets and package payloads without findings (`release/post-publication/secret-scans-tag.log`); all-refs audit see "CI of the release commit" in the post-publication record |
| P01 | PASS | six published installables present; metadata, architecture and payload identity verified on the downloaded assets (`release/post-publication/verify-online.log`, `payload-binaries.txt`) |
| P02 | PASS | rc.2 evidence and the downloaded packages: 24/24 lifecycle, adoption and conflict scenarios on 8 distributions, x86_64 (`release/post-publication/packages-*.log`); arm64 packages identical to those passing natively in CI 49868302827 |
| P03 | PASS | rc.2 evidence; booted-systemd jobs passed again in the tag CI run 49868302827 on identical packages |
| P04 | PASS | rc.2 evidence; production build and rebuild byte-identical to rc.2 except `provenance.json` (`release/release-run-49868303048-compare.log`) |
| K01 | **PASS** | real keyless signature by the authorized workflow on the protected tag after the owner's environment approval; exact workflow/ref/issuer policy enforced (`release-run-49868303048-policy.log`, `-sign-release.log`); protections configured and read back before and after publication (`release/o17-protection-readback.txt`, `post-publication/protection-readback-post.txt`); no persistent signing credential |
| K02 | PASS (independently verified) | rc.2 evidence; production bundle verified online and offline; candidate identity, mixed signatures and tampering rejected (`post-publication/negatives.log`) |
| K03 | **PASS** | published asset set independently downloaded and verified; tag, source and provenance identity; native install and offline smoke of the downloaded files; owner authorization O-18 (`release/post-publication-verification.md`) |

All 33 gates (G00–G20, M01–M05, P01–P04, K01–K03) PASS. The tag-triggered
CI run 49868302827 has one failed non-gating audit job
(`secret-audit-all-refs`); it is explained in the post-publication record.

## v0.1.1-rc.2 — RELEASED AS v0.1.1 (supersedes rc.1; independently re-verified, G19 PASS)

Remediation of the independent review of rc.1 (`docs/INDEPENDENT-REVIEW-V011.md`,
G19 FAIL for `d81b2d1`; dispositions in `STATE.md`). **Candidate:** commit
`5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`
(trailer `Release-Candidate: v0.1.1-rc.2`). Hosted CI run **49840221876**
(25/25 success); release workflow run **49840221841** (candidate path:
policy, build, rebuild, compare, sign-candidate, verify-candidate success;
production jobs skipped). Evidence: `docs/evidence/v011/rc2/`. Status at
the time of the candidate: not published, not tagged, not merged (released
unchanged as v0.1.1, see above).

| Artifact | SHA-256 | Size (bytes) |
|---|---|---|
| `santa-0.1.1-x86_64-linux-musl` | `49bc02904776be505f778e2457dcc8e5f254b29c36fd6855977b263f7892edd7` | 8,003,344 |
| `santa-0.1.1-aarch64-linux-musl` | `607e2f273b872a670da3e2c23fd406fc1ca84fa9d90d2b93ceb6f601f98348bc` | 6,933,632 |
| `santa_0.1.1_amd64.deb` | `77ed928d1f8d442e305f577164ef8811c8cea2282f26add28f6dcadd4ab859da` | 3,019,312 |
| `santa_0.1.1_arm64.deb` | `4796fb3986b15a16d65e73910872293af5b6044a5d6e119750d1a054fade64d8` | 2,674,892 |
| `santa-0.1.1-1.x86_64.rpm` | `c8be78561ca3923cf32af65d9011e56493da1186673738749e6c1f5978a45e58` | 3,275,992 |
| `santa-0.1.1-1.aarch64.rpm` | `714e1baa9ba60872b3d2933228be3221f8d912dc315c04de3c8ed71f8b4b6835` | 3,115,048 |

| Gate | rc.2 status (before release) | Evidence (rc.2) |
|---|---|---|
| G00–G18 | PASS (hosted, local) | as for rc.1 with the rc.2 runs: `rc2/ci-run-49840221876/`, five local suites 140 passed / 0 failed / 1 ignored each (`rc2/suite5-local.txt`), local gate run 41/41 (`rc2/gates-local/`) |
| G19 | **PASS** (independent) | review of rc.1: FAIL (NF-1); **independent re-verification of rc.2 (`5a4f0f6`): PASS**, NF-1 … NF-14 resolved (`docs/INDEPENDENT-REVIEW-V011.md` §16, `docs/evidence/review-v011/rc2/`); owner confirmation of the reviewer arrangement (O-21) remains |
| G20, K03 | **BLOCKED** | owner authorization, production signing, publication |
| M01–M05 | PASS | unchanged code paths for M01–M03/M05; M04 (and G13) PASS, independently verified: moved-directory probe 0 never-inside files (rc.1: 3,974), swap variants V1–V4 and project probes 0 outside content, differential test 0 walk-only / 0 mismatch (review §16.2) |
| P01 | PASS | `rc2/local-verification.log` |
| P02 | PASS (hosted, independent) | 16 lifecycle jobs incl. conflict cases 6–13 (NF-1/NF-2) and the adoption fixture `/etc/santa` 0711 (NF-3); reviewer: 475 lifecycle checks on Debian 13, AlmaLinux 9, openSUSE Leap 16.0 and 10 identity cases refused before any change |
| P03 | PASS (hosted, independent) | booted systemd on Ubuntu 24.04 x86_64/arm64 and AlmaLinux 9.9 (KVM), 73 checks each, incl. `"containment":"openat2-resolve-beneath"` under the packaged unit (NF-4) |
| P04 | PASS (hosted, local, independent) | all installables, build-info and SBOMs byte-identical across two clones, an independent hosted runner and the local host (`rc2/reproducibility.txt`) |
| K01 | **BLOCKED** (partial) | real keyless signature, non-production identity (`rc2/release-run-49840221841-sign-candidate.log`); production path needs O-17/O-18 |
| K02 | PASS (independently verified) | 26/26 real-signature cases incl. the foreign-repository bundle (sigstore/gitsign v0.18.0) and offline verification (`rc2/release-run-49840221841-verify-candidate.log`) |

---

### v0.1.1-rc.1 (superseded; reviewed: G19 FAIL)

**Candidate `v0.1.1-rc.1`:** commit
`d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293`, tree
`c0a9f7d39ad186edfb49702cc8652dfb0c08243e92ef78bcd0d31a3d8344dddf`
(branch `implementation-v011`). Hosted CI run **49784098892** (25/25 jobs
success); release workflow run **49784098851** (non-production candidate
path: policy, build, rebuild, compare, sign-candidate, verify-candidate
success; sign-release, publish, verify-published skipped by design).
Evidence: `docs/evidence/v011/rc1/`. Not published, not tagged, not merged.

| Artifact | SHA-256 | Size (bytes) |
|---|---|---|
| `santa-0.1.1-x86_64-linux-musl` | `dbd6c262b38823b8766d2c0939ba75cc595c710da415ae5a5eacc60a755f3eaf` | 7,999,248 |
| `santa-0.1.1-aarch64-linux-musl` | `73b6d7e7f7c7b493be894b4066e8faa4e20ba15c716dd58fb726b4a0d391404b` | 6,933,632 |
| `santa_0.1.1_amd64.deb` | `0837143e2f4d67d2a542d0ef4df775304d916dd91a80996ff99b9b833a1658dc` | 3,015,656 |
| `santa_0.1.1_arm64.deb` | `a02dcc50413ab5a5a556d91d1418f0e76c756d4bc1cda9dcc9f765f9fc7c5975` | 2,671,028 |
| `santa-0.1.1-1.x86_64.rpm` | `6ac7f23872f4f61e8c9bcd87e20901c078b64902f6af43ef5bddd12be3e9be0d` | 3,262,540 |
| `santa-0.1.1-1.aarch64.rpm` | `45ae26e35a2546e678ccdcade7ceb3d1274dbe9ed36177441e1cb86222a0589d` | 3,101,531 |

All other digests: `docs/evidence/v011/rc1/SHA256SUMS` (signed by the
candidate identity, bundle `SHA256SUMS.sigstore.json` in the same
directory). Every package embeds exactly the standalone binary as
`/usr/bin/santa` (independent extraction, `scripts/santa_release.py`).

Local gate run on the signed candidate set (`tests/run-gates.sh`,
`docs/evidence/v011/rc1/gates-local/`): 40 of 41 gates rc=0 (fmt, clippy,
5 × suite, rustdoc, deny, audit, exact-commit/tree/asset secret scans,
MB-3 regression, all-ref audit, private-context scan, release verification,
offline smoke, three client matrices, static export, isolation, disk full,
recovery-trust + self-test, rename race, containment in both modes,
package lifecycle on 8 distributions, saturation, overload, perf, A/B);
`availability-review` could not run on this host (Python 3.14 strict X.509
rejects the harness's test CA) and passed in hosted CI.

### Gates

| Gate | Status | Evidence |
|---|---|---|
| G00 | PASS | spec Chapter 18 integrated (`docs/SANTA-SPEC-01.md` 18.0); baseline verified (`phase0/baseline-identity.log`); toolchains pinned; decisions D-18…D-28, owner decisions O-16…O-21 (`STATE.md`) |
| G01, G02 | PASS (hosted) | real APT, DNF, Zypper install from Santa repositories with verification, x86_64 and native arm64 (`ci-run-49784098892/native-clients.log`, `arm64-native.log`) |
| G03 | PASS (hosted) | static x86_64 and aarch64 builds, no `INTERP`/`NEEDED` (`candidate.log`), offline minimal-root smoke on both architectures natively (`native-clients.log`, `arm64-native.log`) |
| G04–G13 | PASS (hosted, local) | full suite (137 passed, 1 ignored = reviewer's N3-01 demonstration) in `checks.log`; five consecutive local runs at the candidate (`rc1/suite5-local.txt`); client matrices incl. publication transitions, rollback, tamper and expiry negatives on both architectures; static export; recovery |
| G14 | PASS (hosted, local) | fuzz smoke 9 targets × 60 s (`fuzz-smoke.log`; local `fuzz-smoke-local.log`); new targets `http_validators` (found F-2, fixed) and `digest_parse` |
| G15 | PASS (hosted) | `tests/isolation.sh` (`native-clients.log`) and P03 below |
| G16 | PASS (hosted) | disk exhaustion, offline smoke, recovery with current trust material, containment in both modes, unsafe inventory (`native-clients.log`, `checks.log`) |
| G17 | PASS (hosted) | complete declared matrix (`docs/COMPATIBILITY.md`): x86_64 and **native** arm64 servers and clients; no emulation exception used |
| G18 | PASS (local) | binaries 7.6 / 6.6 MiB (< 20 MiB); idle RSS manage 6,396 KiB, serve 3,588 KiB (< 30 MiB); 64 × 512 MiB streams correct; A/B vs v0.1.0 1,195.8 vs 1,192.4 MiB/s median; no regression (`docs/evidence/v011/perf/`) |
| G19 | **FAIL** (independent review 2026-12-16, `docs/INDEPENDENT-REVIEW-V011.md`) | automated parts PASS and independently reproduced; F-1 independently verified as resolved; **NF-1** (package scripts reuse an unvalidated `santa-serve` group, e.g. gid 0) is a release-blocking §18.5 defect: remediation `v0.1.1-rc.2` and targeted re-verification required |
| G20 | **BLOCKED** | requires owner authorization, production signing and publication, post-publication verification (O-17, O-18) |
| M01 | PASS | `maintenance_v011::rp01_*` (CLI and API, valid/prefixed/absent/malformed/unauthorized); recovery-trust RP-01 check |
| M02 | PASS | serve unit tests with a controlled clock; `maintenance_v011::rp03_*`; APT/DNF/Zypper refresh, transition, rollback and tamper tests with verification on both architectures |
| M03 | PASS (hosted) | `tests/recovery-trust.sh` 13 checks; self-test 5/5; CI step `mb1_injected` outcome `failure` and the assertion step (`native-clients.log`) |
| M04 | PASS (hosted) | deterministic exhaustion (`serve.openat2_eagain:<n>`: 503 GET/HEAD, 31 → 200); rename race 20,000 × 200; swap race in `openat2` and forced fallback modes with zero outside content, bounded RSS and descriptors on x86_64 and arm64 (`native-clients.log`, `arm64-native.log`); F-1 found and fixed |
| M05 | PASS (hosted) | `tests/secret-scan-history.sh` 11/11; exact-commit history scan of the candidate (`checks.log`); separate all-ref audit |
| P01 | PASS | six installables present; metadata, architecture, version, license, natively-unsigned label and payload identity checked by `scripts/verify-release.sh` (`rc1/local-verification.log`) |
| P02 | **FAIL** (independent review: NF-1) | lifecycle, adoption and conflict scenarios PASS in 16 hosted jobs and independently on 4 distributions (`docs/evidence/review-v011/p02-*.log`); conflicting-account safety incomplete (NF-1); NF-2/NF-3 LOW |
| P03 | PASS (hosted) | booted systemd: Ubuntu 24.04 runner VMs (systemd 255; x86_64, arm64) and AlmaLinux 9.9 KVM VM (systemd 252), 72 checks each (`systemd-deb_*.log`, `systemd-rpm.log`); disposable hosted VMs |
| P04 | PASS (hosted, local) | byte-identical installables, build-info and SBOMs across two clones, an independent hosted runner and the local host (`rc1/reproducibility.txt`); SBOM/provenance/manifest coverage verified |
| K01 | **BLOCKED** (partial) | real keyless signature by the authorized workflow with the **non-production** candidate identity, no persistent key (`rc1/release-run-49784098851-sign-candidate.log`); production identity `refs/tags/v0.1.1` and the protected release path require owner configuration (O-17) and authorization (O-18) |
| K02 | PASS (independently verified, `docs/INDEPENDENT-REVIEW-V011.md` §10) | 23/23 real-signature cases in hosted CI; reviewer: 22/23 locally, offline case in a network-less container, additional foreign-repository negative; migration documentation (`docs/RELEASE-SIGNING.md` §6; NF-8 LOW) |
| K03 | **BLOCKED** | requires publication |




---

# v0.1.0 — acceptance evidence (historical, unchanged)

Traceability from SANTA-SPEC-01 gates and requirements to evidence. This is
not a specification. Status values: `PASS`, `FAIL`, `BLOCKED`, `NOT RUN`.
*spike* = Phase 0 prototype (`examples/feasibility.rs`); *RC* = release
candidate binary (`dist/`, hashes in §RC). Logs live in `docs/evidence/`.

**Current state: v0.1.0 released 2026-12-16** (tag `v0.1.0`). Release source commit
`b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`
(production code identical to `0.1.0-rc.4` `28c33d8`; rc.4 = rc.3 plus the
RP-02 fix). Release state and remaining prerequisites:
`docs/RELEASE-READINESS-V010.md`. Gate evidence for the release artifacts:
`docs/evidence/release/` (local, `tests/run-gates.sh`) and hosted CI run
49651797600; rc.4 evidence in `docs/evidence/rc4/`. Earlier logs
(`docs/evidence/rc3/`, `rc2/`, `rc/`) are history and **not** evidence for
the release. Reviews and remediations: `docs/INDEPENDENT-REVIEW-V010.md` →
`docs/REMEDIATION-V010-RC2.md` → `docs/INDEPENDENT-REVIEW-V010-RC2.md` →
`docs/REMEDIATION-V010-RC3.md` → `docs/INDEPENDENT-REVIEW-V010-RC3.md`.

Environment for all local runs: 4 vCPU x86_64 (Intel i7-6600U), 19 GiB RAM,
ZFS, Linux 7.0 host, Docker 29.10; hosted CI: GitHub Actions `ubuntu-24.04`.
Every container image is pinned by digest in `tests/images.lock`
(per-platform digests for emulated arm64); matrix logs record readable
name, image reference, platform, emulation and the full binary digest.

## Gate status (v0.1.0 release commit `b3722e9`)

| Gate | Status | Evidence |
|---|---|---|
| G00 | PASS | reviews preserved unchanged (`dedc039`, `acf6696`, `d6f2b9f`); toolchain and `Cargo.lock` pinned; `cargo deny` ok |
| G01, G02 | PASS | APT and RPM capabilities on the release binary (`release/gates/matrix-*.log`, CI native-clients) |
| G03 | PASS (aarch64 emulated; O-09 exception for v0.1.0) | `release/elf-static.log`, `release/gates/offline-smoke.log`, `aarch64-smoke.log`, `matrix-arm64-server.log` |
| G04 | PASS | 5 × (125 passed / 0 failed / 1 ignored — the reviewer's N3-01 demonstration) at the release commit (`release/gates/suite-1..5.log`); CI checks |
| G05 | PASS (arm64 emulated; O-09) | matrix 142/53/37/88/37 PASS, 0 FAIL; CI native-clients (8) and arm64-emulated (7) |
| G06 | PASS | N-01 independently verified on rc.3 (unchanged since); RPM clients |
| G07 | PASS | `santa verify`, `gpgv`/`sqv` |
| G08–G12 | PASS | suite |
| G13 | PASS (finite capacity accepted, O-11; RP-03 known issue, O-15) | availability tests, `release/gates/saturation.log`, `overload.log`, `release/gates-rp-02-rename-race.log` |
| G14 | PASS | CI fuzz smoke (7 targets) on the release commit; targeted campaigns on rc.3 (`remediation-rc3/fuzz-targeted.log`) |
| G15 | PASS (identity separation; booted systemd not verified) | `release/gates/isolation.log` 23/0 |
| G16 | PASS | `release/gates/diskfull.log` 10/0, crash tests |
| G17 | **PASS by owner exception** | full declared matrix with 0 failures; arm64/aarch64 emulated, accepted for v0.1.0 only (O-09); tested distributions only, no RHEL/SLES claim (O-06) |
| G18 | PASS | `release/gates/perf.log`, `serve-ab.log`: budgets met |
| G19 | **PASS** (release commit `b3722e9`) | Final independent RP-02 verification 2026-12-16 (`docs/INDEPENDENT-REVIEW-V010-FINAL.md`, evidence `docs/evidence/review-final/`): RP-02 reproduced on rc.3 and resolved in the release binary; containment unchanged in both modes under concurrent mutation; no other production change since rc.3; fmt, clippy, 2 full suite runs (126 tests), rustdoc, deny, audit PASS at the release commit; byte-identical independent rebuild = hosted CI artifacts; hosted CI run 49651797600 success on `b3722e9` |
| G20 | **PASS** (published 2026-12-16) | reproducible (local double build and hosted CI byte-identical); production signature by the Santa release signing key `7C1903E97925328AB47F5E1CA2CF5A981D6725B6` verified (`release/production-signature-verification.log`); owner authorization O-08; tag `v0.1.0` (signed) on `b3722e9`; GitHub release with 10 assets; post-publication download, signature, checksum, provenance, tag, source and offline-install verification PASS (`release/post-publication-verification.log`) |

### rc.3 gate status (history)

| Gate | Status | rc.3 evidence |
|---|---|---|
| G00 | PASS | review material preserved unchanged (`dedc039`, `acf6696`); toolchain pinned (1.94.0, `Cargo.lock`); `cargo deny check` ok (`rc3/deny.log`); owner decisions in `STATE.md` |
| G01 | PASS | APT capabilities on rc.3 binaries (`rc3/matrix-*.log`) |
| G02 | PASS | RPM capabilities on rc.3 binaries; `tests/backends.rs` in the suite |
| G03 | PASS (x86_64 native; aarch64 emulated, labeled) | `rc3/offline-smoke.log`, `rc3/aarch64-smoke.log`, `rc3/matrix-arm64-server.log`; static ELF, no `PT_INTERP`/`DT_NEEDED`, runs in `FROM scratch` (`remediation-rc3/elf-static.log`) |
| G04 | PASS | five consecutive full suite runs at the RC commit, each 122 passed / 0 failed / 0 ignored (`rc3/suite-1..5.log`) |
| G05 | PASS (amd64 native; arm64 emulated) | `rc3/matrix-server-*.log` 142/53/37 PASS, `rc3/matrix-arm64-*.log` 88/37 PASS, 0 FAIL |
| G06 | PASS | N-01 independently verified fixed on rc.3 (`docs/INDEPENDENT-REVIEW-V010-RC3.md` §2.1; `tests/review_rc2.rs`, `tests/review_rc3.rs`); matrix RPM clients; `tests/remediation_rc3.rs` |
| G07 | PASS | suite; `santa verify` offline (`rc3/offline-smoke.log`); `gpgv` of aarch64-served metadata (`rc3/aarch64-smoke.log`) |
| G08 | PASS | suite (`tests/manager.rs`, `tests/e2e.rs`, `tests/remediation_rc2.rs`, `tests/remediation_rc3.rs`) |
| G09 | PASS | suite (fault injection, real aborts, interrupted activation), matrix transitions, `rc3/static-export.log`, 64×512 MiB downloads (`rc3/perf.log`) |
| G10 | PASS | suite (GC, backup/restore, retention, catalog v1→v2 migration with backup) |
| G11 | PASS | suite (`tests/contract.rs`, mTLS/scope tests, scope before body) |
| G12 | PASS | suite (CLI exit codes, uploads) |
| G13 | PASS (inherent finite-capacity limit; owner acknowledgement O-11 pending, not accepted by the reviewer) | N-02 independently verified on the rc.3 binary (`docs/evidence/review-rc3/`); `tests/availability.rs`, `rc3/saturation.log`, `rc3/overload.log` |
| G14 | PASS | targeted fuzzing of rc.3-modified code, 1,620 s, 0 crashes (`remediation-rc3/fuzz-targeted.log`); negative tests |
| G15 | PASS (identity separation) | `rc3/isolation.log` 23/0; booted-systemd sandbox not verified |
| G16 | PASS | `rc3/diskfull.log` 10/0, crash tests, tamper detection |
| G17 | **BLOCKED** (owner disposition) | full declared matrix on rc.3 with 0 failures; arm64/aarch64 parts emulated (S-141 → O-09); EL/openSUSE via labeled derivatives (O-06) |
| G18 | PASS (budgets met) | `rc3/perf.log`, `rc3/serve-ab.log` (`docs/REMEDIATION-V010-RC3.md` §10) |
| G19 | **PASS** | Independent re-verification of rc.3 performed 2026-12-15 on `387a5c8` (`docs/INDEPENDENT-REVIEW-V010-RC3.md`, evidence `docs/evidence/review-rc3/`): N-01…N-05 verified fixed; all mandatory findings of the rc.1 and rc.2 reviews resolved; fmt, clippy, 2 full suite runs (122 tests), rustdoc, deny, audit, SBOM, byte-identical independent rebuild, provenance, secret/history scan PASS. Non-blocking: N3-01 (LOW, recovery documentation). Hosted CI (O-07) is a separate release prerequisite |
| G20 | **BLOCKED** | reproducible double build (independently reproduced), provenance, negative provenance tests, test-signed checksums, offline verification PASS (§RC rc.3); production signing identity (O-03) and publication authorization (O-08) outstanding |

### rc.2 gate status (history, not evidence for rc.3)

Recorded for rc.2 (`39e09b9`) and independently re-reviewed on 2026-12-15
(`docs/INDEPENDENT-REVIEW-V010-RC2.md`): G06 BLOCKED by N-01, G13
conditional on N-02, G17/G19/G20 BLOCKED, others PASS. Full table in git
history (`docs/ACCEPTANCE.md` at `acf6696`).

### rc.1 gate status (history)

As recorded before remediation: G00–G16 and G18 PASS, G17/G19/G20
BLOCKED; independent review of `abfa226` found 7 release blockers
(R-01, R-02, R-03, R-04, R-11, R-12, R-14). Details in git history
(`docs/ACCEPTANCE.md` at `dedc039`).

> **Note.** The detailed sections from here to "Supply chain" describe the
> method and the rc.2 measurements; the methods are unchanged for rc.3.
> rc.3 results are in the gate table above, in `docs/evidence/rc3/` and in
> `docs/REMEDIATION-V010-RC3.md` §8–§11 (tests, fuzzing, gates, resources,
> artifacts).

## G00 — Dependency and license assessment

Candidates were evaluated in scratch crates via `cargo metadata`/`cargo tree`
(2026-12-14) and by reading the verification code paths of `rpm` and `pgp`.

| Candidate | Version | License | Crates | Native code | Result |
|---|---|---|---|---|---|
| `pgp` (rPGP) | 0.22.1 | MIT OR Apache-2.0 | 189 | none | **Selected** |
| `sequoia-openpgp` | 2.6.0 | LGPL-2.0-or-later | 95 | nettle (C) | Rejected: copyleft + C |
| `rpm` | 0.30.2 | Apache-2.0 OR MIT | 220 | opt. liblzma/zstd | Rejected: verifies re-serialized header bytes; buffers payload; pins `pgp` 0.20 |
| `debian-packaging` | 0.18.0 | MPL-2.0 | 437 | xz/zstd/bzip2 C, ring 0.16 | Rejected: footprint/network stack/C |
| `createrepo_rs` | 0.1.9 | GPL-2.0-or-later | 98 | SQLite/xz/zstd | Rejected: license |
| `rpmrepo_metadata` | 0.9.1 | MPL-2.0 | 81 | liblzma/zstd | Rejected: C; small generation scope |
| `rusqlite` bundled | 0.44 | MIT | — | SQLite 3.55.0 (allowed exception) | Selected |
| `rustls` + `ring` | 0.23 / 0.17 | Apache-2.0/MIT/ISC | — | ring C/asm | Selected |
| `hyper`, `tokio` | 1.x | MIT | — | none | Selected |
| `flate2`(miniz), `lzma-rs`, `ruzstd` 0.9.1, `tar` | — | MIT/Apache | — | none | Selected |

Policy (`deny.toml`): permissive licenses only; `cargo deny check` →
advisories ok, bans ok, licenses ok, sources ok. Justified advisory
exceptions (rc.2 wording, `deny.toml` = `.cargo/audit.toml`):
RUSTSEC-2023-0071 (rsa; no RSA private-key operation is reachable — Santa
generates and loads Ed25519 signing keys only, RSA is used for public-key
verification; `remediation/r11-reachability.txt`), RUSTSEC-2026-0387
(crypto-bigint via pgp; no secret-key operations on those curves),
RUSTSEC-2026-0620 (curve25519-dalek AVX-512 backend; only with nightly).
Fixed by upgrade: RUSTSEC-2026-0344 (ruzstd decompression bomb → 0.9.1),
RUSTSEC-2026-0459 (bundled SQLite → rusqlite 0.44 / SQLite 3.55.0).

## G01 / G02 — Feasibility (*spike*)

APT: spike-built repositories served by stock nginx on an internal network;
Debian 12 (apt 2.6.2/gpgv), Debian 13 (apt 3.0.4/sqv), Ubuntu 22.04 (2.4.15),
Ubuntu 24.04 (2.8.4): 11/11 each — install with `Architecture: all`
dependency, older version, upgrade, xz/zstd/gzip/none archives, Pre-Depends,
epoch; rejection of tampered package (`Hash Sum mismatch`), tampered
`InRelease` (`BADSIG` / "Message has been manipulated"), untrusted signer
(`NO_PUBKEY` / "Missing key"), expired metadata ("is expired").

RPM: fixtures built and signed by `rpmbuild`/`rpmsign` with ephemeral keys
(rpm 4.16.1.3/GnuPG 2.3.3 and rpm 6.0.2 formats; Ed25519 + RSA-3072
trusted, Ed25519 untrusted, unsigned). `tests/backends.rs`: trusted
signatures verify; untrusted, unsigned, out-of-repository-trust, payload
flip, truncated/extended payload, header flip and header flip with
recomputed unsigned digest are rejected with the intended codes. Clients
AlmaLinux 9.9 (dnf 4.14.0), AlmaLinux 10.3 (dnf 4.20.0), Fedora 43 (dnf5
5.2.18), openSUSE Leap 16.0 (zypper 1.14.102): 10/10 each with
`gpgcheck=1`, `repo_gpgcheck=1`, `pkg_gpgcheck=1`, `skip_if_unavailable=False`.
Finding D-07 (DNF ≥ 4.19/DNF5 skip filelists) fixed.

## G03 — Portability

* `scripts/build-release.sh` builds `--locked --release` static musl
  binaries in digest-pinned cross images with rust 1.94.0 (§RC).
* ELF: x86_64 `static-pie`, aarch64 `statically linked`; no `PT_INTERP`, no
  `DT_NEEDED` (`rc2/elf-static.log`).
* Minimal root: the x86_64 binary runs in an empty `FROM scratch` image
  (`--version`, `key generate`; `rc2/elf-static.log`), and the full offline
  smoke runs with `--network none` (`rc2/offline-smoke.log`).
* aarch64: `tests/aarch64-smoke.sh` runs init, key generation, manage,
  APT+RPM publication, untrusted-RPM rejection, serve, traversal refusal
  under **qemu-aarch64 7.2 user emulation (explicit invocation, no binfmt)**;
  outputs verified independently by `gpgv`. Labeled emulation evidence.
* Crypto profile proven on all clients: OpenPGP v4 EdDSA Ed25519, SHA-512
  (rc.2: the only signing profile Santa can generate or load).

## Client matrix (*RC*: rc.2 binaries, `docs/evidence/rc2/`)

`tests/clients/matrix.sh <server> <clients…>`: `santa manage` and `santa
serve` run as distinct non-root users (setpriv, no-new-privs, no caps) in the
server container; clients on an internal network without Internet. Per APT
client: install newest with dependencies, maintainer script on client only,
older version, upgrade, zstd/none archives, Pre-Depends, epoch, relationship
fields; tampered package, tampered `InRelease`, wrong `Signed-By` anchor,
expired metadata (`Acquire::Max-ValidTime=1`, stricter than default)
rejected; install from superseded indexes after a publication switch
(retained paths); new generation after refresh; rollback visible as fresh
generation. Per RPM client: the same plus rich and file dependencies,
rpm-6-format package, untrusted package-signing key rejection, metadata
without/with wrong anchor rejection.

| Server | Clients | Checks | Log |
|---|---|---|---|
| Debian 12 x86_64 | Debian 12 (apt 2.6.2), Debian 13 (3.0.4), Ubuntu 22.04 (2.4.15), Ubuntu 24.04 (2.8.4), AlmaLinux 9.9 (dnf 4.14.0, rpm 4.16.1.3), AlmaLinux 10.3 (dnf 4.20.0, rpm 4.19.1.1), Fedora 43 (dnf5 5.2.18, rpm 6.0.2), openSUSE Leap 16.0 (zypper 1.14.102, rpm 4.20.1), all x86_64 | 142 PASS / 0 FAIL | `matrix-server-debian12.log` |
| AlmaLinux 9.9 x86_64 (EL9 derivative) | Debian 13, AlmaLinux 9.9, openSUSE Leap 16.0 | 53 / 0 | `matrix-server-almalinux9.log` |
| Debian 13 x86_64 | Ubuntu 24.04, Fedora 43 | 37 / 0 | `matrix-server-debian13.log` |
| Debian 12 x86_64 | **arm64 (emulated):** Debian 12, Ubuntu 24.04, AlmaLinux 9.9, Fedora 43, openSUSE Leap 16.0 | 88 / 0 | `matrix-arm64-clients.log` |
| Debian 12 **aarch64 (emulated)**, aarch64 binary | arm64 (emulated): Debian 12, AlmaLinux 9.9 | 37 / 0 | `matrix-arm64-server.log` |
| nginx (non-Santa) serving a product export; Santa receiving host via `santa activate` | Debian 13, AlmaLinux 10.3, Ubuntu 24.04 | 24 / 0 | `static-export.log` |

Counts include the two server-side import refusals of each run and are
identical to rc.1 (same images by digest). Labels: AlmaLinux = Enterprise Linux derivative (not RHEL); openSUSE Leap
16.0 = community distribution (not SLES). arm64/aarch64 rows run under qemu
user emulation (binfmt registered with owner authorization, O-02).

## Security (G14–G16)

* Threat model coverage (S-100): anonymous attacker → `tests/e2e.rs`
  serving section (traversal, encoded traversal, dot paths, symlink escape,
  methods, header bounds), `src/serve.rs` tests (both containment modes);
  malicious publisher → trust/coordinate tests, maintainer scripts never
  executed (fixtures with scripts imported; only clients run them);
  malformed input → bounded parsers, RPM header work budget, decompression
  limits, fuzzing; compromised serve → isolation proof; interrupted
  mutation/disk exhaustion → fault injection, real aborts, `diskfull.sh`;
  dependency compromise → lockfile, `cargo deny`, SBOM.
* Fuzzing (`fuzz/`): deb_parse, rpm_parse, control_parse (with re-emission
  invariant), serve_path (containment invariants), manifest_inventory
  (inventory/manifest/signature/certificate parsing and the rc.2
  verification policy over a fixed trust set) and, new in rc.2,
  rpm_extract (verification and payload extraction path). rc.2 targeted
  campaign, seeded from the committed `fuzz/seeds/`: rpm_extract 300 s,
  manifest_inventory 300 s, rpm_parse 180 s, serve_path 120 s, deb_parse
  120 s, control_parse 60 s, 0 crashes/leaks/timeouts
  (`remediation/fuzz-targeted.log`). The CI workflow runs a nightly
  campaign (not yet executed on a CI host, O-07).
* Isolation (`rc2/isolation.log`, rc.2 binary): both roles non-root, CapEff 0, NoNewPrivs 1,
  different users; the serving identity cannot list/read private root,
  catalog, objects, keys, socket directory or socket, cannot create, modify,
  replace or delete published content, cannot read the management
  environment; the management identity owns no TCP sockets; serve owns only
  its listener and no outbound connections; serve answers HTTP 200 after
  management shutdown; `systemd-analyze verify` passes, offline exposure
  1.3 (manage) / 1.4 (serve). Limitation: systemd sandboxing not exercised
  under a booted systemd.
* Unsafe: Santa-owned code forbids `unsafe`; transitive inventory in
  `remediation/unsafe-inventory.txt`, generated by
  `scripts/unsafe-inventory.py` (C: SQLite, ring).
* Availability (rc.2, review R-03/R-04/R-10): `tests/availability.rs`
  and the reviewer's harness on the rc.2 binary (`rc2/availability.log`):
  4 stalled readers no longer starve a fresh request (200 OK after 5.0 s
  instead of a 20 s timeout); reader-scope slow bodies and unauthenticated
  holders no longer delay local administration (0.0 s instead of a 60 s
  timeout).
* Package-signing trust (rc.2, R-02): current trust is enforced at draft,
  snapshot, promotion, publication, refresh, rollback and export
  (`tests/remediation_rc2.rs`).
* Residual threats are documented in `docs/OPERATIONS.md` §11–§12: many
  source addresses reading slowly can still consume serving capacity up
  to `max_connections`; clients sharing one address are limited to
  `max_connections_per_ip`; denial audit records can grow under sustained
  unauthorized mTLS attempts; validly signed malicious content; trust
  withdrawal cannot recall packages already distributed.

## Resources (G18)

`tests/perf/perf.sh` on the rc.2 release binary (`rc2/perf.log`; first
run with the harness defect: `rc2/perf-attempt1.log`) and an A/B serving
comparison with the rc.1 binary on one published tree
(`tests/perf/serve-ab.sh`, `rc2/serve-ab.log`). Values in KiB unless noted.

| Metric | Budget | rc.2 | rc.1 |
|---|---|---|---|
| Stripped binary x86_64 / aarch64 | < 20 MiB | 7,798,544 B (7.4 MiB) / 6,737,024 B (6.4 MiB) | 7,687,952 / 6,671,488 B |
| Idle RSS manage (30 s median) | < 30 MiB | 5,144 (5,192 in the first run) | 4,592 |
| Idle RSS serve (30 s median) | < 30 MiB | 2,996 (3,044) | 2,760 |
| Peak RSS manage (10k publish + 512 MiB import/publish) | not budgeted | 33,288 | 32,816 |
| 64 concurrent 512 MiB downloads, A/B, 3 rounds | correct hashes, bounded memory | all correct; 202.5 / 225.2 / 203.4 MiB/s; serve peak 18.3–19.0 MiB | all correct; 209.2 / 220.3 / 219.2 MiB/s; serve peak 13.4–16.1 MiB |
| 64 × 512 MiB from one address with default limits | — | 32 completed, 32 refused (503, per-address cap 32), 0 errors | (no cap) |
| 128 concurrent small downloads | correct | all correct, p95 0.02 s | all correct, p95 0.01 s |
| 10,000 generic imports (sequential, socket) | — | 46.3 s, p50 4.21 ms, p95 7.99 ms | 44.3 s, p95 8.45 ms |
| Pagination over 10,000 records | page ≤ 1000 | 10 pages, 0.35 s | 0.38 s |
| Draft PUT 10,000 members / publish | — | 0.47 s / 17.0 s | 0.58 s / 16.2 s |
| 512 MiB streamed import | no proportional memory | 7.1 s (72 MiB/s); manage peak 30.2 MiB | 7.7 s |
| 3 repeated identical 512 MiB imports | dedup | object store apparent size unchanged (524,522) | unchanged |
| Storage | — | objects 583 MB, catalog 8.4 MB, published 764 MB | same |

Method: idle RSS = median of 30 one-second `VmRSS` samples after start;
peaks = `VmHWM`; loopback TCP; the comparable download runs disable the
per-address cap because one load generator simulates many clients from
127.0.0.1. No throughput/p95 targets are asserted (S-120). Both roles are
within budget. Observed cost of rc.2's progress-aware connection handling:
≈ +3 MiB serve peak at 64 concurrent streams and a median throughput 7 %
below rc.1 in this A/B (ranges overlap, n = 3).

## Supply chain (G19)

rc.2 at the RC source commit (`rc2/static-gates.log`): fmt `--check`,
`clippy -D warnings` (all targets, fault-injection feature),
`RUSTDOCFLAGS=-D warnings cargo doc`, `cargo deny check` (advisories,
bans, licenses, sources ok), `cargo audit` (clean with the three
documented ignores), gitleaks (digest-pinned) over all commits: no leaks;
a private-context scan over all reachable blobs and commit messages: 0
hits. Full suite 5 consecutive runs green (`remediation/suite-5x.log`).
SPDX 2.3 SBOM per artifact from the actual normal-dependency graph (178
packages incl. the SQLite 3.55.0 amalgamation and ring C/asm with source
checksums). Reproducibility and provenance: §RC. CI workflow
`.github/workflows/ci.yml` (actions pinned by commit, gitleaks by digest)
encodes the same gates; **it has not run on a CI host** (O-07).

Independent review: performed 2026-12-14 by an independent review agent
(Claude Code, distinct from the implementing agent) on `abfa226`; see
`docs/INDEPENDENT-REVIEW-V010.md`. Remediation: `docs/REMEDIATION-V010-RC2.md`.
Independent re-review of rc.2: performed 2026-12-15 by the same independent
review agent on `39e09b9` (`docs/INDEPENDENT-REVIEW-V010-RC2.md`). Outcome:
**G19 stays BLOCKED** — N-01 (package-signing subkey revocation not
re-evaluated after import) is release-blocking; N-02 (residual serving
capacity exhaustion, serialized admission) requires an owner decision; CI
has not run (O-07).

## Release artifacts (v0.1.0)

Unsigned v0.1.0 artifacts of the release commit `b3722e9`, their hashes,
provenance and reproducibility (local double build and hosted CI
byte-identical): `docs/RELEASE-READINESS-V010.md` §7–§8 and
`docs/evidence/release/artifacts/`. rc.4 artifacts:
`docs/evidence/rc4/artifacts/`.

## RC — release candidate evidence (rc.3)

| Item | Value |
|---|---|
| Source commit | `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808`, tree `87550af2711ad9e848405bd896519efc7a7e455e19722edac2c238b2f289a2e6`; `git archive` sha256 `63fd623c2ca1d4cfc584d29ff37401d6a0180f022a43777e12063fafaca48f74`; `Cargo.lock` sha256 `a3041f8b45976759351bf11b9b94ef8e5255c82dcda0adb2de6393248d8c2137` |
| `santa-0.1.0-rc.3-x86_64-linux-musl` | sha256 `c93e21723e5041e7d5889b9afc1f8334869f2035c05800cfd6ff9e0ced584839`, 7,991,056 B |
| `santa-0.1.0-rc.3-aarch64-linux-musl` | sha256 `8af6a6c29ce29c70d0fcc722cc171520f4b2476549ecc404723c1838159c7e3c`, 6,933,632 B |
| Reproducibility | two fresh-clone builds per architecture, byte-identical (`rc3/artifacts/provenance.json`) |
| SBOM, provenance, checksums | `rc3/artifacts/` |
| RC signature | ephemeral **RC test key** `31346E4B5A3236510F8B2F84DAF37E7B28353BE0`; **not a production identity, no production authenticity claimed** |
| Verification | `rc3/provenance-verify.log` VERIFY OK; `rc3/provenance-negative.log` 5/5 rejected |
| Runtime gates | `rc3/gates-status.txt`: all 29 steps rc=0 |

## RC — release candidate evidence (rc.2, history)

| Item | Value |
|---|---|
| Source commit | `39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f`, tree `ae7482620e8548cf0e424a66c0c7d79b3cf3f55ae5453e9f35e3110b99476256` (SHA-256 object format); `git archive` sha256 `30f23ff64e566819fa5efe8fa1c5accca5c1f2b34636cb10e1b9c5e91b1e91b2`; `Cargo.lock` sha256 `9387f35d6accbcd1e8d5a52c83f7c632e8b432d0bbbd8fc23d37737b7882eedd` |
| Embedded identity | `santa --version` and `GET /v1/version` report the commit and tree; every artifact embeds them (`verify-provenance.sh`) |
| Toolchain | rustc 1.94.0 (4a4ef493e 2026-03-02), cargo 1.94.0, `rust-musl-cross` images pinned by digest (`artifacts/provenance.json`) |
| `santa-0.1.0-rc.2-x86_64-linux-musl` | sha256 `52e03795d7658198c5ba9adcadb151937d7c73e1be956d635191573b124c43e1`, 7,798,544 B, static-pie, no PT_INTERP, 0 DT_NEEDED |
| `santa-0.1.0-rc.2-aarch64-linux-musl` | sha256 `5c53d28ba9ca260db93424cfd40833cb49c5d9c35b43713cb15998bff0befbc6`, 6,737,024 B, static, no PT_INTERP, 0 DT_NEEDED |
| Build method | `scripts/release-candidate.sh`: two independent `git clone --no-local` checkouts, `git archive` extraction (no working-tree input), fresh randomly named target volumes, `--locked` |
| Reproducibility | both architectures byte-identical across the two builds (`artifacts/provenance.json` `reproducibility`) |
| Provenance | `artifacts/provenance.json`, `artifacts/build-info-*.json` (machine-readable: commit, tree, archive and lock digests, builder images, toolchain, artifact digests) |
| SBOM | SPDX 2.3 per artifact (`artifacts/*.spdx.json`), 178 packages |
| Checksums | `artifacts/SHA256SUMS` (binaries, provenance, build-info) |
| RC signature | `artifacts/SHA256SUMS.asc` by an **ephemeral RC test key** `06B02510499F0311D91EBC460672FDB5BFDC34BC` (`artifacts/RC-TEST-SIGNING-KEY.asc`), private key discarded; **not a production identity, no production authenticity is claimed** |
| Verification | `scripts/verify-provenance.sh`: `sqv` in `debian:13 --network none`, all digests, commit/tree/lock/archive against the repository, embedded identity: VERIFY OK (`release-candidate.log`); negative cases (other commit, modified artifact, re-pointed provenance, tampered provenance) all rejected (`provenance-negative.log`) |
| Offline install/smoke | `debian:12 --network none`: checksums, init, key generation, manage, generic publish, `santa verify` OK (`offline-smoke.log`) |
| Runtime gates on these binaries | `gates-status.txt`: all rc=0 (offline smoke, matrix ×5, static export, isolation, disk full, aarch64 smoke, availability, perf) |
| First attempt | `release-candidate-attempt1.log` at `1ec62c5`: reproducibility established, then SBOM generation failed on a relative output path; fixed in `39e09b9` and rebuilt from scratch |

Not produced (owner-controlled): production signing of release artifacts,
publication/tag, independent re-review.

### rc.1 (history)

Built from `7798997`; x86_64 sha256
`da63ece53b3acab6a8cc0c828ec7330ec59588d9593b4257deecccd28a865a65`
(7,687,952 B), aarch64
`64c71cf4da36bddc978fb29f2000b014a16d4f25c9fc23d0fd1b0e39a90a0c0f`
(6,671,488 B); evidence in `docs/evidence/rc/`. The independent review
found that its build mounted the working tree and that the binary carried
no source identity (R-12).
