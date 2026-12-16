#![no_main]
// RP-03 (v0.1.1): conditional-request evaluation of `santa serve` with
// arbitrary validator header values, file stamps and response times.
use libfuzzer_sys::fuzz_target;
use santa::serve::{FileStamp, if_range_matches, not_modified, validators};
fuzz_target!(|data: &[u8]| {
    if data.len() < 33 {
        return;
    }
    let n = |i: usize| i64::from_le_bytes(data[i..i + 8].try_into().unwrap());
    let stamp = FileStamp {
        ino: n(0) as u64,
        len: n(8) as u64 >> 1,
        mtime: n(16) >> 16,
        mtime_nsec: (n(24) & 0x3fff_ffff).abs(),
    };
    let immutable = data[32] & 1 == 1;
    let now = (n(16) >> 16).wrapping_add(i64::from(data[32] as i8));
    let v = validators(&stamp, immutable, now);
    // Last-Modified only for immutable paths and never later than Date.
    assert_eq!(v.last_modified.is_some(), immutable);
    if let Some(lm) = v.last_modified {
        assert!(lm <= now);
    }
    let rest = String::from_utf8_lossy(&data[33..]);
    let mut parts = rest.splitn(3, '\n');
    let (a, b, c) = (parts.next(), parts.next(), parts.next());
    // Mutable entrypoints are never validated by a date alone.
    if !immutable {
        assert!(!not_modified(&v, None, b));
    }
    // If-None-Match decides alone when present.
    if let Some(a) = a {
        assert_eq!(
            not_modified(&v, Some(a), b),
            not_modified(&v, Some(a), None)
        );
    }
    let _ = c.map(|c| if_range_matches(&v, c));
    assert!(not_modified(&v, Some(&v.etag), b));
    assert!(if_range_matches(&v, &v.etag));
});
