# Independent review evidence — Santa v0.1.1-rc.1

Collected by the independent reviewer on 2026-12-16 for
`docs/INDEPENDENT-REVIEW-V011.md`. Candidate commit
`d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293`.
All files are original outputs of the reviewer's own runs, except the
`hosted-*` files, which are excerpts of hosted CI job logs (runs 49784098892
and 49784098851) fetched through the GitHub API. Paths of the reviewer's
working directory are replaced by `<review-workdir>`, and the home directory
by `~`. Only synthetic files were used; no real secret was read or served.

Environment: Ubuntu 26.04.1, Linux 7.0.0-44, x86_64, 8 vCPU, Docker
29.10.2, Rust 1.94.0 (nightly-2026-12-01 for fuzzing), Python 3.14.4,
cosign v3.1.6 (pinned digest, own Sigstore signature verified), gitleaks
8.28.0. No KVM. Booted-systemd checks ran in disposable privileged containers
with systemd as PID 1 (Ubuntu 24.04 / systemd 255, AlmaLinux 9 / systemd 252).

| File | Content |
|---|---|
| `hosted-runs.tsv`, `ci-*-jobs.tsv`, `hosted-native-clients-steps.tsv` | run and job identities (workflow path, event, branch, head commit, conclusion) |
| `hosted-excerpt-*.log` | hosted evidence read, not reproduced: native arm64, AlmaLinux 9.9 KVM VM, Ubuntu arm64 runner VM, MB-1 CI step |
| `artifacts-downloaded-sha256.txt`, `v010-release-assets-sha256.txt` | digests of the downloaded candidate set and v0.1.0 release |
| `gates-summary.txt`, `gate-*.log`, `gate-suite-*-results.log`, `gate-clippy-summary.txt` | fmt, clippy, 5 × suite, `review_rc3 --include-ignored`, rustdoc, deny, audit, `serve::` without fault features |
| `fuzz-summary.txt`, `fuzz-*-final.log` | targeted fuzzing, 300 s per target |
| `verify-candidate-online.log`, `verify-candidate-as-production.log` | candidate verifies as NON-PRODUCTION; production policy rejects it |
| `k02-verify-negative-local.log` | `tests/release/verify-negative.sh` with the reviewer's tools (22/23; the user-namespace offline case cannot run on this host) |
| `k02-offline-network-none.log` | offline verification in a container with only a loopback interface, independently obtained trusted root |
| `k02-reviewer-foreign-repo.log` | reviewer negative test: a real GitHub Actions bundle (`release.yml@refs/tags/…`) of another repository is rejected |
| `m04-containment-v010-binary.log`, `m04-containment-v011-candidate.log` | F-1: `tests/serve-containment-modes.sh` against the published v0.1.0 binary and the candidate |
| `f1-reviewer-swap-variants-*.log` | four further swap patterns; v0.1.0 control and candidate |
| `f1-reviewer-moved-dir-probe.log` | NF-5: moved-out held directory, both modes |
| `f1-reviewer-differential-walk-vs-openat2.log` | differential test walk vs kernel `openat2` (180,000 lookups) |
| `f1-v010-under-systemd-unit-hardening.log`, `f1-v011-under-systemd-unit-hardening.log` | F-1 under booted systemd with the unit hardening (`RestrictSUIDSGID=yes`) |
| `m04-release-binary-fault-inert.log` | the release binary ignores the test-only fault hook |
| `p03-reviewer-*.log` | containment mode under systemd (bisection, AlmaLinux 9), needrestart with and without the documented override, effective identity with a gid-0 group |
| `p-pkg-group-conflict.log` | NF-1 reproduction (DEB and RPM) |
| `p-pkg-failure-cases.log` | failed installs (exit status, partial state, recovery) |
| `p-rpm-etc-santa-metadata.log` | NF-3 reproduction |
| `p02-lifecycle-*.log` | lifecycle, adoption, conflicts on Debian 13, AlmaLinux 9, openSUSE Leap 16.0, Ubuntu 24.04 |
| `p04-rebuild-vs-hosted.txt`, `p04-rebuild-raw-tail.log`, `p04-offline-empty-rootfs.log` | independent reproducible rebuild, comparison, provenance field diff, offline run |
| `m02-client-matrix-debian13-server.log` | native APT/DNF/Zypper clients against the candidate binary |
| `m03-recovery-trust-selftest.log` | MB-1 self-test and injected failure |
| `m05-*.log` | MB-3 exact-commit scan and synthetic regression |
| `f3-static-linkage-demo.log` | F-3: static-linkage step against static, dynamic and mixed fixtures |
| `availability-review-fixedfixture-py314.log` | availability harness under Python 3.14 with a keyUsage-correct test CA |
| `reviewer-tests/` | the reviewer's probe scripts, the static renamer source and the differential test module (scratch copy only; not product code) |

Redaction: in `p02-lifecycle-*.log`, SHA-256 digests on lines that mention
keys (digests over the state, key and trust-material files, used only for
equality) are shortened to 12 hex characters and marked "(shortened)", so
that secret scanners do not report them. They are digests of files, not key
material.
