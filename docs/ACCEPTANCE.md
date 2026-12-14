# Santa v0.1.0 — acceptance evidence

Traceability from SANTA-SPEC-01 gates and requirements to evidence. This is
not a specification. Status values: `PASS`, `FAIL`, `BLOCKED`, `NOT RUN`.
Evidence produced by the Phase 0 spike (`examples/feasibility.rs`) is marked
*spike*; evidence against the release candidate binary is marked *RC*.

## Gate status

| Gate | Status | Evidence |
|---|---|---|
| G00 | PASS | Repository preserved (owner `LICENSE`, `.gitignore`, history kept; work on `implementation-v010`); toolchain pinned `rust-toolchain.toml` (1.94.0) + `Cargo.lock`; dependency/license assessment §G00; owner decisions in `STATE.md`. |
| G01 | PASS (*spike*) | §G01 |
| G02 | PASS (*spike*) | §G02 |
| G03 | NOT RUN | §G03 (static builds of both targets produced; minimal-root and aarch64 execution of the full binary pending) |
| G04–G20 | NOT RUN | — |

## G00 — Dependency and license assessment (Phase 0)

Candidates were evaluated by adding them to scratch crates and inspecting
`cargo metadata` / `cargo tree` (2026-12-14) and, for `rpm` and `pgp`, by
reading the verification code paths.

| Candidate | Version | License | Transitive crates | Native code | Result |
|---|---|---|---|---|---|
| `pgp` (rPGP) | 0.22.1 | MIT OR Apache-2.0 | 189 | none (pure Rust; `libbz2-rs-sys` is a Rust port, disabled) | **Selected** for all OpenPGP operations |
| `sequoia-openpgp` | 2.6.0 | LGPL-2.0-or-later | 95 | `nettle-sys` (C) | Rejected: copyleft + C backend |
| `rpm` | 0.30.2 | Apache-2.0 OR MIT | 220 | optional liblzma/zstd (C) | Rejected: signature verified over re-serialized header (not exact bytes); payload buffered in memory; depends on `pgp` 0.20 |
| `debian-packaging` | 0.18.0 | MPL-2.0 | 437 | xz, zstd, bzip2 (C), ring 0.16 | Rejected: footprint, network stack, C code |
| `createrepo_rs` | 0.1.9 | GPL-2.0-or-later | 98 | SQLite, xz, zstd (C) | Rejected: license |
| `rpmrepo_metadata` | 0.9.1 | MPL-2.0 | 81 | liblzma, zstd (C) | Rejected: C code; generation is small |
| `rusqlite` (bundled) | 0.37 | MIT | — | SQLite (C, allowed exception) | Selected (catalog) |
| `rustls` + `ring` | 0.23 / 0.17 | Apache-2.0/MIT/ISC | — | ring (C/asm) | Selected (TLS) |
| `hyper` 1, `tokio` 1 | — | MIT | — | none | Selected (HTTP) |
| `flate2` (miniz_oxide), `lzma-rs`, `ruzstd`, `tar` | — | MIT/Apache-2.0 | — | none | Selected (decompression of control archives, gzip output) |

Advisory note: the `rsa` crate (dependency of `pgp`) is affected by
RUSTSEC-2023-0071 (timing side channel in private-key operations). Santa only
performs RSA *public* operations (verifying upstream RPM signatures); its own
signing profile is Ed25519.

## G01 — APT feasibility (*spike*)

Method: `tests/clients/feasibility.sh apt <image>`. The spike builds a signed
repository from fixtures created by `dpkg-deb` 1.21.23 (`tests/fixtures/build-fixtures.sh`),
serves it with stock `nginx:alpine` (non-Santa) on an internal Docker network
without Internet access, and runs the real client with a Deb822 source,
`Signed-By:` repository-scoped key and default security settings (no
`trusted=yes`, no `--allow-unauthenticated`, no Valid-Until override). No
subprocess is spawned by Santa code.

| Client | APT | Verifier | Result |
|---|---|---|---|
| Debian 12 (`debian:12`) amd64 | 2.6.2 | gpgv | 11/11 PASS |
| Debian 13 (`debian:13`) amd64 | 3.0.4 | sqv | 11/11 PASS |
| Ubuntu 22.04 (`ubuntu:22.04`) amd64 | 2.4.15 | gpgv | 11/11 PASS |
| Ubuntu 24.04 (`ubuntu:24.04`) amd64 | 2.8.4 | gpgv | 11/11 PASS |

Checks per client: install newest with dependency on `Architecture: all`
package; maintainer script runs on the client; explicit older version;
upgrade; xz/zstd/gzip/uncompressed control+data archives; Pre-Depends; epoch
ordering; rejection of tampered package bytes (`Hash Sum mismatch`), tampered
`InRelease` (`BADSIG` / sqv "Message has been manipulated"), metadata signed by
an untrusted key (`NO_PUBKEY` / "Missing key"), and correctly signed but
expired metadata ("Release file … is expired"). Logs: `docs/evidence/phase0/apt-*.log`.

## G02 — RPM feasibility (*spike*)

Fixtures built by `rpmbuild` and signed by `rpmsign` with ephemeral GnuPG
keys (EL9 rpm 4.16.1.3 / GnuPG 2.3.3: Ed25519 and RSA-3072 trusted keys,
Ed25519 untrusted key; Fedora 43 rpm 6.0.2 signing format). Private keys were
discarded; public keys are in `tests/fixtures/keys/`.

Santa verification (`tests/backends.rs`, independent fixtures): trusted
Ed25519, RSA and rpm-6-format signatures verify; untrusted signer, unsigned
package, valid signature from a key outside the repository trust set,
payload byte flip, truncated/extended payload, header byte flip, and header
byte flip with a recomputed unsigned SHA-256 digest are rejected with the
intended error codes.

Client results (`tests/clients/feasibility.sh rpm <image>`, `gpgcheck=1`,
`repo_gpgcheck=1`, Zypper `pkg_gpgcheck=1`, `skip_if_unavailable=False`):

| Client | Package manager / rpm | Result |
|---|---|---|
| AlmaLinux 9.9 (`almalinux:9`, EL9 derivative) x86_64 | dnf 4.14.0, rpm 4.16.1.3 | 10/10 PASS |
| AlmaLinux 10.3 (`almalinux:10`, EL10 derivative) x86_64 | dnf 4.20.0, rpm 4.19.1.1 | 10/10 PASS |
| Fedora 43 (`fedora:43`) x86_64 | dnf5 5.2.18.0, librepo 1.20.0, rpm 6.0.2 | 10/10 PASS |
| openSUSE Leap 16.0 (`opensuse/leap:16.0`) x86_64 | zypper 1.14.102, rpm 4.20.1 | 10/10 PASS |

Checks: install newest with rich dependency and file dependency on a `noarch`
package; scriptlet runs on client; explicit older version; upgrade; epoch
ordering; RSA- and rpm6-signed packages; rejection of tampered `repomd.xml`
("Bad GPG/PGP signature", Zypper "Signature verification failed for
repomd.xml"), metadata signed by another key ("Signing key not found"), and a
tampered package (DNF: checksum mismatch against signed metadata; Zypper:
rpm "Signature does not verify"). Logs: `docs/evidence/phase0/rpm-*.log`.

Finding: DNF ≥ 4.19 and DNF5 no longer load filelists by default; file
dependencies outside createrepo's primary file rule fail. Resolved by D-07.

## G03 — Portability (in progress)

`scripts/build-release.sh x86_64|aarch64` builds `--locked --release` static
musl binaries in digest-pinned cross images. Phase 0 result for the current
binary: `ELF 64-bit x86-64 static-pie linked` and `ELF 64-bit ARM aarch64
statically linked`. Minimal-root and aarch64 execution of the full product
binary are recorded when the production binary exists.
