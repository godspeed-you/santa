# Independent re-verification evidence — Santa v0.1.1-rc.2

Collected by the independent reviewer on 2026-12-16 for
`docs/INDEPENDENT-REVIEW-V011.md` §16. Candidate commit
`5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`
(trailer `Release-Candidate: v0.1.1-rc.2`). Same environment, tools and
redaction rules as the parent directory (`../README.md`); hosted files are
excerpts of runs 49840221876 (ci) and 49840221841 (release) fetched through
the GitHub API.

| File | Content |
|---|---|
| `hosted-runs.tsv`, `release-run-jobs.tsv` | run identities and release-run jobs (production jobs skipped) |
| `hosted-systemd-mode-assertion.txt` | hosted booted-systemd jobs: containment mode under the packaged unit (NF-4) |
| `artifacts-rc2-installables.txt` | digests of the six installable files of the signed rc.2 set |
| `gates-summary.txt`, `gate-*.log`, `gate-suite-*-results.log` | fmt, clippy, 5 × suite (140/0/1), rustdoc, deny, audit on a fresh clone of rc.2 |
| `p04-rebuild-vs-hosted.txt`, `p04-rebuild-raw-tail.log` | independent two-clone rebuild: 15 files byte-identical, provenance differs only in CI/signing fields |
| `verify-candidate-*.log`, `k02-*.log` | candidate verification, production policy refusal, 25/26 negative suite locally (offline case separately in a network-less container), including the foreign-repository case |
| `nf6-policy-logic-offline.log`, `reviewer-tests/nf6-policy-logic-offline.sh` | NF-6 policy logic extracted from `release.yml`, run against synthetic API responses |
| `p-nf1-conflicts-rc2.log`, `reviewer-tests/pkg-conflicts-rc2.sh` | NF-1/NF-2: ten identity cases on Debian 13 and AlmaLinux 9 |
| `p-nf3-rpm-etc-santa-rc2.log`, `reviewer-tests/rpm-etc-rc2.sh` | NF-3: RPM fresh install, existing `/etc/santa`, upgrade, erase |
| `p03-nf4-serve-mode-under-packaged-unit.log` | NF-4: containment mode of the packaged `santa-serve.service` under booted systemd (containers) |
| `f1-nf5-moved-dir-probe-rc2.log`, `f1-swap-variants-rc2.log`, `m04-containment-modes-rc2.log` | NF-5 and F-1 probes against the rc.2 binary |
| `f1-differential-walk-vs-openat2-rc2.log` | differential test walk vs kernel `openat2` on the rc.2 code |
| `p02-lifecycle-*.log` | lifecycle, adoption and conflict scenarios (incl. new cases 6–13) on Debian 13, AlmaLinux 9, openSUSE Leap 16.0 |

Redaction: as in the parent directory, digests on lines that mention keys
in `p02-lifecycle-*.log` are shortened to 12 hex characters.
