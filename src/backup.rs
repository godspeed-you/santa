//! Local-only consistent backup, verification and restore (S-111).
//!
//! A backup holds the catalog (written with SQLite's online backup API, not
//! a file copy), every referenced CAS object and a manifest of SHA-256
//! digests. It requires the management lock, i.e. `santa manage` must be
//! stopped (quiesced) for the root being backed up. Signing keys are NOT
//! included: they are protected and backed up separately by the operator.
//! Published trees are not included; they are reproducible by refreshing
//! publications or preserved independently via exports.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::config::ManageConfig;
use crate::error::{Error, Result};
use crate::fsutil;
use crate::util::{Sha256Digest, now_unix, rfc3339};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupManifest {
    format: String,
    created_at: String,
    schema_version: i64,
    catalog_sha256: String,
    objects: Vec<(String, u64)>,
}

/// Writes a consistent backup of `cfg`'s private root into a new directory `dest`.
pub fn backup(cfg: &ManageConfig, dest: &Path) -> Result<serde_json::Value> {
    if dest.exists() {
        return Err(Error::conflict(
            "backup_exists",
            "backup destination already exists",
        ));
    }
    let private = &cfg.paths.private_root;
    let _lock = crate::manager::acquire_root_lock(private)?;
    fs::create_dir_all(dest.join("objects")).map_err(|e| Error::io("create backup", e))?;
    fs::set_permissions(dest, fs::Permissions::from_mode(0o700))
        .map_err(|e| Error::io("chmod", e))?;
    let c = catalog::open(&private.join("catalog.sqlite3"))?;
    catalog::check_integrity(&c)?;
    let schema = catalog::schema_version(&c)?;
    let cat_dst = dest.join("catalog.sqlite3");
    catalog::backup_to(&c, &cat_dst)?;
    let rows: Vec<(String, i64)> = {
        let mut st = c.prepare("SELECT sha256, size FROM artifacts ORDER BY sha256")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?
    };
    let mut objects = Vec::new();
    for (h, size) in rows {
        let d = Sha256Digest::parse(&h)?;
        let src = private.join("objects/sha256").join(&h[..2]).join(&h);
        let dst = dest.join("objects").join(&h);
        fsutil::copy_verified(&src, &dst, &d, size as u64, 0o400)?;
        objects.push((h, size as u64));
    }
    let (cd, _) = fsutil::hash_file(&cat_dst)?;
    let m = BackupManifest {
        format: "santa-backup-1".into(),
        created_at: rfc3339(now_unix()),
        schema_version: schema,
        catalog_sha256: cd.hex(),
        objects,
    };
    let bytes = serde_json::to_vec_pretty(&m).map_err(|e| Error::internal(e.to_string()))?;
    fsutil::write_new(&dest.join("BACKUP.json"), &bytes, 0o600)?;
    fsutil::sync_tree(dest)?;
    Ok(
        serde_json::json!({"backup": dest.display().to_string(), "schema_version": schema, "objects": m.objects.len(), "catalog_sha256": m.catalog_sha256}),
    )
}

/// Verifies a backup directory (dry-run integrity check).
pub fn verify(src: &Path) -> Result<serde_json::Value> {
    let b = fs::read(src.join("BACKUP.json")).map_err(|e| Error::io("read backup manifest", e))?;
    let m: BackupManifest = serde_json::from_slice(&b)
        .map_err(|_| Error::verification("invalid_backup", "backup manifest is invalid"))?;
    if m.format != "santa-backup-1" {
        return Err(Error::verification(
            "invalid_backup",
            "unsupported backup format",
        ));
    }
    let (cd, _) = fsutil::hash_file(&src.join("catalog.sqlite3"))?;
    if cd.hex() != m.catalog_sha256 {
        return Err(Error::verification(
            "invalid_backup",
            "catalog does not match backup manifest",
        ));
    }
    let mut problems = Vec::new();
    for (h, size) in &m.objects {
        let d = Sha256Digest::parse(h)?;
        match fsutil::hash_file(&src.join("objects").join(h)) {
            Ok((got, n)) if got == d && n == *size => {}
            _ => problems.push(d.prefixed()),
        }
    }
    if !problems.is_empty() {
        return Err(Error::verification(
            "invalid_backup",
            format!("{} objects are missing or corrupt", problems.len()),
        )
        .with_details(serde_json::json!({"objects": problems})));
    }
    let c = catalog::open_readonly(&src.join("catalog.sqlite3"))?;
    catalog::check_integrity(&c)?;
    let v = catalog::schema_version(&c)?;
    if v > catalog::SCHEMA_VERSION {
        return Err(Error::invalid(
            "catalog_too_new",
            "backup schema is newer than this binary supports",
        ));
    }
    Ok(
        serde_json::json!({"ok": true, "schema_version": v, "objects": m.objects.len(), "created_at": m.created_at}),
    )
}

/// Restores a verified backup into an empty/new private root.
pub fn restore(cfg: &ManageConfig, src: &Path) -> Result<serde_json::Value> {
    let v = verify(src)?;
    let private = &cfg.paths.private_root;
    if private.exists()
        && fs::read_dir(private)
            .map_err(|e| Error::io("read private root", e))?
            .next()
            .is_some()
    {
        return Err(Error::conflict(
            "restore_target_not_empty",
            "private_root must be empty or absent for restore",
        ));
    }
    crate::manager::init_layout(cfg)?;
    let _lock = crate::manager::acquire_root_lock(private)?;
    let b = fs::read(src.join("BACKUP.json")).map_err(|e| Error::io("read backup manifest", e))?;
    let m: BackupManifest = serde_json::from_slice(&b)
        .map_err(|_| Error::verification("invalid_backup", "backup manifest is invalid"))?;
    let src_cat = catalog::open_readonly(&src.join("catalog.sqlite3"))?;
    catalog::backup_to(&src_cat, &private.join("catalog.sqlite3"))?;
    fs::set_permissions(
        private.join("catalog.sqlite3"),
        fs::Permissions::from_mode(0o600),
    )
    .map_err(|e| Error::io("chmod", e))?;
    for (h, size) in &m.objects {
        let d = Sha256Digest::parse(h)?;
        let dir = private.join("objects/sha256").join(&h[..2]);
        if !dir.exists() {
            fs::create_dir(&dir).map_err(|e| Error::io("create directory", e))?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                .map_err(|e| Error::io("chmod", e))?;
        }
        fsutil::copy_verified(&src.join("objects").join(h), &dir.join(h), &d, *size, 0o400)?;
    }
    fsutil::sync_tree(&private.join("objects"))?;
    Ok(
        serde_json::json!({"restored": true, "objects": m.objects.len(), "schema_version": v["schema_version"], "note": "publish --refresh each channel to reconstruct published pointers on this root"}),
    )
}
