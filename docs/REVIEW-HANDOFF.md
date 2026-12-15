# Independent re-verification handoff — Santa v0.1.0-rc.3

For a reviewer **distinct from the implementing agent** (S-142, G19). The
rc.2 re-review (`docs/INDEPENDENT-REVIEW-V010-RC2.md`) found N-01 (MEDIUM,
release-blocking), N-02 (MEDIUM, owner decision), N-03 to N-05. The rc.3
remediation record is `docs/REMEDIATION-V010-RC3.md`. **G19 stays BLOCKED
until this re-verification is done.** The implementing agent's results are
not independent verification. The rc.2 handoff is in git history
(`docs/REVIEW-HANDOFF.md` at `27ddabe`).

## Exact source and artifacts

* RC source commit `387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808`
  (SHA-256 object format), branch `implementation-v010`, not pushed. Tree,
  archive and lock digests and the artifact hashes:
  `docs/REMEDIATION-V010-RC3.md` §11 and `docs/evidence/rc3/artifacts/`.
* Commits after the RC commit change only `docs/`, `STATE.md` and
  `.gitleaksignore`
  (check: `git diff 387a5c8 HEAD -- src Cargo.toml Cargo.lock build.rs
  scripts tests fuzz examples` must be empty).
* Delta to review: `git diff 39e09b9 387a5c8` (rc.2 source → rc.3 source).

## Focus

1. **N-01, signer trust lifecycle** — `src/openpgp.rs` (`SignerIdentity`,
   `verify_typed`, `check_current_key`, `check_subkey_usable`,
   `merge_cert`, `add_certs`, `revocations`, `apply_revocation`),
   `src/backend/rpm.rs` (`header_signers`, `verify_header_signers`,
   `signer_keys`), `src/manager/trust.rs` (revocation persistence,
   legacy re-verification), `src/manager/repos.rs` (`rpm_authorized` and
   its callers), `src/manager/artifacts.rs` (re-import refresh, trust
   view), `src/catalog.rs` (schema v2). Challenge in particular:
   * can any path admit or publish an RPM whose signing (sub)key is
     revoked, expired, unbound, not signing-capable, or not part of the
     current certificate?
   * can certificate merging be abused (e.g. a crafted copy adding a
     binding that makes a revoked or foreign key usable)? `trusted_keys_dir`
     is administrator-controlled and merged bindings are re-verified;
   * can stored revocation records be bypassed, or poisoned to revoke an
     unrelated key (they are verified against the loaded certificate
     before being applied)?
   * is the legacy re-verification fail-closed?
2. **N-02, bounded admission** — `src/conn.rs` (`try_admit`, `Waiter`,
   `addr_key`, eviction), accept loops in `src/serve.rs` and `src/api.rs`,
   new limits in `src/limits.rs`. Challenge: unbounded tasks or
   descriptors, per-address accounting races, IPv6 aggregation, starvation
   of waiters, regressions of R-03/R-04/R-10, legitimate slow or ranged
   downloads cut.
3. **N-03** — `check_fd_resolution` and the startup refusal.
4. **N-04** — `tests/images.lock`, `tests/lib/images.sh`, the pinned
   scripts, `tests/run-gates.sh`, and whether the rc.3 evidence is raw.
5. **N-05** — re-import refresh semantics.
6. **Preserved properties** — the rc.2 review verified R-01, R-03, R-04,
   R-11, R-12, R-14 and the LOW/INFO fixes; confirm none regressed, in
   particular retention (S-062), scope-before-body, Ed25519-only signing,
   provenance and reproducibility.

New regression tests: `docs/REMEDIATION-V010-RC3.md` §8.

## Reproduce

```sh
git checkout --detach 387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808
cargo test --locked --features fault-injection           # includes tests/review_rc2.rs, nothing ignored
scripts/release-candidate.sh /tmp/rc3                    # two fresh-clone builds per arch; compare digests with §11
tests/run-gates.sh /tmp/rc3 /tmp/rc3-gates <rc.2-binary>  # every local gate, raw logs
tests/saturation.sh /tmp/rc3/santa-0.1.0-rc.3-x86_64-linux-musl
tests/clients/overload.sh /tmp/rc3/santa-0.1.0-rc.3-x86_64-linux-musl 5
docker run --rm -v "$PWD/tests/fixtures:/f" ubuntu:24.04 sh /f/rc3/build-fixtures.sh   # regenerates fixtures with NEW keys
```

## Known limitations (not defects to rediscover)

* Progressing slow clients can still hold every serving slot (bounded
  503 after `admission_wait_secs`); owner decision O-11.
* arm64 evidence is emulated (O-09); RHEL/SLES proper not tested (O-06);
  hosted CI never executed (O-07); booted-systemd sandbox not verified;
  release material is signed with an ephemeral test key only (O-03).
* Revocation cannot recall packages already distributed; superseded
  generations stay reachable for the retention window (S-062).

## Expected output

Per finding (N-01…N-05, and the preserved R-findings): verified fixed /
not fixed / regressed, with evidence; any new findings with severity,
location, failure scenario and fix; reviewer identity and date recorded
under G19 in `docs/ACCEPTANCE.md`.
