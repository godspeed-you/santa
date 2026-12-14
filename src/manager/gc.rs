//! Garbage collection with explicit plan / revalidated apply (S-064).
//!
//! Live set: draft members, snapshot members (all snapshots; pinned snapshots
//! cannot be deleted), coordinate history, active and retained publications,
//! running operations. Collectable:
//!
//! * generation trees of superseded publications whose retention expired and
//!   that are not the current pointer target;
//! * artifacts never referenced by a draft, snapshot or coordinate history,
//!   older than the GC grace period;
//! * orphan objects (bytes without catalog record, e.g. from interrupted
//!   imports) older than the grace period;
//! * prepared export bundles older than the grace period.
//!
//! Nothing is deleted by age or file name alone; every item is re-checked
//! against the catalog under the writer lock before deletion, and a plan is
//! rejected if any reference-changing mutation happened since planning.

use std::fs;
use std::os::unix::fs::MetadataExt;

use rusqlite::{Connection, OptionalExtension, params};

use super::publish::{current_pointer, generation_dir};
use super::repos::load_repo;
use super::{Actor, Manager};
use crate::config::Scope;
use crate::error::{Error, Result};
use crate::fsutil;
use crate::util::{Sha256Digest, now_unix};

fn dir_bytes(p: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for e in rd.flatten() {
                if let Ok(m) = e.metadata() {
                    if m.is_dir() {
                        stack.push(e.path());
                    } else if m.nlink() <= 1 {
                        // Hard-linked files are shared with newer generations.
                        total += m.len();
                    }
                }
            }
        }
    }
    total
}

impl Manager {
    fn gc_candidates(&self, db: &Connection) -> Result<Vec<serde_json::Value>> {
        let now = now_unix();
        let grace = i64::from(self.cfg.retention.gc_grace_hours) * 3600;
        let mut items = Vec::new();
        // Expired generations.
        let mut st = db.prepare(
            "SELECT p.id, r.name, c.name, p.generation FROM publications p JOIN repositories r ON r.id=p.repo_id JOIN channels c ON c.id=p.channel_id \
             WHERE p.state='superseded' AND p.retain_until IS NOT NULL AND p.retain_until < ?1 ORDER BY p.id",
        )?;
        let rows: Vec<(String, String, String, String)> = st
            .query_map(params![now], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<std::result::Result<_, _>>()?;
        for (id, repo, channel, gname) in rows {
            let r = load_repo(db, &repo)?;
            if current_pointer(self.published_root(), &r, &channel).as_deref()
                == Some(gname.as_str())
            {
                continue;
            }
            let d = generation_dir(self.published_root(), &r, &channel, &gname);
            items.push(serde_json::json!({"kind": "generation", "publication": id, "repository": repo, "channel": channel, "generation": gname, "bytes": dir_bytes(&d)}));
        }
        // Unreferenced artifacts.
        let mut st = db.prepare(
            "SELECT sha256, size FROM artifacts a WHERE imported_at < ?1 \
             AND NOT EXISTS (SELECT 1 FROM draft_members d WHERE d.sha256=a.sha256) \
             AND NOT EXISTS (SELECT 1 FROM snapshot_members s WHERE s.sha256=a.sha256) \
             AND NOT EXISTS (SELECT 1 FROM coordinates c WHERE c.sha256=a.sha256) ORDER BY sha256",
        )?;
        let rows: Vec<(String, i64)> = st
            .query_map(params![now - grace], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        for (h, size) in rows {
            items.push(serde_json::json!({"kind": "artifact", "sha256": format!("sha256:{h}"), "bytes": size}));
        }
        // Orphan objects.
        let base = self.private_root().join("objects/sha256");
        if let Ok(rd) = fs::read_dir(&base) {
            for sub in rd.flatten() {
                let Ok(rd2) = fs::read_dir(sub.path()) else {
                    continue;
                };
                for e in rd2.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    let Ok(d) = Sha256Digest::parse(&name) else {
                        continue;
                    };
                    let known: bool = db
                        .query_row(
                            "SELECT 1 FROM artifacts WHERE sha256=?1",
                            params![d.hex()],
                            |_| Ok(()),
                        )
                        .optional()?
                        .is_some();
                    let m = e.metadata().map_err(|e| Error::io("stat object", e))?;
                    if !known && m.mtime() < now - grace {
                        items.push(serde_json::json!({"kind": "orphan_object", "sha256": d.prefixed(), "bytes": m.len()}));
                    }
                }
            }
        }
        // Old prepared exports.
        if let Ok(rd) = fs::read_dir(self.private_root().join("exports")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(id) = name.strip_suffix(".tar") {
                    let m = e.metadata().map_err(|e| Error::io("stat export", e))?;
                    if m.mtime() < now - grace {
                        items.push(serde_json::json!({"kind": "export", "publication": id, "bytes": m.len()}));
                    }
                }
            }
        }
        Ok(items)
    }

    pub fn gc_plan(&self, actor: &Actor) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        let _w = self.writer();
        let db = self.db();
        let items = self.gc_candidates(&db)?;
        let epoch = crate::catalog::epoch(&db)?;
        let id = crate::util::new_id("gc");
        let bytes: u64 = items.iter().filter_map(|i| i["bytes"].as_u64()).sum();
        let plan = serde_json::json!({"id": id, "epoch": epoch, "created_at": crate::util::rfc3339(now_unix()), "items": items, "reclaimable_bytes": bytes});
        db.execute(
            "INSERT INTO gc_plans(id, created_at, epoch, plan) VALUES (?1,?2,?3,?4)",
            params![id, now_unix(), epoch, plan.to_string()],
        )?;
        self.audit(&db, actor, "gc.plan", &id, "success", serde_json::json!({"items": plan["items"].as_array().map(|a| a.len()), "reclaimable_bytes": bytes}))?;
        Ok(plan)
    }

    pub fn gc_apply(
        &self,
        actor: &Actor,
        plan_id: &str,
        confirm: bool,
    ) -> Result<serde_json::Value> {
        actor.require(Scope::Administrator)?;
        if !confirm {
            return Err(Error::invalid(
                "confirmation_required",
                "gc apply requires explicit confirmation",
            ));
        }
        let _w = self.writer();
        let db = self.db();
        let (epoch, plan, applied): (i64, String, Option<i64>) = db
            .query_row(
                "SELECT epoch, plan, applied_at FROM gc_plans WHERE id=?1",
                params![plan_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| Error::not_found("gc_plan_not_found", "gc plan not found"))?;
        if applied.is_some() {
            return Err(Error::conflict(
                "gc_plan_applied",
                "gc plan was already applied",
            ));
        }
        if crate::catalog::epoch(&db)? != epoch {
            return Err(Error::conflict(
                "gc_plan_stale",
                "references changed since the plan was created; create a new plan",
            ));
        }
        let plan: serde_json::Value =
            serde_json::from_str(&plan).map_err(|_| Error::internal("corrupt gc plan"))?;
        // Revalidate: every planned item must still be a candidate now.
        let current = self.gc_candidates(&db)?;
        let key =
            |v: &serde_json::Value| format!("{}|{}|{}", v["kind"], v["sha256"], v["publication"]);
        let still: std::collections::BTreeSet<String> = current.iter().map(key).collect();
        let mut reclaimed = 0u64;
        let mut deleted = Vec::new();
        let mut skipped = 0usize;
        for item in plan["items"].as_array().cloned().unwrap_or_default() {
            if !still.contains(&key(&item)) {
                skipped += 1;
                continue;
            }
            let bytes = item["bytes"].as_u64().unwrap_or(0);
            match item["kind"].as_str() {
                Some("generation") => {
                    let r = load_repo(&db, item["repository"].as_str().unwrap_or_default())?;
                    let d = generation_dir(
                        self.published_root(),
                        &r,
                        item["channel"].as_str().unwrap_or_default(),
                        item["generation"].as_str().unwrap_or_default(),
                    );
                    fsutil::remove_tree(&d)?;
                    db.execute("UPDATE publications SET state='removed' WHERE id=?1 AND state='superseded'", params![item["publication"].as_str()])?;
                }
                Some("artifact") => {
                    let d = Sha256Digest::parse(item["sha256"].as_str().unwrap_or_default())?;
                    let tx = db.unchecked_transaction()?;
                    tx.execute("DELETE FROM artifacts WHERE sha256=?1", params![d.hex()])?;
                    tx.commit()?;
                    let _ = fs::remove_file(self.object_path(&d));
                }
                Some("orphan_object") => {
                    let d = Sha256Digest::parse(item["sha256"].as_str().unwrap_or_default())?;
                    let _ = fs::remove_file(self.object_path(&d));
                }
                Some("export") => {
                    let id = item["publication"].as_str().unwrap_or_default();
                    if id.starts_with("pub-") && id[4..].bytes().all(|c| c.is_ascii_hexdigit()) {
                        let _ = fs::remove_file(
                            self.private_root()
                                .join("exports")
                                .join(format!("{id}.tar")),
                        );
                        let _ = fs::remove_file(
                            self.private_root()
                                .join("exports")
                                .join(format!("{id}.json")),
                        );
                    }
                }
                _ => continue,
            }
            reclaimed += bytes;
            deleted.push(item);
        }
        crate::catalog::bump_epoch(&db)?;
        db.execute(
            "UPDATE gc_plans SET applied_at=?2 WHERE id=?1",
            params![plan_id, now_unix()],
        )?;
        let result = serde_json::json!({"plan": plan_id, "deleted": deleted.len(), "skipped_revalidation": skipped, "reclaimed_bytes": reclaimed, "items": deleted});
        self.audit(&db, actor, "gc.apply", plan_id, "success", serde_json::json!({"deleted": deleted.len(), "skipped": skipped, "reclaimed_bytes": reclaimed}))?;
        Ok(result)
    }
}
