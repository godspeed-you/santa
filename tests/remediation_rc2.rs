//! Regression tests added during the rc.2 remediation
//! (docs/REMEDIATION-V010-RC2.md). They complement tests/review_v010.rs.

mod common;

use std::fs;
use std::sync::Arc;

use common::*;
use santa::manager::Manager;
use santa::manager::export::{ActivateOptions, activate_bundle_with};
use santa::manager::publish::{PublishKind, PublishRequest, RetentionPolicy};
use santa::manager::repos::{CreateRepository, MemberRef, PutDraft};
use santa::openpgp::TrustSet;

fn generic_repo(m: &Arc<Manager>, e: &Env, valid_days: u32) {
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "tools".into(),
            format: "generic".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"valid_days": valid_days}),
            trusted_keys: vec![],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "tools", "stable").unwrap();
}

fn publish_members(m: &Arc<Manager>, repo: &str, members: &[&str]) -> serde_json::Value {
    let rev = m.get_draft(repo, "stable").unwrap()["revision"]
        .as_i64()
        .unwrap();
    m.put_draft(
        &admin(),
        repo,
        "stable",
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
    .unwrap();
    let snap = m
        .create_snapshot(&admin(), repo, "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    m.publish(
        &admin(),
        repo,
        "stable",
        PublishKind::Publish,
        PublishRequest {
            snapshot: Some(snap),
            ..Default::default()
        },
    )
    .unwrap()
}

fn bundle_of(m: &Arc<Manager>, p: &serde_json::Value) -> std::path::PathBuf {
    let pid = p["publication"]["id"].as_str().unwrap();
    m.export_prepare(&admin(), pid).unwrap();
    let (b, _) = m.export_file(pid).unwrap();
    let copy = b.with_file_name(format!("{pid}-copy.tar"));
    fs::copy(&b, &copy).unwrap();
    copy
}

fn opts(allow_older: bool) -> ActivateOptions {
    ActivateOptions {
        retention: RetentionPolicy {
            min_days: 14,
            client_grace_hours: 24,
        },
        allow_older,
        max_manifest: 1 << 26,
        at_time: None,
    }
}

fn gens(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = fs::read_dir(root.join(".generations/generic/tools/stable"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn set_retain_until(gdir: &std::path::Path, t: i64) {
    let p = gdir.join(".santa-superseded.json");
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    v["retain_until"] = serde_json::json!(t);
    fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
}

struct Fixture {
    e: Env,
    m: Arc<Manager>,
    digests: Vec<String>,
}

fn fixture3() -> Fixture {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e, 30);
    let digests = (1..=3)
        .map(|i| {
            import_bytes(
                &m,
                format!("artifact {i}").as_bytes(),
                generic_req("tool", &i.to_string(), &format!("tool-{i}.bin")),
            )
            .unwrap()
            .0
            .sha256
        })
        .collect();
    Fixture { e, m, digests }
}

fn payload(d: &str, i: usize) -> String {
    format!(
        "files/sha256/{}/tool-{i}.bin",
        d.strip_prefix("sha256:").unwrap()
    )
}

/// R-01: consecutive activations keep every still-retained generation's
/// immutable paths reachable through the channel URL, so clients holding
/// any retained manifest can still fetch what it references.
#[test]
fn consecutive_activations_keep_retained_paths_reachable() {
    let f = fixture3();
    let mut trust = TrustSet::new();
    trust.add_certs(f.e.key_public.as_bytes()).unwrap();
    let b: Vec<_> = (0..3)
        .map(|i| bundle_of(&f.m, &publish_members(&f.m, "tools", &[&f.digests[i]])))
        .collect();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    for bundle in &b {
        activate_bundle_with(bundle, &root, &trust, &opts(false)).unwrap();
    }
    let ch = root.join("generic/tools/stable");
    for (i, d) in f.digests.iter().enumerate() {
        assert!(
            ch.join(payload(d, i + 1)).is_file(),
            "payload of generation {} not reachable",
            i + 1
        );
    }
    assert_eq!(gens(&root).len(), 3, "all generations are within retention");
}

/// R-01: cleanup happens only after the supersession-based deadline, and
/// never removes the active or the just-superseded generation.
#[test]
fn receiving_cleanup_respects_supersession_deadline() {
    let f = fixture3();
    let mut trust = TrustSet::new();
    trust.add_certs(f.e.key_public.as_bytes()).unwrap();
    let b: Vec<_> = (0..3)
        .map(|i| bundle_of(&f.m, &publish_members(&f.m, "tools", &[&f.digests[i]])))
        .collect();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    activate_bundle_with(&b[0], &root, &trust, &opts(false)).unwrap();
    activate_bundle_with(&b[1], &root, &trust, &opts(false)).unwrap();
    let g = gens(&root);
    let first = g
        .iter()
        .find(|p| p.join(".santa-superseded.json").is_file())
        .unwrap()
        .clone();
    let rec: serde_json::Value =
        serde_json::from_slice(&fs::read(first.join(".santa-superseded.json")).unwrap()).unwrap();
    let now = santa::util::now_unix();
    // Validity 30 d + 24 h grace exceeds the 14 d minimum.
    let want = rec["superseded_at"].as_i64().unwrap() + 30 * 86_400 + 24 * 3600;
    assert_eq!(rec["retain_until"].as_i64().unwrap(), want);
    assert!(rec["superseded_at"].as_i64().unwrap() >= now - 5);
    // Before the deadline: kept.
    set_retain_until(&first, now + 3600);
    activate_bundle_with(&b[2], &root, &trust, &opts(false)).unwrap();
    assert!(first.is_dir(), "removed before its retention deadline");
    // After the deadline: removed at the next activation; the others stay.
    set_retain_until(&first, now - 1);
    let p4 = publish_members(&f.m, "tools", &[&f.digests[0], &f.digests[1]]);
    activate_bundle_with(&bundle_of(&f.m, &p4), &root, &trust, &opts(false)).unwrap();
    assert!(!first.exists(), "expired generation not removed");
    assert_eq!(gens(&root).len(), 3);
}

/// R-01: an interrupted activation (generation moved into place, pointer
/// not switched, staging leftovers) neither breaks the next activation nor
/// causes premature deletion.
#[test]
fn interrupted_activation_recovers() {
    let f = fixture3();
    let mut trust = TrustSet::new();
    trust.add_certs(f.e.key_public.as_bytes()).unwrap();
    let b0 = bundle_of(&f.m, &publish_members(&f.m, "tools", &[&f.digests[0]]));
    let b1 = bundle_of(&f.m, &publish_members(&f.m, "tools", &[&f.digests[1]]));
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    activate_bundle_with(&b0, &root, &trust, &opts(false)).unwrap();
    // Simulate a crash: a staged tree and a moved-but-never-activated generation.
    fs::create_dir_all(root.join(".staging/g9-deadbeef-a1b2c3d/files")).unwrap();
    let orphan = root.join(".generations/generic/tools/stable/g9-orphan-a000000");
    fs::create_dir_all(&orphan).unwrap();
    activate_bundle_with(&b1, &root, &trust, &opts(false)).unwrap();
    assert!(
        !root.join(".staging/g9-deadbeef-a1b2c3d").exists(),
        "stale activation staging not cleaned"
    );
    assert!(
        orphan.join(".santa-superseded.json").is_file(),
        "unrecorded generation must get a record, not be deleted"
    );
    assert!(
        root.join("generic/tools/stable")
            .join(payload(&f.digests[1], 2))
            .is_file()
    );
    assert!(
        root.join("generic/tools/stable")
            .join(payload(&f.digests[0], 1))
            .is_file()
    );
}

/// R-08: expired metadata is never activated; an older revision needs the
/// explicit override, which then works.
#[test]
fn activation_freshness_and_override() {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e, 1);
    let a = import_bytes(&m, b"one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let ba = bundle_of(&m, &publish_members(&m, "tools", &[&a]));
    let bb = bundle_of(&m, &publish_members(&m, "tools", &[&b]));
    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    activate_bundle_with(&bb, &root, &trust, &opts(false)).unwrap();
    assert_eq!(
        activate_bundle_with(&ba, &root, &trust, &opts(false))
            .unwrap_err()
            .code,
        "older_publication"
    );
    assert_eq!(
        activate_bundle_with(&bb, &root, &trust, &opts(false))
            .unwrap_err()
            .code,
        "older_publication",
        "replay of the active revision"
    );
    activate_bundle_with(&ba, &root, &trust, &opts(true)).unwrap();
    // A bundle evaluated after its manifest expired is refused, even with the override.
    let recv2 = tempfile::tempdir().unwrap();
    let later = ActivateOptions {
        at_time: Some(santa::util::now_unix() + 3 * 86_400),
        ..opts(true)
    };
    let err = activate_bundle_with(&bb, recv2.path(), &trust, &later).unwrap_err();
    assert!(
        err.code == "expired_metadata" || err.code == "expired_manifest",
        "{err}"
    );
}

/// R-01 (management side): retention starts at supersession, not at
/// publication: a publication that was live for 30 days is retained for the
/// full window after it is superseded.
#[test]
fn management_retention_counts_from_supersession() {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e, 7);
    let a = import_bytes(&m, b"one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let p1 = publish_members(&m, "tools", &[&a]);
    let id1 = p1["publication"]["id"].as_str().unwrap().to_string();
    {
        let c = santa::catalog::open(&e.cfg.paths.private_root.join("catalog.sqlite3")).unwrap();
        c.execute(
            "UPDATE publications SET issued_at = issued_at - 30*86400 WHERE id=?1",
            [&id1],
        )
        .unwrap();
    }
    publish_members(&m, "tools", &[&b]);
    let v = m.publication(&id1).unwrap();
    let ru = santa::util::parse_rfc3339(v["retain_until"].as_str().unwrap()).unwrap();
    let sa = santa::util::parse_rfc3339(v["superseded_at"].as_str().unwrap()).unwrap();
    assert!(sa >= santa::util::now_unix() - 5);
    assert_eq!(
        ru,
        sa + 14 * 86_400,
        "max(14 d, 7 d + 24 h) from supersession"
    );
    let plan = m.gc_plan(&admin()).unwrap();
    assert!(
        !plan["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "generation")
    );
}

// ---------------------------------------------------------------------------
// R-02: package-signing trust lifecycle
// ---------------------------------------------------------------------------

fn rpm_repo2(m: &Arc<Manager>, e: &Env) {
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "el".into(),
            format: "rpm".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"architectures": ["x86_64"]}),
            trusted_keys: vec![fixture_fpr("trusted-ed25519"), fixture_fpr("trusted-rsa")],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "el", "stable").unwrap();
    m.create_channel(&admin(), "el", "testing").unwrap();
}

fn put_draft(
    m: &Arc<Manager>,
    ch: &str,
    members: &[&str],
) -> santa::error::Result<serde_json::Value> {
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
}

#[test]
fn trust_withdrawal_is_enforced_at_every_boundary() {
    let e = env();
    let m = e.open();
    rpm_repo2(&m, &e);
    let ed = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm"); // Ed25519-signed
    let rsa = import_fixture(&m, "rpm/santa-rsa-1.0-1.noarch.rpm"); // RSA-signed
    let before = m.artifact(&ed).unwrap().verification.clone();
    put_draft(&m, "stable", &[&ed, &rsa]).unwrap();
    let s1 = m
        .create_snapshot(&admin(), "el", "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let p1 = m
        .publish(
            &admin(),
            "el",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s1.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    let repomd = fs::read(e.published().join("rpm/el/stable/repodata/repomd.xml")).unwrap();
    // Withdraw the Ed25519 package-signing key for this repository.
    let ro = santa::manager::Actor {
        id: "p".into(),
        scope: santa::config::Scope::Publisher,
        request_id: "q".into(),
    };
    assert_eq!(
        m.set_trusted_keys(&ro, "el", &[fixture_fpr("trusted-rsa")])
            .unwrap_err()
            .code,
        "forbidden"
    );
    m.set_trusted_keys(&admin(), "el", &[fixture_fpr("trusted-rsa")])
        .unwrap();
    // Draft modification, snapshot of an existing draft, promotion, publish, refresh, rollback, export.
    assert_eq!(
        put_draft(&m, "testing", &[&ed]).unwrap_err().code,
        "untrusted_signer"
    );
    assert_eq!(
        m.create_snapshot(&admin(), "el", "stable", None, false)
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    let rev = m.get_draft("el", "testing").unwrap()["revision"]
        .as_i64()
        .unwrap();
    assert_eq!(
        m.promote(&admin(), "el", "testing", &s1, rev)
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    assert_eq!(
        m.publish(
            &admin(),
            "el",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s1.clone()),
                ..Default::default()
            }
        )
        .unwrap_err()
        .code,
        "untrusted_signer"
    );
    let err = m
        .publish(
            &admin(),
            "el",
            "stable",
            PublishKind::Refresh,
            PublishRequest {
                refresh: true,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "untrusted_signer");
    assert!(
        err.details.unwrap()["artifacts"]
            .to_string()
            .contains(&ed[7..])
    );
    assert_eq!(
        m.publish(
            &admin(),
            "el",
            "stable",
            PublishKind::Rollback,
            PublishRequest {
                snapshot: Some(s1.clone()),
                ..Default::default()
            }
        )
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
    // Existing generation is not rewritten; status reports it; history unchanged.
    assert_eq!(
        fs::read(e.published().join("rpm/el/stable/repodata/repomd.xml")).unwrap(),
        repomd
    );
    let st = m.status().unwrap();
    assert_eq!(st["status"], "degraded");
    assert!(
        st["package_trust_warnings"][0]["untrusted_artifacts"]
            .to_string()
            .contains(&ed[7..])
    );
    assert_eq!(
        m.artifact(&ed).unwrap().verification,
        before,
        "historical verification record unchanged"
    );
    // Incident response: publish a snapshot without the affected package.
    put_draft(&m, "stable", &[&rsa]).unwrap();
    let s2 = m
        .create_snapshot(&admin(), "el", "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    m.publish(
        &admin(),
        "el",
        "stable",
        PublishKind::Publish,
        PublishRequest {
            snapshot: Some(s2),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        m.status().unwrap()["package_trust_warnings"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Re-granting trust restores admission (positive case).
    m.set_trusted_keys(
        &admin(),
        "el",
        &[fixture_fpr("trusted-rsa"), fixture_fpr("trusted-ed25519")],
    )
    .unwrap();
    put_draft(&m, "testing", &[&ed]).unwrap();
    // Validation of the administrative change itself.
    assert_eq!(
        m.set_trusted_keys(&admin(), "el", &[]).unwrap_err().code,
        "missing_trust"
    );
    assert_eq!(
        m.set_trusted_keys(&admin(), "el", &["00".repeat(20)])
            .unwrap_err()
            .code,
        "unknown_trusted_key"
    );
    let audit = m.audit_page(100, None).unwrap();
    assert!(
        audit
            .items
            .iter()
            .any(|a| a["action"] == "repository.set_trusted_keys")
    );
}

#[test]
fn trust_anchor_removed_from_keys_dir_is_enforced_after_restart() {
    let e = env();
    let m = e.open();
    rpm_repo2(&m, &e);
    let ed = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm");
    put_draft(&m, "stable", &[&ed]).unwrap();
    let s1 = m
        .create_snapshot(&admin(), "el", "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    drop(m);
    fs::remove_file(e.cfg.paths.trusted_keys_dir.join("rpm-trusted-ed25519.asc")).unwrap();
    let m = e.open();
    assert_eq!(
        m.publish(
            &admin(),
            "el",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s1),
                ..Default::default()
            }
        )
        .unwrap_err()
        .code,
        "untrusted_signer"
    );
    let v = m.artifact_with_trust(&ed).unwrap();
    assert_eq!(
        v["current_trust"]["currently_trusted_signers"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn revoked_certificate_is_not_currently_trusted() {
    let mut t = TrustSet::new();
    let fprs = t
        .add_certs(&fs::read(fixture("review/revoked.asc")).unwrap())
        .unwrap();
    assert_eq!(
        t.check_current(&fprs[0], santa::util::now_unix())
            .unwrap_err()
            .code,
        "revoked_key"
    );
}

/// Trust changes and publications are serialized by the writer lock: a
/// publication either commits before the withdrawal (and is then reported
/// by status) or is refused; it never commits after it.
#[test]
fn trust_withdrawal_cannot_race_publication() {
    let e = env();
    let m = e.open();
    rpm_repo2(&m, &e);
    let ed = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm");
    put_draft(&m, "stable", &[&ed]).unwrap();
    let s1 = m
        .create_snapshot(&admin(), "el", "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    for _ in 0..5 {
        let (m1, m2, s) = (m.clone(), m.clone(), s1.clone());
        let t1 = std::thread::spawn(move || {
            m1.publish(
                &admin(),
                "el",
                "stable",
                PublishKind::Publish,
                PublishRequest {
                    snapshot: Some(s),
                    ..Default::default()
                },
            )
        });
        let t2 = std::thread::spawn(move || {
            m2.set_trusted_keys(&admin(), "el", &[fixture_fpr("trusted-rsa")])
        });
        let r1 = t1.join().unwrap();
        t2.join().unwrap().unwrap();
        let items = m.audit_page(1000, None).unwrap().items;
        let pos = |act: &str| {
            items
                .iter()
                .position(|a| a["action"] == act && a["result"] == "success")
        };
        match r1 {
            // Newest first: the withdrawal must be newer than the publication.
            Ok(_) => assert!(
                pos("repository.set_trusted_keys").unwrap() < pos("publication.publish").unwrap()
            ),
            Err(e) => assert_eq!(e.code, "untrusted_signer"),
        }
        m.set_trusted_keys(
            &admin(),
            "el",
            &[fixture_fpr("trusted-rsa"), fixture_fpr("trusted-ed25519")],
        )
        .unwrap();
    }
}

// ---------------------------------------------------------------------------
// R-11 / R-20: signing restricted to Ed25519; verification policy
// ---------------------------------------------------------------------------

fn foreign_secret_key(kt: pgp::composed::KeyType) -> String {
    use pgp::composed::{ArmorOptions, SecretKeyParamsBuilder};
    let mut p = SecretKeyParamsBuilder::default();
    p.key_type(kt)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("Unsupported <u@example.invalid>".into());
    p.build()
        .unwrap()
        .generate(rand::rngs::OsRng)
        .unwrap()
        .to_armored_string(ArmorOptions::default())
        .unwrap()
}

#[test]
fn unsupported_signing_keys_cannot_be_loaded_or_selected() {
    use pgp::composed::KeyType;
    use pgp::crypto::ecc_curve::ECCCurve;
    for (name, kt) in [
        ("rsa2048", KeyType::Rsa(2048)),
        ("ecdsa-p256", KeyType::ECDSA(ECCCurve::P256)),
        ("ed25519-v6-style", KeyType::Ed25519),
    ] {
        let armored = foreign_secret_key(kt);
        let e = santa::openpgp::SigningKey::from_armored(&armored).unwrap_err();
        assert_eq!(e.code, "unsupported_signing_key", "{name}");
        // A management root with such a key in keys_dir refuses to start.
        let env = env();
        let p = env.cfg.paths.keys_dir.join(format!("{name}.key"));
        fs::write(&p, &armored).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            Manager::open(env.cfg.clone()).unwrap_err().code,
            "unsupported_signing_key",
            "{name}"
        );
    }
    // Only the Ed25519 profile exists.
    assert!("rsa4096".parse::<santa::openpgp::KeyProfile>().is_err());
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_santa"))
        .args([
            "key",
            "generate",
            "--out-dir",
            "/nonexistent",
            "--profile",
            "rsa4096",
        ])
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(2),
        "RSA key generation option must not exist"
    );
    // Rotation can only select loaded (hence Ed25519) keys.
    let e = env();
    let m = e.open();
    generic_repo(&m, &e, 7);
    assert_eq!(
        m.set_signing_key(&admin(), "tools", &"AB".repeat(20))
            .unwrap_err()
            .code,
        "unknown_signing_key"
    );
}

#[test]
fn detached_data_requires_binary_signatures() {
    use pgp::composed::Deserializable;
    use pgp::composed::{ArmorOptions, DetachedSignature, SignedSecretKey};
    use pgp::crypto::hash::HashAlgorithm;
    use pgp::types::Password;
    let k = santa::openpgp::SigningKey::generate("t", santa::openpgp::KeyProfile::Ed25519).unwrap();
    let (sk, _) = SignedSecretKey::from_string(&k.secret_armored().unwrap()).unwrap();
    let data = b"exact bytes\r\n";
    let text_sig = DetachedSignature::sign_text_data(
        rand::rngs::OsRng,
        &sk.primary_key,
        &Password::empty(),
        HashAlgorithm::Sha512,
        &data[..],
    )
    .unwrap()
    .to_armored_string(ArmorOptions::default())
    .unwrap();
    let mut t = TrustSet::new();
    t.add_certs(k.public_armored().unwrap().as_bytes()).unwrap();
    let now = santa::util::now_unix();
    assert_eq!(
        t.verify_detached(data, text_sig.as_bytes(), now)
            .unwrap_err()
            .code,
        "bad_signature"
    );
    // Binary signatures and cleartext (text) signatures still verify.
    t.verify_detached(data, k.sign_detached(data).unwrap().as_bytes(), now)
        .unwrap();
    t.verify_cleartext(&k.sign_cleartext("Origin: x\n").unwrap(), now)
        .unwrap();
}

/// R-18: a group-writable trusted_keys_dir or certificate file is refused.
#[test]
fn trusted_keys_dir_permissions_are_validated() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let d = &e.cfg.paths.trusted_keys_dir;
    fs::set_permissions(d, fs::Permissions::from_mode(0o775)).unwrap();
    assert_eq!(
        Manager::open(e.cfg.clone()).unwrap_err().code,
        "invalid_layout"
    );
    fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
    let f = d.join("rpm-trusted-rsa.asc");
    fs::set_permissions(&f, fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(
        Manager::open(e.cfg.clone()).unwrap_err().code,
        "invalid_layout"
    );
    fs::set_permissions(&f, fs::Permissions::from_mode(0o644)).unwrap();
    e.open();
}
