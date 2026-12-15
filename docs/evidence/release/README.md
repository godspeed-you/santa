# v0.1.0 release evidence

Release source commit `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37`
(version 0.1.0; production code identical to 0.1.0-rc.4 `28c33d8`). The
artifacts were built **unsigned** (`SANTA_RELEASE_SIGNING=external`) and
await the owner's release signature (`docs/RELEASE-SIGNING.md`).

| File | Content |
|---|---|
| `gates/` | `tests/run-gates.sh` on the release artifacts (29 steps; local paths redacted as described in `gates/README.md`; unredacted originals kept outside the repository) |
| `artifacts/` | `SHA256SUMS`, `provenance.json` (`signing.mode = external`), build-info and SPDX SBOMs of the release artifacts (the binaries themselves are not versioned) |
| `release-build-raw.log` | unfiltered output of `scripts/release-candidate.sh` for the release commit |
| `elf-static.log` | static ELF properties; execution in an empty `FROM scratch` image without network |
| `gates-rp-02-rename-race.log` | RP-02 check on the release binary |
| `sign-release-dryrun.log` | end-to-end dry run of `scripts/sign-release.sh` with a **throwaway** key on a copy of the release directory (not a release signature) |
| `ci-run-49651797600.json` | hosted CI run on the release commit: identity, jobs, results |
| `n3-01-recovery-check-rc3.log`, `rp-02-rename-race.log` | N3-01 procedure check (rc.3 binary) and RP-02 before/after reproduction |
