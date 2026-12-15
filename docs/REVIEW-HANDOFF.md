# Targeted independent re-verification — Santa v0.1.0-rc.4

The final independent review (`docs/INDEPENDENT-REVIEW-V010-RC3.md`)
passed G19 for rc.3 (`387a5c8`). During release preparation the first
hosted CI run found a **production defect, RP-02**, which required a code
change. This handoff asks a reviewer **distinct from the implementing
agent** to verify that change in a targeted way, before v0.1.0 is built.
The rc.3 handoff is in git history (`docs/REVIEW-HANDOFF.md` at `943ee59`).

## Exact delta to review

* Reviewed baseline: `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808` (rc.3).
* Candidate: `28c33d8698847fe4dcb025ac6e96d9a94360b0ded945eb96f6856d54f4f6a43d` (rc.4).
* Production delta: `git diff 387a5c8 28c33d8 -- src build.rs Cargo.toml Cargo.lock`
  — **only** `src/serve.rs` (`open_beneath`, `OPENAT2_ATTEMPTS`, and the new
  unit test) plus the version number. Everything else in `387a5c8..28c33d8`
  is documentation, tests, CI and release tooling (`git diff --stat
  387a5c8 28c33d8`).

**Release commit:** `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`
(version `0.1.0`). `git diff 28c33d8 b3722e9 -- src build.rs` is empty: the
release commit's production code is exactly rc.4; the delta is the version
number, documentation, evidence and the test changes listed below. A
verdict on rc.4 therefore applies to the release commit.

## RP-02

* **Defect:** `openat2(RESOLVE_BENEATH)` returns `EAGAIN` when the kernel
  cannot rule out that a `..` component escaped because a rename or mount
  happened anywhere on the system during the lookup. Every channel path
  resolves the relative symlink `../../.generations/…`, so on busy hosts a
  small fraction of legitimate requests failed with 404 (rc.3: 47–55 of
  20,000 requests under concurrent renames,
  `docs/evidence/release/rp-02-rename-race.log`). Seen first as a 404 for a
  published pool file in hosted CI run 49613117724 (Debian 13 client).
* **Fix:** `open_beneath` repeats the complete, unchanged lookup
  (`RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS`) up to 32 times when — and only
  when — the error is `EAGAIN`; every other error is returned as before.
  The R-17 dot-component check on the resolved path is unchanged.
* **Please challenge:** that containment is not weakened (no fallback, no
  change of flags, no path rewriting); that the retry is bounded and cannot
  be turned into a CPU amplification by a remote client (lookups run per
  request; a remote client cannot cause renames on the host); behaviour when
  every attempt returns `EAGAIN` (404, fail closed); and that no other
  serving behaviour changed.
* **Tests:** `serve::tests::beneath_lookup_survives_concurrent_renames`
  (50,000 lookups under concurrent renames: 2,551–3,273 failures without the
  retry, 0 with it); `tests/serve-rename-race.sh <binary>`; the full suite.

## Also changed since rc.3 (no production code)

* N3-01 documentation (`docs/OPERATIONS.md` §9a, §10, §10a, §12) and
  `tests/recovery-trust.sh`.
* Release tooling: `SANTA_RELEASE_SIGNING=external` in
  `scripts/release-candidate.sh`, unsigned mode (`-`) in
  `scripts/verify-provenance.sh` and `tests/provenance-negative.sh`,
  `scripts/sign-release.sh` (owner signing). These do not affect binaries;
  please confirm that the test-signing path is unchanged and that the
  external mode cannot produce a release that claims a signature it lacks.
* Test harness: platform-specific arm64 image pins, explicit client-kind
  detection, 404 diagnostics in `tests/clients/matrix.sh`; tampered
  metadata now gets an mtime newer than the original
  (`tests/clients/server-ctl.sh`) — the earlier harness could get a 304 and
  report a false "tampered InRelease was accepted" (see RP-03 in
  `STATE.md`, documented, owner decision O-15: fix in v0.1.1).
* **Your rc.1 test `review_v010::expired_data_signature_is_rejected`**
  was changed (test only, `b3722e9`): it evaluated "valid today" against
  the wall clock, and the fixture signature from 2026-12-14 has a one-day
  expiration, so it started failing on 2026-12-15. It now evaluates both
  assertions relative to the signature's creation time and also asserts
  the rejection code. Please confirm that the intent is preserved.
* CI workflow: plain `git clone` (SHA-256 repository), additional jobs.

## Artifacts and evidence

rc.4 artifact digests, provenance and gate evidence:
`docs/RELEASE-READINESS-V010.md` and `docs/evidence/rc4/`. Hosted CI runs:
`docs/RELEASE-READINESS-V010.md` §6.

## Reproduce

```sh
git checkout --detach 28c33d8698847fe4dcb025ac6e96d9a94360b0ded945eb96f6856d54f4f6a43d
cargo test --locked --features fault-injection
cargo test --locked --lib serve::tests::beneath_lookup_survives_concurrent_renames
scripts/release-candidate.sh /tmp/rc4          # compare digests with the readiness document
tests/serve-rename-race.sh /tmp/rc4/santa-0.1.0-rc.4-x86_64-linux-musl on 20000
```

## Expected output

A verdict on RP-02 (verified fixed / not fixed / regressed), confirmation
that no other production behaviour changed, any new findings, and the
reviewer identity and date recorded under G19 in `docs/ACCEPTANCE.md`.
