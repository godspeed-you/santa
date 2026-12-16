# Independent review handoff — Santa v0.1.1

This asks a reviewer **distinct from the implementing agent** to assess the
complete v0.1.1 delta (gate G19, SANTA-SPEC-01 §18.9). The implementing
agent's own tests are evidence, not approval; G19 stays BLOCKED until the
review is recorded. The v0.1.0 handoffs are preserved in git history
(`docs/REVIEW-HANDOFF.md` at `9355c29` and earlier) and the v0.1.0 reviews
in `docs/INDEPENDENT-REVIEW-V010*.md`.

## Exact delta

* Reviewed baseline: `main` = `9355c29bfc4dd6344b980e9fa1332d522c50e3495da3ecb89454a800621be34f`
  (v0.1.0 production code = `b3722e97…` = rc.4; `git diff b3722e9 9355c29 -- src` is empty).
* Candidate `v0.1.1-rc.1`: `d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293`
  (tree `c0a9f7d39ad186edfb49702cc8652dfb0c08243e92ef78bcd0d31a3d8344dddf`),
  branch `implementation-v011`; later commits on the branch add evidence and
  documentation only (`git diff d81b2d1 implementation-v011 -- src build.rs Cargo.toml Cargo.lock scripts packaging .github tests`
  must be empty for this handoff to apply).
* Signed candidate assets: release run 49784098851, artifact
  `release-candidate-signed` (digests in `docs/evidence/v011/rc1/SHA256SUMS`).
* Production code: `git diff 9355c29 <candidate> -- src build.rs Cargo.toml Cargo.lock`
  — `src/serve.rs` (validators, 503, fallback walk), `src/cli.rs`
  (artifact show), `src/faults.rs` (counted test-only fault),
  `src/manager/publish.rs` and `src/manager/export.rs` (D-11 removal),
  `src/util.rs` (date parser), version 0.1.1. No new dependency
  (`Cargo.lock`: own version only).
* Everything else: `git diff --stat 9355c29 <candidate>` (packaging,
  release tooling, workflows, tests, docs, evidence).

## Areas to assess

| # | Area | Where | Please challenge |
|---|---|---|---|
| 1 | RP-01 digest normalization | `src/cli.rs` `ArtifactCmd::Show`, `util::Sha256Digest::parse`, `docs/openapi.yaml` | grammar exactly bare/`sha256:` lower-case hex; rejection before any request; API path behaviour (literal colon, percent-encoded form refused); authorization and exit codes unchanged |
| 2 | RP-03 HTTP validators | `src/serve.rs` `validators`, `not_modified`, `if_range_matches`, `respond` | no false 304 for any mutable representation (same-second generations, rollback, clock moves, future mtimes); `Last-Modified` ≤ `Date`; `If-None-Match` precedence; `If-Range`; immutable caching unchanged; removal of `monotonic_mtime` has no other dependency (exports, activation) |
| 3 | MB-2 retry exhaustion | `retry_beneath`, `RetryExhausted`, `openat2_supported` | identical flags/fd/path on every attempt; exactly 32 attempts; only EAGAIN retried; 503 is `no-store` without validators or paths; startup probe cannot select the fallback because of EAGAIN; the fault hook (`faults::count`) is a no-op without `fault-injection` |
| 4 | **F-1 fallback walk** (new security-relevant code) | `src/serve.rs` `open_walk`, `open_contained` | equivalence with `RESOLVE_BENEATH \| RESOLVE_NO_MAGICLINKS`; no path of any component sequence or concurrent rename/swap reaches outside the root; `..` handling via the walk's stack; absolute links; link and step bounds; O_PATH/readlinkat semantics; R-17 dot-component check on the resolved components; descriptor usage per request |
| 5 | MB-1 / MB-3 test correctness | `tests/recovery-trust.sh`, `tests/recovery-trust-selftest.sh`, `scripts/secret-scan.sh`, `tests/secret-scan-history.sh` | every outcome asserted; status preserved through cleanup; exact-commit scope (no `--all`), merge diffs, configuration of the tested tree, incomplete history refused |
| 6 | **Privileged package scripts** | `packaging/native/common.sh`, `deb/*`, `rpm/santa.spec.in`, `build-packages.sh` | account reuse rules; no symlink following; no modification of existing state or accounts; failure atomicity (DEB preinst / RPM %pre abort; `set -e` in RPM); conffile/noreplace semantics; removal/purge preserve state; no service start/enable/restart |
| 7 | Package lifecycle and service isolation evidence | `tests/packages/*`, CI jobs `packages-*`, `systemd-deb`, `systemd-rpm` | adequacy of the booted-systemd proof (namespace-level checks, identities, capabilities, socket authorization, serving without management, upgrade/removal) |
| 8 | Native package authenticity boundary | `docs/RELEASE-SIGNING.md` §4, `docs/OPERATIONS.md` §2.0 | no advice that weakens signature policy; zypper `--allow-unsigned-rpm` for one verified file (owner decision O-20) |
| 9 | Reproducibility | `scripts/release-candidate.sh`, `packaging/native/toolchain.lock`, `release.yml` `rebuild`/`compare` | byte-identical binaries and packages; nothing faked (complete archives compared, not payloads only) |
| 10 | **GitHub Actions permissions, OIDC identity, authorization** | `.github/workflows/release.yml`, `ci.yml` | `id-token: write` only in `sign-candidate`/`sign-release`; `contents: write` only in `publish`; no untrusted input in signing jobs; tag/annotated/commit checks; fail-closed policy job; candidate identity can never satisfy production policy; protections the owner must configure (O-17) |
| 11 | Strict release verification | `scripts/verify-release.sh`, `scripts/santa_release.py`, `tests/release/*` | order (authenticate before trusting); exact inventory; manifest grammar; certificate-claim parsing (DER walk) used only after cosign succeeded; provenance/build-info/SBOM/payload bindings; offline path; negative cases with real signatures |
| 12 | Historical trust migration | `docs/RELEASE-SIGNING.md` §6 | accuracy of the custody correction; no silent fallback to the v0.1.0 key |
| 13 | Preservation of v0.1.0 properties | full suite, `tests/review_*.rs`, client matrix | no regression in trust, retention, recovery, admission, containment |

## Commands

```sh
git clone https://github.com/godspeed-you/santa.git && cd santa
git checkout --detach d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293
test "$(git rev-parse --show-object-format)" = sha256
git diff 9355c29 HEAD -- src build.rs Cargo.toml Cargo.lock
cargo test --locked --features fault-injection                 # includes tests/maintenance_v011.rs
cargo test --locked --features fault-injection --lib serve::   # validators, retry, fallback walk (concurrent swap)
scripts/release-candidate.sh dist                              # two fresh-clone builds, byte-identical
tests/serve-containment-modes.sh dist/santa-0.1.1-x86_64-linux-musl
tests/recovery-trust-selftest.sh dist/santa-0.1.1-x86_64-linux-musl
tests/secret-scan-history.sh
tests/packages/lifecycle.sh <dir-with-packages> debian:13 all   # see the CI jobs for the inputs
# booted systemd (disposable host or VM only):
sudo tests/packages/systemd-host.sh <0.1.1.deb> <0.1.1~rc0 test .deb> <santa-0.1.0 binary>
# release verification of the signed candidate (download from the candidate run's artifacts):
scripts/verify-release.sh --identity-ref refs/heads/implementation-v011 --commit d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293 <dir> 0.1.1
```

Evidence, CI run identities and artifact digests: `docs/IMPLEMENTATION-V011.md`
and `docs/ACCEPTANCE.md` (v0.1.1 section).

## Out of scope for this review

Public release authorization, the production signing run (requires the
owner's tag and environment approval, O-17/O-18) and post-publication
verification (G20/K03).
