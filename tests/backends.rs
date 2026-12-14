//! Backend parsing/verification against fixtures produced by independent
//! reference tools (dpkg-deb, rpmbuild, rpmsign; see tests/fixtures).

use std::io::Cursor;
use std::path::PathBuf;

use santa::backend::{deb, rpm};
use santa::limits::Limits;
use santa::openpgp::TrustSet;

fn fixture(p: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(p);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn trusted() -> TrustSet {
    let mut t = TrustSet::new();
    for k in [
        "rpm-trusted-ed25519.asc",
        "rpm-trusted-rsa.asc",
        "rpm-trusted-rpm6.asc",
    ] {
        t.add_certs(&fixture(&format!("keys/{k}"))).unwrap();
    }
    t
}

fn parse_rpm(b: &[u8], t: &TrustSet) -> santa::error::Result<rpm::RpmInfo> {
    rpm::parse_and_verify(
        &mut Cursor::new(b),
        b.len() as u64,
        &Limits::default(),
        t,
        santa::util::now_unix(),
    )
}

fn parse_deb(b: &[u8]) -> santa::error::Result<deb::DebInfo> {
    deb::parse(&mut Cursor::new(b), b.len() as u64, &Limits::default())
}

#[test]
fn deb_fixtures_parse_all_compressions() {
    for (f, cc) in [
        ("deb/santa-gz_1.0-1_amd64.deb", deb::Compression::Gzip),
        ("deb/santa-zst_1.0-1_amd64.deb", deb::Compression::Zstd),
        ("deb/santa-plain_1.0-1_amd64.deb", deb::Compression::None),
        ("deb/santa-hello_1.0-1_amd64.deb", deb::Compression::Xz),
    ] {
        let i = parse_deb(&fixture(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert_eq!(i.control_compression, cc, "{f}");
        assert_eq!(i.data_compression, cc, "{f}");
    }
    let h = parse_deb(&fixture("deb/santa-hello_1.0-1_amd64.deb")).unwrap();
    assert_eq!(
        (
            h.package.as_str(),
            h.version.as_str(),
            h.architecture.as_str()
        ),
        ("santa-hello", "1.0-1", "amd64")
    );
    assert_eq!(h.maintainer_scripts, vec!["postinst".to_string()]);
    assert_eq!(h.control.get("Breaks"), Some("santa-old (<< 0.5)"));
    let e = parse_deb(&fixture("deb/santa-epoch_0.9-1_all.deb")).unwrap();
    assert_eq!(e.version, "1:0.9-1");
    assert_eq!(e.architecture, "all");
    let h11 = parse_deb(&fixture("deb/santa-hello_1.1-1_amd64.deb")).unwrap();
    assert_eq!(
        h11.control.get("Depends"),
        Some("santa-common (>= 1.0),\n santa-common (<< 3.0)")
    );
}

#[test]
fn deb_rejects_truncation_and_trailing_garbage() {
    let b = fixture("deb/santa-gz_1.0-1_amd64.deb");
    for cut in [10, 70, b.len() / 2, b.len() - 1] {
        assert!(parse_deb(&b[..cut]).is_err(), "cut at {cut}");
    }
    let mut g = b.clone();
    g.extend_from_slice(b"garbage");
    assert!(parse_deb(&g).is_err());
}

#[test]
fn deb_rejects_compression_bomb_by_limit() {
    let b = fixture("deb/santa-hello_1.0-1_amd64.deb");
    // Smaller than the decompressed control tar.
    let l = Limits {
        max_metadata_bytes: 64,
        ..Limits::default()
    };
    assert!(deb::parse(&mut Cursor::new(&b), b.len() as u64, &l).is_err());
}

#[test]
fn rpm_trusted_fixtures_verify() {
    let t = trusted();
    let fprs = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/keys/FINGERPRINTS"),
    )
    .unwrap();
    let fpr = |n: &str| {
        fprs.lines()
            .find(|l| l.starts_with(n))
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .to_string()
    };
    for (f, signer) in [
        ("rpm/santa-common-1.0-1.noarch.rpm", fpr("trusted-ed25519")),
        ("rpm/santa-hello-1.0-1.x86_64.rpm", fpr("trusted-ed25519")),
        ("rpm/santa-hello-1.1-1.aarch64.rpm", fpr("trusted-ed25519")),
        ("rpm/santa-epoch-0.9-1.noarch.rpm", fpr("trusted-ed25519")),
        ("rpm/santa-rsa-1.0-1.noarch.rpm", fpr("trusted-rsa")),
        ("rpm/santa-rpm6-1.0-1.noarch.rpm", fpr("trusted-rpm6")),
    ] {
        let i = parse_rpm(&fixture(f), &t).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert_eq!(i.signer, signer, "{f}");
    }
    let h = parse_rpm(&fixture("rpm/santa-hello-1.1-1.x86_64.rpm"), &t).unwrap();
    assert_eq!(h.nevra(), "santa-hello-1.1-1.x86_64");
    assert!(
        h.requires
            .iter()
            .any(|d| d.name == "(santa-common >= 1.0 with santa-common < 3.0)")
    );
    assert!(
        h.requires
            .iter()
            .any(|d| d.name == "/usr/share/santa-common/version")
    );
    assert!(
        h.files
            .iter()
            .any(|f| f.path == "/usr/bin/santa-hello" && f.kind == "file")
    );
    assert!(
        h.files
            .iter()
            .any(|f| f.path == "/usr/share/santa-hello" && f.kind == "dir")
    );
    assert_eq!(h.changelogs.len(), 1);
    let e = parse_rpm(&fixture("rpm/santa-epoch-0.9-1.noarch.rpm"), &t).unwrap();
    assert_eq!((e.epoch, e.arch.as_str()), (1, "noarch"));
}

#[test]
fn rpm_rejects_untrusted_unsigned_and_wrong_trust() {
    let t = trusted();
    let e = parse_rpm(&fixture("rpm/santa-untrusted-1.0-1.noarch.rpm"), &t).unwrap_err();
    assert_eq!(e.code, "untrusted_signer");
    let e = parse_rpm(&fixture("rpm/santa-unsigned-1.0-1.noarch.rpm"), &t).unwrap_err();
    assert_eq!(e.code, "unsigned_package");
    // A valid signature from a key that is not in this repository's trust set.
    let mut only_rsa = TrustSet::new();
    only_rsa
        .add_certs(&fixture("keys/rpm-trusted-rsa.asc"))
        .unwrap();
    let e = parse_rpm(&fixture("rpm/santa-common-1.0-1.noarch.rpm"), &only_rsa).unwrap_err();
    assert_eq!(e.code, "untrusted_signer");
    // Empty trust set.
    let e = parse_rpm(
        &fixture("rpm/santa-common-1.0-1.noarch.rpm"),
        &TrustSet::new(),
    )
    .unwrap_err();
    assert_eq!(e.code, "untrusted_signer");
}

#[test]
fn rpm_rejects_payload_tamper() {
    let t = trusted();
    let mut b = fixture("rpm/santa-hello-1.0-1.x86_64.rpm");
    let i = parse_rpm(&b, &t).unwrap();
    // Flip a byte in the (compressed) payload, after the main header.
    let pos = i.header_end as usize + 20;
    b[pos] ^= 0x01;
    assert_eq!(
        parse_rpm(&b, &t).unwrap_err().code,
        "payload_digest_mismatch"
    );
    // Truncated payload.
    let b = fixture("rpm/santa-hello-1.0-1.x86_64.rpm");
    let e = parse_rpm(&b[..b.len() - 1], &t).unwrap_err();
    assert_eq!(e.code, "payload_digest_mismatch");
    // Appended payload bytes.
    let mut b = fixture("rpm/santa-hello-1.0-1.x86_64.rpm");
    b.push(0);
    assert!(parse_rpm(&b, &t).is_err());
}

#[test]
fn rpm_rejects_header_tamper_even_with_recomputed_digest() {
    let t = trusted();
    let orig = fixture("rpm/santa-common-1.0-1.noarch.rpm");
    let i = parse_rpm(&orig, &t).unwrap();
    let (hs, he) = (i.header_start as usize, i.header_end as usize);
    // Change one byte of a header string ("Santa test fixture" summary text).
    let mut b = orig.clone();
    let off = hs + b[hs..he].windows(5).position(|w| w == b"Santa").unwrap();
    b[off] = b'X';
    assert_eq!(
        parse_rpm(&b, &t).unwrap_err().code,
        "header_digest_mismatch"
    );
    // An attacker who also rewrites the unsigned SHA-256 digest tag still
    // fails the signature check.
    let new_digest = santa::util::Sha256Digest::of(&b[hs..he]).hex();
    let old_digest = santa::util::Sha256Digest::of(&orig[hs..he]).hex();
    let sig_area = &mut b[96..hs];
    let p = sig_area
        .windows(64)
        .position(|w| w == old_digest.as_bytes())
        .expect("digest tag present");
    sig_area[p..p + 64].copy_from_slice(new_digest.as_bytes());
    assert_eq!(parse_rpm(&b, &t).unwrap_err().code, "bad_signature");
}

#[test]
fn rpm_rejects_truncations_without_panicking() {
    let t = trusted();
    let b = fixture("rpm/santa-common-1.0-1.noarch.rpm");
    for cut in (0..b.len()).step_by(97) {
        assert!(parse_rpm(&b[..cut], &t).is_err());
    }
}
