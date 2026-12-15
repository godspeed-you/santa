# Santa v0.1.0 — compatibility matrix

This matrix lists what was **actually tested**, with real package managers
and verification enabled (`Signed-By`, `gpgcheck=1`, `repo_gpgcheck=1`), as
decided by the owner on 2026-12-15 (O-06: tested systems only). Systems not
listed are not claimed. Container images are pinned by digest
(`tests/images.lock`); the release evidence records the image reference,
platform, execution method and the exact Santa binary digest for every run
(`docs/ACCEPTANCE.md`, `docs/RELEASE-READINESS-V010.md`).

## Santa server (management and serving)

| Platform | Tested on | Method |
|---|---|---|
| Linux x86_64 | Debian 12 (bookworm), Debian 13 (trixie), AlmaLinux 9.9 (EL9 derivative) | native |
| Linux aarch64 | Debian 12 (bookworm) | **emulated** (qemu user mode); accepted for v0.1.0 only (O-09) |
| Minimal runtime | empty `FROM scratch` container, no network | native x86_64 |

Requirements: Linux kernel ≥ 5.6 recommended (`openat2`; older kernels use
the logged canonical-path fallback), procfs at `/proc` for `santa serve` in
`openat2` mode, one filesystem for the published tree. No other runtime
dependency.

## Clients

| Distribution | Package manager | Architectures tested |
|---|---|---|
| Debian 12 | apt 2.6.2 | amd64 (native), arm64 (**emulated**) |
| Debian 13 | apt 3.0.4 | amd64 (native) |
| Ubuntu 22.04 | apt 2.4.15 | amd64 (native) |
| Ubuntu 24.04 | apt 2.8.4 | amd64 (native), arm64 (**emulated**) |
| AlmaLinux 9.9 (Enterprise Linux 9 derivative) | dnf 4.14.0, rpm 4.16.1.3 | x86_64 (native), aarch64 (**emulated**) |
| AlmaLinux 10.3 (Enterprise Linux 10 derivative) | dnf 4.20.0, rpm 4.19.1.1 | x86_64 (native) |
| Fedora 43 | dnf5 5.2.18, rpm 6.0.2 | x86_64 (native), aarch64 (**emulated**) |
| openSUSE Leap 16.0 | zypper 1.14.102, rpm 4.20.1 | x86_64 (native), aarch64 (**emulated**) |
| Generic artifacts | `santa verify`; GnuPG `gpgv`, Sequoia `sqv` | x86_64 |
| Static export | nginx (non-Santa HTTP server), offline activation | x86_64 |

**Not claimed:** Red Hat Enterprise Linux and SUSE Linux Enterprise were not
tested. AlmaLinux results are not RHEL evidence and openSUSE Leap results
are not SLES evidence. Native arm64 hardware was not used; the arm64 rows
are qemu user-mode emulation (S-141: not a native-client result).

## Package formats and signatures

| Format | Santa produces | Accepted input |
|---|---|---|
| APT | `InRelease` (cleartext-signed), `Release` + `Release.gpg`, `Packages` (plain and gzip), `Acquire-By-Hash`, `Valid-Until` | binary `.deb` (control: gz, xz, zst, none) |
| RPM-MD | signed `repomd.xml` (`.asc`), primary/filelists/other, checksum-addressed | binary `.rpm` natively signed by an explicitly trusted key (Ed25519 or RSA ≥ 2048 bits; header signature, header digest, payload digest verified) |
| Generic | exact-byte signed JSON manifest | any file (not executed or unpacked) |

Santa's own signing keys are OpenPGP v4 Ed25519 (SHA-512) only. Not
supported in v0.1.0: source packages, RPM delta/module/advisory metadata,
APT `Contents` indexes, post-quantum or other signature profiles.

## Behaviour under overload

Refusals are `503` with `Retry-After: 5`. With the default limits dnf5 and
APT completed every tested installation; with a per-address limit of 1 dnf5
retried refused downloads successfully in the tested runs, but this is
timing dependent and **not guaranteed** (a refused `repomd.xml.asc` makes
DNF fail closed). See `docs/OPERATIONS.md` §11 for NAT, reverse-proxy and
sizing guidance.
