# Santa operator guide

This guide covers installation, configuration, trust bootstrap, daily
publishing, key rotation, mirrors, backup/recovery, limits and the security
boundaries of Santa v0.1.0. The normative product contract is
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

* Linux x86_64 or aarch64, kernel ≥ 5.6 recommended (`openat2` is used for
  path containment; older kernels or seccomp filters use a logged
  canonical-path fallback). Any POSIX filesystem; the published tree must be a
  single filesystem (atomic `rename(2)` of the channel pointer).
* No runtime dependencies: one static executable. No reprepro, aptly,
  createrepo_c, dpkg, rpm, GnuPG, Python, database server or web server.

```sh
# verify the release artifact first (see RELEASE notes / SHA256SUMS signature)
install -m 0755 santa-0.1.0-x86_64-linux-musl /usr/local/bin/santa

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

Supported and tested profile: OpenPGP v4, EdDSA/Ed25519, SHA-512 digests
(verified by gpgv, sqv, DNF4/librepo, DNF5, Zypper). RPM package signatures
from Ed25519 and RSA (≥ 2048) keys with SHA-256 or stronger are verified;
SHA-1/MD5 are rejected.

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
* Requests can straddle a generation switch. Mutable entrypoints are served
  `Cache-Control: no-cache` with strictly increasing `Last-Modified`;
  content-addressed paths are `immutable`. A client that fetches `Release`
  and `Release.gpg` (or `repomd.xml` and its `.asc`) from different
  generations fails signature verification **closed**; retrying the refresh
  succeeds. APT may also resume a partial `InRelease` with a range request
  after a switch and fail closed in the same way. Supported clients never
  accept mixed content.

## 6. Retention and garbage collection

Superseded generations are retained for `max(retention.min_days (14),
valid_days + client_grace_hours (24h))` and their immutable paths are carried
into newer generations meanwhile. `santa gc plan` is non-destructive;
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
verifies the native signed metadata chain, and switches the channel pointer
atomically while retaining recently active immutable paths
(`--retain-days`). Static mirrors must keep the same cache semantics
(`no-cache` for entrypoints) and retention; an extracted tarball alone has no
history of older generations.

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

## 10. Backup and recovery

```sh
systemctl stop santa-manage                          # quiesce (lock required)
sudo -u santa-manage santa backup --config /etc/santa/manage.toml --output /backup/santa-$(date +%F)
santa backup-verify /backup/santa-2026-12-14          # dry-run integrity check
systemctl start santa-manage
# restore onto an empty private root, then provision the signing key(s):
sudo -u santa-manage santa restore --config /etc/santa/manage.toml --from /backup/santa-2026-12-14
sudo -u santa-manage santa check --config /etc/santa/manage.toml   # catalog + objects
santa publish <repo> <channel> --refresh             # reconstruct published pointers
```

Backups contain the catalog (SQLite online backup API), referenced objects and
a digest manifest — not signing keys, not the published tree. Static exports
preserve publications but not drafts or audit history. `santa manage` on
start removes interrupted uploads, converges interrupted publications to the
committed pointer (or discards uncommitted generations) and marks interrupted
operations; check `santa operation <id>` after a client timeout.

Schema policy: the catalog records its schema version; a newer schema is
refused (no downgrade); migrations write a consistent backup first.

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
| connections per listener | 128 |
| header / request timeout | 10 s / 3600 s |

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
