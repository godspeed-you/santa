#![no_main]
//! Reaches the code behind signature verification: RPM metadata extraction,
//! XML validation and RPM-MD generation, plus DEB control re-emission into
//! APT indexes. Uses the fuzzing-only unverified entry point.
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let l = santa::limits::Limits {
        max_metadata_bytes: 1 << 20,
        ..Default::default()
    };
    if let Ok(info) = santa::backend::rpm::parse_unverified_for_fuzzing(
        &mut std::io::Cursor::new(data),
        data.len() as u64,
        &l,
    ) {
        let m = santa::backend::rpmmd::RpmMember {
            info: &info,
            sha256: santa::util::Sha256Digest::of(data),
            size: data.len() as u64,
            location: "packages/x.rpm".into(),
        };
        let (files, repomd) = santa::backend::rpmmd::build(std::slice::from_ref(&m), 1, 0);
        assert!(!files.is_empty() && !repomd.is_empty());
    }
    if let Ok(d) =
        santa::backend::deb::parse(&mut std::io::Cursor::new(data), data.len() as u64, &l)
    {
        let s = santa::backend::apt::AptSettings {
            origin: "o".into(),
            label: "l".into(),
            suite: "s".into(),
            codename: "s".into(),
            components: vec!["main".into()],
            architectures: vec!["amd64".into()],
            valid_days: 7,
        };
        let m = santa::backend::apt::AptMember {
            component: "main",
            info: &d,
            sha256: santa::util::Sha256Digest::of(data),
            size: data.len() as u64,
            filename: "pool/x.deb".into(),
        };
        let _ = santa::backend::apt::build(&s, std::slice::from_ref(&m), 0);
    }
});
