# Santa v0.1.1 — implementation record

Implementation of SANTA-SPEC-01 Chapter 18 (v0.1.1 amendment) on branch
`implementation-v011`. This is a record of what was done and verified, not
a specification. Status labels: **implemented**, **locally verified**,
**hosted-CI verified**, **independently verified**, **blocked**,
**deferred (approved)**. The implementing agent's verification is never
independent approval.

## 1. Baseline identity

| Item | Value |
|---|---|
| Default branch at start | `main` = `9355c29bfc4dd6344b980e9fa1332d522c50e3495da3ecb89454a800621be34f`, tree `9012f4a5f8319495b9980fffd45bf5a7e43714a42976442945724e1fd5b54d00` |
| v0.1.0 tag | object `150288980ea70801bcbfd64dca3a0d081d049264e9a96a492471469cf36649d5` → commit `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`, tree `6a878b53…`; OpenPGP signature **good** (`7C1903E97925328AB47F5E1CA2CF5A981D6725B6`) |
| v0.1.0 assets | all 7 digests in `SHA256SUMS` match; `SHA256SUMS.asc` good; binaries x86_64 `45091f52…cb881`, aarch64 `0ae544dd…756b` as expected |
| Object format | SHA-256 |
| Toolchain | Rust 1.94.0 (`rust-toolchain.toml`), `Cargo.lock` sha256 `8b131be0…8a71` at baseline |
| Baseline tests | `cargo test --locked --features fault-injection`: 125 passed, 0 failed, 1 ignored (reviewer's N3-01 demonstration) |
| Evidence | `docs/evidence/v011/phase0/` (baseline identity, test summary, defect reproductions) |

All prior reviews (`docs/INDEPENDENT-REVIEW-V010*.md`), remediations,
readiness and evidence files are preserved unchanged.

## 2. Integrated specification changes

The amendment is Chapter 18 of `docs/SANTA-SPEC-01.md` (18.0 integration
record + 18.1–18.11 verbatim). Header metadata names v0.1.1 as current
target and v0.1.0 as historical baseline. Superseded or refined (18.0):
S-003/S-004 (scope extended by Santa's own packages), S-110 (packages now
mandatory), S-140 G20/S-142 (signature = Sigstore bundle; M/P/K gates),
S-151/O-03 (release identity = workflow identity), S-070 (refined by
RP-03), D-11 (superseded), S-152 (complemented by S-169). Not superseded:
S-101, S-042, S-011, S-120, S-130 (with O-06) and every security
requirement. No material normative conflict was found.

## 3. Implementation decisions

D-18 … D-28 in `STATE.md` (validators, 503, fallback walk, packaging
toolchain and scripts, service lifecycle, `/run/santa`, loopback template,
keyless workflow and candidate trigger, verifier, booted-systemd and
native-arm64 infrastructure). Candidate naming: the candidate carries the
final asset names (`Cargo.toml` version 0.1.1); "v0.1.1-rc.1" labels the
commit (trailer `Release-Candidate:`) and its non-production signing
identity.

## 4. Maintenance finding dispositions

| ID | Root cause (reproduced on v0.1.0) | Fix | Tests | Status |
|---|---|---|---|---|
| RP-01 | CLI percent-encoded `:` → `/v1/artifacts/sha256%3A…` → path filter 404 (`phase0/rp01-rp03-v010.log`) | `src/cli.rs`: parse the documented grammar locally, request the canonical bare digest; OpenAPI documents both forms | `maintenance_v011::rp01_*` (CLI and API, malformed/absent/unauthorized, rejection without connection); `recovery-trust.sh` check | implemented, locally verified |
| RP-03 | D-11 future mtimes → `Last-Modified` 09:19:07 > `Date` 09:19:04 after rapid publications | one response time; LM only for immutable paths (clamped); mutable paths: strong ETag only, IMS ignored; D-11 removed | serve unit tests (controlled clock: same-second, rollback, backwards clock, future mtimes, combined headers, If-Range); `maintenance_v011::rp03_*` (5 publications/rollback/refresh, GET/HEAD, body digests, future mtimes, no future mtimes written); APT/DNF/Zypper matrix (refresh, transition, rollback) | implemented, locally verified |
| MB-1 | `cmd && echo UNEXPECTED || echo expected` → exit 0 with UNEXPECTED (`phase0/mb1-recovery-trust-v010.log`) | every outcome asserted; setup aborts; completion marker; status preserved | `tests/recovery-trust-selftest.sh` (real pass + 4 injected failures); CI step that must fail (`mb1_injected`, `continue-on-error`) + assertion step | implemented, locally verified |
| MB-2 | exhaustion after 32 EAGAIN → 404 | distinct `RetryExhausted` → 503 `no-store`, `Retry-After: 1`, no validators; startup race keeps openat2 mode | `serve::tests::retry_exhaustion_is_distinct_and_bounded` (32 attempts exactly, eventual success, other errnos once); `maintenance_v011::mb2_*` (fault `serve.openat2_eagain:<n>`: 1000 → 503 GET/HEAD, 31 → 200, absence/escapes 404); `tests/serve-containment-modes.sh` both modes | implemented, locally verified |
| MB-3 | `gitleaks detect` without log options = `git log --all`: on the v0.1.0 tag run 63 commits incl. later refs → 6 findings; exact-commit scan: none (`phase0/mb3-*.log`) | `scripts/secret-scan.sh history <full id>` (`--log-opts="-m <id>"`, tested tree, refuses short ids/other checkout/dirty/shallow) + tree, files and separate all-refs modes | `tests/secret-scan-history.sh` (ancestor, merged side branch, evil-merge, descendant, unrelated ref/tag, short id, wrong checkout, shallow) | implemented, locally verified |

Additional findings (`STATE.md`): **F-1** fallback containment race
(security; fixed; independent review required), **F-2** date parser panic
(fuzz; fixed), **F-3** CI static-linkage check could not fail (fixed),
**F-4** RPM scriptlets without `set -e` (found before any release; fixed),
**F-5** dnf5 output truncation (messages shortened).

### F-1 in detail

`tests/serve-containment-modes.sh` swaps `generic/swapdir` between an
in-tree directory (`a.txt` = "inside") and a symlink to an outside
directory (`a.txt` = "SECRET") while 8 clients request it, with four more
renamers on the host. With the published v0.1.0 binary, `openat2` mode
served no outside content; the canonical-path fallback (forced by a
seccomp profile returning ENOSYS for `openat2`) served "SECRET" in 153 of
16,000 responses (`phase0/mb2-containment-modes-v010.log`). The window is
between `canonicalize()` and `open()`, which re-resolves intermediate
components. In rc.1 the fallback became `open_walk`: each component is
opened relative to a held directory descriptor with `O_NOFOLLOW`
(intermediate components as `O_PATH`), links are read from the opened
link and expanded by the walk, `..` pops the walk's own stack, absolute
links are refused (as `RESOLVE_BENEATH` does), ≤ 40 links and ≤ 4,096
steps. The independent review verified F-1 as resolved, but found that a
directory the walk already held could be moved out of the root before
the final open (NF-5): the rc.1 claim "a rename can only make a lookup
fail" was inaccurate. rc.2 (§16) adds the completion check.

## 5. Native packaging architecture

* `packaging/native/build-packages.sh <arch> <binary> <out> [src]`:
  stages exactly the verified standalone binary (no strip, no build-id, no
  debuginfo), the units (`ExecStart` rewritten to `/usr/bin/santa`), the
  tmpfiles entry, both configuration templates, documentation and client
  examples; normalizes modes (0644/0755), owner root, mtimes
  (`SOURCE_DATE_EPOCH` = commit time), umask; builds `.deb` with
  `dpkg-deb --root-owner-group --threads-max=1 -Zxz -z6` and `.rpm` with
  `rpmbuild --target <arch>` and reproducibility macros, in the
  digest-pinned `debian:13` image with tools from snapshot.debian.org
  `20261215T000000Z` (dpkg 1.22.22, rpm 4.20.1+dfsg-3; versions enforced).
* One maintainer-script library (`packaging/native/common.sh`) is inlined
  into the four DEB scripts and four RPM scriptlets (`%` escaped,
  `set -e`), so both formats share identical semantics.
* Metadata: name `santa`, version 0.1.1 (RPM release 1), architecture
  amd64/arm64 and x86_64/aarch64, license Apache-2.0 (RPM tag; DEB
  `copyright`), `Depends: passwd` / file-based `Requires(pre/post)`; no
  build tools as dependencies, `AutoReqProv: no`. Signature: none
  (honestly labelled).
* `scripts/santa_release.py` (Python stdlib only, independent of Santa's
  Rust parsers) inspects DEB/RPM (control/header, file list, modes,
  owners, scripts, payload digest) and extracts `/usr/bin/santa`.

## 6. Installation and upgrade semantics

`docs/OPERATIONS.md` §2.0–§2c. Summary: accounts created or reused only
if safe (system uid/gid, no interactive shell, distinct uids/primary
groups, `santa-serve` not in `santa-admin`), else abort before any change;
directories created only if missing, never through links, existing ones
never modified; no key, repository, publication, enablement, start or
listener; conffiles / `%config(noreplace)`; upgrades keep everything and
never restart (warning + `/proc/<pid>/exe` hint); removal stops and
disables units and keeps state, keys, trust material, accounts; DEB purge
removes only the two conffiles; destructive cleanup is a documented
operator action. Adoption of a v0.1.0 standalone deployment is tested
with the published v0.1.0 binary and real repository state.

## 7. Effective service security

Units: separate identities (`santa-manage:santa-admin`,
`santa-serve:santa-serve`), no capabilities, `NoNewPrivileges`, seccomp
`@system-service`, `ProtectSystem=strict`, `ProtectHome`, private `/tmp`,
`InaccessiblePaths` of private root, keys and socket directory for serving,
loopback-only IP policy for management. Booted-systemd test
(`tests/packages/systemd-host.sh`) checks effective values: process
identities, `CapEff`/`CapBnd` = 0, `NoNewPrivs` = 1, seccomp mode 2,
listeners, namespace-level hiding of catalog/keys/socket even from root,
read-only published tree for serving, ProtectHome, private `/tmp`,
socket authorization (non-member refused, `santa-admin` member allowed),
serving with management stopped, restart, upgrade without restart,
removal/reinstallation; records `systemctl show` properties and
`systemd-analyze security` exposure (management 1.1, serving 1.3 on
AlmaLinux 9, systemd 252).

## 8. Reproducibility and provenance

`scripts/release-candidate.sh`: two fresh clones each build both
binaries (`scripts/build-release.sh`, `git archive`, fresh target volume)
and all four packages; all six installable files must be byte-identical
(complete archives, not payloads); package payloads are extracted and
compared with the binaries; SBOMs (binary: linked crates + C components;
package: payload files, install scripts, reference to the binary SBOM)
with `created` = commit time; `build-info-{x86_64,aarch64,packages}.json`;
`provenance.json` (`santa-provenance/2`); `SHA256SUMS` over all 16 payload
files. `release.yml` adds an independent rebuild on a second runner and
compares every installable file and build-info byte for byte.

## 9. Keyless signing architecture and trust policy

`docs/RELEASE-SIGNING.md` §1–§5 and `.github/workflows/release.yml`.
Production identity `https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1`,
issuer `https://token.actions.githubusercontent.com`. `id-token: write`
only in `sign-candidate`/`sign-release`; `contents: write` only in
`publish`; policy job fails closed without the protected environment and
tag ruleset (owner decision O-17); inputs checked against the build job's
`SHA256SUMS` digest; cosign v3.1.6 pinned by digest; no fallback.

## 10. Verification and historical trust migration

`scripts/verify-release.sh` (exact inventory → cosign with fixed policy
→ grammar and digests → authenticated certificate claims (DER, after
cosign) → provenance/build-info/SBOM/payload bindings → optional tag,
tree, `Cargo.lock` and `git archive` checks; `--trusted-root` for offline
use). Negative suite with real signatures: `tests/release/verify-negative.sh`
and signed malformed manifests `tests/release/make-signed-negatives.sh`.
Migration and custody correction: `docs/RELEASE-SIGNING.md` §6.

## 11. Actual test results (local)

| Test | Result | Environment |
|---|---|---|
| `cargo test --locked --features fault-injection` | 137 passed, 0 failed, 1 ignored; **five consecutive runs at the candidate, all identical** (`docs/evidence/v011/rc1/suite5-local.txt`) | host x86_64, Ubuntu 26.04, 8 vCPU |
| `fmt`, strict `clippy`, `rustdoc -D warnings` | clean | host |
| `tests/maintenance_v011.rs` | 6/6; 5 of 6 fail against the v0.1.0 source (the authorization test is a preservation test) | host |
| Fuzz smoke, 9 targets × 60 s | no crash after the F-2 fix (`docs/evidence/v011/fuzz-smoke-local.log`); `http_validators` found F-2 | nightly-2026-12-01 |
| `tests/recovery-trust-selftest.sh` | 5/5 cases | host |
| `tests/secret-scan-history.sh` | 11/11 | host, gitleaks v8.28.0 |
| `scripts/secret-scan.sh` history/tree/all-refs on HEAD | no leaks | host |
| `tests/serve-containment-modes.sh` | v0.1.0 binary: fallback served outside content 153× (F-1); 0.1.1: zero outside content in both modes, bounded RSS/descriptors (hosted, x86_64 and arm64) | host (openat2) + container (seccomp fallback) |
| Package lifecycle, 8 distributions × (lifecycle 61–64, adoption 15, conflicts 46–47 checks) | all PASS | x86_64 native containers, `--network none` |
| Booted systemd, AlmaLinux 9.9 VM (kernel 5.14.0-741, systemd 252) | PASS, 72 checks | local qemu **TCG** (no KVM on the host) |
| Release set at the candidate (`release-candidate.sh`) | 6 installables, 3 build-info files and 6 SBOMs **byte-identical to the hosted build** (`docs/evidence/v011/rc1/reproducibility.txt`) | host |
| Perf v0.1.0 vs v0.1.1 | no regression (`docs/evidence/v011/perf/`) | host |

## 12. Hosted CI evidence

| Run | Commit | Scope | Result |
|---|---|---|---|
| ci 49775473735 | `3267c68` | first complete run | candidate, packages (16), checks green; found: booted-DEB upgrade restarted by `needrestart` (system policy), harness defects (offline smoke architecture, probe exit status, VM output channel) |
| ci 49778008734 | `6ce0f61` | fixes | 24/25 green; AlmaLinux VM produced no result (serial channel) |
| ci 49781357740 | `4c65263` | VM result channel | **25/25 green** |
| **ci 49784098892** | **`d81b2d1` (candidate)** | complete CI on the candidate | **25/25 green** |
| **release 49784098851** | **`d81b2d1` (candidate)** | candidate path: build, independent rebuild + compare, keyless signing (non-production identity `release.yml@refs/heads/implementation-v011`), signed negative fixtures, 23/23 verification cases | **success**; production jobs skipped |
| ci 49836364734 | `789da99` (rc.2 pre-candidate) | rc.2 fixes | 23/25; the two Leap package jobs failed on a test-setup defect (no `daemon` group in the Leap image), fixed in the candidate commit |
| **ci 49840221876** | **`5a4f0f6` (rc.2 candidate)** | complete CI | **25/25 green**; booted systemd asserts `openat2` mode |
| **release 49840221841** | **`5a4f0f6` (rc.2 candidate)** | candidate path, foreign-repository negative | **success** (26/26 verification cases); production jobs skipped |

Job logs of the candidate runs: `docs/evidence/v011/rc1/`. Native arm64:
GitHub-hosted `ubuntu-24.04-arm` runners (Azure, aarch64). Booted systemd:
hosted runner VMs (Ubuntu 24.04, systemd 255) and AlmaLinux 9.9 under KVM.

## 13. Acceptance matrix

`docs/ACCEPTANCE.md`, section "v0.1.1".

## 14. Owner decisions

O-17 … O-21 approved by the owner on 2026-12-16 and executed (`STATE.md`,
"Owner release decisions"); see §17.

## 15. Independent review handoff

`docs/REVIEW-HANDOFF.md`.

## 16. rc.2 delta (remediation of the independent review of rc.1)

The review (`docs/INDEPENDENT-REVIEW-V011.md`, G19 FAIL for `d81b2d1`)
found NF-1 (release-blocking) and NF-2 … NF-14. rc.2 addresses all of them
(dispositions: `STATE.md`); production code changes are confined to
`src/serve.rs`:

* **Walk (NF-5, NF-12):** directory identities `(st_dev, st_ino)` are
  recorded; `..` opens the kernel's parent of the current directory and is
  accepted only if it is the recorded parent; one directory descriptor is
  held at any depth. Completion check: the location of the opened file in
  `/proc/self/fd` (computed by the kernel under its rename lock) must be
  below the root; without procfs, the final name must still refer to the
  opened file and the chain of `..` must match the recorded ancestors
  (weaker, logged). A pure userspace check sequence is not atomic: a first
  rc.2 attempt with the descriptor chain only still served the
  never-inside file 43 times in 40,000 lookups under the review's
  moved-directory race; the procfs check served it 0 times (unit test,
  three repetitions) and the review's probe (`tests/serve-moved-dir-probe.sh`)
  likewise in both modes.
* **Startup probe (NF-13):** only `ENOSYS`, `EPERM` and `EOPNOTSUPP`
  select the fallback; other errors stop `santa serve`
  (`containment_probe_failed`).
* **Units (NF-4):** `santa-serve.service` without `RestrictSUIDSGID=`.
* **Packages (NF-1, NF-2, NF-3, NF-13):** identity validation, leftover
  handling, `%ghost` `/etc/santa`, dependencies; lifecycle conflict cases
  6–13 and an adoption fixture with `/etc/santa` 0711.
* **Workflow (NF-6, NF-7):** exact protection checks; `sign-release`
  requires a green `ci.yml` run of the tag commit.
* **Tests:** review probes adopted (moved directory, swap variants V1–V4),
  differential test as a unit test, foreign-repository negative
  (sigstore/gitsign v0.18.0), availability fixture CA (NF-10).
* **Docs:** NF-8, NF-9, NF-11, NF-13, NF-14, NF-4 corrections.

Candidate identity, hosted runs and evidence: `docs/ACCEPTANCE.md`
(v0.1.1-rc.2) and `docs/evidence/v011/rc2/`.

## 17. Release (2026-12-16)

* Final containment clarification: no material defect; the
  descriptor-chain completion check is a verified limitation of an
  unsupported environment (`docs/evidence/v011/release/containment-clarification.md`).
* O-17 protections configured and read back
  (`docs/evidence/v011/release/o17-protection-readback.txt`); the policy
  job of the production run accepted them.
* `main` fast-forwarded to `843c6ab`; annotated tag `v0.1.1` on the
  approved candidate `5a4f0f6` itself (no new candidate, no code change).
* Production release run 49868303048: two byte-identical builds (identical
  to rc.2 except `provenance.json`), owner approval of the `release`
  environment, keyless signature with the production identity (Rekor log
  index 4440822804), publication after a second approval, and verification
  of the published assets.
* Independent post-publication verification, online and offline, with
  negatives, native packages, offline execution and scans:
  `docs/evidence/v011/release/post-publication-verification.md`.
* Final gate status: all 33 gates PASS (`docs/ACCEPTANCE.md`).
* Follow-up (not changed in v0.1.1): in tag-triggered CI runs, the
  non-gating `secret-audit-all-refs` job should use the default branch's
  suppressions.
