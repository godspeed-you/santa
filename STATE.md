# Santa — implementation state

Normative input: `docs/SANTA-SPEC-01.md` (single product specification;
v0.1.1 amendment integrated as Chapter 18 on 2026-12-16; before integration
sha256 `7f179e59e18a51ebe086affb046b320109433c33320316696fa6d154e6bf0823`).
Evidence and gate status: `docs/ACCEPTANCE.md`. Operator guide:
`docs/OPERATIONS.md`. v0.1.1 implementation record:
`docs/IMPLEMENTATION-V011.md`. Review handoff: `docs/REVIEW-HANDOFF.md`.
Earlier reviews and remediations are preserved unchanged (see the v0.1.0
section below).

## v0.1.1 (released 2026-12-16)

| Item | Value |
|---|---|
| Branch | `implementation-v011`, fast-forwarded into `main` (O-18) |
| Baseline | `main` `9355c29bfc4dd6344b980e9fa1332d522c50e3495da3ecb89454a800621be34f`; v0.1.0 release commit `b3722e97…`, signed tag object `15028898…` verified (`docs/evidence/v011/phase0/baseline-identity.log`) |
| Current phase | **v0.1.1 released 2026-12-16**: <https://github.com/godspeed-you/santa/releases/tag/v0.1.1>, annotated tag `v0.1.1` (object `0f7fef39…`) on `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a` (= rc.2, independently re-verified, G19 PASS); production release run 49868303048 (owner-approved `release` environment, keyless signature with identity `release.yml@refs/tags/v0.1.1`, Rekor log index 4440822804); post-publication verification PASS; all 33 gates PASS (`docs/ACCEPTANCE.md`, `docs/evidence/v011/release/post-publication-verification.md`). No v0.2.0 work started |
| Version | `0.1.1` in `Cargo.toml` (candidates carry the final asset names; "rc" is the commit label and the non-production signing identity) |
| Toolchain | Rust 1.94.0 pinned; packaging toolchain `debian:13` + snapshot.debian.org `20261215T000000Z` (dpkg 1.22.22, rpm 4.20.1+dfsg-3, `packaging/native/toolchain.lock`); cosign v3.1.6 (release workflow, verification) |

### Decisions (v0.1.1, implementation level)

| ID | Decision | Rationale / evidence |
|---|---|---|
| D-18 | RP-03: mutable entrypoints carry no `Last-Modified` and are validated by a strong `ETag` (file-object identity) only; immutable paths keep `Last-Modified` = min(mtime, Date); one response time per response | RFC 9110 §13.1.3 ("no modification date available"); same-second generations, staging before switch and clock moves make mtime unreliable; supersedes D-11 |
| D-19 | MB-2: `openat2` retry exhaustion → distinct error → 503 `no-store`, `Retry-After: 1`; a startup-probe race never selects the fallback | spec §18.3 MB-2 |
| D-20 | F-1: the fallback containment is a userspace walk over directory descriptors modelled on `RESOLVE_BENEATH` (replaces canonicalize-then-open). rc.1 lacked the kernel's completion check (review NF-5); rc.2 adds it (D-29). It is not a full equivalent of the kernel: lookups are not atomic with respect to renames; the completion check guarantees that the served file is below the root when the lookup completes | race found by the M04 probe, pre-existing in v0.1.0 (`docs/evidence/v011/phase0/mb2-containment-modes-v010.log`) |
| D-21 | Native packages built with `dpkg-deb` and `rpmbuild` (Debian snapshot pins exact tool versions forever); scripts from one inlined POSIX library `packaging/native/common.sh`; state directories created by scripts (never through links, never modified when present); RPM scriptlets run with `set -e` | reproducible, auditable, identical semantics for both formats |
| D-22 | Packages never enable/start/restart services; removal stops and disables units; purge (DEB) removes only the two conffiles | spec §18.5 |
| D-23 | `/run/santa` created at boot by `tmpfiles.d` and kept after manage stops (`RuntimeDirectoryPreserve=yes`); `santa-serve.service` uses `InaccessiblePaths=-…` | serving must start without management (spec §18.5); the v0.1.0 unit could not start on a host without `/run/santa` |
| D-24 | Packaged `serve.toml` template listens on `127.0.0.1:8080`; public exposure is an explicit operator edit | "safe initial template" |
| D-25 | Release authentication: Cosign keyless in `release.yml` only; exact identity `…/release.yml@refs/tags/v<version>`; candidates on `implementation-v*` branch pushes with a `Release-Candidate:` trailer (`workflow_dispatch` needs the workflow on the default branch) | spec §18.7 |
| D-26 | Strict verifier `scripts/verify-release.sh` + stdlib-only package inspector `scripts/santa_release.py` (independent of Santa's Rust parsers) | spec §18.8 |
| D-27 | Booted-systemd proof: hosted runner VM (Ubuntu 24.04, DEB, x86_64 and arm64 native) and AlmaLinux 9 KVM VM (RPM); local development VM under TCG | no KVM on the development host |
| D-28 | Native arm64 evidence from GitHub-hosted `ubuntu-24.04-arm` runners; no arm64 emulation exception requested | spec §18.2 |

| D-29 | rc.2 (NF-5): the fallback walk records directory identities, accepts `..` only to the recorded parent, holds one directory descriptor (NF-12) and completes with an atomic check: the kernel-computed location of the opened file (`/proc/self/fd`) must be below the root; without procfs, the name and the parent chain are re-checked (weaker, logged as `"completion_check":"descriptor-chain"`) | userspace has no rename-atomic lookup; `/proc/self/fd` is computed under the kernel's rename lock |
| D-30 | rc.2 (NF-4): `santa-serve.service` without `RestrictSUIDSGID=` (systemd's filter rejects `openat2`); `santa-manage.service` keeps it (no `openat2` use) | bisected by the review on systemd 252 and 255 |
| D-31 | rc.2 (NF-1, NF-2): the package scripts validate all three groups and both users the units run with before any change; refusals say "nothing was changed", failures after a change name the remaining accounts | review of rc.1 |

### Findings during v0.1.1

| ID | Finding | Disposition |
|---|---|---|
| F-1 | Fallback containment (no `openat2`) served outside content under a concurrent dir/outside-symlink swap (153 of 16,000 responses with the published v0.1.0 binary); attacker needs write access to the published tree (management identity) and could read files only the serving identity can read (e.g. its TLS key) | FIXED (D-20); **independently verified as resolved 2026-12-16** (`docs/INDEPENDENT-REVIEW-V011.md` §4). The review found that the documented v0.1.0 systemd unit (`RestrictSUIDSGID=yes`) forces the fallback, so systemd deployments of v0.1.0 were affected (NF-4); residual LOW deviation NF-5 |
| F-2 | `util::parse_http_date` panicked on non-ASCII input of 29 bytes (fuzz target `http_validators`); unreachable from requests (`to_str()` rejects non-ASCII) | FIXED; regression seed |
| F-3 | v0.1.0 CI static-linkage step used negated pipelines: the interpreter check (`! readelf -l … \| grep -q INTERP`) could never fail a `bash -e` step; the dynamic-section check could fail only for the last file of the loop (review NF-11 corrected the earlier "could not fail") | FIXED in `ci.yml` (explicit conditions) |
| F-4 | RPM scriptlets do not stop on errors; a failing `useradd` installed the package without accounts (found by the lifecycle harness before any release) | FIXED (D-21) |
| F-5 | dnf5 truncates scriptlet output lines (~80 columns) | messages kept below 72 columns |

### Independent review of rc.1 (`docs/INDEPENDENT-REVIEW-V011.md`): dispositions in rc.2

| ID | Severity | Disposition in rc.2 |
|---|---|---|
| NF-1 | MEDIUM, release-blocking | FIXED (D-31); conflict cases 6–13 in `tests/packages/in-container.sh` |
| NF-2 | LOW | FIXED: leftovers checked before changes, valid leftover groups reused, messages and `OPERATIONS.md` §2.0 "Failed installation" |
| NF-3 | LOW | FIXED: `%ghost %dir /etc/santa`; adoption fixture with `/etc/santa` 0711 |
| NF-4 | MEDIUM | FIXED (D-30); `systemd-host.sh` asserts `openat2` mode; `OPERATIONS.md` §2, `COMPATIBILITY.md` corrected |
| NF-5 | LOW | FIXED (D-29); review probes adopted (`tests/serve-moved-dir-probe.sh`, `tests/serve-swap-variants.sh`), unit tests incl. the review's differential test; claims corrected |
| NF-6 | LOW | FIXED: exact environment/ruleset checks in `release.yml` |
| NF-7 | LOW | FIXED: approval condition in `RELEASE-SIGNING.md` §5 and a check in `sign-release` |
| NF-8, NF-9 | LOW (docs) | FIXED in `RELEASE-SIGNING.md` §4 and `OPERATIONS.md` §2.0 |
| NF-10 | INFO | FIXED: fixture CA with `basicConstraints`/`keyUsage` |
| NF-11 | INFO | FIXED: F-3 wording |
| NF-12 | INFO | FIXED (D-29) |
| NF-13 | INFO | FIXED: probe restricted to `ENOSYS`/`EPERM`/`EOPNOTSUPP`; dependencies; removal note; messages point to the repository too |
| NF-14 | INFO | FIXED: `OPERATIONS.md` §7 note |
| foreign repository | test | ADDED to `tests/release/verify-negative.sh` (sigstore/gitsign v0.18.0, pinned) |

All dispositions above were independently verified as resolved (re-verification of rc.2, `docs/INDEPENDENT-REVIEW-V011.md` §16.2). §16.4 INFO notes (not blocking), handled in documentation only (a code change would need rc.3): account checks enumerate `getent`, so non-enumerable directory-service accounts are not seen (`OPERATIONS.md` §2.0); with procfs present but unusable, the fallback uses the weaker descriptor-chain completion check, visible only in the `listening` log line (`OPERATIONS.md` §2; a startup warning is a candidate for a later release).

### Owner decisions (v0.1.1)

| ID | Decision | Status |
|---|---|---|
| O-16 | v0.1.1 scope: five maintenance items, native DEB/RPM, keyless release signing; push branch and run hosted CI | APPROVED 2026-12-16 (order) |
| O-17 | Protected release path: environment `release` with required reviewers and a `v*` tag deployment policy; active tag ruleset for `refs/tags/v*`; optionally SHA-pinning requirement for actions (`docs/RELEASE-SIGNING.md` §5 commands) | APPROVED 2026-12-16; configured and read back 2026-12-16 (`docs/evidence/v011/release/o17-protection-readback.txt`), unchanged after publication (`…/post-publication/protection-readback-post.txt`) |
| O-18 | Production workflow/ref policy `release.yml@refs/tags/v0.1.1` and release authorization (merge, tag, publish) | APPROVED 2026-12-16; executed: `main` fast-forwarded, tag `v0.1.1` on `5a4f0f6`, release run 49868303048, published 2026-12-16T19:16:26Z |
| O-19 | Retirement/revocation or secure retention of the v0.1.0 OpenPGP release key; optional old-key transition statement | APPROVED 2026-12-16: retired from active use (no workflow, script or document uses it for v0.1.1 or later; `scripts/sign-release.sh` refuses any version other than 0.1.0). The public key and the v0.1.0 signatures stay published and documented for verifying v0.1.0. The private key was never accessed, exported, copied, deleted or revoked |
| O-20 | zypper `--allow-unsigned-rpm` for the verified local file in the documented openSUSE instructions (DNF installs local unsigned files by default with a warning) | APPROVED 2026-12-16 (alternative: standalone binary only on openSUSE) |
| O-21 | Independent reviewer for the v0.1.1 delta (G19), including F-1 | Review of rc.1 performed 2026-12-16 on `d81b2d1` (`docs/INDEPENDENT-REVIEW-V011.md`): F-1 verified resolved, G19 FAIL (NF-1). **Re-verification of rc.2 `5a4f0f6` performed 2026-12-16 (§16): G19 PASS**, NF-1 … NF-14 resolved. Both by a separate Claude session (not the implementing session); **accepted by the owner 2026-12-16** (release order) |

### Owner release decisions (2026-12-16, release order)

| ID | Decision |
|---|---|
| O-17 | **APPROVED**: configure the GitHub release protection (environment `release` with owner review and tag deployment policy `v*`, release tag ruleset, default-branch protection with required CI checks, SHA-pinned actions) |
| O-18 | **APPROVED**: merge, tag `v0.1.1` and publish after all pre-publication requirements are satisfied |
| O-19 | **APPROVED**: the historical OpenPGP release key `7C1903E97925328AB47F5E1CA2CF5A981D6725B6` is retired from active use; its public verification material for v0.1.0 is preserved; the private key is not accessed, exported, deleted or revoked |
| O-20 | **APPROVED**: the documented openSUSE procedure (`zypper install --allow-unsigned-rpm` for one individually Cosign-authenticated local RPM file) |
| O-21 | **APPROVED**: the separately executed independent review sessions and their independently collected evidence are accepted for this release |

Final containment clarification (release order §2):
`docs/evidence/v011/release/containment-clarification.md`: the
descriptor-chain completion check is reachable only without `openat2` and
without procfs (unsupported environment) and grants no capability beyond
what the tree writer can already publish; verified limitation, no
production-code change.

### v0.1.1 maintenance backlog dispositions

| ID | Disposition |
|---|---|
| RP-01 | FIXED (`2b7d75c`) |
| RP-03 | FIXED (`2b7d75c`; D-18) |
| MB-1 | FIXED (`23cccb8`; self-test and CI step demonstration) |
| MB-2 | FIXED (`2b7d75c`; D-19) |
| MB-3 | FIXED (`23cccb8`, `79265db`; regression `tests/secret-scan-history.sh`) |

### Risks (v0.1.1)

- R-10: The release trust boundary is GitHub account/repository/workflow administration and Sigstore. Since O-17 (2026-12-16), `v*` tags can be created, moved or deleted only by repository administrators, and production signing needs the owner's approval of the `release` environment; the policy job refuses to sign without these protections.
- R-11: The packages are natively unsigned; they rely on external verification before installation (documented); not publishable through a strict Santa RPM repository without an operator signature.
- R-12: The packaging toolchain depends on snapshot.debian.org availability for rebuilds; the pinned versions make results reproducible as long as the archive serves them.
- R-13: Booted-systemd evidence covers Ubuntu 24.04 (hosted runner) and AlmaLinux 9 (VM); other distributions are covered by container lifecycle tests without a service manager.

## v0.1.0 (released 2026-12-16) — historical record, unchanged below


Normative input: `docs/SANTA-SPEC-01.md` (owner-provided, sha256
`7f179e59e18a51ebe086affb046b320109433c33320316696fa6d154e6bf0823`).
Evidence and gate status: `docs/ACCEPTANCE.md`. Operator guide:
`docs/OPERATIONS.md`. Review handoff: `docs/REVIEW-HANDOFF.md`.
Independent review of rc.1: `docs/INDEPENDENT-REVIEW-V010.md` (preserved
unchanged); its remediation: `docs/REMEDIATION-V010-RC2.md`. Independent
re-review of rc.2: `docs/INDEPENDENT-REVIEW-V010-RC2.md` (preserved
unchanged in `acf6696`); its remediation: `docs/REMEDIATION-V010-RC3.md`.

| Item | Value |
|---|---|
| Branch | `implementation-v010`, pushed (O-07); `main` fast-forwarded to it on 2026-12-16 (O-08) |
| Target | v0.1.0 (release commit `b3722e9`; candidate history rc.1 → rc.4) |
| Current phase | **v0.1.0 released 2026-12-16** — tag `v0.1.0` (signed) on `b3722e9`, GitHub release with signed artifacts; all gates G00–G20 satisfied (G17 by owner exception); see `docs/RELEASE-READINESS-V010.md` |
| Release source commit | `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37` (v0.1.0, unsigned artifacts x86_64 `45091f52…`, aarch64 `0ae544dd…`; production code = rc.4 `28c33d8`); rc.3 was `387a5c8…` |
| License | Apache-2.0 (owner-selected) |
| Toolchain | Rust 1.94.0 pinned (`rust-toolchain.toml`), edition 2024, MSRV 1.94 |

## Phase / gate summary

| Phase | Gates | State |
|---|---|---|
| 0 Feasibility | G00–G03 | PASS (aarch64 via emulation) |
| 1 Foundation | G04 | PASS |
| 2 Backends | G05–G07 | PASS on rc.3 (x86_64 native; arm64/aarch64 emulated); N-01 independently verified |
| 3 Lifecycle | G08–G10 | PASS |
| 4 Interfaces | G11–G13 | PASS |
| 5 Security/durability | G14–G16 | PASS |
| 6 Release readiness | G17–G20 | G17 PASS by owner exception (O-06, O-09); G18 PASS; G19 PASS for `b3722e9`; **G20 PASS** (signed, published, post-publication verification PASS) |

## Decisions (implementation-level, recorded per spec §6)

| ID | Decision | Rationale / evidence |
|---|---|---|
| D-01 | OpenPGP via `pgp` (rPGP) 0.22.1 | Pure Rust, permissive, cleartext + detached, v4 Ed25519/RSA. Santa adds issuer/capability/revocation/expiry/hash policy. |
| D-02 | Own bounded `.deb` parser (ar + control tar) | `debian-packaging`: 437 crates incl. network stack and C codecs, MPL-2.0. |
| D-03 | Own bounded RPM header parser + rPGP | `rpm` 0.30.2 verifies re-serialized (not exact) header bytes, buffers payload, pins `pgp` 0.20. |
| D-04 | Own RPM-MD writer | `createrepo_rs` GPL-2.0-or-later; `rpmrepo_metadata` MPL-2.0 + C codecs. |
| D-05 | Reject `sequoia-openpgp` | LGPL + nettle C. |
| D-06 | Signing profile v4 Ed25519 / SHA-512, enforced | Proven on gpgv, sqv, DNF4, DNF5, Zypper. rc.2: the only generatable and loadable signing profile (owner decision 3; review R-11). RSA remains for verification of external signatures (≥ 2048 bits). |
| D-07 | RPM primary lists in-repository file-dependency targets | DNF ≥ 4.19 / DNF5 skip filelists by default. |
| D-08 | Static builds in digest-pinned `rust-musl-cross` images | Host unmodified; C limited to SQLite and ring. |
| D-09 | Publication layout: immutable generation trees + relative channel symlink switched by `rename(2)`; immutable paths of retained generations hard-linked into new generations | Atomic same-filesystem commit; old by-hash/repodata/payload paths reachable through the mutable channel URL; static exports contain no links. |
| D-10 | Management process umask 022; private paths explicit 0600/0700 | Found by the client matrix: published files must be readable by the separate serving identity. |
| D-11 | Strictly increasing `Last-Modified` for mutable entrypoints per path | Found by the matrix (Ubuntu 22.04): second-granularity `If-Modified-Since` returned 304 for a same-second generation. |
| D-12 | `openat2(RESOLVE_BENEATH)` with logged canonical-path fallback | Kernels < 5.6, seccomp filters and qemu-user lack `openat2`. |
| D-13 | Exports contain only a publication's own files (inventory `retained` flag) | Avoids shipping files kept only for superseded metadata. |
| D-14 | Cross-repository promotion excluded in v0.1.0 | Allowed by S-060. |
| D-15 | Repository signing key rotation via `PUT /v1/repositories/{repo}/signing-key` | Rotation without URL change; audited, administrator scope. |
| D-16 | Package-signing authorization per signing key (rc.3, N-01): record `SignerIdentity` (primary + actual key) at import; re-evaluate that key at every boundary; any revocation withdraws all signatures by the key regardless of time or reason; certificate copies merged; seen revocations persisted (catalog v2) | Review N-01; `docs/REMEDIATION-V010-RC3.md` §4 |
| D-17 | Non-blocking admission with a bounded wait queue (`max_pending_connections` 64, `admission_wait_secs` 10); per-address cap counts waiting connections, IPv6 per /64 (rc.3, N-02) | Review N-02; defaults 128 / 32 unchanged |

## Owner decisions

| ID | Decision needed | Status |
|---|---|---|
| O-01 | Project license | RESOLVED: Apache-2.0. Dependency policy: permissive only (`deny.toml`). |
| O-02 | aarch64/arm64 native-client installations need arm64 userspace execution | RESOLVED 2026-12-14: owner authorized registering qemu binfmt on the host. Done via `docker run --privileged --rm tonistiigi/binfmt --install arm64` (host-wide until reboot; remove with `--uninstall qemu-aarch64`). arm64 evidence is **emulated** (qemu user mode), labeled as such; no native arm64 hardware was used. |
| O-03 | Production release signing identity, key bootstrap, release signing method | DECIDED 2026-12-15 as an owner-held offline key; **CHANGED by the owner on 2026-12-16:** the owner instructed the implementing agent to create the release key and sign v0.1.0. Key: OpenPGP v4 Ed25519, no expiry, "Santa release signing key (v0.1.x)", fingerprint `7C1903E97925328AB47F5E1CA2CF5A981D6725B6`, generated on the owner's build host in a dedicated GnuPG directory outside the repository (0700) with a revocation certificate; never in CI, the repository or a release asset. Signature: detached `SHA256SUMS.asc` over `SHA256SUMS` (covers binaries, SBOMs, provenance, build-info). Trust anchor: fingerprint published in `README.md`, `docs/RELEASE-SIGNING.md`, the release notes and the GitHub release. The signed `provenance.json` still names the planned "owner-held" custody; `docs/RELEASE-SIGNING.md` records the actual custody. Recommended: move the secret key offline and set a passphrase. |
| O-04 | Security contact / private reporting route | **DECIDED and CONFIGURED 2026-12-15:** GitHub private vulnerability reporting; enabled by the agent on the owner's instruction (`gh api -X PUT repos/<owner>/santa/private-vulnerability-reporting`, verified `enabled: true`). `SECURITY.md` names it. |
| O-05 | Independent reviewer | Review performed 2026-12-14 on `abfa226` (`docs/INDEPENDENT-REVIEW-V010.md`). Owner decisions 2026-12-15: all 7 blockers must be resolved, no risk acceptance for R-04, Santa signs with Ed25519 only, RSA verification of external signatures stays. All 7 blockers remediated in rc.2 (`docs/REMEDIATION-V010-RC2.md`); **independent re-review of rc.2 required** (G19 BLOCKED until then). | **Re-review of rc.2 performed 2026-12-15 on `39e09b9`** (`docs/INDEPENDENT-REVIEW-V010-RC2.md`): 6 of 7 blockers verified fixed; R-02 partially fixed → new blocker N-01; G19 remains BLOCKED. rc.3 remediation (`docs/REMEDIATION-V010-RC3.md`): N-01…N-05 addressed; **independent re-verification of rc.3 required** (G19 BLOCKED). **Final re-verification of rc.3 (`387a5c8`) on 2026-12-15:** N-01…N-05 verified fixed, G19 PASS; new N3-01 (LOW, documentation: restoring stale trust material with an old catalog backup re-authorizes a revoked key; `OPERATIONS.md` §10/§9a should require reconciling current certificates before publishing).
| O-11 | Inherent finite serving capacity (N-02 residual) | **ACCEPTED 2026-12-15** for v0.1.0 as documented: progressing slow clients from a few addresses can hold every slot; new clients then get a bounded `503` after `admission_wait_secs`; mitigation by sizing and network controls (`docs/OPERATIONS.md` §11). |
| O-06 | Supported distribution matrix | **DECIDED 2026-12-15:** v0.1.0 declares **only the tested systems** (Debian 12/13, Ubuntu 22.04/24.04, Fedora 43, AlmaLinux 9/10 as EL derivative, openSUSE Leap 16.0); **no RHEL or SLES claim** (S-130 matrix amendment). AlmaLinux and openSUSE Leap results are not RHEL/SLES evidence. |
| O-07 | Push branch / run hosted CI | **AUTHORIZED 2026-12-15:** push `implementation-v010` to `origin` (public repository; no force push, no merge, no tag) and run the complete hosted CI workflow. Results: `docs/RELEASE-READINESS-V010.md` §6. |
| O-08 | Authorization to merge, tag and publish v0.1.0 | **AUTHORIZED 2026-12-16** (after successful production signature verification): fast-forward `main` to `implementation-v010`, annotated tag `v0.1.0` on `b3722e9…`, public GitHub release with the signed artifacts; **EXECUTED 2026-12-16**: `main` fast-forwarded `4665530` → `a17bdbb`, signed tag `v0.1.0` (tag object `15028898…`) on `b3722e974b86…`, release published |
| O-10 | Default `max_connections_per_ip` | **DECIDED 2026-12-15:** keep **32** for v0.1.0 (IPv6 per /64); NAT/proxy guidance and `0` = off documented (`docs/OPERATIONS.md` §11). |
| O-09 | arm64/aarch64 evidence | **DECIDED 2026-12-15: exception for v0.1.0 only.** The emulated arm64/aarch64 evidence (qemu user mode, labeled) is accepted to close G17 **for v0.1.0**; it is not a native-client result (S-141) and does not set a policy for later releases. Native arm64 evidence remains expected for later releases. |
| O-12 | Catalog schema incompatibility between pre-releases | **ACCEPTED 2026-12-15:** catalogs of rc.1/rc.2 are migrated to schema v2 automatically (pre-migration backup kept); older binaries refuse v2; downgrade only by restoring the backup. Stated in the release notes. |
| O-13 | RP-01 (LOW, CLI): `santa artifact show sha256:<hex>` answers 404 | **DECIDED 2026-12-15:** no production-code change in v0.1.0; documented workaround (bare 64-hex digest) as known issue; fix planned for v0.1.1. |
| O-14 | RP-02 (production defect found by hosted CI on 2026-12-15): intermittent 404 from `openat2` EAGAIN | FIXED in `0.1.0-rc.4` (`src/serve.rs` `open_beneath`: bounded retry, containment unchanged). Material production-code change after the reviewed rc.3 → **targeted independent re-verification required** before the final release (task instruction); G19 approval covers rc.3 only until then. | **Independently verified 2026-12-16** (`docs/INDEPENDENT-REVIEW-V010-FINAL.md`): reproduced on rc.3 (35 × 404 in 20,000 requests), resolved in the release binary; containment unchanged.
| O-15 | RP-03 (LOW, pre-existing since D-11): after more than one publication per second, mutable files carry mtimes ahead of the clock and `santa serve` sends a `Last-Modified` later than `Date` (RFC 9110 MUST NOT). No security impact (clients verify signatures; a 304 only keeps the client's verified copy) and no observed client failure; surfaced as a false negative of the tamper test harness (hosted CI run 49631544237, fixed in the harness) | **DECIDED 2026-12-15:** document as a known issue in v0.1.0, fix in v0.1.1; no production-code change. |

## v0.1.1 maintenance backlog (deferred; not implemented in v0.1.0)

| ID | Item | Source |
|---|---|---|
| RP-01 | `santa artifact show` accepts the documented `sha256:` digest prefix | O-13 |
| RP-03 | `Last-Modified` never later than the HTTP `Date` | O-15 |
| MB-1 | `tests/recovery-trust.sh` exits non-zero on any unexpected outcome | `docs/INDEPENDENT-REVIEW-V010-FINAL.md` §5 |
| MB-2 | transient `503` (instead of `404`) when all bounded `openat2` `EAGAIN` retries are exhausted, containment unchanged | `docs/INDEPENDENT-REVIEW-V010-FINAL.md` §2, §7 |
| MB-3 | CI secret scan: scan the history of the tested commit only (or use the current ignore list); on the `v0.1.0` tag run (49734522875) gitleaks scanned later refs of the fresh clone with the release commit's older `.gitleaksignore` and reported 6 known public fingerprints from later evidence commits | hosted CI run 49734522875 |

## Risks

- R-01: rPGP does not evaluate revocation/expiry; Santa's policy code is security-relevant (review priority).
- R-02: arm64/aarch64 evidence is emulated (qemu user mode); no native arm64 hardware run.
- R-03: Clients may straddle generation switches; fail-closed retry behavior is documented (APT partial `InRelease` resume, detached signature mismatch).
- R-04: Three transitive advisories are ignored with justification (`deny.toml`); revisit when `pgp` moves to elliptic-curve 0.14 / ed25519-dalek 3.
- R-05: (rc.1) Slow-read clients could occupy serving connections up to the request timeout. rc.2: stalled connections are closed after `idle_timeout_secs` without progress and reclaimed under pressure (review R-04); a distributed attacker with many source addresses can still consume capacity up to `max_connections` while making minimal progress (documented in `docs/OPERATIONS.md`).
- R-06: Package-signing trust withdrawal stops future membership and publication; it cannot recall packages already downloaded or copied (documented, `docs/OPERATIONS.md` §9a).
- R-07: The CI workflow has never executed on a CI host (O-07).
- R-08: The catalog schema is v2 since rc.3 (`key_revocations`); older binaries refuse it. Downgrade needs the automatic pre-migration backup.
- R-09: `santa serve` in `openat2` mode requires procfs (`/proc/self/fd`) and refuses to start without it (N-03).

## Environment (observed 2026-12-14)

4 vCPU x86_64, 19 GiB RAM, ~620 GiB free disk (ZFS), Ubuntu 24.04 host,
Docker 29.10; no arm64 binfmt; no host musl cross compiler (container build).

## Commits

See `git log implementation-v010`.
