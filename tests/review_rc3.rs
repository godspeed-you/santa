//! Independent re-verification of v0.1.0-rc.3
//! (docs/INDEPENDENT-REVIEW-V010-RC3.md).
//!
//! Disaster-recovery behaviour of the package-signing trust lifecycle
//! (N-01): after a signing subkey revocation has been recorded, the catalog
//! is restored from a backup taken *before* the revocation was seen. Uses the
//! independent fixtures of tests/fixtures/review-rc2/ (GnuPG 2.4.4, rpmsign
//! 4.18.2; certify-only primary key, Ed25519 signing subkey, RPM header
//! signed by the subkey, certificate copy with the subkey revoked).

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use common::*;
use santa::manager::Manager;
use santa::manager::artifacts::ImportRequest;
use santa::manager::repos::{CreateRepository, MemberRef, PutDraft};

fn rc2(name: &str) -> std::path::PathBuf {
    fixture(&format!("review-rc2/{name}"))
}

fn primary_fpr() -> String {
    fs::read_to_string(rc2("primary.fpr"))
        .unwrap()
        .trim()
        .to_string()
}

fn install_cert(e: &Env, file: &str) {
    let dst = e.cfg.paths.trusted_keys_dir.join("review-subkey.asc");
    let _ = fs::remove_file(&dst);
    fs::copy(rc2(file), &dst).unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o644)).unwrap();
}

fn put(m: &Arc<Manager>, member: &str) -> santa::error::Result<()> {
    let rev = m.get_draft("el", "stable")?["revision"].as_i64().unwrap();
    m.put_draft(
        &admin(),
        "el",
        "stable",
        PutDraft {
            expected_revision: rev,
            members: vec![MemberRef {
                sha256: member.into(),
                placement: String::new(),
            }],
        },
    )
    .map(|_| ())
}

/// Builds the pre-revocation state, backs it up, then records the subkey
/// revocation. Returns (env, backup dir, artifact digest).
fn revoked_after_backup() -> (Env, tempfile::TempDir, String) {
    let e = env();
    install_cert(&e, "cert-before.asc");
    let m = e.open();
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "el".into(),
            format: "rpm".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"architectures": ["x86_64"]}),
            trusted_keys: vec![primary_fpr()],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "el", "stable").unwrap();
    let b = fs::read(rc2("subkey-signed.rpm")).unwrap();
    let d = import_bytes(
        &m,
        &b,
        ImportRequest {
            format: "rpm".into(),
            display_name: Some("santa-subkey-1.0-1.noarch.rpm".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .0
    .sha256;
    drop(m);
    // Backup taken before the revocation is known.
    let bk = tempfile::tempdir().unwrap();
    let dest = bk.path().join("b");
    santa::backup::backup(&e.cfg, &dest).unwrap();
    // The revocation arrives and is recorded.
    install_cert(&e, "cert-subkey-revoked.asc");
    let m = e.open();
    assert_eq!(
        put(&m, &d).unwrap_err().code,
        "untrusted_signer",
        "revocation enforced before recovery"
    );
    drop(m);
    (e, bk, d)
}

/// Replaces the private root by a restore of the old backup.
fn restore_old_backup(e: &Env, bk: &tempfile::TempDir) {
    fs::remove_dir_all(&e.cfg.paths.private_root).unwrap();
    santa::backup::restore(&e.cfg, &bk.path().join("b")).unwrap();
}

/// Recovery with *current* trust material (the certificate that carries the
/// revocation): the revoked subkey stays withdrawn although the restored
/// catalog predates the revocation record.
#[test]
fn restore_with_current_trust_material_keeps_subkey_revoked() {
    let (e, bk, d) = revoked_after_backup();
    restore_old_backup(&e, &bk);
    install_cert(&e, "cert-subkey-revoked.asc");
    let m = e.open();
    assert_eq!(put(&m, &d).unwrap_err().code, "untrusted_signer");
}

/// N3-01 (inherent limitation, documentation): if the catalog backup *and*
/// the trusted certificate predate the revocation, nothing on the host
/// knows about the revocation any more and the revoked subkey is authorized
/// again. Santa cannot recover information that is absent from the restored
/// material; the recovery procedure must require reconciling current
/// certificates and revocations before publication resumes. This test
/// documents the behaviour (it asserts the limitation) and is ignored so the
/// normal suite does not encode it as desired behaviour.
#[test]
#[ignore = "N3-01: demonstrates an inherent recovery limitation; run with --include-ignored"]
fn restore_with_stale_trust_material_reauthorizes_revoked_subkey() {
    let (e, bk, d) = revoked_after_backup();
    restore_old_backup(&e, &bk);
    install_cert(&e, "cert-before.asc");
    let m = e.open();
    assert!(
        put(&m, &d).is_ok(),
        "expected: stale backup + stale certificate re-authorize the revoked subkey (limitation)"
    );
}

/// Certificate merging (N-01): a stale copy and the revoking copy of the same
/// certificate side by side in `trusted_keys_dir`, in both load orders, on a
/// catalog that has never seen the revocation: the subkey must be treated
/// as revoked (merging must not drop the revocation).
#[test]
fn stale_and_revoking_copies_merge_in_both_orders() {
    for (first, second) in [
        ("cert-before.asc", "cert-subkey-revoked.asc"),
        ("cert-subkey-revoked.asc", "cert-before.asc"),
    ] {
        // Import with only the valid copy, on a fresh root.
        let e = env();
        install_cert(&e, "cert-before.asc");
        let m = e.open();
        m.create_repository(
            &admin(),
            CreateRepository {
                name: "el".into(),
                format: "rpm".into(),
                signing_key: e.key.clone(),
                settings: serde_json::json!({"architectures": ["x86_64"]}),
                trusted_keys: vec![primary_fpr()],
            },
        )
        .unwrap();
        m.create_channel(&admin(), "el", "stable").unwrap();
        let b = fs::read(rc2("subkey-signed.rpm")).unwrap();
        let d = import_bytes(
            &m,
            &b,
            ImportRequest {
                format: "rpm".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .0
        .sha256;
        drop(m);
        let dir = &e.cfg.paths.trusted_keys_dir;
        let _ = fs::remove_file(dir.join("review-subkey.asc"));
        for (name, src) in [("a-copy.asc", first), ("b-copy.asc", second)] {
            fs::copy(rc2(src), dir.join(name)).unwrap();
            fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        }
        let m = e.open();
        assert_eq!(
            put(&m, &d).unwrap_err().code,
            "untrusted_signer",
            "order {first} then {second}"
        );
    }
}
