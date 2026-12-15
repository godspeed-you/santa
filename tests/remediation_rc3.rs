//! Regression tests of the rc.3 remediation (docs/REMEDIATION-V010-RC3.md):
//! the complete package-signing key lifecycle (review N-01, N-05).
//!
//! Fixtures in tests/fixtures/rc3/ are produced independently of Santa with
//! GnuPG and rpmsign (`build-fixtures.sh`): certificate L is a certify-only
//! Ed25519 primary key with two signing subkeys SA and SB; certificate P is
//! an Ed25519 primary key that signs itself. Each RPM carries exactly one
//! header signature by one of these keys.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use common::*;
use santa::manager::Manager;
use santa::manager::publish::{PublishKind, PublishRequest};
use santa::manager::repos::{CreateRepository, MemberRef, PutDraft};
use santa::openpgp::TrustSet;

fn fpr(name: &str) -> String {
    let t = fs::read_to_string(fixture("rc3/FINGERPRINTS")).unwrap();
    t.lines()
        .find_map(|l| l.strip_prefix(&format!("{name}=")))
        .unwrap()
        .to_string()
}

/// Installs certificate copies into trusted_keys_dir as `<dst>` files.
fn install(e: &Env, files: &[(&str, &str)]) {
    for (src, dst) in files {
        let p = e.cfg.paths.trusted_keys_dir.join(dst);
        let _ = fs::remove_file(&p);
        fs::copy(fixture(&format!("rc3/{src}")), &p).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
    }
}

fn uninstall(e: &Env, dst: &str) {
    let _ = fs::remove_file(e.cfg.paths.trusted_keys_dir.join(dst));
}

fn repo(m: &Arc<Manager>, e: &Env) {
    let mut trusted = vec![fpr("L")];
    if e.cfg.paths.trusted_keys_dir.join("p.asc").exists() {
        trusted.push(fpr("P"));
    }
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "el".into(),
            format: "rpm".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"architectures": ["x86_64"]}),
            trusted_keys: trusted,
        },
    )
    .unwrap();
    m.create_channel(&admin(), "el", "stable").unwrap();
    m.create_channel(&admin(), "el", "testing").unwrap();
}

fn put(m: &Arc<Manager>, ch: &str, members: &[&str]) -> santa::error::Result<()> {
    let rev = m.get_draft("el", ch)?["revision"].as_i64().unwrap();
    m.put_draft(
        &admin(),
        "el",
        ch,
        PutDraft {
            expected_revision: rev,
            members: members
                .iter()
                .map(|s| MemberRef {
                    sha256: s.to_string(),
                    placement: String::new(),
                })
                .collect(),
        },
    )
    .map(|_| ())
}

fn snapshot(m: &Arc<Manager>, ch: &str) -> santa::error::Result<String> {
    m.create_snapshot(&admin(), "el", ch, None, false)
        .map(|v| v["id"].as_str().unwrap().to_string())
}

fn publish(
    m: &Arc<Manager>,
    kind: PublishKind,
    snap: Option<&str>,
) -> santa::error::Result<serde_json::Value> {
    let refresh = matches!(kind, PublishKind::Refresh);
    m.publish(
        &admin(),
        "el",
        "stable",
        kind,
        PublishRequest {
            snapshot: snap.map(str::to_string),
            refresh,
            ..Default::default()
        },
    )
}

fn signer_keys(m: &Arc<Manager>, d: &str) -> Vec<(String, String)> {
    let a = m.artifact(d).unwrap();
    a.metadata["signer_keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["primary"].as_str().unwrap().to_string(),
                i["key"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Tests 1, 2: valid RPMs signed by a trusted primary key and by trusted
/// signing subkeys are accepted, and the record names the exact key.
#[test]
fn signer_identity_names_the_actual_signing_key() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc"), ("p-base.asc", "p.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    let sb = import_fixture(&m, "rc3/l-sb-common-2.0.rpm");
    let pp = import_fixture(&m, "rc3/p-epoch-2.0.rpm");
    assert_eq!(signer_keys(&m, &sa), vec![(fpr("L"), fpr("SA"))]);
    assert_eq!(signer_keys(&m, &sb), vec![(fpr("L"), fpr("SB"))]);
    assert_eq!(signer_keys(&m, &pp), vec![(fpr("P"), fpr("P"))]);
    put(&m, "stable", &[&sa, &sb, &pp]).unwrap();
    let s = snapshot(&m, "stable").unwrap();
    publish(&m, PublishKind::Publish, Some(&s)).unwrap();
    let v = m.artifact_with_trust(&sa).unwrap();
    assert_eq!(v["current_trust"]["signer_evidence"], "complete");
    assert_eq!(
        v["current_trust"]["signer_keys"][0]["currently_usable"],
        true
    );
}

/// Tests 3, 5, 6, 7: revoking signing subkey SA after import withdraws
/// authorization of every RPM signed by SA at every lifecycle boundary,
/// for existing drafts and snapshots too, while RPMs signed by the sibling
/// subkey SB stay usable. History is not rewritten.
#[test]
fn subkey_revocation_after_import_is_enforced_at_every_boundary() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    let sa2 = import_fixture(&m, "rc3/l-sa-epoch-0.9.rpm");
    let sb = import_fixture(&m, "rc3/l-sb-common-2.0.rpm");
    let verification_before = m.artifact(&sa).unwrap().verification.clone();
    put(&m, "stable", &[&sa, &sb]).unwrap();
    let s1 = snapshot(&m, "stable").unwrap();
    let p1 = publish(&m, PublishKind::Publish, Some(&s1)).unwrap();
    put(&m, "stable", &[&sa, &sa2, &sb]).unwrap(); // existing draft referencing SA
    drop(m);

    // Incident response: the certificate update carrying the SA revocation.
    install(&e, &[("l-sa-revoked.asc", "l.asc")]);
    let m = e.open();
    // Draft modification (new and existing members).
    let err = put(&m, "testing", &[&sa]).unwrap_err();
    assert_eq!(err.code, "untrusted_signer");
    assert!(err.message.contains("revoked_key"), "{}", err.message);
    assert!(err.message.contains(&fpr("SA")), "{}", err.message);
    // Sibling subkey SB is unaffected (test 7).
    put(&m, "testing", &[&sb]).unwrap();
    // Snapshot of the existing draft that still references SA.
    assert_eq!(snapshot(&m, "stable").unwrap_err().code, "untrusted_signer");
    // Promotion of an existing snapshot containing SA.
    let rev = m.get_draft("el", "testing").unwrap()["revision"]
        .as_i64()
        .unwrap();
    assert_eq!(
        m.promote(&admin(), "el", "testing", &s1, rev)
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    // Publication, refresh, rollback, export.
    assert_eq!(
        publish(&m, PublishKind::Publish, Some(&s1))
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    assert_eq!(
        publish(&m, PublishKind::Refresh, None).unwrap_err().code,
        "untrusted_signer"
    );
    assert_eq!(
        publish(&m, PublishKind::Rollback, Some(&s1))
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    assert_eq!(
        m.export_prepare(&admin(), p1["publication"]["id"].as_str().unwrap())
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    // Status reports the published-but-withdrawn package.
    let st = m.status().unwrap();
    assert_eq!(st["status"], "degraded");
    assert!(
        st["package_trust_warnings"][0]["untrusted_artifacts"]
            .to_string()
            .contains(&sa[7..])
    );
    // Per-key view: SA unusable (revoked), SB usable.
    let va = m.artifact_with_trust(&sa).unwrap();
    assert_eq!(
        va["current_trust"]["signer_keys"][0]["currently_usable"],
        false
    );
    assert_eq!(
        va["current_trust"]["signer_keys"][0]["reason"],
        "revoked_key"
    );
    assert_eq!(
        va["current_trust"]["currently_trusted_signers"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let vb = m.artifact_with_trust(&sb).unwrap();
    assert_eq!(
        vb["current_trust"]["signer_keys"][0]["currently_usable"],
        true
    );
    // History and identity unchanged.
    assert_eq!(m.artifact(&sa).unwrap().verification, verification_before);
    // Recovery: publish without the affected packages.
    put(&m, "stable", &[&sb]).unwrap();
    let s2 = snapshot(&m, "stable").unwrap();
    publish(&m, PublishKind::Publish, Some(&s2)).unwrap();
    assert!(
        m.status().unwrap()["package_trust_warnings"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// Test 4: revoking the primary key withdraws every subkey's signatures.
#[test]
fn primary_revocation_after_import_withdraws_all_its_keys() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc"), ("p-base.asc", "p.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sb = import_fixture(&m, "rc3/l-sb-common-2.0.rpm");
    let pp = import_fixture(&m, "rc3/p-epoch-2.0.rpm");
    put(&m, "stable", &[&sb, &pp]).unwrap();
    let s1 = snapshot(&m, "stable").unwrap();
    drop(m);
    install(
        &e,
        &[
            ("l-primary-revoked.asc", "l.asc"),
            ("p-revoked.asc", "p.asc"),
        ],
    );
    let m = e.open();
    for d in [&sb, &pp] {
        let err = put(&m, "testing", &[d]).unwrap_err();
        assert_eq!(err.code, "untrusted_signer");
        assert!(err.message.contains("revoked_key"), "{}", err.message);
    }
    assert_eq!(
        publish(&m, PublishKind::Publish, Some(&s1))
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    // New imports are refused as well.
    let b = fs::read(fixture("rc3/l-sa-epoch-0.9.rpm")).unwrap();
    let r = import_bytes(
        &m,
        &b,
        santa::manager::artifacts::ImportRequest {
            format: "rpm".into(),
            ..Default::default()
        },
    );
    assert_eq!(r.unwrap_err().code, "revoked_key");
}

/// Test 8: once a revocation is known, loading an older copy of the
/// certificate (replacement, restore from an old backup, or an old copy
/// next to the new one in either load order) cannot resurrect the key.
#[test]
fn stale_certificate_material_cannot_resurrect_a_revoked_key() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    let sb = import_fixture(&m, "rc3/l-sb-common-2.0.rpm");
    drop(m);
    install(&e, &[("l-sa-revoked.asc", "l.asc")]);
    let m = e.open(); // revocation becomes known and is recorded
    assert!(put(&m, "stable", &[&sa]).is_err());
    drop(m);
    // Replacement by the stale copy.
    install(&e, &[("l-base.asc", "l.asc")]);
    let m = e.open();
    let err = put(&m, "stable", &[&sa]).unwrap_err();
    assert!(err.message.contains("revoked_key"), "{}", err.message);
    put(&m, "stable", &[&sb]).unwrap();
    let audit = m.audit_page(1000, None).unwrap().items;
    assert!(
        audit
            .iter()
            .any(|a| a["action"] == "trust.revocation_recorded")
    );
    assert!(
        audit
            .iter()
            .any(|a| a["action"] == "trust.revocation_reapplied")
    );
    drop(m);
    // Both copies present, in both load orders (files are loaded sorted).
    for (first, second) in [
        ("l-base.asc", "l-sa-revoked.asc"),
        ("l-sa-revoked.asc", "l-base.asc"),
    ] {
        install(&e, &[(first, "a.asc"), (second, "b.asc")]);
        uninstall(&e, "l.asc");
        let m = e.open();
        assert!(put(&m, "testing", &[&sa]).is_err(), "{first} then {second}");
        put(&m, "testing", &[&sb]).unwrap();
        drop(m);
    }
}

/// Certificate merging without a catalog (pure trust-set level): the
/// union of both copies is evaluated, independent of order.
#[test]
fn certificate_copies_are_merged_not_replaced() {
    use santa::openpgp::SignerIdentity;
    let id = SignerIdentity {
        primary: fpr("L"),
        key: fpr("SA"),
        signature_created: None,
    };
    let sb = SignerIdentity {
        primary: fpr("L"),
        key: fpr("SB"),
        signature_created: None,
    };
    let now = santa::util::now_unix();
    for order in [
        ["l-base.asc", "l-sa-revoked.asc"],
        ["l-sa-revoked.asc", "l-base.asc"],
    ] {
        let mut t = TrustSet::new();
        for f in order {
            t.add_certs(&fs::read(fixture(&format!("rc3/{f}"))).unwrap())
                .unwrap();
        }
        assert_eq!(t.fingerprints(), vec![fpr("L")]);
        assert_eq!(
            t.check_current_key(&id, now).unwrap_err().code,
            "revoked_key"
        );
        t.check_current_key(&sb, now).unwrap();
        // The primary key itself is still usable.
        t.check_current(&fpr("L"), now).unwrap();
    }
    // A key that is not part of the certificate is never authorized.
    let mut t = TrustSet::new();
    t.add_certs(&fs::read(fixture("rc3/l-base.asc")).unwrap())
        .unwrap();
    let bogus = SignerIdentity {
        primary: fpr("L"),
        key: fpr("P"),
        signature_created: None,
    };
    assert_eq!(
        t.check_current_key(&bogus, now).unwrap_err().code,
        "untrusted_signer"
    );
    // A certify-only primary key is not a valid signer.
    let primary_only = SignerIdentity {
        primary: fpr("L"),
        key: fpr("L"),
        signature_created: None,
    };
    assert!(t.check_current_key(&primary_only, now).is_err());
}

/// Test 9: records without per-key signer evidence (written before rc.3)
/// are re-verified from the stored bytes at startup; if that is not
/// possible they are refused, never inferred.
#[test]
fn incomplete_signer_evidence_is_reverified_or_refused() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    let sb = import_fixture(&m, "rc3/l-sb-common-2.0.rpm");
    drop(m);
    let strip = |e: &Env| {
        let db =
            rusqlite::Connection::open(e.cfg.paths.private_root.join("catalog.sqlite3")).unwrap();
        for d in [&sa, &sb] {
            let meta: String = db
                .query_row(
                    "SELECT metadata FROM artifacts WHERE sha256=?1",
                    [&d[7..]],
                    |r| r.get(0),
                )
                .unwrap();
            let mut v: serde_json::Value = serde_json::from_str(&meta).unwrap();
            v.as_object_mut().unwrap().remove("signer_keys");
            v.as_object_mut().unwrap().remove("signer_keys_source");
            db.execute(
                "UPDATE artifacts SET metadata=?1 WHERE sha256=?2",
                rusqlite::params![v.to_string(), &d[7..]],
            )
            .unwrap();
        }
    };
    // (a) Legacy record, certificate available: re-verified at startup.
    strip(&e);
    let m = e.open();
    assert_eq!(signer_keys(&m, &sa), vec![(fpr("L"), fpr("SA"))]);
    assert!(m.artifact(&sa).unwrap().metadata["signer_keys_source"]["reverified_at"].is_string());
    put(&m, "stable", &[&sa]).unwrap();
    drop(m);
    // (b) Legacy record, certificate absent: no evidence, refused.
    strip(&e);
    uninstall(&e, "l.asc");
    let m = e.open();
    assert!(
        m.artifact(&sa)
            .unwrap()
            .metadata
            .get("signer_keys")
            .is_none()
    );
    let err = put(&m, "testing", &[&sa]).unwrap_err();
    assert!(
        err.message.contains("signer_evidence_incomplete"),
        "{}",
        err.message
    );
    assert_eq!(
        m.artifact_with_trust(&sa).unwrap()["current_trust"]["signer_evidence"],
        "incomplete"
    );
    drop(m);
    // (c) Legacy record, signing subkey revoked: re-verification fails,
    // the record stays incomplete and is refused; SB is re-verified.
    install(&e, &[("l-sa-revoked.asc", "l.asc")]);
    let m = e.open();
    assert!(
        m.artifact(&sa)
            .unwrap()
            .metadata
            .get("signer_keys")
            .is_none()
    );
    assert!(put(&m, "testing", &[&sa]).is_err());
    assert_eq!(signer_keys(&m, &sb), vec![(fpr("L"), fpr("SB"))]);
    put(&m, "testing", &[&sb]).unwrap();
}

/// N-05: re-importing identical bytes re-verifies them and only ever adds
/// signer identities to the record.
#[test]
fn reimport_extends_signer_evidence() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    drop(m);
    // Simulate a record that lacks the identity (e.g. made by a key that
    // was not loaded at the time) and a certificate that is now loaded.
    let db = rusqlite::Connection::open(e.cfg.paths.private_root.join("catalog.sqlite3")).unwrap();
    let meta: String = db
        .query_row(
            "SELECT metadata FROM artifacts WHERE sha256=?1",
            [&sa[7..]],
            |r| r.get(0),
        )
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&meta).unwrap();
    v["signer_keys"] = serde_json::json!([]);
    db.execute(
        "UPDATE artifacts SET metadata=?1 WHERE sha256=?2",
        rusqlite::params![v.to_string(), &sa[7..]],
    )
    .unwrap();
    drop(db);
    let m = e.open();
    assert!(
        put(&m, "stable", &[&sa]).is_err(),
        "empty evidence authorizes nothing"
    );
    let again = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    assert_eq!(again, sa);
    assert_eq!(signer_keys(&m, &sa), vec![(fpr("L"), fpr("SA"))]);
    put(&m, "stable", &[&sa]).unwrap();
}

/// Test 10: repository-scoped trust changes and publication of
/// subkey-signed packages are serialized (writer lock); a publication never
/// succeeds after the withdrawal it raced with. Certificate material
/// changes only at startup, which holds the exclusive root lock.
#[test]
fn trust_updates_cannot_race_publication_of_subkey_signed_packages() {
    let e = env();
    install(&e, &[("l-base.asc", "l.asc"), ("p-base.asc", "p.asc")]);
    let m = e.open();
    repo(&m, &e);
    let sa = import_fixture(&m, "rc3/l-sa-common-1.0.rpm");
    let pp = import_fixture(&m, "rc3/p-epoch-2.0.rpm");
    put(&m, "stable", &[&sa, &pp]).unwrap();
    let s1 = snapshot(&m, "stable").unwrap();
    for _ in 0..5 {
        let (m1, m2, s) = (m.clone(), m.clone(), s1.clone());
        let t1 = std::thread::spawn(move || publish(&m1, PublishKind::Publish, Some(&s)));
        let t2 = std::thread::spawn(move || m2.set_trusted_keys(&admin(), "el", &[fpr("P")]));
        let r1 = t1.join().unwrap();
        t2.join().unwrap().unwrap();
        let items = m.audit_page(1000, None).unwrap().items;
        let pos = |act: &str| {
            items
                .iter()
                .position(|a| a["action"] == act && a["result"] == "success")
        };
        match r1 {
            Ok(_) => assert!(
                pos("repository.set_trusted_keys").unwrap() < pos("publication.publish").unwrap()
            ),
            Err(e) => assert_eq!(e.code, "untrusted_signer"),
        }
        m.set_trusted_keys(&admin(), "el", &[fpr("L"), fpr("P")])
            .unwrap();
    }
    // A second manager cannot run concurrently on the same root.
    assert!(Manager::open(e.cfg.clone()).is_err());
}
