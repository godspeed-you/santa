# Santa operator guide

This guide covers installation, configuration, trust bootstrap, daily
publishing, key rotation, mirrors, backup/recovery, limits and the security
boundaries of Santa v0.1.1 (native DEB/RPM packages, §2–§2c; release
verification: `docs/RELEASE-SIGNING.md`). The normative product contract is
`docs/SANTA-SPEC-01.md`; the API contract is `docs/openapi.yaml`.

## 1. Model in one page

```text
 CLI (local) ── Unix socket ──┐
                              ├─► santa manage ── catalog (SQLite), CAS, staging, signing key
 CLI (remote) ── HTTPS+mTLS ──┘          │
                                         ▼ verified, signed static generations
                              /var/lib/santa/published  (read-only for serve)
                                         │
                                         ▼
                                   santa serve ── anonymous GET/HEAD ── APT / DNF / Zypper / HTTP
```

* **Artifacts** are imported once, verified and stored by SHA-256.
* A **channel** has a revisioned **draft** (a set of artifact digests and
  placements). A **snapshot** freezes a draft immutably. **Publish** signs a
  snapshot into a new immutable **generation** and atomically switches the
  channel's public pointer. **Rollback** republishes an older snapshot as a
  *new* generation with fresh signatures. Nothing is published implicitly.
* Older generations' content-addressed paths (APT `by-hash`, RPM
  checksum-named repodata, package paths) stay reachable through the channel
  URL for the retention window, so clients mid-refresh never see 404s for
  content their (older) metadata references.

## 2. Requirements and installation

* Linux x86_64 or aarch64, kernel ≥ 5.6 recommended. `santa serve` uses
  `openat2(RESOLVE_BENEATH)` for path containment and logs
  `"containment":"openat2-resolve-beneath"`; this includes the packaged
  0.1.1 `santa-serve.service`. Without `openat2` (older kernels, seccomp
  filters that reject it, qemu-user) it logs
  `"containment":"beneath-walk-fallback"` and resolves paths with a
  userspace walk over directory descriptors that completes every lookup
  with a check that the opened file is below the root (`"completion_check":
  "procfs"`, or `"descriptor-chain"` without procfs). Any other failure of
  the startup probe stops `santa serve` instead of selecting the fallback.
  Check the `listening` log line: in fallback mode `"completion_check"`
  should be `"procfs"`; `"descriptor-chain"` (procfs missing or not
  showing the published root, e.g. another mount view) is the weaker
  check, so provide procfs to `santa serve`.
  The v0.1.0 example unit set `RestrictSUIDSGID=yes`, which also rejects
  `openat2` and forced the v0.1.0 fallback (finding F-1); for such units add
  a drop-in with `RestrictSUIDSGID=no`.
  Any POSIX filesystem; the published tree must be a single filesystem
  (atomic `rename(2)` of the channel pointer).
* `santa serve` in `openat2` mode needs **procfs at `/proc`**: every opened
  file's resolved location is read from `/proc/self/fd` to refuse files
  reached through in-tree links into dot directories. `santa serve` checks
  this at startup and refuses to start (`containment_unverifiable`) if it
  cannot read it; it never serves without the check. The shipped unit's
  `ProtectProc=invisible` and `ProcSubset=pid` keep `/proc/self` available;
  do not hide `/proc` from the serving process (unusual chroots, LSM or
  seccomp policies).
* No runtime dependencies: one static executable. No reprepro, aptly,
  createrepo_c, dpkg, rpm, GnuPG, Python, database server or web server.

### 2.0 Native packages (recommended, v0.1.1)

Verify the release first (`docs/RELEASE-SIGNING.md`: Sigstore bundle of
`SHA256SUMS`, then every digest) **in a directory only root can write**,
and install exactly that verified file from there with the system's
ordinary package mechanism, so no other process can replace it between
verification and installation:

```sh
sudo install -d -m 0700 /root/santa-0.1.1
sudo cp santa_0.1.1_amd64.deb SHA256SUMS SHA256SUMS.sigstore.json /root/santa-0.1.1/   # files to install + manifest
cd /root/santa-0.1.1 && sudo cosign verify-blob …   # docs/RELEASE-SIGNING.md §4, then:
sudo sha256sum --check --ignore-missing --strict SHA256SUMS
``` The packages are natively
**unsigned**; they are authenticated by the signed release manifest, not
by a repository key (see "RPM authenticity" in `docs/RELEASE-SIGNING.md`).

```sh
# Debian 12/13, Ubuntu 22.04/24.04 (amd64 or arm64)
sudo apt-get install ./santa_0.1.1_amd64.deb
# AlmaLinux 9/10, Fedora 43 (x86_64 or aarch64)
sudo dnf install ./santa-0.1.1-1.x86_64.rpm
# openSUSE Leap 16: zypper refuses natively unsigned local RPM files unless
# the operator acknowledges this one verified file explicitly:
sudo zypper install --allow-unsigned-rpm ./santa-0.1.1-1.x86_64.rpm
```

**Directory services.** The identity checks use `getent passwd` and
`getent group` enumeration. Accounts or memberships from a directory
service that disables enumeration (SSSD's default) are not seen by them;
if such a service could define `santa-*` names, uids or gids, create the
local accounts first and check them yourself.

**Failed installation.** All checks run before the first change. If a
system tool itself fails afterwards (e.g. `useradd`), the message says
"accounts created before this point remain": groups or users created up to
that point stay, a DEB package is left unconfigured
(`dpkg -s santa`: `half-configured`), an RPM transaction is rolled back
without the package. Fix the cause and rerun `dpkg --configure -a` (DEB) or
the installation (RPM); valid leftover groups are reused. To discard them
instead, delete them (`groupdel`/`userdel`) before retrying. Error messages
point to this section; images without documentation
(`tsflags=nodocs`, dpkg path excludes) find it in the source repository.

Installation works offline when the OS prerequisites are present
(`useradd`/`groupadd`/`usermod`, `getent`, `awk`, `stat`; DEB: package
`passwd`). If a local policy forbids natively unsigned packages, do not
change the policy: use the verified standalone binary (§2.1) instead.

What the package does — and does not do:

| Item | State after installation |
|---|---|
| `/usr/bin/santa` | root-owned 0755, byte-identical to `santa-0.1.1-<arch>-linux-musl` |
| `/etc/santa/manage.toml`, `/etc/santa/serve.toml` | configuration templates (DEB conffiles / RPM `%config(noreplace)`); management on the local socket only, serving on `127.0.0.1:8080` |
| accounts | users `santa-manage` (supplementary group `santa-admin`) and `santa-serve`, each with the primary group of the same name, and group `santa-admin`; system accounts without a login shell. Existing users and groups are reused only if: uids and gids are non-zero, in the system range and unique; the three groups are distinct; each user's primary group is the group of its name; `santa-serve` has no supplementary group and `santa-manage` none other than `santa-admin`; a leftover group without its user has no members. Otherwise the installation stops before changing anything (the message says "nothing was changed by this step") |
| directories | created only if missing: `/etc/santa` 0755, `/etc/santa/trusted` 0755, `/etc/santa/keys` `santa-manage` 0700, `/var/lib/santa` 0755, `/var/lib/santa/private` `santa-manage` 0700, `/var/lib/santa/published` `santa-manage` 0755. Existing directories are never changed (a warning names deviations); symbolic links refuse the installation (custom layouts: §2b) |
| `santa-manage.service`, `santa-serve.service` | installed in `/usr/lib/systemd/system`, **not enabled, not started**; no listener is opened |
| `/run/santa` | `santa-manage:santa-admin` 2750 via `/usr/lib/tmpfiles.d/santa.conf` (at boot) and `RuntimeDirectory=` |
| keys, repositories, publications | **none** are created |
| documentation | `/usr/share/doc/santa/` (license, README, OPERATIONS, RELEASE-SIGNING, COMPATIBILITY, CHANGELOG, SECURITY, client examples) |

On systems without a running systemd the scripts skip every `systemctl`
call; run the roles as described in §2a ("without systemd").

### 2a. Bootstrap (explicit operator actions)

```sh
sudoedit /etc/santa/serve.toml      # e.g. listen = ["0.0.0.0:8080"] for public serving
sudo -u santa-manage santa init --config /etc/santa/manage.toml
sudo -u santa-manage santa key generate --out-dir /etc/santa/keys --uid "Example repository signing key"
santa config-check --config /etc/santa/manage.toml
sudo usermod -a -G santa-admin <your-admin-user>     # socket access; log in again
sudo systemctl enable --now santa-manage santa-serve
santa status
```

Both roles are independent: a serving-only host enables only
`santa-serve` (and receives publications by bundle, §7); a
management-only host enables only `santa-manage`.

Without systemd, run each role as its own user, e.g.
`setpriv --reuid=santa-manage --regid=santa-admin --init-groups --no-new-privs santa manage --config /etc/santa/manage.toml`
(create `/run/santa` as `santa-manage:santa-admin` 2750 first) and
`setpriv --reuid=santa-serve --regid=santa-serve --init-groups --no-new-privs santa serve --config /etc/santa/serve.toml`.

**Upgrades** (`apt-get install ./santa_<new>.deb`, `dnf install ./…rpm`)
keep modified configuration files (DEB: the new template is offered as
`*.dpkg-dist` when `--force-confold` is used or when you keep your version
at the prompt; RPM: `*.rpmnew`), accounts, unit overrides, keys, trust
policy, catalog, objects, publications and audit data. They never enable a
disabled unit and **never restart a running service**: the old process
keeps running the replaced binary until you restart it, and the package
prints a warning. Check and restart explicitly:

System tools may restart services on their own: `needrestart` (installed
and set to restart automatically in non-interactive runs on Ubuntu 24.04)
restarts services whose binary was replaced after an `apt` run. That is
system policy, not the package. To keep Santa's restarts under explicit
operator control on such systems:

```sh
echo '$nrconf{override_rc}{qr(^santa-(manage|serve)\.service$)} = 0;' | sudo tee /etc/needrestart/conf.d/santa.conf
```

```sh
readlink /proc/$(systemctl show -p MainPID --value santa-serve)/exe   # "(deleted)" = old binary still running
sudo systemctl restart santa-manage santa-serve
santa --json server-version        # version of the running management process
```

### 2b. Adopting an existing v0.1.0 standalone installation

A v0.1.0 deployment that followed §2.1 (binary in `/usr/local/bin`, units
copied to `/etc/systemd/system`, the documented accounts and directories)
can be adopted in place; nothing is lost or widened:

```sh
# 1. verify the 0.1.1 package (docs/RELEASE-SIGNING.md), then install it;
#    keep your existing configuration files:
sudo apt-get install -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold ./santa_0.1.1_amd64.deb
#    (RPM: dnf/zypper keep the existing files and write *.rpmnew)
# 2. the package reused the accounts and directories unchanged and warned that
#    /etc/systemd/system/santa-*.service overrides its units and that
#    /usr/local/bin/santa precedes /usr/bin/santa; compare, then remove them:
diff /etc/systemd/system/santa-serve.service /usr/lib/systemd/system/santa-serve.service
sudo rm /etc/systemd/system/santa-manage.service /etc/systemd/system/santa-serve.service /usr/local/bin/santa
sudo systemctl daemon-reload && sudo systemctl restart santa-manage santa-serve
```

Keep local changes as drop-ins (`systemctl edit santa-serve`), which the
package never touches. Custom layouts (other roots, symbolic links for
`/etc/santa` or `/var/lib/santa`, other account names) are not adopted
automatically: the installation stops with a message before changing
anything. Either keep the standalone deployment, or move the data to the
documented layout with management stopped (consistent backup and restore,
§10) and install the package then.

### 2c. Removal, purge and destructive cleanup

| Action | Removes | Keeps |
|---|---|---|
| `apt-get remove santa` / `dnf remove santa` / `zypper rm santa` | `/usr/bin/santa`, units, tmpfiles entry, documentation; stops and disables both unit **names** (this also stops an operator's own `/etc/systemd/system/santa-*.service` of the same name) | `/var/lib/santa` (catalog, objects, publications, audit), `/etc/santa/keys`, `/etc/santa/trusted`, other files in `/etc/santa`, accounts and group; DEB keeps the two conffiles; RPM saves modified ones as `*.rpmsave` |
| `apt-get purge santa` (DEB) | additionally the two conffiles `/etc/santa/manage.toml` and `/etc/santa/serve.toml`, **also when modified** (copy them first if you need them) | everything else listed above |

Reinstalling the package uses the preserved state as is (enable and start
the units again explicitly). Destructive cleanup is never done by the
package; it is a separate, deliberate operator action after a backup:

```sh
sudo systemctl disable --now santa-manage santa-serve
sudo rm -rf /var/lib/santa /etc/santa      # irreversible: catalog, objects, publications, keys
sudo userdel santa-manage; sudo userdel santa-serve; sudo groupdel santa-admin
```

### 2.1 Standalone binary

```sh
# verify the release first (docs/RELEASE-SIGNING.md); downloaded files are not executable
install -m 0755 santa-0.1.1-x86_64-linux-musl /usr/local/bin/santa

useradd --system --no-create-home --shell /usr/sbin/nologin santa-manage
useradd --system --no-create-home --shell /usr/sbin/nologin santa-serve
groupadd --system santa-admin        # members may administer via the socket
usermod -a -G santa-admin santa-manage
usermod -a -G santa-admin <your-admin-user>

install -d -o root -g root -m 0755 /etc/santa /etc/santa/trusted
install -d -o santa-manage -g santa-manage -m 0700 /etc/santa/keys
install -d -o root -g root -m 0755 /var/lib/santa
install -d -o santa-manage -g santa-manage -m 0700 /var/lib/santa/private
install -d -o santa-manage -g santa-manage -m 0755 /var/lib/santa/published
cp packaging/config/manage.toml packaging/config/serve.toml /etc/santa/
cp packaging/systemd/*.service /etc/systemd/system/
cp packaging/tmpfiles/santa.conf /etc/tmpfiles.d/ && systemd-tmpfiles --create santa.conf
sudo -u santa-manage santa init --config /etc/santa/manage.toml
santa config-check --config /etc/santa/manage.toml
```

`santa manage` refuses to start on unsafe layouts: overlapping or
non-canonical roots, a private root or key directory accessible to others, a
published root writable by group/others, key files with group/other access, a
socket directory writable by others, or an unrecognized/newer catalog.
`santa serve` refuses to start if the published root is writable by the
serving user (the `allow_writable_root` switch exists for tests only).

Start and check:

```sh
systemctl enable --now santa-manage santa-serve
santa status                 # readiness, metadata expiry warnings, capacity
journalctl -u santa-serve    # JSON-lines logs (no secrets, no raw headers)
```

Without systemd, run each role as its own user (`setpriv --reuid=… --no-new-privs`),
`santa manage --config …` and `santa serve --config …`. The management
process sets umask 022 for published files; private paths always get
explicit 0600/0700 modes.

## 3. Keys and trust bootstrap

There are three distinct trust identities:

| Identity | Held by | Purpose |
|---|---|---|
| Repository signing key | `santa manage` (`/etc/santa/keys/<FPR>.key`, 0600) | Signs APT `InRelease`/`Release.gpg`, RPM `repomd.xml.asc`, generic `manifest.json.asc`, export inventories |
| Package-signing keys (RPM) | Upstream builders (never Santa) | Sign RPM headers; Santa only verifies against `/etc/santa/trusted/*.asc` and per-repository `trusted_keys` |
| TLS identities | Operator PKI | Remote management server/client certificates; optional serve HTTPS certificate |

Generate a repository key (local-only command, no API):

```sh
sudo -u santa-manage santa key generate --out-dir /etc/santa/keys --uid "Example repository signing key"
#   -> /etc/santa/keys/<FPR>.key (secret, 0600)  /etc/santa/keys/<FPR>.asc (public)
```

Back up the secret key **offline and separately** (it is never part of
`santa backup` or exports). Restart `santa manage` to load new keys; public
certificates are published at `/keys/<FPR>.asc`.

**Client bootstrap must be authenticated independently of the repository**:
distribute the public key through a trusted channel (configuration
management, signed release notes, HTTPS from a different trusted origin) and
compare the fingerprint (`santa keys`, `santa key show <file>`) before
installing it. Downloading the key from the same repository is not a trust
decision.

Santa's own signing keys are **Ed25519 only**: OpenPGP v4, EdDSA/Ed25519,
SHA-512 digests (verified by gpgv, sqv, DNF4/librepo, DNF5, Zypper). `santa
key generate` produces only this profile, and `santa manage` refuses to
start if `keys_dir` contains any other key type, so no other key can be
selected for signing or rotation.

Verification of externally signed data (RPM package signatures, trusted
inventories): the signing key must be Ed25519 or RSA with at least 2048
bits (DSA, ElGamal, ECDSA, Ed448 are refused); a primary key must carry the
signing flag; signatures must be binary for detached data and text only for
cleartext; SHA-256 or stronger (SHA-1/MD5 refused); expired signatures,
expired or revoked keys are refused.

## 4. Repositories and publishing

```sh
santa repo create deb --type apt --signing-key <FPR> --origin "Example" --suite stable \
      --component main --arch amd64 --arch arm64 [--valid-days 7]
santa repo create el9 --type rpm --signing-key <FPR> --arch x86_64 --arch aarch64 \
      --trusted-key <PACKAGE-SIGNING-FPR>
santa repo create tools --type generic --signing-key <FPR>
santa channel create deb testing
santa channel create deb stable

santa artifact import --format deb ./example_1.0-1_amd64.deb
santa artifact import --format rpm ./example-1.0-1.el9.x86_64.rpm
santa artifact import --format generic --name tool --pkg-version 1.0 --variant linux-amd64 \
      --filename tool-1.0.tar.gz ./tool-1.0.tar.gz

santa draft add deb testing --component main sha256:<digest>
santa snapshot create deb testing                 # prints snap-…
santa publish deb testing --snapshot snap-…
santa promote deb testing stable --snapshot snap-…   # copies into the stable draft only
santa publish deb stable --snapshot snap-… --idempotency-key release-42
santa rollback deb stable --snapshot snap-<older>
santa publish deb stable --refresh                # re-sign before Valid-Until expires
```

Rules enforced on import/membership: DEB control data is validated and
`Filename`/`Size`/hash fields are computed by Santa; RPMs must carry a valid
header signature from a key trusted *for that repository*, a matching
SHA-256 header digest and a matching signed payload digest (packages from
rpm < 4.14 without payload digests are rejected); a package coordinate (APT
name/version/arch, RPM NEVRA, generic name/version/variant/filename) can never
refer to different bytes in a repository's history.

Public URLs (relative to the serve root): `apt/<repo>/<channel>/`,
`rpm/<repo>/<channel>/`, `generic/<repo>/<channel>/manifest.json`,
`keys/<FPR>.asc`. Client examples: `packaging/clients/santa.sources`,
`packaging/clients/santa.repo`. Never configure `trusted=yes`,
`--allow-unauthenticated`, `gpgcheck=0` or `repo_gpgcheck=0`.

Generic consumers verify downloads with the exact-byte manifest:

```sh
santa verify --manifest manifest.json --signature manifest.json.asc --key repo.asc --artifact tool-1.0.tar.gz
# or independently: gpg --verify manifest.json.asc manifest.json, then compare sha256/size
```

## 5. Freshness, refresh and transitions

* APT metadata carries `Valid-Until` (default 7 days). **A stopped management
  service cannot refresh metadata**: schedule `santa publish <repo> <channel>
  --refresh` (e.g. daily) and watch `santa status`, which warns 48 h before
  expiry and reports `degraded` once expired.
* Generic manifests carry `expires_at` (default 30 days); `santa verify`
  rejects expired manifests.
* Standard RPM-MD has no expiry; signed `repomd.xml` with a monotonic
  `<revision>` is auditable but standard clients do not enforce freshness or
  rollback protection. Use HTTPS, sensible `metadata_expire`, and monitoring.
* Requests can straddle a generation switch. Mutable entrypoints
  (`InRelease`, `Release`, `repomd.xml`, manifests, keys, plain index
  aliases) are served `Cache-Control: no-cache` with a strong `ETag` (the
  identity of the published file object) and **no** `Last-Modified`: their
  modification time cannot prove that a representation is unchanged
  (several generations per second, staging before the switch, clock
  changes), so `If-Modified-Since` alone never yields `304` for them
  (RP-03, v0.1.1; v0.1.0 used future modification times, D-11, now
  removed). Content-addressed paths are `immutable` and keep a
  `Last-Modified`, never later than `Date`. A client that fetches `Release`
  and `Release.gpg` (or `repomd.xml` and its `.asc`) from different
  generations fails signature verification **closed**; retrying the refresh
  succeeds. APT may also resume a partial `InRelease` with a range request
  after a switch and fail closed in the same way. Supported clients never
  accept mixed content.

## 6. Retention and garbage collection

Superseded generations are retained for `max(retention.min_days (14),
metadata validity + client_grace_hours (24h))` **counted from the moment
they are superseded** (not from their creation or publication), and their
immutable paths are carried into newer generations meanwhile. The same rule
is used on receiving hosts (§7), on rollback (a rollback supersedes the
current generation like any publication) and after crash recovery (the
recorded supersession time is the recovery time, which only lengthens
retention). `santa gc plan` is non-destructive;
`santa gc apply --plan <id> --yes` revalidates every item and refuses stale
plans. GC never deletes artifacts referenced by drafts, snapshots or
coordinate history, the active generation, or pinned snapshots.

## 7. Export, mirrors and disconnected sites

```sh
santa export <pub-id> --output ./publication.tar        # signed inventory + files
tar -C /srv/www -xf publication.tar                      # any static HTTP server, no symlinks
# or, on a receiving host managed by santa serve (no catalog needed there):
santa activate --bundle publication.tar --root /var/lib/santa/published --key repo.asc
```

`activate` verifies the inventory signature against an independently
obtained key, every path/size/digest, rejects unexpected entries and links,
verifies the native signed metadata chain, refuses expired metadata and any
revision that is not newer than the active one (`--allow-older` for a
deliberate downgrade), and switches the channel pointer atomically. Before
switching it records the supersession time in the previously active
generation (`.santa-superseded.json`); retention then follows the §6 rule
(`--retain-days`, `--client-grace-hours`), the active generation is never
removed, and only generations whose recorded deadline has passed are
deleted. Activations on one root are serialized by a lock; leftovers of an
interrupted activation are cleaned up by the next one. Static mirrors must keep the same cache semantics
(`no-cache` for entrypoints) and retention; an extracted tarball alone has no
history of older generations.

Generic HTTP servers derive their own validators: many build the `ETag`
from modification time and size and send `Last-Modified`. Since v0.1.1
Santa no longer writes future modification times (RP-03), so two
publications of the same size within one second could, in theory, give a
mirror's client a stale `304` for `InRelease`/`repomd.xml`. Clients still
verify signatures and fail closed on mixed metadata; to avoid even that,
configure the mirror to revalidate entrypoints by content (e.g. disable
`If-Modified-Since` handling or use content-based `ETag`s for
`InRelease`, `Release*`, `repomd.xml*`, `manifest.json*`) or do not publish
more than once per second.

## 8. Remote management (mTLS)

Enable `[remote]` in `manage.toml` with a server certificate, a client CA and
an explicit `[[remote.clients]]` mapping of certificate SHA-256 fingerprints
to `reader`, `publisher` or `administrator`. Fingerprint:
`openssl x509 -in client.pem -outform der | sha256sum`. Clients:

```sh
santa --endpoint https://repo-admin.example.org:8443 --ca-cert ca.pem \
      --client-cert ci.pem --client-key ci.key repo list --json
```

Certificates outside the CA fail the TLS handshake; CA-valid but unmapped
certificates get HTTP 403 and are audited. **Revocation/rotation**: remove or
replace the mapping (and/or the CA) and restart `santa manage`; restart
terminates existing connections. The systemd unit restricts IP access to
loopback; widen `IPAddressAllow` deliberately when enabling remote access.

## 9. Key rotation and compromise response

1. Generate the new key; restart `santa manage` so both keys are loaded.
2. Distribute the new public key to clients through the authenticated channel
   **before** using it; clients may trust both during the overlap.
3. Switch the repository: `santa repo set-signing-key <repo> --signing-key
   <NEW-FPR>` (administrator, audited), then `santa publish <repo> <channel>
   --refresh` for every channel. Existing generations keep their signatures.
4. After the overlap, remove the old key from clients deliberately.

On compromise: stop signing with the key, publish fresh metadata with a new
key, and notify consumers out of band. Offline clients cannot learn about
revocation; APT `Valid-Until` bounds replay of old APT metadata, RPM-MD has no
such bound.

### 9a. Package-signing (RPM) trust: withdrawal and compromise response

Package-signing keys are upstream authorities, separate from repository
metadata signing keys. Trust is evaluated in two distinct steps:

* **Historical verification** at import: the RPM header signatures are
  verified against the loaded certificates and, for every signature that
  verifies, the record keeps the **signer identity** — the primary
  certificate fingerprint *and* the fingerprint of the key that actually
  made the signature (the primary key or a signing subkey), both derived
  from the successful verification, never from issuer hints. The
  verification record is kept permanently as evidence.
* **Current authorization** at every admission and publication boundary —
  draft replacement, snapshot creation, promotion, publication, refresh,
  rollback and export. An RPM is admissible only if, for at least one
  recorded signer identity, the certificate is in the repository's
  `trusted_keys` and loaded from `trusted_keys_dir`, its primary key is not
  revoked and not expired, and the **specific signing key** is still part
  of the certificate, validly bound, signing-capable, within the algorithm
  policy (Ed25519 or RSA ≥ 2048 bits), not revoked and not expired. These
  checks run under the management writer lock, so a trust change cannot
  interleave with a publication.

**Signature time versus authorization.** Any verified revocation of the
signing key (or of its primary key) withdraws authorization for *every*
signature made by that key, regardless of when the signature was created
and regardless of the revocation reason (Santa does not apply the "soft
revocation" rule under which signatures made before a *superseded* or
*retired* revocation remain valid). Expiry is evaluated at the time of the
operation: packages signed by a key that has since expired are not
admitted again until the certificate's expiry is extended. A signature that
was valid when it was made is therefore historical evidence only, not
permanent permission to publish.

**Certificate updates.** Every `.asc` file in `trusted_keys_dir` is loaded;
several copies of the same certificate are **merged** (signatures and
subkeys are only added), so an older copy next to a newer one cannot hide a
revocation. Every verified revocation that `santa manage` has once loaded is
recorded in the catalog (`key_revocations`, audit
`trust.revocation_recorded`) and re-applied at every start (audit
`trust.revocation_reapplied`, warning in the log). As long as **the catalog
that recorded the revocation is kept**, replacing a certificate by an older
copy, or restoring an old certificate file, cannot resurrect a revoked key.

**Limit: restoring history.** The catalog knows exactly the revocations it
recorded up to its own point in time, and `santa backup` does not contain
`trusted_keys_dir`. If a catalog backup taken *before* a revocation is
restored *together with* certificate files of the same age, nothing on the
host knows the revocation any more and the revoked key — and every package
it signed — **is authorized again**; repository-scoped withdrawals made with
`set-trusted-keys` after the backup are lost in the same way. Santa cannot
reconstruct revocations or withdrawals that are absent from the restored
material. Recovery therefore must follow the procedure in §10, which
installs current trust material before `santa manage` starts. Revocation is
permanent: a compromised key is replaced by a new key (new subkey or new
certificate), never "un-revoked".
Certificates are read only at startup; changing them requires a restart,
which holds the exclusive root lock.

**Key rotation.** Add the new signing subkey (or the new certificate) to
`trusted_keys_dir` and restart; RPMs signed by the new key are admitted,
RPMs signed by the old key remain admissible until that key is revoked,
expires or its certificate is withdrawn. A new certificate (new primary
fingerprint) must also be added to the repository with
`santa repo set-trusted-keys`.

**Records without key identity.** RPM records written before v0.1.0-rc.3
carry only primary fingerprints. At startup their stored header signatures
are verified again (header only) against the loaded certificates and the
verified identities are added (audit `artifact.signers_reverified`). If
that is not possible — certificate missing, key revoked — the record keeps
no key identity and the package is refused at every boundary with
`signer_evidence_incomplete`; Santa never infers which key signed. Re-import
of the identical bytes verifies them again and adds any identity that
verifies now (records are only extended).

Compromise response for a package-signing key:

1. Withdraw it:
   * a compromised **signing subkey**: add the certificate update that
     carries the subkey revocation to `trusted_keys_dir` and restart
     `santa manage` (other subkeys of the certificate stay usable);
   * a compromised **certificate** (primary key): add its revocation
     certificate, or remove the certificate file, and restart; and/or
   * `santa repo set-trusted-keys <repo> --trusted-key <REMAINING-FPR>…`
     for every repository that trusted it (administrator, audited; takes
     effect immediately, no restart).
2. From now on drafts, snapshots, promotions, publications (including
   `--refresh` and rollback) and exports containing affected RPMs are refused
   with `untrusted_signer` (the message names the key and the reason, e.g.
   `revoked_key`) and list the affected digests.
3. `santa status` reports channels whose *current* publication still contains
   affected RPMs (`package_trust_warnings`, status `degraded`);
   `santa artifact show <64-hex digest>` lists per signing key whether it
   is currently usable (give the digest **without** the `sha256:` prefix;
   see the known issue in §12). Remove affected packages from the draft, snapshot and publish.
4. Notify consumers out of band.

**Limitations (revocation cannot reach what has already left Santa):**

* Clients that already downloaded or installed affected packages are not
  affected. Clients must remove or revoke the compromised key in their own
  rpm keyring to stop trusting signatures made with it.
* Published generations are never rewritten. The current publication keeps
  serving affected packages until a new publication without them is made;
  superseded generations stay reachable for the retention window (S-062:
  at least `retention.min_days` and the metadata validity plus client
  grace), because removing them early would break clients in the middle of
  an update. Santa does not shorten retention on compromise. To stop
  serving an affected file sooner, the operator must take the serving tree
  or the host offline; this is an explicit operational decision outside
  Santa's retention guarantees.
* RPM-MD metadata has no expiry; mirrors, caches and static exports can
  keep serving old signed metadata.

Existing artifacts, snapshots and published generations are never
rewritten; historical verification records are kept as evidence.

## 10. Backup and recovery

```sh
systemctl stop santa-manage                          # quiesce (lock required)
sudo -u santa-manage santa backup --config /etc/santa/manage.toml --output /backup/santa-$(date +%F)
santa backup-verify /backup/santa-2026-12-14          # dry-run integrity check
systemctl start santa-manage
```

Backups contain the catalog (SQLite online backup API, including the
recorded revocations and the repositories' `trusted_keys`), referenced
objects and a digest manifest — **not** signing keys, **not**
`trusted_keys_dir`, not the published tree. Back up `keys_dir` separately
and protected (it holds private keys). Static exports preserve publications
but not drafts or audit history. `santa manage` on start removes interrupted
uploads, converges interrupted publications to the committed pointer (or
discards uncommitted generations) and marks interrupted operations; check
`santa operation <id>` after a client timeout.

### 10a. Recovery procedure

A restored catalog and any restored certificate files describe trust **as
it was at backup time**. Revocations and trust withdrawals made later are
not in them (§9a, "Limit: restoring history"). Recover in this order:

1. **Keep publication disabled.** Stop scheduled `publish --refresh` jobs
   and other automation, disable the remote management listener (remove the
   `[remote]` section) so no publisher can connect, and do not publish,
   refresh, roll back or promote until step 6 succeeds. `santa serve` may
   keep serving the existing published tree, or stay stopped.
2. **Restore catalog and artifacts** onto an empty private root and provision
   the repository signing key(s):
   ```sh
   sudo -u santa-manage santa restore --config /etc/santa/manage.toml --from /backup/santa-2026-12-14
   sudo -u santa-manage santa check --config /etc/santa/manage.toml   # catalog + objects
   ```
3. **Obtain current trust material through an independently trusted
   channel**: the current certificate of every package-signing authority,
   including every revocation (primary-key and subkey revocations) issued
   since the backup — from the authority itself or your own key-management
   records, **not** from the backup that is being restored.
4. **Install it before the first start.** Replace the contents of
   `trusted_keys_dir` with the current certificates (root- or
   `santa-manage`-owned, mode 0644), then start `santa manage`. At start the
   revocations are verified and recorded (audit
   `trust.revocation_recorded`), and RPM records are re-evaluated against
   them.
5. **Reconcile trust policy and signer evidence.** For every repository
   compare `santa repo show <repo>` (`trusted_keys`) with the current policy
   and re-apply withdrawals with `santa repo set-trusted-keys`. Check
   `santa keys` (loaded certificates) and the startup log for
   `stored RPM could not be re-verified` (records left without signer
   evidence are refused until re-imported).
6. **Verify current publication authorization.** `santa status` must report
   no `package_trust_warnings`; for warned channels, remove the affected
   artifacts from the draft, snapshot and publish (step 7) a generation
   without them. Spot-check affected artifacts with `santa artifact show
   <64-hex digest>` (`currently_usable` per signing key).
7. **Resume publication** only then: re-enable remote management and
   automation, and `santa publish <repo> <channel> --refresh` to reconstruct
   the published pointers.

**If current trust information cannot be established** (the authority is
unreachable, the key-management records are lost), **publication must stay
disabled.** Santa cannot tell a stale certificate from a current one, and
publishing with stale trust material can re-authorize revoked keys.

Schema policy: the catalog records its schema version; a newer schema is
refused (no downgrade); migrations write a consistent backup first
(`private/backups/catalog-v<N>-<time>.sqlite3`). Since v0.1.0-rc.3 the
schema is v2; earlier pre-release binaries refuse it.

## 11. Limits (defaults)

| Limit | Default |
|---|---|
| artifact size | 2 GiB |
| decoded metadata per package | 32 MiB |
| control archive entries | 1024 |
| list page size | ≤ 1000 |
| concurrent imports | 4 (HTTP 429 beyond) |
| staging quota | 8 GiB; disk reserve 1 GiB (507 when violated) |
| JSON request body | 4 MiB |
| HTTP header budget | 16 KiB |
| connections per listener class | 128 (`max_connections`; public; management Unix socket and remote mTLS each have their own 128) |
| connections per peer address | 32 (`max_connections_per_ip`, 0 = unlimited; public and remote management; IPv4 per address, IPv6 per /64 prefix, IPv4-mapped IPv6 counts as IPv4; admitted and waiting connections both count) |
| waiting connections | 64 (`max_pending_connections`, 0 = refuse at once when all slots are busy) |
| admission wait | 10 s (`admission_wait_secs`): how long one waiting connection waits for a free or reclaimed slot before `503` |
| header / idle-keep-alive timeout | 10 s (`header_timeout_secs`) |
| no-progress deadline | 30 s (`idle_timeout_secs`): a pending response write or an upload body that makes no progress for this long ends the connection |
| reclaim under pressure | when all slots are taken, the connection with no progress for the longest time (≥ `evict_idle_secs`, 5 s) is closed for a waiting one |
| JSON body deadline | 30 s (`body_timeout_secs`) |
| management connection lifetime | 3600 s (`request_timeout_secs`); the public server has no total-duration limit |

**Availability model.** The public server distinguishes stalled from
progressing clients: transfers that keep making progress, however slowly
and however long, are never cut (no minimum download rate); stalled, idle
and half-open connections are ended by the no-progress and header deadlines
and are reclaimed first when capacity is exhausted.

Admission is decided without delaying the accept loop:

1. a free slot → the connection is served at once;
2. the peer already holds `max_connections_per_ip` (admitted + waiting) →
   immediate `503 Service Unavailable` with `Retry-After: 5`;
3. all slots busy → the connection waits in a bounded queue
   (`max_pending_connections`) for at most `admission_wait_secs`, while
   stalled connections are reclaimed; it then gets a slot or `503`;
4. queue full → immediate `503`.

Every waiting connection waits independently: a burst of new clients is
answered within `admission_wait_secs` each, not one after another. At most
`max_connections` + `max_pending_connections` client sockets are held (plus
one open file per serving connection); TLS connections that cannot be
admitted are closed without a response.

**Sizing and deployment guidance.**

* *Package-manager concurrency.* APT uses one connection per host by
  default; DNF/dnf5 download in parallel (`max_parallel_downloads`, default
  3); Zypper's concurrency was not measured. A single host therefore needs
  few slots; 32 per address leaves room for about ten concurrent DNF
  clients behind one address.
* *NAT gateways and shared egress.* All clients behind one public IPv4
  address (or one IPv6 /64) share `max_connections_per_ip`. Raise it, or set
  0, when a large site updates through one gateway; `max_connections` then
  remains the global bound.
* *Reverse proxies and load balancers.* Behind a proxy every request
  arrives from the proxy's address, so the per-address cap would limit the
  whole proxy: set `max_connections_per_ip = 0` and enforce per-client
  limits in the proxy. Santa does not evaluate `X-Forwarded-For`.
* *Overload responses.* Refusals are `503` with `Retry-After: 5` and
  `Connection: close`. Package managers retry failed downloads only a
  limited number of times (APT: `Acquire::Retries`; DNF/dnf5: per download)
  and can fail an operation when requests keep being refused (measured in
  `docs/evidence/remediation-rc3/overload-*.log`). `Retry-After` does **not**
  guarantee that a package manager recovers. A 503 never weakens
  verification: a refused `repomd.xml.asc` makes DNF fail closed.
* *Sizing.* Each serving connection costs a socket, an open file and some
  buffer memory (measured: 18–19 MiB serve peak RSS in total at 64
  concurrent 512 MiB downloads); raise `max_connections` (and the process's open-file limit)
  for large fleets, and keep `max_pending_connections` at least as large as
  the expected burst of simultaneous new clients.
* *Disabling.* `max_connections_per_ip = 0` disables the per-address cap;
  `max_pending_connections = 0` disables waiting (immediate `503` when
  full). `max_connections` cannot be disabled.

**Inherent limits.** Capacity is finite. Clients that keep reading — even
slowly — are legitimate by this model and are never cut, so enough such
clients (for example 128 connections from four addresses, or from four IPv6
/64 prefixes, each reading about 32 KiB/s) can hold every slot; new clients
then get `503` after `admission_wait_secs`. The per-address cap and the
progress model raise the cost of such an attack (sustained bandwidth and
several addresses) but are **not a complete denial-of-service defense**:
they do not withstand volumetric or widely distributed attacks. For hostile
environments size `max_connections`, and put network controls or a
filtering proxy in front. Management authorization is decided from method
and path **before** any request body is read, and local Unix-socket
administration has capacity, a wait queue and import slots of its own, so
remote clients cannot lock out local recovery.

## 12. Security boundaries and residual risks

* The serving role has no catalog, keys, staging, socket or write access; a
  compromise of `santa serve` cannot sign or alter content (clients verify
  signatures independently).
* The management process holding the signing key is part of the signing
  trust boundary. A compromised administrator or publisher identity can
  publish validly signed malicious content; Santa does not judge software.
* Audit records are local operational evidence, not tamper-proof against a
  compromised management account.
* Out of scope: compromised kernel/root, compromised client trust stores,
  volumetric denial of service. Generic hosting of installers implies no
  Authenticode or update protocol validation.
* Remaining v0.1.0 limitations: revocation of remote client certificates requires a
  restart; RPM delta/module/advisory metadata and source packages are not
  supported; APT `Contents` indexes are not generated.
* Restoring a catalog backup together with backup-age certificates can
  re-authorize keys revoked after the backup (§9a, §10a); follow the
  recovery procedure.
* Fixed in v0.1.1 (RP-01): `santa artifact show` accepts `sha256:<hex>`
  and the bare 64-hex digest; other input is rejected locally (exit 2).
* A lookup race that persists through all 32 `openat2` attempts is answered
  `503` with `Cache-Control: no-store` and `Retry-After: 1` (MB-2, v0.1.1;
  v0.1.0 answered 404). It is transient; the hint is not a guarantee that a
  client recovers.
* `santa serve` in `openat2` mode requires procfs (§2) and refuses to start
  without it.
* Fixed in v0.1.1 (RP-03): `Last-Modified` is never later than `Date`;
  publication no longer writes future modification times.
