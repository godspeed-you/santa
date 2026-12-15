# rc.4 gate evidence

Produced by `tests/run-gates.sh dist docs/evidence/rc4 <rc.3 binary> <patterns>`
on 2026-12-15 against the rc.4 release candidate built from
`28c33d8698847fe4dcb025ac6e96d9a94360b0ded945eb96f6856d54f4f6a43d`
(x86_64 `c0c5d6c3…`, aarch64 `025fbaa6…`). Static gates and the five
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
| `suite-1.log` … `suite-5.log` | five consecutive full test-suite runs (125 passed, 1 ignored — the reviewer's N3-01 demonstration — each) |
| `gitleaks-history.log`, `private-context-scan.log` | secret scan over all commits; private-context scan (patterns kept outside the repository, counts only) |
| `provenance-verify.log`, `provenance-negative.log` | release verification |
| `offline-smoke.log` | offline install and smoke test |
| `matrix-*.log` | client matrix (images by digest, `tests/images.lock`) |
| `static-export.log`, `isolation.log`, `diskfull.log`, `aarch64-smoke.log` | export/activation, identity isolation, disk exhaustion, aarch64 (emulated) |
| `availability-review.log` | the reviewer's R-03/R-04/R-10 harness |
| `saturation.log` | N-02 trickle-attack reproduction |
| `overload.log` | dnf5 and APT under four admission configurations, plus the reviewer's 503 procedure |
| `perf.log`, `serve-ab.log` | resources and the rc.3/rc.4 serving A/B comparison |
| `artifacts/` | provenance, build-info, SBOMs, SHA256SUMS, test signature and test key (copies from `dist/`) |
| `rp-02-rename-race.log` | RP-02 check on the rc.4 binary (requests under concurrent renames) |
| `n3-01-recovery-check.log` | `tests/recovery-trust.sh` on the rc.4 binary |
| `release-candidate-raw.log` | unfiltered output of `scripts/release-candidate.sh` |

The run date is 2026-12-15 (rc.4). The rc.4 binaries are byte-identical to
the artifacts built by hosted CI run 49618291479 on the same commit.
