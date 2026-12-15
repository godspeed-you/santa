//! Embedded SQLite catalog: schema, migrations and integrity checks (S-020, S-023, S-110).
//!
//! Policy: the catalog records its schema version in `meta`. A newer schema
//! than this binary supports is refused (no downgrade). An older schema is
//! migrated forward only after a consistent SQLite backup (online backup API)
//! has been written next to the catalog; a failed migration rolls back its
//! transaction and leaves the backup for recovery.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::error::{Error, Result};

pub const SCHEMA_VERSION: i64 = 2;

const SCHEMA_V1: &str = r#"
CREATE TABLE meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;

CREATE TABLE artifacts (
  sha256 TEXT PRIMARY KEY CHECK (length(sha256) = 64),
  size INTEGER NOT NULL CHECK (size >= 0),
  format TEXT NOT NULL CHECK (format IN ('deb','rpm','generic')),
  display_name TEXT NOT NULL,
  coordinate TEXT NOT NULL,
  metadata TEXT NOT NULL,
  verification TEXT NOT NULL,
  signer TEXT,
  imported_at INTEGER NOT NULL,
  imported_by TEXT NOT NULL
) STRICT;
CREATE INDEX artifacts_by_coordinate ON artifacts(coordinate);

CREATE TABLE repositories (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  format TEXT NOT NULL CHECK (format IN ('apt','rpm','generic')),
  settings TEXT NOT NULL,
  signing_key TEXT NOT NULL,
  trusted_keys TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE channels (
  id INTEGER PRIMARY KEY,
  repo_id INTEGER NOT NULL REFERENCES repositories(id),
  name TEXT NOT NULL,
  draft_revision INTEGER NOT NULL DEFAULT 0,
  publish_revision INTEGER NOT NULL DEFAULT 0,
  current_publication TEXT REFERENCES publications(id),
  created_at INTEGER NOT NULL,
  UNIQUE (repo_id, name)
) STRICT;

CREATE TABLE draft_members (
  channel_id INTEGER NOT NULL REFERENCES channels(id),
  sha256 TEXT NOT NULL REFERENCES artifacts(sha256),
  placement TEXT NOT NULL,
  PRIMARY KEY (channel_id, sha256, placement)
) STRICT;

CREATE TABLE coordinates (
  repo_id INTEGER NOT NULL REFERENCES repositories(id),
  coordinate TEXT NOT NULL,
  sha256 TEXT NOT NULL REFERENCES artifacts(sha256),
  first_seen INTEGER NOT NULL,
  PRIMARY KEY (repo_id, coordinate)
) STRICT;

CREATE TABLE snapshots (
  id TEXT PRIMARY KEY,
  repo_id INTEGER NOT NULL REFERENCES repositories(id),
  source_channel TEXT,
  settings TEXT NOT NULL,
  content_digest TEXT NOT NULL,
  member_count INTEGER NOT NULL,
  pinned INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  created_by TEXT NOT NULL
) STRICT;

CREATE TABLE snapshot_members (
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id),
  sha256 TEXT NOT NULL REFERENCES artifacts(sha256),
  placement TEXT NOT NULL,
  PRIMARY KEY (snapshot_id, sha256, placement)
) STRICT;

CREATE TABLE publications (
  id TEXT PRIMARY KEY,
  repo_id INTEGER NOT NULL REFERENCES repositories(id),
  channel_id INTEGER NOT NULL REFERENCES channels(id),
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id),
  revision INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('publish','refresh','rollback')),
  generation TEXT NOT NULL UNIQUE,
  state TEXT NOT NULL CHECK (state IN ('staging','committed','superseded','failed','removed')),
  signing_key TEXT NOT NULL,
  issued_at INTEGER NOT NULL,
  valid_until INTEGER,
  inventory_sha256 TEXT,
  entrypoints TEXT NOT NULL DEFAULT '{}',
  superseded_at INTEGER,
  retain_until INTEGER,
  operation_id TEXT NOT NULL
) STRICT;
-- Failed attempts do not consume a revision; committed history is unique.
CREATE UNIQUE INDEX publications_revision ON publications(channel_id, revision) WHERE state <> 'failed';

CREATE TABLE operations (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending','running','succeeded','failed','interrupted')),
  idempotency_key TEXT UNIQUE,
  target TEXT NOT NULL,
  request TEXT NOT NULL,
  result TEXT,
  error TEXT,
  actor TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE audit (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  actor TEXT NOT NULL,
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  request_id TEXT NOT NULL,
  result TEXT NOT NULL,
  details TEXT NOT NULL
) STRICT;

CREATE TABLE gc_plans (
  id TEXT PRIMARY KEY,
  created_at INTEGER NOT NULL,
  epoch INTEGER NOT NULL,
  plan TEXT NOT NULL,
  applied_at INTEGER
) STRICT;
"#;

/// v2 (rc.3, review N-01): verified revocation signatures of trusted
/// certificates that have been seen once. They are re-applied whenever the
/// trusted certificates are loaded, so an older copy of a certificate
/// cannot resurrect a revoked key. Rows are never deleted.
const SCHEMA_V2: &str = r#"
CREATE TABLE key_revocations (
  packet_sha256 TEXT PRIMARY KEY CHECK (length(packet_sha256) = 64),
  primary_fpr TEXT NOT NULL,
  key_fpr TEXT NOT NULL,
  packet BLOB NOT NULL,
  first_seen INTEGER NOT NULL
) STRICT;
"#;

/// Ordered forward migrations. Index `i` migrates from version `i` to `i+1`.
const MIGRATIONS: &[&str] = &[SCHEMA_V1, SCHEMA_V2];

pub fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; \
         PRAGMA trusted_schema=OFF; PRAGMA cell_size_check=ON;",
    )?;
    Ok(c)
}

/// Opens an existing catalog read-only (verification/backup tooling).
pub fn open_readonly(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(Duration::from_secs(5))?;
    Ok(c)
}

pub fn schema_version(c: &Connection) -> Result<i64> {
    let has_meta: bool = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)?;
    if !has_meta {
        let tables: i64 = c.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table'",
            [],
            |r| r.get(0),
        )?;
        if tables > 0 {
            return Err(Error::invalid(
                "catalog_unrecognized",
                "catalog database has unrecognized content",
            ));
        }
        return Ok(0);
    }
    let v: Option<String> = c
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    v.and_then(|v| v.parse().ok())
        .ok_or_else(|| Error::invalid("catalog_unrecognized", "catalog has no schema version"))
}

/// Brings the catalog to `SCHEMA_VERSION`, refusing newer schemas.
/// `backup_dir` receives a consistent copy before migrating an existing catalog.
pub fn migrate(c: &mut Connection, backup_dir: &Path) -> Result<()> {
    let v = schema_version(c)?;
    if v > SCHEMA_VERSION {
        return Err(Error::invalid(
            "catalog_too_new",
            format!(
                "catalog schema version {v} is newer than supported version {SCHEMA_VERSION}; downgrade is not supported"
            ),
        ));
    }
    if v == SCHEMA_VERSION {
        return Ok(());
    }
    if v > 0 {
        std::fs::create_dir_all(backup_dir).map_err(|e| Error::io("create backup directory", e))?;
        let dst = backup_dir.join(format!("catalog-v{v}-{}.sqlite3", crate::util::now_unix()));
        backup_to(c, &dst)?;
    }
    for (i, m) in MIGRATIONS
        .iter()
        .enumerate()
        .skip(usize::try_from(v).unwrap_or(0))
    {
        let tx = c.transaction()?;
        tx.execute_batch(m)?;
        let next = i as i64 + 1;
        if next == 1 {
            tx.execute(
                "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)",
                params![next.to_string()],
            )?;
            tx.execute(
                "INSERT INTO meta(key, value) VALUES ('created_at', ?1), ('mutation_epoch', '0')",
                params![crate::util::now_unix().to_string()],
            )?;
        } else {
            tx.execute(
                "UPDATE meta SET value=?1 WHERE key='schema_version'",
                params![next.to_string()],
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}

/// Consistent online backup using SQLite's backup API.
pub fn backup_to(c: &Connection, dst: &Path) -> Result<()> {
    if dst.exists() {
        return Err(Error::conflict(
            "backup_exists",
            "backup destination already exists",
        ));
    }
    let mut out = Connection::open(dst)?;
    {
        let b = rusqlite::backup::Backup::new(c, &mut out)?;
        b.run_to_completion(256, Duration::from_millis(5), None)?;
    }
    out.execute_batch("PRAGMA journal_mode=DELETE;")?;
    drop(out);
    let f = std::fs::File::open(dst).map_err(|e| Error::io("sync backup", e))?;
    f.sync_all().map_err(|e| Error::io("sync backup", e))?;
    Ok(())
}

/// `PRAGMA quick_check` plus foreign-key verification.
pub fn check_integrity(c: &Connection) -> Result<()> {
    let r: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if r != "ok" {
        return Err(Error::new(
            crate::error::Kind::Storage,
            "catalog_corrupt",
            "catalog integrity check failed",
        ));
    }
    let mut st = c.prepare("PRAGMA foreign_key_check")?;
    let bad = st.query([])?.next()?.is_some();
    if bad {
        return Err(Error::new(
            crate::error::Kind::Storage,
            "catalog_corrupt",
            "catalog foreign key check failed",
        ));
    }
    Ok(())
}

/// Increments the reference epoch; GC plans are invalidated by any change.
pub fn bump_epoch(c: &Connection) -> Result<()> {
    c.execute(
        "UPDATE meta SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT) WHERE key='mutation_epoch'",
        [],
    )?;
    Ok(())
}

pub fn epoch(c: &Connection) -> Result<i64> {
    let v: String = c.query_row(
        "SELECT value FROM meta WHERE key='mutation_epoch'",
        [],
        |r| r.get(0),
    )?;
    v.parse()
        .map_err(|_| Error::internal("invalid mutation epoch"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_v1_catalog_to_v2_with_backup() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.sqlite3");
        let mut c = open(&p).unwrap();
        {
            let tx = c.transaction().unwrap();
            tx.execute_batch(SCHEMA_V1).unwrap();
            tx.execute_batch(
                "INSERT INTO meta(key, value) VALUES ('schema_version','1'),('created_at','0'),('mutation_epoch','0');",
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let bdir = d.path().join("backups");
        migrate(&mut c, &bdir).unwrap();
        assert_eq!(schema_version(&c).unwrap(), 2);
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name='key_revocations'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        // A consistent v1 copy was kept before migrating.
        let kept: Vec<_> = std::fs::read_dir(&bdir).unwrap().collect();
        assert_eq!(kept.len(), 1);
        check_integrity(&c).unwrap();
    }

    #[test]
    fn create_migrate_and_refuse_newer() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.sqlite3");
        let mut c = open(&p).unwrap();
        migrate(&mut c, d.path()).unwrap();
        assert_eq!(schema_version(&c).unwrap(), SCHEMA_VERSION);
        check_integrity(&c).unwrap();
        migrate(&mut c, d.path()).unwrap();
        bump_epoch(&c).unwrap();
        assert_eq!(epoch(&c).unwrap(), 1);
        c.execute("UPDATE meta SET value='99' WHERE key='schema_version'", [])
            .unwrap();
        let e = migrate(&mut c, d.path()).unwrap_err();
        assert_eq!(e.code, "catalog_too_new");
        // Backup produces an independent consistent copy.
        let b = d.path().join("b.sqlite3");
        backup_to(&c, &b).unwrap();
        let bc = open_readonly(&b).unwrap();
        assert_eq!(schema_version(&bc).unwrap(), 99);
    }

    #[test]
    fn foreign_keys_enforced() {
        let d = tempfile::tempdir().unwrap();
        let mut c = open(&d.path().join("c.sqlite3")).unwrap();
        migrate(&mut c, d.path()).unwrap();
        let r = c.execute(
            "INSERT INTO channels(repo_id, name, created_at) VALUES (42, 'x', 0)",
            [],
        );
        assert!(r.is_err());
    }

    #[test]
    fn unrecognized_database_refused() {
        let d = tempfile::tempdir().unwrap();
        let mut c = open(&d.path().join("c.sqlite3")).unwrap();
        c.execute_batch("CREATE TABLE other(x)").unwrap();
        assert_eq!(
            migrate(&mut c, d.path()).unwrap_err().code,
            "catalog_unrecognized"
        );
    }
}
