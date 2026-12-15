//! Repositories, channels, drafts, snapshots and promotion (S-060, S-022).

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Actor, Manager, Page, paginate};
use crate::backend::Format;
use crate::backend::apt::AptSettings;
use crate::config::Scope;
use crate::error::{Error, Result};
use crate::util::{Sha256Digest, now_unix, rfc3339, validate_name};

fn default_true() -> bool {
    true
}
fn default_generic_days() -> u32 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RpmSettings {
    /// Target RPM architectures (e.g. x86_64, aarch64).
    pub architectures: Vec<String>,
    /// Accept `noarch` packages.
    #[serde(default = "default_true")]
    pub include_noarch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GenericSettings {
    /// Manifest validity (`expires_at` = issue + days).
    #[serde(default = "default_generic_days")]
    pub valid_days: u32,
}

impl RpmSettings {
    fn validate(&self) -> Result<()> {
        if self.architectures.is_empty() || self.architectures.len() > 16 {
            return Err(Error::invalid(
                "invalid_settings",
                "1-16 RPM architectures are required",
            ));
        }
        for a in &self.architectures {
            if a.is_empty()
                || a.len() > 32
                || !a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || a == "noarch"
                || a == "src"
            {
                return Err(Error::invalid(
                    "invalid_settings",
                    "invalid RPM architecture",
                ));
            }
        }
        Ok(())
    }
}

/// Validated, format-specific repository settings.
#[derive(Debug, Clone)]
pub enum Settings {
    Apt(AptSettings),
    Rpm(RpmSettings),
    Generic(GenericSettings),
}

impl Settings {
    pub fn parse(format: Format, v: &serde_json::Value) -> Result<Self> {
        let bad = |e: serde_json::Error| {
            Error::invalid("invalid_settings", format!("invalid settings: {e}"))
        };
        Ok(match format {
            Format::Apt => {
                let s: AptSettings = serde_json::from_value(v.clone()).map_err(bad)?;
                s.validate()?;
                Settings::Apt(s)
            }
            Format::Rpm => {
                let s: RpmSettings = serde_json::from_value(v.clone()).map_err(bad)?;
                s.validate()?;
                Settings::Rpm(s)
            }
            Format::Generic => {
                let v = if v.is_null() {
                    serde_json::json!({})
                } else {
                    v.clone()
                };
                let s: GenericSettings = serde_json::from_value(v).map_err(bad)?;
                if s.valid_days == 0 || s.valid_days > 3650 {
                    return Err(Error::invalid(
                        "invalid_settings",
                        "valid_days must be within 1..=3650",
                    ));
                }
                Settings::Generic(s)
            }
        })
    }
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Settings::Apt(s) => serde_json::to_value(s),
            Settings::Rpm(s) => serde_json::to_value(s),
            Settings::Generic(s) => serde_json::to_value(s),
        }
        .unwrap_or_default()
    }
    /// Metadata validity in days for this repository.
    pub fn valid_days(&self) -> Option<u32> {
        match self {
            Settings::Apt(s) => Some(s.valid_days),
            Settings::Rpm(_) => None,
            Settings::Generic(s) => Some(s.valid_days),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRepository {
    pub name: String,
    pub format: String,
    pub signing_key: String,
    #[serde(default)]
    pub settings: serde_json::Value,
    /// RPM only: fingerprints of trusted package-signing keys.
    #[serde(default)]
    pub trusted_keys: Vec<String>,
}

/// Internal repository record.
#[derive(Debug, Clone)]
pub struct Repo {
    pub id: i64,
    pub name: String,
    pub format: Format,
    pub settings: Settings,
    pub signing_key: String,
    pub trusted_keys: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct Channel {
    pub id: i64,
    pub repo_id: i64,
    pub name: String,
    pub draft_revision: i64,
    pub publish_revision: i64,
    pub current_publication: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct MemberRef {
    pub sha256: String,
    #[serde(default)]
    pub placement: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PutDraft {
    pub expected_revision: i64,
    pub members: Vec<MemberRef>,
}

pub(crate) fn load_repo(db: &Connection, name: &str) -> Result<Repo> {
    let r = db
        .query_row(
            "SELECT id, name, format, settings, signing_key, trusted_keys, created_at FROM repositories WHERE name=?1",
            params![name],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("repository_not_found", "repository not found"))?;
    let format = Format::parse(&r.2)?;
    let settings_v: serde_json::Value =
        serde_json::from_str(&r.3).map_err(|_| Error::internal("corrupt settings"))?;
    Ok(Repo {
        id: r.0,
        name: r.1,
        format,
        settings: Settings::parse(format, &settings_v)?,
        signing_key: r.4,
        trusted_keys: serde_json::from_str(&r.5).unwrap_or_default(),
        created_at: r.6,
    })
}

pub(crate) fn load_channel(db: &Connection, repo: &Repo, name: &str) -> Result<Channel> {
    db.query_row(
        "SELECT id, repo_id, name, draft_revision, publish_revision, current_publication FROM channels WHERE repo_id=?1 AND name=?2",
        params![repo.id, name],
        |r| {
            Ok(Channel {
                id: r.get(0)?,
                repo_id: r.get(1)?,
                name: r.get(2)?,
                draft_revision: r.get(3)?,
                publish_revision: r.get(4)?,
                current_publication: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| Error::not_found("channel_not_found", "channel not found"))
}

/// Public URL path of a channel relative to the published root.
pub fn channel_path(repo: &Repo, channel: &str) -> String {
    format!("{}/{}/{}", repo.format.as_str(), repo.name, channel)
}

fn repo_view(db: &Connection, r: &Repo) -> Result<serde_json::Value> {
    let mut st = db.prepare("SELECT name FROM channels WHERE repo_id=?1 ORDER BY name")?;
    let channels: Vec<String> = st
        .query_map(params![r.id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(serde_json::json!({
        "name": r.name, "format": r.format.as_str(), "settings": r.settings.to_json(),
        "signing_key": r.signing_key, "trusted_keys": r.trusted_keys,
        "public_key_path": format!("keys/{}.asc", r.signing_key),
        "created_at": rfc3339(r.created_at), "channels": channels,
    }))
}

struct ArtifactBrief {
    format: String,
    coordinate: String,
    display_name: String,
    /// All trusted signers recorded at import (RPM only; primary
    /// fingerprints, historical).
    signers: Vec<String>,
    /// Verified per-key signer identities (RPM only). `None` when the
    /// record has no key-level evidence (review N-01).
    signer_keys: Option<Vec<crate::openpgp::SignerIdentity>>,
    arch: String,
}

fn artifact_brief(db: &Connection, hex: &str) -> Result<ArtifactBrief> {
    let (format, coordinate, display_name, signer, meta): (String, String, String, Option<String>, String) = db
        .query_row(
            "SELECT format, coordinate, display_name, signer, metadata FROM artifacts WHERE sha256=?1",
            params![hex],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(|| Error::invalid("artifact_not_found", format!("artifact sha256:{hex} is not imported")))?;
    let m: serde_json::Value = serde_json::from_str(&meta).unwrap_or_default();
    let arch = m
        .get("architecture")
        .or_else(|| m.get("arch"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut signers: Vec<String> = m
        .get("signers")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if let Some(sg) = signer
        && !signers.contains(&sg)
    {
        signers.insert(0, sg);
    }
    let signer_keys = m
        .get("signer_keys")
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    Ok(ArtifactBrief {
        format,
        coordinate,
        display_name,
        signers,
        signer_keys,
        arch,
    })
}

/// Current authorization of an RPM for a repository (S-042/S-101, review
/// N-01). At least one header signature verified at import must have been
/// made by a key that is, *now*:
///
/// * part of a certificate listed in the repository's `trusted_keys`;
/// * part of a currently loaded trusted certificate whose primary key is
///   not revoked and not expired;
/// * itself (primary key or subkey) validly bound, signing-capable, within
///   the algorithm policy, not revoked and not expired.
///
/// Any verified revocation withdraws authorization for every signature by
/// the revoked key, whenever that signature was made. Records without
/// per-key evidence are refused (`signer_evidence_incomplete`). Historical
/// verification records are never rewritten; this decides only whether the
/// bytes may be admitted or published now.
pub(crate) fn rpm_authorized(
    signer_keys: Option<&[crate::openpgp::SignerIdentity]>,
    repo_trusted: &[String],
    current: &crate::openpgp::TrustSet,
    now: i64,
) -> Result<crate::openpgp::SignerIdentity> {
    let Some(ids) = signer_keys else {
        return Err(Error::verification(
            "signer_evidence_incomplete",
            "the import record has no verified signing-key identity; re-import the package or provide the signing certificate in trusted_keys_dir and restart",
        ));
    };
    let mut last = Error::verification(
        "untrusted_signer",
        "no package signer is trusted for this repository",
    );
    for id in ids {
        if !repo_trusted
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&id.primary))
        {
            continue;
        }
        match current.check_current_key(id, now) {
            Ok(()) => return Ok(id.clone()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Re-evaluates the package-signing trust of every RPM member of a snapshot
/// against the current policy. Returns the unauthorized members.
pub(crate) fn unauthorized_members(
    db: &Connection,
    repo: &Repo,
    snapshot: &str,
    current: &crate::openpgp::TrustSet,
    now: i64,
) -> Result<Vec<serde_json::Value>> {
    if repo.format != Format::Rpm {
        return Ok(Vec::new());
    }
    let mut st =
        db.prepare("SELECT sha256 FROM snapshot_members WHERE snapshot_id=?1 ORDER BY sha256")?;
    let hexes: Vec<String> = st
        .query_map(params![snapshot], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut bad = Vec::new();
    for h in hexes {
        let a = artifact_brief(db, &h)?;
        if let Err(e) = rpm_authorized(a.signer_keys.as_deref(), &repo.trusted_keys, current, now) {
            bad.push(serde_json::json!({"sha256": format!("sha256:{h}"), "coordinate": a.coordinate, "signers": a.signers, "signer_keys": a.signer_keys, "reason": e.code}));
        }
    }
    Ok(bad)
}

impl Manager {
    pub fn create_repository(
        &self,
        actor: &Actor,
        req: CreateRepository,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        validate_name("repository", &req.name)?;
        let format = Format::parse(&req.format)?;
        let settings = Settings::parse(format, &req.settings)?;
        let fpr = req.signing_key.to_ascii_uppercase();
        if !self.has_signing_key(&fpr) {
            return Err(Error::invalid(
                "unknown_signing_key",
                "signing_key is not a loaded repository signing key",
            ));
        }
        let mut trusted: Vec<String> = req
            .trusted_keys
            .iter()
            .map(|k| k.to_ascii_uppercase())
            .collect();
        trusted.sort();
        trusted.dedup();
        match format {
            Format::Rpm => {
                if trusted.is_empty() {
                    return Err(Error::invalid(
                        "missing_trust",
                        "RPM repositories require at least one trusted package-signing key",
                    ));
                }
                let known = self.trusted().fingerprints();
                if let Some(k) = trusted.iter().find(|k| !known.contains(k)) {
                    return Err(Error::invalid(
                        "unknown_trusted_key",
                        format!("trusted key {k} is not provisioned in trusted_keys_dir"),
                    ));
                }
                if trusted.contains(&fpr) {
                    return Err(Error::invalid(
                        "key_separation",
                        "the repository metadata signing key must not also be a package-signing trust anchor",
                    ));
                }
            }
            _ => {
                if !trusted.is_empty() {
                    return Err(Error::invalid(
                        "invalid_settings",
                        "trusted_keys only apply to RPM repositories",
                    ));
                }
            }
        }
        let _w = self.writer();
        let db = self.db();
        let tx = db.unchecked_transaction()?;
        let exists: bool = tx
            .query_row(
                "SELECT 1 FROM repositories WHERE name=?1",
                params![req.name],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if exists {
            return Err(Error::conflict(
                "repository_exists",
                "repository already exists",
            ));
        }
        tx.execute(
            "INSERT INTO repositories(name, format, settings, signing_key, trusted_keys, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![req.name, format.as_str(), settings.to_json().to_string(), fpr, serde_json::to_string(&trusted).unwrap_or_default(), now_unix()],
        )?;
        self.audit(
            &tx,
            actor,
            "repository.create",
            &req.name,
            "success",
            serde_json::json!({"format": format.as_str(), "signing_key": fpr}),
        )?;
        tx.commit()?;
        let r = load_repo(&db, &req.name)?;
        repo_view(&db, &r)
    }

    /// Key rotation: selects a different loaded signing key for future
    /// publications (administrator). Existing generations are unchanged;
    /// clients must trust the new key before the next publish/refresh.
    pub fn set_signing_key(
        &self,
        actor: &Actor,
        name: &str,
        fpr: &str,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        let fpr = fpr.to_ascii_uppercase();
        if !self.has_signing_key(&fpr) {
            return Err(Error::invalid(
                "unknown_signing_key",
                "signing_key is not a loaded repository signing key",
            ));
        }
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, name)?;
            if r.format == Format::Rpm && r.trusted_keys.contains(&fpr) {
                return Err(Error::invalid(
                    "key_separation",
                    "the repository metadata signing key must not also be a package-signing trust anchor",
                ));
            }
            db.execute(
                "UPDATE repositories SET signing_key=?1 WHERE id=?2",
                params![fpr, r.id],
            )?;
            self.audit(
                &db,
                actor,
                "repository.rotate_signing_key",
                name,
                "success",
                serde_json::json!({"old": r.signing_key, "new": fpr}),
            )?;
        }
        self.get_repository(name)
    }

    /// Changes the repository-scoped set of trusted RPM package-signing keys
    /// (administrator, audited). Withdrawal takes effect immediately for all
    /// admission and publication boundaries; existing generations are not
    /// rewritten (see docs/OPERATIONS.md, package-signing compromise).
    pub fn set_trusted_keys(
        &self,
        actor: &Actor,
        name: &str,
        keys: &[String],
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        let mut trusted: Vec<String> = keys.iter().map(|k| k.to_ascii_uppercase()).collect();
        trusted.sort();
        trusted.dedup();
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, name)?;
            if r.format != Format::Rpm {
                return Err(Error::invalid(
                    "invalid_settings",
                    "trusted_keys only apply to RPM repositories",
                ));
            }
            if trusted.is_empty() {
                return Err(Error::invalid(
                    "missing_trust",
                    "RPM repositories require at least one trusted package-signing key",
                ));
            }
            let known = self.trusted().fingerprints();
            if let Some(k) = trusted.iter().find(|k| !known.contains(k)) {
                return Err(Error::invalid(
                    "unknown_trusted_key",
                    format!("trusted key {k} is not provisioned in trusted_keys_dir"),
                ));
            }
            if trusted.contains(&r.signing_key) {
                return Err(Error::invalid(
                    "key_separation",
                    "the repository metadata signing key must not also be a package-signing trust anchor",
                ));
            }
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "UPDATE repositories SET trusted_keys=?1 WHERE id=?2",
                params![serde_json::to_string(&trusted).unwrap_or_default(), r.id],
            )?;
            crate::catalog::bump_epoch(&tx)?;
            self.audit(
                &tx,
                actor,
                "repository.set_trusted_keys",
                name,
                "success",
                serde_json::json!({"old": r.trusted_keys, "new": trusted}),
            )?;
            tx.commit()?;
        }
        self.get_repository(name)
    }

    pub fn list_repositories(
        &self,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<Page<serde_json::Value>> {
        let limit = limit.clamp(1, self.cfg.limits.max_page_size);
        let db = self.db();
        let mut st =
            db.prepare("SELECT name FROM repositories WHERE name > ?1 ORDER BY name LIMIT ?2")?;
        let names: Vec<String> = st
            .query_map(params![cursor.unwrap_or(""), i64::from(limit) + 1], |r| {
                r.get(0)
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut rows = Vec::new();
        for n in names {
            let r = load_repo(&db, &n)?;
            rows.push((n, repo_view(&db, &r)?));
        }
        Ok(paginate(rows, limit))
    }

    pub fn get_repository(&self, name: &str) -> Result<serde_json::Value> {
        let db = self.db();
        let r = load_repo(&db, name)?;
        repo_view(&db, &r)
    }

    /// Deletes a repository that has never been published and has no
    /// snapshots. `confirm` must equal the repository name.
    pub fn delete_repository(
        &self,
        actor: &Actor,
        name: &str,
        confirm: Option<&str>,
    ) -> Result<()> {
        actor.require(Scope::Administrator)?;
        if confirm != Some(name) {
            return Err(Error::invalid(
                "confirmation_required",
                "destructive operation requires confirm=<repository name>",
            ));
        }
        let _w = self.writer();
        let db = self.db();
        let r = load_repo(&db, name)?;
        let pubs: i64 = db.query_row(
            "SELECT count(*) FROM publications WHERE repo_id=?1 AND state <> 'failed'",
            params![r.id],
            |r| r.get(0),
        )?;
        let snaps: i64 = db.query_row(
            "SELECT count(*) FROM snapshots WHERE repo_id=?1",
            params![r.id],
            |r| r.get(0),
        )?;
        if pubs > 0 || snaps > 0 {
            return Err(Error::conflict(
                "repository_in_use",
                "repository has snapshots or publication history and cannot be deleted",
            ));
        }
        let tx = db.unchecked_transaction()?;
        tx.execute("DELETE FROM draft_members WHERE channel_id IN (SELECT id FROM channels WHERE repo_id=?1)", params![r.id])?;
        tx.execute("DELETE FROM publications WHERE repo_id=?1", params![r.id])?;
        tx.execute("DELETE FROM channels WHERE repo_id=?1", params![r.id])?;
        tx.execute("DELETE FROM coordinates WHERE repo_id=?1", params![r.id])?;
        tx.execute("DELETE FROM repositories WHERE id=?1", params![r.id])?;
        crate::catalog::bump_epoch(&tx)?;
        self.audit(
            &tx,
            actor,
            "repository.delete",
            name,
            "success",
            serde_json::json!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn create_channel(
        &self,
        actor: &Actor,
        repo: &str,
        name: &str,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        validate_name("channel", name)?;
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let tx = db.unchecked_transaction()?;
            if load_channel(&tx, &r, name).is_ok() {
                return Err(Error::conflict("channel_exists", "channel already exists"));
            }
            tx.execute(
                "INSERT INTO channels(repo_id, name, created_at) VALUES (?1,?2,?3)",
                params![r.id, name, now_unix()],
            )?;
            self.audit(
                &tx,
                actor,
                "channel.create",
                &format!("{repo}/{name}"),
                "success",
                serde_json::json!({}),
            )?;
            tx.commit()?;
        }
        self.get_channel(repo, name)
    }

    pub fn list_channels(&self, repo: &str) -> Result<Page<serde_json::Value>> {
        let names: Vec<String> = {
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let mut st = db.prepare("SELECT name FROM channels WHERE repo_id=?1 ORDER BY name")?;
            st.query_map(params![r.id], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?
        };
        let mut items = Vec::new();
        for n in names {
            items.push(self.get_channel(repo, &n)?);
        }
        Ok(Page {
            items,
            next_cursor: None,
        })
    }

    pub fn get_channel(&self, repo: &str, name: &str) -> Result<serde_json::Value> {
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let c = load_channel(&db, &r, name)?;
        let now = now_unix();
        let current = match &c.current_publication {
            Some(id) => db
                .query_row(
                    "SELECT id, snapshot_id, revision, issued_at, valid_until, kind FROM publications WHERE id=?1",
                    params![id],
                    |row| {
                        let vu: Option<i64> = row.get(4)?;
                        Ok(serde_json::json!({
                            "id": row.get::<_, String>(0)?, "snapshot": row.get::<_, String>(1)?,
                            "revision": row.get::<_, i64>(2)?, "issued_at": rfc3339(row.get(3)?),
                            "valid_until": vu.map(rfc3339), "expired": vu.is_some_and(|v| v < now),
                            "kind": row.get::<_, String>(5)?,
                        }))
                    },
                )
                .optional()?,
            None => None,
        };
        let members: i64 = db.query_row(
            "SELECT count(*) FROM draft_members WHERE channel_id=?1",
            params![c.id],
            |r| r.get(0),
        )?;
        Ok(serde_json::json!({
            "repository": r.name, "name": c.name, "path": format!("{}/", channel_path(&r, &c.name)),
            "draft_revision": c.draft_revision, "draft_members": members,
            "publish_revision": c.publish_revision, "current_publication": current,
        }))
    }

    pub fn get_draft(&self, repo: &str, channel: &str) -> Result<serde_json::Value> {
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let c = load_channel(&db, &r, channel)?;
        let mut st = db.prepare(
            "SELECT d.sha256, d.placement, a.coordinate, a.display_name FROM draft_members d JOIN artifacts a ON a.sha256=d.sha256 \
             WHERE d.channel_id=?1 ORDER BY d.placement, a.coordinate, d.sha256",
        )?;
        let members: Vec<serde_json::Value> = st
            .query_map(params![c.id], |r| {
                Ok(serde_json::json!({
                    "sha256": format!("sha256:{}", r.get::<_, String>(0)?), "placement": r.get::<_, String>(1)?,
                    "coordinate": r.get::<_, String>(2)?, "display_name": r.get::<_, String>(3)?,
                }))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(
            serde_json::json!({"repository": r.name, "channel": c.name, "revision": c.draft_revision, "members": members}),
        )
    }

    /// Validates a membership set against repository settings, trust and
    /// coordinate history. Returns canonical (hex, placement, coordinate) rows.
    fn validate_members(
        &self,
        db: &Connection,
        r: &Repo,
        members: &[MemberRef],
    ) -> Result<Vec<(String, String, String)>> {
        if members.len() > self.cfg.limits.max_members as usize {
            return Err(Error::too_large(
                "too_many_members",
                "membership exceeds max_members",
            ));
        }
        let current = self.trusted();
        let mut out: Vec<(String, String, String)> = Vec::with_capacity(members.len());
        for m in members {
            let hex = Sha256Digest::parse(&m.sha256)?.hex();
            let a = artifact_brief(db, &hex)?;
            if a.format != r.format.artifact_name() {
                return Err(Error::invalid(
                    "format_mismatch",
                    format!(
                        "{} is a {} artifact, repository is {}",
                        a.display_name,
                        a.format,
                        r.format.as_str()
                    ),
                ));
            }
            match &r.settings {
                Settings::Apt(s) => {
                    if !s.components.contains(&m.placement) {
                        return Err(Error::invalid(
                            "invalid_placement",
                            "placement must be one of the repository components",
                        ));
                    }
                    if a.arch != "all" && !s.architectures.contains(&a.arch) {
                        return Err(Error::invalid(
                            "architecture_mismatch",
                            format!(
                                "{} has architecture {} which is not a repository target",
                                a.display_name, a.arch
                            ),
                        ));
                    }
                }
                Settings::Rpm(s) => {
                    if !m.placement.is_empty() {
                        return Err(Error::invalid(
                            "invalid_placement",
                            "RPM members have no placement",
                        ));
                    }
                    let ok = s.architectures.contains(&a.arch)
                        || (a.arch == "noarch" && s.include_noarch);
                    if !ok {
                        return Err(Error::invalid(
                            "architecture_mismatch",
                            format!(
                                "{} has architecture {} which is not a repository target",
                                a.display_name, a.arch
                            ),
                        ));
                    }
                    if let Err(e) = rpm_authorized(
                        a.signer_keys.as_deref(),
                        &r.trusted_keys,
                        &current,
                        now_unix(),
                    ) {
                        let keys = a
                            .signer_keys
                            .as_deref()
                            .map(|ids| {
                                ids.iter()
                                    .map(|i| format!("{} (certificate {})", i.key, i.primary))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_else(|| a.signers.join(", "));
                        return Err(Error::verification(
                            "untrusted_signer",
                            format!(
                                "{} is signed by {keys}, which is not currently authorized for this repository ({}: {})",
                                a.display_name, e.code, e.message
                            ),
                        ));
                    }
                }
                Settings::Generic(_) => {
                    if !m.placement.is_empty() {
                        return Err(Error::invalid(
                            "invalid_placement",
                            "generic members have no placement",
                        ));
                    }
                }
            }
            out.push((hex, m.placement.clone(), a.coordinate));
        }
        out.sort();
        if out.windows(2).any(|w| w[0].0 == w[1].0 && w[0].1 == w[1].1) {
            return Err(Error::invalid("duplicate_member", "duplicate member"));
        }
        // Coordinates must resolve to one digest, within the set and across history.
        let mut by_coord: std::collections::BTreeMap<&str, &str> =
            std::collections::BTreeMap::new();
        for (hex, _, coord) in &out {
            if let Some(prev) = by_coord.insert(coord, hex)
                && prev != hex
            {
                return Err(Error::conflict(
                    "coordinate_conflict",
                    format!("{coord} refers to different bytes in this membership"),
                ));
            }
            let hist: Option<String> = db
                .query_row(
                    "SELECT sha256 FROM coordinates WHERE repo_id=?1 AND coordinate=?2",
                    params![r.id, coord],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(h) = hist
                && &h != hex
            {
                return Err(Error::conflict(
                    "coordinate_conflict",
                    format!(
                        "{coord} was already published with different bytes; use a new version/release"
                    ),
                ));
            }
        }
        Ok(out)
    }

    pub fn put_draft(
        &self,
        actor: &Actor,
        repo: &str,
        channel: &str,
        req: PutDraft,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let c = load_channel(&db, &r, channel)?;
            if c.draft_revision != req.expected_revision {
                return Err(Error::conflict(
                    "revision_conflict",
                    format!(
                        "draft revision is {}, expected {}",
                        c.draft_revision, req.expected_revision
                    ),
                ));
            }
            let rows = self.validate_members(&db, &r, &req.members)?;
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM draft_members WHERE channel_id=?1",
                params![c.id],
            )?;
            for (hex, placement, _) in &rows {
                tx.execute(
                    "INSERT INTO draft_members(channel_id, sha256, placement) VALUES (?1,?2,?3)",
                    params![c.id, hex, placement],
                )?;
            }
            tx.execute(
                "UPDATE channels SET draft_revision=draft_revision+1 WHERE id=?1",
                params![c.id],
            )?;
            crate::catalog::bump_epoch(&tx)?;
            self.audit(
                &tx,
                actor,
                "draft.replace",
                &format!("{repo}/{channel}"),
                "success",
                serde_json::json!({"revision": c.draft_revision + 1, "members": rows.len()}),
            )?;
            tx.commit()?;
        }
        self.get_draft(repo, channel)
    }

    fn snapshot_view(
        &self,
        db: &Connection,
        id: &str,
        with_members: bool,
    ) -> Result<serde_json::Value> {
        let v = db
            .query_row(
                "SELECT s.id, r.name, s.source_channel, s.content_digest, s.member_count, s.pinned, s.created_at, s.created_by \
                 FROM snapshots s JOIN repositories r ON r.id=s.repo_id WHERE s.id=?1",
                params![id],
                |r| {
                    Ok(serde_json::json!({
                        "id": r.get::<_, String>(0)?, "repository": r.get::<_, String>(1)?,
                        "source_channel": r.get::<_, Option<String>>(2)?, "content_digest": r.get::<_, String>(3)?,
                        "member_count": r.get::<_, i64>(4)?, "pinned": r.get::<_, i64>(5)? != 0,
                        "created_at": rfc3339(r.get(6)?), "created_by": r.get::<_, String>(7)?,
                    }))
                },
            )
            .optional()?
            .ok_or_else(|| Error::not_found("snapshot_not_found", "snapshot not found"))?;
        if !with_members {
            return Ok(v);
        }
        let mut st = db.prepare(
            "SELECT m.sha256, m.placement, a.coordinate FROM snapshot_members m JOIN artifacts a ON a.sha256=m.sha256 \
             WHERE m.snapshot_id=?1 ORDER BY m.placement, a.coordinate, m.sha256",
        )?;
        let members: Vec<serde_json::Value> = st
            .query_map(params![id], |r| {
                Ok(serde_json::json!({"sha256": format!("sha256:{}", r.get::<_, String>(0)?), "placement": r.get::<_, String>(1)?, "coordinate": r.get::<_, String>(2)?}))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut v = v;
        v["members"] = serde_json::Value::Array(members);
        Ok(v)
    }

    /// Freezes a channel draft into an immutable snapshot.
    pub fn create_snapshot(
        &self,
        actor: &Actor,
        repo: &str,
        channel: &str,
        expected_revision: Option<i64>,
        pinned: bool,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        let id = crate::util::new_id("snap");
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let c = load_channel(&db, &r, channel)?;
            if let Some(e) = expected_revision
                && e != c.draft_revision
            {
                return Err(Error::conflict(
                    "revision_conflict",
                    format!("draft revision is {}, expected {e}", c.draft_revision),
                ));
            }
            let members: Vec<MemberRef> = {
                let mut st =
                    db.prepare("SELECT sha256, placement FROM draft_members WHERE channel_id=?1")?;
                st.query_map(params![c.id], |r| {
                    Ok(MemberRef {
                        sha256: r.get(0)?,
                        placement: r.get(1)?,
                    })
                })?
                .collect::<std::result::Result<_, _>>()?
            };
            let rows = self.validate_members(&db, &r, &members)?;
            let canon = serde_json::json!({
                "format": r.format.as_str(), "settings": r.settings.to_json(),
                "members": rows.iter().map(|(h, p, _)| [h.clone(), p.clone()]).collect::<Vec<_>>(),
            });
            let content_digest = Sha256Digest::of(canon.to_string().as_bytes()).prefixed();
            let now = now_unix();
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO snapshots(id, repo_id, source_channel, settings, content_digest, member_count, pinned, created_at, created_by) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![id, r.id, c.name, r.settings.to_json().to_string(), content_digest, rows.len() as i64, pinned as i64, now, actor.id],
            )?;
            for (hex, placement, coord) in &rows {
                tx.execute("INSERT INTO snapshot_members(snapshot_id, sha256, placement) VALUES (?1,?2,?3)", params![id, hex, placement])?;
                tx.execute(
                    "INSERT OR IGNORE INTO coordinates(repo_id, coordinate, sha256, first_seen) VALUES (?1,?2,?3,?4)",
                    params![r.id, coord, hex, now],
                )?;
            }
            crate::catalog::bump_epoch(&tx)?;
            self.audit(&tx, actor, "snapshot.create", &format!("{repo}/{id}"), "success", serde_json::json!({"channel": channel, "draft_revision": c.draft_revision, "members": rows.len(), "content_digest": content_digest}))?;
            tx.commit()?;
        }
        let db = self.db();
        self.snapshot_view(&db, &id, true)
    }

    pub fn list_snapshots(
        &self,
        repo: &str,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<Page<serde_json::Value>> {
        let limit = limit.clamp(1, self.cfg.limits.max_page_size);
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let mut st = db.prepare(
            "SELECT id FROM snapshots WHERE repo_id=?1 AND id > ?2 ORDER BY id LIMIT ?3",
        )?;
        let ids: Vec<String> = st
            .query_map(
                params![r.id, cursor.unwrap_or(""), i64::from(limit) + 1],
                |r| r.get(0),
            )?
            .collect::<std::result::Result<_, _>>()?;
        let mut rows = Vec::new();
        for id in ids {
            rows.push((id.clone(), self.snapshot_view(&db, &id, false)?));
        }
        Ok(paginate(rows, limit))
    }

    pub fn get_snapshot(&self, repo: &str, id: &str) -> Result<serde_json::Value> {
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let v = self.snapshot_view(&db, id, true)?;
        if v["repository"] != r.name.as_str() {
            return Err(Error::not_found("snapshot_not_found", "snapshot not found"));
        }
        Ok(v)
    }

    pub fn set_snapshot_pin(
        &self,
        actor: &Actor,
        repo: &str,
        id: &str,
        pinned: bool,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let n = db.execute(
                "UPDATE snapshots SET pinned=?1 WHERE id=?2 AND repo_id=?3",
                params![pinned as i64, id, r.id],
            )?;
            if n == 0 {
                return Err(Error::not_found("snapshot_not_found", "snapshot not found"));
            }
            crate::catalog::bump_epoch(&db)?;
            self.audit(
                &db,
                actor,
                if pinned {
                    "snapshot.pin"
                } else {
                    "snapshot.unpin"
                },
                &format!("{repo}/{id}"),
                "success",
                serde_json::json!({}),
            )?;
        }
        self.get_snapshot(repo, id)
    }

    /// Deletes an unpinned snapshot that no retained publication references.
    pub fn delete_snapshot(
        &self,
        actor: &Actor,
        repo: &str,
        id: &str,
        confirm: bool,
    ) -> Result<()> {
        actor.require(Scope::Administrator)?;
        if !confirm {
            return Err(Error::invalid(
                "confirmation_required",
                "destructive operation requires confirm=true",
            ));
        }
        let _w = self.writer();
        let db = self.db();
        let r = load_repo(&db, repo)?;
        let (pinned,): (i64,) = db
            .query_row(
                "SELECT pinned FROM snapshots WHERE id=?1 AND repo_id=?2",
                params![id, r.id],
                |r| Ok((r.get(0)?,)),
            )
            .optional()?
            .ok_or_else(|| Error::not_found("snapshot_not_found", "snapshot not found"))?;
        if pinned != 0 {
            return Err(Error::conflict("snapshot_pinned", "snapshot is pinned"));
        }
        let refs: i64 = db.query_row(
            "SELECT count(*) FROM publications WHERE snapshot_id=?1 AND state NOT IN ('removed','failed')",
            params![id],
            |r| r.get(0),
        )?;
        if refs > 0 {
            return Err(Error::conflict(
                "snapshot_in_use",
                "snapshot is referenced by an active or retained publication",
            ));
        }
        let tx = db.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM snapshot_members WHERE snapshot_id=?1",
            params![id],
        )?;
        // Publications that were removed/failed keep history but lose the snapshot link.
        let hist: i64 = tx.query_row(
            "SELECT count(*) FROM publications WHERE snapshot_id=?1",
            params![id],
            |r| r.get(0),
        )?;
        if hist > 0 {
            return Err(Error::conflict(
                "snapshot_in_use",
                "snapshot has publication history; keep it for audit",
            ));
        }
        tx.execute("DELETE FROM snapshots WHERE id=?1", params![id])?;
        crate::catalog::bump_epoch(&tx)?;
        self.audit(
            &tx,
            actor,
            "snapshot.delete",
            &format!("{repo}/{id}"),
            "success",
            serde_json::json!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Copies an immutable snapshot's membership into a channel draft.
    pub fn promote(
        &self,
        actor: &Actor,
        repo: &str,
        channel: &str,
        snapshot: &str,
        expected_revision: i64,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Publisher)?;
        {
            let _w = self.writer();
            let db = self.db();
            let r = load_repo(&db, repo)?;
            let c = load_channel(&db, &r, channel)?;
            if c.draft_revision != expected_revision {
                return Err(Error::conflict(
                    "revision_conflict",
                    format!(
                        "draft revision is {}, expected {expected_revision}",
                        c.draft_revision
                    ),
                ));
            }
            let srepo: i64 = db
                .query_row(
                    "SELECT repo_id FROM snapshots WHERE id=?1",
                    params![snapshot],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::not_found("snapshot_not_found", "snapshot not found"))?;
            if srepo != r.id {
                return Err(Error::invalid(
                    "cross_repository_promotion",
                    "promotion across repositories is not supported in v0.1.0",
                ));
            }
            let bad = unauthorized_members(&db, &r, snapshot, &self.trusted(), now_unix())?;
            if !bad.is_empty() {
                return Err(Error::verification(
                    "untrusted_signer",
                    "snapshot contains packages whose signing key is no longer trusted for this repository",
                )
                .with_details(serde_json::json!({"artifacts": bad})));
            }
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM draft_members WHERE channel_id=?1",
                params![c.id],
            )?;
            tx.execute(
                "INSERT INTO draft_members(channel_id, sha256, placement) SELECT ?1, sha256, placement FROM snapshot_members WHERE snapshot_id=?2",
                params![c.id, snapshot],
            )?;
            tx.execute(
                "UPDATE channels SET draft_revision=draft_revision+1 WHERE id=?1",
                params![c.id],
            )?;
            crate::catalog::bump_epoch(&tx)?;
            self.audit(
                &tx,
                actor,
                "channel.promote",
                &format!("{repo}/{channel}"),
                "success",
                serde_json::json!({"snapshot": snapshot, "revision": c.draft_revision + 1}),
            )?;
            tx.commit()?;
        }
        self.get_draft(repo, channel)
    }
}
