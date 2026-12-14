# Santa — implementation state

Normative input: `docs/SANTA-SPEC-01.md` (owner-provided, sha256
`7f179e59e18a51ebe086affb046b320109433c33320316696fa6d154e6bf0823`).
Evidence and requirement mapping: `docs/ACCEPTANCE.md`.

| Item | Value |
|---|---|
| Branch | `implementation-v010` (from `main` @ `4665530`) |
| Target | v0.1.0 release candidate (`0.1.0-rc.1`) |
| Current phase | 0 — Feasibility (G00–G03) |
| License | Apache-2.0 (owner-selected, `LICENSE`) |
| Toolchain | Rust 1.94.0 pinned (`rust-toolchain.toml`), edition 2024, MSRV 1.94 |

## Active work

- Phase 0: S-130, S-131, S-030..S-032, S-040..S-042, S-050, S-101; gates G00–G03.

## Decisions (implementation-level, recorded per spec §6)

| ID | Decision | Rationale / evidence |
|---|---|---|
| D-01 | OpenPGP via `pgp` (rPGP) 0.22.1, pure Rust, MIT OR Apache-2.0 | Only candidate that is pure Rust, permissively licensed and supports cleartext + detached signatures and v4 Ed25519/RSA. Santa adds trust policy (issuer match, signing flag, revocation, expiry, hash ≥ SHA-256) because rPGP does not evaluate these. |
| D-02 | Own bounded `.deb` (ar + control tar) parser; `tar`, `flate2` (miniz_oxide), `lzma-rs`, `ruzstd` for decompression | `debian-packaging` 0.18 pulls 437 crates incl. reqwest, async-std, ring 0.16, C xz/zstd/bzip2 and is MPL-2.0. Required surface is small and auditable. |
| D-03 | Own bounded RPM header parser + rPGP for signatures | `rpm` 0.30.2 verifies header signatures over *re-serialized* header bytes (not the exact stored bytes), `Package::open` buffers the whole payload, and it pins `pgp` 0.20 (duplicate OpenPGP stack). Santa verifies exact header bytes, SHA-256 header digest and the signed payload digest by streaming. |
| D-04 | Own RPM-MD XML writer | `createrepo_rs` is GPL-2.0-or-later (incompatible with distributing an Apache-2.0 combined binary under the owner's license choice); `rpmrepo_metadata` is MPL-2.0 and pulls C liblzma/zstd. Output validated with real DNF4, DNF5 and Zypper. |
| D-05 | Rejected `sequoia-openpgp` | LGPL-2.0-or-later and default nettle C backend; static-link relinking obligations and C dependency. |
| D-06 | Repository signing profile: OpenPGP v4, EdDSA Ed25519 (legacy encoding), SHA-512 signatures | Proven with gpgv (Debian 12, Ubuntu 22.04/24.04), sqv (Debian 13), DNF4/librepo (EL9, EL10), DNF5 (Fedora 43), Zypper (Leap 16). RSA-4096 generation exists but is not advertised until proven; RSA private-key operations in the `rsa` crate are subject to RUSTSEC-2023-0071 (Marvin), so Ed25519 is the default. |
| D-07 | RPM-MD primary lists every file path that a package in the same publication requires as a file dependency (in addition to createrepo's `/etc/`, `*bin/*`, `/usr/lib/sendmail` rule) | DNF ≥ 4.19 and DNF5 do not load filelists by default; EL10 and Fedora 43 failed to resolve a file dependency until this was added (evidence `docs/evidence/phase0/`). |
| D-08 | Static release builds in pinned `rust-cross/rust-musl-cross` images (digest-pinned in `scripts/build-release.sh`) | No host musl cross toolchain; container keeps the host unmodified. C code: bundled SQLite and ring only. |

## Owner decisions

| ID | Decision needed | Status |
|---|---|---|
| O-01 | Project license | RESOLVED: Apache-2.0 (owner, 2026-12-14). Dependency policy: permissive licenses compatible with Apache-2.0; no GPL/LGPL/AGPL in the shipped binary. |
| O-02 | aarch64 native-client installation (APT arm64, DNF/Zypper aarch64) requires running arm64 userspace. The host has no binfmt registration; registering qemu-user binfmt is a host-global change. | OPEN — authorization to register binfmt (or access to an arm64 host/VM) needed for G17. |
| O-03 | Production signing identity, key bootstrap channel, release signing method | OPEN (G20) |
| O-04 | Security contact for `SECURITY.md` | OPEN |
| O-05 | Independent reviewer | OPEN (G19) |
| O-06 | RHEL / SLES proper (spec S-130 requires labeling derivatives) | AlmaLinux 9/10 and openSUSE Leap 16 used and labeled as derivatives/community distributions. |

## Risks

- R-01: rPGP does not evaluate revocation/expiry; Santa's own policy code is security-relevant and needs independent review.
- R-02: aarch64 coverage depends on O-02.
- R-03: APT resumes partial `InRelease` downloads with Range requests; a mutable entrypoint changing between attempts yields a split failure (fail closed). Documented as retry behavior for publication transitions.

## Environment (observed 2026-12-14)

4 vCPU x86_64, 19 GiB RAM, ~620 GiB free disk, Ubuntu 24.04 host, Docker 29.10
with Debian/Ubuntu/AlmaLinux/Fedora/openSUSE images; no arm64 binfmt; no
host musl cross compiler (container build used).

## Commits

See `git log implementation-v010`.
