# Evidence of the independent rc.2 re-review

Raw outputs captured by the reviewer (`docs/INDEPENDENT-REVIEW-V010-RC2.md`).
All runtime tests used the reported rc.2 binary
`santa-0.1.0-rc.2-x86_64-linux-musl` (sha256 `52e03795…c43e1`), which the
reviewer independently rebuilt byte-identically (`rebuild.log`).

| File | Content |
|---|---|
| `rebuild.log` | independent rebuild of both architectures from a fresh clone of `39e09b9` |
| `gates.log` | fmt, clippy, 3 full test runs, rustdoc, deny, audit on the clean clone |
| `review-tests.log` | `tests/review_v010.rs` and `tests/review_rc2.rs` with `--include-ignored` |
| `mgmt-r03-r14.log`, `mgmt-bodies.jsonl` | R-03 and R-14 reproductions |
| `serve-r04.log`, `trickle-*.json` | R-04 reproduction and progressing-reader variants (N-02); `trickle-default/4096/16384` were run with buffers too large/small to register progress and show the mitigation working; `trickle-steady*` show the residual |
| `serve-probe-*.jsonl` | containment probes, `openat2` and forced fallback (R-17) |
| `native-clients.log` | independent APT/DNF/Zypper installation and negative trust tests |
| `native-clients-run1-INVALID.log` | first run, invalidated by a reviewer harness defect (see header) |
| `client-503.log` | real-client behaviour on 503 per-address refusals |
| `fuzz.log` | targeted seeded fuzzing of `rpm_extract` and `rpm_parse` |
| `independent-gpgv.log` | GnuPG `gpgv` verification of rc.2 `InRelease`, `Release.gpg`, `repomd.xml.asc` |
