# Santa release authentication and verification

| Releases | Authentication | Persistent release key |
|---|---|---|
| **v0.1.1 and later** | Sigstore keyless signature of `SHA256SUMS` by the release workflow identity (this section) | **none** |
| v0.1.0 (historical) | OpenPGP detached signature `SHA256SUMS.asc`, key `7C1903E97925328AB47F5E1CA2CF5A981D6725B6` (end of this document) | yes (v0.1.0 only) |

Verification is version-specific: a v0.1.1 release is never accepted by
the v0.1.0 key, and the keyless verifier does not fall back to it.

## 1. Trust model (v0.1.1, profile `sigstore-keyless`)

`SHA256SUMS` lists the SHA-256 digest of every release asset except
itself and its bundle. It is signed with Cosign keyless signing inside the
release workflow: the workflow obtains a GitHub Actions OIDC token, Sigstore
Fulcio issues a short-lived certificate for the workflow identity, the
signature is recorded in the Rekor transparency log, and the verification
material is published as `SHA256SUMS.sigstore.json` (Sigstore bundle).
No private signing key persists anywhere: not in the repository, not in
GitHub secrets, not on a developer host.

**Production verification policy** (fixed in `scripts/verify-release.sh`;
nothing is taken from the release itself):

| Property | Required value |
|---|---|
| Certificate identity (SAN) | `https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v<version>` |
| OIDC issuer | `https://token.actions.githubusercontent.com` |
| Source repository / ref claims | `godspeed-you/santa`, `refs/tags/v<version>` |
| Trigger claim | `push` (a pushed, annotated tag) |
| Source digest claim | the release commit (must equal `provenance.json` and, with `--repo`, the tag resolution) |
| Trust root | the public Sigstore trusted root (TUF), or an independently obtained copy for offline use |

For v0.1.1 the exact identity is
`https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1`.
No regular expressions, no other workflow, branch, repository or issuer.

What this changes: trust no longer rests on custody of a key but on the
GitHub account, repository and workflow administration of the project,
the protection of release tags and of the `release` environment, the
integrity of GitHub-hosted CI, and Sigstore's roots and transparency log.
It is not post-quantum, it does not remove the release authority's risk,
and it is only as trustworthy as the identity provider. A successful
verification proves who signed, not that a release was independently
reviewed or authorized.

## 2. The four separate authorities

| Authority | Purpose | Changed in v0.1.1? |
|---|---|---|
| **Santa release authentication** (this document) | authenticates Santa's own release assets | yes: OpenPGP release key → Sigstore keyless |
| Operator repository metadata signing | APT `InRelease`/`Release.gpg`, `repomd.xml.asc`, generic manifests, export inventories of a *deployment* (`docs/OPERATIONS.md` §3) | no |
| Native RPM package signatures | upstream signatures that Santa verifies on imported RPMs (`trusted_keys_dir`) | no |
| Management TLS | remote management server/client certificates; optional serving TLS | no |

None of the last three is used for releases, and the release identity is
never used for repositories, packages or TLS. Santa itself contains no
Cosign or Sigstore code and needs none at runtime.

## 3. Release assets (v0.1.1)

Exactly these 18 files; the verifier rejects missing, extra, duplicate or
unsafely named files:

| Files | Content |
|---|---|
| `santa-0.1.1-x86_64-linux-musl`, `santa-0.1.1-aarch64-linux-musl` | standalone static executables |
| `santa_0.1.1_amd64.deb`, `santa_0.1.1_arm64.deb` | native DEB packages (natively unsigned) |
| `santa-0.1.1-1.x86_64.rpm`, `santa-0.1.1-1.aarch64.rpm` | native RPM packages (natively unsigned) |
| `*.spdx.json` (6) | SPDX 2.3 SBOMs: per binary (linked crates and C components) and per package (payload files, install scripts, reference to the binary SBOM) |
| `build-info-x86_64.json`, `build-info-aarch64.json`, `build-info-packages.json` | build records (toolchain, images, options, digests) |
| `provenance.json` | `santa-provenance/2`: source commit/tree, `git archive` and `Cargo.lock` digests, builders, packaging toolchain, artifact digests (including the binary embedded in each package), reproducibility results, CI workflow/run identity, signing mode `sigstore-keyless` and policy |
| `SHA256SUMS` | digests of the 16 files above |
| `SHA256SUMS.sigstore.json` | Sigstore bundle (certificate, signature, transparency log entry with inclusion proof) |

## 4. Verifying a release (users)

Requirements: **cosign v3.1.6**, Python 3.8+, `sha256sum`, `zstd` (or
Python 3.14) for the RPM payload check, `git` for the tag check. Install
cosign from its release and check the digest before use:

```sh
curl -fsSLO https://github.com/sigstore/cosign/releases/download/v3.1.6/cosign-linux-amd64
echo "318a99ade4156a0c4113aa983b46c0a0830fa7896a096c63121ee47b610a94c6  cosign-linux-amd64" | sha256sum -c
# arm64: cosign-linux-arm64, bbb2ebc765f483cf9fac42da8763dddc2b55b350ee12ea0c44a520a6d6d52334
install -m 0755 cosign-linux-amd64 ~/.local/bin/cosign
```

Download all release assets, then copy them into an empty directory that
only root can write (e.g. `sudo install -d -m 0700 /root/santa-0.1.1`),
and run the verification there as root; install exactly the files you
verified from that directory. A file verified in a user-writable download
directory could be replaced by another process of that user before a
privileged installation.

```sh
# 1. authenticate the manifest (exact identity and issuer)
cosign verify-blob --bundle SHA256SUMS.sigstore.json \
  --certificate-identity 'https://github.com/godspeed-you/santa/.github/workflows/release.yml@refs/tags/v0.1.1' \
  --certificate-oidc-issuer 'https://token.actions.githubusercontent.com' \
  --certificate-github-workflow-repository godspeed-you/santa \
  --certificate-github-workflow-ref refs/tags/v0.1.1 \
  --certificate-github-workflow-trigger push \
  SHA256SUMS
# 2. every digest (the simple check; step 3 is the complete procedure)
sha256sum --check --strict SHA256SUMS
# 3. complete verification: inventory, grammar, digests, certificate claims,
#    provenance, build-info, SBOMs, package payload identity, tag resolution
git clone https://github.com/godspeed-you/santa.git santa-src
git -C santa-src checkout --detach v0.1.1
santa-src/scripts/verify-release.sh --repo santa-src <release-dir> 0.1.1
```

The last line must read `VERIFIED: Santa 0.1.1, commit <id>, production
identity …`. Any failure prints `VERIFY FAIL` and exits non-zero. Pass
`--commit <id>` to bind an independently obtained commit as well.

Then install exactly the verified local file (do not download it again):

```sh
chmod 0755 santa-0.1.1-x86_64-linux-musl     # downloaded files are not executable
sudo apt-get install ./santa_0.1.1_amd64.deb  # or dnf / zypper, docs/OPERATIONS.md §2.0
```

### Offline verification

Obtain the Sigstore trusted root on an online machine through Sigstore's
TUF repository (cosign verifies it against the root embedded in cosign),
copy it together with the release to the disconnected machine and verify
there without any network access:

```sh
H=$(mktemp -d)                         # online, in a fresh cosign home:
HOME=$H cosign initialize              # TUF-verified against the root embedded in cosign
cp "$H/.sigstore/root/tuf-repo-cdn.sigstore.dev/targets/trusted_root.json" .
# offline:
santa-src/scripts/verify-release.sh --trusted-root trusted_root.json --repo santa-src <release-dir> 0.1.1
```

The bundle contains the certificate, the signature and the transparency
log entry with its inclusion proof, so no network service is needed.
Never use `--insecure-ignore-tlog`, `--insecure-ignore-sct` or similar
flags. A trusted root copied together with the release from the same
untrusted source is not independent.

### Natively unsigned packages (RPM authenticity boundary)

The DEB and RPM files carry no embedded native signature in v0.1.1. They
are authenticated only by the signed `SHA256SUMS`. A Sigstore bundle is
not an RPM signature and does not replace `gpgcheck=1` for an RPM
repository. Consequences:

* Install them only as explicitly verified local files (above); DNF warns
  that it skipped the OpenPGP check for a command-line package, and zypper
  requires `--allow-unsigned-rpm` for that one file.
* Never disable global or repository signature checks, never import an
  unverified key, never pipe a download into a shell.
* If your local policy forbids natively unsigned packages, keep the policy
  and use the verified standalone binary.
* These RPMs are **not** publishable through a Santa RPM repository as
  they are: Santa's RPM backend requires a trusted native signature. If an
  operator signs them, their bytes change and the release manifest no
  longer authenticates the modified files.

## 5. Release procedure and authorization (owner)

The only workflow with signing or publication authority is
`.github/workflows/release.yml`. Ordinary CI (`ci.yml`) uses read-only
tokens, has no `id-token` permission and cannot sign or publish.

1. The owner approves the exact release commit (independent review, all
   gates) and pushes an **annotated** tag `v<version>` on it. Under this
   profile the tag carries no OpenPGP signature; it is bound to the commit
   by the signed provenance and the certificate's source-digest claim.
2. The workflow refuses to sign unless the tag matches `Cargo.toml`, is
   annotated and resolves to the built commit, and unless the repository
   protections exist exactly as below (checked through the API, failing
   closed): environment `release` with required reviewers and only the tag
   deployment policy `v*`; an active tag ruleset that includes
   `refs/tags/v*`, has creation, update and deletion rules and lets only
   repository administrators bypass. These checks are defense in depth:
   whoever can push a tag controls the workflow at that commit, so the
   owner also confirms the settings before approving.
   **Approval condition:** the `ci.yml` run of exactly the tag commit is
   green (tests, exact-commit secret scan, packages, booted systemd).
   `sign-release` checks this as well and refuses to sign without a
   successful `ci.yml` run for that commit. The `secret-audit-all-refs`
   job is a separate audit, not part of this condition: in a tag run it
   uses the suppressions of the tagged tree, so evidence committed after
   the tagged commit can make it fail there; it is judged with the default
   branch's suppressions (v0.1.1: `docs/evidence/v011/release/post-publication-verification.md`).
3. Two fresh-clone builds and an independent rebuild on another runner
   must produce byte-identical installable files.
4. After the owner approves the `release` environment, `sign-release`
   checks that its inputs are exactly the build job's output, signs
   `SHA256SUMS` keyless and runs the full verifier. A Sigstore or
   transparency-log failure stops the workflow; there is no unsigned or
   test-signed fallback.
5. `publish` (again behind the environment) re-verifies and creates the
   GitHub release with exactly the verified files; `verify-published`
   downloads the public assets anonymously and verifies them.

Required repository settings (configured for this repository on 2026-12-16
under owner decision O-17 and read back in
`docs/evidence/v011/release/o17-protection-readback.txt`; in addition, a
default-branch ruleset forbids deletion and force-pushes, requires linear
history and requires the 25 `ci.yml` checks, without bypass):

```sh
# environment "release": owner approval, only for v* tags
gh api -X PUT repos/godspeed-you/santa/environments/release \
  -F 'reviewers[][type]=User' -F "reviewers[][id]=$(gh api users/godspeed-you --jq .id)" \
  -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST repos/godspeed-you/santa/environments/release/deployment-branch-policies -f name='v*' -f type=tag
# tag ruleset: only repository administrators may create, move or delete v* tags
gh api -X POST repos/godspeed-you/santa/rulesets --input - <<'JSON'
{"name": "release tags", "target": "tag", "enforcement": "active",
 "conditions": {"ref_name": {"include": ["refs/tags/v*"], "exclude": []}},
 "rules": [{"type": "creation"}, {"type": "update"}, {"type": "deletion"}],
 "bypass_actors": [{"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"}]}
JSON
# recommended: require SHA-pinned actions
gh api -X PUT repos/godspeed-you/santa/actions/permissions -F enabled=true -f allowed_actions=all -F sha_pinning_required=true
```

**Candidates.** A push to an `implementation-v*` branch whose head commit
carries the trailer `Release-Candidate: v<version>-rc.<n>` (or, once the
workflow is on the default branch, `workflow_dispatch` on a branch) builds,
rebuilds, signs with the identity `…/release.yml@refs/heads/<branch>` and
runs the positive and negative verification suite
(`tests/release/verify-negative.sh`, real signatures). Other branch pushes
run nothing.
That identity never satisfies the production policy; the verifier labels
it `VERIFIED-NON-PRODUCTION`. Nothing is published.

## 6. Migration from the v0.1.0 OpenPGP release key

* **Why:** v0.1.0 depended on the custody of one long-lived private key.
  From v0.1.1 the release is authenticated by a short-lived certificate
  bound to the exact workflow, ref and commit, logged publicly; there is
  no persistent private key to protect, lose or leak.
* **What stays:** the v0.1.0 release, its signed tag, `SHA256SUMS.asc`,
  `SANTA-RELEASE-KEY.asc` and the instructions below remain valid **for
  v0.1.0 only**. Previous fingerprint:
  `7C1903E97925328AB47F5E1CA2CF5A981D6725B6`.
* **How to authenticate this change:** read the new policy (§1) from at
  least two independent project channels: this file in the repository at
  the release tag, `README.md`, and the GitHub release notes of v0.1.1
  published under the project account. No transition statement signed with
  the old key is part of v0.1.1 (it would need a separate owner
  authorization and a key believed uncompromised); its absence is not an
  indication of compromise.
* **Custody record (truthful correction):** the signed v0.1.0
  `provenance.json` describes "owner-held production OpenPGP release key;
  … made after the build by the key holder". In fact, on the owner's
  instruction of 2026-12-16 (decision O-03, as changed), the implementing
  agent generated the key on the owner's build host in a dedicated GnuPG
  directory outside the repository and signed v0.1.0 there. The signed
  v0.1.0 files are not modified; this document is the authoritative record.
* **Old key: retired from active use** (owner decision O-19, 2026-12-16).
  It signs no release from v0.1.1 on and is not needed by CI or any
  developer host. Its public material and the v0.1.0 verification
  instructions below are preserved; the private key was neither accessed,
  exported, deleted nor revoked by this release (revocation would be a
  separate owner decision).

## 7. Rules

* Never create or store a persistent release-signing key for v0.1.1 or
  later; never sign a release outside the release workflow.
* Never describe a candidate (branch) signature as a production release
  authentication.
* Never commit, upload or log private key material, tokens or credentials.

## Historical: v0.1.0 OpenPGP release signing

Santa v0.1.0 was authenticated by the **Santa release signing key**, an
OpenPGP v4 Ed25519 key without expiry date:

```
Santa release signing key (v0.1.x)
7C19 03E9 7925 328A B47F  5E1C A2CF 5A98 1D67 25B6
```

**Custody (owner decision O-03, as changed on 2026-12-16).** The plan of
2026-12-15 was a key created and kept offline by the owner. On 2026-12-16
the owner instructed the implementing agent to create the key and sign
v0.1.0 itself. The key was therefore generated on the owner's build host in
a dedicated GnuPG directory outside the repository (mode 0700), together
with a revocation certificate; it was never in CI, in the repository or in
a release artifact. The signed `provenance.json` of v0.1.0 still describes
the originally planned custody ("owner-held … key"); this paragraph is the
authoritative record. The owner intends to move the secret key offline and
protect it with a passphrase.

### Verifying v0.1.0 (users)

```sh
# 1. fingerprint of the shipped public key, compare with the published one
gpg --show-keys --with-fingerprint SANTA-RELEASE-KEY.asc
# 2. signature over the checksum list (gpgv or Sequoia sqv)
gpg --dearmor < SANTA-RELEASE-KEY.asc > santa-release-key.gpg   # gpgv needs a binary keyring
gpgv --keyring ./santa-release-key.gpg SHA256SUMS.asc SHA256SUMS
#    or: sqv --keyring SANTA-RELEASE-KEY.asc SHA256SUMS.asc SHA256SUMS
# 3. digests of the downloaded files
sha256sum -c --ignore-missing SHA256SUMS
# 4. optional: source identity and reproducibility
chmod +x santa-0.1.0-*-linux-musl            # downloaded files are not executable
./santa-0.1.0-x86_64-linux-musl --version    # prints the source commit and tree
scripts/verify-provenance.sh <dir> <santa-git-checkout> <commit> SANTA-RELEASE-KEY.asc
```

Anyone can rebuild the release from the tagged commit with
`scripts/release-candidate.sh` and compare the binary digests with
`SHA256SUMS`.

### Rules (v0.1.0 key)

* Never commit, upload or log private key material; never pass a
  passphrase on a command line in CI.
* Never sign a release with the RC test key or any undocumented temporary
  key, and never describe a test signature as production authenticity.
* If the release key is lost or compromised, publish a revocation through
  the same independent channels and re-sign with a new key; never reuse a
  compromised key.
