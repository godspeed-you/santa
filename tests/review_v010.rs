//! Independent review of v0.1.0-rc.1 (docs/INDEPENDENT-REVIEW-V010.md).
//!
//! Adversarial regression tests written by the independent reviewer. Each
//! test asserts the behaviour the specification or Santa's own documentation
//! requires. Tests marked `#[ignore = "R-.."]` reproduce an open review finding
//! and FAIL against the reviewed commit; run them with
//! `cargo test --test review_v010 -- --include-ignored`. Remove the `ignore`
//! attribute when the finding is fixed. Fixtures in `tests/fixtures/review/`
//! were generated independently with GnuPG 2.4.4 (public keys and signatures
//! only; secret keys were discarded).

mod common;

use std::fs;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use common::*;
use santa::manager::Manager;
use santa::manager::publish::{PublishKind, PublishRequest};
use santa::manager::repos::{CreateRepository, MemberRef, PutDraft};
use santa::openpgp::TrustSet;

fn review_fixture(name: &str) -> Vec<u8> {
    fs::read(fixture(&format!("review/{name}"))).unwrap()
}

fn trust_of(name: &str) -> TrustSet {
    let mut t = TrustSet::new();
    t.add_certs(&review_fixture(name)).unwrap();
    t
}

fn now() -> i64 {
    santa::util::now_unix()
}

// ---------------------------------------------------------------------------
// OpenPGP trust policy (S-101; docs/OPERATIONS.md §3)
// ---------------------------------------------------------------------------

/// Control: a revoked certificate must not verify (passes on the reviewed commit).
#[test]
fn revoked_certificate_is_rejected() {
    let t = trust_of("revoked.asc");
    let e = t
        .verify_detached(
            &review_fixture("data.txt"),
            &review_fixture("revoked-sig.asc"),
            now(),
        )
        .unwrap_err();
    assert_eq!(e.code, "revoked_key");
}

/// R-07: docs/OPERATIONS.md §3 states RSA package signatures are verified for
/// keys of at least 2048 bits. A trusted RSA-1024 certificate is accepted.
#[test]
fn rsa_1024_signer_is_rejected() {
    let t = trust_of("rsa1024.asc");
    let r = t.verify_detached(
        &review_fixture("data.txt"),
        &review_fixture("rsa1024-sig.asc"),
        now(),
    );
    assert!(
        r.is_err(),
        "RSA-1024 signature accepted as trusted: {:?}",
        r.ok()
    );
}

/// R-06: a data signature carrying a Signature Expiration Time subpacket
/// (critical, 1 day) must not verify after it expired. The signing key itself
/// never expires.
#[test]
fn expired_data_signature_is_rejected() {
    let t = trust_of("sigexp.asc");
    let data = review_fixture("data.txt");
    let sig = review_fixture("sigexp-sig.asc");
    // Evaluated relative to the signature's creation time rather than the
    // wall clock: the fixture's signature (created 2026-12-14) expires after
    // one day, so "valid today" stopped holding on 2026-12-15 (release
    // preparation; both assertions are unchanged in meaning).
    let created = i64::from(
        santa::openpgp::parse_signatures(&sig).unwrap()[0]
            .created()
            .unwrap()
            .as_secs(),
    );
    // Valid one hour after it was made.
    t.verify_detached(&data, &sig, created + 3600).unwrap();
    // Three days later the signature has expired.
    let r = t.verify_detached(&data, &sig, created + 3 * 86_400);
    assert!(r.is_err(), "expired signature accepted");
    assert_eq!(r.unwrap_err().code, "expired_signature");
}

/// R-05: a primary key whose self-signature does not grant the signing
/// capability (certify-only) must not be accepted as a data signer
/// ("applicable trust purpose", S-101). GnuPG refuses to produce such a
/// signature; it is crafted here with rPGP, which does not check key flags.
#[test]
fn certify_only_primary_key_cannot_sign() {
    use pgp::composed::{
        ArmorOptions, DetachedSignature, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    };
    use pgp::crypto::hash::HashAlgorithm;
    use pgp::types::Password;
    let mut p = SecretKeyParamsBuilder::default();
    p.key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(false)
        .primary_user_id("Certify only <cert@example.invalid>".into());
    let secret = p.build().unwrap().generate(rand::rngs::OsRng).unwrap();
    let public = SignedPublicKey::from(secret.clone());
    let data = b"exact signed bytes\n";
    let sig = DetachedSignature::sign_binary_data(
        rand::rngs::OsRng,
        &secret.primary_key,
        &Password::empty(),
        HashAlgorithm::Sha512,
        &data[..],
    )
    .unwrap()
    .to_armored_string(ArmorOptions::default())
    .unwrap();
    let mut t = TrustSet::new();
    t.add_certs(
        public
            .to_armored_string(ArmorOptions::default())
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    let r = t.verify_detached(data, sig.as_bytes(), now());
    assert!(
        r.is_err(),
        "signature by a certify-only primary key accepted"
    );
}

// ---------------------------------------------------------------------------
// Package-signing trust lifecycle (S-042, S-101, S-100)
// ---------------------------------------------------------------------------

fn rpm_repo(m: &Arc<Manager>, e: &Env) {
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
}

fn put(m: &Arc<Manager>, repo: &str, ch: &str, members: &[&str]) -> santa::error::Result<()> {
    let rev = m.get_draft(repo, ch)?["revision"].as_i64().unwrap();
    m.put_draft(
        &admin(),
        repo,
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

/// R-02: after an operator withdraws a package-signing trust anchor (removes
/// it from `trusted_keys_dir` in response to a compromise and restarts), RPMs
/// that were imported while it was trusted must not be admitted to drafts or
/// publications. The repository's `trusted_keys` cannot be changed through any
/// API, and the stored import-time signer is never re-evaluated.
#[test]
fn withdrawn_package_signing_key_blocks_membership() {
    let e = env();
    let m = e.open();
    rpm_repo(&m, &e);
    let c = import_fixture(&m, "rpm/santa-common-1.0-1.noarch.rpm");
    drop(m);
    // Compromise response: withdraw the Ed25519 package-signing key.
    fs::remove_file(e.cfg.paths.trusted_keys_dir.join("rpm-trusted-ed25519.asc")).unwrap();
    let m = e.open();
    assert!(
        !m.keys().to_string().is_empty(),
        "manager reopened after trust withdrawal"
    );
    let r = put(&m, "el", "stable", &[&c]);
    assert!(
        r.is_err(),
        "artifact signed by a withdrawn package-signing key was admitted to a draft"
    );
}

// ---------------------------------------------------------------------------
// Receiving-side activation (S-062, S-063)
// ---------------------------------------------------------------------------

fn generic_repo(m: &Arc<Manager>, e: &Env) {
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
}

/// Publishes `members` on tools/stable and returns (publication id, bundle path).
fn publish_and_export(m: &Arc<Manager>, members: &[&str]) -> (String, std::path::PathBuf) {
    let rev = m.get_draft("tools", "stable").unwrap()["revision"]
        .as_i64()
        .unwrap();
    m.put_draft(
        &admin(),
        "tools",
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
        .create_snapshot(&admin(), "tools", "stable", None, false)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let p = m
        .publish(
            &admin(),
            "tools",
            "stable",
            PublishKind::Publish,
            PublishRequest {
                snapshot: Some(snap),
                ..Default::default()
            },
        )
        .unwrap();
    let pid = p["publication"]["id"].as_str().unwrap().to_string();
    m.export_prepare(&admin(), &pid).unwrap();
    let (bundle, _) = m.export_file(&pid).unwrap();
    let copy = bundle.with_file_name(format!("{pid}-copy.tar"));
    fs::copy(&bundle, &copy).unwrap();
    (pid, copy)
}

/// Simulates the passage of time on a receiving host: sets the mtime of a
/// generation tree (files first, then directories) `days` into the past.
fn backdate_tree(dir: &std::path::Path, days: u64) {
    use std::os::unix::fs::PermissionsExt;
    let t = SystemTime::now() - Duration::from_secs(days * 86_400);
    let mut dirs = vec![dir.to_path_buf()];
    let mut i = 0;
    while i < dirs.len() {
        for en in fs::read_dir(&dirs[i]).unwrap() {
            let p = en.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
            } else {
                // Activated files are 0444; the test owner may restore write
                // permission temporarily to set the timestamp.
                let mode = fs::metadata(&p).unwrap().permissions().mode();
                fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(&p)
                    .unwrap()
                    .set_modified(t)
                    .unwrap();
                fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
            }
        }
        i += 1;
    }
    for d in dirs.iter().rev() {
        fs::File::open(d).unwrap().set_modified(t).unwrap();
    }
}

fn active_generation(root: &std::path::Path) -> std::path::PathBuf {
    fs::canonicalize(root.join("generic/tools/stable")).unwrap()
}

/// R-01: S-062 requires superseded publications and their referenced paths to
/// be retained for at least 14 days *after supersession* (S-061: by-hash and
/// payload paths stay reachable through the mutable channel URL). On the
/// receiving side, retention is computed from the generation directory's
/// creation mtime, so a generation that was active for more than
/// `--retain-days` is deleted (and its immutable paths are not carried over)
/// at the very moment it is superseded.
#[test]
fn activation_retains_superseded_generation_after_switch() {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e);
    let a = import_bytes(&m, b"artifact one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"artifact two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let (_, bundle_a) = publish_and_export(&m, &[&a]);
    let (_, bundle_b) = publish_and_export(&m, &[&b]);
    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    let ra =
        santa::manager::export::activate_bundle(&bundle_a, &root, &trust, 14, 1 << 26).unwrap();
    let gen_a = root
        .join(".generations/generic/tools/stable")
        .join(ra["generation"].as_str().unwrap());
    let a_hex = a.strip_prefix("sha256:").unwrap();
    let a_path = format!("files/sha256/{a_hex}/tool-1.bin");
    assert!(root.join("generic/tools/stable").join(&a_path).is_file());
    // Generation A has been the active publication for 20 days.
    backdate_tree(&gen_a, 20);
    santa::manager::export::activate_bundle(&bundle_b, &root, &trust, 14, 1 << 26).unwrap();
    // A was superseded just now: it must still be retained, and its immutable
    // payload path must stay reachable through the channel URL.
    assert!(
        gen_a.is_dir(),
        "superseded generation deleted at supersession"
    );
    assert!(
        root.join("generic/tools/stable").join(&a_path).is_file(),
        "immutable path of the just-superseded publication is no longer reachable"
    );
}

/// R-08: activation accepts any validly signed bundle, including one older
/// than the generation currently active on the receiving host (rollback of a
/// disconnected mirror by whoever controls the transfer medium).
#[test]
fn activation_rejects_older_publication_than_active() {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e);
    let a = import_bytes(&m, b"artifact one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"artifact two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let (_, bundle_a) = publish_and_export(&m, &[&a]);
    let (_, bundle_b) = publish_and_export(&m, &[&b]);
    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    santa::manager::export::activate_bundle(&bundle_b, &root, &trust, 14, 1 << 26).unwrap();
    // One day later (avoids R-09), the transfer medium delivers the older bundle A.
    backdate_tree(&active_generation(&root), 1);
    let r = santa::manager::export::activate_bundle(&bundle_a, &root, &trust, 14, 1 << 26);
    assert!(
        r.is_err(),
        "older revision activated over a newer one without explicit operator override: {:?}",
        r.ok()
    );
}

/// R-09: activating a second bundle for the same channel within the same
/// second as (or with an mtime not newer than) the active generation fails
/// with `io_error: open: permission denied`, because `monotonic_mtime` opens
/// the freshly staged 0444 file for writing. Root bypasses the check, so the
/// defect only affects the documented unprivileged operation.
#[test]
fn successive_activations_succeed() {
    let e = env();
    let m = e.open();
    generic_repo(&m, &e);
    let a = import_bytes(&m, b"artifact one", generic_req("tool", "1", "tool-1.bin"))
        .unwrap()
        .0
        .sha256;
    let b = import_bytes(&m, b"artifact two", generic_req("tool", "2", "tool-2.bin"))
        .unwrap()
        .0
        .sha256;
    let (_, bundle_a) = publish_and_export(&m, &[&a]);
    let (_, bundle_b) = publish_and_export(&m, &[&b]);
    let mut trust = TrustSet::new();
    trust.add_certs(e.key_public.as_bytes()).unwrap();
    let recv = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(recv.path()).unwrap();
    santa::manager::export::activate_bundle(&bundle_a, &root, &trust, 14, 1 << 26).unwrap();
    let r = santa::manager::export::activate_bundle(&bundle_b, &root, &trust, 14, 1 << 26);
    assert!(r.is_ok(), "second activation failed: {:?}", r.err());
}
