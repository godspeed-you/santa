#![no_main]
// Trust material lifecycle (rc.3, review N-01): certificate parsing and
// merging of several copies, revocation extraction, re-application of
// recorded revocation packets, and per-key current-trust evaluation.
// Invariants: merging only adds (a revocation present in either copy is
// present afterwards), and applying records never panics.
use libfuzzer_sys::fuzz_target;
use santa::openpgp::{RevocationRecord, SignerIdentity, TrustSet};

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 {
        return;
    }
    let split = (data[0] as usize * data.len() / 256).min(data.len());
    let (a, b) = data[1..].split_at(split.saturating_sub(1).min(data.len() - 1));
    let mut t = TrustSet::new();
    let _ = t.add_certs(a);
    let before = t.revocations().len();
    let _ = t.add_certs(b);
    let revs = t.revocations();
    assert!(revs.len() >= before, "merging dropped a revocation");
    let fprs = t.fingerprints();
    for f in &fprs {
        for k in [f.clone(), "00".repeat(20)] {
            let id = SignerIdentity {
                primary: f.clone(),
                key: k,
                signature_created: None,
            };
            let _ = t.check_current_key(&id, 1_800_000_000);
        }
        let _ = t.apply_revocation(&RevocationRecord {
            primary: f.clone(),
            key: f.clone(),
            packet: b.to_vec(),
        });
    }
    for r in revs {
        let _ = t.apply_revocation(&r);
    }
});
