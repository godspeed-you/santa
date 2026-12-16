#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;
static TRUST: OnceLock<santa::openpgp::TrustSet> = OnceLock::new();
fuzz_target!(|data: &[u8]| {
    if let Ok(inv) = santa::manager::publish::Inventory::from_bytes(data) {
        for f in &inv.files {
            assert!(santa::fsutil::valid_rel_path(&f.path));
            assert!(!f.path.split('/').any(|s| s.starts_with('.')));
        }
    }
    let _ = serde_json::from_slice::<santa::backend::generic::Manifest>(data);
    let _ = santa::openpgp::parse_signatures(data);
    let mut t = santa::openpgp::TrustSet::new();
    let _ = t.add_certs(data);
    // Verification policy (signature type, expiry, key strength, key flags)
    // against fixed trusted certificates of several algorithms.
    let trust = TRUST.get_or_init(|| {
        let mut t = santa::openpgp::TrustSet::new();
        for k in [
            &include_bytes!("../../tests/fixtures/keys/rpm-trusted-ed25519.asc")[..],
            &include_bytes!("../../tests/fixtures/keys/rpm-trusted-rsa.asc")[..],
            &include_bytes!("../../tests/fixtures/review/rsa1024.asc")[..],
            &include_bytes!("../../tests/fixtures/review/sigexp.asc")[..],
        ] {
            let _ = t.add_certs(k);
        }
        t
    });
    let _ = trust.verify_detached(
        include_bytes!("../../tests/fixtures/review/data.txt"),
        data,
        1_800_000_000,
    );
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = trust.verify_cleartext(s, 1_800_000_000);
    }
});
