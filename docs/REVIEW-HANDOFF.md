# Targeted independent re-verification — Santa v0.1.1-rc.2

> **Concluded.** The re-verification was performed on 2026-12-16 (G19 PASS,
> `docs/INDEPENDENT-REVIEW-V011.md` §16), and `5a4f0f6` was released
> unchanged as v0.1.1. This handoff is kept as a historical record.

The rc.1 handoff is in git history (`docs/REVIEW-HANDOFF.md` at `3e5175b`). The independent review of rc.1 (`docs/INDEPENDENT-REVIEW-V011.md`, G19
**FAIL** for `d81b2d1`) asked for a candidate with NF-1 fixed and a
targeted re-verification of that delta (§15). This handoff asks a reviewer
**distinct from the implementing agent** to re-verify rc.2. Everything the
review established for rc.1 stays established where code and inputs are
unchanged (`git diff d81b2d1 <rc.2>` below).

## Exact delta

* Reviewed baseline: rc.1 `d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293`.
* Candidate rc.2: `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`
  (trailer `Release-Candidate: v0.1.1-rc.2`), branch `implementation-v011`.
* Production code: `git diff d81b2d1 5a4f0f6 -- src` — `src/serve.rs` only
  (walk identities and completion check, `ServeState.proc_fd`, startup
  probe); no dependency change (`Cargo.lock` unchanged).
* Packaging: `git diff d81b2d1 5a4f0f6 -- packaging` (`common.sh`,
  `santa-serve.service`, `santa.spec.in`, `control.in`).
* Workflow and tests: `git diff --stat d81b2d1 5a4f0f6 -- .github tests scripts`.
* Dispositions of NF-1 … NF-14: `STATE.md` ("Independent review of rc.1").

## Requested checks (review §15 item 2)

| # | Area | Where | Please challenge |
|---|---|---|---|
| 1 | NF-1/NF-2 package scripts | `packaging/native/common.sh` (`santa_check_*`, `santa_create_accounts`) | every identity of both units validated before any change (groups `santa-admin`, `santa-manage`, `santa-serve`; both users: uid/gid ≠ 0, system range, uniqueness, primary group, supplementary groups); leftover handling (group without account, stale membership); messages; RPM `set -e` path; anything the review's `pkg-group-conflict.sh`/`pkg-failure-cases.sh` reproduced must now be refused or handled |
| 2 | Conflict cases | `tests/packages/in-container.sh` cases 6–13 (conflicts scenario) | completeness against NF-1/NF-2 |
| 3 | NF-3 | `santa.spec.in` `%ghost %dir /etc/santa`; adoption fixture `/etc/santa` 0711 | existing directory metadata kept on install and upgrade; `rpm -V` ghost report acceptable |
| 4 | NF-4 containment mode under systemd | `packaging/systemd/santa-serve.service`; `systemd-host.sh` asserts `"containment":"openat2-resolve-beneath"` | the serve unit without `RestrictSUIDSGID=` (manage keeps it); hardening otherwise unchanged |
| 5 | NF-5/NF-12 walk | `src/serve.rs` `open_walk`, `parent_if`, `open_contained` | `..` only to the recorded parent; procfs completion check (atomic, kernel-computed location) vs the descriptor-chain fallback without procfs (documented as weaker); descriptor bound; the review's moved-directory probe and V1–V4 (`tests/serve-moved-dir-probe.sh`, `tests/serve-swap-variants.sh`) and the differential test (`serve::tests::walk_never_opens_what_openat2_refuses`) |
| 6 | NF-13 probe | `openat2_probe` | only ENOSYS/EPERM/EOPNOTSUPP select the fallback; other errors stop `santa serve` |
| 7 | Reproducible rebuild | `docs/evidence/v011/rc2/reproducibility.txt` | byte-identical installables across two clones, an independent hosted runner and the local host |
| 8 | NF-6/NF-7 (optional) | `release.yml` `policy`, `sign-release` | exact protection checks; CI-of-tag-commit check |

## Commands

```sh
git checkout --detach 5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a
git diff d81b2d1 HEAD -- src packaging
cargo test --locked --features fault-injection --lib serve::      # walk tests incl. moved directory + differential
tests/serve-containment-modes.sh <santa-0.1.1-x86_64-linux-musl>  # both modes + moved-dir + V1-V4
tests/packages/lifecycle.sh <pkg-dir> <image> conflicts           # cases 1-13
sudo tests/packages/systemd-host.sh …                             # disposable booted host/VM: asserts openat2 mode
scripts/verify-release.sh --identity-ref refs/heads/implementation-v011 --commit 5a4f0f67ad7c… --repo . <signed rc.2 set> 0.1.1
```

Evidence and run identities: `docs/ACCEPTANCE.md` (v0.1.1-rc.2) and
`docs/evidence/v011/rc2/`.

## Out of scope

Unchanged areas verified for rc.1; release authorization and production
signing (O-17, O-18); publication (G20/K03).
