# Santa compatibility matrix (v0.1.1)

Only **actually tested** systems are listed, with real package managers
and verification enabled (`Signed-By`, `gpgcheck=1`, `repo_gpgcheck=1`);
owner decision O-06 (tested systems only) still applies. Container images
are pinned by digest (`tests/images.lock`), VM images by SHA-256
(`tests/packages/vm-images.lock`). v0.1.1 arm64 evidence is **native**
(GitHub-hosted `ubuntu-24.04-arm` runners); the v0.1.0 emulation exception
(O-09) is not carried forward. Run identities and digests:
`docs/ACCEPTANCE.md` (v0.1.1).

## Santa server (management and serving)

| Platform | Tested on | Method |
|---|---|---|
| Linux x86_64 | Debian 12, Debian 13, AlmaLinux 9.9 (containers); Ubuntu 24.04 runner VM and AlmaLinux 9.9 VM under booted systemd | native |
| Linux aarch64 | Debian 12, AlmaLinux 9.9 (containers); Ubuntu 24.04 arm64 runner VM under booted systemd | **native** arm64 |
| Minimal runtime | container without network interfaces, x86_64 and aarch64 | native |

Requirements: Linux kernel ≥ 5.6 recommended: `santa serve` then uses
`openat2`, also under the packaged 0.1.1 `santa-serve.service` (the v0.1.0
example unit's `RestrictSUIDSGID=yes` rejected `openat2` and forced the
fallback; review NF-4). Without `openat2` it uses the userspace
beneath-walk fallback. procfs at `/proc` for `santa serve` in `openat2`
mode (and for the fallback's completion check), one filesystem for the
published tree. No other runtime dependency. The booted-systemd tests
assert the containment mode under the packaged unit.

## Repository clients (unchanged contract, re-tested with 0.1.1)

| Distribution | Package manager | Architectures tested |
|---|---|---|
| Debian 12 | apt 2.6.2 | amd64, arm64 (native) |
| Debian 13 | apt 3.0.4 | amd64, arm64 (native) |
| Ubuntu 22.04 | apt 2.4.15 | amd64, arm64 (native) |
| Ubuntu 24.04 | apt 2.8.4 | amd64, arm64 (native) |
| AlmaLinux 9.9 (Enterprise Linux 9 derivative) | dnf 4.14.0, rpm 4.16.1.3 | x86_64, aarch64 (native) |
| AlmaLinux 10.3 (Enterprise Linux 10 derivative) | dnf 4.20.0, rpm 4.19.1.1 | x86_64, aarch64 (native) |
| Fedora 43 | dnf5 5.2.18, rpm 6.0.2 | x86_64, aarch64 (native) |
| openSUSE Leap 16.0 | zypper 1.14.102, rpm 4.20.1 | x86_64, aarch64 (native) |
| Generic artifacts | `santa verify`; GnuPG `gpgv`, Sequoia `sqv` | x86_64 |
| Static export | nginx (non-Santa HTTP server), offline activation | x86_64 |

## Native Santa packages (new in v0.1.1)

Installation of Santa itself from the verified local package file with the
system's ordinary mechanism (not from a signed repository):

| Distribution | Package / mechanism | x86_64 | aarch64 | Booted systemd |
|---|---|---|---|---|
| Debian 12 / 13 | `santa_0.1.1_{amd64,arm64}.deb`, `apt-get install ./…` (dpkg 1.21.23 / 1.22.22) | native | native | — |
| Ubuntu 22.04 | same (dpkg 1.21.1ubuntu2.6) | native | native | — |
| Ubuntu 24.04 | same (dpkg 1.22.6ubuntu6.6) | native | native | **yes** (runner VM, systemd 255, x86_64 and arm64) |
| AlmaLinux 9.9 | `santa-0.1.1-1.{x86_64,aarch64}.rpm`, `dnf install ./…` | native | native | **yes** (VM, systemd 252, x86_64) |
| AlmaLinux 10.3 | same | native | native | — |
| Fedora 43 | same (dnf5; warns that the OpenPGP check is skipped for a command-line package) | native | native | — |
| openSUSE Leap 16.0 | same, `zypper install --allow-unsigned-rpm ./…` | native | native | — |

Container tests run without a service manager and with `--network none`
(installation offline); they cover install, standalone operation,
reinstall, removal, purge/erase, reinstallation, upgrade from an older
test package, adoption of a v0.1.0 standalone deployment and conflicting
accounts/paths. Image policies observed and accounted for: Ubuntu images
exclude `/usr/share/doc` from dpkg, Fedora images set `tsflags=nodocs`,
openSUSE images set `rpm.install.excludedocs`. On systems with
`needrestart` (Ubuntu 24.04 by default) package upgrades can trigger
automatic service restarts by system policy (`docs/OPERATIONS.md` §2a).

**Not claimed:** RHEL and SLES (AlmaLinux and openSUSE Leap results are not
RHEL/SLES evidence); installing Santa's packages from a signed repository
(they are natively unsigned); other distributions.

## Package formats and signatures

Unchanged from v0.1.0 (see below). Santa's own repository signing keys
remain OpenPGP v4 Ed25519 only; Santa's release assets are authenticated
by Sigstore keyless signing (`docs/RELEASE-SIGNING.md`). Post-quantum and
other signature profiles are not supported.

---

## Historical: Santa v0.1.0 compatibility matrix (unchanged record)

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
