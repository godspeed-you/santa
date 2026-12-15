//! Portable publication bundles and receiving-side activation (S-063).
//!
//! Bundle format (ustar, deterministic order):
//!
//! ```text
//! santa-export.json        versioned integrity inventory (exact bytes)
//! santa-export.json.asc    detached OpenPGP signature by the repository key
//! <fmt>/<repo>/<channel>/<path>   regular files listed in the inventory
//! ```
//!
//! Extracting the bundle into the root of any static HTTP server reproduces
//! the published URL layout without symlinks. `activate_bundle` installs a
//! bundle into a Santa-style published root (pointer switch) after verifying
//! the inventory signature against an independently obtained trust anchor,
//! every path, size and digest, and the native signed metadata chain.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rusqlite::params;

use super::publish::{
    INVENTORY, Inventory, RetentionPolicy, SUPERSEDED, inventory_validity, read_inventory,
    verify_tree,
};
use super::{Actor, Manager};
use crate::backend::Format;
use crate::config::Scope;
use crate::error::{Error, Result};
use crate::fsutil;
use crate::openpgp::TrustSet;
use crate::util::{HashingWriter, Sha256Digest, now_unix};

pub const BUNDLE_INVENTORY: &str = "santa-export.json";
pub const BUNDLE_SIGNATURE: &str = "santa-export.json.asc";

fn tar_header(path: &str, size: u64, mtime: u64) -> Result<tar::Header> {
    let mut h = tar::Header::new_ustar();
    h.set_path(path)
        .map_err(|_| Error::internal("tar path too long"))?;
    h.set_size(size);
    h.set_mode(0o644);
    h.set_uid(0);
    h.set_gid(0);
    h.set_mtime(mtime);
    h.set_entry_type(tar::EntryType::Regular);
    h.set_cksum();
    Ok(h)
}

impl Manager {
    /// Prepares a bundle for a committed or retained publication.
    pub fn export_prepare(&self, actor: &Actor, pub_id: &str) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        let (repo_name, channel, gname, state, signing_key) = {
            let db = self.db();
            db.query_row(
                "SELECT r.name, c.name, p.generation, p.state, p.signing_key FROM publications p JOIN repositories r ON r.id=p.repo_id JOIN channels c ON c.id=p.channel_id WHERE p.id=?1",
                params![pub_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)),
            )
            .map_err(|_| Error::not_found("publication_not_found", "publication not found"))?
        };
        if state != "committed" && state != "superseded" {
            return Err(Error::conflict(
                "publication_unavailable",
                "only committed or retained publications can be exported",
            ));
        }
        let repo = {
            let db = self.db();
            super::repos::load_repo(&db, &repo_name)?
        };
        {
            let _w = self.writer();
            let db = self.db();
            let snap: String = db.query_row(
                "SELECT snapshot_id FROM publications WHERE id=?1",
                params![pub_id],
                |r| r.get(0),
            )?;
            let bad =
                super::repos::unauthorized_members(&db, &repo, &snap, &self.trusted(), now_unix())?;
            if !bad.is_empty() {
                return Err(Error::verification(
                    "untrusted_signer",
                    "publication contains packages whose signing key is no longer trusted; it is not exported",
                )
                .with_details(serde_json::json!({"artifacts": bad})));
            }
        }
        let gdir = super::publish::generation_dir(self.published_root(), &repo, &channel, &gname);
        let gen_inv = Inventory::from_bytes(
            &fs::read(gdir.join(INVENTORY)).map_err(|e| Error::io("read inventory", e))?,
        )?;
        // The bundle holds only this publication's own files; paths carried
        // over for older (superseded) metadata are not part of it.
        let mut inv = gen_inv;
        inv.files.retain(|f| !f.retained);
        let inv_bytes = inv.to_bytes();
        let key = self.signing_key(&signing_key)?;
        let sig = key.sign_detached(&inv_bytes)?;
        let prefix = format!("{}/{}/{}", repo.format.as_str(), repo.name, channel);
        let mtime = crate::util::parse_rfc3339(&inv.issued_at)
            .unwrap_or(0)
            .max(0) as u64;
        self.reserve_check(inv.files.iter().map(|f| f.size).sum())?;
        let out = self
            .private_root()
            .join("exports")
            .join(format!("{pub_id}.tar"));
        let tmp = self.private_root().join("exports").join(format!(
            ".{pub_id}.{}.partial",
            &crate::util::new_id("x")[2..10]
        ));
        {
            let f = fsutil::create_new(&tmp, 0o600)?;
            let mut hw = HashingWriter::new(std::io::BufWriter::new(f));
            {
                let mut b = tar::Builder::new(&mut hw);
                b.mode(tar::HeaderMode::Deterministic);
                let h = tar_header(BUNDLE_INVENTORY, inv_bytes.len() as u64, mtime)?;
                b.append(&h, &inv_bytes[..])
                    .map_err(|e| Error::io("write bundle", e))?;
                let h = tar_header(BUNDLE_SIGNATURE, sig.len() as u64, mtime)?;
                b.append(&h, sig.as_bytes())
                    .map_err(|e| Error::io("write bundle", e))?;
                for file in &inv.files {
                    let src = fsutil::open_regular_nofollow(&gdir.join(&file.path))?;
                    let h = tar_header(&format!("{prefix}/{}", file.path), file.size, mtime)?;
                    // Verify stored bytes while exporting.
                    let mut vr = VerifyingReader::new(src, file.size);
                    b.append(&h, &mut vr)
                        .map_err(|e| Error::io("write bundle", e))?;
                    if vr.digest() != Sha256Digest::parse(&file.sha256)? || vr.count != file.size {
                        let _ = fs::remove_file(&tmp);
                        return Err(Error::verification(
                            "publication_invalid",
                            "published file does not match inventory",
                        ));
                    }
                }
                b.finish().map_err(|e| Error::io("write bundle", e))?;
            }
            let (w, d, n) = hw.finish();
            let f = w
                .into_inner()
                .map_err(|e| Error::io("write bundle", e.into_error()))?;
            f.sync_all().map_err(|e| Error::io("sync bundle", e))?;
            let meta = serde_json::json!({"publication": pub_id, "sha256": d.prefixed(), "size": n, "created_at": crate::util::rfc3339(now_unix())});
            fsutil::write_atomic(
                &self
                    .private_root()
                    .join("exports")
                    .join(format!("{pub_id}.json")),
                meta.to_string().as_bytes(),
                0o600,
            )?;
        }
        fs::rename(&tmp, &out).map_err(|e| Error::io("finalize bundle", e))?;
        fsutil::sync_dir(&self.private_root().join("exports"))?;
        let db = self.db();
        let meta = self.export_meta(pub_id)?;
        self.audit(
            &db,
            actor,
            "publication.export",
            pub_id,
            "success",
            meta.clone(),
        )?;
        Ok(meta)
    }

    pub fn export_meta(&self, pub_id: &str) -> Result<serde_json::Value> {
        if !pub_id.starts_with("pub-") || !pub_id[4..].bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::not_found("export_not_found", "export not found"));
        }
        let p = self
            .private_root()
            .join("exports")
            .join(format!("{pub_id}.json"));
        let b = fs::read(&p).map_err(|_| {
            Error::not_found(
                "export_not_found",
                "no prepared export for this publication",
            )
        })?;
        let mut v: serde_json::Value =
            serde_json::from_slice(&b).map_err(|_| Error::internal("corrupt export metadata"))?;
        v["download"] = serde_json::json!(format!("/v1/publications/{pub_id}/export"));
        Ok(v)
    }

    /// Path and length of a prepared bundle (server-owned location).
    pub fn export_file(&self, pub_id: &str) -> Result<(PathBuf, u64)> {
        self.export_meta(pub_id)?;
        let p = self
            .private_root()
            .join("exports")
            .join(format!("{pub_id}.tar"));
        let m = fs::metadata(&p).map_err(|_| {
            Error::not_found(
                "export_not_found",
                "no prepared export for this publication",
            )
        })?;
        Ok((p, m.len()))
    }
}

struct VerifyingReader<R: Read> {
    inner: R,
    hasher: sha2::Sha256,
    count: u64,
    limit: u64,
}

impl<R: Read> VerifyingReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        use sha2::Digest;
        VerifyingReader {
            inner,
            hasher: sha2::Sha256::new(),
            count: 0,
            limit,
        }
    }
    fn digest(&self) -> Sha256Digest {
        use sha2::Digest;
        Sha256Digest(self.hasher.clone().finalize().into())
    }
}

impl<R: Read> Read for VerifyingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use sha2::Digest;
        let max = buf
            .len()
            .min(usize::try_from(self.limit - self.count).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..max])?;
        self.hasher.update(&buf[..n]);
        self.count += n as u64;
        Ok(n)
    }
}

fn valid_component(s: &str) -> bool {
    crate::util::validate_name("component", s).is_ok()
}

/// Installs a verified bundle into a published root on a receiving
/// distribution host. Local administrative file operation; no catalog.
pub fn activate_bundle(
    bundle: &Path,
    root: &Path,
    trust: &TrustSet,
    retain_days: u32,
    max_manifest: u64,
) -> Result<serde_json::Value> {
    activate_bundle_with(
        bundle,
        root,
        trust,
        &ActivateOptions {
            retention: RetentionPolicy {
                min_days: retain_days,
                client_grace_hours: 24,
            },
            allow_older: false,
            max_manifest,
            at_time: None,
        },
    )
}

/// Receiving-side activation options.
#[derive(Debug, Clone, Copy)]
pub struct ActivateOptions {
    /// Same rule as the management catalog (`[retention]`): superseded
    /// generations are kept for `max(min_days, validity + grace)` after
    /// they are superseded on this host.
    pub retention: RetentionPolicy,
    /// Explicit operator override to activate a publication whose revision
    /// is not newer than the active one (deliberate downgrade).
    pub allow_older: bool,
    pub max_manifest: u64,
    /// Evaluation time override (defaults to the current time); used by
    /// tests to check expiry and retention deadlines deterministically.
    pub at_time: Option<i64>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SupersededRecord {
    superseded_at: i64,
    retain_until: i64,
    superseded_by: String,
}

fn read_superseded(dir: &Path) -> Option<SupersededRecord> {
    serde_json::from_slice(&fs::read(dir.join(SUPERSEDED)).ok()?).ok()
}

fn write_superseded(dir: &Path, rec: &SupersededRecord) -> Result<()> {
    let b = serde_json::to_vec(rec).map_err(|e| Error::internal(e.to_string()))?;
    fsutil::write_atomic(&dir.join(SUPERSEDED), &b, 0o644)
}

/// Installs a verified bundle into a published root (see module docs).
pub fn activate_bundle_with(
    bundle: &Path,
    root: &Path,
    trust: &TrustSet,
    opts: &ActivateOptions,
) -> Result<serde_json::Value> {
    let max_manifest = opts.max_manifest;
    let vfail = |m: &str| Error::verification("bundle_invalid", m.to_string());
    super::set_publish_umask();
    let root = fsutil::canonical_dir(root, "published root")?;
    // Serialize activations on this root; clean up after interrupted ones.
    let lockf = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".santa-activate.lock"))
        .map_err(|e| Error::io("open activation lock", e))?;
    rustix::fs::flock(&lockf, rustix::fs::FlockOperation::NonBlockingLockExclusive).map_err(
        |_| {
            Error::conflict(
                "activation_locked",
                "another activation is running on this root",
            )
        },
    )?;
    for d in [".staging", ".generations"] {
        let p = root.join(d);
        if !p.exists() {
            fs::create_dir(&p).map_err(|e| Error::io("create directory", e))?;
            fs::set_permissions(
                &p,
                fs::Permissions::from_mode(if d == ".staging" { 0o700 } else { 0o755 }),
            )
            .map_err(|e| Error::io("chmod", e))?;
        }
    }
    if let Ok(rd) = fs::read_dir(root.join(".staging")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.rsplit_once("-a")
                .is_some_and(|(_, t)| t.len() == 6 && t.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                let _ = fsutil::remove_tree(&e.path());
            }
        }
    }
    let f = fsutil::open_regular_nofollow(bundle)?;
    let mut ar = tar::Archive::new(std::io::BufReader::new(f));
    let mut entries = ar.entries().map_err(|_| vfail("not a tar archive"))?;
    let mut read_small = |name: &str| -> Result<Vec<u8>> {
        let mut e = entries
            .next()
            .ok_or_else(|| vfail("bundle is truncated"))?
            .map_err(|_| vfail("corrupt tar entry"))?;
        let p = e.path_bytes().into_owned();
        if p != name.as_bytes() || !e.header().entry_type().is_file() {
            return Err(vfail("bundle does not start with the signed inventory"));
        }
        let mut v = Vec::new();
        crate::util::LimitedReader::new(&mut e, max_manifest, "inventory")
            .read_to_end(&mut v)
            .map_err(|_| vfail("inventory too large"))?;
        Ok(v)
    };
    let inv_bytes = read_small(BUNDLE_INVENTORY)?;
    let sig = read_small(BUNDLE_SIGNATURE)?;
    let now = opts.at_time.unwrap_or_else(now_unix);
    let signer = trust.verify_detached(&inv_bytes, &sig, now)?;
    let inv = Inventory::from_bytes(&inv_bytes)?;
    let format = Format::parse(&inv.format)?;
    if !valid_component(&inv.repository)
        || !valid_component(&inv.channel)
        || !inv
            .generation
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        || inv.generation.is_empty()
    {
        return Err(vfail("inventory names are invalid"));
    }
    // Freshness and anti-rollback (S-100 replay): expired metadata is never
    // activated; an older or equal revision needs an explicit override.
    if let Some(vu) = inv
        .valid_until
        .as_deref()
        .and_then(crate::util::parse_rfc3339)
        && vu < now
    {
        return Err(Error::verification(
            "expired_metadata",
            "bundle metadata has expired; refresh the publication upstream",
        ));
    }
    let link_now = root
        .join(&inv.format)
        .join(&inv.repository)
        .join(&inv.channel);
    let active_dir = fs::canonicalize(&link_now).ok();
    let active_inv = active_dir.as_deref().and_then(read_inventory);
    if let Some(a) = &active_inv
        && a.revision >= inv.revision
        && !opts.allow_older
    {
        return Err(Error::conflict(
            "older_publication",
            format!(
                "bundle revision {} is not newer than the active revision {}; use --allow-older for a deliberate downgrade",
                inv.revision, a.revision
            ),
        ));
    }
    let prefix = format!("{}/{}/{}/", inv.format, inv.repository, inv.channel);
    let gname = format!("{}-a{}", inv.generation, &crate::util::new_id("x")[2..8]);
    let staging = root.join(".staging").join(&gname);
    fs::create_dir(&staging).map_err(|e| Error::io("create staging", e))?;
    let cleanup = |e: Error| {
        let _ = fsutil::remove_tree(&staging);
        e
    };
    let want: BTreeMap<&str, &super::publish::InventoryFile> =
        inv.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut seen = std::collections::BTreeSet::new();
    for e in entries {
        let mut e = e.map_err(|_| cleanup(vfail("corrupt tar entry")))?;
        let raw = e.path_bytes().into_owned();
        let p = std::str::from_utf8(&raw)
            .map_err(|_| cleanup(vfail("non-UTF-8 path")))?
            .to_string();
        if !e.header().entry_type().is_file() {
            return Err(cleanup(vfail("bundle contains a non-regular entry")));
        }
        let rel = p
            .strip_prefix(&prefix)
            .ok_or_else(|| cleanup(vfail("bundle contains an unexpected path")))?;
        let spec = want
            .get(rel)
            .ok_or_else(|| cleanup(vfail("bundle contains a file not listed in the inventory")))?;
        if !seen.insert(rel.to_string()) {
            return Err(cleanup(vfail("bundle contains a duplicate entry")));
        }
        if e.header().size().unwrap_or(u64::MAX) != spec.size {
            return Err(cleanup(vfail("bundle entry size does not match inventory")));
        }
        let dst = staging.join(rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|er| cleanup(Error::io("create directory", er)))?;
        }
        let out = fsutil::create_new(&dst, 0o444).map_err(cleanup)?;
        let mut hw = HashingWriter::new(out);
        std::io::copy(&mut (&mut e).take(spec.size), &mut hw)
            .map_err(|er| cleanup(Error::io("write file", er)))?;
        let (out, d, n) = hw.finish();
        if n != spec.size || d.hex() != spec.sha256 {
            return Err(cleanup(vfail(
                "bundle entry does not match inventory digest",
            )));
        }
        out.sync_all()
            .map_err(|er| cleanup(Error::io("sync", er)))?;
    }
    if seen.len() != inv.files.len() {
        return Err(cleanup(vfail(
            "bundle is missing files listed in the inventory",
        )));
    }
    verify_tree(&staging, &inv, format, trust, now, true).map_err(cleanup)?;
    // Retention (same rule as the management catalog): the active generation
    // and every generation whose supersession record is still within its
    // retention window keep their immutable paths reachable.
    let chan_gens = root
        .join(".generations")
        .join(&inv.format)
        .join(&inv.repository)
        .join(&inv.channel);
    let mut retained_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(&chan_gens) {
        for g in rd.flatten() {
            let d = g.path();
            let is_active = active_dir.as_deref() == Some(d.as_path());
            let live = is_active || read_superseded(&d).is_none_or(|r| r.retain_until > now);
            if live {
                retained_dirs.push(d);
            }
        }
    }
    retained_dirs.sort();
    let mut carried = 0usize;
    let mut new_inv = inv.clone();
    for g in &retained_dirs {
        let Some(old) = read_inventory(g) else {
            continue;
        };
        for f in old.files.iter().filter(|f| f.immutable) {
            if new_inv.files.iter().any(|n| n.path == f.path) {
                continue;
            }
            let src = g.join(&f.path);
            if fs::metadata(&src)
                .map(|m| m.len() == f.size)
                .unwrap_or(false)
                && fsutil::link_or_copy(&src, &staging.join(&f.path)).is_ok()
            {
                let mut c = f.clone();
                c.retained = true;
                new_inv.files.push(c);
                carried += 1;
            }
        }
    }
    new_inv.files.sort_by(|a, b| a.path.cmp(&b.path));
    // Monotonic Last-Modified for mutable entrypoints relative to the active generation.
    if let Some(active) = &active_dir {
        for f in new_inv.files.iter().filter(|f| !f.immutable) {
            super::publish::monotonic_mtime(&staging.join(&f.path), &active.join(&f.path))
                .map_err(cleanup)?;
        }
    }
    fsutil::write_new(&staging.join(INVENTORY), &new_inv.to_bytes(), 0o644).map_err(cleanup)?;
    verify_tree(&staging, &new_inv, format, trust, now, true).map_err(cleanup)?;
    fsutil::sync_tree(&staging).map_err(cleanup)?;
    fs::create_dir_all(&chan_gens).map_err(|e| cleanup(Error::io("create directory", e)))?;
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))
        .map_err(|e| cleanup(Error::io("chmod", e)))?;
    let final_dir = chan_gens.join(&gname);
    fs::rename(&staging, &final_dir).map_err(|e| cleanup(Error::io("move generation", e)))?;
    fsutil::sync_dir(&chan_gens)?;
    // Record supersession of the active generation *before* the switch: if
    // the switch fails it simply stays active (the active generation is never
    // removed), and the record is rewritten at the next supersession.
    if let Some(a) = &active_dir {
        let validity = active_inv.as_ref().and_then(inventory_validity);
        write_superseded(
            a,
            &SupersededRecord {
                superseded_at: now,
                retain_until: opts.retention.retain_until(now, validity),
                superseded_by: gname.clone(),
            },
        )?;
    }
    let link_dir = root.join(&inv.format).join(&inv.repository);
    fs::create_dir_all(&link_dir).map_err(|e| Error::io("create directory", e))?;
    let link = link_dir.join(&inv.channel);
    if let Ok(m) = fs::symlink_metadata(&link)
        && !m.file_type().is_symlink()
    {
        return Err(Error::invalid(
            "invalid_layout",
            "channel entry exists and is not a pointer",
        ));
    }
    let target = PathBuf::from("../../.generations")
        .join(&inv.format)
        .join(&inv.repository)
        .join(&inv.channel)
        .join(&gname);
    let tmp = link_dir.join(format!(
        ".{}.switch-{}",
        inv.channel,
        &crate::util::new_id("x")[2..12]
    ));
    std::os::unix::fs::symlink(&target, &tmp).map_err(|e| Error::io("create pointer", e))?;
    if let Err(e) = fs::rename(&tmp, &link) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io("switch pointer", e));
    }
    fsutil::sync_dir(&link_dir)?;
    // Cleanup: remove only generations whose supersession record has expired.
    // A non-active generation without a record (interrupted activation, or a
    // tree from an older Santa) gets a record now and is kept a full window.
    let mut removed = 0usize;
    if let Ok(rd) = fs::read_dir(&chan_gens) {
        for g in rd.flatten() {
            let d = g.path();
            if g.file_name().to_string_lossy() == gname || !d.is_dir() {
                continue;
            }
            match read_superseded(&d) {
                Some(r) if r.retain_until < now => {
                    if fsutil::remove_tree(&d).is_ok() {
                        removed += 1;
                    }
                }
                Some(_) => {}
                None => {
                    let validity = read_inventory(&d).as_ref().and_then(inventory_validity);
                    let _ = write_superseded(
                        &d,
                        &SupersededRecord {
                            superseded_at: now,
                            retain_until: opts.retention.retain_until(now, validity),
                            superseded_by: gname.clone(),
                        },
                    );
                }
            }
        }
    }
    drop(lockf);
    Ok(serde_json::json!({
        "activated": format!("{}/{}/{}", inv.format, inv.repository, inv.channel),
        "publication": inv.publication, "generation": gname, "signer": signer,
        "files": inv.files.len(), "retained_files_carried": carried, "expired_generations_removed": removed,
    }))
}
