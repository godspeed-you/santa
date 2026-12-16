#![no_main]
// RP-01 (v0.1.1): the digest grammar accepted by `santa artifact show` and
// the API: exactly 64 lower-case hex characters, optionally "sha256:"-prefixed.
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(d) = santa::util::Sha256Digest::parse(s) {
            let h = s.strip_prefix("sha256:").unwrap_or(s);
            assert_eq!(h.len(), 64);
            assert!(
                h.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            );
            assert_eq!(d.hex(), h);
            assert_eq!(santa::util::Sha256Digest::parse(&d.prefixed()).unwrap(), d);
        }
    }
});
