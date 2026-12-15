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
