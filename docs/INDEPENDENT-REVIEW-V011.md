# Santa v0.1.1 — independent security, packaging and release-readiness review

Gate G19 (SANTA-SPEC-01 §18.9). Review date 2026-12-16. Reviewer: an
independent review session, separate from the implementing session, with
its own fresh clone, its own downloads of every artifact and tool, and its
own test harnesses. The privileged package scripts additionally received a
separate unanchored read by a second reviewer agent; every finding taken
from that read was reproduced or confirmed in code by this reviewer before
inclusion. Raw evidence: `docs/evidence/review-v011/` (index in its
`README.md`). Historical reviews and evidence are unchanged.

> **Status update (re-verification of `v0.1.1-rc.2`, §16):** the
> remediation candidate
> `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`
> resolves NF-1 to NF-14. **G19: PASS for `5a4f0f6`**; P02 PASS. G20, K01
> and K03 remain BLOCKED on O-17/O-18 and the authorized production run.
> Sections 1–15 below are the unchanged review of rc.1 (`d81b2d1`, G19
> FAIL).

## 1. Reviewed identities

| Item | Value | How verified |
|---|---|---|
| Repository | `https://github.com/godspeed-you/santa`, object format SHA-256 | fresh clone, `git rev-parse --show-object-format` |
| Candidate `v0.1.1-rc.1` | commit `d81b2d1ed9c56207d35a36e6f38f34364055cd542c17b3e59f3d14d55aff5293`, tree `c0a9f7d39ad186edfb49702cc8652dfb0c08243e92ef78bcd0d31a3d8344dddf` | fresh clone; embedded in the binary (`santa --version`, empty root filesystem) |
| Branch head at review start | `implementation-v011` = `3e5175b58bec72f44120cfbd4e5774982ea951de0bfb4af715de4ba230312261` | `git ls-remote`; `git diff d81b2d1 3e5175b -- src build.rs Cargo.toml Cargo.lock scripts packaging .github tests` is empty (documentation and evidence only) |
| Baseline | `main` = `9355c29bfc4dd6344b980e9fa1332d522c50e3495da3ecb89454a800621be34f`; tag `v0.1.0` object `150288980ea70801bcbfd64dca3a0d081d049264e9a96a492471469cf36649d5` → `b3722e974b86abd4bb1730127ca88c7440919acb0de427c61f3d5b981d6fea37` | `git ls-remote`; `git diff b3722e9 9355c29 -- src Cargo.lock` empty |
| Production delta | `src/serve.rs`, `src/cli.rs`, `src/util.rs`, `src/faults.rs`, `src/manager/publish.rs`, `src/manager/export.rs`, version bump in `Cargo.toml`/`Cargo.lock`; no new dependency | `git diff 9355c29 d81b2d1 -- src build.rs Cargo.toml Cargo.lock` read in full |
| Hosted CI on the candidate | run `49784098892`, `ci.yml`, push, `implementation-v011`, head `d81b2d1…`, 25/25 jobs success | GitHub API |
| Hosted CI on the branch head | run `49790405136`, `ci.yml`, push, head `3e5175b…`, 25/25 success | GitHub API |
| Candidate release run | run `49784098851`, `release.yml`, push, head `d81b2d1…`, success; `sign-release`, `publish`, `verify-published` **skipped** | GitHub API, job list |

Installable artifacts (downloaded from run 49784098851, artifact
`release-candidate-signed`; equal to the expected values of the review
order and to this reviewer's own rebuild):

| File | SHA-256 |
|---|---|
| `santa-0.1.1-x86_64-linux-musl` | `dbd6c262b38823b8766d2c0939ba75cc595c710da415ae5a5eacc60a755f3eaf` |
| `santa-0.1.1-aarch64-linux-musl` | `73b6d7e7f7c7b493be894b4066e8faa4e20ba15c716dd58fb726b4a0d391404b` |
| `santa_0.1.1_amd64.deb` | `0837143e2f4d67d2a542d0ef4df775304d916dd91a80996ff99b9b833a1658dc` |
| `santa_0.1.1_arm64.deb` | `a02dcc50413ab5a5a556d91d1418f0e76c756d4bc1cda9dcc9f765f9fc7c5975` |
| `santa-0.1.1-1.x86_64.rpm` | `6ac7f23872f4f61e8c9bcd87e20901c078b64902f6af43ef5bddd12be3e9be0d` |
| `santa-0.1.1-1.aarch64.rpm` | `45ae26e35a2546e678ccdcade7ceb3d1274dbe9ed36177441e1cb86222a0589d` |

Reviewer tools: cosign v3.1.6 (downloaded, SHA-256 `318a99ad…94c6` as
pinned, its own Sigstore signature verified), gitleaks 8.28.0 (release
checksum verified) and the pinned gitleaks image, Rust 1.94.0,
nightly-2026-12-01 for fuzzing, Python 3.14.4, Docker 29.10.2. Host:
Ubuntu 26.04.1, Linux 7.0.0-44, x86_64, 8 vCPU, no KVM.

## 2. Executive summary

The F-1 vulnerability is real, independently reproduced on the published
v0.1.0 binary, and **remediated** in the candidate. The new descriptor-based
walk served zero outside bytes in every concurrent-swap probe, including
three new swap patterns under which v0.1.0 leaks. A differential test
against the kernel's `openat2(RESOLVE_BENEATH)` over 180,000 lookups found
no lookup in which the walk opened something the kernel refuses.

The review found one aggravating fact about F-1 that the implementation
record missed. The documented systemd unit sets `RestrictSUIDSGID=yes`,
and that setting makes `openat2` unavailable to the service. Every v0.1.0
deployment that used the documented unit therefore ran the vulnerable
fallback. The published v0.1.0 binary under that hardening served the
synthetic outside file in 1,125 of 12,000 requests. v0.1.1 under the same
hardening served none. The same setting puts v0.1.1's packaged service on
the userspace walk as well (NF-4).

All five maintenance fixes (RP-01, RP-03, MB-1, MB-2, MB-3) are correct.
The reproducible build is confirmed byte for byte by an independent rebuild.
Keyless verification works online and offline, rejects candidate signatures
under the production policy and rejects a real GitHub Actions signature
from another repository. Package lifecycle, adoption and conflict handling
pass on four distributions.

**One release-blocking implementation defect remains:** NF-1. The root-run
maintainer scripts reuse an existing `santa-serve` group without
validating it. Neither the `santa-serve` group nor supplementary groups are
checked, and uid uniqueness is checked only between the two Santa accounts. The reviewer
reproduced a pre-existing `santa-serve` group with gid 0 being accepted
silently on Debian 13 and AlmaLinux 9. Under booted systemd the serving
service then ran with gid 0. This violates the §18.5 MUST: "reuse an existing
account only if its identity and permissions meet the intended security
boundary; fail safely on conflicting configuration".

**G19: FAIL for `d81b2d1`.** The candidate cannot proceed directly to the
production release workflow. It needs a small packaging remediation
(`v0.1.1-rc.2`) and a targeted re-verification of that delta. NF-3, NF-4 and
NF-5 should be corrected in the same candidate. The external prerequisites
are separate from this verdict: O-17 is verified **open**, and K01, K03 and
G20 stay BLOCKED until the authorized production path runs.

## 3. Scope and limitations

In scope: the complete production-code delta, packaging (`packaging/**`),
release and CI workflows, release tooling (`scripts/**`), the tests and
evidence named in the handoff, and the documents of the review order.

Limitations:

* **Independence.** The reviewer is an AI agent session of the same kind
  as the implementing agent, operated by the same owner on the same host.
  It used none of the implementer's caches, builds or tool copies. Whether
  this satisfies the owner's notion of an independent reviewer is owner
  decision O-21.
* **No KVM** on the review host. Booted-systemd checks ran in disposable
  privileged containers with systemd as PID 1: Ubuntu 24.04 with systemd
  255, and AlmaLinux 9 with systemd 252. These supplement the hosted VM
  evidence; they are not a VM proof. The hosted runner VMs and the AlmaLinux
  9.9 KVM VM evidence was read from the hosted logs (KVM acceleration
  confirmed in the log: `/dev/kvm`, "accel KVM").
* **No native arm64 hardware** for the reviewer. The native arm64 evidence
  is hosted only. It runs on GitHub `ubuntu-24.04-arm` runners, and the job
  logs show `uname -m` = `aarch64` with servers and clients labelled
  native. No arm64 result in this review is emulated.
* Performance (G18) was not re-measured beyond binary size and the RSS
  observed during probes.
* Repository settings were read through the API only; nothing was
  configured.

## 4. F-1 — vulnerability and remediation

### 4.1 Reproduction on the published v0.1.0 binary

Binary `santa-0.1.0-x86_64-linux-musl` (`45091f52…cb881`) was downloaded
from the v0.1.0 release. Its `SHA256SUMS` was verified against the OpenPGP
signature of key `7C1903E97925328AB47F5E1CA2CF5A981D6725B6` (good) and the
digests checked. Only synthetic files were used.

| Probe | v0.1.0 `openat2` mode | v0.1.0 fallback | v0.1.1 `openat2` | v0.1.1 fallback (walk) |
|---|---|---|---|---|
| `tests/serve-containment-modes.sh` (dir ↔ outside-symlink swap, 8 clients + 4 renamers) | 0 outside of 16,000 | **89 outside** of 16,000 | 0 of 40,000 | 0 of 40,000 |
| Reviewer V1: top-level `generic` swapped with an outside symlink | 0 | **722** | 0 | 0 |
| Reviewer V2: relative in-tree link atomically replaced by `../../outside/…` | 0 | 0 | 0 | 0 |
| Reviewer V3: deeper component `generic/a/b` swapped | 0 | **1,856** | 0 | 0 |
| Reviewer V4: dir swapped with a `../..` link | 0 | **60** | 0 | 0 |
| Packaged-unit hardening under booted systemd (`RestrictSUIDSGID=yes` …), static C renamer | — | **1,125** of 12,000 (`canonical-fallback`) | — | 0 of 12,000 (`beneath-walk-fallback`) |

Evidence: `m04-containment-v010-binary.log`, `m04-containment-v011-candidate.log`,
`f1-reviewer-swap-variants-v010-control.log`, `f1-reviewer-swap-variants-v011.log`,
`f1-v010-under-systemd-unit-hardening.log`, `f1-v011-under-systemd-unit-hardening.log`.
Resource checks: RSS ≈ 4 MiB and descriptors at baseline (11) after every
probe, in both modes.

### 4.2 Prerequisites and impact (v0.1.0)

* **Mode.** Only the fallback is affected. `openat2` mode served no outside
  byte in any probe. The fallback is selected when `openat2` fails at
  startup. That happens on kernels < 5.6, under seccomp filters that refuse
  it, and under qemu-user. It **also happens under the documented systemd unit**
  because `RestrictSUIDSGID=yes` makes systemd refuse `openat2` (systemd
  cannot inspect its flag structure). Bisected property by property on
  systemd 255 and 252 (`p03-reviewer-containment-mode-per-property.log`,
  `p03-reviewer-restrictsuidsgid-almalinux9.log`). The fallback therefore
  was the normal mode of v0.1.0 deployments that followed `OPERATIONS.md`
  with systemd.
* **Actor.** Someone must create and rename entries inside the published
  tree concurrently with requests. `santa serve` refuses a root writable by
  its own identity, so this is a different identity: the management
  identity (owner of the published tree), root, or a mis-provisioned
  layout. Anonymous clients cannot trigger it alone.
* **Impact.** An anonymous HTTP client receives the contents of files
  readable by the serving identity outside the published tree. Typical
  targets are the serving TLS private key (impersonation of the HTTPS
  endpoint) and configuration or system files readable by that identity.
  Integrity is unaffected: repository metadata and packages stay protected
  by their OpenPGP signatures, and serving remains read-only. The
  management identity already controls the repository content. The
  incremental gain is reading what only the serving identity may read.
  This breaks the role-separation boundary of §8 and §11.
* **Assessment (no CVSS, per owner instruction): MEDIUM.** The precondition
  is local and privileged (management or root), the exposure is
  confidentiality of serving-readable files to remote anonymous clients, and
  the affected mode is the documented default under systemd.

### 4.3 Remediation review (`open_walk`, `open_contained`)

Code read in full (`src/serve.rs` at the candidate):

* Every component is opened relative to a directory descriptor the walk
  already holds. Intermediate components use `O_PATH | O_NOFOLLOW`; the
  object type comes from `fstat` on that descriptor, so the decision
  concerns exactly the object opened. Symbolic links are read with
  `readlinkat(fd, "")` from the opened link (intermediate) or by name from
  the held parent (final, after `ELOOP` from `O_NOFOLLOW`). A swap between
  those calls yields either another link (processed by the walk) or
  `EINVAL` (404).
* Link targets are expanded lexically into the pending components. Absolute
  targets fail with `EXDEV`. `..` pops the walk's own stack and fails at
  the root. Neither a link nor `..` can reach the root's parent or a held
  directory's new location. Magic links are never followed: a
  `/proc/…/fd/N` link read as a string is either absolute (refused) or a
  relative name. That matches `RESOLVE_NO_MAGICLINKS`.
* The final component is opened `O_RDONLY | O_NOFOLLOW | O_NONBLOCK |
  O_NOCTTY | O_CLOEXEC`. `respond` then requires a regular file, so FIFOs,
  devices and directories answer 404.
* Bounds: 40 links, 4,096 steps, request paths ≤ 64 segments
  (`safe_path`). Memory is bounded (pending components ≤ 40 link targets).
  Descriptors are `OwnedFd` values released on every return path; probes
  showed descriptors at baseline after 40,000 requests.
* R-17 (dot components) is evaluated on the walk's resolved names, which
  include expanded link targets. A link into `.staging` is refused.
* The startup probe still selects the fallback only when `openat2` fails;
  exhausted `EAGAIN` retries keep the `openat2` mode (MB-2). A request-time
  `openat2` failure answers 404 or 503 and never switches to the walk:
  `st.beneath` is fixed at startup.
* Differential test (reviewer, in a scratch copy of the crate): 3,000
  random trees with directories, files and links (relative, absolute,
  `..`, chains, loops), 180,000 lookups. Walk-only successes: **0**.
  Different objects: **0**. Kernel-only successes: 1,339, all of them
  directories, which `santa serve` answers 404 either way
  (`f1-reviewer-differential-walk-vs-openat2.log`, source
  `reviewer-tests/reviewer_differential.rs`).

**Residual deviation (NF-5, LOW).** The walk keeps no equivalent of the
kernel's completion check (`path_is_under` in `complete_walk`). Suppose a
directory the walk already holds is moved out of the published root before
the final open. The lookup then continues inside that directory at its new
location. Reviewer probe: `generic/mv` is moved out, a file is placed into
it while it is outside, and both are moved back. The `openat2` mode served
that file 0 times; the walk served it **3,974** times
(`f1-reviewer-moved-dir-probe.log`). The file never was inside the
published tree. This deviates from the §8 contract ("reject access outside
the publication root") and from the implementation's equivalence claims.
The capability analysis shows no gain for the actor. Only the tree writer
can do it, and only with objects it can rename or link into that directory.
The same writer could place those objects directly into the published
tree, where both modes serve them. Symbolic links inside the moved
directory stay confined by the lexical `..` handling. NF-4 makes the walk
the default mode under systemd, so a fix is recommended in the next
candidate: verify after the final open that the final directory is still
below the root (walk `..` from it with `O_PATH` and compare `(st_dev,
st_ino)` with the root, mirroring the kernel), and add the moved-directory
probe to `tests/serve-containment-modes.sh`.

**Conclusion: F-1 is resolved** for its vulnerability and security impact.
The remediation is independently verified and F-1 does not block the
release. NF-5 is a low-severity contract deviation without a capability
gain.

## 5. Disclosure recommendation

Per the owner's instruction, no CVSS score, CVE or separate advisory is
required. F-1 is documented as a security correction in `CHANGELOG.md` and
`docs/RELEASE-NOTES-V011.md`. This review rewrote both entries: affected
mode including the documented systemd unit, prerequisites, exposure, the
correction, and an explicit recommendation that v0.1.0 users upgrade. The
previous wording ("race-free userspace equivalent of RESOLVE_BENEATH") was
replaced because NF-5 shows it is inaccurate. Exploit mechanics beyond the
level of the existing evidence are not published. Until v0.1.1 is
available, v0.1.0 operators who run `santa serve` under the documented unit
can restore the `openat2` mode with a drop-in `RestrictSUIDSGID=no` for
`santa-serve.service`. The serving unit's filesystem is read-only apart from
its private `/tmp`, and `NoNewPrivileges=yes` stays in force. The owner may
add this interim advice to the release notes.

## 6. Maintenance findings

| ID | Verdict | Independent evidence |
|---|---|---|
| RP-01 | **PASS** | `Sha256Digest::parse` accepts exactly 64 lower-case hex characters, optionally prefixed with `sha256:`, and rejects everything else before any request (CLI exit 2). The request uses the canonical bare digest, so the API path, authorization and output shape are unchanged. `draft add/remove` normalizes to the prefixed form and the server validates it. `maintenance_v011::rp01_*` pass in 5 of 5 suites. |
| RP-03 | **PASS** | One response time is used for `Date` and `Last-Modified`. `Last-Modified` is sent only for content-addressed paths and clamped to `Date`. Mutable entrypoints carry no `Last-Modified` and are validated only by a strong ETag (inode, length, mtime, nanoseconds; published files are never rewritten in place). `If-None-Match` decides alone, `If-Modified-Since` is ignored for mutable paths, and `If-Range` needs a strong tag or the exact date. Rollback serves an earlier generation's file object, and the ETag equals the old representation's: correct for identical bytes. Future mtimes are no longer written (D-11 removed; no remaining caller). Fuzz `http_validators` ran 13.1 M executions in 300 s with its invariants holding. A real client matrix (Debian 13 server; Debian 13, Ubuntu 22.04, AlmaLinux 9 and openSUSE Leap 16 clients) passed the refresh, transition and rollback cases with verification enabled (`m02-client-matrix-debian13-server.log`). INFO NF-14 concerns static exports served by third-party servers. |
| MB-1 | **PASS** | `tests/recovery-trust-selftest.sh`: 5/5 (a real pass with 13 checks, plus unexpected success, wrong reason, failed setup and incomplete run). The CI-identical injected step (`bash -eo pipefail`) exits 1 locally. Hosted run 49784098892: step `mb1_injected` outcome `failure`, asserted by the next step. GitHub shows the step's conclusion as success because of `continue-on-error`, and the assertion step closes that gap. The asserting Rust recovery test stays enabled; the ignored N3-01 demonstration passes with `--include-ignored` and is not used as acceptance evidence. |
| MB-2 | **PASS** | `retry_beneath` makes exactly 32 attempts with identical root, path and flags. Only `EAGAIN` is retried; other errnos return after one attempt. Exhaustion is a distinct error and answers 503, `Cache-Control: no-store`, `Retry-After: 1`, with no validators or paths; HEAD has an empty body. Genuine absence stays 404 and the startup probe keeps `openat2` mode on exhaustion. The fault hook compiles to `None` without `fault-injection`: the release binary contains no fault string and ignores `SANTA_FAULT=serve.openat2_eagain:1000` (`m04-release-binary-fault-inert.log`). Admission policy is unchanged. |
| MB-3 | **PASS** | `scripts/secret-scan.sh history d81b2d1…` scans 79 commits, equal to `git rev-list --count`: no leaks. Without the suppression file the same scan reports 29 hits, all public OpenPGP fingerprints of test keys in historical evidence logs. Each is suppressed by an exact `commit:file:rule:line` fingerprint (inspected). `tests/secret-scan-history.sh` on a SHA-256 fixture: 11/11 (ancestor, merge side branch, evil merge, descendant and unrelated ref excluded, short id, wrong checkout, shallow refused). `--log-opts="-m <id>"` keeps gitleaks off `--all`. The all-refs audit is a separate job. NF-7 notes that publication does not depend on this job. |

## 7. Privileged package scripts

Reviewed in full: `packaging/native/common.sh`, the four DEB scripts, the
RPM spec and scriptlets, and `build-packages.sh`. The scripts extracted from
the built packages match the library byte for byte, prefixed with
`set -e`; the RPM `%` escaping is correct and the interpreter is `/bin/sh`.

Verified correct:

* Every validation failure exits 1 in the main shell. Nothing hides a
  failure in a conditional or a subshell (shellcheck clean apart from
  informational notes).
* An existing user is reused only with uid ≠ 0, a primary gid ≠ 0, a system
  uid and a `nologin`/`false` shell. The two Santa uids must differ,
  `santa-serve` may not be in `santa-admin` and may not share a primary
  group with `santa-manage`.
* State paths are checked with `-L` and as directories before any change.
  `/etc/santa` and `/var/lib/santa` must be root-owned and not group- or
  world-writable. Directories are created one level at a time with `mkdir
  -m` and `chown -h`. The scripts never chmod or chown existing data
  recursively and never delete anything. Validation runs again in
  `postinst`/`%post`.
* No `systemctl enable`, `start` or `restart` exists anywhere. Removal
  stops and disables only on `remove` (DEB) or `$1 = 0` (RPM), so an
  upgrade's old-package scriptlets do not stop services. Without a running
  systemd, every `systemctl` call is skipped.
* The payload is entirely root:root, modes 0644/0755. There are no setuid
  files and no file capabilities. Both units run as non-root identities
  with an empty capability bounding set and `NoNewPrivileges=yes`.

Failure reproduction (`p-pkg-failure-cases.log`): an existing `santa-serve`
account with an interactive shell, or `/var/lib/santa/private` as a
symbolic link, makes `dpkg -i` exit 1 (`install ok not-installed`; preinst
"returned error exit status 1"). The same cases make `rpm -i` exit 1
(`%prein … failed`; not installed). No binary or unit is left behind.
Removing the conflict and retrying installs cleanly. A leftover group
`santa-serve` without a user fails late: DEB postinst exits 9 and leaves
the package half-configured, and RPM `%pre` exits 9. Both leave
`santa-admin` and `santa-manage` behind, and the message claims "nothing
was changed" (NF-2). Recovery works after the group is removed (`dpkg
--configure -a` or a reinstall).

Findings: **NF-1** (MEDIUM, blocking), **NF-2** (LOW), **NF-3** (LOW) and
INFO items in §12.

## 8. Package lifecycle and systemd

* **Lifecycle (independent, x86_64, `--network none`).** Debian 13,
  AlmaLinux 9, openSUSE Leap 16.0 and Ubuntu 24.04 each ran the lifecycle,
  adoption and conflict scenarios: 496 checks, 0 failures
  (`p02-lifecycle-*.log`). The adoption scenario ran the published v0.1.0
  binary with real repository state. Fresh installation created no key, no
  repository and no listener, and enabled or started nothing. Configuration
  overrides, the catalog, CAS objects, publications, keys and trust material
  were preserved through upgrade, removal, purge or erase and reinstall. The
  checks compare digests over all files and the served manifest. The
  upgrade test packages `0.1.1~rc0` (taken from CI) contain the published
  v0.1.0 binary (digests checked). The hosted arm64 lifecycle jobs (8
  distributions) are hosted evidence only.
* **Booted systemd (hosted).** Ubuntu 24.04 runner VMs (systemd 255; x86_64
  and native arm64) and an AlmaLinux 9.9 KVM VM (systemd 252) each passed 72
  checks. The checks cover identities, `CapEff`/`CapBnd` = 0,
  `NoNewPrivs`, seccomp mode 2, namespace hiding of the catalog, keys and
  socket even from root, the read-only published tree, socket authorization
  (non-member refused, `santa-admin` member allowed), serving with
  management stopped, upgrade without restart, removal and reinstall. The
  check list adequately covers §18.5. It never asserts the containment mode
  (NF-4).
* **Booted systemd (reviewer containers, supplementary).** The packaged
  `santa-serve` ran as its own uid and gid with `CapEff` 0 and `NoNewPrivs`
  1, and the private state was empty in its mount namespace. Under the
  packaged unit it uses `beneath-walk-fallback` (NF-4). With the NF-1
  conflict (group `santa-serve` with gid 0) systemd runs it with `Gid: 0
  Groups: 0` (`p03-reviewer-systemd-container.log`).
* **needrestart.** Ubuntu 24.04's needrestart 3.6 restarted `santa-serve`
  after a package upgrade: system policy, as documented. With the documented
  override (one `conf.d` line, nothing else changed) needrestart lists the
  restart as "deferred". The PID is unchanged and the old binary keeps
  running until an explicit restart
  (`p03-reviewer-needrestart-override-detail.log`). The hosted test
  suspends needrestart (`NEEDRESTART_SUSPEND=1`). That tests package
  behaviour; the documented override is what users get.
* **Native package authenticity documentation.** The documentation requires
  verification before installation and names the exact file
  (`./santa_0.1.1_amd64.deb`). It never disables global or repository
  signature checks, distinguishes Cosign, native RPM signatures and
  repository signatures correctly, and states that these RPMs cannot enter
  Santa's strict RPM backend without an operator signature. On openSUSE,
  `zypper install --allow-unsigned-rpm <file>` applies to that command's
  local file only; repository `gpgcheck` and global policy stay unchanged.
  It is consistent with §18.4 when it follows verification. It remains owner
  decision **O-20**, which this review does not grant. NF-9 concerns the
  verification-to-installation window.

## 9. Reproducibility and provenance

The reviewer rebuilt independently with `scripts/release-candidate.sh` from
a fresh clone of the candidate: two further fresh clones, pinned images and
the snapshot toolchain, 12 min 35 s. All six installable files, all three
`build-info-*.json` and all six SBOMs are **byte-identical** to the hosted
candidate (`p04-rebuild-vs-hosted.txt`). `provenance.json` differs only in
CI identity and signing fields, which a local build has no values for.
Verified further:

* `scripts/verify-release.sh` binds every package's embedded `/usr/bin/santa`
  to the standalone binary through independent extraction. It also checks
  the metadata (name, version, architecture, RPM release 1, Apache-2.0
  license, payload digest, "none" native signature), the SBOM coverage of
  payload files and install scripts, and the full source commit, tree,
  `Cargo.lock` and `git archive` digests against the reviewer's clone.
* `SHA256SUMS` covers exactly the 16 payload files (no self-hash).
* Static ELF: x86_64 is static-pie and aarch64 static, with no `INTERP` and
  no `NEEDED`. The x86_64 binary runs in an empty root filesystem without
  network and prints the candidate commit and tree.
* **F-3:** the new static-linkage step rejects a dynamically linked fixture
  (exit 1). The v0.1.0 form of the step accepted a fixture whose dynamic
  binary was not the last file in glob order (exit 0). The v0.1.0 form
  could fail only through the `NEEDED` test of the last file. The fix is
  correct (`f3-static-linkage-demo.log`). The published v0.1.0 binaries are
  static, so the old defect had no effect on the release.

## 10. Keyless authentication and production workflow

**Verification (K02).** Online verification of the signed candidate with the
candidate identity succeeds and prints `VERIFIED-NON-PRODUCTION`. The same
bundle under the production policy fails at the Sigstore step ("expected
SAN …@refs/tags/v0.1.1"). `tests/release/verify-negative.sh` with the
reviewer's cosign passed 22 of 23 cases. The remaining case, offline in a
user namespace, cannot run on this host (no unprivileged `unshare`). The
offline path was verified instead in a container with only a loopback
interface, using a trusted root obtained independently through cosign's
TUF. Reviewer negative test: a real GitHub Actions bundle with the same
issuer, the same workflow file name `release.yml` and a tag ref, from
another repository (`sigstore/gitsign` v0.18.0), is rejected at the
Sigstore step (`k02-reviewer-foreign-repo.log`; script in
`reviewer-tests/foreign-repo-negative.sh`; recommended for the suite). Order
of checks: exact inventory, then authentication of `SHA256SUMS`, then
grammar and digests, then certificate claims taken from the verified
certificate. The claims (SAN, issuer, source repository, ref, digest, run)
are compared with the provenance and build-info. A different expected
release fails on the identity ref and on the provenance version. A
candidate signature never satisfies production: SAN and ref differ, and
the production policy also requires trigger `push`.

**Workflow (what the workflow enforces).**
* `permissions: {}` at the top level. `id-token: write` exists only in
  `sign-candidate` and `sign-release`, and `contents: write` only in
  `publish`. `ci.yml` runs with `contents: read` only, has no `id-token`
  and uses no secrets.
* There is no `pull_request` trigger, so forks cannot run the release
  workflow. `workflow_dispatch` reaches only the candidate path. The
  production path requires `push` of `refs/tags/v<Cargo version>`, an
  annotated tag, a resolution to `GITHUB_SHA`, and `GITHUB_WORKFLOW_REF` =
  `release.yml@<ref>`.
* Actions are pinned by commit. Both pins resolve to the tags they name
  (`upload-artifact` v4.6.2, `download-artifact` v4.3.0). cosign is pinned
  by version and SHA-256.
* Signing inputs are the same run's build artifact. The `SHA256SUMS` digest
  is checked against the build job output and the whole set is re-verified
  before signing and before publication. A Sigstore failure stops the job,
  and no unsigned path exists.

**What depends on external settings (verified read-only, 2026-12-16).**
There are no environments, no rulesets (tag or branch), and `main` has no
branch protection. SHA pinning is not required. The default workflow token
is read-only. The owner is the only collaborator, and there are no deploy
keys, repository secrets or variables. **O-17 is open.** As long as the
`release` environment does not exist, the policy job refuses production
signing. The protection is conditional in two ways. The workflow that runs
on a tag push is the file at the tagged commit, so whoever can push a `v*`
tag can run a modified workflow and obtain a signature with the production
identity. And the policy check accepts any active tag ruleset (NF-6). The
production identity alone therefore does not prove that the approved
process ran. It proves that a workflow at that tag signed. The binding to
the reviewed source comes from the source-digest claim plus a verifier who
checks the expected commit (`--commit`/`--repo`). **K01 stays BLOCKED**
until O-17 is configured and the authorized production path has run.

**Historical migration (SIG-03).** The v0.1.0 signature still verifies
(good, key `7C1903E9…25B6`), and the key file in the repository is
identical to the published release asset. No historical evidence file was
modified between `9355c29` and the branch head. v0.1.1 needs no access to
the old key, and the verifier has no OpenPGP fallback. The custody
correction in `docs/RELEASE-SIGNING.md` §6 records the discrepancy without
modifying signed files. The old private key was not accessed. Native
repository signing and RPM signature verification code is unchanged (`git
diff` of `src/openpgp.rs`, `src/backend` is empty).

## 11. Independent test results

| Test | Result | Where |
|---|---|---|
| `cargo fmt --check`, `clippy -D warnings` (all targets, fault-injection), `rustdoc -D warnings` | clean | reviewer host, fresh clone |
| `cargo test --locked --features fault-injection --no-fail-fast` × 5 | 137 passed, 0 failed, 1 ignored, five identical runs | reviewer host |
| `review_rc3 --include-ignored`; `--lib serve::` without fault features | pass | reviewer host |
| `cargo deny check`, `cargo audit` | ok (273 crates, no advisory hit) | reviewer host |
| Fuzzing, 300 s each, nightly-2026-12-01, seed 20261216 | `http_validators` 13.1 M runs, `digest_parse` 53.4 M, `serve_path` 16.8 M; no crash, no invariant failure | reviewer host |
| F-1 probes (§4.1), differential walk vs `openat2`, moved-directory probe | as in §4 | reviewer host + containers |
| MB-1 self-test and injected failure | 5/5; exit 1 | reviewer host |
| MB-3 regression; exact-commit history, tree scans | 11/11; no leaks | reviewer host |
| Keyless verification | 22/23 locally (offline case run separately), offline PASS, foreign-repository negative PASS | reviewer host + container |
| Reproducible rebuild | byte-identical (15 files) | reviewer host |
| Package lifecycle, 4 distributions × 3 scenarios | 496 checks PASS | reviewer containers |
| Package failure cases, group conflict, `/etc/santa` metadata | §7, NF-1 to NF-3 | reviewer containers |
| Booted systemd (containers), needrestart override, containment-mode bisection | §8, NF-4 | reviewer containers (systemd 255, 252) |
| Native client matrix (Debian 13 server; 4 clients) | PASS | reviewer containers |
| Availability harness under Python 3.14 | the harness CA lacks `keyUsage` and Python ≥ 3.13 strict X.509 rejects it. With a corrected **test fixture** (verification unchanged) all cases pass. The issue is the harness only: Santa generates no certificates (`rcgen` is a dev-dependency). The hosted run passed on the `ubuntu-24.04` runner image, whose system Python is 3.12 (inferred from the image; the job log does not print the version) | reviewer host |
| Privacy | no unrelated project names, host paths or personal data in the tracked tree or added history lines | reviewer host |

Hosted evidence read without local reproduction: native arm64 jobs (servers, clients,
containment both modes, offline smoke), hosted booted-systemd VMs and arm64
lifecycle jobs. Every job of runs 49784098892 and 49784098851 names commit
`d81b2d1…`.

## 12. Findings

| ID | Severity | Blocking | Finding | Recommendation |
|---|---|---|---|---|
| **NF-1** | **MEDIUM** | **Yes** (implementation) | Account reuse validates only part of the identity that systemd runs (`common.sh:37-75`). The group `santa-serve`, which `santa-serve.service` uses as `Group=`, is never validated: gid 0, a non-system gid or a gid shared with another group all pass. Supplementary groups (e.g. `shadow`, `adm`, `docker`) are not checked, and uid uniqueness is checked only between the two Santa accounts. Reproduced: `groupadd -o -g 0 santa-serve` plus a valid system user gives exit 0 on Debian 13 and AlmaLinux 9, and booted systemd runs `santa-serve` with gid 0. | Validate group `santa-serve` like `santa-admin` (exists, gid ≠ 0, system range, distinct from `santa-admin` and from `santa-manage`'s group), require it to be the primary group of user `santa-serve`, reject supplementary groups other than `santa-admin` (manage only), and reject uids shared with another passwd entry. Add lifecycle conflict cases. New candidate. |
| NF-2 | LOW | No | A failure after accounts were created (leftover group `santa-serve`, stale `santa-admin` membership) leaves accounts and, on DEB, a half-configured package. The message says "nothing was changed", and `OPERATIONS.md` §2.0 says the installation "stops before changing anything". It fails closed, and the reviewer recovered after removing the conflict. | Check these cases in the preflight, drop the sentence after creation, document the partial state and its recovery. |
| NF-3 | LOW | No | `%dir %attr(0755,root,root) /etc/santa` makes RPM reset an existing `/etc/santa`. Reproduced on AlmaLinux 9: 0750 root:daemon becomes 0755 root:root with no warning. This contradicts "existing directories are never changed" and the §18.5 adoption rule against widening. DEB leaves it unchanged. | `%dir %attr(-,-,-)`/`%ghost` or ownership without attributes, plus an adoption fixture with a non-default mode. |
| NF-4 | MEDIUM | No for the code; the documentation must be corrected before publication | The packaged `santa-serve.service` (like the v0.1.0 unit) sets `RestrictSUIDSGID=yes`. systemd then refuses `openat2`, so the service always runs the userspace walk (bisected on systemd 255 and 252). Consequences: F-1 affected the documented default deployment of v0.1.0 (now reflected in CHANGELOG and release notes). `OPERATIONS.md` §2 and `COMPATIBILITY.md` say kernels ≥ 5.6 use `openat2`. The hosted booted-systemd tests never noticed the mode. | Remove `RestrictSUIDSGID=yes` from `santa-serve.service`: its filesystem is read-only apart from a private `/tmp`, and `NoNewPrivileges` stays. Or document the mode. Assert the containment mode in `systemd-host.sh`. Correct §2 and COMPATIBILITY. |
| NF-5 | LOW | No | The fallback walk continues inside a held directory that was moved out of the root (§4.3). The reviewer probe served a file that was never inside the tree 3,974 times; `openat2` served it 0 times. No capability gain for the tree writer. The equivalence claims in the code comment, D-20 and the handoff are inaccurate. | A final under-root check as the kernel does it, the moved-directory probe in the suite, and corrected claims. Fix in the next candidate, since NF-4 makes this the default path. |
| NF-6 | LOW | No | The production policy job accepts any active tag ruleset and any deployment policy. It checks neither `refs/tags/v*`, nor creation/update/deletion rules, nor bypass actors. The check is defense in depth only, because the workflow at the tagged commit is controlled by whoever pushes the tag. | Check ruleset conditions and rules exactly. In K01, the owner confirms the settings manually. |
| NF-7 | LOW | No | `release.yml` does not depend on the `ci.yml` run of the tag commit (tests, exact-commit secret scan). Publication relies on the approver checking CI. | Name "CI run of the tag commit green" in `RELEASE-SIGNING.md` §5 as an approval condition, or query it in the policy job. |
| NF-8 | LOW (docs) | No | Offline instructions: `HOME=$(mktemp -d) cosign initialize` followed by `cp "$HOME/…"` copies from the real home directory, a missing or stale root. | `H=$(mktemp -d); HOME=$H cosign initialize; cp "$H/.sigstore/root/…/trusted_root.json" .` |
| NF-9 | LOW (docs) | No | The operator procedure verifies in a user-writable download directory and then installs from it as root. A process of that user could swap the file in between (§18.8 "without swapping it"). | Copy the assets into a root-owned directory first, verify there, install from there; or re-check the digest as root against the authenticated `SHA256SUMS` in a root-owned copy. |
| NF-10 | INFO | No | The availability harness's test CA lacks `keyUsage` and fails under Python ≥ 3.13; harness only. | Add `basicConstraints`/`keyUsage` to the fixture CA. |
| NF-11 | INFO | No | The F-3 description "could not fail" is overstated (§9); the fix is correct. | Wording. |
| NF-12 | INFO | No | The walk keeps one descriptor per directory level (up to the step bound) while the unit sets `LimitNOFILE=4096`. A tree writer could build a deep tree that exhausts descriptors (fails closed with 404 and slows accept). | Keep only the descriptors `..` can return to, or bound depth. |
| NF-13 | INFO | No | Package removal stops and disables any unit of the same name, including an operator's retained `/etc/systemd/system/santa-*.service`. DEB `Depends` lacks `awk`, and RPM `Requires(pre)` lacks `cut` (satisfied through coreutils). Messages point to `/usr/share/doc/…`, which `nodocs` images omit. The startup probe selects the fallback on any `openat2` error, `EMFILE` included. | Documentation and small packaging fixes; restrict the fallback selection to `ENOSYS`/`EPERM`/`EOPNOTSUPP`. |
| NF-14 | INFO | No | Without D-11, a static export served by a generic HTTP server whose ETag derives from mtime and size could, in theory, receive a stale 304 after two same-size publications within one second. | Operator note in `OPERATIONS.md` §7. |

## 13. Acceptance matrix (independent status for `d81b2d1`)

| Gate | Status | Basis |
|---|---|---|
| G00 | PASS | identities, baseline, v0.1.0 signature, pins verified (§1) |
| G01, G02 | PASS | hosted x86_64 + native arm64; reviewer client matrix (x86_64) PASS |
| G03 | PASS | static ELF, empty-root offline run (x86_64, reviewer); arm64 hosted native |
| G04–G12 | PASS | 5 × full suite (reviewer), maintenance tests |
| G13 | PASS | containment probes both modes, client matrix; NF-5 residual LOW |
| G14 | PASS | fuzzing (reviewer, 3 targets × 300 s), differential walk test, traversal probes |
| G15 | PASS for package-created accounts; see NF-1 | hosted booted-systemd isolation; reviewer containers |
| G16 | PASS (hosted) | disk exhaustion, offline smoke, recovery |
| G17 | PASS (hosted) | declared matrix, native arm64 genuine |
| G18 | PASS | sizes 7.63 / 6.61 MiB, RSS ≈ 4 MiB (probes); performance not re-measured |
| **G19** | **FAIL** | NF-1 is an unresolved mandatory finding; everything else in G19 passes |
| G20 | BLOCKED | production signing, publication, owner authorization |
| M01 | PASS | RP-01 |
| M02 | PASS | RP-03, real clients |
| M03 | PASS | MB-1 local + hosted |
| M04 | PASS | MB-2, containment both modes, bounded resources (NF-5 LOW) |
| M05 | PASS | MB-3 |
| P01 | PASS | metadata, architecture, exact payloads, all six files |
| **P02** | **FAIL** | NF-1 (conflicting-account safety, §18.5); otherwise PASS on 4 distributions (reviewer) and 16 hosted jobs |
| P03 | PASS | hosted VMs (72 checks × 3) + reviewer containers; the containment mode under systemd is NF-4 |
| P04 | PASS | independent byte-identical rebuild, coverage, provenance |
| K01 | BLOCKED | O-17 open (verified); only the non-production identity has signed |
| K02 | PASS | independent online/offline verification and negatives (§10) |
| K03 | BLOCKED | requires publication |

## 14. Remaining owner decisions

* **O-17** (open, verified): `release` environment with required
  reviewers and a `v*` tag policy, active tag ruleset for `refs/tags/v*`,
  optionally SHA pinning. A blocker for K01/K03. Note NF-6/NF-7 when
  configuring.
* **O-18**: production policy `release.yml@refs/tags/v0.1.1` and release
  authorization; only after the remediation below.
* **O-19**: retirement, revocation or retention of the v0.1.0 key (untouched).
* **O-20**: zypper `--allow-unsigned-rpm` for the one verified local file.
  The reviewer considers it consistent with §18.4 once NF-9 is addressed;
  the decision is the owner's.
* **O-21**: whether this review counts as the required independent review
  (§3, independence).
* Whether NF-4 is fixed by a unit change in rc.2 or documented as the
  operating mode.

## 15. Release recommendation

**The candidate `d81b2d1` (`v0.1.1-rc.1`) requires remediation and must not
proceed directly to the production release workflow.**

1. `v0.1.1-rc.2` with NF-1 fixed in `packaging/native/common.sh` and its
   tests. Recommended in the same candidate: NF-3, NF-4 (unit and
   documentation) and NF-5, plus the NF-2 messages.
2. Targeted independent re-verification of that delta: package scripts,
   lifecycle conflict cases, the booted-systemd containment mode, the walk
   change with the moved-directory probe, and the reproducible rebuild.
   Everything else verified here stays established as long as the
   corresponding code and inputs remain unchanged.
3. Then the owner configures O-17, decides O-18 to O-21, and runs the
   authorized production workflow (K01). Publication and the independent
   post-publication check close K03 and G20.

F-1 is independently verified as resolved and is documented as a security
correction, with an upgrade recommendation for v0.1.0 users.

## 16. Re-verification of `v0.1.1-rc.2` (2026-12-16)

Targeted re-verification of the remediation delta, as recommended in §15.
Evidence: `docs/evidence/review-v011/rc2/` (index in its `README.md`).

### 16.1 Identities

| Item | Value | How verified |
|---|---|---|
| Candidate `v0.1.1-rc.2` | `5a4f0f67ad7c411582c88f47630352cdbbbae689cca9e4429b1d5e3fa21ef13a`, trailer `Release-Candidate: v0.1.1-rc.2`, the rc.1 review commit `dadd43b` is an ancestor | fresh fetch |
| Branch head | `013824972e2df3b773377632a5d4823c1b8e98a3fc414b6cb21732241f3c76ff`; `git diff 5a4f0f6 0138249` over `src build.rs Cargo.toml Cargo.lock scripts packaging .github tests fuzz` is empty | fresh fetch |
| Delta vs rc.1 | `src/serve.rs`, `packaging/native/common.sh`, `deb/control.in`, `rpm/santa.spec.in`, `packaging/systemd/santa-serve.service`, `.github/workflows/release.yml`, tests (`in-container.sh`, `systemd-host.sh`, `verify-negative.sh`, `availability.sh`, `serve-containment-modes.sh`, new `serve-moved-dir-probe.sh`, `serve-swap-variants.sh`); read in full | `git diff d81b2d1 5a4f0f6` |
| Hosted CI | ci `49840221876` (push, head `5a4f0f6…`, 25/25 success); release `49840221841` (candidate path success: build, rebuild, compare, sign-candidate, verify-candidate; production jobs skipped) | GitHub API |

Installables of the signed rc.2 set (run 49840221841, artifact
`release-candidate-signed`), equal to the reviewer's rebuild:

| File | SHA-256 |
|---|---|
| `santa-0.1.1-x86_64-linux-musl` | `49bc02904776be505f778e2457dcc8e5f254b29c36fd6855977b263f7892edd7` |
| `santa-0.1.1-aarch64-linux-musl` | `607e2f273b872a670da3e2c23fd406fc1ca84fa9d90d2b93ceb6f601f98348bc` |
| `santa_0.1.1_amd64.deb` | `77ed928d1f8d442e305f577164ef8811c8cea2282f26add28f6dcadd4ab859da` |
| `santa_0.1.1_arm64.deb` | `4796fb3986b15a16d65e73910872293af5b6044a5d6e119750d1a054fade64d8` |
| `santa-0.1.1-1.x86_64.rpm` | `c8be78561ca3923cf32af65d9011e56493da1186673738749e6c1f5978a45e58` |
| `santa-0.1.1-1.aarch64.rpm` | `714e1baa9ba60872b3d2933228be3221f8d912dc315c04de3c8ed71f8b4b6835` |

### 16.2 Dispositions

| ID | Verdict | Evidence |
|---|---|---|
| **NF-1** | **RESOLVED** | `common.sh` now validates all three groups (gid ≠ 0, system range, unique gid), requires each user's primary group to be the group of its name, unique uids, distinct gids of the three groups, no supplementary group for `santa-serve` and only `santa-admin` for `santa-manage`; a leftover group is reused only without members. Reviewer cases on Debian 13 and AlmaLinux 9: gid-0 group, primary group `nogroup`/`nobody`, supplementary `adm`, extra group of `santa-manage`, shared uid, shared gid, stale `santa-admin` membership and a leftover group with members are all refused **before any change** (dpkg `not-installed`, rpm not installed); a clean install and a member-less leftover group install correctly (`p-nf1-conflicts-rc2.log`). Lifecycle conflict cases 6–13 pass on three distributions. |
| NF-2 | RESOLVED | The cases of §7 are preflight refusals now; a failure of `useradd`/`groupadd` itself reports `santa_fail` ("accounts created before this point remain") and `OPERATIONS.md` §2.0 documents it; the post-creation check runs in a subshell with that message and still aborts under `set -e`. |
| NF-3 | RESOLVED | `%ghost %dir /etc/santa`: fresh install creates 0755 root:root with the configuration; an existing 0750 root:daemon stays unchanged on install and upgrade, with the documented warning (`p-nf3-rpm-etc-santa-rc2.log`). The upgrade test package is built from the rc.2 tree as well; no released RPM precedes v0.1.1. |
| NF-4 | RESOLVED | `RestrictSUIDSGID=` removed from `santa-serve.service` only (the comment states why); the packaged service logs `openat2-resolve-beneath` under systemd 255 and 252 (reviewer containers) and in the three hosted booted-systemd jobs, which now assert the mode (`hosted-systemd-mode-assertion.txt`; AlmaLinux 9.9 under KVM, Ubuntu 24.04 x86_64 and native arm64). OPERATIONS §2 and COMPATIBILITY corrected. |
| NF-5 | RESOLVED (procfs); residual LOW without procfs | The fallback walk completes with the kernel-computed location from `/proc/self/fd` whenever procfs is available (`"completion_check":"procfs"`): the opened file must be below the root at that moment, which mirrors the kernel's `path_is_under`. `..` is accepted only to the recorded parent (identity check), and one directory descriptor is held at any depth (NF-12). Reviewer moved-directory probe: **0** never-inside files in both modes (rc.1: 3,974); swap variants V1–V4 and the project probes: 0 outside content, descriptors at baseline (`f1-nf5-moved-dir-probe-rc2.log`, `f1-swap-variants-rc2.log`, `m04-containment-modes-rc2.log`); differential test: walk-only 0, object mismatch 0 over 180,000 lookups. Without procfs the walk uses a descriptor-chain check that the implementation measured as non-atomic (43 in 40,000); this mode is logged `descriptor-chain` and documented as weaker. It requires a host without `/proc`, where the `openat2` mode cannot run either. |
| NF-6 | RESOLVED (logic); real settings verified at K01 | The policy job now requires required reviewers, custom deployment policies equal to exactly tag `v*`, and an active tag ruleset covering `refs/tags/v*` with creation, update and deletion rules and admin-only bypass. The extracted logic accepts the configuration documented in `RELEASE-SIGNING.md` §5 and refuses eight weakened variants (`nf6-policy-logic-offline.log`, synthetic API responses). The production branch has not run against the real API yet; it fails closed if the shapes differ. |
| NF-7 | RESOLVED | `sign-release` (`actions: read` added) refuses to sign without a successful `ci.yml` run for exactly `GITHUB_SHA`. |
| NF-8, NF-9 | RESOLVED | offline example uses a named temporary `HOME`; operators copy the files into a root-owned 0700 directory, verify there and install from there. |
| NF-10 | RESOLVED | fixture CA with `basicConstraints`/`keyUsage`; verification unchanged. |
| NF-11, NF-13, NF-14 | RESOLVED (documentation and packaging) | F-3 wording; `Depends: passwd, mawk \| awk`; `Requires(pre/post)` complete; messages name the repository docs as well; the startup probe selects the fallback only on `ENOSYS`/`EPERM`/`EOPNOTSUPP` and refuses to start on any other error; static-export note. |
| NF-12 | RESOLVED | constant descriptor use in the walk (see NF-5). |
| Foreign-repository negative | ADDED | `verify-negative.sh` cases with a pinned `sigstore/gitsign` v0.18.0 bundle (digests equal to the reviewer's download); 26/26 in hosted CI. |

### 16.3 Independent results on rc.2

| Test | Result |
|---|---|
| fmt, clippy `-D warnings`, rustdoc, deny, audit | clean |
| `cargo test --locked --features fault-injection --no-fail-fast` × 5 | 140 passed, 0 failed, 1 ignored, five identical runs |
| Reproducible rebuild (`scripts/release-candidate.sh`, two fresh clones) | all six installables, three build-info files and six SBOMs byte-identical to the hosted set; `provenance.json` differs only in CI and signing fields |
| Keyless verification | candidate verifies as NON-PRODUCTION online and offline (network-less container); production policy refuses it; negative suite 25/26 locally (the user-namespace offline case cannot run on this host and passed separately) |
| Package lifecycle (Debian 13, AlmaLinux 9, openSUSE Leap 16.0; lifecycle, adoption, conflicts) | all PASS (475 checks), including the new conflict cases |
| NF-1/NF-3/NF-4/NF-5/NF-6 targeted tests | as in §16.2 |

### 16.4 New observations (INFO, not blocking)

* The uniqueness and membership checks enumerate `getent passwd` and
  `getent group`. With directory services that disable enumeration (SSSD
  default), accounts or memberships from LDAP are invisible to these
  checks. Locally defined accounts, the documented case, are fully
  covered. A note in `OPERATIONS.md` §2.0 would help.
* In fallback mode with procfs present but `check_fd_resolution` failing
  (for example a different mount view), the walk silently uses the
  descriptor-chain check; the mode appears only in the `listening` log
  line. A warning at startup would make that visible.

### 16.5 Matrix changes for `5a4f0f6`

| Gate | Status |
|---|---|
| **G19** | **PASS** (all mandatory findings resolved and independently verified; owner confirmation of the reviewer arrangement, O-21, remains) |
| P02 | PASS |
| G13, M04 | PASS (NF-5 resolved with procfs) |
| P03 | PASS (containment mode now asserted) |
| P04 | PASS (independent rebuild of rc.2) |
| K02 | PASS |
| K01, K03, G20 | BLOCKED: O-17 configuration, O-18 authorization, production signing and publication |

All other gates of §13 keep their status; their code and inputs are
unchanged or were re-run above.

### 16.6 Recommendation

**The candidate `5a4f0f6` (`v0.1.1-rc.2`) can proceed to the authorized
production release workflow without further code changes**, once the owner
has configured O-17 and decided O-18 (and O-19 to O-21 as applicable). The
production run is the first execution of the NF-6 and NF-7 checks against
the real repository settings; a refusal there means a settings mismatch,
not a reason to weaken the checks. The release tag must point to `5a4f0f6`
or to a later commit whose code paths are identical to it; a commit that
changes code requires a new candidate and re-verification.
