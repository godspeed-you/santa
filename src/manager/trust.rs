//! Package-signing trust material lifecycle (review N-01, N-05).
//!
//! * Known revocations: every verified revocation signature of a loaded
//!   trusted certificate is recorded in the catalog (`key_revocations`) and
//!   re-applied whenever `trusted_keys_dir` is loaded. Replacing a
//!   certificate file by an older copy, or restoring one from an old
//!   backup, therefore cannot resurrect a revoked primary key or subkey.
//!   Records are never deleted; revocation in OpenPGP is permanent, and a
//!   compromised key is replaced by a new key, not "un-revoked".
//! * Signer evidence: RPM records written before rc.3 carry only primary
//!   fingerprints. At startup their stored header signatures are verified
//!   again against the loaded certificates and the identities of the keys
//!   that actually made them are added to the record (the import-time
//!   verification record itself is kept unchanged). A record that cannot be
//!   re-verified keeps no key identity and is refused at every boundary
//!   (`signer_evidence_incomplete`); identities are never inferred.

use rusqlite::params;

use super::{Actor, Manager};
use crate::error::Result;
use crate::openpgp::{RevocationRecord, SignerIdentity};
use crate::util::{Sha256Digest, now_unix, rfc3339};

impl Manager {
    /// Re-applies recorded revocations to the loaded certificates and
    /// records revocations seen for the first time.
    pub(super) fn sync_revocations(&self) -> Result<()> {
        let actor = Actor::system("trust");
        let db = self.db();
        let stored: Vec<RevocationRecord> = {
            let mut st =
                db.prepare("SELECT primary_fpr, key_fpr, packet FROM key_revocations ORDER BY first_seen, packet_sha256")?;
            st.query_map([], |r| {
                Ok(RevocationRecord {
                    primary: r.get(0)?,
                    key: r.get(1)?,
                    packet: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?
        };
        let mut trusted = self.trusted.write().unwrap_or_else(|p| p.into_inner());
        for r in &stored {
            if trusted.apply_revocation(r) {
                crate::log::warn(
                    "trust",
                    "a loaded certificate lacked a known revocation; the recorded revocation was re-applied",
                    serde_json::json!({"certificate": r.primary, "revoked_key": r.key}),
                );
                self.audit(
                    &db,
                    &actor,
                    "trust.revocation_reapplied",
                    &r.primary,
                    "success",
                    serde_json::json!({"revoked_key": r.key}),
                )?;
            }
        }
        let now = now_unix();
        for r in trusted.revocations() {
            let h = Sha256Digest::of(&r.packet).hex();
            let n = db.execute(
                "INSERT OR IGNORE INTO key_revocations(packet_sha256, primary_fpr, key_fpr, packet, first_seen) VALUES (?1,?2,?3,?4,?5)",
                params![h, r.primary, r.key, r.packet, now],
            )?;
            if n > 0 {
                self.audit(
                    &db,
                    &actor,
                    "trust.revocation_recorded",
                    &r.primary,
                    "success",
                    serde_json::json!({"revoked_key": r.key, "packet_sha256": h}),
                )?;
            }
        }
        Ok(())
    }

    /// Adds verified per-key signer identities to RPM records that predate
    /// them, by re-verifying the stored header signatures.
    pub(super) fn backfill_signer_identities(&self) -> Result<()> {
        let actor = Actor::system("trust");
        let rows: Vec<(String, String)> = {
            let db = self.db();
            let mut st = db.prepare(
                "SELECT sha256, metadata FROM artifacts WHERE format='rpm' ORDER BY sha256",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        let trust = self.trusted();
        let now = now_unix();
        for (hex, meta) in rows {
            let mut m: serde_json::Value = serde_json::from_str(&meta).unwrap_or_default();
            if m.get("signer_keys").is_some_and(|v| !v.is_null()) {
                continue;
            }
            let d = Sha256Digest::parse(&hex)?;
            let obj = self.object_path(&d);
            let result = std::fs::File::open(&obj)
                .map_err(|e| crate::error::Error::io("open object", e))
                .and_then(|mut f| {
                    let len = f
                        .metadata()
                        .map_err(|e| crate::error::Error::io("stat object", e))?
                        .len();
                    crate::backend::rpm::verify_header_signers(
                        &mut f,
                        len,
                        &self.cfg.limits,
                        &trust,
                        now,
                    )
                });
            let db = self.db();
            match result {
                Ok(ids) => {
                    let ids: Vec<SignerIdentity> = ids;
                    m["signer_keys"] = serde_json::to_value(&ids).unwrap_or_default();
                    m["signer_keys_source"] = serde_json::json!({"reverified_at": rfc3339(now), "reason": "record predates per-key signer evidence"});
                    db.execute(
                        "UPDATE artifacts SET metadata=?1 WHERE sha256=?2",
                        params![m.to_string(), hex],
                    )?;
                    self.audit(
                        &db,
                        &actor,
                        "artifact.signers_reverified",
                        &format!("sha256:{hex}"),
                        "success",
                        serde_json::json!({"signer_keys": ids}),
                    )?;
                }
                Err(e) => {
                    // Retried at every start (trust material may change);
                    // logged, not audited, to keep the audit trail bounded.
                    crate::log::warn(
                        "trust",
                        "stored RPM could not be re-verified; it stays without signer-key evidence and is refused for new use",
                        serde_json::json!({"sha256": format!("sha256:{hex}"), "code": e.code}),
                    );
                }
            }
        }
        Ok(())
    }
}
