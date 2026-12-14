//! Property tests for parsing and model invariants.

use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, .. ProptestConfig::default() })]

    #[test]
    fn served_paths_never_escape(s in "(/[A-Za-z0-9._%~+-]{0,12}){0,6}") {
        if let Some(p) = santa::serve::safe_path(&s) {
            prop_assert!(!p.starts_with('/'));
            if !p.is_empty() {
                for seg in p.split('/') {
                    prop_assert!(!seg.is_empty() && !seg.starts_with('.') && !seg.contains('\\') && !seg.contains('\0'));
                }
            }
        }
    }

    #[test]
    fn time_roundtrip(ts in 0i64..4_102_444_800) {
        prop_assert_eq!(santa::util::parse_rfc3339(&santa::util::rfc3339(ts)), Some(ts));
        prop_assert_eq!(santa::util::parse_http_date(&santa::util::http_date(ts)), Some(ts));
    }

    #[test]
    fn percent_roundtrip(s in "\\PC{0,64}") {
        let e = santa::http::percent_encode(&s);
        prop_assert_eq!(santa::http::percent_decode(&e), Some(s));
    }

    #[test]
    fn debian_versions(epoch in proptest::option::of(0u32..100), up in "[0-9][A-Za-z0-9.+~]{0,10}", rev in proptest::option::of("[A-Za-z0-9.+~]{1,6}")) {
        let mut v = String::new();
        if let Some(e) = epoch { v.push_str(&format!("{e}:")); }
        v.push_str(&up);
        if let Some(r) = &rev { v.push('-'); v.push_str(r); }
        prop_assert!(santa::backend::deb::valid_version(&v), "{}", v);
    }

    #[test]
    fn control_stanza_roundtrip(name in "[a-z0-9][a-z0-9+.-]{1,20}", desc in "[ -~]{1,40}", dep in "[a-z0-9][a-z0-9.-]{1,10}") {
        let c = format!("Package: {name}\nVersion: 1.0-1\nArchitecture: all\nMaintainer: m <m@example.invalid>\nDepends: {dep}\nFilename: ../../evil\nDescription: {}\n long\n", desc.trim().replace(':', " "));
        let l = santa::limits::Limits::default();
        if let Ok(ctl) = santa::backend::deb::parse_control(c.as_bytes(), &l) {
            let s = santa::backend::deb::packages_stanza(&ctl, "pool/x.deb", 7, "ab");
            let again = santa::backend::deb::parse_control(s.as_bytes(), &l).unwrap();
            prop_assert_eq!(again.get("Filename"), Some("pool/x.deb"));
            prop_assert_eq!(again.get("Package"), Some(name.as_str()));
            prop_assert_eq!(again.get("Size"), Some("7"));
        }
    }

    #[test]
    fn inventory_parser_total(b in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = santa::manager::publish::Inventory::from_bytes(&b);
        let _ = santa::backend::rpm::Header::parse(&b);
    }

    #[test]
    fn rel_paths_have_no_dot_segments(p in "[A-Za-z0-9._/-]{0,40}") {
        if santa::fsutil::valid_rel_path(&p) {
            prop_assert!(p.split('/').all(|s| s != "." && s != ".." && !s.is_empty()));
            prop_assert!(!p.starts_with('/'));
        }
    }
}
