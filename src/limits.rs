//! Resource bounds for every attacker-influenced dimension (S-102).
//!
//! Defaults follow the suggested initial limits of the specification and can
//! be adjusted by explicit operator configuration (`[limits]` in the
//! management configuration).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Maximum artifact size in bytes (default 2 GiB).
    pub max_artifact_bytes: u64,
    /// Maximum decoded metadata per package: DEB control archive, RPM headers (default 32 MiB).
    pub max_metadata_bytes: u64,
    /// Maximum entries in a DEB control archive (default 1024).
    pub max_archive_entries: u32,
    /// Maximum length of a single control field / XML text value (default 1 MiB).
    pub max_field_bytes: usize,
    /// Maximum number of files listed by one RPM package (default 1,000,000).
    pub max_rpm_files: u32,
    /// Maximum page size for list endpoints (default 1000).
    pub max_page_size: u32,
    /// Maximum concurrent imports (default 4).
    pub max_concurrent_imports: u32,
    /// Maximum total bytes in import staging (default 8 GiB).
    pub max_staging_bytes: u64,
    /// Free space that must remain on the storage filesystems (default 1 GiB).
    pub disk_reserve_bytes: u64,
    /// Maximum JSON request body for management API (default 4 MiB).
    pub max_json_body_bytes: u64,
    /// Maximum generic manifest size (default 64 MiB).
    pub max_manifest_bytes: u64,
    /// Maximum members in one draft/snapshot (default 100,000).
    pub max_members: u32,
    /// Maximum HTTP request header bytes (default 16 KiB).
    pub max_header_bytes: usize,
    /// Maximum concurrent connections per listener (default 128).
    pub max_connections: u32,
    /// Request header read timeout in seconds (default 10).
    pub header_timeout_secs: u64,
    /// No-progress deadline in seconds (default 30): a connection whose
    /// pending response write, or whose request body, makes no progress for
    /// this long is closed. Idle keep-alive connections are closed after
    /// `header_timeout_secs` while waiting for the next request.
    pub idle_timeout_secs: u64,
    /// Management only: upper bound for one connection in seconds
    /// (default 3600). The public server does not cut progressing
    /// transfers by total duration.
    pub request_timeout_secs: u64,
    /// Maximum concurrent connections from one peer address (default 32;
    /// 0 = unlimited). Keep it generous for clients behind NAT or proxies.
    pub max_connections_per_ip: u32,
    /// Under pressure (all slots taken), a connection without any progress
    /// for at least this many seconds is reclaimed for a new one (default 5).
    pub evict_idle_secs: u64,
    /// Deadline for receiving a complete JSON request body (default 30).
    pub body_timeout_secs: u64,
    /// Connections that may wait for a slot when all `max_connections` are
    /// busy (default 64; 0 = refuse immediately). Waiting connections count
    /// against `max_connections_per_ip`.
    pub max_pending_connections: u32,
    /// How long one waiting connection waits for a slot before it is
    /// refused with 503 (default 10 s). Waiting is per connection and never
    /// delays the acceptance of other connections.
    pub admission_wait_secs: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_artifact_bytes: 2 * 1024 * 1024 * 1024,
            max_metadata_bytes: 32 * 1024 * 1024,
            max_archive_entries: 1024,
            max_field_bytes: 1024 * 1024,
            max_rpm_files: 1_000_000,
            max_page_size: 1000,
            max_concurrent_imports: 4,
            max_staging_bytes: 8 * 1024 * 1024 * 1024,
            disk_reserve_bytes: 1024 * 1024 * 1024,
            max_json_body_bytes: 4 * 1024 * 1024,
            max_manifest_bytes: 64 * 1024 * 1024,
            max_members: 100_000,
            max_header_bytes: 16 * 1024,
            max_connections: 128,
            header_timeout_secs: 10,
            idle_timeout_secs: 30,
            request_timeout_secs: 3600,
            max_connections_per_ip: 32,
            evict_idle_secs: 5,
            body_timeout_secs: 30,
            max_pending_connections: 64,
            admission_wait_secs: 10,
        }
    }
}

impl Limits {
    /// Rejects nonsensical operator-configured values.
    pub fn validate(&self) -> crate::error::Result<()> {
        use crate::error::Error;
        let bad = |m: &str| Err(Error::invalid("invalid_config", format!("limits: {m}")));
        if self.max_artifact_bytes == 0 || self.max_metadata_bytes == 0 {
            return bad("size limits must be positive");
        }
        if self.max_page_size == 0 || self.max_page_size > 100_000 {
            return bad("max_page_size must be within 1..=100000");
        }
        if self.max_concurrent_imports == 0 || self.max_connections == 0 {
            return bad("concurrency limits must be positive");
        }
        if self.max_header_bytes < 1024 || self.max_header_bytes > 1024 * 1024 {
            return bad("max_header_bytes must be within 1 KiB..1 MiB");
        }
        if self.header_timeout_secs == 0
            || self.idle_timeout_secs == 0
            || self.request_timeout_secs == 0
            || self.evict_idle_secs == 0
            || self.body_timeout_secs == 0
            || self.admission_wait_secs == 0
        {
            return bad("timeouts must be positive");
        }
        Ok(())
    }
}
