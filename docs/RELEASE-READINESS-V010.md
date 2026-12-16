# Santa v0.1.0 — release readiness

Status on 2026-12-16: **published.** Santa v0.1.0 was released from commit
`b3722e9` (tag `v0.1.0`, signed by the release key) with the production
signed artifacts; post-publication verification passed (§13). The sections
below record the state before publication; §13 records the outcome.

## 1. Final source identity

| Item | Value |
|---|---|
| Release source commit | `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`, branch `implementation-v010` (pushed with owner authorization O-07; not merged, not tagged) |
| Tree | `6a878b53948c6e8a845cf91ea0135264cd1634fc550bc45dbc4cc2e9631d5496` |
| Object format | SHA-256 |
| `git archive` / `Cargo.lock` sha256 | `eebb02c096999b7f10e487f98de96717d5df0f311c00d55dd3e359be180fbc34` / `8b131be01cd53def6e1c4f7cebacc4198556ec7befbf8ca0d35e652a468d8a71` |
| Version | `0.1.0` (`santa --version` embeds commit and tree) |

**Source delta to the independently reviewed rc.3 (`387a5c8`):**

| Area | Change | Reviewed? |
|---|---|---|
| Production code | `src/serve.rs` only: RP-02 bounded `openat2` EAGAIN retry and its unit test (rc.4, `30c29d2`) | **independently verified 2026-12-16** (§2) |
| Version metadata | `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`: `0.1.0-rc.3` → `0.1.0-rc.4` → `0.1.0` | no functional effect; changes only the version string in the binary |
| Release tooling | `scripts/release-candidate.sh` (`SANTA_RELEASE_SIGNING=external`), `scripts/verify-provenance.sh` (unsigned mode), `scripts/sign-release.sh` (new) | does not affect binaries; listed in the re-verification handoff |
| Tests and CI | `tests/recovery-trust.sh`, `tests/serve-rename-race.sh`, `tests/provenance-negative.sh`, `tests/run-gates.sh`, `tests/images.lock`, `tests/lib/images.sh`, `tests/clients/matrix.sh`, `tests/clients/server-ctl.sh`, `tests/review_v010.rs` (time-independent expiry test), `.github/workflows/ci.yml` | test infrastructure only |
| Documentation | N3-01 (`docs/OPERATIONS.md`), release documentation, evidence | — |

`git diff 28c33d8 b3722e9 -- src build.rs` is empty: the release commit's
production code is exactly rc.4. Two earlier commits carrying version 0.1.0
(`8457aaf`, `1ad8626`) were superseded before any artifact was kept,
because hosted CI failed on test-harness defects (§6).

## 2. Independent review status

| Item | Status |
|---|---|
| rc.1 review, rc.2 re-review, rc.3 final review | preserved unchanged (`dedc039`, `acf6696`, `d6f2b9f`) |
| G19 for rc.3 | **PASS** (`docs/INDEPENDENT-REVIEW-V010-RC3.md`); N-01…N-05 independently verified |
| Mandatory regression tests | all enabled; the only ignored test is the reviewer's N3-01 limitation demonstration, which CI runs explicitly |
| RP-02 (found by hosted CI after the review) | fixed in rc.4; **independently verified 2026-12-16** (`docs/INDEPENDENT-REVIEW-V010-FINAL.md`, preserved in `f5dace3`): reproduced on rc.3, resolved in the release binary, containment unchanged under concurrent mutation in both modes, byte-identical independent rebuild |
| **G19 for the release commit `b3722e9`** | **PASS** (final independent verification) |
| RP-01 (CLI `artifact show sha256:`) | owner decision O-13: documented workaround, fix in v0.1.1 |
| RP-03 (`Last-Modified` later than `Date` after >1 publication/s) | owner decision O-15: documented known issue, fix in v0.1.1 |

## 3. N3-01 disposition

**RESOLVED (documentation).** `docs/OPERATIONS.md` §9a states that
restoring a pre-revocation catalog together with backup-age certificates
re-authorizes the revoked key and loses later repository-scoped
withdrawals, and that Santa cannot reconstruct them. §10/§10a require:
publication disabled during recovery; catalog and objects restored; current
certificates and revocations obtained through an independent channel and
installed before the first start; trust policy and signer evidence
reconciled; authorization verified before publication resumes; publication
stays disabled if current trust cannot be established. The procedure was
checked against the reproduced behaviour with real processes
(`tests/recovery-trust.sh`: stale material re-authorizes the revoked
subkey and restores a withdrawn certificate; the documented procedure
keeps it refused and blocks refresh until the affected package is removed)
on rc.3 (`docs/evidence/release/n3-01-recovery-check-rc3.log`), rc.4
(`docs/evidence/rc4/n3-01-recovery-check.log`) and the release binaries in
hosted CI (run 49651797600, job `native-clients`).

## 4. Owner decision matrix

| ID | Decision | Status (2026-12-15) |
|---|---|---|
| O-03 | Production release signing | **Changed by the owner 2026-12-16:** key created by the implementing agent on the owner's instruction; fingerprint `7C1903E97925328AB47F5E1CA2CF5A981D6725B6`; signed and verified (§9) |
| O-04 | Security disclosure channel | **Decided and configured:** GitHub private vulnerability reporting, enabled on the owner's instruction and verified (`enabled: true`) |
| O-06 | Supported distribution matrix | **Decided:** tested systems only; no RHEL/SLES claim |
| O-07 | Push and hosted CI | **Authorized and done** (§6) |
| O-08 | Merge, tag, publish | **Authorized and executed 2026-12-16** |
| O-09 | arm64 evidence | **Decided:** emulated evidence accepted as an exception **for v0.1.0 only** |
| O-10 | Default per-address limit | **Decided:** 32 |
| O-11 | Finite capacity limitation | **Accepted** as documented |
| O-12 | Pre-release catalog schema incompatibility | **Accepted** |
| O-13 | RP-01 | **Decided:** workaround, fix in v0.1.1 |
| O-14 | RP-02 | fixed and independently verified (G19 PASS for `b3722e9`) |
| O-15 | RP-03 | **Decided:** known issue for v0.1.0, fix in v0.1.1 |

Scope and consequences of each decision: `STATE.md`.

## 5. Final compatibility matrix

`docs/COMPATIBILITY.md`. Native x86_64: servers Debian 12/13 and AlmaLinux
9; clients Debian 12/13, Ubuntu 22.04/24.04, AlmaLinux 9/10, Fedora 43,
openSUSE Leap 16.0. Emulated arm64/aarch64 (exception O-09): aarch64 server
Debian 12; arm64 clients Debian 12, Ubuntu 24.04, AlmaLinux 9, Fedora 43,
openSUSE Leap 16.0. No RHEL/SLES claim.

## 6. Hosted CI evidence

GitHub Actions in the project repository, workflow `ci`
(`.github/workflows/ci.yml`), all on `ubuntu-24.04` runners:

| Run | Commit | Result | Notes |
|---|---|---|---|
| 49612655482 | `c14e13b` | failure | every job failed at `actions/checkout`: it cannot clone SHA-256 repositories → plain `git clone` (`2047d59`) |
| 49613117724 | `2047d59` | failure | gitleaks: public fixture fingerprints in a new evidence log (ignored, `67560bb`); **Debian 13 client 404 for a published file → RP-02 production defect**; arm64 image pull "cannot overwrite digest" → per-platform pins (`159ca6d`) |
| 49618291479 | `28c33d8` (rc.4) | **success** | all 5 jobs: checks, fuzz-smoke, release-candidate, native-clients, arm64-emulated |
| 49631544237 | `8457aaf` | failure | native-clients: "tampered InRelease was accepted" on Ubuntu 22.04 — a harness false negative (APT received 304 and kept its verified copy, RP-03); harness fixed (`a6c68c0`); all other jobs passed |
| 49650729423 | `1ad8626` | failure (cancelled) | checks: `review_v010::expired_data_signature_is_rejected` — the fixture signature (2026-12-14, valid one day) had expired against the wall clock; test made time-independent (`b3722e9`) |
| **49651797600** | **`b3722e9` (release)** | **success** | all 5 jobs (§ below); artifacts byte-identical to the local build |

Jobs verified on the release commit (run 49651797600, 2026-12-15
21:28–21:44 UTC; each job cloned and logged commit `b3722e9…` and tree
`6a878b53…`; evidence `docs/evidence/release/ci-run-49651797600.json`):

| Job | Result |
|---|---|
| checks | fmt, clippy `-D warnings`, full suite (125 passed, 1 ignored), the reviewer's N3-01 demonstration run explicitly (3 passed), rustdoc, `cargo deny`, `cargo audit`, gitleaks over the full history, unsafe inventory |
| fuzz-smoke | 7 targets × 61 s (incl. `trust_material`), no crash |
| release-candidate | two fresh-clone builds per architecture byte-identical; provenance VERIFY OK; 5/5 negative provenance tests; static linkage |
| native-clients | 8 native x86_64 clients against the release binary (Debian 12/13, Ubuntu 22.04/24.04, AlmaLinux 9/10, Fedora 43, openSUSE Leap 16.0), static export, isolation, disk full, aarch64 smoke, offline smoke, N3-01 recovery, availability harness, saturation (uniform 503 after 10 s), package managers under admission limits |
| arm64-emulated | qemu binfmt registered on the hosted runner; 5 emulated arm64 clients against the x86_64 server and an emulated aarch64 server with 2 arm64 clients |

Not executed on hosted infrastructure: booted-systemd sandbox
verification (needs a booted systemd with root), native arm64 (O-09
exception).

## 7. Release artifact hashes (release commit `b3722e9`, unsigned)

| File | sha256 | Size |
|---|---|---|
| `santa-0.1.0-x86_64-linux-musl` | `45091f5257cda3c85b76fb6af800fe8954bf79c9d97eefc2f07157faca0cb881` | 7,991,056 B (static-pie) |
| `santa-0.1.0-aarch64-linux-musl` | `0ae544dd3cdd258b1ea898e6577fcc6d84b7afa40e29eebe16bfc4214ad7756b` | 6,933,632 B (static) |
| `provenance.json` | `3a4d2023809823386d5f80aadc20abb62fe0aed58cd0317dc7745d760e66e011` | `signing.mode = external` |
| `build-info-x86_64.json` | `977faa53cd524fcb63e2183c3b8d95488305a296406109d2150e3eabad0343fe` | |
| `build-info-aarch64.json` | `b428c67980d7bfcb5798cbe794c54e9a41568a4a7d3163ddc667e7c30b6f4a36` | |
| `santa-0.1.0-x86_64-linux-musl.spdx.json` | `7d89e70e983f6eaf513cd8e63d852f0b4b901ecf2ed9276474d05ab727b865c2` | SPDX 2.3, 178 packages |
| `santa-0.1.0-aarch64-linux-musl.spdx.json` | `5661ab0f78d0a4eb7dfcf064deefe0de1bc11e2875e65c35b204acaf661b31e5` | SPDX 2.3 |

`SHA256SUMS` covers all seven files above (binaries, SBOMs, provenance,
build-info); it is in `docs/evidence/release/artifacts/` together with
`SHA256SUMS.asc` and `SANTA-RELEASE-KEY.asc`. (Correction 2026-12-16: an
earlier version of this paragraph wrongly said that the SBOMs were not
covered.)

These are new artifacts; rc.3 and rc.4 hashes are not reused.

## 8. Build provenance and reproducibility evidence

| Check | Result |
|---|---|
| Local build (`SANTA_RELEASE_SIGNING=external scripts/release-candidate.sh`) | two fresh `git clone --no-local` checkouts, `git archive` input, fresh target volumes, digest-pinned builder images, rustc 1.94.0: **byte-identical** per architecture; VERIFY OK (unsigned mode) (`docs/evidence/release/release-build-raw.log`) |
| Hosted CI build of the same commit (run 49651797600) | binaries and build-info **byte-identical** to the local build; `provenance.json` identical apart from the `signing` field (CI: test mode) |
| Embedded identity | `santa 0.1.0 (source commit b3722e97…, tree 6a878b53…)` in `--version`, `/v1/version` and every artifact |
| Negative provenance tests | 5/5 manipulations rejected (local and CI) |
| Static ELF | x86_64 static-pie, aarch64 static; 0 `PT_INTERP`, 0 `DT_NEEDED`; runs in an empty `FROM scratch` image without network (`docs/evidence/release/elf-static.log`) |
| Offline execution | `tests/offline-smoke.sh` (`--network none`) PASS locally and in CI |
| Resource budgets (G18) | idle RSS manage 5,224 KiB / serve 3,052 KiB (budget < 30 MiB); binaries 7.6 / 6.6 MiB (< 20 MiB); 64 × 512 MiB downloads correct, A/B vs. rc.4 214.9 → 218.5 MiB/s median (`docs/evidence/release/gates/perf.log`, `serve-ab.log`) |
| Toolchain and dependencies | rust 1.94.0 (`rust-toolchain.toml`), `Cargo.lock` sha256 above, 178 packages in the SBOM; `cargo deny`, `cargo audit` clean |

## 9. Production signing status

**Signed and verified (2026-12-16).** At the owner's instruction (O-03 as
changed on 2026-12-16) the implementing agent created the Santa release
signing key — OpenPGP v4 Ed25519, no expiry, "Santa release signing key
(v0.1.x)", fingerprint **`7C1903E97925328AB47F5E1CA2CF5A981D6725B6`** — in
a dedicated GnuPG directory outside the repository, kept a revocation
certificate, and signed the unchanged release directory with
`scripts/sign-release.sh`. No artifact was rebuilt or replaced.

Verification (`docs/evidence/release/production-signature-verification.log`):
fingerprint of `SANTA-RELEASE-KEY.asc` equals the fingerprint recorded at
key creation; `gpgv` VALIDSIG by that key; `provenance.json` signing mode
`external` and no RC test key present; binary digests equal the approved
values; every release file covered by `SHA256SUMS`; `verify-provenance.sh`
with the release key (sqv, commit, tree, archive and lock digests,
embedded identity) VERIFY OK; 5/5 negative tests; the rc.4 test signature
is rejected. The signed `provenance.json` describes the originally planned
"owner-held" custody; the actual custody is recorded in
`docs/RELEASE-SIGNING.md`. The signing dry run with a throwaway key
(`sign-release-dryrun.log`) is unrelated to this signature.

## 10. Final acceptance matrix

Local gate run on the release artifacts: `docs/evidence/release/gates/`
(29 steps, all exit 0). Hosted CI: §6.

| Gate | Status | Basis |
|---|---|---|
| G00 | PASS | reviews preserved; toolchain and lock pinned; license policy |
| G01, G02 | PASS | APT and RPM capabilities, release binary, native clients |
| G03 | PASS (aarch64 emulated, O-09) | static ELF, scratch image, offline smoke, aarch64 smoke and server matrix |
| G04 | PASS | 5 × 125/0/1 locally, 125/0/1 in CI |
| G05 | PASS (arm64 emulated, O-09) | matrix 142/53/37/88/37 PASS, 0 FAIL; CI 8 + 7 client runs |
| G06 | PASS | N-01 tests, RPM clients |
| G07 | PASS | `santa verify`, `gpgv`/`sqv` |
| G08–G12 | PASS | suite |
| G13 | PASS (finite capacity accepted, O-11; RP-03 known issue, O-15) | availability tests, saturation, overload, RP-02 check (0 errors in 60,000 requests under renames) |
| G14 | PASS | fuzzing (CI smoke on the release commit; targeted campaigns on rc.3) |
| G15 | PASS (identity separation; booted systemd not verified) | isolation 23/0 |
| G16 | PASS | disk full 10/0, crash tests |
| G17 | **PASS by owner exception** | full declared matrix with 0 failures; arm64 emulated, accepted for v0.1.0 only (O-09); tested distributions only, no RHEL/SLES claim (O-06) |
| G18 | PASS | budgets met (§8) |
| G19 | **PASS** | release commit `b3722e9`, final independent verification 2026-12-16 (§2) |
| G20 | **PASS** | signed, published and verified after publication (§13) |

## 11. Remaining release prerequisites

1. **Production signing (O-03):** the owner creates the offline Ed25519
   release key, signs `SHA256SUMS` with `scripts/sign-release.sh`,
   provides `SHA256SUMS.asc` and `SANTA-RELEASE-KEY.asc`, and publishes
   the fingerprint through the approved channels; then
   `scripts/verify-provenance.sh dist . b3722e97… dist/SANTA-RELEASE-KEY.asc`.
2. **Publication authorization (O-08):** merge, tag `v0.1.0` on
   `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`, and
   publish the release with the signed artifacts, `SHA256SUMS.asc`,
   `SANTA-RELEASE-KEY.asc`, the SBOMs, provenance and the release notes.

The security channel (O-04) is configured; G19 is PASS.

### v0.1.1 maintenance backlog (deferred, not part of v0.1.0)

| ID | Item | Source |
|---|---|---|
| RP-01 | accept the documented `sha256:` digest prefix in `santa artifact show` | O-13 |
| RP-03 | keep `Last-Modified` at or before the HTTP `Date` | O-15 |
| MB-1 | make `tests/recovery-trust.sh` exit non-zero on any unexpected outcome | final review §5 |
| MB-2 | answer a transient `503` instead of `404` when all bounded `openat2` `EAGAIN` retries are exhausted, without weakening containment | final review §2, §7 |
| MB-3 | CI secret scan limited to the tested commit's history (see §13) | CI run 49734522875 |

## 12. Release recommendation

*(Recommendation before publication.)* The release commit `b3722e9` was
complete and independently verified; publication required the production
signature and the owner's authorization — both obtained on 2026-12-16
(§9, §13).

## 13. Publication outcome (2026-12-16)

| Item | Value |
|---|---|
| Release | GitHub release **Santa v0.1.0**, tag `v0.1.0`, published 2026-12-16 06:24 UTC, not a draft or pre-release, 10 assets |
| Tag | annotated tag object `150288980ea70801bcbfd64dca3a0d081d049264e9a96a492471469cf36649d5`, signed by the release key, pointing to `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37` (tree `6a878b53…`) |
| Default branch | `main` fast-forwarded `4665530` → `a17bdbb` (no merge commit); the release commit is reachable from `main` |
| Assets | `santa-0.1.0-x86_64-linux-musl` (`45091f52…`), `santa-0.1.0-aarch64-linux-musl` (`0ae544dd…`), `SHA256SUMS`, `SHA256SUMS.asc`, `SANTA-RELEASE-KEY.asc`, `provenance.json`, `build-info-x86_64.json`, `build-info-aarch64.json`, two SPDX SBOMs — the verified release directory, unchanged; no test key, no unsigned duplicate |
| Release key | Santa release signing key (v0.1.x), Ed25519, `7C19 03E9 7925 328A B47F  5E1C A2CF 5A98 1D67 25B6`; published in `README.md`, `docs/RELEASE-SIGNING.md`, `docs/RELEASE-NOTES-V010.md` and the release notes |

Post-publication verification (`docs/evidence/release/post-publication-verification.log`),
with every asset downloaded anew into an empty directory: all 10 assets
present and byte-identical to the verified release directory; key
fingerprint and `VALIDSIG` match the recorded fingerprint; all
`SHA256SUMS` entries OK; fresh clone from the hosting platform — SHA-256
object format, tag → `b3722e9`/`6a878b53`, tag signature good, commit
reachable from `main`; `verify-provenance.sh` against the published source
VERIFY OK and 5/5 negative tests (first attempt failed only because
downloaded files are not executable — instructions now include
`chmod +x`); `santa --version` of both binaries offline (aarch64 under qemu
user-mode emulation); full offline install and smoke test of the published
x86_64 binary OK.

Hosted CI after publication: run 49735132947 on `main` (`ab31b17`,
documentation-only commits after the release commit) **success**, all 5
jobs including the full-history secret scan. Run 49734522875 triggered by
the tag on `b3722e9`: 4 of 5 jobs success (release build, native clients,
emulated arm64, fuzz smoke); the secret-scan step failed because the
fresh clone contains later refs whose public fingerprints are listed only
in the newer `.gitleaksignore` — no secret, reproduced locally (6 findings,
all in commits after the release commit); recorded as MB-3. The release
commit itself passed every job in run 49651797600.

All 21 gates G00–G20 are satisfied, G17 by the owner-approved exceptions
O-06 (tested distributions only) and O-09 (emulated arm64, v0.1.0 only).
