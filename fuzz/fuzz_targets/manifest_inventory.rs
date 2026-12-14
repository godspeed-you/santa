#![no_main]
use libfuzzer_sys::fuzz_target;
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
});
