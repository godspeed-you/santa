# Santa

> One binary. Multiple package formats. Zero external runtime dependencies.

Santa imports already-built packages, verifies and stores them by SHA-256,
generates native repository metadata, publishes signed static repository
generations and serves them to standard clients:

* **APT** binary repositories (`.deb`) for Debian/Ubuntu: signed `InRelease`,
  `Release`/`Release.gpg`, `Acquire-By-Hash`, `Valid-Until`.
* **RPM-MD** repositories (`.rpm`) for DNF and Zypper: packages must already be
  natively signed by an explicitly trusted key; `repomd.xml` is signed.
* **Generic** immutable artifacts with an exact-byte signed JSON manifest.

The same static executable runs the management service (`santa manage`), the
anonymous read-only distribution server (`santa serve`) and the CLI. No
reprepro, aptly, createrepo_c, dpkg, rpm, GnuPG, Python, database server or
web server is needed at runtime. Published trees are ordinary static files
that also work on any HTTP server without Santa.

Status: **v0.1.0** (first release). See
`docs/RELEASE-READINESS-V010.md` for the release state,
`docs/RELEASE-NOTES-V010.md` for what is included and the known
limitations, and `docs/COMPATIBILITY.md` for the tested systems.

## Install

Download the binary for your architecture (`santa-0.1.0-x86_64-linux-musl`
or `santa-0.1.0-aarch64-linux-musl`) together with `SHA256SUMS`,
`SHA256SUMS.asc` and `SANTA-RELEASE-KEY.asc`, and check that the release
key has this fingerprint (`gpg --show-keys SANTA-RELEASE-KEY.asc`):

```
Santa release signing key (v0.1.x)
7C19 03E9 7925 328A B47F  5E1C A2CF 5A98 1D67 25B6
```

Then verify:

```sh
gpg --dearmor < SANTA-RELEASE-KEY.asc > santa-release-key.gpg   # gpgv needs a binary keyring
gpgv --keyring ./santa-release-key.gpg SHA256SUMS.asc SHA256SUMS
sha256sum -c --ignore-missing SHA256SUMS
install -m 0755 santa-0.1.0-x86_64-linux-musl /usr/local/bin/santa
santa --version          # version, source commit and tree
```

Details: `docs/RELEASE-SIGNING.md`. Requirements: Linux x86_64 or aarch64,
kernel ≥ 5.6 recommended, procfs at `/proc` for `santa serve`; nothing else
at runtime.

## Quick start (single host, two users)

```sh
# as root: identities and directories (see docs/OPERATIONS.md §2 for details)
useradd -r santa-manage; useradd -r santa-serve; groupadd -r santa-admin; usermod -aG santa-admin santa-manage
install -d -m 0755 /etc/santa /etc/santa/trusted; install -d -o santa-manage -m 0700 /etc/santa/keys
install -d -m 0755 /var/lib/santa; install -d -o santa-manage -m 0700 /var/lib/santa/private
install -d -o santa-manage -m 0755 /var/lib/santa/published; install -d -o santa-manage -g santa-admin -m 2750 /run/santa
cp packaging/config/*.toml /etc/santa/

# management role
sudo -u santa-manage santa init --config /etc/santa/manage.toml
sudo -u santa-manage santa key generate --out-dir /etc/santa/keys      # prints <FPR>
sudo -u santa-manage santa manage --config /etc/santa/manage.toml &
# serving role (read-only, different user)
sudo -u santa-serve santa serve --config /etc/santa/serve.toml &

# administration over the local socket (member of santa-admin)
santa repo create deb --type apt --signing-key <FPR> --suite stable --component main --arch amd64
santa channel create deb stable
santa artifact import --format deb ./example_1.0-1_amd64.deb            # prints sha256:<digest>
santa draft add deb stable --component main sha256:<digest>
santa snapshot create deb stable                                         # prints snap-<id>
santa publish deb stable --snapshot snap-<id>
```

Client (key distributed out of band, fingerprint compared first):

```text
# /etc/apt/sources.list.d/example.sources
Types: deb
URIs: http://repo.example.org:8080/apt/deb/stable/
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/example.asc
```

For RPM, put the trusted package-signing key into `/etc/santa/trusted/`,
create the repository with `--type rpm --trusted-key <FPR>` and configure
clients with `gpgcheck=1` and `repo_gpgcheck=1` (`packaging/clients/santa.repo`).

## Documentation

* `docs/OPERATIONS.md` — installation, configuration, trust bootstrap, key
  rotation, publishing, retention/GC, export and mirrors, mTLS, backup and
  recovery (with trust reconciliation), limits and overload behaviour,
  NAT/proxy guidance, security boundaries.
* `docs/COMPATIBILITY.md` — tested distributions, package managers and
  architectures (native vs. emulated).
* `docs/RELEASE-NOTES-V010.md`, `CHANGELOG.md` — release contents and
  known limitations.
* `docs/RELEASE-SIGNING.md` — release key, signing and verification.
* `SECURITY.md` — private vulnerability reporting.
* `docs/openapi.yaml` — management API (`/v1`).
* `docs/SANTA-SPEC-01.md` — product specification.
* `docs/ACCEPTANCE.md` — gate evidence; `STATE.md` — implementation state.
* `packaging/` — systemd units, example configuration, client examples.

## Building and testing

```sh
cargo build --release --locked                          # host build
scripts/build-release.sh x86_64|aarch64                 # static musl release builds (Docker)
cargo test --locked --features fault-injection          # unit, integration, e2e, contract, property tests
tests/clients/matrix.sh debian:12 debian:12 almalinux:9 # real APT/DNF/Zypper against the release binary
tests/isolation.sh                                      # role separation proof
tests/diskfull.sh                                       # disk exhaustion on a size-limited tmpfs
tests/clients/static-export.sh                          # export on nginx + receiving-side activation
tests/aarch64-smoke.sh                                  # aarch64 binary under qemu user emulation
tests/perf/perf.sh                                      # RSS / scale / streaming measurements
tests/perf/serve-ab.sh <bin-A> <bin-B>                  # A/B serving throughput of two binaries
scripts/release-candidate.sh                            # double build, provenance, SBOMs, test signature, verification
SANTA_RELEASE_SIGNING=external scripts/release-candidate.sh dist   # release build, signed afterwards by the key holder
tests/offline-smoke.sh dist                             # offline install and smoke test
tests/saturation.sh <bin>                               # serving saturation by progressing slow readers
tests/clients/overload.sh <bin>                         # dnf5 / APT behaviour under admission limits
tests/run-gates.sh dist <new-dir> [prev-bin] [patterns] # every local gate, raw logs, never overwrites
tests/recovery-trust.sh <bin>                           # restore + trust reconciliation (N3-01)
cargo +nightly fuzz run deb_parse                       # fuzzing (see fuzz/)
```

## License

Apache-2.0, see `LICENSE`.
