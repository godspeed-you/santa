# Independent review handoff — Santa v0.1.0-rc.1

This package is for a reviewer **distinct from the implementing agent**
(SANTA-SPEC-01 S-142, gate G19). No independent review has taken place yet;
self-review results are recorded in `docs/ACCEPTANCE.md` and do not count.

## Scope requested

1. Security/code review of all Santa-owned code (`src/`, ~12.7k lines Rust including unit tests,
   `unsafe_code = "forbid"` crate-wide).
2. Trust-critical paths, in priority order:
   * `src/backend/rpm.rs` — RPM structure parser and verification chain
     (exact header bytes → OpenPGP header signature by a trusted key,
     SHA-256 header digest, signed payload digest over stored payload).
   * `src/openpgp.rs` — trust policy on top of rPGP: issuer matching,
     signing-capability, revocation and expiry evaluation (rPGP does not
     evaluate these), hash strength, cleartext/detached verification.
   * `src/serve.rs` — request path decoding, `openat2(RESOLVE_BENEATH)` and
     the canonical-path fallback, range/conditional handling.
   * `src/manager/publish.rs` — stage/validate/commit, pointer switch,
     retention carry-over, `verify_tree`, crash recovery.
   * `src/manager/export.rs` — bundle creation and receiving-side
     activation (hostile tar input).
   * `src/backend/deb.rs` — ar/control-tar parsing and decompression bounds.
   * `src/api.rs`, `src/config.rs`, `src/tls.rs` — authorization mapping,
     mTLS identity, input bounds, socket permissions.
3. Supply chain: `Cargo.lock`, `deny.toml` (three justified advisory
   ignores), SBOM (`scripts/sbom.py`), release build (`scripts/build-release.sh`).

## Threat model and claims to challenge

See `docs/SANTA-SPEC-01.md` S-100 and `docs/OPERATIONS.md` §12. Claims:

* An anonymous network attacker cannot read outside the published tree,
  reach management, or cause unbounded memory use.
* A malicious publisher cannot get an RPM published that is not signed by a
  key trusted for that repository, cannot rebind a coordinate to new bytes,
  and cannot make Santa execute package content.
* A compromised `santa serve` cannot sign, modify published content or read
  private state (process identity separation; see `tests/isolation.sh`).
* Interrupted publications never expose partial generations.

## How to reproduce the evidence

```sh
cargo test --locked --features fault-injection
cargo clippy --locked --all-targets --features fault-injection -- -D warnings
cargo deny check
scripts/build-release.sh x86_64 && scripts/build-release.sh aarch64
tests/clients/matrix.sh debian:12 debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 almalinux:9 almalinux:10 fedora:43 opensuse/leap:16.0
tests/isolation.sh && tests/diskfull.sh && tests/aarch64-smoke.sh
(cd fuzz && cargo +nightly fuzz run rpm_parse -- -max_total_time=600)
```

## Known limitations (not defects to rediscover)

* aarch64: functional smoke runs under explicit qemu user emulation;
  real arm64/aarch64 package-manager installs are blocked on owner decision
  O-02 (host binfmt registration or an arm64 host).
* systemd sandboxing directives are validated offline (`systemd-analyze
  verify`/`security`); role isolation is proven with real users and
  no-new-privs, not under a booted systemd.
* RHEL and SLES proper were not tested (AlmaLinux and openSUSE Leap are
  labeled derivatives/community distributions).

## Expected output

Findings with severity, file/line, failure scenario and suggested fix, and
an explicit statement of what was reviewed. Record the reviewer identity and
date in `docs/ACCEPTANCE.md` under G19.
