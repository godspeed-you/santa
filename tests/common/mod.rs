//! Shared test harness: isolated management roots with ephemeral keys.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use santa::config::ManageConfig;
use santa::manager::artifacts::ImportRequest;
use santa::manager::{Actor, Manager};
use santa::openpgp::{KeyProfile, SigningKey};

pub fn fixture(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(p)
}

pub fn fixture_fpr(name: &str) -> String {
    let t = fs::read_to_string(fixture("keys/FINGERPRINTS")).unwrap();
    t.lines()
        .find(|l| l.starts_with(&format!("{name} ")))
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .to_string()
}

pub struct Env {
    pub dir: tempfile::TempDir,
    pub cfg: ManageConfig,
    pub key: String,
    pub key_public: String,
}

impl Env {
    pub fn root(&self) -> &Path {
        self.dir.path()
    }
    pub fn published(&self) -> PathBuf {
        self.cfg.paths.published_root.clone()
    }
    pub fn open(&self) -> Arc<Manager> {
        Manager::open(self.cfg.clone()).expect("open manager")
    }
}

pub fn config_text(root: &Path, extra: &str) -> String {
    format!(
        r#"config_version = 1
[paths]
private_root = "{r}/private"
published_root = "{r}/published"
keys_dir = "{r}/keys"
trusted_keys_dir = "{r}/trusted"
socket = "{r}/run/manage.sock"
{extra}
"#,
        r = root.display()
    )
}

/// Creates an isolated root: layout, an ephemeral Ed25519 repository key and
/// the fixture RPM trust anchors (trusted ones only).
pub fn env_with(extra: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(root.join("run")).unwrap();
    let cfg = ManageConfig::parse(&config_text(&root, extra)).unwrap();
    santa::manager::init_layout(&cfg).unwrap();
    let k = SigningKey::generate("Santa test repository key", KeyProfile::Ed25519).unwrap();
    let kp = cfg.paths.keys_dir.join(format!("{}.key", k.fingerprint()));
    fs::write(&kp, k.secret_armored().unwrap()).unwrap();
    fs::set_permissions(&kp, fs::Permissions::from_mode(0o600)).unwrap();
    for n in [
        "rpm-trusted-ed25519.asc",
        "rpm-trusted-rsa.asc",
        "rpm-trusted-rpm6.asc",
    ] {
        let dst = cfg.paths.trusted_keys_dir.join(n);
        fs::copy(fixture(&format!("keys/{n}")), &dst).unwrap();
        // Independent of the checkout umask (trusted_keys_dir is validated).
        fs::set_permissions(&dst, fs::Permissions::from_mode(0o644)).unwrap();
    }
    Env {
        dir,
        cfg,
        key: k.fingerprint().to_string(),
        key_public: k.public_armored().unwrap(),
    }
}

pub fn env() -> Env {
    env_with("")
}

pub fn admin() -> Actor {
    Actor {
        id: "test:admin".into(),
        scope: santa::config::Scope::Administrator,
        request_id: "req-test".into(),
    }
}

pub fn import_bytes(
    m: &Arc<Manager>,
    bytes: &[u8],
    req: ImportRequest,
) -> santa::error::Result<(santa::manager::artifacts::ArtifactView, bool)> {
    let a = admin();
    let mut st = m.staging_begin(&a, Some(bytes.len() as u64))?;
    for c in bytes.chunks(7000) {
        st.write(c)?;
    }
    m.import_commit(&a, st, &req)
}

pub fn import_fixture(m: &Arc<Manager>, path: &str) -> String {
    let b = fs::read(fixture(path)).unwrap();
    let format = if path.ends_with(".deb") { "deb" } else { "rpm" };
    let req = ImportRequest {
        format: format.into(),
        display_name: Some(path.rsplit('/').next().unwrap().into()),
        ..Default::default()
    };
    import_bytes(m, &b, req)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .0
        .sha256
}

pub fn generic_req(name: &str, version: &str, filename: &str) -> ImportRequest {
    ImportRequest {
        format: "generic".into(),
        generic: Some(santa::backend::generic::GenericInfo {
            name: name.into(),
            version: version.into(),
            variant: "linux-amd64".into(),
            filename: filename.into(),
        }),
        ..Default::default()
    }
}

pub fn apt_settings() -> serde_json::Value {
    serde_json::json!({"origin": "Santa Test", "label": "Santa Test", "suite": "stable", "codename": "stable", "components": ["main"], "architectures": ["amd64", "arm64"]})
}
