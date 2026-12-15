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

Status: **v0.1.0 release candidate** (`0.1.0-rc.1`). See
`docs/ACCEPTANCE.md` for verified evidence and open items.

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
  recovery, limits, security boundaries.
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
tests/offline-smoke.sh dist                             # offline install and smoke test
tests/saturation.sh <bin>                               # serving saturation by progressing slow readers
tests/clients/overload.sh <bin>                         # dnf5 / APT behaviour under admission limits
tests/run-gates.sh dist <new-dir> [prev-bin] [patterns] # every local gate, raw logs, never overwrites
cargo +nightly fuzz run deb_parse                       # fuzzing (see fuzz/)
```

## License

Apache-2.0, see `LICENSE`.
