//! Management core: owns the catalog, CAS, staging, signing keys and the
//! published tree. All mutations are serialized by a single writer lock
//! (lock order: `writer` → `db`). Network I/O never happens while either lock
//! is held; uploads are streamed to staging before `import_commit` is called.

pub mod artifacts;
pub mod export;
pub mod gc;
pub mod publish;
pub mod repos;
mod trust;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::catalog;
use crate::config::{ManageConfig, Scope};
use crate::error::{Error, Kind, Result};
use crate::fsutil;
use crate::openpgp::{SigningKey, TrustSet};
use crate::util::now_unix;

/// Authenticated caller identity.
#[derive(Debug, Clone)]
pub struct Actor {
    /// e.g. `local:uid=1000` or `mtls:ci-publisher`.
    pub id: String,
    pub scope: Scope,
    pub request_id: String,
}

impl Actor {
    pub fn require(&self, s: Scope) -> Result<()> {
        if self.scope >= s {
            Ok(())
        } else {
            Err(Error::forbidden(format!(
                "operation requires {} scope",
                s.as_str()
            )))
        }
    }
    /// Identity for local-only administrative commands and recovery.
    pub fn system(what: &str) -> Self {
        Actor {
            id: format!("system:{what}"),
            scope: Scope::Administrator,
            request_id: crate::util::new_id("req"),
        }
    }
}

/// Paginated list response.
#[derive(Debug, Serialize)]
pub struct Page<T: Serialize> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

pub struct Manager {
    pub cfg: ManageConfig,
    db: Mutex<Connection>,
    writer: Mutex<()>,
    keys: RwLock<BTreeMap<String, Arc<SigningKey>>>,
    trusted: RwLock<TrustSet>,
    pub(crate) staging_bytes: AtomicU64,
    _lock: fs::File,
    #[cfg(any(test, feature = "fault-injection"))]
    fault: Mutex<Option<String>>,
    private: PathBuf,
    published: PathBuf,
}

impl std::fmt::Debug for Manager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Manager")
    }
}

/// Acquires the exclusive management lock for a private root. Used by the
/// manage process and by local-only maintenance commands (backup/restore).
pub fn acquire_root_lock(private_root: &Path) -> Result<fs::File> {
    let p = private_root.join("manage.lock");
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&p)
        .map_err(|e| Error::io("open lock file", e))?;
    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
    rustix::fs::flock(&f, rustix::fs::FlockOperation::NonBlockingLockExclusive).map_err(|_| {
        Error::new(
            Kind::Conflict,
            "root_locked",
            "another management process holds the lock for this private root",
        )
    })?;
    Ok(f)
}

/// Published files must be readable by the separate serving identity, so the
/// management process uses umask 022. Every private path (catalog, objects,
/// staging, exports, keys) is created with an explicit restrictive mode.
pub fn set_publish_umask() {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
}

/// Creates the private and published directory layout if missing, with
/// restrictive modes. Existing directories are validated, not modified.
pub fn init_layout(cfg: &ManageConfig) -> Result<()> {
    let p = &cfg.paths;
    for (d, mode) in [
        (p.private_root.clone(), 0o700),
        (p.private_root.join("objects"), 0o700),
        (p.private_root.join("objects/sha256"), 0o700),
        (p.private_root.join("staging"), 0o700),
        (p.private_root.join("exports"), 0o700),
        (p.private_root.join("backups"), 0o700),
        (p.published_root.clone(), 0o755),
        (p.published_root.join(".staging"), 0o700),
        (p.published_root.join(".generations"), 0o755),
        (p.published_root.join("keys"), 0o755),
        (p.keys_dir.clone(), 0o700),
        (p.trusted_keys_dir.clone(), 0o755),
    ] {
        if !d.exists() {
            fs::create_dir_all(&d).map_err(|e| Error::io("create directory", e))?;
            fs::set_permissions(&d, fs::Permissions::from_mode(mode))
                .map_err(|e| Error::io("chmod", e))?;
        }
    }
    for f in ["apt", "rpm", "generic"] {
        let d = p.published_root.join(f);
        if !d.exists() {
            fs::create_dir(&d).map_err(|e| Error::io("create directory", e))?;
            fs::set_permissions(&d, fs::Permissions::from_mode(0o755))
                .map_err(|e| Error::io("chmod", e))?;
        }
    }
    let marker = p.published_root.join(".santa-published");
    if !marker.exists() {
        fsutil::write_atomic(&marker, b"santa-published 1\n", 0o644)?;
    }
    Ok(())
}

fn validate_layout(cfg: &ManageConfig) -> Result<(PathBuf, PathBuf)> {
    let p = &cfg.paths;
    let private = fsutil::canonical_dir(&p.private_root, "private_root")?;
    let published = fsutil::canonical_dir(&p.published_root, "published_root")?;
    let keys = fsutil::canonical_dir(&p.keys_dir, "keys_dir")?;
    let trusted = fsutil::canonical_dir(&p.trusted_keys_dir, "trusted_keys_dir")?;
    // Reject path aliases that defeat role separation (symlinks, bind tricks).
    if private.starts_with(&published) || published.starts_with(&private) {
        return Err(Error::invalid(
            "invalid_layout",
            "private and published roots overlap",
        ));
    }
    if keys.starts_with(&published) || trusted.starts_with(&published) {
        return Err(Error::invalid(
            "invalid_layout",
            "key directories must not be under the published root",
        ));
    }
    if private != p.private_root || published != p.published_root {
        return Err(Error::invalid(
            "invalid_layout",
            "configured roots must be canonical paths (no symlinks)",
        ));
    }
    check_trust_dir(&trusted)?;
    fsutil::check_dir_security(&private, "private_root", true)?;
    fsutil::check_dir_security(&keys, "keys_dir", true)?;
    fsutil::check_dir_security(&published, "published_root", false)?;
    for sub in ["objects", "staging", "exports"] {
        fsutil::check_dir_security(&private.join(sub), sub, true)?;
    }
    if !published.join(".santa-published").is_file() {
        return Err(Error::invalid(
            "invalid_layout",
            "published_root is not initialized (missing marker)",
        ));
    }
    Ok((private, published))
}

/// R-18: trust anchors must not be injectable by other users: the directory
/// and every certificate file in it must be owned by root or the management
/// user and not be writable by group or others.
fn check_trust_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let me = rustix::process::geteuid().as_raw();
    let ok =
        |m: &fs::Metadata| (m.uid() == 0 || m.uid() == me) && m.permissions().mode() & 0o022 == 0;
    let dm = fs::symlink_metadata(dir).map_err(|e| Error::io("trusted_keys_dir", e))?;
    if !dm.is_dir() || !ok(&dm) {
        return Err(Error::invalid(
            "invalid_layout",
            "trusted_keys_dir must be a directory owned by root or the management user and not group/other writable",
        ));
    }
    for e in fs::read_dir(dir)
        .map_err(|e| Error::io("read trusted_keys_dir", e))?
        .flatten()
    {
        if e.path().extension().and_then(|x| x.to_str()) != Some("asc") {
            continue;
        }
        let m = fs::symlink_metadata(e.path()).map_err(|e| Error::io("stat trusted key", e))?;
        if !m.is_file() || !ok(&m) {
            return Err(Error::invalid(
                "invalid_layout",
                "trusted certificate files must be regular files owned by root or the management user and not group/other writable",
            ));
        }
    }
    Ok(())
}

fn load_signing_keys(dir: &Path) -> Result<BTreeMap<String, Arc<SigningKey>>> {
    let mut out = BTreeMap::new();
    for e in fs::read_dir(dir).map_err(|e| Error::io("read keys_dir", e))? {
        let e = e.map_err(|e| Error::io("read keys_dir", e))?;
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("key") {
            continue;
        }
        let m = fs::symlink_metadata(&path).map_err(|e| Error::io("stat key", e))?;
        if !m.is_file() || m.permissions().mode() & 0o077 != 0 {
            return Err(Error::invalid(
                "invalid_key",
                "signing key files must be regular files with mode 0600 or 0400",
            ));
        }
        let text = fs::read_to_string(&path).map_err(|e| Error::io("read key", e))?;
        let k = SigningKey::from_armored(&text)?;
        out.insert(k.fingerprint().to_string(), Arc::new(k));
    }
    Ok(out)
}

fn load_trusted(dir: &Path) -> Result<TrustSet> {
    let mut t = TrustSet::new();
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| Error::io("read trusted_keys_dir", e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("asc"))
        .collect();
    files.sort();
    for p in files {
        let data = fs::read(&p).map_err(|e| Error::io("read trusted key", e))?;
        t.add_certs(&data)?;
    }
    Ok(t)
}

impl Manager {
    /// Opens a management root: validates layout, takes the process lock,
    /// opens and migrates the catalog, loads keys and reconciles state.
    pub fn open(cfg: ManageConfig) -> Result<Arc<Self>> {
        cfg.validate()?;
        set_publish_umask();
        let (private, published) = validate_layout(&cfg)?;
        let lock = acquire_root_lock(&private)?;
        let mut db = catalog::open(&private.join("catalog.sqlite3"))?;
        let _ = fs::set_permissions(
            private.join("catalog.sqlite3"),
            fs::Permissions::from_mode(0o600),
        );
        catalog::migrate(&mut db, &private.join("backups"))?;
        catalog::check_integrity(&db)?;
        let keys = load_signing_keys(&cfg.paths.keys_dir)?;
        let trusted = load_trusted(&cfg.paths.trusted_keys_dir)?;
        let m = Arc::new(Manager {
            cfg,
            db: Mutex::new(db),
            writer: Mutex::new(()),
            keys: RwLock::new(keys),
            trusted: RwLock::new(trusted),
            staging_bytes: AtomicU64::new(0),
            _lock: lock,
            #[cfg(any(test, feature = "fault-injection"))]
            fault: Mutex::new(None),
            private,
            published,
        });
        m.publish_public_keys()?;
        m.sync_revocations()?;
        m.backfill_signer_identities()?;
        m.reconcile()?;
        Ok(m)
    }

    /// Sets an in-process fault for this instance (tests only).
    #[cfg(any(test, feature = "fault-injection"))]
    pub fn set_fault(&self, point: Option<&str>) {
        *self.fault.lock().unwrap_or_else(|p| p.into_inner()) = point.map(str::to_string);
    }

    pub(crate) fn fault(&self, name: &str) -> Result<()> {
        #[cfg(any(test, feature = "fault-injection"))]
        {
            let local = self.fault.lock().unwrap_or_else(|p| p.into_inner()).clone();
            crate::faults::point_with(local.as_deref(), name)
        }
        #[cfg(not(any(test, feature = "fault-injection")))]
        {
            crate::faults::point_with(None, name)
        }
    }

    pub fn private_root(&self) -> &Path {
        &self.private
    }
    pub fn published_root(&self) -> &Path {
        &self.published
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn writer(&self) -> MutexGuard<'_, ()> {
        self.writer.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn signing_key(&self, fpr: &str) -> Result<Arc<SigningKey>> {
        self.keys
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(fpr)
            .cloned()
            .ok_or_else(|| {
                Error::unavailable(
                    "signing_key_unavailable",
                    "configured signing key is not loaded",
                )
            })
    }

    pub(crate) fn has_signing_key(&self, fpr: &str) -> bool {
        self.keys
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains_key(fpr)
    }

    pub(crate) fn trusted(&self) -> TrustSet {
        self.trusted
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Writes public certificates of loaded signing keys to `published/keys`.
    fn publish_public_keys(&self) -> Result<()> {
        let keys = self.keys.read().unwrap_or_else(|p| p.into_inner()).clone();
        for (fpr, k) in keys {
            let p = self.published.join("keys").join(format!("{fpr}.asc"));
            let data = k.public_armored()?;
            if fs::read(&p).ok().as_deref() != Some(data.as_bytes()) {
                fsutil::write_atomic(&p, data.as_bytes(), 0o644)?;
            }
        }
        Ok(())
    }

    /// Records an audit event (caller holds no catalog transaction).
    pub(crate) fn audit(
        &self,
        db: &Connection,
        actor: &Actor,
        action: &str,
        target: &str,
        result: &str,
        details: serde_json::Value,
    ) -> Result<()> {
        db.execute(
            "INSERT INTO audit(ts, actor, action, target, request_id, result, details) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![now_unix(), actor.id, action, target, actor.request_id, result, details.to_string()],
        )?;
        Ok(())
    }

    /// Best-effort audit of a failed/denied action.
    pub fn audit_failure(&self, actor: &Actor, action: &str, target: &str, err: &Error) {
        let db = self.db();
        let _ = self.audit(
            &db,
            actor,
            action,
            target,
            "failure",
            serde_json::json!({"code": err.code}),
        );
    }

    /// Startup reconciliation of filesystem and catalog state.
    fn reconcile(&self) -> Result<()> {
        let actor = Actor::system("recovery");
        let _w = self.writer();
        // Interrupted imports: staging files are never referenced.
        let mut removed = 0u64;
        for e in fs::read_dir(self.private.join("staging"))
            .map_err(|e| Error::io("read staging", e))?
            .flatten()
        {
            let _ = fs::remove_file(e.path());
            removed += 1;
        }
        if removed > 0 {
            let db = self.db();
            self.audit(
                &db,
                &actor,
                "import.recover",
                "staging",
                "success",
                serde_json::json!({"removed_files": removed}),
            )?;
        }
        publish::recover(self, &actor)?;
        // Operations that were pending/running when the process stopped.
        let db = self.db();
        let n = db.execute(
            "UPDATE operations SET state='interrupted', updated_at=?1, error=COALESCE(error,'interrupted by restart') WHERE state IN ('pending','running')",
            params![now_unix()],
        )?;
        if n > 0 {
            self.audit(
                &db,
                &actor,
                "operation.recover",
                "operations",
                "success",
                serde_json::json!({"interrupted": n}),
            )?;
        }
        Ok(())
    }

    pub(crate) fn staging_dir(&self) -> PathBuf {
        self.private.join("staging")
    }

    pub(crate) fn object_path(&self, d: &crate::util::Sha256Digest) -> PathBuf {
        let h = d.hex();
        self.private.join("objects/sha256").join(&h[0..2]).join(&h)
    }

    pub(crate) fn reserve_check(&self, incoming: u64) -> Result<()> {
        let reserve = self.cfg.limits.disk_reserve_bytes;
        for root in [&self.private, &self.published] {
            let avail = fsutil::available_bytes(root)?;
            if avail < incoming.saturating_add(reserve) {
                return Err(Error::new(
                    Kind::Storage,
                    "insufficient_storage",
                    "insufficient free space (configured disk reserve would be violated)",
                ));
            }
        }
        Ok(())
    }

    pub fn staging_in_use(&self) -> u64 {
        self.staging_bytes.load(Ordering::SeqCst)
    }

    /// Public fingerprints of signing keys and trusted package keys.
    pub fn keys(&self) -> serde_json::Value {
        let signing: Vec<_> = self
            .keys
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .map(|f| serde_json::json!({"fingerprint": f, "purpose": "repository-signing", "public_path": format!("keys/{f}.asc")}))
            .collect();
        let trusted: Vec<_> = self
            .trusted()
            .fingerprints()
            .into_iter()
            .map(|f| serde_json::json!({"fingerprint": f, "purpose": "rpm-package-trust"}))
            .collect();
        serde_json::json!({"signing_keys": signing, "trusted_package_keys": trusted})
    }

    /// Readiness plus operational status (expiry warnings, capacity).
    pub fn status(&self) -> Result<serde_json::Value> {
        let db = self.db();
        let now = now_unix();
        let warn = now + i64::from(self.cfg.expiry_warning_hours) * 3600;
        let mut st = db.prepare(
            "SELECT r.name, c.name, p.id, p.valid_until FROM channels c JOIN repositories r ON r.id=c.repo_id \
             JOIN publications p ON p.id=c.current_publication WHERE p.valid_until IS NOT NULL AND p.valid_until < ?1 ORDER BY r.name, c.name",
        )?;
        let expiring: Vec<serde_json::Value> = st
            .query_map(params![warn], |r| {
                let vu: i64 = r.get(3)?;
                Ok(serde_json::json!({
                    "repository": r.get::<_, String>(0)?, "channel": r.get::<_, String>(1)?,
                    "publication": r.get::<_, String>(2)?, "valid_until": crate::util::rfc3339(vu),
                    "expired": vu < now,
                }))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let objects: (i64, i64) = db.query_row(
            "SELECT count(*), COALESCE(sum(size),0) FROM artifacts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // Published RPM content whose package-signing key is no longer trusted.
        let mut trust_warnings = Vec::new();
        {
            let current = self.trusted();
            let mut st = db.prepare(
                "SELECT r.name, c.name, p.snapshot_id FROM channels c JOIN repositories r ON r.id=c.repo_id \
                 JOIN publications p ON p.id=c.current_publication WHERE r.format='rpm' ORDER BY r.name, c.name",
            )?;
            let rows: Vec<(String, String, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<std::result::Result<_, _>>()?;
            for (rn, cn, snap) in rows {
                let repo = repos::load_repo(&db, &rn)?;
                let bad = repos::unauthorized_members(&db, &repo, &snap, &current, now)?;
                if !bad.is_empty() {
                    trust_warnings.push(serde_json::json!({"repository": rn, "channel": cn, "snapshot": snap, "untrusted_artifacts": bad,
                        "action": "publish a snapshot without these artifacts; clients may already have downloaded them"}));
                }
            }
        }
        Ok(serde_json::json!({
            "status": if expiring.iter().any(|e| e["expired"] == true) || !trust_warnings.is_empty() { "degraded" } else { "ok" },
            "package_trust_warnings": trust_warnings,
            "metadata_expiry_warnings": expiring,
            "artifacts": {"count": objects.0, "bytes": objects.1},
            "free_bytes": {
                "private": fsutil::available_bytes(&self.private)?,
                "published": fsutil::available_bytes(&self.published)?,
            },
            "staging_bytes_in_use": self.staging_in_use(),
        }))
    }

    /// Operation record by ID.
    pub fn operation(&self, id: &str) -> Result<serde_json::Value> {
        let db = self.db();
        db.query_row(
            "SELECT id, kind, state, target, result, error, actor, created_at, updated_at FROM operations WHERE id=?1",
            params![id],
            |r| {
                let result: Option<String> = r.get(4)?;
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "state": r.get::<_, String>(2)?,
                    "target": r.get::<_, String>(3)?,
                    "result": result.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()),
                    "error": r.get::<_, Option<String>>(5)?, "actor": r.get::<_, String>(6)?,
                    "created_at": crate::util::rfc3339(r.get(7)?), "updated_at": crate::util::rfc3339(r.get(8)?),
                }))
            },
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Error::not_found("operation_not_found", "operation not found"),
            e => e.into(),
        })
    }

    /// Paginated audit history (newest first).
    pub fn audit_page(&self, limit: u32, cursor: Option<&str>) -> Result<Page<serde_json::Value>> {
        let limit = limit.clamp(1, self.cfg.limits.max_page_size);
        let before: i64 = match cursor {
            Some(c) => c
                .parse()
                .map_err(|_| Error::invalid("invalid_cursor", "invalid cursor"))?,
            None => i64::MAX,
        };
        let db = self.db();
        let mut st = db.prepare(
            "SELECT id, ts, actor, action, target, request_id, result, details FROM audit WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let items: Vec<(i64, serde_json::Value)> = st
            .query_map(params![before, i64::from(limit) + 1], |r| {
                let details: String = r.get(7)?;
                Ok((
                    r.get(0)?,
                    serde_json::json!({
                        "id": r.get::<_, i64>(0)?, "time": crate::util::rfc3339(r.get(1)?),
                        "actor": r.get::<_, String>(2)?, "action": r.get::<_, String>(3)?,
                        "target": r.get::<_, String>(4)?, "request_id": r.get::<_, String>(5)?,
                        "result": r.get::<_, String>(6)?,
                        "details": serde_json::from_str::<serde_json::Value>(&details).unwrap_or_default(),
                    }),
                ))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(paginate(items, limit))
    }
}

/// Converts `limit+1` fetched rows into a page with a cursor.
pub(crate) fn paginate<K: ToString, T: Serialize>(mut rows: Vec<(K, T)>, limit: u32) -> Page<T> {
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next_cursor = if more {
        rows.last().map(|(k, _)| k.to_string())
    } else {
        None
    };
    Page {
        items: rows.into_iter().map(|(_, v)| v).collect(),
        next_cursor,
    }
}
