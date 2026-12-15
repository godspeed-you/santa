# Santa v0.1.0 — acceptance evidence

Traceability from SANTA-SPEC-01 gates and requirements to evidence. This is
not a specification. Status values: `PASS`, `FAIL`, `BLOCKED`, `NOT RUN`.
*spike* = Phase 0 prototype (`examples/feasibility.rs`); *RC* = release
candidate binary (`dist/`, hashes in §RC). Logs live in `docs/evidence/`.

Environment for all runs: 4 vCPU x86_64 (Intel i7-6600U), 19 GiB RAM, ZFS,
Linux 7.0 host, Docker 29.10; containers pinned by digest (recorded in each
log line `== server/client <image> (<digest>)`).

## Gate status

| Gate | Status | Evidence |
|---|---|---|
| G00 | PASS | Owner files preserved (`LICENSE` Apache-2.0, `.gitignore`, history); branch `implementation-v010`; toolchain pinned (`rust-toolchain.toml` 1.94.0, `Cargo.lock`); §G00 dependency/license assessment; owner decisions in `STATE.md` |
| G01 | PASS (*spike*) | §G01; `docs/evidence/phase0/apt-*.log` |
| G02 | PASS (*spike*) | §G02; `docs/evidence/phase0/rpm-*.log`; `tests/backends.rs` |
| G03 | PASS (x86_64 native; aarch64 emulated, labeled) | §G03; `rc-evidence.log`, `aarch64-smoke.log`, `matrix-arm64-server.log` |
| G04 | PASS | `tests/manager.rs` (CAS dedup, limits/quota, concurrent identical imports, interrupted-import recovery, lock exclusivity, unsafe layout), `src/catalog.rs` tests (schema/migration/FK/newer-schema refusal), `tests/crash.rs` (abort after object commit) |
| G05 | PASS (amd64 native; arm64 emulated) | §Client matrix; `docs/evidence/rc/matrix-*.log` |
| G06 | PASS (x86_64 native; aarch64 emulated) | §Client matrix |
| G07 | PASS | `src/backend/generic.rs` tests, `santa verify` (`rc-evidence.log`), independent `sqv`/`gpgv` verification of exact bytes (`aarch64-smoke.log`), expired/tampered rejection |
| G08 | PASS | `tests/manager.rs` (`publish_lifecycle_…`, `coordinate_collision_…`, idempotency replay, deterministic Packages), `tests/e2e.rs` |
| G09 | PASS | `tests/manager.rs` fault injection at 7 stages, `tests/crash.rs` real aborts before/after pointer switch, matrix transition + stale-install cases, 64×512 MiB concurrent downloads (`perf.jsonl`), export served by nginx (phase0) and activation (`tests/manager.rs`) |
| G10 | PASS | `tests/manager.rs` (`gc_plan_apply_respects_references`, `backup_restore_roundtrip`), restore → refresh reconstructs pointers |
| G11 | PASS | `tests/contract.rs` (OpenAPI ↔ routes), `tests/e2e.rs` (socket mode 0660, scope narrowing, mTLS admin/reader/publisher/unmapped/foreign-CA/no-cert, malformed requests, no anonymous writes) |
| G12 | PASS | `tests/e2e.rs` (CLI JSON, exit codes 0/2/3/4/5, streaming upload/download with digest check, remote server verification, operation query, idempotent retry), `tests/crash.rs` (timeout/disconnect → reconcile) |
| G13 | PASS | `tests/e2e.rs` serving section; client matrix through `santa serve`; serve after management shutdown (`isolation.log`) |
| G14 | PASS | §Security; fuzz smoke `fuzz-smoke.log`; `tests/properties.rs`; parser negative tests |
| G15 | PASS (identity separation) | `docs/evidence/rc/isolation.log` (23 checks as the serving identity), key rotation test, trust bootstrap docs; systemd sandbox validated offline only |
| G16 | PASS | `tests/diskfull.sh` (`diskfull.log`), `tests/crash.rs`, tamper detection (scrub, publication verification), no egress (isolation + internal networks), `unsafe-inventory.txt` |
| G17 | BLOCKED (owner disposition) | Full declared matrix executed with 0 failures (§RC): x86_64 natively; arm64/aarch64 clients and an aarch64 server under qemu user emulation. S-141 says emulation is not a native-client result, so the arm64 part needs owner acceptance of the emulation evidence or a native arm64 run. EL and openSUSE coverage uses labeled derivatives (AlmaLinux, Leap); no RHEL/SLES claims |
| G18 | PASS (budgets met) | `docs/evidence/rc/perf.jsonl` (§Resources): binary 7.3/6.4 MiB, idle RSS manage 4.5 MiB / serve 2.7 MiB |
| G19 | BLOCKED | fmt/clippy/rustdoc/deny/SBOM/secret scan PASS (§Supply chain); **independent review performed 2026-12-14 on `abfa226`** (`docs/INDEPENDENT-REVIEW-V010.md`): release-blocking findings R-01, R-02, R-03, R-04, R-11, R-12, R-14 open; test suite non-deterministic (R-14); CI workflow not executed on a CI host |
| G20 | BLOCKED | Clean-checkout build, checksums, RC-test-key signature, independent offline verification and smoke PASS (§RC); production signing identity, independent review and owner publication authorization outstanding |

## G00 — Dependency and license assessment

Candidates were evaluated in scratch crates via `cargo metadata`/`cargo tree`
(2026-12-14) and by reading the verification code paths of `rpm` and `pgp`.

| Candidate | Version | License | Crates | Native code | Result |
|---|---|---|---|---|---|
| `pgp` (rPGP) | 0.22.1 | MIT OR Apache-2.0 | 189 | none | **Selected** |
| `sequoia-openpgp` | 2.6.0 | LGPL-2.0-or-later | 95 | nettle (C) | Rejected: copyleft + C |
| `rpm` | 0.30.2 | Apache-2.0 OR MIT | 220 | opt. liblzma/zstd | Rejected: verifies re-serialized header bytes; buffers payload; pins `pgp` 0.20 |
| `debian-packaging` | 0.18.0 | MPL-2.0 | 437 | xz/zstd/bzip2 C, ring 0.16 | Rejected: footprint/network stack/C |
| `createrepo_rs` | 0.1.9 | GPL-2.0-or-later | 98 | SQLite/xz/zstd | Rejected: license |
| `rpmrepo_metadata` | 0.9.1 | MPL-2.0 | 81 | liblzma/zstd | Rejected: C; small generation scope |
| `rusqlite` bundled | 0.44 | MIT | — | SQLite 3.55.0 (allowed exception) | Selected |
| `rustls` + `ring` | 0.23 / 0.17 | Apache-2.0/MIT/ISC | — | ring C/asm | Selected |
| `hyper`, `tokio` | 1.x | MIT | — | none | Selected |
| `flate2`(miniz), `lzma-rs`, `ruzstd` 0.9.1, `tar` | — | MIT/Apache | — | none | Selected |

Policy (`deny.toml`): permissive licenses only; `cargo deny check` →
advisories ok, bans ok, licenses ok, sources ok. Justified advisory
exceptions: RUSTSEC-2023-0071 (rsa; verification only), RUSTSEC-2026-0387
(crypto-bigint via pgp; no secret-key ops on those curves),
RUSTSEC-2026-0620 (curve25519-dalek AVX-512 backend; only with nightly).
Fixed by upgrade: RUSTSEC-2026-0344 (ruzstd decompression bomb → 0.9.1),
RUSTSEC-2026-0459 (bundled SQLite → rusqlite 0.44 / SQLite 3.55.0).

## G01 / G02 — Feasibility (*spike*)

APT: spike-built repositories served by stock nginx on an internal network;
Debian 12 (apt 2.6.2/gpgv), Debian 13 (apt 3.0.4/sqv), Ubuntu 22.04 (2.4.15),
Ubuntu 24.04 (2.8.4): 11/11 each — install with `Architecture: all`
dependency, older version, upgrade, xz/zstd/gzip/none archives, Pre-Depends,
epoch; rejection of tampered package (`Hash Sum mismatch`), tampered
`InRelease` (`BADSIG` / "Message has been manipulated"), untrusted signer
(`NO_PUBKEY` / "Missing key"), expired metadata ("is expired").

RPM: fixtures built and signed by `rpmbuild`/`rpmsign` with ephemeral keys
(rpm 4.16.1.3/GnuPG 2.3.3 and rpm 6.0.2 formats; Ed25519 + RSA-3072
trusted, Ed25519 untrusted, unsigned). `tests/backends.rs`: trusted
signatures verify; untrusted, unsigned, out-of-repository-trust, payload
flip, truncated/extended payload, header flip and header flip with
recomputed unsigned digest are rejected with the intended codes. Clients
AlmaLinux 9.9 (dnf 4.14.0), AlmaLinux 10.3 (dnf 4.20.0), Fedora 43 (dnf5
5.2.18), openSUSE Leap 16.0 (zypper 1.14.102): 10/10 each with
`gpgcheck=1`, `repo_gpgcheck=1`, `pkg_gpgcheck=1`, `skip_if_unavailable=False`.
Finding D-07 (DNF ≥ 4.19/DNF5 skip filelists) fixed.

## G03 — Portability

* `scripts/build-release.sh` builds `--locked --release` static musl
  binaries in digest-pinned cross images with rust 1.94.0 (§RC).
* ELF: x86_64 `static-pie`, aarch64 `statically linked`; no `PT_INTERP`, no
  `DT_NEEDED` (`rc-evidence.log`).
* Minimal root: the x86_64 binary runs in an empty `FROM scratch` image
  (`--version`, `key generate`), and the full offline smoke runs with
  `--network none` (`rc-evidence.log`).
* aarch64: `tests/aarch64-smoke.sh` runs init, key generation, manage,
  APT+RPM publication, untrusted-RPM rejection, serve, traversal refusal
  under **qemu-aarch64 7.2 user emulation (explicit invocation, no binfmt)**;
  outputs verified independently by `gpgv`. Labeled emulation evidence.
* Crypto profile proven on all clients: OpenPGP v4 EdDSA Ed25519, SHA-512.

## Client matrix (*RC*)

`tests/clients/matrix.sh <server> <clients…>`: `santa manage` and `santa
serve` run as distinct non-root users (setpriv, no-new-privs, no caps) in the
server container; clients on an internal network without Internet. Per APT
client: install newest with dependencies, maintainer script on client only,
older version, upgrade, zstd/none archives, Pre-Depends, epoch, relationship
fields; tampered package, tampered `InRelease`, wrong `Signed-By` anchor,
expired metadata (`Acquire::Max-ValidTime=1`, stricter than default)
rejected; install from superseded indexes after a publication switch
(retained paths); new generation after refresh; rollback visible as fresh
generation. Per RPM client: the same plus rich and file dependencies,
rpm-6-format package, untrusted package-signing key rejection, metadata
without/with wrong anchor rejection.

| Server | Clients | Checks | Log |
|---|---|---|---|
| Debian 12 x86_64 | Debian 12 (apt 2.6.2), Debian 13 (3.0.4), Ubuntu 22.04 (2.4.15), Ubuntu 24.04 (2.8.4), AlmaLinux 9.9 (dnf 4.14.0, rpm 4.16.1.3), AlmaLinux 10.3 (dnf 4.20.0, rpm 4.19.1.1), Fedora 43 (dnf5 5.2.18, rpm 6.0.2), openSUSE Leap 16.0 (zypper 1.14.102, rpm 4.20.1), all x86_64 | 140 PASS / 0 FAIL | `matrix-server-debian12.log` |
| AlmaLinux 9.9 x86_64 (EL9 derivative) | Debian 13, AlmaLinux 9.9, openSUSE Leap 16.0 | 51 / 0 | `matrix-server-almalinux9.log` |
| Debian 13 x86_64 | Ubuntu 24.04, Fedora 43 | 35 / 0 | `matrix-server-debian13.log` |
| Debian 12 x86_64 | **arm64 (emulated):** Debian 12, Ubuntu 24.04, AlmaLinux 9.9, Fedora 43, openSUSE Leap 16.0 | 86 / 0 | `matrix-arm64-clients.log` |
| Debian 12 **aarch64 (emulated)**, aarch64 binary | arm64 (emulated): Debian 12, AlmaLinux 9.9 | 35 / 0 | `matrix-arm64-server.log` |
| nginx (non-Santa) serving a product export; Santa receiving host via `santa activate` | Debian 13, AlmaLinux 10.3, Ubuntu 24.04 | 24 / 0 | `static-export.log` |

Labels: AlmaLinux = Enterprise Linux derivative (not RHEL); openSUSE Leap
16.0 = community distribution (not SLES). arm64/aarch64 rows run under qemu
user emulation (binfmt registered with owner authorization, O-02).

## Security (G14–G16)

* Threat model coverage (S-100): anonymous attacker → `tests/e2e.rs`
  serving section (traversal, encoded traversal, dot paths, symlink escape,
  methods, header bounds), `src/serve.rs` tests (both containment modes);
  malicious publisher → trust/coordinate tests, maintainer scripts never
  executed (fixtures with scripts imported; only clients run them);
  malformed input → bounded parsers, RPM header work budget, decompression
  limits, fuzzing; compromised serve → isolation proof; interrupted
  mutation/disk exhaustion → fault injection, real aborts, `diskfull.sh`;
  dependency compromise → lockfile, `cargo deny`, SBOM.
* Fuzzing (`fuzz/`): deb_parse, rpm_parse, control_parse (with re-emission
  invariant), serve_path (containment invariants), manifest_inventory
  (inventory/manifest/signature/certificate parsing). Smoke: 60 s per target,
  seed 1, ~7.3 M executions, 0 crashes (`fuzz-smoke.log`). Longer campaign:
  `cargo +nightly fuzz run <target> -- -max_total_time=3600` nightly.
* Isolation (`isolation.log`): both roles non-root, CapEff 0, NoNewPrivs 1,
  different users; the serving identity cannot list/read private root,
  catalog, objects, keys, socket directory or socket, cannot create, modify,
  replace or delete published content, cannot read the management
  environment; the management identity owns no TCP sockets; serve owns only
  its listener and no outbound connections; serve answers HTTP 200 after
  management shutdown; `systemd-analyze verify` passes, offline exposure
  1.3 (manage) / 1.4 (serve). Limitation: systemd sandboxing not exercised
  under a booted systemd.
* Unsafe: Santa-owned code forbids `unsafe`; transitive inventory in
  `unsafe-inventory.txt` (C: SQLite, ring).
* Residual threats are documented in `docs/OPERATIONS.md` §12 (slow-read
  connection exhaustion is bounded by connection limits/timeouts but not
  prevented; denial audit records can grow under sustained unauthorized
  mTLS attempts; validly signed malicious content).

## Resources (G18)

`tests/perf/perf.sh` (`perf.jsonl`), release profile, ZFS, values in KiB:

| Metric | Budget | Measured (RC binary) |
|---|---|---|
| Stripped binary x86_64 / aarch64 | < 20 MiB | 7,687,952 B (7.3 MiB) / 6,671,488 B (6.4 MiB) |
| Idle RSS manage (30 s median) | < 30 MiB | 4,592 KiB |
| Idle RSS serve (30 s median) | < 30 MiB | 2,760 KiB |
| Peak RSS manage (10k publish + 512 MiB import/publish) | not budgeted | 32,816 KiB |
| 64 concurrent 512 MiB downloads (32 GiB total) | correct hashes, bounded memory | all hashes correct; 223.9 MiB/s aggregate; p50 145.3 s, p95 146.3 s; serve peak 17,304 KiB |
| 128 concurrent small downloads | correct | all correct, p95 0.01 s |
| 10,000 generic imports (sequential, socket) | — | 44.3 s, 226/s, p50 3.73 ms, p95 8.45 ms |
| Pagination over 10,000 records | page ≤ 1000 | 10 pages, 0.38 s |
| Draft PUT 10,000 members / publish | — | 0.58 s / 16.2 s |
| 512 MiB streamed import | no proportional memory | 7.7 s (66 MiB/s); manage peak unchanged (30.4 MiB → 30.4 MiB) |
| 3 repeated identical 512 MiB imports | dedup | object store unchanged (583,243 KiB) |
| Storage | — | objects 583 MB, catalog 8.5 MB, published 764 MB (published copy of payloads + retained generation; amplification ≈ 2× by design: CAS + published tree) |

Method: `tests/perf/perf.sh` on the static release binary; idle RSS = median
of 30 one-second `VmRSS` samples after start; peaks = `VmHWM`; loopback
TCP; no throughput/p95 targets are asserted (S-120). Both roles are within
budget; no owner disposition needed.

## Supply chain (G19)

fmt `--check`, `clippy -D warnings` (all targets, fault-injection
feature), all tests, `RUSTDOCFLAGS=-D warnings cargo doc`, `cargo deny
check`, `cargo audit` (with the three documented ignores), gitleaks over the
full git history (no leaks; working-tree scan: one false positive — the
public RC test-key fingerprint in `rc-evidence.log` — plus untracked
build/fuzz outputs only), SPDX 2.3 SBOM per artifact (`scripts/sbom.py`),
reproducibility via two independent clean-checkout builds (§RC). CI
workflow `.github/workflows/ci.yml` encodes the same gates; it has not run
on a CI host. Independent review: performed 2026-12-14 by an independent review agent (Claude Code, distinct from the implementing agent) on `abfa226`; see `docs/INDEPENDENT-REVIEW-V010.md`. G19 stays BLOCKED until the mandatory findings are fixed and re-verified.

## RC — release candidate evidence

| Item | Value |
|---|---|
| Source commit | `7798997` (code identical to `71f6611`; later commits change tests/docs only) |
| Toolchain | rustc 1.94.0 (4a4ef493e 2026-03-02), cargo 1.94.0, images `rust-musl-cross` pinned by digest |
| `santa-0.1.0-rc.1-x86_64-linux-musl` | sha256 `da63ece53b3acab6a8cc0c828ec7330ec59588d9593b4257deecccd28a865a65`, 7,687,952 B, static-pie, no PT_INTERP, 0 DT_NEEDED |
| `santa-0.1.0-rc.1-aarch64-linux-musl` | sha256 `64c71cf4da36bddc978fb29f2000b014a16d4f25c9fc23d0fd1b0e39a90a0c0f`, 6,671,488 B, static, no PT_INTERP, 0 DT_NEEDED |
| Reproducibility | two independent clean checkouts and clean target volumes per arch: byte-identical (`reproducibility.txt`) |
| SBOM | SPDX 2.3 per artifact (`artifacts/*.spdx.json`), 212 packages incl. SQLite 3.55.0 and ring C/asm |
| Checksums | `artifacts/SHA256SUMS` |
| RC signature | `artifacts/SHA256SUMS.asc` by an **ephemeral RC test key** `7D132357A944518204B50D866DB21B15D9B4C512` (`artifacts/RC-TEST-SIGNING-KEY.asc`); private key discarded; **not a production identity** |
| Independent verification | `sqv` 1.3.0 (Sequoia) in `debian:13 --network none`: signature valid; `sha256sum -c` OK |
| Offline install/smoke | `debian:12 --network none` (only `lo`): init, key generation, manage, generic publish, `santa verify` of manifest + artifact OK |
| Runtime gates on these binaries | `gates-status.txt`: all rc=0 (matrix ×5, static export, isolation, disk full, aarch64 smoke, perf) |

Not produced (owner-controlled): production signing of release artifacts,
publication/tag, independent review.
