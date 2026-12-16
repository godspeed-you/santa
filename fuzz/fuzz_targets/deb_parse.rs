#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let l = santa::limits::Limits {
        max_metadata_bytes: 1 << 20,
        ..Default::default()
    };
    let _ = santa::backend::deb::parse(&mut std::io::Cursor::new(data), data.len() as u64, &l);
});
