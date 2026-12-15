# Evidence of the independent rc.3 re-verification

Raw outputs captured by the reviewer (`docs/INDEPENDENT-REVIEW-V010-RC3.md`).
Runtime tests used the reported rc.3 binaries (x86_64 `c93e2172…`, aarch64
`8af6a6c2…`), which the reviewer rebuilt byte-identically (`rebuild.log`).

| File | Content |
|---|---|
| `rebuild.log` | independent rebuild of both architectures from a fresh clone of `387a5c8` |
| `gates.log` | fmt, clippy, 2 full suite runs, test count, rustdoc, deny, audit (with and without policy) on the clean clone |
| `review-tests.log` | `tests/review_v010.rs`, `tests/review_rc2.rs`, `tests/review_rc3.rs` with `--include-ignored` |
| `provenance.log` | `verify-provenance.sh`, `provenance-negative.sh`, independent `gpgv`, static ELF, offline execution |
| `migration-rc2-catalog.log` | rc.3 `manage` on a real rc.2 (schema 1) catalog: migration, pre-migration backup, signer re-verification, integrity |
| `native-clients.log` | independent APT/DNF/Zypper installation and negative trust tests against rc.3 |
| `saturation-trickle-steady-concurrent.json`, `serve-r04.log` | N-02 saturation reproduction and original R-04 reproduction on rc.3 |
| `mgmt-r03-r14.log` | R-03 and R-14 reproductions on rc.3 |
| `redaction-check.log` | comparison of the 29 path-redacted rc.3 gate logs with their raw originals |
| `fuzz.log` | targeted seeded fuzzing of `trust_material` and `rpm_parse` |
