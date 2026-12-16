# Santa v0.1.0 — final independent RP-02 verification

| Field | Value |
|---|---|
| Release commit | `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37` (SHA-256 object format) |
| Tree | `6a878b53948c6e8a845cf91ea0135264cd1634fc550bc45dbc4cc2e9631d5496` |
| `git archive` / `Cargo.lock` sha256 | `eebb02c0…fbc34` / `8b131be0…d8a71`, recomputed by me; they match `provenance.json` |
| rc.4 commit | `28c33d8698847fe4…6f4a43d`. Production code is identical to the release; the release adds the version bump, test harness changes and documentation |
| Previously approved | rc.3 `387a5c8` (G19 PASS, `docs/INDEPENDENT-REVIEW-V010-RC3.md`, preserved unchanged in `d6f2b9f`) |
| HEAD at review | `591cd3c5…1cce92`. Since the release commit only `docs/` and `.gitleaksignore` changed |
| x86_64 artifact | `santa-0.1.0-x86_64-linux-musl`, sha256 `45091f5257cda3c85b76fb6af800fe8954bf79c9d97eefc2f07157faca0cb881`, 7,991,056 B |
| aarch64 artifact | `santa-0.1.0-aarch64-linux-musl`, sha256 `0ae544dd3cdd258b1ea898e6577fcc6d84b7afa40e29eebe16bfc4214ad7756b`, 6,933,632 B |
| Hosted CI | run `49651797600`: push to `implementation-v010`, head `b3722e97…`, conclusion **success**, 5/5 jobs |
| Signature | **none**: the artifacts are unsigned (signing mode `external`, owner-held key) |
| Reviewer / date | Independent review agent (Claude Code), the same reviewer as for rc.1–rc.3, distinct from the implementing agent; 2026-12-16 |
| **G19** | **PASS for release commit `b3722e9`** (§8) |

## Summary

**RP-02 is resolved, and G19 extends to the release commit.**

- I reproduced the rc.3 failure (35 spurious 404s in 20,000 requests under concurrent renames), and the release binary removes it (0 errors).
- Every retry repeats the identical contained lookup. Retries are bounded at 32, and only `EAGAIN` is retried.
- Exhausting the retries fails closed with a non-cacheable 404; there is no fallback.
- Under heavy contention (4 renamers plus an in-tree directory continuously swapped with a symlink to outside the root, 8 concurrent clients), **no response ever contained data from outside the published tree**, in either the `openat2` or the fallback containment mode.
- No other security-relevant production code changed since rc.3.
- Both architectures rebuild **byte-identically** from a fresh clone of the release commit, and they are identical to the hosted-CI artifacts.

Not approved by this review:
- **G20** stays BLOCKED. The artifacts are unsigned, so no production authenticity is established (O-03), and publication is not authorized (O-08).

## 1. Reviewed identities

All identities above were checked against the repository, the artifacts and the CI service:

- **Repository:** `git rev-parse` of commit and tree.
- **Artifacts:** `sha256sum -c dist/SHA256SUMS` passes. `santa --version` reports `santa 0.1.0 (source commit b3722e97…, tree 6a878b53…)`, and the aarch64 binary embeds the same commit.
- **CI:** `gh run view` and the GitHub API, plus the downloaded job logs and the `release-candidate` artifact (`review-final/ci-verification.log`).

The production diff from rc.3 is `src/serve.rs` (+76/−11) plus the version string in `Cargo.toml` and `Cargo.lock`. `git diff 387a5c8 b3722e9 -- src build.rs Cargo.toml Cargo.lock` contains nothing else, and no dependency changed.

## 2. RP-02 root cause

**Root cause.** Published paths resolve through the relative channel symlink `<fmt>/<repo>/<channel> -> ../../.generations/…`. With `RESOLVE_BENEATH`, `openat2(2)` returns **EAGAIN** when "the kernel could not ensure that a '..' component didn't escape (due to a race condition or potential attack). The caller may choose to retry" (openat2(2), checked against the local man page). The race check concerns renames and mounts *anywhere* on the system during the lookup. rc.3 mapped every open error to 404, so unrelated system activity produced spurious 404s for existing files. This was an availability defect; containment was never at risk, because the kernel refuses rather than resolving.

**Fix** (`src/serve.rs` `open_beneath`):
- Up to `OPENAT2_ATTEMPTS = 32` calls of the **identical** `openat2(root_fd, rel, O_RDONLY|O_CLOEXEC|O_NOCTTY|O_NONBLOCK, 0, RESOLVE_BENEATH|RESOLVE_NO_MAGICLINKS)`, with `thread::yield_now()` between attempts.
- Only `Errno::AGAIN` is retried; any other error is returned unchanged.
- The last `EAGAIN` is returned as an error.

| Requirement | Assessment |
|---|---|
| Containment flags preserved | Yes. Same root fd, path, open flags and resolve flags on every attempt; nothing is rebuilt or relaxed |
| Bounded | Yes. At most 32 syscalls per request, with no sleep and no unbounded loop |
| No insecure fallback | Yes. `EAGAIN` never switches to the canonical-path mode; that mode is selected only once at startup, by `openat2` availability |
| Other errors | Not retried and not reclassified (ENOENT, ELOOP, EXDEV, EACCES and the rest pass through as before) |
| Exhaustion | Fails closed: 404, as for any other open error |
| Misleading 404 | On exhaustion the 404 is transient. 404 responses carry `cache-control: no-store` and no validators (checked on the release binary), so compliant clients and proxies cannot persist it. A 503 would be more precise; this is not a security issue |
| Descriptors and CPU | A failed `openat2` creates no descriptor (fd count back to the base 11 after the stress runs). The worst case is 32 cheap syscalls per request, and only while renames or mounts occur on the host |
| `EWOULDBLOCK` (== `EAGAIN`) from an incompatible file lease with `O_NONBLOCK` | Also retried 32 times, then 404. Only the file owner (the management identity) can hold a lease. Harmless |
| Kernel cooperation | The `RESOLVE_BENEATH` guarantee itself is unchanged and kernel-enforced |

## 3. Reproduction and regression results

| Test (`review-final/`) | rc.3 binary `c93e2172…` (my byte-identical rc.3 rebuild) | release binary `45091f52…` |
|---|---|---|
| `tests/serve-rename-race.sh`, renamer off, 20,000 requests | 20,000 × 200 | 20,000 × 200 |
| same, renamer on (`rp02-reproduction.log`) | **19,965 × 200, 35 × 404** (failure reproduced) | **20,000 × 200** |
| Independent stress: 4 concurrent renamers plus an in-tree swapper, 8 clients × 12,500 requests via the channel symlink (`rp02-stress-containment-openat2.log`) | — | **100,000 × 200** (retries never exhausted) |
| Same in forced canonical-path fallback mode (seccomp: `openat2` → ENOSYS) | — | 100,000 × 200 |
| Unit test `serve::tests::beneath_lookup_survives_concurrent_renames` (50,000 lookups, asserts 0 failures), 5 repeated runs at the release commit | — | 5/5 pass |
| Hosted CI on the release commit | — | included in `cargo test` (§6) |

## 4. Filesystem containment

**Concurrent-mutation containment test.** This is independent of the implementer's harness (`tests/review/race_env.sh`, `race_stress.py`). The in-tree path `generic/swapdir` was continuously swapped, by `rename(2)`, between a real directory containing `a.txt = "inside"` and a symlink to a directory **outside** the published root containing `a.txt = "SECRET"`. Four further renamers ran elsewhere, and 8 clients requested `/generic/swapdir/a.txt` 40,000 times:

| Mode | Responses | Outside content served |
|---|---|---|
| `openat2` (`RESOLVE_BENEATH`) | 8,235 × 200 "inside", 31,765 × 404 | **0** |
| canonical-path fallback | 8,658 × 200 "inside", 31,342 × 404 | **0** |

**Static probes** (traversal, encoded traversal, dot paths, absolute and relative symlink escape, a link into `.staging`, a link to the private root, double slash, write methods) gave results **identical** to the rc.3 review in both modes, with no leak (`containment-probes.log`).

**Assessment.** RP-02 does not affect containment. The fallback mode's canonicalize-then-open window remains a pre-existing, documented property: it depends on an attacker who can write the published tree, which only the management identity can do. The swap test did not escape in either mode.

## 5. Final release delta (rc.3 → release)

| Area | Change | Assessment |
|---|---|---|
| Production code | `src/serve.rs` RP-02 retry and its unit test; version 0.1.0 | Reviewed above; no other change |
| Dependencies | `Cargo.lock` / `fuzz/Cargo.lock`: own version only | No dependency change; `cargo deny` and `cargo audit` pass |
| CI (`.github/workflows/ci.yml`) | `actions/checkout` replaced by `git clone` + `git checkout $GITHUB_SHA` with an object-format assertion and a "tested commit … tree …" log line, because the action cannot clone SHA-256 repositories. Added: `trust_material` fuzz smoke, an explicit `review_rc3 --include-ignored` step, offline smoke, recovery-trust, availability, saturation, overload, and an emulated arm64 job (binfmt image pinned by digest) | Coverage only grows. No step or assertion was removed; permissions unchanged |
| Release scripts | `SANTA_RELEASE_SIGNING=test\|external`; `verify-provenance.sh` / `provenance-negative.sh` accept `-` (unsigned) and skip only the signature check; new `sign-release.sh` (owner-side, refuses overwrite, checks the provenance mode and that the key is Ed25519) | Correct. In unsigned mode every non-signature check still runs (5/5 negatives rejected on the release `dist/`) |
| Test harnesses | `matrix.sh`: a failing client image is an error (no silent "rpm" fallback); 404 report. `server-ctl.sh`: tampered metadata is made *newer* than the original, so a 304 can no longer turn a negative test into a false pass. `images.lock`: arm64 manifest digests | Strengthens the negative tests |
| `tests/review_v010.rs` (my rc.1 test) | `expired_data_signature_is_rejected` evaluated at signature creation + 1 h and + 3 days instead of the wall clock, plus an added assertion of `expired_signature` | Fixes a time-dependence defect in **my** test (the fixture's one-day signature expired on 2026-12-15). The meaning is unchanged and the test is stricter |
| `tests/review_rc3.rs`, rc.1–rc.3 review documents and evidence | none since preservation (`d6f2b9f`) | Preserved |
| Fixtures | `tests/fixtures/rc3/` used by `tests/recovery-trust.sh` | Public material only |

**N3-01 coverage.**
- The mandatory recovery behaviour, that a revoked key stays withdrawn when current trust material is installed after a restore, is enforced by the **active** test `review_rc3::restore_with_current_trust_material_keeps_subkey_revoked`, which runs in the normal suite (locally and in CI).
- The **ignored** test `restore_with_stale_trust_material_reauthorizes_revoked_subkey` demonstrates only the inherent limitation. CI runs it explicitly, and it conceals no unresolved requirement.
- `OPERATIONS.md` §9a and §10a now state the limitation and require reconciling current certificates before publication resumes, which closes N3-01 (documentation).

**Observation (non-blocking): `tests/recovery-trust.sh` does not assert.** Its "UNEXPECTED" branches only print and the script exits 0, so the CI step "Recovery with current trust material (N3-01 procedure)" cannot fail on a regression. The mandatory behaviour is covered by the asserting Rust test above, so this is not a gap in mandatory coverage. Recommendation for v0.1.1: make the script exit non-zero on any "UNEXPECTED" outcome.

**RP-01 and RP-03** are owner decisions O-13 and O-15: documented, with fixes planned for v0.1.1.
- RP-01 is a CLI digest-prefix usability defect. The recovery procedure already uses the bare 64-hex workaround.
- RP-03 is a `Last-Modified` freshness and caching anomaly at more than one publication per second. It affects how quickly a new generation is noticed, not trust: a 304 makes the client keep its already verified copy.

Neither changes the approved scope or a security property.

## 6. Artifact and CI verification

| Check | Result |
|---|---|
| Independent rebuild | `scripts/build-release.sh` from a fresh `git clone --no-local` checked out at `b3722e9`, with fresh target volumes. **x86_64 and aarch64 byte-identical** to `dist/`; `build-info-*.json` identical (`review-final/rebuild.log`) |
| Hosted CI artifact | The downloaded `release-candidate` artifact of run 49651797600 is **byte-identical** to `dist/` for both binaries. The CI copy carries a CI test signature; the release `dist/` is unsigned |
| CI provenance of the tested source | All 5 jobs logged `tested commit b3722e97… tree 6a878b53…`. Summed `test result` lines: 128 passed, 0 failed, 1 ignored (the normal run plus the explicit N3-01 demonstration step) |
| Local gates at the release commit (`review-final/gates.log`) | fmt PASS; clippy `-D warnings` PASS; **2 full runs: 126 tests, 125 passed, 1 ignored** (the N3-01 demonstration), 0 failed; rustdoc PASS; `cargo deny` ok; `cargo audit` exit 0 (the three justified exceptions, unchanged) |
| Provenance | `verify-provenance.sh <dist> . b3722e9 -`: digests, commit and tree binding, embedded identity → VERIFY OK; `provenance-negative.sh … -`: 5/5 rejected. `provenance.json` `signing.mode = external` |
| Static ELF and runtime dependencies | x86_64 static-pie, aarch64 static; 0 `PT_INTERP`, 0 `DT_NEEDED`; runs with `--version` and `key generate` in a digest-pinned container with `--network none` |
| Secret and history scan | All reachable blobs and commit messages: no host paths, no user name, no key armor, no token patterns, no unrelated project names (`history-scan.log`) |
| Authenticity | **Not established.** `SHA256SUMS` is unsigned; anyone could recompute it. Production authenticity requires the owner's signature with the published release key (O-03). G20 is not marked PASS |

## 7. Remaining limitations

- RP-02 exhaustion still answers 404 (transient and non-cacheable), not 503.
- The fallback containment mode retains its documented window, which requires write access to the published tree.
- `tests/recovery-trust.sh` does not assert (§5).
- The arm64/aarch64 evidence is emulated (owner exception O-09).
- The booted-systemd sandbox is not verified.
- I could not exercise N-03 at runtime on this host (see rc.3 review).
- The artifacts are unsigned.
- Owner decisions O-06, O-09, O-11, O-13 and O-15 are recorded by the owner in `STATE.md`. This review does not grant or re-grant them.

## 8. G19 decision

**G19: PASS for the exact v0.1.0 release commit `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`.**

- RP-02 is independently verified as resolved, without any weakening of containment.
- The only production change since the approved rc.3 is the RP-02 fix.
- All quality gates pass locally and in hosted CI on the exact commit.
- The artifacts are reproducible and traceable to that commit.
- No new material release blocker exists.

## 9. Final release recommendation

The v0.1.0 implementation at `b3722e9` is **approved from the independent security and quality perspective (G19)**. The release must not be published until the owner completes G20:

1. Sign `SHA256SUMS` with the owner-held Ed25519 release key (`scripts/sign-release.sh`) and publish the key fingerprint through an independently trusted channel (O-03).
2. Verify the signed release with `verify-provenance.sh <dist> . b3722e9… <release-key.asc>`.
3. Authorize merge, tag and publication (O-08).

Recommended for v0.1.1, not blocking: an asserting `tests/recovery-trust.sh`, a 503 on RP-02 retry exhaustion, and the documented RP-01 and RP-03 fixes.
