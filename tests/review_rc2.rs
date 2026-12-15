//! Independent re-review of v0.1.0-rc.2 (docs/INDEPENDENT-REVIEW-V010-RC2.md).
//!
//! Adversarial tests written by the independent reviewer against the rc.2
//! source. Tests marked `#[ignore = "N-.."]` reproduce a new open finding and
//! FAIL on the reviewed commit; run them with
//! `cargo test --test review_rc2 -- --include-ignored`. Remove the `ignore`
//! once fixed. Fixtures in `tests/fixtures/review-rc2/` were produced
//! independently with GnuPG 2.4.4 and rpm/rpmsign 4.18.2: an Ed25519
//! certify-only primary key with an Ed25519 signing subkey; the RPM header is
//! signed by the subkey; `cert-subkey-revoked.asc` is the same certificate
//! after revoking only the signing subkey. Secret keys were discarded.

mod common;

use std::fs;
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
    use std::os::unix::fs::PermissionsExt;
    let dst = e.cfg.paths.trusted_keys_dir.join("review-subkey.asc");
    let _ = fs::remove_file(&dst);
    fs::copy(rc2(file), &dst).unwrap();
    // R-18: trust anchors must not be group/other writable.
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o644)).unwrap();
}

fn rpm_repo(m: &Arc<Manager>, e: &Env) {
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
}

fn import(m: &Arc<Manager>) -> santa::error::Result<String> {
    let b = fs::read(rc2("subkey-signed.rpm")).unwrap();
    import_bytes(
        m,
        &b,
        ImportRequest {
            format: "rpm".into(),
            display_name: Some("santa-subkey-1.0-1.noarch.rpm".into()),
            ..Default::default()
        },
    )
    .map(|(v, _)| v.sha256)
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

/// Control: a package signed by a signing subkey is accepted while the subkey
/// is valid, and refused at *import* once the subkey is revoked.
#[test]
fn subkey_signed_rpm_import_policy() {
    let e = env();
    install_cert(&e, "cert-before.asc");
    let m = e.open();
    rpm_repo(&m, &e);
    let d = import(&m).unwrap();
    put(&m, &d).unwrap();

    let e2 = env();
    install_cert(&e2, "cert-subkey-revoked.asc");
    let m2 = e2.open();
    assert_eq!(import(&m2).unwrap_err().code, "revoked_key");
}

/// N-01: revoking the compromised package-signing *subkey* (the usual
/// incident response; the primary key stays valid) does not withdraw
/// authorization for RPMs imported earlier. `TrustSet::check_current`
/// re-evaluates only the primary key, and the import record keeps only the
/// primary fingerprint, so drafts and publications still admit the package.
#[test]
#[ignore = "N-01: subkey revocation is not re-evaluated after import"]
fn revoked_signing_subkey_blocks_previously_imported_rpm() {
    let e = env();
    install_cert(&e, "cert-before.asc");
    let m = e.open();
    rpm_repo(&m, &e);
    let d = import(&m).unwrap();
    drop(m);
    // Incident response: the operator installs the certificate carrying the
    // subkey revocation and restarts the management service.
    install_cert(&e, "cert-subkey-revoked.asc");
    let m = e.open();
    let r = put(&m, &d);
    assert!(
        r.is_err(),
        "RPM signed by a revoked signing subkey was admitted to a draft"
    );
    let st = m.status().unwrap();
    assert!(st["package_trust_warnings"].as_array().is_some());
}
