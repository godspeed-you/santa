//! Publication: stage → validate → commit (S-061), refresh and rollback as
//! fresh generations (S-062), retention of immutable paths and crash
//! recovery.
//!
//! Layout inside the published root:
//!
//! ```text
//! .staging/<generation>/                       private (0700 parent), never served
//! .generations/<fmt>/<repo>/<channel>/<gname>/    complete immutable generation trees
//! <fmt>/<repo>/<channel> -> ../../.generations/<fmt>/<repo>/<channel>/<gname>
//! ```
//!
//! The commit point is the same-filesystem `rename(2)` of a new symlink over
//! the channel entry. The catalog is reconciled to that pointer on restart.
//! Every new generation also contains (hard links to) the immutable files of
//! still-retained older generations, so by-hash indexes, checksum-addressed
//! repodata and payload paths referenced by older metadata stay reachable
//! through the mutable channel URL for the retention window.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::repos::{Repo, Settings, channel_path, load_channel, load_repo};
use super::{Actor, Manager};
use crate::backend::generic::{self, GenericInfo, Manifest, ManifestEntry};
use crate::backend::{Format, GeneratedFile, apt, deb, rpm, rpmmd};
use crate::config::Scope;
use crate::error::{Error, Result};
use crate::fsutil;
use crate::openpgp::{SigningKey, TrustSet};
use crate::util::{Sha256Digest, now_unix, rfc3339};

pub const INVENTORY: &str = ".santa-inventory.json";
/// Receiving-side supersession record of a generation (not served).
pub const SUPERSEDED: &str = ".santa-superseded.json";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishRequest {
    #[serde(default)]
    pub snapshot: Option<String>,
    /// Re-sign the current snapshot with fresh metadata.
    #[serde(default)]
    pub refresh: bool,
    #[serde(default)]
    pub expected_publish_revision: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishKind {
    Publish,
    Refresh,
    Rollback,
}

impl PublishKind {
    fn as_str(self) -> &'static str {
        match self {
            PublishKind::Publish => "publish",
            PublishKind::Refresh => "refresh",
            PublishKind::Rollback => "rollback",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InventoryFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub immutable: bool,
    /// Carried over from an older retained generation (still referenced by
    /// superseded metadata); not part of this publication's own content and
    /// therefore not exported.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retained: bool,
}

/// Versioned integrity inventory of one generation (also the export inventory).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub schema_version: u32,
    pub format: String,
    pub repository: String,
    pub channel: String,
    pub publication: String,
    pub generation: String,
    pub snapshot: String,
    pub revision: i64,
    pub issued_at: String,
    pub valid_until: Option<String>,
    pub signing_key: String,
    pub files: Vec<InventoryFile>,
}

impl Inventory {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = serde_json::to_vec(self).unwrap_or_default();
        v.push(b'\n');
        v
    }
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        let inv: Inventory = serde_json::from_slice(b).map_err(|_| {
            Error::verification("invalid_inventory", "inventory does not match schema")
        })?;
        if inv.schema_version != 1 {
            return Err(Error::verification(
                "invalid_inventory",
                "unsupported inventory schema version",
            ));
        }
        let mut seen = BTreeSet::new();
        for f in &inv.files {
            if !fsutil::valid_rel_path(&f.path) || f.path.split('/').any(|s| s.starts_with('.')) {
                return Err(Error::verification(
                    "invalid_inventory",
                    "inventory contains an unsafe path",
                ));
            }
            Sha256Digest::parse(&f.sha256).map_err(|_| {
                Error::verification("invalid_inventory", "inventory contains an invalid digest")
            })?;
            if !seen.insert(f.path.as_str()) {
                return Err(Error::verification(
                    "invalid_inventory",
                    "inventory contains duplicate paths",
                ));
            }
        }
        // Reject file/directory prefix collisions (a path that is both).
        for p in &seen {
            let mut prefix = String::new();
            for seg in p.split('/').collect::<Vec<_>>().iter().rev().skip(1).rev() {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(seg);
                if seen.contains(prefix.as_str()) {
                    return Err(Error::verification(
                        "invalid_inventory",
                        "inventory path is both file and directory",
                    ));
                }
            }
        }
        Ok(inv)
    }
}

pub(crate) fn generation_dir(published: &Path, repo: &Repo, channel: &str, gname: &str) -> PathBuf {
    published
        .join(".generations")
        .join(repo.format.as_str())
        .join(&repo.name)
        .join(channel)
        .join(gname)
}

/// Reads the channel pointer and returns the generation name it points to.
pub(crate) fn current_pointer(published: &Path, repo: &Repo, channel: &str) -> Option<String> {
    let link = published.join(channel_path(repo, channel));
    let t = fs::read_link(link).ok()?;
    t.file_name().and_then(|n| n.to_str()).map(str::to_string)
}

struct Member {
    hex: String,
    placement: String,
    size: u64,
    metadata: serde_json::Value,
}

fn load_members(db: &Connection, snapshot: &str) -> Result<Vec<Member>> {
    let mut st = db.prepare(
        "SELECT m.sha256, m.placement, a.size, a.metadata FROM snapshot_members m JOIN artifacts a ON a.sha256=m.sha256 \
         WHERE m.snapshot_id=?1 ORDER BY m.sha256, m.placement",
    )?;
    let rows = st
        .query_map(params![snapshot], |r| {
            let meta: String = r.get(3)?;
            Ok(Member {
                hex: r.get(0)?,
                placement: r.get(1)?,
                size: r.get::<_, i64>(2)? as u64,
                metadata: serde_json::from_str(&meta).unwrap_or_default(),
            })
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(rows)
}

fn rpm_location(info: &rpm::RpmInfo, d: &Sha256Digest) -> String {
    let name = crate::util::safe_file_component(
        &format!(
            "{}-{}-{}.{}.rpm",
            info.name, info.version, info.release, info.arch
        ),
        200,
    );
    format!("packages/sha256/{}/{}", d.hex(), name)
}

fn meta_err(_: serde_json::Error) -> Error {
    Error::internal("stored artifact metadata cannot be decoded")
}

struct Built {
    inventory: Inventory,
    entrypoints: serde_json::Value,
    valid_until: Option<i64>,
}

/// Context for one generation build.
struct Build<'a> {
    mgr: &'a Manager,
    dir: PathBuf,
    written: BTreeMap<String, bool>,
}

impl Build<'_> {
    fn put(&mut self, f: &GeneratedFile) -> Result<()> {
        if !fsutil::valid_rel_path(&f.path) {
            return Err(Error::internal("generated an unsafe path"));
        }
        let p = self.dir.join(&f.path);
        if self.written.contains_key(&f.path) {
            // Content-addressed paths may already exist via carry-over.
            if f.immutable
                && fs::metadata(&p)
                    .map(|m| m.len() == f.bytes.len() as u64)
                    .unwrap_or(false)
            {
                return Ok(());
            }
            return Err(Error::internal(format!(
                "duplicate generated path {}",
                f.path
            )));
        }
        fsutil::write_new(&p, &f.bytes, 0o644)?;
        self.written.insert(f.path.clone(), f.immutable);
        Ok(())
    }

    /// Places a payload object: hard link from the active generation when the
    /// same content-addressed path exists there, else verified copy from CAS.
    fn place_payload(
        &mut self,
        rel: &str,
        d: &Sha256Digest,
        size: u64,
        active: Option<&(PathBuf, Inventory)>,
    ) -> Result<()> {
        if self.written.contains_key(rel) {
            return Ok(());
        }
        let dst = self.dir.join(rel);
        let linked = match active {
            Some((dir, inv))
                if inv
                    .files
                    .iter()
                    .any(|f| f.path == rel && f.sha256 == d.hex() && f.size == size) =>
            {
                fsutil::link_or_copy(&dir.join(rel), &dst).is_ok()
            }
            _ => false,
        };
        if !linked {
            fsutil::copy_verified(&self.mgr.object_path(d), &dst, d, size, 0o444)?;
        }
        self.written.insert(rel.to_string(), true);
        Ok(())
    }
}

/// Ensures `new` has an mtime (whole seconds) greater than `old`'s.
pub(crate) fn monotonic_mtime(new: &Path, old: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let Ok(om) = fs::metadata(old) else {
        return Ok(());
    };
    let nm = fs::metadata(new).map_err(|e| Error::io("stat", e))?;
    if nm.mtime() <= om.mtime() {
        // utimensat needs ownership, not write permission: published files
        // are read-only (0444) for their owner too.
        let t = rustix::fs::Timespec {
            tv_sec: om.mtime() + 1,
            tv_nsec: 0,
        };
        let ts = rustix::fs::Timestamps {
            last_access: t,
            last_modification: t,
        };
        rustix::fs::utimensat(
            rustix::fs::CWD,
            new,
            &ts,
            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
        )
        .map_err(|e| Error::io("set mtime", e.into()))?;
    }
    Ok(())
}

pub(crate) fn read_inventory(dir: &Path) -> Option<Inventory> {
    let b = fs::read(dir.join(INVENTORY)).ok()?;
    Inventory::from_bytes(&b).ok()
}

/// The single retention rule (S-062), shared by the management catalog and
/// receiving-side activation: a superseded generation and every path it
/// references are retained until `superseded_at + max(min_days, metadata
/// validity + client grace)`. The clock starts at supersession, never at
/// creation or publication.
#[derive(Debug, Clone, Copy)]
pub struct RetentionPolicy {
    pub min_days: u32,
    pub client_grace_hours: u32,
}

impl RetentionPolicy {
    pub fn from_config(cfg: &crate::config::ManageConfig) -> Self {
        RetentionPolicy {
            min_days: cfg.retention.min_days,
            client_grace_hours: cfg.retention.client_grace_hours,
        }
    }
    /// `validity_secs`: metadata validity of the superseded generation
    /// (APT `Valid-Until`/generic `expires_at` minus issue time), if any.
    pub fn retain_until(&self, superseded_at: i64, validity_secs: Option<i64>) -> i64 {
        let min = i64::from(self.min_days) * 86_400;
        let validity = validity_secs
            .map(|v| v.max(0) + i64::from(self.client_grace_hours) * 3600)
            .unwrap_or(0);
        superseded_at.saturating_add(min.max(validity))
    }
}

/// Metadata validity of a generation derived from its inventory.
pub fn inventory_validity(inv: &Inventory) -> Option<i64> {
    let issued = crate::util::parse_rfc3339(&inv.issued_at)?;
    let until = crate::util::parse_rfc3339(inv.valid_until.as_deref()?)?;
    Some(until - issued)
}

fn retention_until(
    cfg: &crate::config::ManageConfig,
    settings: &Settings,
    superseded_at: i64,
) -> i64 {
    RetentionPolicy::from_config(cfg).retain_until(
        superseded_at,
        settings.valid_days().map(|d| i64::from(d) * 86_400),
    )
}

impl Manager {
    /// Publish / refresh / rollback. Returns the operation and publication.
    pub fn publish(
        &self,
        actor: &Actor,
        repo_name: &str,
        channel_name: &str,
        kind: PublishKind,
        req: PublishRequest,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        if let Some(k) = &req.idempotency_key
            && (k.is_empty() || k.len() > 128 || !k.bytes().all(|c| c.is_ascii_graphic()))
        {
            return Err(Error::invalid(
                "invalid_idempotency_key",
                "idempotency_key must be 1-128 printable ASCII characters",
            ));
        }
        let target = format!("{repo_name}/{channel_name}");
        let _w = self.writer();
        // Retry-safe: an idempotency key returns the original operation.
        if let Some(k) = &req.idempotency_key {
            let db = self.db();
            let prev: Option<(String, String, String)> = db
                .query_row(
                    "SELECT id, kind, target FROM operations WHERE idempotency_key=?1",
                    params![k],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((id, pk, pt)) = prev {
                if pk != kind.as_str() || pt != target {
                    return Err(Error::conflict(
                        "idempotency_conflict",
                        "idempotency_key was used for a different operation",
                    ));
                }
                drop(db);
                return Ok(
                    serde_json::json!({"operation": self.operation(&id)?, "replayed": true}),
                );
            }
        }
        let (repo, channel, snapshot, revision, op_id, pub_id, gname, prev_pub) = {
            let db = self.db();
            let repo = load_repo(&db, repo_name)?;
            let channel = load_channel(&db, &repo, channel_name)?;
            if let Some(e) = req.expected_publish_revision
                && e != channel.publish_revision
            {
                return Err(Error::conflict(
                    "revision_conflict",
                    format!(
                        "publish revision is {}, expected {e}",
                        channel.publish_revision
                    ),
                ));
            }
            let snapshot = match (kind, &req.snapshot) {
                (PublishKind::Refresh, None) => {
                    let cur = channel.current_publication.clone().ok_or_else(|| {
                        Error::conflict(
                            "nothing_published",
                            "channel has no current publication to refresh",
                        )
                    })?;
                    db.query_row(
                        "SELECT snapshot_id FROM publications WHERE id=?1",
                        params![cur],
                        |r| r.get::<_, String>(0),
                    )?
                }
                (PublishKind::Refresh, Some(_)) => {
                    return Err(Error::invalid(
                        "invalid_request",
                        "refresh does not take a snapshot",
                    ));
                }
                (_, None) => {
                    return Err(Error::invalid(
                        "snapshot_required",
                        "an explicit snapshot is required",
                    ));
                }
                (_, Some(s)) => s.clone(),
            };
            let srepo: i64 = db
                .query_row(
                    "SELECT repo_id FROM snapshots WHERE id=?1",
                    params![snapshot],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::not_found("snapshot_not_found", "snapshot not found"))?;
            if srepo != repo.id {
                return Err(Error::invalid(
                    "snapshot_repository_mismatch",
                    "snapshot belongs to a different repository",
                ));
            }
            if kind == PublishKind::Rollback {
                let was: bool = db
                    .query_row(
                        "SELECT 1 FROM publications WHERE channel_id=?1 AND snapshot_id=?2 AND state IN ('committed','superseded','removed') LIMIT 1",
                        params![channel.id, snapshot],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if !was {
                    return Err(Error::invalid(
                        "not_previously_published",
                        "rollback requires a snapshot previously published on this channel",
                    ));
                }
            }
            self.signing_key(&repo.signing_key)?;
            // Current package-signing trust is re-evaluated for every member
            // (publish, refresh and rollback alike) under the writer lock, so
            // a trust withdrawal cannot race with this publication.
            let bad = super::repos::unauthorized_members(
                &db,
                &repo,
                &snapshot,
                &self.trusted(),
                now_unix(),
            )?;
            if !bad.is_empty() {
                return Err(Error::verification(
                    "untrusted_signer",
                    "snapshot contains packages whose signing key is no longer trusted for this repository; publish a snapshot without them",
                )
                .with_details(serde_json::json!({"artifacts": bad})));
            }
            let revision = channel.publish_revision + 1;
            let op_id = crate::util::new_id("op");
            let pub_id = crate::util::new_id("pub");
            let gname = format!("g{revision}-{}", &crate::util::new_id("x")[2..10]);
            let now = now_unix();
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO operations(id, kind, state, idempotency_key, target, request, actor, created_at, updated_at) VALUES (?1,?2,'running',?3,?4,?5,?6,?7,?7)",
                params![op_id, kind.as_str(), req.idempotency_key, target, serde_json::json!({"snapshot": snapshot}).to_string(), actor.id, now],
            )?;
            tx.execute(
                "INSERT INTO publications(id, repo_id, channel_id, snapshot_id, revision, kind, generation, state, signing_key, issued_at, operation_id) VALUES (?1,?2,?3,?4,?5,?6,?7,'staging',?8,?9,?10)",
                params![pub_id, repo.id, channel.id, snapshot, revision, kind.as_str(), gname, repo.signing_key, now, op_id],
            )?;
            crate::catalog::bump_epoch(&tx)?;
            tx.commit()?;
            let prev = channel.current_publication.clone();
            (
                repo, channel, snapshot, revision, op_id, pub_id, gname, prev,
            )
        };
        let res = self.build_and_commit(
            actor,
            &repo,
            &channel.name,
            channel.id,
            &snapshot,
            revision,
            &pub_id,
            &gname,
            prev_pub.as_deref(),
            &op_id,
            kind,
        );
        match res {
            Ok(v) => Ok(v),
            Err(e) => {
                // Failure before commit: the old publication remains active.
                let staging = self.published_root().join(".staging").join(&gname);
                let _ = fsutil::remove_tree(&staging);
                let committed = current_pointer(self.published_root(), &repo, &channel.name)
                    .as_deref()
                    == Some(gname.as_str());
                let db = self.db();
                if !committed {
                    let _ = fsutil::remove_tree(&generation_dir(
                        self.published_root(),
                        &repo,
                        &channel.name,
                        &gname,
                    ));
                    let _ = db.execute(
                        "UPDATE publications SET state='failed' WHERE id=?1",
                        params![pub_id],
                    );
                    let _ = db.execute(
                        "UPDATE operations SET state='failed', error=?2, updated_at=?3 WHERE id=?1",
                        params![op_id, format!("{}: {}", e.code, e.message), now_unix()],
                    );
                    let _ = self.audit(&db, actor, &format!("publication.{}", kind.as_str()), &target, "failure", serde_json::json!({"code": e.code, "publication": pub_id, "operation": op_id}));
                } else {
                    // Pointer switched but catalog commit failed: recovery at the
                    // next start converges to the new generation.
                    let _ = db.execute(
                        "UPDATE operations SET state='interrupted', error=?2, updated_at=?3 WHERE id=?1",
                        params![op_id, "committed on disk; catalog reconciliation pending", now_unix()],
                    );
                }
                Err(e.with_details(
                    serde_json::json!({"operation_id": op_id, "publication_id": pub_id}),
                ))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_and_commit(
        &self,
        actor: &Actor,
        repo: &Repo,
        channel: &str,
        channel_id: i64,
        snapshot: &str,
        revision: i64,
        pub_id: &str,
        gname: &str,
        prev_pub: Option<&str>,
        op_id: &str,
        kind: PublishKind,
    ) -> Result<serde_json::Value> {
        let key = self.signing_key(&repo.signing_key)?;
        let issued_at = now_unix();
        let built = self.build_generation(
            repo, channel, snapshot, revision, pub_id, gname, issued_at, &key,
        )?;
        self.fault("publish.before_rename")?;
        let staging = self.published_root().join(".staging").join(gname);
        let final_dir = generation_dir(self.published_root(), repo, channel, gname);
        let parent = final_dir
            .parent()
            .ok_or_else(|| Error::internal("generation path"))?;
        fs::create_dir_all(parent).map_err(|e| Error::io("create generation directory", e))?;
        for anc in parent.ancestors().take(4) {
            let _ = fs::set_permissions(anc, fs::Permissions::from_mode(0o755));
        }
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))
            .map_err(|e| Error::io("chmod", e))?;
        fs::rename(&staging, &final_dir).map_err(|e| Error::io("move generation", e))?;
        fsutil::sync_dir(parent)?;
        fsutil::sync_dir(&self.published_root().join(".staging"))?;
        self.fault("publish.before_switch")?;
        self.switch_pointer(repo, channel, gname)?;
        self.fault("publish.after_switch")?;
        self.commit_catalog(
            actor, repo, channel_id, pub_id, prev_pub, op_id, kind, &built,
        )?;
        let db = self.db();
        publication_view(&db, pub_id).map(|p| serde_json::json!({"operation": {"id": op_id, "state": "succeeded"}, "publication": p}))
    }

    fn switch_pointer(&self, repo: &Repo, channel: &str, gname: &str) -> Result<()> {
        let link = self.published_root().join(channel_path(repo, channel));
        let dir = link
            .parent()
            .ok_or_else(|| Error::internal("channel path"))?;
        fs::create_dir_all(dir).map_err(|e| Error::io("create channel directory", e))?;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
        let target = PathBuf::from("../../.generations")
            .join(repo.format.as_str())
            .join(&repo.name)
            .join(channel)
            .join(gname);
        let tmp = dir.join(format!(
            ".{channel}.switch-{}",
            &crate::util::new_id("x")[2..12]
        ));
        std::os::unix::fs::symlink(&target, &tmp).map_err(|e| Error::io("create pointer", e))?;
        if let Ok(m) = fs::symlink_metadata(&link)
            && !m.file_type().is_symlink()
        {
            let _ = fs::remove_file(&tmp);
            return Err(Error::invalid(
                "invalid_layout",
                "channel entry exists and is not a pointer",
            ));
        }
        if let Err(e) = fs::rename(&tmp, &link) {
            let _ = fs::remove_file(&tmp);
            return Err(Error::io("switch pointer", e));
        }
        fsutil::sync_dir(dir)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_catalog(
        &self,
        actor: &Actor,
        repo: &Repo,
        channel_id: i64,
        pub_id: &str,
        prev_pub: Option<&str>,
        op_id: &str,
        kind: PublishKind,
        built: &Built,
    ) -> Result<()> {
        let db = self.db();
        let now = now_unix();
        let tx = db.unchecked_transaction()?;
        let inv_digest = Sha256Digest::of(&built.inventory.to_bytes()).hex();
        tx.execute(
            "UPDATE publications SET state='committed', valid_until=?2, inventory_sha256=?3, entrypoints=?4 WHERE id=?1",
            params![pub_id, built.valid_until, inv_digest, built.entrypoints.to_string()],
        )?;
        if let Some(p) = prev_pub {
            let retain = retention_until(&self.cfg, &repo.settings, now);
            tx.execute(
                "UPDATE publications SET state='superseded', superseded_at=?2, retain_until=?3 WHERE id=?1 AND state='committed'",
                params![p, now, retain],
            )?;
        }
        tx.execute(
            "UPDATE channels SET current_publication=?2, publish_revision=?3 WHERE id=?1",
            params![channel_id, pub_id, built.inventory.revision],
        )?;
        let result = serde_json::json!({"publication": pub_id, "generation": built.inventory.generation, "revision": built.inventory.revision});
        tx.execute(
            "UPDATE operations SET state='succeeded', result=?2, updated_at=?3 WHERE id=?1",
            params![op_id, result.to_string(), now],
        )?;
        crate::catalog::bump_epoch(&tx)?;
        self.audit(
            &tx,
            actor,
            &format!("publication.{}", kind.as_str()),
            &format!("{}/{}", repo.name, built.inventory.channel),
            "success",
            serde_json::json!({"publication": pub_id, "snapshot": built.inventory.snapshot, "revision": built.inventory.revision, "signing_key": repo.signing_key, "inventory_sha256": inv_digest, "entrypoints": built.entrypoints}),
        )?;
        self.fault("publish.catalog_commit")?;
        tx.commit()?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_generation(
        &self,
        repo: &Repo,
        channel: &str,
        snapshot: &str,
        revision: i64,
        pub_id: &str,
        gname: &str,
        issued_at: i64,
        key: &SigningKey,
    ) -> Result<Built> {
        // Refuse to start a publication that would eat into the disk reserve.
        self.reserve_check(0)?;
        let staging_root = self.published_root().join(".staging");
        let dir = staging_root.join(gname);
        fs::create_dir(&dir).map_err(|e| Error::io("create staging generation", e))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| Error::io("chmod", e))?;
        let (members, retained) = {
            let db = self.db();
            let members = load_members(&db, snapshot)?;
            let channel_id = load_channel(&db, repo, channel)?.id;
            let mut st = db.prepare(
                "SELECT generation FROM publications WHERE channel_id=?1 AND (state='committed' OR (state='superseded' AND retain_until > ?2)) ORDER BY revision DESC",
            )?;
            let gens: Vec<String> = st
                .query_map(params![channel_id, now_unix()], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            (members, gens)
        };
        // Generations whose immutable paths must stay reachable.
        let retained: Vec<(PathBuf, Inventory)> = retained
            .iter()
            .filter_map(|g| {
                let d = generation_dir(self.published_root(), repo, channel, g);
                read_inventory(&d).map(|i| (d, i))
            })
            .collect();
        let active = retained.first();
        let mut b = Build {
            mgr: self,
            dir: dir.clone(),
            written: BTreeMap::new(),
        };
        self.fault("publish.staging")?;
        let mut entrypoints = serde_json::Map::new();
        let mut valid_until = None;
        match &repo.settings {
            Settings::Apt(s) => {
                let infos: Vec<(deb::DebInfo, Sha256Digest, &Member)> = members
                    .iter()
                    .map(|m| {
                        Ok((
                            serde_json::from_value(m.metadata.clone()).map_err(meta_err)?,
                            Sha256Digest::parse(&m.hex)?,
                            m,
                        ))
                    })
                    .collect::<Result<_>>()?;
                let mut apt_members = Vec::new();
                for (i, d, m) in &infos {
                    let filename = apt::pool_path(i, d);
                    b.place_payload(&filename, d, m.size, active)?;
                    apt_members.push(apt::AptMember {
                        component: &m.placement,
                        info: i,
                        sha256: *d,
                        size: m.size,
                        filename,
                    });
                }
                self.fault("publish.after_payloads")?;
                let (files, release) = apt::build(s, &apt_members, issued_at);
                for f in &files {
                    b.put(f)?;
                }
                self.fault("publish.before_sign")?;
                for f in apt::sign_release(&s.suite, &release, key)? {
                    entrypoints.insert(
                        f.path.clone(),
                        serde_json::json!(Sha256Digest::of(&f.bytes).prefixed()),
                    );
                    b.put(&f)?;
                }
                valid_until = Some(issued_at + i64::from(s.valid_days) * 86_400);
            }
            Settings::Rpm(_) => {
                let mut infos: Vec<(rpm::RpmInfo, Sha256Digest, &Member)> = members
                    .iter()
                    .map(|m| {
                        Ok((
                            serde_json::from_value(m.metadata.clone()).map_err(meta_err)?,
                            Sha256Digest::parse(&m.hex)?,
                            m,
                        ))
                    })
                    .collect::<Result<_>>()?;
                infos.sort_by(|a, b| {
                    (
                        &a.0.name,
                        a.0.epoch,
                        &a.0.version,
                        &a.0.release,
                        &a.0.arch,
                        a.1,
                    )
                        .cmp(&(
                            &b.0.name,
                            b.0.epoch,
                            &b.0.version,
                            &b.0.release,
                            &b.0.arch,
                            b.1,
                        ))
                });
                let mut rm = Vec::new();
                for (i, d, m) in &infos {
                    let loc = rpm_location(i, d);
                    b.place_payload(&loc, d, m.size, active)?;
                    rm.push(rpmmd::RpmMember {
                        info: i,
                        sha256: *d,
                        size: m.size,
                        location: loc,
                    });
                }
                self.fault("publish.after_payloads")?;
                let (files, repomd) =
                    rpmmd::build(&rm, u64::try_from(revision).unwrap_or(0), issued_at);
                for f in &files {
                    b.put(f)?;
                }
                self.fault("publish.before_sign")?;
                let sig = key.sign_detached(&repomd)?;
                let f1 = GeneratedFile::mutable("repodata/repomd.xml", repomd);
                let f2 = GeneratedFile::mutable("repodata/repomd.xml.asc", sig.into_bytes());
                for f in [&f1, &f2] {
                    entrypoints.insert(
                        f.path.clone(),
                        serde_json::json!(Sha256Digest::of(&f.bytes).prefixed()),
                    );
                    b.put(f)?;
                }
            }
            Settings::Generic(s) => {
                let mut entries = Vec::new();
                for m in &members {
                    let g: GenericInfo =
                        serde_json::from_value(m.metadata.clone()).map_err(meta_err)?;
                    let d = Sha256Digest::parse(&m.hex)?;
                    let url = generic::artifact_path(&g, &d);
                    b.place_payload(&url, &d, m.size, active)?;
                    entries.push(ManifestEntry {
                        name: g.name,
                        version: g.version,
                        variant: g.variant,
                        filename: g.filename,
                        size: m.size,
                        sha256: d.hex(),
                        url,
                    });
                }
                self.fault("publish.after_payloads")?;
                generic::sort_entries(&mut entries);
                let vu = issued_at + i64::from(s.valid_days) * 86_400;
                let manifest = Manifest {
                    schema_version: generic::SCHEMA_VERSION,
                    repository: repo.name.clone(),
                    channel: channel.to_string(),
                    snapshot: snapshot.to_string(),
                    publication: pub_id.to_string(),
                    issued_at: rfc3339(issued_at),
                    expires_at: rfc3339(vu),
                    artifacts: entries,
                };
                let bytes = manifest.to_bytes();
                self.fault("publish.before_sign")?;
                let sig = key.sign_detached(&bytes)?;
                let f1 = GeneratedFile::mutable("manifest.json", bytes);
                let f2 = GeneratedFile::mutable("manifest.json.asc", sig.into_bytes());
                for f in [&f1, &f2] {
                    entrypoints.insert(
                        f.path.clone(),
                        serde_json::json!(Sha256Digest::of(&f.bytes).prefixed()),
                    );
                    b.put(f)?;
                }
                valid_until = Some(vu);
            }
        }
        // Mutable entrypoints get a Last-Modified strictly newer than the
        // active generation's, so second-granularity If-Modified-Since
        // revalidation can never mistake a new generation for the old one.
        if let Some((adir, _)) = active {
            for (path, immutable) in &b.written {
                if !*immutable {
                    monotonic_mtime(&dir.join(path), &adir.join(path))?;
                }
            }
        }
        // Carry over immutable paths still referenced by retained generations.
        let mut carried: BTreeSet<String> = BTreeSet::new();
        for (gdir, inv) in &retained {
            for f in inv.files.iter().filter(|f| f.immutable) {
                if b.written.contains_key(&f.path) {
                    continue;
                }
                let src = gdir.join(&f.path);
                if fs::metadata(&src)
                    .map(|m| m.len() == f.size)
                    .unwrap_or(false)
                {
                    fsutil::link_or_copy(&src, &dir.join(&f.path))?;
                    b.written.insert(f.path.clone(), true);
                    carried.insert(f.path.clone());
                }
            }
        }
        // Inventory over the complete tree, then durability, then verification.
        let mut files = Vec::new();
        for (path, immutable) in &b.written {
            let (d, n) = fsutil::hash_file(&dir.join(path))?;
            files.push(InventoryFile {
                path: path.clone(),
                size: n,
                sha256: d.hex(),
                immutable: *immutable,
                retained: carried.contains(path),
            });
        }
        let inventory = Inventory {
            schema_version: 1,
            format: repo.format.as_str().to_string(),
            repository: repo.name.clone(),
            channel: channel.to_string(),
            publication: pub_id.to_string(),
            generation: gname.to_string(),
            snapshot: snapshot.to_string(),
            revision,
            issued_at: rfc3339(issued_at),
            valid_until: valid_until.map(rfc3339),
            signing_key: repo.signing_key.clone(),
            files,
        };
        fsutil::write_new(&dir.join(INVENTORY), &inventory.to_bytes(), 0o644)?;
        fsutil::sync_tree(&dir)?;
        self.fault("publish.before_verify")?;
        let mut trust = TrustSet::new();
        trust.add_certs(key.public_armored()?.as_bytes())?;
        verify_tree(&dir, &inventory, repo.format, &trust, now_unix(), true)?;
        Ok(Built {
            inventory,
            entrypoints: serde_json::Value::Object(entrypoints),
            valid_until,
        })
    }

    pub fn publications(
        &self,
        repo: &str,
        channel: &str,
    ) -> Result<super::Page<serde_json::Value>> {
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let c = load_channel(&db, &r, channel)?;
        let mut st = db.prepare(
            "SELECT id FROM publications WHERE channel_id=?1 ORDER BY revision DESC LIMIT ?2",
        )?;
        let ids: Vec<String> = st
            .query_map(
                params![c.id, i64::from(self.cfg.limits.max_page_size)],
                |r| r.get(0),
            )?
            .collect::<std::result::Result<_, _>>()?;
        let items = ids
            .iter()
            .map(|id| publication_view(&db, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(super::Page {
            items,
            next_cursor: None,
        })
    }

    pub fn publication(&self, id: &str) -> Result<serde_json::Value> {
        let db = self.db();
        publication_view(&db, id)
    }
}

pub(crate) fn publication_view(db: &Connection, id: &str) -> Result<serde_json::Value> {
    db.query_row(
        "SELECT p.id, r.name, c.name, p.snapshot_id, p.revision, p.kind, p.generation, p.state, p.signing_key, p.issued_at, p.valid_until, \
         p.inventory_sha256, p.entrypoints, p.superseded_at, p.retain_until, p.operation_id, r.format \
         FROM publications p JOIN repositories r ON r.id=p.repo_id JOIN channels c ON c.id=p.channel_id WHERE p.id=?1",
        params![id],
        |r| {
            let ep: String = r.get(12)?;
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?, "repository": r.get::<_, String>(1)?, "channel": r.get::<_, String>(2)?,
                "snapshot": r.get::<_, String>(3)?, "revision": r.get::<_, i64>(4)?, "kind": r.get::<_, String>(5)?,
                "generation": r.get::<_, String>(6)?, "state": r.get::<_, String>(7)?, "signing_key": r.get::<_, String>(8)?,
                "issued_at": rfc3339(r.get(9)?), "valid_until": r.get::<_, Option<i64>>(10)?.map(rfc3339),
                "inventory_sha256": r.get::<_, Option<String>>(11)?,
                "entrypoints": serde_json::from_str::<serde_json::Value>(&ep).unwrap_or_default(),
                "superseded_at": r.get::<_, Option<i64>>(13)?.map(rfc3339), "retain_until": r.get::<_, Option<i64>>(14)?.map(rfc3339),
                "operation_id": r.get::<_, String>(15)?,
                "path": format!("{}/{}/{}/", r.get::<_, String>(16)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?),
            }))
        },
    )
    .optional()?
    .ok_or_else(|| Error::not_found("publication_not_found", "publication not found"))
}

/// Verifies a complete generation tree against its inventory and the native
/// signed metadata chain. `exact` additionally rejects files not listed.
pub fn verify_tree(
    dir: &Path,
    inv: &Inventory,
    format: Format,
    trust: &TrustSet,
    now: i64,
    exact: bool,
) -> Result<()> {
    let vfail = |m: &str| Error::verification("publication_invalid", m.to_string());
    let mut by_path: BTreeMap<&str, &InventoryFile> = BTreeMap::new();
    for f in &inv.files {
        let (d, n) = fsutil::hash_file(&dir.join(&f.path))
            .map_err(|_| vfail("inventory file missing or unreadable"))?;
        if n != f.size || d.hex() != f.sha256 {
            return Err(vfail("file does not match inventory"));
        }
        by_path.insert(f.path.as_str(), f);
    }
    if exact {
        let mut stack = vec![(dir.to_path_buf(), String::new())];
        while let Some((d, rel)) = stack.pop() {
            for e in fs::read_dir(&d).map_err(|e| Error::io("read generation", e))? {
                let e = e.map_err(|e| Error::io("read generation", e))?;
                let name = e.file_name().to_string_lossy().to_string();
                let r = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                let ft = e.file_type().map_err(|e| Error::io("stat", e))?;
                if ft.is_dir() {
                    stack.push((e.path(), r));
                } else if ft.is_file() {
                    if r != INVENTORY && r != SUPERSEDED && !by_path.contains_key(r.as_str()) {
                        return Err(vfail(
                            "generation contains a file not listed in the inventory",
                        ));
                    }
                } else {
                    return Err(vfail("generation contains a non-regular file"));
                }
            }
        }
    }
    let read = |p: &str| -> Result<Vec<u8>> {
        if !by_path.contains_key(p) {
            return Err(vfail("required metadata file missing"));
        }
        fs::read(dir.join(p)).map_err(|e| Error::io("read metadata", e))
    };
    let check_ref = |p: &str, size: u64, sha: &str| -> Result<()> {
        match by_path.get(p) {
            Some(f) if f.size == size && f.sha256.eq_ignore_ascii_case(sha) => Ok(()),
            _ => Err(vfail("metadata references a missing or mismatching file")),
        }
    };
    match format {
        Format::Apt => {
            let suites: BTreeSet<&str> = by_path
                .keys()
                .filter_map(|p| p.strip_prefix("dists/")?.strip_suffix("/InRelease"))
                .collect();
            if suites.len() != 1 {
                return Err(vfail("expected exactly one suite"));
            }
            let suite = suites.into_iter().next().unwrap_or_default();
            let inrel = read(&format!("dists/{suite}/InRelease"))?;
            let release = read(&format!("dists/{suite}/Release"))?;
            let gpg = read(&format!("dists/{suite}/Release.gpg"))?;
            let (signed_text, _) = trust.verify_cleartext(
                std::str::from_utf8(&inrel).map_err(|_| vfail("InRelease is not UTF-8"))?,
                now,
            )?;
            trust.verify_detached(&release, &gpg, now)?;
            let rel_text =
                std::str::from_utf8(&release).map_err(|_| vfail("Release is not UTF-8"))?;
            if signed_text.trim_end() != rel_text.trim_end() {
                return Err(vfail("InRelease and Release differ"));
            }
            let mut in_sha = false;
            let mut indexes = Vec::new();
            for line in rel_text.lines() {
                if line == "SHA256:" {
                    in_sha = true;
                    continue;
                }
                if in_sha {
                    if let Some(rest) = line.strip_prefix(' ') {
                        let parts: Vec<&str> = rest.split_whitespace().collect();
                        if parts.len() != 3 {
                            return Err(vfail("malformed Release hash line"));
                        }
                        let size: u64 = parts[1]
                            .parse()
                            .map_err(|_| vfail("malformed Release size"))?;
                        let path = format!("dists/{suite}/{}", parts[2]);
                        check_ref(&path, size, parts[0])?;
                        let dirn = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
                        check_ref(
                            &format!("{dirn}/by-hash/SHA256/{}", parts[0]),
                            size,
                            parts[0],
                        )?;
                        if path.ends_with("/Packages") {
                            indexes.push(path);
                        }
                    } else {
                        in_sha = false;
                    }
                }
            }
            for idx in indexes {
                let text =
                    String::from_utf8(read(&idx)?).map_err(|_| vfail("Packages is not UTF-8"))?;
                for stanza in text.split("\n\n").filter(|s| !s.trim().is_empty()) {
                    let get = |k: &str| {
                        stanza
                            .lines()
                            .find_map(|l| l.strip_prefix(k))
                            .map(str::trim)
                    };
                    let (Some(f), Some(sz), Some(h)) =
                        (get("Filename:"), get("Size:"), get("SHA256:"))
                    else {
                        return Err(vfail("Packages stanza lacks Filename/Size/SHA256"));
                    };
                    check_ref(f, sz.parse().map_err(|_| vfail("bad Size"))?, h)?;
                }
            }
        }
        Format::Rpm => {
            let repomd = read("repodata/repomd.xml")?;
            let sig = read("repodata/repomd.xml.asc")?;
            trust.verify_detached(&repomd, &sig, now)?;
            let text =
                std::str::from_utf8(&repomd).map_err(|_| vfail("repomd.xml is not UTF-8"))?;
            for data in text.split("<data type=").skip(1) {
                let field = |open: &str, close: &str| -> Option<String> {
                    let s = data.find(open)? + open.len();
                    let e = data[s..].find(close)? + s;
                    Some(data[s..e].to_string())
                };
                let href = field("<location href=\"", "\"")
                    .ok_or_else(|| vfail("repomd data without location"))?;
                let sum = field("<checksum type=\"sha256\">", "<")
                    .ok_or_else(|| vfail("repomd data without checksum"))?;
                let size: u64 = field("<size>", "<")
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| vfail("repomd data without size"))?;
                check_ref(&href, size, &sum)?;
                if data.starts_with("\"primary\"") {
                    let gz = read(&href)?;
                    let mut xml = String::new();
                    crate::util::LimitedReader::new(
                        flate2::read::GzDecoder::new(&gz[..]),
                        1 << 30,
                        "primary.xml",
                    )
                    .read_to_string(&mut xml)
                    .map_err(|_| vfail("primary.xml.gz is corrupt"))?;
                    for pkg in xml.split("<package type=\"rpm\">").skip(1) {
                        let f = |open: &str, close: &str| -> Option<&str> {
                            let s = pkg.find(open)? + open.len();
                            let e = pkg[s..].find(close)? + s;
                            Some(&pkg[s..e])
                        };
                        let sum = f("<checksum type=\"sha256\" pkgid=\"YES\">", "<")
                            .ok_or_else(|| vfail("primary package without checksum"))?;
                        let loc = f("<location href=\"", "\"")
                            .ok_or_else(|| vfail("primary package without location"))?;
                        let size: u64 = f("<size package=\"", "\"")
                            .and_then(|s| s.parse().ok())
                            .ok_or_else(|| vfail("primary package without size"))?;
                        check_ref(loc, size, sum)?;
                    }
                }
            }
        }
        Format::Generic => {
            let m = read("manifest.json")?;
            let sig = read("manifest.json.asc")?;
            let (manifest, _) = generic::verify_manifest(&m, &sig, trust, now, u64::MAX)?;
            for a in &manifest.artifacts {
                check_ref(&a.url, a.size, &a.sha256)?;
            }
        }
    }
    Ok(())
}

/// Startup recovery of publications left in `staging`.
pub(crate) fn recover(m: &Manager, actor: &Actor) -> Result<()> {
    let staging: Vec<(String, String, String, String, i64)> = {
        let db = m.db();
        let mut st = db.prepare(
            "SELECT p.id, r.name, c.name, p.generation, p.revision FROM publications p JOIN repositories r ON r.id=p.repo_id \
             JOIN channels c ON c.id=p.channel_id WHERE p.state='staging' ORDER BY p.revision",
        )?;
        st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    for (pub_id, repo_name, channel, gname, _rev) in staging {
        let (repo, ch) = {
            let db = m.db();
            let repo = load_repo(&db, &repo_name)?;
            let ch = load_channel(&db, &repo, &channel)?;
            (repo, ch)
        };
        let gdir = generation_dir(m.published_root(), &repo, &channel, &gname);
        let pointed =
            current_pointer(m.published_root(), &repo, &channel).as_deref() == Some(gname.as_str());
        let op_id: String = m.db().query_row(
            "SELECT operation_id FROM publications WHERE id=?1",
            params![pub_id],
            |r| r.get(0),
        )?;
        if pointed {
            // Committed on disk: converge the catalog to the authoritative pointer.
            let inv = read_inventory(&gdir).ok_or_else(|| {
                Error::new(
                    crate::error::Kind::Storage,
                    "recovery_failed",
                    "committed generation has no readable inventory",
                )
            })?;
            let mut trust = TrustSet::new();
            trust.add_certs(
                m.signing_key(&repo.signing_key)?
                    .public_armored()?
                    .as_bytes(),
            )?;
            verify_tree(&gdir, &inv, repo.format, &trust, now_unix(), true)?;
            let built = Built {
                entrypoints: serde_json::json!({}),
                valid_until: inv
                    .valid_until
                    .as_deref()
                    .and_then(crate::util::parse_rfc3339),
                inventory: inv,
            };
            let kind = match m
                .db()
                .query_row(
                    "SELECT kind FROM publications WHERE id=?1",
                    params![pub_id],
                    |r| r.get::<_, String>(0),
                )?
                .as_str()
            {
                "refresh" => PublishKind::Refresh,
                "rollback" => PublishKind::Rollback,
                _ => PublishKind::Publish,
            };
            m.commit_catalog(
                actor,
                &repo,
                ch.id,
                &pub_id,
                ch.current_publication.as_deref(),
                &op_id,
                kind,
                &built,
            )?;
            let db = m.db();
            m.audit(&db, actor, "publication.recover", &format!("{repo_name}/{channel}"), "success", serde_json::json!({"publication": pub_id, "decision": "committed generation adopted"}))?;
        } else {
            let _ = fsutil::remove_tree(&m.published_root().join(".staging").join(&gname));
            let _ = fsutil::remove_tree(&gdir);
            let db = m.db();
            db.execute(
                "UPDATE publications SET state='failed' WHERE id=?1",
                params![pub_id],
            )?;
            db.execute(
                "UPDATE operations SET state='interrupted', error='interrupted before commit; previous publication remains active', updated_at=?2 WHERE id=?1",
                params![op_id, now_unix()],
            )?;
            m.audit(&db, actor, "publication.recover", &format!("{repo_name}/{channel}"), "success", serde_json::json!({"publication": pub_id, "decision": "uncommitted generation discarded"}))?;
        }
    }
    // Leftover staging trees and pointer temp links.
    if let Ok(rd) = fs::read_dir(m.published_root().join(".staging")) {
        for e in rd.flatten() {
            let _ = fsutil::remove_tree(&e.path());
        }
    }
    for f in ["apt", "rpm", "generic"] {
        if let Ok(rd) = fs::read_dir(m.published_root().join(f)) {
            for repo_dir in rd.flatten() {
                if let Ok(rd2) = fs::read_dir(repo_dir.path()) {
                    for e in rd2.flatten() {
                        if e.file_name().to_string_lossy().contains(".switch-") {
                            let _ = fs::remove_file(e.path());
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
