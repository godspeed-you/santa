# Santa v0.1.1 — production release and post-publication verification

Date: 2026-12-16. Release order: owner decisions O-17 … O-21 (`STATE.md`).
Logs: `release-run-49868303048-*.log` (production workflow) and
`post-publication/` (independent verification after publication).

## Release identity

| Item | Value |
|---|---|
| Release | <https://github.com/godspeed-you/santa/releases/tag/v0.1.1> (published 2026-12-16T19:16:26Z, not draft, not prerelease) |
| Tag | `v0.1.1`, annotated tag object `0f7fef39e1ee5ed137ecc30063da4746f4e5593f834dbb71afd24df10b9cd43d` |
| Source commit | `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a` = the independently re-verified candidate rc.2 (G19 PASS), unchanged |
| Tree | `c253dd40ace06c457fd652dde16c8191a833e51ef8f592cbaa140753b26dba11` |
| Default branch | `main` fast-forwarded to `843c6ab9…` (contains `5a4f0f6`, the review records and this release's pre-publication records) |
| Object format | SHA-256 |

Candidate → release relationship: the tag points to the candidate commit
itself, so G19, the reproducibility evidence and every build input apply
unchanged. The production build is byte-identical to the rc.2 build except
`provenance.json`. Its differences are exactly the ref, the run id, the
workflow ref, the certificate identity and `"production": true`.

## Production workflow run 49868303048

| Job | Result | Evidence |
|---|---|---|
| policy | success: `release protections: environment ok, tag ruleset(s) ['release tags']`, `PRODUCTION release v0.1.1` | `release-run-49868303048-policy.log` |
| build, rebuild, compare | success: two independent clean builds byte-identical | `…-build.log`, `…-rebuild.log`, `…-compare.log` |
| sign-release | success after **owner approval** of the `release` environment: a successful `ci.yml` run of `5a4f0f6` is required and present; keyless `cosign sign-blob`; in-job verification `VERIFIED … production identity` | `…-sign-release.log` |
| publish | success after a **second owner approval**; release created from the tagged commit | `…-publish.log` |
| verify-published | success: published assets downloaded and verified by `scripts/verify-release.sh` | `…-verify-published.log` |
| sign-candidate, verify-candidate | skipped (production path) | — |

Approvals (API `actions/runs/49868303048/approvals`): two `approved` reviews
of environment `release` by the repository owner (required reviewer).
Deployments of environment `release`: ref `v0.1.1`, sha `5a4f0f6`.

No persistent signing key was created or used, the candidate signature was
not reused, and the v0.1.0 OpenPGP key was not used.

## Production certificate and transparency

`post-publication/bundle-summary.txt`, `post-publication/cert-extensions.txt`:

* Bundle `application/vnd.dev.sigstore.bundle.v0.3+json`. Fulcio certificate
  (issuer `sigstore-intermediate`), valid 19:14:35–19:24:35Z.
* SAN `https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1`.
* OIDC issuer `https://token.actions.githubusercontent.com`.
* Extensions: trigger `push`, source commit `5a4f0f6…`, ref `refs/tags/v0.1.1`,
  repository `godspeed-you/santa`, `github-hosted` runner, run
  `…/actions/runs/49868303048/attempts/1`, subject
  `repo:godspeed-you@26670631/santa@1496461935:environment:release`.
* Rekor entry `hashedrekord` 0.0.1, log index **4440822804**, integrated
  2026-12-16T19:14:35Z, with an inclusion proof and checkpoint. One RFC 3161
  timestamp is included.
* The candidate rc.2 bundle is a different signature with a different
  identity (log index 4438464657).

## Independent post-publication verification (local host, anonymous access)

| Check | Result | Evidence |
|---|---|---|
| Download | all 18 assets downloaded anonymously from the release URLs | — |
| Inventory | exactly 18 files; `SHA256SUMS` lists all 16 others; none missing or extra | `verify-online.log` |
| Checksums | `sha256sum --check --strict` all OK | — |
| Online verification | `scripts/verify-release.sh --commit 5a4f0f6… --repo <anonymous clone>` from the tag's tree: **VERIFIED**, production identity, issuer, trigger `push`. Provenance, build-info, SBOMs and package payloads bind the commit; the annotated tag resolves to the commit; tree, `Cargo.lock` and git-archive digests match | `verify-online.log` |
| Offline verification | same verifier in `docker run --network none` with a trusted root obtained through Sigstore TUF in a fresh cosign home (`trusted-root.sha256`): **VERIFIED** offline | `verify-offline.log` |
| Candidate identity rejected | rc.2 signed set under the production policy: **FAIL** (`expected SAN …@refs/tags/v0.1.1, got …@refs/heads/implementation-v011`) | `negatives.log` N1 |
| Signature mixing rejected | production assets + candidate bundle, and candidate assets + production bundle: **FAIL** (invalid signature) | `negatives.log` N2, N3 |
| Tampering rejected | one modified package: **FAIL** (digest mismatch) | `negatives.log` N4 |
| Six installables | digests below; identical to rc.2 and to the tag-triggered CI build (run 49868302827, artifact `candidate`) | `six-digests.txt` |
| Package payloads | `/usr/bin/santa` in both DEBs and both RPMs is byte-identical to the corresponding standalone binary; RPMs carry no native signature (`SIGPGP`/`RSAHEADER` none; header and payload digests OK) | `payload-binaries.txt` |
| Native installation, upgrade, adoption, conflicts | published x86_64 packages in Debian 12/13, Ubuntu 22.04/24.04, AlmaLinux 9/10, Fedora 43, openSUSE Leap 16.0: 24/24 scenarios PASS (lifecycle incl. upgrade from an older package 516 checks; adoption of a v0.1.0 standalone installation 120; conflicting accounts 636). Package installation ran with `--network none` | `packages-*.log` |
| Offline execution | published x86_64 binary in a minimal root with only `lo`: checksums, version and source identity, signed manifest and artifact valid | `offline-smoke.log` |
| arm64 packages | byte-identical to the packages that passed native arm64 lifecycle, conflict and booted-systemd jobs in the tag-triggered CI run 49868302827 and in rc.2 CI 49840221876 | `six-digests.txt` |
| History and secret scans | release gate: history of exactly `5a4f0f6` (87 commits), its tree (714 files), the 18 release assets and 64 extracted package files: **no leaks**. All-refs audit with the default branch's suppressions (91 commits): **no leaks** | `secret-scans-tag.log`, `secret-audit-all-refs-main.log` |
| Protections after publication | environment `release` (required reviewer: owner; tag policy `v*`), ruleset `release tags` (creation, update, deletion of `refs/tags/v*`), ruleset `default branch` (no deletion, no force-push, linear history, 25 required checks, no bypass), SHA-pinned actions required; tag `v0.1.1` → tag object `0f7fef39…` | `protection-readback-post.txt` |

## Six installation artifacts

| Artifact | SHA-256 |
|---|---|
| `santa-0.1.1-x86_64-linux-musl` | `49bc02904776be505f778e2457dcc8e5f254b29c36fd6855977b263f7892edd7` |
| `santa-0.1.1-aarch64-linux-musl` | `607e2f273b872a670da3e2c23fd406fc1ca84fa9d90d2b93ceb6f601f98348bc` |
| `santa_0.1.1_amd64.deb` | `77ed928d1f8d442e305f577164ef8811c8cea2282f26add28f6dcadd4ab859da` |
| `santa_0.1.1_arm64.deb` | `4796fb3986b15a16d65e73910872293af5b6044a5d6e119750d1a054fade64d8` |
| `santa-0.1.1-1.x86_64.rpm` | `c8be78561ca3923cf32af65d9011e56493da1186673738749e6c1f5978a45e58` |
| `santa-0.1.1-1.aarch64.rpm` | `714e1baa9ba60872b3d2933228be3221f8d912dc315c04de3c8ed71f8b4b6835` |

`SHA256SUMS` (`post-publication/SHA256SUMS`) also covers the six SBOMs,
three build-info files and `provenance.json`
(`cfbc0be7765a47b3b1c19d3db2bda4255cd88bb546a280f4da754364e8603b1a`).

## CI of the release commit

| Run | Ref | Result |
|---|---|---|
| 49840221876 | `implementation-v011` @ `5a4f0f6` | 25/25 success (the run accepted by `sign-release`) |
| 49868239185 | `main` @ `843c6ab` | 25/25 success (required checks of the default-branch ruleset) |
| 49868302827 | tag `v0.1.1` @ `5a4f0f6` | 24/25 success; `secret-audit-all-refs` **failed** (see below) |

**Tag-run audit failure (explained, not a release gate).** The
`secret-audit-all-refs` job scans every ref of a fresh clone with the
suppressions of the checked-out commit. In the tag run, that commit is
`5a4f0f6`. All 86 findings are in evidence logs added later by commit
`0138249` (the rc.2 evidence: digests next to the words "keys" and "trust
material" in package test logs, rule `generic-api-key`). The narrow
suppressions for them were added in the same commit, so they are not in
the tree of `5a4f0f6`. With the suppressions of the default branch, the
same 91 commits give no findings (`secret-audit-all-refs-main.log`, and
run 49868239185). The release gate (M05: history of exactly the release
commit) passes in run 49868302827 and locally. Failure log:
`tag-ci-49868302827-secret-audit-all-refs.log`. Later evidence commits
cannot be suppressed by an earlier tagged tree. Future tag runs should run
the all-refs audit with the default branch's suppressions; this is recorded
as a follow-up and is not changed in this release.
