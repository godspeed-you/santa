//! Versioned, strictly validated TOML configuration (S-013).
//!
//! Unknown keys are rejected. All roots must be clean absolute paths. Secrets
//! are referenced by file path only; they are never accepted on the command
//! line.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::fsutil::is_clean_absolute;
use crate::limits::Limits;

pub const CONFIG_VERSION: u32 = 1;

fn bad(m: impl Into<String>) -> Error {
    Error::invalid("invalid_config", m)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ManagePaths {
    /// Management-only state: catalog, objects, staging, exports.
    pub private_root: PathBuf,
    /// Published tree, readable by the serving role.
    pub published_root: PathBuf,
    /// Repository signing keys (`*.key`, armored secret keys, mode 0600).
    pub keys_dir: PathBuf,
    /// Trusted RPM package-signing certificates (`*.asc`).
    pub trusted_keys_dir: PathBuf,
    /// Local management socket.
    pub socket: PathBuf,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Reader,
    Publisher,
    Administrator,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Reader => "reader",
            Scope::Publisher => "publisher",
            Scope::Administrator => "administrator",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SocketConfig {
    /// Socket file mode (octal string), default "0660".
    #[serde(default = "default_socket_mode")]
    pub mode: String,
    /// If non-empty, only these peer UIDs get `local_scope`; other peers get
    /// `other_scope`. If empty, every peer that can connect gets `local_scope`.
    #[serde(default)]
    pub admin_uids: Vec<u32>,
    #[serde(default = "default_local_scope")]
    pub local_scope: Scope,
    #[serde(default)]
    pub other_scope: Option<Scope>,
}

fn default_socket_mode() -> String {
    "0660".into()
}
fn default_local_scope() -> Scope {
    Scope::Administrator
}

impl Default for SocketConfig {
    fn default() -> Self {
        SocketConfig {
            mode: default_socket_mode(),
            admin_uids: Vec::new(),
            local_scope: Scope::Administrator,
            other_scope: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemoteClient {
    /// Human-readable identity used in audit records.
    pub name: String,
    /// `sha256:<hex>` of the client certificate (DER).
    pub fingerprint: String,
    pub scope: Scope,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemoteConfig {
    pub listen: String,
    pub cert: PathBuf,
    pub key: PathBuf,
    /// CA bundle that client certificates must chain to.
    pub client_ca: PathBuf,
    #[serde(default)]
    pub clients: Vec<RemoteClient>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
pub struct RetentionConfig {
    /// Minimum retention of superseded publications (days), default 14.
    pub min_days: u32,
    /// Client grace added to the superseded metadata validity (hours), default 24.
    pub client_grace_hours: u32,
    /// Grace before unreferenced objects/exports become collectable (hours), default 24.
    pub gc_grace_hours: u32,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        RetentionConfig {
            min_days: 14,
            client_grace_hours: 24,
            gc_grace_hours: 24,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ManageConfig {
    pub config_version: u32,
    pub paths: ManagePaths,
    #[serde(default)]
    pub socket: SocketConfig,
    #[serde(default)]
    pub remote: Option<RemoteConfig>,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub retention: RetentionConfig,
    /// Warn this many hours before metadata expiry (status), default 48.
    #[serde(default = "default_warn_hours")]
    pub expiry_warning_hours: u32,
}

fn default_warn_hours() -> u32 {
    48
}

fn check_path(p: &Path, what: &str) -> Result<()> {
    if !is_clean_absolute(p) {
        return Err(bad(format!("{what} must be a clean absolute path")));
    }
    Ok(())
}

fn inside(a: &Path, b: &Path) -> bool {
    a.starts_with(b)
}

impl ManageConfig {
    pub fn parse(text: &str) -> Result<Self> {
        let c: ManageConfig = toml::from_str(text).map_err(|e| bad(e.message().to_string()))?;
        c.validate()?;
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io("read config", e))?;
        Self::parse(&text)
    }

    pub fn validate(&self) -> Result<()> {
        if self.config_version != CONFIG_VERSION {
            return Err(bad(format!(
                "unsupported config_version (expected {CONFIG_VERSION})"
            )));
        }
        let p = &self.paths;
        check_path(&p.private_root, "paths.private_root")?;
        check_path(&p.published_root, "paths.published_root")?;
        check_path(&p.keys_dir, "paths.keys_dir")?;
        check_path(&p.trusted_keys_dir, "paths.trusted_keys_dir")?;
        check_path(&p.socket, "paths.socket")?;
        if inside(&p.private_root, &p.published_root) || inside(&p.published_root, &p.private_root)
        {
            return Err(bad(
                "private_root and published_root must not contain each other",
            ));
        }
        for (k, what) in [
            (&p.keys_dir, "keys_dir"),
            (&p.socket, "socket"),
            (&p.trusted_keys_dir, "trusted_keys_dir"),
        ] {
            if inside(k, &p.published_root) {
                return Err(bad(format!("{what} must not be under published_root")));
            }
        }
        let mode = u32::from_str_radix(&self.socket.mode, 8)
            .map_err(|_| bad("socket.mode must be octal"))?;
        if mode & 0o007 != 0 || mode & !0o770 != 0 {
            return Err(bad(
                "socket.mode must not grant access to others (e.g. 0600 or 0660)",
            ));
        }
        if let Some(r) = &self.remote {
            check_path(&r.cert, "remote.cert")?;
            check_path(&r.key, "remote.key")?;
            check_path(&r.client_ca, "remote.client_ca")?;
            if inside(&r.key, &p.published_root) || inside(&r.cert, &p.published_root) {
                return Err(bad(
                    "remote TLS credentials must not be under published_root",
                ));
            }
            r.listen
                .parse::<std::net::SocketAddr>()
                .map_err(|_| bad("remote.listen must be ip:port"))?;
            for c in &r.clients {
                crate::util::Sha256Digest::parse(&c.fingerprint)
                    .map_err(|_| bad("remote.clients.fingerprint must be sha256:<hex>"))?;
                if c.name.is_empty()
                    || c.name.len() > 64
                    || !c
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b))
                {
                    return Err(bad("remote.clients.name must be 1-64 of [A-Za-z0-9-_.@]"));
                }
            }
        }
        self.limits.validate()?;
        if self.retention.min_days == 0 {
            return Err(bad("retention.min_days must be at least 1"));
        }
        Ok(())
    }

    pub fn socket_mode(&self) -> u32 {
        u32::from_str_radix(&self.socket.mode, 8).unwrap_or(0o660)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServeTls {
    pub listen: String,
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServeConfig {
    pub config_version: u32,
    pub published_root: PathBuf,
    /// Plain HTTP listeners (ip:port). May be empty if only TLS is used.
    #[serde(default)]
    pub listen: Vec<String>,
    #[serde(default)]
    pub tls: Option<ServeTls>,
    #[serde(default)]
    pub limits: Limits,
    /// Minimal readiness endpoint path (default "/healthz"; empty disables).
    #[serde(default = "default_health")]
    pub health_path: String,
    /// Test/development only: allow a published root writable by the serving user.
    #[serde(default)]
    pub allow_writable_root: bool,
}

fn default_health() -> String {
    "/healthz".into()
}

impl ServeConfig {
    pub fn parse(text: &str) -> Result<Self> {
        let c: ServeConfig = toml::from_str(text).map_err(|e| bad(e.message().to_string()))?;
        c.validate()?;
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io("read config", e))?;
        Self::parse(&text)
    }

    pub fn validate(&self) -> Result<()> {
        if self.config_version != CONFIG_VERSION {
            return Err(bad(format!(
                "unsupported config_version (expected {CONFIG_VERSION})"
            )));
        }
        check_path(&self.published_root, "published_root")?;
        if self.listen.is_empty() && self.tls.is_none() {
            return Err(bad("at least one listener (listen or tls) is required"));
        }
        for l in &self.listen {
            l.parse::<std::net::SocketAddr>()
                .map_err(|_| bad("listen entries must be ip:port"))?;
        }
        if let Some(t) = &self.tls {
            t.listen
                .parse::<std::net::SocketAddr>()
                .map_err(|_| bad("tls.listen must be ip:port"))?;
            check_path(&t.cert, "tls.cert")?;
            check_path(&t.key, "tls.key")?;
            if t.key.starts_with(&self.published_root) {
                return Err(bad("tls.key must not be under published_root"));
            }
        }
        if !self.health_path.is_empty()
            && (!self.health_path.starts_with('/') || self.health_path.len() > 64)
        {
            return Err(bad("health_path must start with '/'"));
        }
        self.limits.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"
config_version = 1
[paths]
private_root = "/var/lib/santa/private"
published_root = "/var/lib/santa/published"
keys_dir = "/etc/santa/keys"
trusted_keys_dir = "/etc/santa/trusted"
socket = "/run/santa/manage.sock"
"#;

    #[test]
    fn parses_minimal() {
        let c = ManageConfig::parse(OK).unwrap();
        assert_eq!(c.limits, Limits::default());
        assert_eq!(c.socket_mode(), 0o660);
    }

    #[test]
    fn rejects_unknown_and_unsafe() {
        assert!(ManageConfig::parse(&format!("{OK}\nunknown = 1\n")).is_err());
        assert!(
            ManageConfig::parse(&OK.replace("/etc/santa/keys", "/var/lib/santa/published/keys"))
                .is_err()
        );
        assert!(
            ManageConfig::parse(&OK.replace("/var/lib/santa/private", "relative/private")).is_err()
        );
        assert!(
            ManageConfig::parse(
                &OK.replace("/var/lib/santa/private", "/var/lib/santa/published/x")
            )
            .is_err()
        );
        assert!(
            ManageConfig::parse(&OK.replace("/var/lib/santa/private", "/var/lib/../santa/private"))
                .is_err()
        );
        assert!(
            ManageConfig::parse(&OK.replace("config_version = 1", "config_version = 2")).is_err()
        );
        assert!(ManageConfig::parse(&format!("{OK}\n[socket]\nmode = \"0666\"\n")).is_err());
    }

    #[test]
    fn serve_config() {
        let s = ServeConfig::parse(
            "config_version = 1\npublished_root = \"/srv/p\"\nlisten = [\"127.0.0.1:8080\"]\n",
        )
        .unwrap();
        assert_eq!(s.health_path, "/healthz");
        assert!(ServeConfig::parse("config_version = 1\npublished_root = \"/srv/p\"\n").is_err());
    }
}
