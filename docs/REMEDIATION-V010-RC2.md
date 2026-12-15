# Santa v0.1.0-rc.2 — remediation of the independent review

This document records the remediation of `docs/INDEPENDENT-REVIEW-V010.md`
(kept unchanged as historical evidence). It is written by the implementing
agent; it is **not** an independent approval. G19 stays BLOCKED until an
independent reviewer re-verifies (§14).

## 1. Starting point and reviewed source identity

| Item | Value |
|---|---|
| Branch | `implementation-v010` |
| HEAD at start | `abfa226` (`abfa2264f2b7bd2f…`), as stated in the task |
| Working tree at start | reviewer additions untracked (`docs/INDEPENDENT-REVIEW-V010.md`, `docs/evidence/review/`, `tests/review/`, `tests/review_v010.rs`, `tests/fixtures/review/`) and reviewer edits to `STATE.md`, `docs/ACCEPTANCE.md` |
| Preservation | committed unchanged as `dedc039` before any production change |
| rc.1 binaries | built from `7798997`; x86_64 `da63ece5…865a65`, aarch64 `64c71cf4…0a0c0f` |
| Reviewed code = rc.1 code | confirmed: `git diff 71f6611 7798997 abfa226 -- src Cargo.toml Cargo.lock rust-toolchain.toml scripts/build-release.sh` is empty |

## 2. Finding reconciliation

The review reports MEDIUM 6, LOW 10, INFORMATIONAL 5 (21 findings), 7
release-blocking. The §6 table lists exactly R-01…R-21 with those
severities: MEDIUM = R-01, R-02, R-03, R-04, R-11, R-12; LOW = R-05, R-06,
R-07, R-08, R-09, R-10, R-13, R-14, R-15, R-16, R-18 (11 entries) and
INFORMATIONAL = R-17, R-19, R-20, R-21 (4 entries). **Discrepancy:** the
headline counts (LOW 10 / INFO 5) do not match the table (LOW 11 / INFO 4);
the totals (21) agree. The table is used as authoritative; every finding
below is dispositioned individually regardless of class.

### Baseline reproduction (before any change; `docs/evidence/remediation/`)

| Finding | Reproduction | Result on `abfa226` / rc.1 binary |
|---|---|---|
| R-01 | `review_v010::activation_retains_superseded_generation_after_switch` | FAIL "superseded generation deleted at supersession" (`baseline-review-tests.log`) |
| R-02 | `review_v010::withdrawn_package_signing_key_blocks_membership` | FAIL "artifact signed by a withdrawn package-signing key was admitted" |
| R-03 | `tests/review/availability.sh` (reviewer `mgmt_slowbody.py`, 4 reader slow-body clients) | local `santa status` TIMEOUT after 60 s (`baseline-availability-rc1.log`) |
| R-04 | same harness (reviewer `slow_clients.py`, 4 stalled readers) | fresh `/healthz` TIMEOUT after 20 s |
| R-10 | same harness (idle keep-alive) | closed after 10 s; configured 30 s has no effect |
| R-11 | rc.1 `key generate --profile rsa4096`; RSA key loaded by `manage` | RSA signing key generated and loaded (`baseline-r11-r12.log`); `rsa` reachable via `pgp` |
| R-12 | `scripts/build-release.sh` | mounts the working tree; `--version` prints no source identity |
| R-14 | 40 isolated runs of `e2e::oversized_upload_gets_structured_error` | 29 pass, 11 fail with exit 5 "error writing a body to connection" (`baseline-r14.log`) |
| R-05, R-06, R-07, R-08, R-09 | ignored review tests | all FAIL as described |
| Full suite | `cargo test --locked --features fault-injection` | green in this run (R-14 is intermittent) |

## 3–14

Filled in as remediation proceeds (see the sections below).
