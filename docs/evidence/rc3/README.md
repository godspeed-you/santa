# rc.3 gate evidence

Produced by `tests/run-gates.sh dist docs/evidence/rc3 <rc.2 binary> <patterns>`
on 2026-12-15 against the rc.3 release candidate built from
`387a5c8c8584d051e612a8e88b1d2d41fb440b869c14f63bd063e0ad7db45808`
(x86_64 `c93e2172…`, aarch64 `8af6a6c2…`). Static gates and the five
suite runs ran in a fresh clone checked out at that commit; runtime gates
used the release binaries. `gates-status.txt` lists every gate and its exit
code.

**Redaction.** The runner writes raw, unfiltered logs. Before committing,
every log that contained local host paths was copied with exactly these
substitutions and nothing else: the local checkout path → `<repo>`, the
home directory → `<home>`, the temporary clone directory `/tmp/santa-gates.<id>`
→ `<clone>`. Such files start with the line `# PATH-REDACTED COPY …`. The
unredacted originals were kept, write-protected, outside the repository on
the test host; they are not part of the repository because they contain
the operator's local paths.

| File | Gate |
|---|---|
| `fmt.log`, `clippy.log`, `rustdoc.log`, `deny.log`, `audit.log` | static gates at the RC commit |
| `suite-1.log` … `suite-5.log` | five consecutive full test-suite runs (122 tests each) |
| `gitleaks-history.log`, `private-context-scan.log` | secret scan over all commits; private-context scan (patterns kept outside the repository, counts only) |
| `provenance-verify.log`, `provenance-negative.log` | release verification |
| `offline-smoke.log` | offline install and smoke test |
| `matrix-*.log` | client matrix (images by digest, `tests/images.lock`) |
| `static-export.log`, `isolation.log`, `diskfull.log`, `aarch64-smoke.log` | export/activation, identity isolation, disk exhaustion, aarch64 (emulated) |
| `availability-review.log` | the reviewer's R-03/R-04/R-10 harness |
| `saturation.log` | N-02 trickle-attack reproduction |
| `overload.log` | dnf5 and APT under four admission configurations, plus the reviewer's 503 procedure |
| `perf.log`, `serve-ab.log` | resources and the rc.2/rc.3 serving A/B comparison |
| `artifacts/` | provenance, build-info, SBOMs, SHA256SUMS, test signature and test key (copies from `dist/`) |
