# Evidence of the final independent RP-02 verification

Raw outputs captured by the reviewer (`docs/INDEPENDENT-REVIEW-V010-FINAL.md`).
Temporary directory names are replaced by `<tmp>`.

| File | Content |
|---|---|
| `rp02-reproduction.log` | `tests/serve-rename-race.sh`: rc.3 binary (my byte-identical rc.3 rebuild) vs release binary, renamer off/on |
| `rp02-stress-containment-openat2.log`, `rp02-stress-containment-fallback.log` | independent stress (`tests/review/race_env.sh`, `race_stress.py`): 4 renamers plus an in-tree directory/outside-symlink swapper, 8 clients; both containment modes |
| `containment-probes.log` | static traversal and escape probes, both modes |
| `rebuild.log` | independent rebuild of both architectures at `b3722e9`; comparison with `dist/` and the hosted-CI artifact |
| `gates.log` | fmt, clippy, 2 full suite runs, RP-02 unit test ×5, test count, rustdoc, deny, audit at the release commit |
| `artifacts.log` | SHA256SUMS, provenance fields, recomputed archive/lock digests, embedded identity, ELF, offline execution, absence of a signature |
| `ci-verification.log` | hosted CI run 49651797600: head SHA, jobs, tested commit/tree from job logs, test totals, artifact digests |
| `history-scan.log` | private-context and secret scan over all reachable history (counts only) |
