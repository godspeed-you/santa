#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let l = santa::limits::Limits::default();
    if let Ok(c) = santa::backend::deb::parse_control(data, &l) {
        let s = santa::backend::deb::packages_stanza(&c, "pool/x.deb", 1, "00");
        // Re-parsing the emitted stanza must succeed (no injection of fields/paragraphs).
        let again = santa::backend::deb::parse_control(s.as_bytes(), &l)
            .expect("emitted stanza must parse");
        assert_eq!(again.get("Package"), c.get("Package"));
        assert_eq!(again.get("Filename"), Some("pool/x.deb"));
    }
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = santa::backend::deb::valid_version(s);
    }
});
