#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;
static TRUST: OnceLock<santa::openpgp::TrustSet> = OnceLock::new();
fuzz_target!(|data: &[u8]| {
    let t = TRUST.get_or_init(|| {
        let mut t = santa::openpgp::TrustSet::new();
        let _ = t.add_certs(include_bytes!(
            "../../tests/fixtures/keys/rpm-trusted-ed25519.asc"
        ));
        t
    });
    let l = santa::limits::Limits {
        max_metadata_bytes: 1 << 20,
        ..Default::default()
    };
    let _ = santa::backend::rpm::parse_and_verify(
        &mut std::io::Cursor::new(data),
        data.len() as u64,
        &l,
        t,
        1_800_000_000,
    );
    let _ = santa::backend::rpm::Header::parse(data);
});
