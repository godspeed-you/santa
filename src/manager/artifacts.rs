//! Streaming artifact import into the content-addressed store (S-021, S-022).

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Actor, Manager, Page, paginate};
use crate::backend::generic::GenericInfo;
use crate::backend::{deb, rpm};
use crate::config::Scope;
use crate::error::{Error, Kind, Result};
use crate::fsutil;
use crate::util::{Sha256Digest, now_unix};

/// Parameters supplied with a streamed upload.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ImportRequest {
    pub format: String,
    pub display_name: Option<String>,
    pub generic: Option<GenericInfo>,
    pub expected_sha256: Option<String>,
}

/// An exclusive staging file with reserved capacity. Dropping it removes the
/// file and releases the reservation unless it was committed.
pub struct StagingFile {
    mgr: Arc<Manager>,
    pub path: PathBuf,
    file: Option<fs::File>,
    reserved: u64,
    written: u64,
    hasher: sha2::Sha256,
    committed: bool,
}

impl std::fmt::Debug for StagingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StagingFile({} bytes)", self.written)
    }
}

impl StagingFile {
    /// Appends bytes, enforcing the artifact size limit.
    pub fn write(&mut self, chunk: &[u8]) -> Result<()> {
        use sha2::Digest;
        let n = self
            .written
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| Error::too_large("artifact_too_large", "artifact too large"))?;
        if n > self.mgr.cfg.limits.max_artifact_bytes || n > self.reserved {
            return Err(Error::too_large(
                "artifact_too_large",
                "artifact exceeds the configured size limit",
            ));
        }
        let f = self
            .file
            .as_mut()
            .ok_or_else(|| Error::internal("staging file closed"))?;
        f.write_all(chunk)
            .map_err(|e| Error::io("write staging file", e))?;
        self.hasher.update(chunk);
        self.written = n;
        Ok(())
    }

    pub fn written(&self) -> u64 {
        self.written
    }
}

impl Drop for StagingFile {
    fn drop(&mut self) {
        self.file.take();
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
        self.mgr
            .staging_bytes
            .fetch_sub(self.reserved, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtifactView {
    pub sha256: String,
    pub size: u64,
    pub format: String,
    pub display_name: String,
    pub coordinate: String,
    pub signer: Option<String>,
    pub imported_at: String,
    pub imported_by: String,
    pub metadata: serde_json::Value,
    pub verification: serde_json::Value,
}

fn display_name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.contains('/') && s.chars().all(|c| !c.is_control())
}

pub(crate) fn row_to_view(r: &rusqlite::Row<'_>, full: bool) -> rusqlite::Result<ArtifactView> {
    let meta: String = r.get(5)?;
    let ver: String = r.get(6)?;
    let mut metadata: serde_json::Value = serde_json::from_str(&meta).unwrap_or_default();
    if !full {
        // Listings omit bulky file/changelog lists.
        if let Some(o) = metadata.as_object_mut() {
            o.remove("files");
            o.remove("changelogs");
            o.remove("control");
        }
    }
    Ok(ArtifactView {
        sha256: format!("sha256:{}", r.get::<_, String>(0)?),
        size: r.get::<_, i64>(1)? as u64,
        format: r.get(2)?,
        display_name: r.get(3)?,
        coordinate: r.get(4)?,
        metadata,
        verification: serde_json::from_str(&ver).unwrap_or_default(),
        signer: r.get(7)?,
        imported_at: crate::util::rfc3339(r.get(8)?),
        imported_by: r.get(9)?,
    })
}

pub(crate) const ARTIFACT_COLS: &str = "sha256, size, format, display_name, coordinate, metadata, verification, signer, imported_at, imported_by";

impl Manager {
    /// Reserves staging capacity and creates an exclusive staging file.
    /// `declared_len` is the Content-Length when known.
    pub fn staging_begin(
        self: &Arc<Self>,
        actor: &Actor,
        declared_len: Option<u64>,
    ) -> Result<StagingFile> {
        actor.require(Scope::Publisher)?;
        let limits = &self.cfg.limits;
        let reserve = match declared_len {
            Some(n) if n > limits.max_artifact_bytes => {
                return Err(Error::too_large(
                    "artifact_too_large",
                    "artifact exceeds the configured size limit",
                ));
            }
            Some(n) => n,
            None => limits.max_artifact_bytes,
        };
        let prev = self.staging_bytes.fetch_add(reserve, Ordering::SeqCst);
        let release = || {
            self.staging_bytes.fetch_sub(reserve, Ordering::SeqCst);
        };
        if prev.saturating_add(reserve) > limits.max_staging_bytes {
            release();
            return Err(Error::new(
                Kind::Busy,
                "staging_full",
                "import staging quota exhausted; retry later",
            ));
        }
        if let Err(e) = self.reserve_check(reserve) {
            release();
            return Err(e);
        }
        let path = self.staging_dir().join(crate::util::new_id("import"));
        let file = match fsutil::create_new(&path, 0o600) {
            Ok(f) => f,
            Err(e) => {
                release();
                return Err(e);
            }
        };
        use sha2::Digest;
        Ok(StagingFile {
            mgr: self.clone(),
            path,
            file: Some(file),
            reserved: reserve,
            written: 0,
            hasher: sha2::Sha256::new(),
            committed: false,
        })
    }

    /// Validates a completely staged upload and commits it to the CAS and
    /// catalog. Returns the artifact and whether it was newly created.
    pub fn import_commit(
        &self,
        actor: &Actor,
        mut st: StagingFile,
        req: &ImportRequest,
    ) -> Result<(ArtifactView, bool)> {
        use sha2::Digest;
        actor.require(Scope::Publisher)?;
        let f = st
            .file
            .take()
            .ok_or_else(|| Error::internal("staging file closed"))?;
        f.sync_all()
            .map_err(|e| Error::io("sync staging file", e))?;
        drop(f);
        let digest = Sha256Digest(std::mem::take(&mut st.hasher).finalize().into());
        let size = st.written;
        if size == 0 {
            return Err(Error::invalid("empty_artifact", "artifact is empty"));
        }
        if let Some(exp) = &req.expected_sha256
            && Sha256Digest::parse(exp)? != digest
        {
            return Err(Error::verification(
                "digest_mismatch",
                "uploaded bytes do not match expected_sha256",
            ));
        }
        let display = match &req.display_name {
            Some(d) if display_name_ok(d) => d.clone(),
            Some(_) => {
                return Err(Error::invalid(
                    "invalid_display_name",
                    "display name must be 1-255 printable characters without '/'",
                ));
            }
            None => digest.prefixed(),
        };
        // Validate the complete file before it can become a repository member.
        let limits = &self.cfg.limits;
        let mut file = fsutil::open_regular_nofollow(&st.path)?;
        let now = now_unix();
        let (format, coordinate, metadata, signer, verification) = match req.format.as_str() {
            "deb" => {
                let i = deb::parse(&mut file, size, limits)?;
                let coord = format!("deb:{}/{}/{}", i.package, i.version, i.architecture);
                let v = serde_json::json!({"verified_at": crate::util::rfc3339(now), "checks": ["ar-structure", "control-archive", "control-fields", "data-archive-header"], "note": "APT trust derives from signed repository metadata and SHA-256"});
                (
                    "deb",
                    coord,
                    serde_json::to_value(&i).map_err(|e| Error::internal(e.to_string()))?,
                    None,
                    v,
                )
            }
            "rpm" => {
                let trust = self.trusted();
                let i = rpm::parse_and_verify(&mut file, size, limits, &trust, now)?;
                let coord = format!(
                    "rpm:{}/{}:{}-{}.{}",
                    i.name, i.epoch, i.version, i.release, i.arch
                );
                let v = serde_json::json!({"verified_at": crate::util::rfc3339(now), "checks": ["header-structure", "header-sha256", "openpgp-header-signature", "payload-digest"], "signer": i.signer, "payload_digest_algorithm": i.payload_digest_algo});
                let signer = Some(i.signer.clone());
                (
                    "rpm",
                    coord,
                    serde_json::to_value(&i).map_err(|e| Error::internal(e.to_string()))?,
                    signer,
                    v,
                )
            }
            "generic" => {
                let g = req.generic.clone().ok_or_else(|| {
                    Error::invalid(
                        "missing_coordinates",
                        "generic imports require name, version, variant and filename",
                    )
                })?;
                g.validate()?;
                let coord = format!(
                    "generic:{}/{}/{}/{}",
                    g.name, g.version, g.variant, g.filename
                );
                let v = serde_json::json!({"verified_at": crate::util::rfc3339(now), "checks": ["sha256", "size"], "note": "opaque artifact; not executed or unpacked"});
                (
                    "generic",
                    coord,
                    serde_json::to_value(&g).map_err(|e| Error::internal(e.to_string()))?,
                    None,
                    v,
                )
            }
            _ => {
                return Err(Error::invalid(
                    "invalid_format",
                    "format must be deb, rpm or generic",
                ));
            }
        };
        drop(file);

        let _w = self.writer();
        let db = self.db();
        // Idempotent duplicate import.
        let existing: Option<(String, String)> = db
            .query_row(
                "SELECT format, coordinate FROM artifacts WHERE sha256=?1",
                params![digest.hex()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((ef, ec)) = existing {
            if ef != format || ec != coordinate {
                return Err(Error::conflict(
                    "artifact_conflict",
                    "identical bytes were already imported with a different format or coordinate",
                ));
            }
            // RPM: the bytes were verified again just now. Signer
            // identities that verify now but are missing from the record
            // (e.g. a key trusted only later, review N-05) are added; the
            // record is only ever extended, never reduced.
            let mut refreshed = serde_json::Value::Null;
            if format == "rpm"
                && let Some(new_ids) = metadata.get("signer_keys").and_then(|v| {
                    serde_json::from_value::<Vec<crate::openpgp::SignerIdentity>>(v.clone()).ok()
                })
            {
                let old: String = db.query_row(
                    "SELECT metadata FROM artifacts WHERE sha256=?1",
                    params![digest.hex()],
                    |r| r.get(0),
                )?;
                let mut m: serde_json::Value = serde_json::from_str(&old).unwrap_or_default();
                let mut ids: Vec<crate::openpgp::SignerIdentity> = m
                    .get("signer_keys")
                    .filter(|v| !v.is_null())
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let mut added = Vec::new();
                for id in new_ids {
                    if !ids
                        .iter()
                        .any(|x| x.primary == id.primary && x.key == id.key)
                    {
                        added.push(id.clone());
                        ids.push(id);
                    }
                }
                if !added.is_empty() {
                    m["signer_keys"] = serde_json::to_value(&ids).unwrap_or_default();
                    db.execute(
                        "UPDATE artifacts SET metadata=?1 WHERE sha256=?2",
                        params![m.to_string(), digest.hex()],
                    )?;
                    refreshed = serde_json::to_value(&added).unwrap_or_default();
                }
            }
            self.audit(
                &db,
                actor,
                "artifact.import",
                &digest.prefixed(),
                "success",
                serde_json::json!({"created": false, "signer_keys_added": refreshed}),
            )?;
            drop(db);
            drop(_w);
            return Ok((self.artifact(&digest.prefixed())?, false));
        }
        // Commit bytes under the digest-derived path (never modified in place).
        let obj = self.object_path(&digest);
        let dir = obj
            .parent()
            .ok_or_else(|| Error::internal("object path"))?
            .to_path_buf();
        if !dir.exists() {
            fs::create_dir(&dir).map_err(|e| Error::io("create object directory", e))?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                .map_err(|e| Error::io("chmod", e))?;
            fsutil::sync_dir(&self.private_root().join("objects/sha256"))?;
        }
        fs::set_permissions(&st.path, fs::Permissions::from_mode(0o400))
            .map_err(|e| Error::io("chmod", e))?;
        match fs::hard_link(&st.path, &obj) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Orphan from an interrupted earlier import: keep it only if intact.
                let ok = fsutil::hash_file(&obj)
                    .map(|(d, n)| d == digest && n == size)
                    .unwrap_or(false);
                if !ok {
                    fs::rename(&st.path, &obj)
                        .map_err(|e| Error::io("replace corrupt object", e))?;
                }
            }
            Err(e) => return Err(Error::io("commit object", e)),
        }
        fsutil::sync_dir(&dir)?;
        self.fault("import.after_object")?;
        let tx = db.unchecked_transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO artifacts({ARTIFACT_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
            ),
            params![
                digest.hex(),
                size as i64,
                format,
                display,
                coordinate,
                metadata.to_string(),
                verification.to_string(),
                signer,
                now,
                actor.id
            ],
        )?;
        self.audit(&tx, actor, "artifact.import", &digest.prefixed(), "success", serde_json::json!({"created": true, "format": format, "coordinate": coordinate, "size": size}))?;
        tx.commit()?;
        drop(db);
        drop(_w);
        // Dropping `st` removes the staging link; the object keeps the inode.
        Ok((self.artifact(&digest.prefixed())?, true))
    }

    /// Artifact plus, for RPMs, whether any import-time signer is *currently*
    /// a trusted certificate (historical verification is shown unchanged).
    pub fn artifact_with_trust(&self, digest: &str) -> Result<serde_json::Value> {
        let a = self.artifact(digest)?;
        let mut v = serde_json::to_value(&a).map_err(|e| Error::internal(e.to_string()))?;
        if a.format == "rpm" {
            let current = self.trusted();
            let now = now_unix();
            let signers: Vec<String> = serde_json::from_value(a.metadata["signers"].clone())
                .unwrap_or_else(|_| a.signer.clone().into_iter().collect());
            let keys: Option<Vec<crate::openpgp::SignerIdentity>> = a
                .metadata
                .get("signer_keys")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let per_key: Vec<serde_json::Value> = keys
                .iter()
                .flatten()
                .map(|id| match current.check_current_key(id, now) {
                    Ok(()) => serde_json::json!({"primary": id.primary, "key": id.key, "currently_usable": true}),
                    Err(e) => serde_json::json!({"primary": id.primary, "key": id.key, "currently_usable": false, "reason": e.code}),
                })
                .collect();
            // Primary fingerprints with at least one currently usable
            // signing key (kept for API compatibility; per-key detail in
            // `signer_keys`).
            let mut ok: Vec<String> = Vec::new();
            for id in keys.iter().flatten() {
                if current.check_current_key(id, now).is_ok() && !ok.contains(&id.primary) {
                    ok.push(id.primary.clone());
                }
            }
            v["current_trust"] = serde_json::json!({
                "signers": signers,
                "currently_trusted_signers": ok,
                "signer_keys": per_key,
                "signer_evidence": if keys.is_some() { "complete" } else { "incomplete" },
                "note": "repository-scoped trust is evaluated at draft, snapshot, promotion, publication and export"
            });
        }
        Ok(v)
    }

    pub fn artifact(&self, digest: &str) -> Result<ArtifactView> {
        let d = Sha256Digest::parse(digest)?;
        let db = self.db();
        db.query_row(
            &format!("SELECT {ARTIFACT_COLS} FROM artifacts WHERE sha256=?1"),
            params![d.hex()],
            |r| row_to_view(r, true),
        )
        .optional()?
        .ok_or_else(|| Error::not_found("artifact_not_found", "artifact not found"))
    }

    pub fn list_artifacts(
        &self,
        limit: u32,
        cursor: Option<&str>,
        format: Option<&str>,
    ) -> Result<Page<ArtifactView>> {
        let limit = limit.clamp(1, self.cfg.limits.max_page_size);
        let after = match cursor {
            Some(c) => Sha256Digest::parse(c)?.hex(),
            None => String::new(),
        };
        let db = self.db();
        let mut st = db.prepare(&format!(
            "SELECT {ARTIFACT_COLS} FROM artifacts WHERE sha256 > ?1 AND (?2 IS NULL OR format = ?2) ORDER BY sha256 LIMIT ?3"
        ))?;
        let rows: Vec<(String, ArtifactView)> = st
            .query_map(params![after, format, i64::from(limit) + 1], |r| {
                let v = row_to_view(r, false)?;
                Ok((v.sha256.clone(), v))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(paginate(rows, limit))
    }

    /// Verifies every stored object against its recorded digest (scrub).
    pub fn scrub(&self) -> Result<serde_json::Value> {
        let rows: Vec<(String, i64)> = {
            let db = self.db();
            let mut st = db.prepare("SELECT sha256, size FROM artifacts ORDER BY sha256")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        let mut bad = Vec::new();
        for (h, size) in &rows {
            let d = Sha256Digest::parse(h)?;
            match fsutil::hash_file(&self.object_path(&d)) {
                Ok((got, n)) if got == d && n == *size as u64 => {}
                Ok(_) => bad.push(
                    serde_json::json!({"sha256": d.prefixed(), "problem": "digest_mismatch"}),
                ),
                Err(_) => {
                    bad.push(serde_json::json!({"sha256": d.prefixed(), "problem": "missing"}))
                }
            }
        }
        Ok(serde_json::json!({"checked": rows.len(), "problems": bad}))
    }
}
