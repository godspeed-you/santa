# Santa v0.1.0-rc.1: independent security, architecture and release-readiness review

| Field | Value |
|---|---|
| Reviewed branch | `implementation-v010` |
| Reviewed commit | `abfa2264f2b7bd2f8cc2a9964b58e72cfa23e3e24e753eaa5b01d898d82c4af2` (`abfa226`) |
| RC binary source commit | `77989976581de4a568cf612e3d4e43a07d7f25eeccb57b911ea032233c040bfa` (`7798997`) |
| Code identity | `git diff 71f6611 7798997 abfa226 -- src Cargo.toml Cargo.lock rust-toolchain.toml scripts/build-release.sh` is empty. The reviewed source equals the RC source |
| RC artifacts | `dist/santa-0.1.0-rc.1-x86_64-linux-musl` sha256 `da63ece5…865a65`, `…-aarch64-linux-musl` sha256 `64c71cf4…0a0c0f`. Both match `dist/SHA256SUMS`, which `gpgv` verifies against the RC test key `7D132357…D9B4C512` |
| Normative input | `docs/SANTA-SPEC-01.md` |
| Reviewer | Independent review agent (Claude Code), distinct from the implementing agent. It received no implementation context beyond the repository |
| Date | 2026-12-14 |
| Status | **Review complete. G19 NOT passed**: release-blocking findings are open (§6) |

## 1. Executive summary

**Recommendation: do not release 0.1.0-rc.1.**

The core trust architecture is sound, and I reproduced it independently:

- The RPM chain is exact-byte: header signature, header SHA-256 and signed payload digest.
- Repository-scoped RPM trust is enforced at membership time.
- The serving process has no management route, and path containment works in both the `openat2` and fallback modes.
- The mTLS scope model behaves as specified.
- The signatures Santa publishes verify with GnuPG's `gpgv`.

No CRITICAL or HIGH vulnerability was found.

However, I confirmed **six release-blocking MEDIUM findings** and one release-blocking LOW finding. Each was reproduced against the reviewed code, or for R-11 and R-12, against the dependency source and release tooling:

1. **R-01**: receiving-side activation deletes a superseded generation at the moment it is superseded. This violates the S-062 retention minimum.
2. **R-02**: withdrawing a package-signing trust anchor has no effect on RPMs that are already imported. There is no compromise response for that authority.
3. **R-03**: a reader-scope mTLS client can lock the local administrator socket out of management indefinitely.
4. **R-04**: an anonymous client can exhaust every `santa serve` connection slot for the full request timeout (1 h by default).
5. **R-11**: the RUSTSEC-2023-0071 (Marvin) exception rests on a false premise. RSA private-key signing, unblinded, is reachable.
6. **R-12**: no machine-verifiable link exists between the release binaries and their source commit, and the release build does not build from a clean checkout.
7. **R-14** (LOW): a mandatory test is non-deterministic. It fails in about 20 % of runs.

**Finding counts:** CRITICAL 0 · HIGH 0 · MEDIUM 6 · LOW 10 · INFORMATIONAL 5. Of these, 7 are release-blocking.

## 2. Scope

**Reviewed in full** (production code, about 12.8k lines): `src/**` (all 28 files), `Cargo.toml`, `Cargo.lock`, `deny.toml`, `.gitleaksignore`, `.gitignore`, `rust-toolchain.toml`, `.github/workflows/ci.yml`, `scripts/*`, `packaging/**`, `fuzz/**` and `tests/**`.

**Documents read:** `docs/SANTA-SPEC-01.md`, `docs/ACCEPTANCE.md`, `docs/REVIEW-HANDOFF.md`, `docs/OPERATIONS.md`, `STATE.md`, `SECURITY.md` and `README.md`. All evidence under `docs/evidence/rc/` was also read.

**Priority paths from the handoff:** all were read line by line.

**Not reviewed:**
- The internals of third-party crates, except targeted reads of `pgp` 0.22.1 and `rsa` 0.9.10 for R-11.
- GitHub repository settings.

## 3. Methodology and limitations

### Methods

1. **Manual code review** against each S-xxx requirement and against the claims in `REVIEW-HANDOFF.md`.

2. **Re-execution of the existing suite.** I ran `cargo test --locked --features fault-injection`, `cargo clippy --all-targets --features fault-injection -D warnings` and `cargo fmt --check`.
   - All suites pass except one flaky test (R-14).
   - `cargo deny check` and `cargo audit` were re-run with and without the documented ignores.

3. **New adversarial regression tests** in `tests/review_v010.rs`, with independent GnuPG 2.4.4 fixtures in `tests/fixtures/review/` (public keys and signatures only; the secret keys were discarded).
   - Tests that reproduce an open finding are marked `#[ignore = "R-.."]` and **fail on the reviewed commit**: `cargo test --test review_v010 -- --include-ignored`. The output is in `docs/evidence/review/review-tests.log`.
   - The default `cargo test` run stays green: 1 control passes and 7 tests are ignored.

4. **Runtime tests against the shipped RC binary** (`da63ece5…`), using scripts in `tests/review/` and evidence in `docs/evidence/review/`:
   - Path-containment probes in `openat2` mode, and in fallback mode, which was forced by a seccomp profile that makes `openat2` return `ENOSYS`.
   - Slow-client tests.
   - Management-listener exhaustion.
   - The mTLS permission matrix with reader, publisher, unmapped, no-certificate and foreign-CA identities.
   - Independent `gpgv` verification of APT, RPM-MD and generic output.

5. **Supply chain:**
   - `cargo deny` and `cargo audit`, plus a dependency-path and reachability analysis of each advisory exception, including source reads of `pgp` and `rsa`.
   - License graph, build scripts and C code.
   - CI pinning and SBOM content.
   - Checksum and signature verification of `dist/`.
   - A secret scan of all 214 blobs in history and of the working tree, run with `/usr/bin/grep -a` because the shell wrapper skips binary files.
   - A `.gitleaksignore` audit.

6. **Seeded fuzzing:** `rpm_parse` and `deb_parse` were seeded with the reference-tool fixtures for 300 s each (§8.7).

### Limitations

- I did **not** rerun the native client matrix (`tests/clients/matrix.sh`). Its logs were reviewed instead (§10).
- I did not rerun the release build, so reproducibility is not independently re-established.
- I did not test systemd sandboxing under a booted systemd.
- I did not use native arm64 hardware.
- I made no timing measurement for R-11, so exploitability is not quantified.
- CI was not executed: there is no push authorization.
- `gitleaks` is not installed, so an equivalent pattern scan was used instead.

## 4. Threat-boundary assessment

| Boundary | Verified property | Method | Result |
|---|---|---|---|
| Distribution → private state | serve has no catalog, keys or socket; read-only root; no management route | Code (`serve.rs`); `isolation.log` (23 checks); runtime probes | Holds. `respond()` only opens files under the published root, and `check_root` refuses a writable root |
| HTTP path → filesystem (`openat2`) | traversal, encoded traversal, dot-segments, `//`, NUL, absolute/relative symlink escape, link into private root | `serve-probe-openat2.jsonl` against the RC binary | All 404 except legitimate files. One inconsistency (R-17) |
| HTTP path → filesystem (fallback) | same probes with `openat2`→ENOSYS (seccomp) | `serve-probe-fallback.jsonl` | All 404 except legitimate files. The fallback logs `canonical-fallback` |
| Anonymous → availability | bounded connections and timeouts | `slow-clients.jsonl` | **Not robust**: R-04, R-10 |
| Management authN/Z | scope matrix (§4.1) | `authz-matrix.txt` | Holds for authorization; **availability fails**: R-03 |
| RPM publisher → published RPM | exact header bytes, SHA-256 header digest, signed payload digest to EOF, trusted-for-repository signer | Code (`rpm.rs`, `repos.rs:660`); existing fixture tests; bytes unchanged after publication | Holds at import time. **Trust lifecycle gap**: R-02 |
| APT/generic publisher → metadata | computed Filename/Size/SHA256; field-injection resistance; coordinate immutability | Code (`deb.rs`, `apt.rs`, `repos.rs`); `independent-signature-verification.log` | Holds |
| Signing authority → clients | metadata signatures verifiable by third-party tools | `gpgv` 2.4.4 on InRelease, Release.gpg, repomd.xml.asc, manifest.json.asc; tampered negative control | Holds |
| Export → receiving host | signed inventory, path and size/digest checks, native chain verification | Code (`export.rs`); review tests | Integrity holds. **Retention and replay fail**: R-01, R-08, R-09 |

### 4.1 Permission matrix

Remote mTLS against the RC binary; reproduce with `docs/evidence/review/authz-matrix.txt`.

| Operation | reader | publisher | administrator (local socket) | unmapped CA-valid cert | no cert / foreign CA |
|---|---|---|---|---|---|
| GET health, repositories | 200 | 200 | 200 | 403 `unknown_identity` | TLS handshake refused |
| POST repositories, PUT signing-key, DELETE repository, POST channels | 403 | 403 | allowed | 403 | refused |
| PUT draft, POST snapshot, POST pin, POST publish/refresh, POST/GET export | 403 | allowed | allowed | 403 | refused |
| DELETE snapshot, POST gc/plan, gc/apply, GET audit | 403 | 403 | allowed | 403 | refused |

The scopes are global, not per repository. This complies with S-080, but a publisher credential is valid for every repository (§4.2).

### 4.2 Blast radius

- **Compromised `santa serve`:** can serve any file the published tree contains, or deny service. It cannot sign, modify, read private state or reach management. This is verified by code and by `isolation.log`. Clients verify native signatures independently.

- **Compromised publisher credential:** can import any artifact and publish signed metadata for **every** repository (scopes are global), within the existing trust rules:
  - RPMs must carry a signature from a key trusted for the target repository.
  - Coordinates cannot be rebound.

  It can also exhaust staging (bounded by quota) and starve management (R-03). Valid but malicious DEB and generic content is signable. This is out of scope per S-100, but it should be stated per repository.

- **Compromised management process or administrator:** holds every repository signing key in memory. It can sign arbitrary metadata for all repositories and rotate keys. Audit is not tamper-proof (documented).

- **Compromised repository signing key:** can produce client-accepted metadata for every repository that uses it, until clients remove the anchor. RPM-MD has no expiry bound; APT is bounded by `Valid-Until`.

- **Compromised upstream package-signing key:** can inject RPMs for every repository that trusts it. Because of R-02, already-imported RPMs signed by that key **cannot be excluded** by withdrawing trust.

## 5. Findings

Severity follows the scale requested by the owner. "Blocking" means that, under the specification (S-142: "unresolved material vulnerabilities … are release blockers"; S-0: no MUST may be waived without an owner-approved amendment), the item must be resolved, or formally dispositioned by the owner where that is allowed, before G19 or G20 can pass.

### R-01 (MEDIUM, blocking): activation deletes superseded generations at supersession and drops their retained paths

- **Requirement:** S-061 item 5 and S-062: "default retention is at least 14 days after supersession for referenced metadata and payload paths". S-063: "activate atomically with retention of old referenced paths".
- **Location:** `src/manager/export.rs:346-374` (carry-over is selected by the generation directory's mtime) and `:435-452` (cleanup also uses that mtime).

**Defect.** On the receiving host, a generation's age is taken from the mtime of its directory. That mtime is effectively its *activation* time, not the time it was superseded.

When a new bundle is activated, any generation that has been live longer than `--retain-days` is:
- not carried into the new generation, and
- deleted in the same call.

Clients holding the superseded `InRelease`, `repomd.xml` or `manifest.json` immediately get 404 for its by-hash, repodata and payload paths.

The management side is correct, because it uses `superseded_at` in the catalog (`publish.rs:309-319`). The receiving side has no equivalent record.

**Reproduction.** `tests/review_v010.rs::activation_retains_superseded_generation_after_switch` fails with "superseded generation deleted at supersession":
1. Activate A.
2. Age A by 20 days.
3. Activate B.

**Remediation.** Record a supersession timestamp on the receiving side (for example a `superseded_at` marker written when the pointer moves away), and compute both carry-over and cleanup from it. Never delete the generation that was active immediately before the switch. Add the review test to the suite.

### R-02 (MEDIUM, blocking): withdrawn or revoked package-signing trust is not enforced for imported RPMs; no compromise response

- **Requirement:** S-101 ("Verify … applicable trust purpose, fingerprint, expiry and revocation policy"; "Document compromise response, revocation limitations … and explicit publication refresh"). S-042. S-100 (compromised signing authority: rotation and revocation).
- **Location:** `src/manager/repos.rs:660-668` (membership checks only the stored import-time `signer` string against the repository's `trusted_keys`). `src/manager/repos.rs:276-353` (`trusted_keys` is fixed at creation; no API changes it). `src/manager/mod.rs:215-228` (the trust set is only used for new imports). `docs/OPERATIONS.md` §9 covers only repository keys.

**Defect.** The operator's only lever is to remove the key from `trusted_keys_dir`, or to add a revocation certificate, and restart. That stops new imports. But RPMs already imported under the compromised key can still be:
- added to drafts,
- snapshotted, and
- published under fresh signed metadata.

Neither a revocation, a trust removal nor a key expiry is re-evaluated before publication.

**Reproduction.** `withdrawn_package_signing_key_blocks_membership` fails:
1. Import an Ed25519-signed RPM.
2. Delete `rpm-trusted-ed25519.asc`.
3. Reopen the manager.
4. `put_draft` succeeds.

**Remediation (minimal):**
- At membership, snapshot and publication time, require that the artifact's signer is still present, unrevoked and unexpired in the *currently loaded* trust set.
- Optionally re-run `parse_and_verify` on publication, or invalidate affected artifacts when the trust set changes at startup.
- Provide an administrator operation (or documented local procedure) to change a repository's `trusted_keys`.
- Document the package-signing compromise response: withdraw trust, then republish without the affected packages and refresh.

### R-03 (MEDIUM, blocking): a reader-scope identity can deny all management, including the local administrator socket

- **Requirement:** S-071 ("Both roles have independently configurable limits"; local management must be robust when remote is enabled). S-102 (bounded concurrency and timeouts). S-080 (readers cannot mutate). S-112 / S-062 (refresh before `Valid-Until`).
- **Location:**
  - `src/api.rs:689` and `:720-764`: one `Semaphore(max_connections)` is shared by the Unix socket and the remote listener. Each connection holds a permit for up to `request_timeout_secs` (3600 s).
  - `src/api.rs:239`, `:261`, `:279` and others: `read_json` buffers the body *before* the Manager enforces scope. The body read has no progress or minimum-rate timeout.

**Defect.** Any mapped identity, including `reader`, can occupy every permit with POST requests whose bodies arrive slowly. This blocks all local and remote administration, including `publish --refresh`. Once APT `Valid-Until` passes, that outage spreads to distribution.

Unauthenticated TCP connections are bounded by the 10 s handshake timeout. They only delay the local administrator (8.5 s measured).

**Reproduction.** Run with `max_connections = 4` to keep the test short; the default of 128 needs 128 connections. `tests/review/mgmt_slowbody.py` sends 1 byte every 5 s. The local `santa status` times out after 60 s (`docs/evidence/review/mgmt-preauth.jsonl`).

**Remediation:**
- Give the Unix socket its own permit pool.
- Enforce scope before reading any request body: check the route's required scope in `route()`, as `import()` already does.
- Add a body-read deadline, much shorter than `request_timeout_secs`, for JSON bodies.

### R-04 (MEDIUM, blocking unless the owner formally accepts the residual risk): anonymous slow-read exhaustion of `santa serve`

- **Requirement:** S-070 ("connection, header, idle and request limits, bounded concurrency and timeouts"). S-100 (anonymous attacker → limits).
- **Location:** `src/serve.rs:375-379` (the only deadline is `request_timeout_secs` = 3600 s per connection) and `:437-448` (a global permit pool with no per-peer limit and no write-progress or minimum-rate deadline).

**Defect.** A single anonymous host that opens `max_connections` (128) connections, requests a large file and stops reading denies service to every client for up to one hour, and can repeat this indefinitely.

This is a low-bandwidth attack, not the volumetric denial of service that S-100 excludes. `OPERATIONS.md` §12 and STATE R-05 disclose it, but there is no owner disposition. This review does not grant one.

**Reproduction.** With `max_connections = 4`, 4 non-reading clients made a fresh `/healthz` request time out after 20 s (`docs/evidence/review/slow-clients.jsonl`).

**Remediation:**
- Add a per-write progress timeout, for example by aborting when no body bytes are accepted for N seconds.
- Add a per-peer-IP connection cap.
- Document a sizing rule.

The alternative is an owner-approved residual-risk acceptance recorded in `STATE.md`.

### R-05 (LOW): the primary key's signing capability (key flags) is not evaluated

- **Requirement:** S-101, "applicable trust purpose".
- **Location:** `src/openpgp.rs:276-284` and `:406-428`. `check_primary_usable` checks revocation and expiry but not `key_flags().sign()`. Subkeys are checked (`:457`).

**Defect.** A signature made directly by a certify-only primary key is accepted. The impact is limited, because the holder of the primary key can issue a signing subkey anyway.

**Reproduction.** `certify_only_primary_key_cannot_sign` fails. GnuPG itself refuses to make such a signature, so the test crafts it with rPGP.

**Remediation.** Require the signing flag in the latest valid primary self-signature.

### R-06 (LOW): the signature expiration time subpacket is ignored

- **Location:** `src/openpgp.rs:363-375`.

**Defect.** A data signature whose (critical) Signature Expiration Time has passed still verifies. This matters for detached signatures over RPM headers, InRelease, repomd and inventories.

**Reproduction.** `expired_data_signature_is_rejected` fails. The fixture is a GnuPG signature with `--default-sig-expire 1d`, verified at now + 3 days.

**Remediation.** Reject the signature when `created + signature_expiration_time < now`.

### R-07 (LOW): no minimum public-key strength; the documentation claims RSA ≥ 2048

- **Location:** `src/openpgp.rs:257-312` and `docs/OPERATIONS.md:112`.

**Defect.** A trusted RSA-1024 certificate (or DSA) is accepted for package and metadata verification. S-042 says to "only advertise algorithms … proven".

**Reproduction.** `rsa_1024_signer_is_rejected` fails, returning signer `7E32FF79…`.

**Remediation.** Enforce RSA ≥ 2048, reject DSA and ElGamal, or reject at `add_certs`. Align the documentation.

### R-08 (LOW): receiving-side activation has no anti-rollback or freshness check

- **Requirement:** S-100 (replay or stale content). S-063.
- **Location:** `src/manager/export.rs:278-290`.

**Defect.** Any validly signed bundle can replace a newer active one. This includes RPM bundles, which have no expiry, and APT bundles that are past `Valid-Until`, because `verify_tree` does not check APT `Valid-Until`. Whoever controls the transfer medium can therefore roll back an offline mirror.

**Reproduction.** `activation_rejects_older_publication_than_active` fails.

**Remediation.**
- Refuse `inventory.revision` ≤ the active revision unless the operator passes an explicit `--allow-older` flag.
- Reject expired APT and generic metadata at activation.

### R-09 (LOW): rapid successive activation fails with `EACCES` for the unprivileged operator

- **Location:** `src/manager/export.rs:327` (files are created 0444) and `:398`. `src/manager/publish.rs:286-301` (`monotonic_mtime` opens the file for writing).

**Defect.** If the new entrypoint's mtime is not newer than the active one, for example when two activations happen within the same second, activation aborts with `io_error: open: permission denied`. Root is unaffected. The failure is closed, but it leaves the operator confused.

**Reproduction.** `successive_activations_succeed` fails.

**Remediation.** Set the mtime before the final chmod, or use `utimensat` on the path. Both work for owner-read-only files.

### R-10 (LOW): `limits.idle_timeout_secs` is documented but never used

- **Location:** `src/limits.rs:43` (no other reference in `src/`).

**Defect.** Idle keep-alive connections are actually closed by hyper's header-read timeout (10 s measured, `slow-clients.jsonl`). The configured 30 s value is a no-op. Operators cannot tune it, and the documentation is inaccurate.

**Remediation.** Wire the limit up, or remove it and document the effective behaviour.

### R-11 (MEDIUM, blocking): the RUSTSEC-2023-0071 exception rests on a false premise, because RSA private-key signing is reachable and unblinded

- **Requirement:** S-142 / G19 (vulnerability policy, with justified exceptions). S-101.
- **Location:**
  - `deny.toml:20-23`: "Santa performs only RSA public-key verification; its signing keys are Ed25519".
  - `src/openpgp.rs:45,80` (`KeyProfile::Rsa4096`).
  - `src/cli.rs:346,575` (`santa key generate --profile rsa4096` works on the RC binary).
  - `src/openpgp.rs:108-118` and `src/manager/mod.rs:193-213` (any algorithm is accepted from `keys_dir`).

**Defect.** `pgp` 0.22.1 signs RSA through `SigningKey::sign_prehash` (`src/crypto/rsa.rs:208-214`). That calls `rsa` 0.9.10's `sign::<DummyRng>(None, …)` (`pkcs1v15/signing_key.rs:119-120`), so `rsa_decrypt` runs without blinding (`algorithms/rsa.rs:49`). This is the exact condition the advisory warns about.

Signing can be triggered remotely by any publisher, through publish, refresh and export. Exploitability over a network was not measured.

RUSTSEC-2026-0387 (crypto-bigint) has a similar weakness. Its justification ("never performs secret ops on NIST/448") holds only because no ECDSA or Ed448 key is generated; imported keys of those types are not rejected.

**Remediation (minimal).** Restrict repository signing keys to the proven and advertised profile, v4 Ed25519 (D-06), at generation and at load. Remove `--profile rsa4096` or put it behind an explicit owner decision. Then correct both justifications.

The alternative is an explicit, accurate owner acceptance of the risk.

### R-12 (MEDIUM, blocking for G20): release provenance cannot be verified by machine, and the release build is not from a clean checkout

- **Requirement:** S-142 ("signed release evidence", reproducibility by independent build from pinned inputs). S-100 (verified build and release provenance). G20 ("signed checksums/provenance").
- **Location:** `scripts/build-release.sh` (mounts the working tree, including untracked files; reuses the persistent `santa-target-$arch` volume). `scripts/sbom.py` (the santa package has `downloadLocation: NOASSERTION` and no VCS reference or commit). `santa --version` prints only `0.1.0-rc.1`.

**Defect.**
- The link between binary and commit exists only in prose (`ACCEPTANCE.md`, `reproducibility.txt`).
- The "two independent clean checkouts" procedure is not scripted.
- The SBOM over-reports 3 crates that are unified only in `cargo metadata` (`indexmap`, `equivalent`, `toml_writer`), lists proc-macros as runtime dependencies, and has no checksums for the SQLite and ring C entries.

**Remediation.**
- Build from `git archive <commit>` into a fresh volume.
- Embed the commit in `--version`, for example through a `SOURCE_DATE_EPOCH`/commit environment variable, without breaking reproducibility.
- Record the commit and source-tarball digest in the SBOM and in a signed provenance statement.
- Script the double build and diff it in CI.

### R-13 (LOW): CI cannot reproduce all mandatory G19 steps independently

- **Location:** `.github/workflows/ci.yml`.

**Gaps:**
- No `cargo audit` step. The audit ignores used for the ACCEPTANCE claim are not recorded in the repository: there is no `.cargo/audit.toml`.
- No reproducibility double build.
- No signing or provenance step.
- Actions and images are pinned by tag, not commit SHA (`actions/checkout@v4`, `upload-artifact@v4`, `download-artifact@v4`, gitleaks `:v8.28.0`, `busybox:musl`).
- The nightly toolchain is unpinned.
- gitleaks scans a depth-1 checkout, not the full history.
- `docs/evidence/rc/unsafe-inventory.txt` flags "santa [C/asm]" because of a `fuzz/target` artifact, and its generator script is not in the repository.
- The workflow has never run (O-07).

`permissions: contents: read` and the absence of `pull_request_target` are good.

**Remediation.** Add the missing steps, pin by SHA, use `fetch-depth: 0` for the secret scan, and commit the inventory script.

### R-14 (LOW, blocking for G19): `oversized_upload_gets_structured_error` is non-deterministic

- **Location:** `tests/e2e.rs:853-875`. `src/api.rs:598-612` (`drain` stops after `max_artifact_bytes` and the connection closes). The CLI upload path in `src/client.rs` reports the body-write error instead of reading the early response.

**Defect.** In 4 of 20 isolated runs, plus 1 full-suite run, the CLI exited with 5 ("error writing a body to connection") instead of 2/`413 artifact_too_large` (`docs/evidence/review/e2e-flake.log`). This breaks the S-090 stable exit codes and makes the mandatory test gate unreliable.

**Remediation.** In the CLI, when a body write fails, still poll for and report the response. Optionally, on the server, respond and half-close before draining when the declared length is already over the limit.

### R-15 (LOW, test gap): native-client negative tests do not assert the rejection reason

- **Requirement:** S-141 ("Negative tests must fail for the intended reason").
- **Location:** `tests/clients/client-apt.sh:13-17` and `tests/clients/client-rpm.sh:10-14`. `expect_fail` passes on *any* failure; the reason is only printed.

**Defect.** I checked all 80 recorded rejections in `docs/evidence/rc/matrix-*.log`, and each shows an intended security reason: Hash Sum mismatch, BADSIG, NO_PUBKEY/Missing key, "is expired", "checksum doesn't match", Bad GPG/PGP signature, NOKEY, GPG check FAILED. The historical evidence is therefore valid, but the harness would not detect a regression in which a test fails for an unrelated reason.

**Remediation.** Make `expect_fail` require one of the expected reason patterns for each case.

### R-16 (LOW, test gap): fuzzing depth

- **Location:** `fuzz/`, `.gitignore`, `ci.yml:28-38`.

**Gaps:**
- The corpora are untracked, and CI starts from an empty corpus for 60 s.
- No reference-tool fixtures are seeded.
- `rpm_parse` cannot reach the code after signature verification (dependency, file and changelog extraction, `validate_xml_text`), or the RPM-MD and APT emitters, because the fuzzer cannot forge a trusted signature.
- `fuzz/coverage` is not ignored.

**Remediation:**
- Commit a minimized seed corpus that includes `tests/fixtures`.
- Add a target that runs the metadata extraction and emission on parsed headers, behind a test-only entry point that skips signature checks.

### R-17 (INFORMATIONAL): `openat2` and fallback modes differ for in-tree symlinks into dot directories

- **Location:** `src/serve.rs:133-181`.

**Behaviour.** With `RESOLVE_BENEATH`, a symlink inside the published root that points into `.staging` is served (200). The fallback refuses it (404). Both outcomes are in `serve-probe-*.jsonl`.

Only the management identity can create such a link, and Santa itself never does, so this is not exploitable from outside. It does mean the module's claim that "dot-segments are never addressable" holds only for request paths.

**Remediation.** After `openat2`, reject the file if the resolved path (via `/proc/self/fd` or an fstat inode comparison) contains a dot component. Alternatively, document the behaviour.

### R-18 (LOW): `trusted_keys_dir` ownership and mode are not validated at startup

- **Requirement:** S-013 ("Startup validates directories, permissions, … configured keys").
- **Location:** `src/manager/mod.rs:153-191`: `keys_dir`, `private_root` and `published_root` are checked by `check_dir_security`, but `trusted_keys_dir` is not.

**Defect.** If the directory is group-writable or owned by another user, an RPM trust anchor can be injected without the operator noticing.

**Remediation.** Require the directory to be root- or manage-owned and not writable by group or others, and apply the same rule to the `*.asc` files in it.

### R-19 (INFORMATIONAL): RPM signer attribution and unauthenticated signature-header fields

- **Location:** `src/backend/rpm.rs:552-578` and `:723-726`.

**Behaviour:**
- The recorded signer is the *first* key in the global trust set that verifies. An RPM that carries several signatures can therefore be refused for a repository that trusts only the second signer. This fails closed.
- The archive size used in metadata comes from the unauthenticated signature header. A third party can alter it without breaking verification. The impact is cosmetic only.

### R-20 (INFORMATIONAL): canonical-text (0x01) signatures are accepted for detached data

- **Location:** `src/openpgp.rs:258`.

**Behaviour.** Santa produces only binary signatures. The generic verifier also requires the canonical byte form (`generic.rs` `to_bytes() != bytes`), and RPM header signatures are binary in practice. Accepting text-mode signatures would weaken exact-byte semantics only for text signatures made by a trusted key.

**Recommendation.** Accept only `Binary` signatures for detached data.

### R-21 (INFORMATIONAL): evidence traceability and deployment details

- `isolation.log`, `diskfull.log`, `static-export.log`, `aarch64-smoke.log` and `rc-evidence.log` do not record the hash of the binary under test (the matrix logs do).
- The arm64 matrix logs do not self-label emulation; the label exists only in `ACCEPTANCE.md`.
- The systemd sandbox is validated only offline (disclosed).
- `santa-manage.service` uses `RuntimeDirectory=santa`, which systemd creates as `santa-manage:santa-manage`. The README provisions `/run/santa` as group `santa-admin` (2750). Under systemd, members of `santa-admin` therefore cannot reach the socket unless the group is fixed.

## 6. Severity and blocking classification

| ID | Title | Severity | Release-blocking | Gate |
|---|---|---|---|---|
| R-01 | Activation deletes superseded generation | MEDIUM | **Yes** (S-062 MUST-level retention) | G09 |
| R-02 | Package-signing trust withdrawal not enforced | MEDIUM | **Yes** (S-101) | G06/G15 |
| R-03 | Reader can deny all management | MEDIUM | **Yes** (material availability vulnerability) | G11/G14 |
| R-04 | Anonymous slow-read exhaustion | MEDIUM | **Yes, unless owner-accepted** | G13/G14 |
| R-11 | Marvin exception false; unblinded RSA signing reachable | MEDIUM | **Yes** (vulnerability policy) | G19 |
| R-12 | Release provenance not machine-verifiable | MEDIUM | **Yes** (G20) | G20 |
| R-14 | Flaky mandatory test | LOW | **Yes** (G19 tests must pass reproducibly) | G12/G19 |
| R-05 | Primary key flags not checked | LOW | No (fix recommended) | G15 |
| R-06 | Signature expiration ignored | LOW | No (fix recommended) | G15 |
| R-07 | No minimum key strength; doc mismatch | LOW | No (fix or doc correction recommended) | G15 |
| R-08 | Activation replay/rollback | LOW | No | G09 |
| R-09 | Successive activation EACCES | LOW | No | G09 |
| R-10 | Dead `idle_timeout_secs` | LOW | No | G13 |
| R-13 | CI gaps | LOW | No (but required to claim CI reproduction) | G19 |
| R-15 | Negative-test reason not asserted | LOW | No | G17 |
| R-16 | Fuzz depth | LOW | No | G14 |
| R-18 | `trusted_keys_dir` not validated | LOW | No | G15 |
| R-17 | Containment mode inconsistency | INFO | No | G13 |
| R-19 | RPM signer attribution | INFO | No | G06 |
| R-20 | Text-mode signatures | INFO | No | G07 |
| R-21 | Evidence traceability, unit details | INFO | No | G15/G17 |

Totals: MEDIUM 6, LOW 10, INFORMATIONAL 5.

## 7. Independently reproduced security properties (positive results)

- **RPM verification** (code plus the existing fixture tests, re-run):
  - The signature covers the exact stored header bytes.
  - The SHA-256 header digest is required.
  - The payload digest covers every byte after the header up to EOF, so appended data is rejected.
  - Unsigned, untrusted and out-of-repository-trust RPMs are rejected.
  - Header changes with a recomputed digest are rejected.
  - Payloads are never decompressed or executed.
  - Published RPM bytes are identical to the inputs (`independent-signature-verification.log`).
- **Parser bounds:** RPM header parsing is bounded (entry count ≤ 65535, size ≤ 32 MiB, overlap work budget, checked arithmetic). DEB control decompression is bounded for gzip, xz and zstd. Control-field injection into `Packages` is prevented: continuation lines and blank lines are handled, and computed fields are dropped case-insensitively.
- **Third-party verification:** Santa's APT `InRelease`/`Release.gpg`, RPM `repomd.xml.asc` and generic `manifest.json.asc` verify with GnuPG `gpgv` 2.4.4. A one-byte change to `repomd.xml` is rejected, and the `Release` → `Packages` → pool SHA-256 chain checks out.
- **Serving containment:** traversal, encoded and ambiguous paths, dot paths, and absolute and relative symlink escapes are refused in both containment modes on the RC binary. No write methods are accepted (405). `/healthz` is minimal.
- **mTLS:** a foreign CA or a missing certificate fails the handshake. An unmapped certificate gets 403 `unknown_identity`, and authorization denials are audited. The scope matrix in §4.1 holds.
- **Supply chain:**
  - `cargo deny` passes; it fails without the three ignores, which is expected.
  - Licenses are permissive.
  - C code is limited to SQLite and ring.
  - `unsafe_code = "forbid"` is set for the santa crate.
  - No secrets were found in any of the 214 blobs in history or in the working tree. All committed `.asc` files are public-only.
  - The `.gitleaksignore` entries are line-scoped to a public fingerprint. The two commit-scoped entries are the narrow form; the third is file:rule:line.
  - The curve25519-dalek exception (RUSTSEC-2026-0620) is accurate: the AVX-512 backend is only selected with `cfg(nightly)`.
- **Release artifacts:** `dist/SHA256SUMS` matches the binaries and ACCEPTANCE §RC, and `SHA256SUMS.asc` verifies with `gpgv` against the RC test key.

## 8. Tests performed

| # | Test | Target | Result |
|---|---|---|---|
| 1 | `cargo test --locked --features fault-injection` (full) | source | Pass, except the e2e flake (R-14). One run failed |
| 2 | e2e `oversized_upload…` × 20 | source | 16 pass, 4 fail |
| 3 | `cargo clippy … -D warnings`, `cargo fmt --check` | source + review tests | Pass |
| 4 | `tests/review_v010.rs --include-ignored` | source | 1 control passes; 7 findings reproduced (R-01, R-02, R-05, R-06, R-07, R-08, R-09) |
| 5 | Serve containment probes, `openat2` mode (20 paths, 6 methods) | RC binary | Pass (see R-17) |
| 6 | Serve containment probes, forced fallback (seccomp ENOSYS) | RC binary | Pass |
| 7 | Slow-read exhaustion, idle keep-alive | RC binary | R-04 confirmed; idle connections closed at 10 s (R-10) |
| 8 | mTLS permission matrix (5 identities × 15 operations) | RC binary | Authorization as specified |
| 9 | Unauthenticated holders vs local socket | RC binary | Delay 7–8.5 s, no lockout |
| 10 | Reader slow-body vs local socket | RC binary | Lockout ≥ 60 s (R-03) |
| 11 | Independent `gpgv` verification and tamper control | RC binary output | Pass |
| 12 | `cargo deny`, `cargo audit` (with and without ignores), advisory reachability | lockfile, crate source | R-11 |
| 13 | Secret scan (history and working tree), `.gitleaksignore` audit | repository | Clean |
| 14 | Seeded fuzzing, `rpm_parse` and `deb_parse`, 300 s each | source | See §8.7 |

### 8.7 Seeded fuzzing

Both targets ran under `cargo +nightly fuzz run -O` with seed 7 for 300 s each. The corpora were seeded with the reference-tool fixtures (12 RPM and 11 DEB files) and kept outside the repository.

| Target | Executions | Coverage | Final corpus |
|---|---|---|---|
| `rpm_parse` | 3.3 M | 4135 | 390 |
| `deb_parse` | 5.3 M | 4061 | 1405 |

Neither run produced a crash, leak, timeout or OOM. Seeding raised `rpm_parse` coverage from the 3300 the unseeded 60 s RC smoke reached, which supports R-16. Post-verification RPM metadata extraction remains unreachable by this target. Log: `docs/evidence/review/fuzz-seeded.log`.

## 9. Dependency advisory assessment

| Advisory | Crate path | Implementer justification | Independent assessment |
|---|---|---|---|
| RUSTSEC-2023-0071 (Marvin, RSA timing) | `rsa 0.9.10 ← pgp 0.22.1` | "verification only; signing keys are Ed25519" | **Incorrect.** RSA-4096 signing keys can be generated (`--profile rsa4096`) and loaded; `pgp` signs RSA without blinding (`DummyRng`, `rng = None`). Signing is reachable through publisher-triggered publish, refresh and export. Exception not acceptable as justified (R-11) |
| RUSTSEC-2026-0387 (crypto-bigint) | `crypto-bigint 0.5.5 ← elliptic-curve / cx448 ← pgp` | "never performs secret ops on NIST/448" | **Conditionally true.** True for generated keys, but imported ECDSA, Ed448 or X448 secret keys are not rejected. Becomes accurate once R-11's key-profile restriction is in place |
| RUSTSEC-2026-0620 (curve25519-dalek AVX-512) | `curve25519-dalek 4.1.3 ← ed25519-dalek / x25519-dalek ← pgp` | "AVX-512 backend only with nightly" | **Accurate.** The backend is gated by `cfg(nightly)` from its build script; release builds use stable 1.94.0 |

No other advisories, unmaintained crates or yanked crates were reported (advisory DB as of 2026-12-14). The audit ignores are not recorded in the repository (R-13).

## 10. Acceptance gate assessment (G00–G20)

| Gate | Implementer status | Independent assessment |
|---|---|---|
| G00 | PASS | Agree |
| G01–G02 | PASS (spike) | Agree; correctly labeled as Phase-0 spike, not as RC evidence |
| G03 | PASS (aarch64 emulated, labeled) | Agree (S-130 allows emulated aarch64 server execution with a documented method) |
| G04 | PASS | Agree |
| G05 | PASS | Agree for amd64. The arm64 install is emulated and correctly deferred to G17 |
| G06 | PASS | **Conditional.** Import-time verification is correct; trust lifecycle fails (R-02) |
| G07 | PASS | Agree; exact-byte manifest signatures independently verified (`gpgv`). R-06 and R-20 are hardening items |
| G08 | PASS | Agree |
| G09 | PASS | **FAIL on the receiving side**: R-01 (retention). R-08 and R-09 are secondary |
| G10 | PASS | Agree (GC revalidation and the reference set reviewed; backup uses the SQLite backup API) |
| G11 | PASS | **FAIL**: R-03 (reader-induced management denial) |
| G12 | PASS | **Conditional**: R-14 (non-deterministic exit code) |
| G13 | PASS | **FAIL unless the owner accepts R-04**; R-10 |
| G14 | PASS | **Conditional**: R-03 and R-04 are open authorization and traversal-adjacent availability issues; R-16 |
| G15 | PASS (identity separation) | Identity separation agreed. R-02, R-05 to R-07 and R-18 open; systemd sandbox not exercised booted |
| G16 | PASS | Agree |
| G17 | BLOCKED | Agree. Requires an owner decision on emulated arm64 (O-09) and RHEL/SLES labeling (O-06). Recorded negative reasons verified (R-15) |
| G18 | PASS | Agree. Measurements are recorded with method; not re-measured |
| G19 | BLOCKED | **Remains BLOCKED.** The independent review is now performed, but mandatory findings are open: R-01 to R-04, R-11, R-14. CI has not run (R-13) |
| G20 | BLOCKED | Remains BLOCKED: R-12, the production signing identity (O-03) and publication authorization (O-08) |

Owner-controlled exceptions (O-06, O-09, R-04 risk acceptance) are **not** approved by this review.

## 11. Release recommendation

**Not ready for release.**

To close G19:

1. Fix R-01, R-02, R-03, R-11 and R-14. For R-04, either fix it or obtain a recorded owner risk acceptance. Each fix must keep the review tests and make them pass once their `#[ignore]` is removed.
2. Correct the `deny.toml` justifications after R-11. Record the `cargo audit` ignores in the repository.
3. Re-run the full gate set on a rebuilt candidate (rc.2) from a clean checkout: `cargo test` (several consecutive green runs), clippy, fmt, rustdoc, deny, audit, the client matrix, `isolation.sh`, `diskfull.sh`, the static export and the aarch64 smoke.
4. Have an independent reviewer re-verify the fixes against the new commit. Only then may `ACCEPTANCE.md` record G19 as PASS.
5. Recommended before release, not blocking: R-05, R-06, R-07, R-08, R-09, R-10, R-13, R-15, R-16 and R-18.

To close G20, the following are also needed:
- R-12 provenance.
- Owner decisions O-03 (production signing identity), O-04 (security contact), O-06, O-07 (CI execution) and O-08 (publication), and O-09 (the arm64 evidence disposition, which G17 needs).
