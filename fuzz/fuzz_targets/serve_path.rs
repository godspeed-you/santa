#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Some(p) = santa::serve::safe_path(s) {
            // Invariants: relative, no dot segments, no empty segments, no backslash/NUL.
            assert!(!p.starts_with('/'));
            for seg in p.split('/') {
                if p.is_empty() {
                    break;
                }
                assert!(!seg.is_empty() && !seg.starts_with('.'), "{s:?} -> {p:?}");
            }
            assert!(!p.contains('\\') && !p.contains('\0'));
        }
        let _ = santa::http::parse_query(Some(s));
        let _ = santa::fsutil::valid_rel_path(s);
    }
});
