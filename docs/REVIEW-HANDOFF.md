# Independent re-review handoff — Santa v0.1.0-rc.2

This package is for a reviewer **distinct from the implementing agent**
(SANTA-SPEC-01 S-142, gate G19). The first independent review
(`docs/INDEPENDENT-REVIEW-V010.md`, on `abfa226`, rc.1) found 21 findings,
7 of them release-blocking. rc.2 remediates them; the remediation record is
`docs/REMEDIATION-V010-RC2.md`. **G19 stays BLOCKED until this re-review
has verified the remediation.** The implementing agent's own test results
do not count as review.

## What to review

* **Exact source:** commit
  `39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f`
  (tree `ae7482620e8548cf0e424a66c0c7d79b3cf3f55ae5453e9f35e3110b99476256`,
  SHA-256 object format) on branch `implementation-v010` (not pushed).
  The rc.2 binaries are built from exactly this commit.
* **Delta:** `git diff abfa226 39e09b9` (`src/`: 14 files, +1,642 / −308 lines). Later
  commits change only `docs/`, `README.md`, `STATE.md`, `.gitleaksignore`,
  `tests/perf/` and the load generator `examples/loadgen.rs` (check: `git diff 39e09b9 HEAD -- src Cargo.toml
  Cargo.lock build.rs scripts` must be empty).
* **Re-verify every finding** R-01…R-21 against its disposition
  (`docs/REMEDIATION-V010-RC2.md` §5 and §7). The seven blockers R-01,
  R-02, R-03, R-04, R-11, R-12, R-14 have regression tests in the default
  suite; none is ignored.
* **Security-sensitive changed code, trust and retention semantics,
  residual risks and artifact identities:**
  `docs/REMEDIATION-V010-RC2.md` §14 and §12.
* Also challenge what the remediation could have broken: progressing
  transfers being cut by the new no-progress deadline or by eviction,
  legitimate uploads through `Expect: 100-continue`, receiving-host
  activation of older bundles, trust re-evaluation cost and races.

## How to reproduce

```sh
git checkout --detach 39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f
cargo test --locked --features fault-injection
cargo clippy --locked --all-targets --features fault-injection -- -D warnings
cargo deny check && cargo audit
scripts/release-candidate.sh /tmp/rc2      # two fresh-clone builds per arch, provenance, SBOM, test signature, verification
tests/provenance-negative.sh /tmp/rc2 . 39e09b90a4aa525d4a4dccc28e8d51406c33dbbda71a6710843eb6af455f9c2f
tests/review/availability.sh /tmp/rc2/santa-0.1.0-rc.2-x86_64-linux-musl 4
tests/clients/matrix.sh debian:12 debian:12 debian:13 ubuntu:22.04 ubuntu:24.04 almalinux:9 almalinux:10 fedora:43 opensuse/leap:16.0
tests/isolation.sh && tests/diskfull.sh && tests/clients/static-export.sh
```

The digests of a rebuild must equal the rc.2 digests in
`docs/ACCEPTANCE.md` §RC.

## Known limitations (not defects to rediscover)

* arm64/aarch64 evidence is from qemu user emulation (owner decision
  O-09); no native arm64 hardware was used.
* systemd sandboxing is validated offline only; role isolation is proven
  with real users and no-new-privs, not under a booted systemd.
* RHEL and SLES proper were not tested (AlmaLinux and openSUSE Leap are
  labeled derivatives/community distributions, O-06).
* The CI workflow has never executed on a CI host (O-07).
* Release material is signed with an ephemeral **test** key; no production
  signing identity exists yet (O-03).

## Expected output

Findings with severity, file/line, failure scenario and suggested fix; an
explicit per-finding verdict for R-01…R-21 (verified fixed / not fixed /
regressed); and a statement of what was reviewed. Record the reviewer
identity and date under G19 in `docs/ACCEPTANCE.md`.
