//! Management core: CAS, catalog, lifecycle, publication faults, recovery,
//! export/activation and GC (G04, G08, G09, G10 — library level).

mod common;

use std::fs;
use std::sync::Arc;

use common::*;
use santa::manager::Manager;
use santa::manager::publish::{PublishKind, PublishRequest};
use santa::manager::repos::{CreateRepository, MemberRef, PutDraft};
use santa::openpgp::TrustSet;

fn apt_repo(m: &Arc<Manager>, e: &Env) {
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "deb".into(),
            format: "apt".into(),
            signing_key: e.key.clone(),
            settings: apt_settings(),
            trusted_keys: vec![],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "deb", "stable").unwrap();
}

fn set_draft(m: &Arc<Manager>, repo: &str, ch: &str, members: Vec<(&str, &str)>) -> i64 {
    let rev = m.get_draft(repo, ch).unwrap()["revision"].as_i64().unwrap();
    let d = m
        .put_draft(
            &admin(),
            repo,
            ch,
            PutDraft {
                expected_revision: rev,
                members: members
                    .into_iter()
                    .map(|(s, p)| MemberRef {
                        sha256: s.into(),
                        placement: p.into(),
                    })
                    .collect(),
            },
        )
        .unwrap();
    d["revision"].as_i64().unwrap()
}

fn snapshot(m: &Arc<Manager>, repo: &str, ch: &str) -> String {
    m.create_snapshot(&admin(), repo, ch, None, false).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn publish(m: &Arc<Manager>, repo: &str, ch: &str, snap: &str) -> serde_json::Value {
    m.publish(
        &admin(),
        repo,
        ch,
        PublishKind::Publish,
        PublishRequest {
            snapshot: Some(snap.into()),
            ..Default::default()
        },
    )
    .unwrap()
}

fn pointer(e: &Env, path: &str) -> String {
    fs::read_link(e.published().join(path))
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string()
}

#[test]
fn cas_dedup_idempotent_and_rejections() {
    let e = env();
    let m = e.open();
    let a = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    let b = fs::read(fixture("deb/santa-hello_1.0-1_amd64.deb")).unwrap();
    let (v, created) = import_bytes(
        &m,
        &b,
        santa::manager::artifacts::ImportRequest {
            format: "deb".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!created);
    assert_eq!(v.sha256, a);
    let objects: Vec<_> = walk(&e.cfg.paths.private_root.join("objects"))
        .into_iter()
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(objects.len(), 1);
    assert_eq!(fs::metadata(&objects[0]).unwrap().len(), b.len() as u64);
    // Same bytes under a different format/coordinate is a conflict.
    let e2 = import_bytes(&m, &b, generic_req("x", "1", "x.bin")).unwrap_err();
    assert_eq!(e2.code, "artifact_conflict");
    // Malformed packages are rejected and leave no object or staging file.
    let e3 = import_bytes(
        &m,
        b"not a deb",
        santa::manager::artifacts::ImportRequest {
            format: "deb".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e3.code, "invalid_deb");
    let rpm = fs::read(fixture("rpm/santa-untrusted-1.0-1.noarch.rpm")).unwrap();
    let e4 = import_bytes(
        &m,
        &rpm,
        santa::manager::artifacts::ImportRequest {
            format: "rpm".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e4.code, "untrusted_signer");
    assert_eq!(
        walk(&e.cfg.paths.private_root.join("objects"))
            .into_iter()
            .filter(|p| p.is_file())
            .count(),
        1
    );
    assert_eq!(
        fs::read_dir(e.cfg.paths.private_root.join("staging"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(m.staging_in_use(), 0);
    // Expected digest mismatch.
    let mut r = generic_req("tool", "1.0", "tool.bin");
    r.expected_sha256 = Some(santa::util::Sha256Digest::of(b"other").prefixed());
    assert_eq!(
        import_bytes(&m, b"payload", r).unwrap_err().code,
        "digest_mismatch"
    );
}

fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    let mut st = vec![p.to_path_buf()];
    while let Some(d) = st.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                st.push(e.path());
            }
            out.push(e.path());
        }
    }
    out
}

#[test]
fn size_limits_and_staging_quota() {
    let e = env_with("[limits]\nmax_artifact_bytes = 1000\nmax_staging_bytes = 1500\n");
    let m = e.open();
    let a = admin();
    assert_eq!(
        m.staging_begin(&a, Some(1001)).unwrap_err().code,
        "artifact_too_large"
    );
    let mut st = m.staging_begin(&a, None).unwrap(); // reserves the maximum (1000)
    assert_eq!(
        m.staging_begin(&a, Some(600)).unwrap_err().code,
        "staging_full"
    );
    st.write(&[0u8; 1000]).unwrap();
    assert_eq!(st.write(&[0u8; 1]).unwrap_err().code, "artifact_too_large");
    drop(st);
    assert_eq!(m.staging_in_use(), 0);
    // Declared length is enforced as the reservation.
    let mut st = m.staging_begin(&a, Some(10)).unwrap();
    assert!(st.write(&[0u8; 11]).is_err());
}

#[test]
fn concurrent_identical_imports_yield_one_object() {
    let e = env();
    let m = e.open();
    let b = Arc::new(fs::read(fixture("rpm/santa-common-1.0-1.noarch.rpm")).unwrap());
    let hs: Vec<_> = (0..4)
        .map(|_| {
            let m = m.clone();
            let b = b.clone();
            std::thread::spawn(move || {
                import_bytes(
                    &m,
                    &b,
                    santa::manager::artifacts::ImportRequest {
                        format: "rpm".into(),
                        ..Default::default()
                    },
                )
                .map(|(v, c)| (v.sha256, c))
            })
        })
        .collect();
    let res: Vec<_> = hs.into_iter().map(|h| h.join().unwrap().unwrap()).collect();
    assert_eq!(res.iter().filter(|r| r.1).count(), 1);
    assert!(res.windows(2).all(|w| w[0].0 == w[1].0));
    assert_eq!(m.list_artifacts(100, None, None).unwrap().items.len(), 1);
}

#[test]
fn interrupted_import_recovered_and_lock_exclusive() {
    let e = env();
    {
        let _m = e.open();
        // A second manager on the same root is refused.
        assert_eq!(
            Manager::open(e.cfg.clone()).unwrap_err().code,
            "root_locked"
        );
        // Simulate a crash mid-upload: a staging file the process never finished.
        fs::write(
            e.cfg.paths.private_root.join("staging/import-crashed"),
            b"partial upload",
        )
        .unwrap();
    }
    let staged = e.cfg.paths.private_root.join("staging");
    assert_eq!(fs::read_dir(&staged).unwrap().count(), 1);
    let m = e.open();
    assert_eq!(fs::read_dir(&staged).unwrap().count(), 0);
    let audit = m.audit_page(10, None).unwrap();
    assert!(audit.items.iter().any(|a| a["action"] == "import.recover"));
}

#[test]
fn unsafe_layout_refused() {
    let e = env();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&e.cfg.paths.private_root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        Manager::open(e.cfg.clone()).unwrap_err().code,
        "invalid_layout"
    );
    fs::set_permissions(&e.cfg.paths.private_root, fs::Permissions::from_mode(0o700)).unwrap();
    // World-readable signing key is refused.
    let k = fs::read_dir(&e.cfg.paths.keys_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::set_permissions(&k, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        Manager::open(e.cfg.clone()).unwrap_err().code,
        "invalid_key"
    );
    fs::set_permissions(&k, fs::Permissions::from_mode(0o600)).unwrap();
    e.open();
}

#[test]
fn coordinate_collision_and_revision_conflicts() {
    let e = env();
    let m = e.open();
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "tools".into(),
            format: "generic".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({}),
            trusted_keys: vec![],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "tools", "stable").unwrap();
    let a = import_bytes(&m, b"version one", generic_req("tool", "1.0", "tool.bin"))
        .unwrap()
        .0
        .sha256;
    // Same coordinate, different bytes: collides within one membership.
    let mut r = generic_req("tool", "1.0", "tool.bin");
    r.display_name = None;
    let b = import_bytes(&m, b"version one, rebuilt", r)
        .unwrap()
        .0
        .sha256;
    let rev = m.get_draft("tools", "stable").unwrap()["revision"]
        .as_i64()
        .unwrap();
    let err = m
        .put_draft(
            &admin(),
            "tools",
            "stable",
            PutDraft {
                expected_revision: rev,
                members: vec![
                    MemberRef {
                        sha256: a.clone(),
                        placement: String::new(),
                    },
                    MemberRef {
                        sha256: b.clone(),
                        placement: String::new(),
                    },
                ],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "coordinate_conflict");
    // Once snapshotted, the coordinate is bound to its bytes forever.
    set_draft(&m, "tools", "stable", vec![(&a, "")]);
    let s = snapshot(&m, "tools", "stable");
    publish(&m, "tools", "stable", &s);
    let rev = m.get_draft("tools", "stable").unwrap()["revision"]
        .as_i64()
        .unwrap();
    let err = m
        .put_draft(
            &admin(),
            "tools",
            "stable",
            PutDraft {
                expected_revision: rev,
                members: vec![MemberRef {
                    sha256: b.clone(),
                    placement: String::new(),
                }],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "coordinate_conflict");
    // Stale revision.
    let err = m
        .put_draft(
            &admin(),
            "tools",
            "stable",
            PutDraft {
                expected_revision: rev - 1,
                members: vec![],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "revision_conflict");
    let err = m
        .promote(&admin(), "tools", "stable", &s, rev + 5)
        .unwrap_err();
    assert_eq!(err.code, "revision_conflict");
    let err = m
        .publish(
            &admin(),
            "tools",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s.clone()),
                expected_publish_revision: Some(0),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "revision_conflict");
}

#[test]
fn membership_validation() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let rpm = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm");
    let deb = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    let try_put = |members: Vec<(&str, &str)>| {
        let rev = m.get_draft("deb", "stable").unwrap()["revision"]
            .as_i64()
            .unwrap();
        m.put_draft(
            &admin(),
            "deb",
            "stable",
            PutDraft {
                expected_revision: rev,
                members: members
                    .into_iter()
                    .map(|(s, p)| MemberRef {
                        sha256: s.into(),
                        placement: p.into(),
                    })
                    .collect(),
            },
        )
    };
    assert_eq!(
        try_put(vec![(&rpm, "main")]).unwrap_err().code,
        "format_mismatch"
    );
    assert_eq!(
        try_put(vec![(&deb, "contrib")]).unwrap_err().code,
        "invalid_placement"
    );
    assert_eq!(
        try_put(vec![("sha256:00", "main")]).unwrap_err().code,
        "invalid_digest"
    );
    let missing = santa::util::Sha256Digest::of(b"nothing").prefixed();
    assert_eq!(
        try_put(vec![(&missing, "main")]).unwrap_err().code,
        "artifact_not_found"
    );
    assert_eq!(
        try_put(vec![(&deb, "main"), (&deb, "main")])
            .unwrap_err()
            .code,
        "duplicate_member"
    );
    try_put(vec![(&deb, "main")]).unwrap();
    // RPM repository with restricted trust.
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "el".into(),
            format: "rpm".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"architectures": ["x86_64"]}),
            trusted_keys: vec![fixture_fpr("trusted-rsa")],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "el", "stable").unwrap();
    let err = m
        .put_draft(
            &admin(),
            "el",
            "stable",
            PutDraft {
                expected_revision: 0,
                members: vec![MemberRef {
                    sha256: rpm.clone(),
                    placement: String::new(),
                }],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "untrusted_signer");
    let arm = import_fixture(&m, "rpm/santa-hello-1.0-1.aarch64.rpm");
    let err = m
        .put_draft(
            &admin(),
            "el",
            "stable",
            PutDraft {
                expected_revision: 0,
                members: vec![MemberRef {
                    sha256: arm,
                    placement: String::new(),
                }],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "architecture_mismatch");
    // Key separation: metadata key must not be a package trust anchor; unknown keys refused.
    let err = m
        .create_repository(
            &admin(),
            CreateRepository {
                name: "el2".into(),
                format: "rpm".into(),
                signing_key: e.key.clone(),
                settings: serde_json::json!({"architectures": ["x86_64"]}),
                trusted_keys: vec!["00".repeat(20)],
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "unknown_trusted_key");
    // Scope enforcement.
    let reader = santa::manager::Actor {
        id: "r".into(),
        scope: santa::config::Scope::Reader,
        request_id: "q".into(),
    };
    assert_eq!(
        m.create_channel(&reader, "deb", "x").unwrap_err().code,
        "forbidden"
    );
    let publisher = santa::manager::Actor {
        id: "p".into(),
        scope: santa::config::Scope::Publisher,
        request_id: "q".into(),
    };
    assert_eq!(
        m.create_repository(
            &publisher,
            CreateRepository {
                name: "x".into(),
                format: "apt".into(),
                signing_key: e.key.clone(),
                settings: apt_settings(),
                trusted_keys: vec![]
            }
        )
        .unwrap_err()
        .code,
        "forbidden"
    );
}

#[test]
fn publish_lifecycle_retains_old_paths_and_rollback_is_fresh() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let common = import_fixture(&m, "deb/santa-common_1.0-1_all.deb");
    let h10 = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    let h11 = import_fixture(&m, "deb/santa-hello_1.1-1_amd64.deb");
    // Empty repository publishes validly.
    let s0 = snapshot(&m, "deb", "stable");
    let p0 = publish(&m, "deb", "stable", &s0);
    assert_eq!(p0["publication"]["revision"], 1);
    assert!(
        e.published()
            .join("apt/deb/stable/dists/stable/InRelease")
            .is_file()
    );

    set_draft(&m, "deb", "stable", vec![(&common, "main"), (&h10, "main")]);
    let s1 = snapshot(&m, "deb", "stable");
    let p1 = publish(&m, "deb", "stable", &s1);
    let old_release =
        fs::read_to_string(e.published().join("apt/deb/stable/dists/stable/Release")).unwrap();
    let old_by_hash: Vec<String> = old_release
        .lines()
        .filter(|l| l.starts_with(' '))
        .map(|l| l.split_whitespace().next().unwrap().to_string())
        .collect();
    let h10_pool = format!("pool/sha256/{}/santa-hello_1.0-1_amd64.deb", &h10[7..]);
    assert!(
        e.published()
            .join("apt/deb/stable")
            .join(&h10_pool)
            .is_file()
    );

    set_draft(&m, "deb", "stable", vec![(&common, "main"), (&h11, "main")]);
    let s2 = snapshot(&m, "deb", "stable");
    let p2 = publish(&m, "deb", "stable", &s2);
    assert_ne!(
        p1["publication"]["generation"],
        p2["publication"]["generation"]
    );
    // Old by-hash indexes and the removed package stay reachable via the channel URL.
    let ch = e.published().join("apt/deb/stable");
    for h in &old_by_hash {
        let found = walk(&ch.join("dists/stable/main"))
            .iter()
            .any(|p| p.ends_with(h));
        assert!(found, "old by-hash {h} missing");
    }
    assert!(
        ch.join(&h10_pool).is_file(),
        "superseded payload path must be retained"
    );
    let pubs = m.publications("deb", "stable").unwrap().items;
    assert_eq!(pubs[0]["state"], "committed");
    assert_eq!(pubs[1]["state"], "superseded");
    assert!(pubs[1]["retain_until"].is_string());

    // Rollback creates a new generation with fresh signatures, same content.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let r = m
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Rollback,
            PublishRequest {
                snapshot: Some(s1.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(r["publication"]["kind"], "rollback");
    assert_eq!(r["publication"]["revision"], 4);
    assert_eq!(r["publication"]["snapshot"], s1.as_str());
    let new_inrelease = fs::read_to_string(ch.join("dists/stable/InRelease")).unwrap();
    assert_ne!(
        r["publication"]["entrypoints"]["dists/stable/InRelease"],
        p1["publication"]["entrypoints"]["dists/stable/InRelease"]
    );
    assert!(new_inrelease.contains("santa") || new_inrelease.contains("Origin"));
    // Rollback to a never-published snapshot is refused.
    let s3 = snapshot(&m, "deb", "stable");
    assert_eq!(
        m.publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Rollback,
            PublishRequest {
                snapshot: Some(s3),
                ..Default::default()
            }
        )
        .unwrap_err()
        .code,
        "not_previously_published"
    );
    // Refresh re-signs the current snapshot.
    let f = m
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Refresh,
            PublishRequest {
                refresh: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(f["publication"]["snapshot"], s1.as_str());
    assert_eq!(f["publication"]["kind"], "refresh");
    // Idempotent retry.
    let req = PublishRequest {
        snapshot: Some(s2.clone()),
        idempotency_key: Some("deploy-42".into()),
        ..Default::default()
    };
    let a = m
        .publish(&admin(), "deb", "stable", PublishKind::Publish, req.clone())
        .unwrap();
    let b = m
        .publish(&admin(), "deb", "stable", PublishKind::Publish, req)
        .unwrap();
    assert_eq!(b["replayed"], true);
    assert_eq!(a["operation"]["id"], b["operation"]["id"]);
    assert_eq!(m.channel_revision("deb", "stable"), 6);
    // Deterministic membership: same snapshot -> identical Packages bytes.
    let inv = |gname: &str| {
        fs::read_to_string(
            e.published()
                .join(".generations/apt/deb/stable")
                .join(gname)
                .join(".santa-inventory.json"),
        )
        .unwrap()
    };
    let pk = |gname: &str| -> String {
        let v: serde_json::Value = serde_json::from_str(&inv(gname)).unwrap();
        v["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == "dists/stable/main/binary-amd64/Packages")
            .unwrap()["sha256"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        pk(p2["publication"]["generation"].as_str().unwrap()),
        pk(a["publication"]["generation"].as_str().unwrap())
    );
}

trait Rev {
    fn channel_revision(&self, r: &str, c: &str) -> i64;
}
impl Rev for Arc<Manager> {
    fn channel_revision(&self, r: &str, c: &str) -> i64 {
        self.get_channel(r, c).unwrap()["publish_revision"]
            .as_i64()
            .unwrap()
    }
}

#[test]
fn publication_faults_keep_old_publication() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let h10 = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h10, "main")]);
    let s1 = snapshot(&m, "deb", "stable");
    publish(&m, "deb", "stable", &s1);
    let before = pointer(&e, "apt/deb/stable");
    let before_inrelease =
        fs::read(e.published().join("apt/deb/stable/dists/stable/InRelease")).unwrap();
    let h11 = import_fixture(&m, "deb/santa-hello_1.1-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h11, "main")]);
    let s2 = snapshot(&m, "deb", "stable");
    for fault in [
        "publish.staging",
        "publish.after_payloads",
        "publish.before_sign",
        "publish.before_verify",
        "publish.before_rename",
        "publish.before_switch",
    ] {
        m.set_fault(Some(fault));
        let err = m
            .publish(
                &admin(),
                "deb",
                "stable",
                PublishKind::Publish,
                PublishRequest {
                    snapshot: Some(s2.clone()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        m.set_fault(None);
        assert_eq!(err.code, "injected_fault", "{fault}: {}", err.message);
        let op = err.details.as_ref().unwrap()["operation_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(m.operation(&op).unwrap()["state"], "failed", "{fault}");
        assert_eq!(pointer(&e, "apt/deb/stable"), before, "{fault}");
        assert_eq!(
            fs::read(e.published().join("apt/deb/stable/dists/stable/InRelease")).unwrap(),
            before_inrelease
        );
        assert_eq!(
            fs::read_dir(e.published().join(".staging"))
                .unwrap()
                .count(),
            0,
            "{fault}: staging not cleaned"
        );
        assert_eq!(
            fs::read_dir(e.published().join(".generations/apt/deb/stable"))
                .unwrap()
                .count(),
            1,
            "{fault}: partial generation left"
        );
    }
    // A corrupted CAS object fails publication (verification at publication).
    let obj = e
        .cfg
        .paths
        .private_root
        .join("objects/sha256")
        .join(&h11[7..9])
        .join(&h11[7..]);
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&obj, fs::Permissions::from_mode(0o600)).unwrap();
    let mut b = fs::read(&obj).unwrap();
    b[100] ^= 1;
    fs::write(&obj, &b).unwrap();
    let err = m
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s2.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "object_corrupt");
    assert_eq!(pointer(&e, "apt/deb/stable"), before);
    let scrub = m.scrub().unwrap();
    assert_eq!(scrub["problems"].as_array().unwrap().len(), 1);
}

#[test]
fn crash_after_pointer_switch_converges_on_restart() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let h10 = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h10, "main")]);
    let s1 = snapshot(&m, "deb", "stable");
    publish(&m, "deb", "stable", &s1);
    let h11 = import_fixture(&m, "deb/santa-hello_1.1-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h11, "main")]);
    let s2 = snapshot(&m, "deb", "stable");
    m.set_fault(Some("publish.catalog_commit"));
    let err = m
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(s2.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
    m.set_fault(None);
    let op = err.details.as_ref().unwrap()["operation_id"]
        .as_str()
        .unwrap()
        .to_string();
    let new_gen = pointer(&e, "apt/deb/stable");
    assert_eq!(m.operation(&op).unwrap()["state"], "interrupted");
    drop(m);
    let m = e.open();
    let ch = m.get_channel("deb", "stable").unwrap();
    assert_eq!(ch["current_publication"]["snapshot"], s2.as_str());
    assert_eq!(ch["publish_revision"], 2);
    assert_eq!(pointer(&e, "apt/deb/stable"), new_gen);
    assert_eq!(m.operation(&op).unwrap()["state"], "succeeded");
    let pubs = m.publications("deb", "stable").unwrap().items;
    assert_eq!(pubs[1]["state"], "superseded");
}

#[test]
fn crash_before_switch_discards_on_restart() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let h10 = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h10, "main")]);
    let s1 = snapshot(&m, "deb", "stable");
    let p1 = publish(&m, "deb", "stable", &s1);
    // Simulate a process death with a 'staging' publication and leftovers.
    let gname = "g2-deadbeef";
    {
        let st = e.published().join(".staging").join(gname);
        fs::create_dir_all(st.join("dists")).unwrap();
        fs::write(st.join("dists/partial"), b"partial").unwrap();
    }
    drop(m);
    {
        let c = santa::catalog::open(&e.cfg.paths.private_root.join("catalog.sqlite3")).unwrap();
        c.execute_batch(&format!(
            "INSERT INTO operations(id, kind, state, target, request, actor, created_at, updated_at) VALUES ('op-1','publish','running','deb/stable','{{}}','t',0,0);
             INSERT INTO publications(id, repo_id, channel_id, snapshot_id, revision, kind, generation, state, signing_key, issued_at, operation_id)
             SELECT 'pub-00', repo_id, channel_id, snapshot_id, 2, 'publish', '{gname}', 'staging', signing_key, 0, 'op-1' FROM publications LIMIT 1;"
        ))
        .unwrap();
    }
    let m = e.open();
    assert_eq!(m.operation("op-1").unwrap()["state"], "interrupted");
    assert_eq!(m.publication("pub-00").unwrap()["state"], "failed");
    assert_eq!(
        fs::read_dir(e.published().join(".staging"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        m.get_channel("deb", "stable").unwrap()["current_publication"]["id"],
        p1["publication"]["id"]
    );
}

#[test]
fn export_activate_and_tamper_rejection() {
    let e = env();
    let m = e.open();
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "el".into(),
            format: "rpm".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"architectures": ["x86_64"]}),
            trusted_keys: vec![fixture_fpr("trusted-ed25519")],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "el", "stable").unwrap();
    let c = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm");
    let h = import_fixture(&m, "rpm/santa-hello-1.0-1.x86_64.rpm");
    set_draft(&m, "el", "stable", vec![(&c, ""), (&h, "")]);
    let s = snapshot(&m, "el", "stable");
    let p = publish(&m, "el", "stable", &s);
    let pid = p["publication"]["id"].as_str().unwrap();
    let meta = m.export_prepare(&admin(), pid).unwrap();
    let (bundle, len) = m.export_file(pid).unwrap();
    assert_eq!(meta["size"].as_u64().unwrap(), len);
    // Bundle content: no private material.
    let mut ar = tar::Archive::new(fs::File::open(&bundle).unwrap());
    let names: Vec<String> = ar
        .entries()
        .unwrap()
        .map(|e| e.unwrap().path().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names[0], "santa-export.json");
    assert!(
        names
            .iter()
            .all(|n| n.starts_with("santa-export.json") || n.starts_with("rpm/el/stable/"))
    );
    assert!(names.iter().any(|n| n.ends_with("repodata/repomd.xml")));
    assert!(
        !names
            .iter()
            .any(|n| n.contains("sqlite") || n.contains(".key") || n.contains("inventory"))
    );

    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    let r =
        santa::manager::export::activate_bundle(&bundle, recv.path(), &trust, 14, 1 << 26).unwrap();
    assert_eq!(r["activated"], "rpm/el/stable");
    assert!(
        recv.path()
            .join("rpm/el/stable/repodata/repomd.xml")
            .is_file()
    );
    // Wrong trust anchor.
    let other =
        santa::openpgp::SigningKey::generate("x", santa::openpgp::KeyProfile::Ed25519).unwrap();
    let mut wrong = TrustSet::new();
    wrong
        .add_certs(other.public_armored().unwrap().as_bytes())
        .unwrap();
    let recv2 = tempfile::tempdir().unwrap();
    assert_eq!(
        santa::manager::export::activate_bundle(&bundle, recv2.path(), &wrong, 14, 1 << 26)
            .unwrap_err()
            .code,
        "untrusted_signer"
    );
    // Corrupted payload byte inside the bundle.
    let mut bytes = fs::read(&bundle).unwrap();
    let rpm_pos = bytes
        .windows(4)
        .rposition(|w| w == [0xed, 0xab, 0xee, 0xdb])
        .unwrap();
    bytes[rpm_pos + 4000] ^= 1;
    let t = recv2.path().join("bad.tar");
    fs::write(&t, &bytes).unwrap();
    let err =
        santa::manager::export::activate_bundle(&t, recv2.path(), &trust, 14, 1 << 26).unwrap_err();
    assert_eq!(err.code, "bundle_invalid");
    assert!(!recv2.path().join("rpm/el/stable").exists());
    // Unexpected extra entry.
    let mut extra = tar::Builder::new(Vec::new());
    let mut ar = tar::Archive::new(fs::File::open(&bundle).unwrap());
    for en in ar.entries().unwrap() {
        let mut en = en.unwrap();
        let h = en.header().clone();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut en, &mut data).unwrap();
        extra.append(&h, &data[..]).unwrap();
    }
    let mut h = tar::Header::new_ustar();
    h.set_path("rpm/el/stable/../../evil").ok();
    h.set_size(1);
    h.set_cksum();
    let _ = extra.append(&h, &b"x"[..]);
    let t2 = recv2.path().join("extra.tar");
    fs::write(&t2, extra.into_inner().unwrap()).unwrap();
    assert!(
        santa::manager::export::activate_bundle(&t2, recv2.path(), &trust, 14, 1 << 26).is_err()
    );
    assert!(!recv2.path().join("evil").exists());
}

#[test]
fn gc_plan_apply_respects_references() {
    let e = env_with("[retention]\nmin_days = 1\nclient_grace_hours = 0\ngc_grace_hours = 0\n");
    let m = e.open();
    m.create_repository(
        &admin(),
        CreateRepository {
            name: "tools".into(),
            format: "generic".into(),
            signing_key: e.key.clone(),
            settings: serde_json::json!({"valid_days": 1}),
            trusted_keys: vec![],
        },
    )
    .unwrap();
    m.create_channel(&admin(), "tools", "stable").unwrap();
    let a = import_bytes(&m, b"one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let unused = import_bytes(&m, b"unused", generic_req("tool", "3", "tool-3.bin"))
        .unwrap()
        .0
        .sha256;
    set_draft(&m, "tools", "stable", vec![(&a, "")]);
    let s1 = snapshot(&m, "tools", "stable");
    let p1 = publish(&m, "tools", "stable", &s1);
    set_draft(&m, "tools", "stable", vec![(&b, "")]);
    let s2 = snapshot(&m, "tools", "stable");
    publish(&m, "tools", "stable", &s2);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let plan = m.gc_plan(&admin()).unwrap();
    let kinds: Vec<&str> = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    // Only the never-referenced artifact is collectable; retained generation is not expired yet.
    assert_eq!(kinds, vec!["artifact"]);
    assert_eq!(plan["items"][0]["sha256"], unused.as_str());
    // A reference change invalidates the plan.
    m.set_snapshot_pin(&admin(), "tools", &s1, true).unwrap();
    assert_eq!(
        m.gc_apply(&admin(), plan["id"].as_str().unwrap(), true)
            .unwrap_err()
            .code,
        "gc_plan_stale"
    );
    assert_eq!(
        m.gc_apply(&admin(), plan["id"].as_str().unwrap(), false)
            .unwrap_err()
            .code,
        "confirmation_required"
    );
    // Expire retention artificially and re-plan.
    {
        let c = santa::catalog::open(&e.cfg.paths.private_root.join("catalog.sqlite3")).unwrap();
        c.execute(
            "UPDATE publications SET retain_until = 1 WHERE state='superseded'",
            [],
        )
        .unwrap();
    }
    let plan = m.gc_plan(&admin()).unwrap();
    let res = m
        .gc_apply(&admin(), plan["id"].as_str().unwrap(), true)
        .unwrap();
    assert_eq!(res["deleted"], 2);
    assert_eq!(
        m.publication(p1["publication"]["id"].as_str().unwrap())
            .unwrap()["state"],
        "removed"
    );
    assert!(m.artifact(&unused).is_err());
    // Referenced artifacts and the active generation survive.
    assert!(m.artifact(&a).is_ok());
    assert!(
        e.published()
            .join("generic/tools/stable/manifest.json")
            .is_file()
    );
    let man: serde_json::Value = serde_json::from_slice(
        &fs::read(e.published().join("generic/tools/stable/manifest.json")).unwrap(),
    )
    .unwrap();
    assert!(
        e.published()
            .join("generic/tools/stable")
            .join(man["artifacts"][0]["url"].as_str().unwrap())
            .is_file()
    );
    // Pinned / referenced snapshots cannot be deleted.
    assert_eq!(
        m.delete_snapshot(&admin(), "tools", &s1, true)
            .unwrap_err()
            .code,
        "snapshot_pinned"
    );
    assert_eq!(
        m.delete_snapshot(&admin(), "tools", &s2, true)
            .unwrap_err()
            .code,
        "snapshot_in_use"
    );
}

#[test]
fn backup_restore_roundtrip() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let h = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h, "main")]);
    let s = snapshot(&m, "deb", "stable");
    publish(&m, "deb", "stable", &s);
    drop(m);
    let out = tempfile::tempdir().unwrap();
    let bdir = out.path().join("backup");
    let r = santa::backup::backup(&e.cfg, &bdir).unwrap();
    assert!(r["objects"].as_u64().unwrap() >= 1);
    // Restore into a new root, then verify the restored catalog and objects.
    let e2 = env();
    fs::remove_dir_all(&e2.cfg.paths.private_root).unwrap();
    santa::backup::restore(&e2.cfg, &bdir).unwrap();
    // The restored catalog references the original signing key; provision it.
    for k in fs::read_dir(&e.cfg.paths.keys_dir).unwrap().flatten() {
        fs::copy(k.path(), e2.cfg.paths.keys_dir.join(k.file_name())).unwrap();
    }
    let m2 = e2.open();
    assert_eq!(m2.scrub().unwrap()["problems"].as_array().unwrap().len(), 0);
    assert_eq!(m2.list_artifacts(10, None, None).unwrap().items.len(), 1);
    // Publication pointers are reconstructed by re-publishing on the new root.
    let f = m2
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Refresh,
            PublishRequest {
                refresh: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(f["publication"]["snapshot"], s.as_str());
    assert!(
        e2.published()
            .join("apt/deb/stable/dists/stable/InRelease")
            .is_file()
    );
    // Tampered backup is detected.
    let mut objs = walk(&bdir.join("objects"))
        .into_iter()
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();
    let o = objs.pop().unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&o, fs::Permissions::from_mode(0o600)).unwrap();
    let mut b = fs::read(&o).unwrap();
    b[0] ^= 1;
    fs::write(&o, b).unwrap();
    assert!(santa::backup::verify(&bdir).is_err());
}

/// D-11 (strictly increasing future mtimes) is superseded by RP-03
/// (v0.1.1): rapid publications keep real write times, never later than
/// the clock, and every generation writes a new file object, which is what
/// the serving entity tag identifies.
#[test]
fn mutable_entrypoints_keep_real_mtimes() {
    use std::os::unix::fs::MetadataExt;
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let s = snapshot(&m, "deb", "stable");
    let ir = e.published().join("apt/deb/stable/dists/stable/InRelease");
    let mut inodes = std::collections::BTreeSet::new();
    for _ in 0..3 {
        publish(&m, "deb", "stable", &s);
        let md = fs::metadata(&ir).unwrap();
        assert!(
            md.mtime() <= santa::util::now_unix(),
            "no future Last-Modified source"
        );
        assert!(
            inodes.insert(md.ino()),
            "each generation is a new file object"
        );
    }
}

#[test]
fn signing_key_rotation_applies_to_next_publication() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let k2 = santa::openpgp::SigningKey::generate("rotated", santa::openpgp::KeyProfile::Ed25519)
        .unwrap();
    let p = e
        .cfg
        .paths
        .keys_dir
        .join(format!("{}.key", k2.fingerprint()));
    fs::write(&p, k2.secret_armored().unwrap()).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
    let m = e.open();
    apt_repo(&m, &e);
    let s = snapshot(&m, "deb", "stable");
    let p1 = publish(&m, "deb", "stable", &s);
    assert_eq!(p1["publication"]["signing_key"], e.key.as_str());
    assert!(m.set_signing_key(&admin(), "deb", "00").is_err());
    m.set_signing_key(&admin(), "deb", k2.fingerprint())
        .unwrap();
    let p2 = m
        .publish(
            &admin(),
            "deb",
            "stable",
            PublishKind::Refresh,
            PublishRequest {
                refresh: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(p2["publication"]["signing_key"], k2.fingerprint());
    let mut t = TrustSet::new();
    t.add_certs(k2.public_armored().unwrap().as_bytes())
        .unwrap();
    let ir =
        fs::read_to_string(e.published().join("apt/deb/stable/dists/stable/InRelease")).unwrap();
    t.verify_cleartext(&ir, santa::util::now_unix()).unwrap();
    // Old generation keeps its original signature (exportable with the old key).
    m.export_prepare(&admin(), p1["publication"]["id"].as_str().unwrap())
        .unwrap();
}

#[test]
fn export_excludes_retained_files_of_older_generations() {
    let e = env();
    let m = e.open();
    apt_repo(&m, &e);
    let h10 = import_fixture(&m, "deb/santa-hello_1.0-1_amd64.deb");
    let h11 = import_fixture(&m, "deb/santa-hello_1.1-1_amd64.deb");
    set_draft(&m, "deb", "stable", vec![(&h10, "main")]);
    let s1 = snapshot(&m, "deb", "stable");
    publish(&m, "deb", "stable", &s1);
    set_draft(&m, "deb", "stable", vec![(&h11, "main")]);
    let s2 = snapshot(&m, "deb", "stable");
    let p2 = publish(&m, "deb", "stable", &s2);
    let gname = p2["publication"]["generation"].as_str().unwrap();
    let inv: serde_json::Value = serde_json::from_slice(
        &fs::read(
            e.published()
                .join(".generations/apt/deb/stable")
                .join(gname)
                .join(".santa-inventory.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let retained: Vec<_> = inv["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["retained"] == true)
        .collect();
    assert!(
        retained
            .iter()
            .any(|f| f["path"].as_str().unwrap().contains("santa-hello_1.0-1")),
        "old payload carried for superseded metadata"
    );
    let pid = p2["publication"]["id"].as_str().unwrap();
    m.export_prepare(&admin(), pid).unwrap();
    let (bundle, _) = m.export_file(pid).unwrap();
    let mut ar = tar::Archive::new(fs::File::open(&bundle).unwrap());
    let names: Vec<String> = ar
        .entries()
        .unwrap()
        .map(|x| x.unwrap().path().unwrap().to_string_lossy().to_string())
        .collect();
    assert!(names.iter().any(|n| n.contains("santa-hello_1.1-1")));
    assert!(
        !names.iter().any(|n| n.contains("santa-hello_1.0-1")),
        "export must not contain files that are not part of the publication"
    );
    // The bundle still activates and verifies on its own.
    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    santa::manager::export::activate_bundle(&bundle, recv.path(), &trust, 14, 1 << 26).unwrap();
}
