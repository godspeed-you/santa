# Santa — implementation state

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
| Branch | `implementation-v010` (from `main` @ `4665530`), not pushed |
| Target | v0.1.0 release candidate (`0.1.0-rc.3`) |
| Current phase | 6 — release readiness; rc.3 independently re-verified 2026-12-15 (`docs/INDEPENDENT-REVIEW-V010-RC3.md`): **G19 PASS**; release still blocked by owner items (G17, G20, O-07, O-04) |
| RC source commit | `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808` (binaries in `dist/`, provenance in `docs/evidence/rc3/artifacts/`); rc.2 was `39e09b9…` |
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
| 6 Release readiness | G17–G20 | G18, G19 PASS; G17 (emulated-arm64 disposition, RHEL/SLES), G20 (production signing, publication) BLOCKED; hosted CI not run (O-07) |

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
| O-03 | Production release signing identity, key bootstrap/disclosure channel, release signing method | OPEN (G20). RC checksums are signed with an ephemeral test key only. |
| O-04 | Security contact / private reporting route for `SECURITY.md` | OPEN |
| O-05 | Independent reviewer | Review performed 2026-12-14 on `abfa226` (`docs/INDEPENDENT-REVIEW-V010.md`). Owner decisions 2026-12-15: all 7 blockers must be resolved, no risk acceptance for R-04, Santa signs with Ed25519 only, RSA verification of external signatures stays. All 7 blockers remediated in rc.2 (`docs/REMEDIATION-V010-RC2.md`); **independent re-review of rc.2 required** (G19 BLOCKED until then). | **Re-review of rc.2 performed 2026-12-15 on `39e09b9`** (`docs/INDEPENDENT-REVIEW-V010-RC2.md`): 6 of 7 blockers verified fixed; R-02 partially fixed → new blocker N-01; G19 remains BLOCKED. rc.3 remediation (`docs/REMEDIATION-V010-RC3.md`): N-01…N-05 addressed; **independent re-verification of rc.3 required** (G19 BLOCKED). **Final re-verification of rc.3 (`387a5c8`) on 2026-12-15:** N-01…N-05 verified fixed, G19 PASS; new N3-01 (LOW, documentation: restoring stale trust material with an old catalog backup re-authorizes a revoked key; `OPERATIONS.md` §10/§9a should require reconciling current certificates before publishing).
| O-11 | Residual serving-capacity risk N-02 of the rc.2 re-review | rc.3 removed the serialized admission (bounded, independent waiting; IPv6 /64 aggregation). **Remaining:** progressing slow clients from a few addresses/prefixes can still hold every slot; new clients then get a bounded `503` after `admission_wait_secs`. OPEN — owner to accept with the sizing guidance (`docs/OPERATIONS.md` §11) or require more; **not accepted** |
| O-06 | RHEL / SLES proper vs. labeled derivatives (AlmaLinux 9/10, openSUSE Leap 16) | OPEN — S-130 requires RHEL evidence for RHEL claims; current evidence is derivative-labeled. |
| O-07 | Push branch / run CI on the hosting platform | OPEN — not authorized; workflow written, not executed. |
| O-08 | Publication of v0.1.0 | OPEN (G20) |
| O-10 | Default `max_connections_per_ip` (32): keep, raise or disable (NAT-heavy deployments share one address; see `docs/REMEDIATION-V010-RC2.md` §10, §13) | OPEN (optional) |
| O-09 | Accept emulated arm64/aarch64 evidence for G17, or provide native arm64 hardware (S-141: emulation is not a native-client result) | OPEN |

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
