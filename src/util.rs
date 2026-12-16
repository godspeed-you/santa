//! Small self-contained helpers: hex, SHA-256 digests, UTC time formatting,
//! identifiers and name validation.

use std::fmt;
use std::io::{self, Read, Write};

use sha2::{Digest as _, Sha256};

use crate::error::{Error, Result};

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Lower-case hexadecimal encoding.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// Strict lower/upper-case hexadecimal decoding.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    s.as_bytes()
        .chunks(2)
        .map(|p| Some((val(p[0])? << 4) | val(p[1])?))
        .collect()
}

/// A SHA-256 digest identifying immutable bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha256Digest(pub [u8; 32]);

impl Sha256Digest {
    pub fn of(data: &[u8]) -> Self {
        Sha256Digest(Sha256::digest(data).into())
    }

    /// Parse `sha256:<64 lower hex>` or a bare 64-character lower-case hex string.
    pub fn parse(s: &str) -> Result<Self> {
        let h = s.strip_prefix("sha256:").unwrap_or(s);
        if h.len() != 64 || !h.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(Error::invalid(
                "invalid_digest",
                "digest must be sha256:<64 lower-case hex characters>",
            ));
        }
        let v = unhex(h).ok_or_else(|| Error::invalid("invalid_digest", "invalid hex digest"))?;
        let mut a = [0u8; 32];
        a.copy_from_slice(&v);
        Ok(Sha256Digest(a))
    }

    pub fn hex(&self) -> String {
        hex(&self.0)
    }

    /// `sha256:<hex>` form used in the API.
    pub fn prefixed(&self) -> String {
        format!("sha256:{}", self.hex())
    }
}

impl fmt::Debug for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha256:{}", self.hex())
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

/// Streams a reader to completion and returns its SHA-256 digest and length.
pub fn sha256_reader<R: Read>(mut r: R) -> io::Result<(Sha256Digest, u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n: u64 = 0;
    loop {
        let k = r.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n = n
            .checked_add(k as u64)
            .ok_or_else(|| io::Error::other("length overflow"))?;
    }
    Ok((Sha256Digest(h.finalize().into()), n))
}

/// A writer that hashes and counts everything passing through it.
pub struct HashingWriter<W: Write> {
    inner: W,
    hasher: Sha256,
    len: u64,
}

impl<W: Write> HashingWriter<W> {
    pub fn new(inner: W) -> Self {
        HashingWriter {
            inner,
            hasher: Sha256::new(),
            len: 0,
        }
    }
    pub fn finish(self) -> (W, Sha256Digest, u64) {
        (
            self.inner,
            Sha256Digest(self.hasher.finalize().into()),
            self.len,
        )
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.len = self
            .len
            .checked_add(n as u64)
            .ok_or_else(|| io::Error::other("length overflow"))?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A reader adapter that fails once more than `limit` bytes have been read.
/// Used to bound decompression output (decompression bombs) and metadata reads.
pub struct LimitedReader<R: Read> {
    inner: R,
    remaining: u64,
    what: &'static str,
}

impl<R: Read> LimitedReader<R> {
    pub fn new(inner: R, limit: u64, what: &'static str) -> Self {
        LimitedReader {
            inner,
            remaining: limit,
            what,
        }
    }
}

impl<R: Read> Read for LimitedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            // Probe whether more data exists; if so, the limit is exceeded.
            let mut probe = [0u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} exceeds configured size limit", self.what),
                )),
            };
        }
        let max = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..max])?;
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// Seconds since the Unix epoch (UTC).
pub fn now_unix() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

const WDAY: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MON: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

struct Parts {
    y: i64,
    mo: u32,
    d: u32,
    h: i64,
    mi: i64,
    s: i64,
    wd: usize,
}

fn parts(ts: i64) -> Parts {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    Parts {
        y,
        mo,
        d,
        h: secs / 3600,
        mi: (secs % 3600) / 60,
        s: secs % 60,
        wd: days.rem_euclid(7) as usize,
    }
}

/// RFC 2822 date in UTC as used by APT `Release` files, e.g.
/// `Mon, 14 Dec 2026 12:00:00 UTC`.
pub fn rfc2822_utc(ts: i64) -> String {
    let p = parts(ts);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} UTC",
        WDAY[p.wd],
        p.d,
        MON[(p.mo - 1) as usize],
        p.y,
        p.h,
        p.mi,
        p.s
    )
}

/// IMF-fixdate for HTTP headers, e.g. `Mon, 14 Dec 2026 12:00:00 GMT`.
pub fn http_date(ts: i64) -> String {
    let p = parts(ts);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WDAY[p.wd],
        p.d,
        MON[(p.mo - 1) as usize],
        p.y,
        p.h,
        p.mi,
        p.s
    )
}

/// Parses an IMF-fixdate (the only HTTP date form Santa generates). Other forms
/// return `None`, which callers treat as "no condition".
pub fn parse_http_date(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    // ASCII first: byte offsets below must be character boundaries (found
    // by the http_validators fuzz target; header values reach this only
    // through to_str(), which already rejects non-ASCII).
    if b.len() != 29 || !s.is_ascii() || &s[25..] != " GMT" || &s[3..5] != ", " {
        return None;
    }
    let d: u32 = s.get(5..7)?.parse().ok()?;
    let mo = MON.iter().position(|m| *m == s.get(8..11).unwrap_or(""))? as u32 + 1;
    let y: i64 = s.get(12..16)?.parse().ok()?;
    let h: i64 = s.get(17..19)?.parse().ok()?;
    let mi: i64 = s.get(20..22)?.parse().ok()?;
    let sec: i64 = s.get(23..25)?.parse().ok()?;
    if !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// RFC 3339 UTC timestamp, e.g. `2026-12-14T12:00:00Z`.
pub fn rfc3339(ts: i64) -> String {
    let p = parts(ts);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        p.y, p.mo, p.d, p.h, p.mi, p.s
    )
}

/// Parses `YYYY-MM-DDTHH:MM:SSZ` exactly (the form Santa emits).
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        if !t.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        t.parse().ok()
    };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    Some(days_from_civil(y, mo as u32, d as u32) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// Random identifier with a type prefix, e.g. `pub-3f9a…` (128 random bits).
pub fn new_id(prefix: &str) -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    format!("{prefix}-{}", hex(&b))
}

/// Validates a resource name (repository, channel): 1–63 chars of
/// `[a-z0-9][a-z0-9-]*`, no trailing hyphen.
pub fn validate_name(kind: &str, s: &str) -> Result<()> {
    let ok = !s.is_empty()
        && s.len() <= 63
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && !s.ends_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(
            "invalid_name",
            format!("{kind} name must match [a-z0-9][a-z0-9-]{{0,62}} without trailing '-'"),
        ))
    }
}

/// Reduces a package-derived string to a URL- and filesystem-safe file name
/// component. The result never contains `/`, never starts with `.`, and is
/// bounded in length. It is display-only; uniqueness comes from the digest
/// directory that contains it.
pub fn safe_file_component(s: &str, max: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '~') {
                c
            } else {
                '_'
            }
        })
        .take(max)
        .collect();
    while out.starts_with('.') {
        out.replace_range(0..1, "_");
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let b = [0u8, 1, 0xab, 0xff];
        assert_eq!(hex(&b), "0001abff");
        assert_eq!(unhex("0001abff").unwrap(), b);
        assert!(unhex("0g").is_none());
        assert!(unhex("abc").is_none());
    }

    #[test]
    fn digest_parse() {
        let d = Sha256Digest::of(b"abc");
        assert_eq!(
            d.hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(Sha256Digest::parse(&d.prefixed()).unwrap(), d);
        assert!(
            Sha256Digest::parse(
                "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
            )
            .is_err()
        );
        assert!(Sha256Digest::parse("sha256:../../etc/passwd").is_err());
        assert!(Sha256Digest::parse("").is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(rfc2822_utc(0), "Thu, 01 Jan 1970 00:00:00 UTC");
        assert_eq!(http_date(1_797_249_600), "Mon, 14 Dec 2026 12:00:00 GMT");
        assert_eq!(
            parse_http_date("Mon, 14 Dec 2026 12:00:00 GMT"),
            Some(1_797_249_600)
        );
        assert_eq!(rfc3339(1_797_249_600), "2026-12-14T12:00:00Z");
        assert_eq!(parse_rfc3339("2026-12-14T12:00:00Z"), Some(1_797_249_600));
        assert_eq!(parse_rfc3339("2026-13-14T12:00:00Z"), None);
        for ts in [0i64, 951_782_400, 1_709_164_800, 4_102_444_799] {
            assert_eq!(parse_http_date(&http_date(ts)), Some(ts));
            // Non-ASCII input of the right byte length must not panic.
            assert_eq!(
                parse_http_date("Mon, 14 Dec 2026 12:00:00 GMT\u{e9}"[2..].trim()),
                None
            );
            assert_eq!(parse_http_date("Mon, 14 Dec 2026 12:00:0\u{e9}GMT"), None);
            assert_eq!(
                parse_http_date(
                    "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}a"
                ),
                None
            );
            assert_eq!(parse_rfc3339(&rfc3339(ts)), Some(ts));
        }
    }

    #[test]
    fn names() {
        assert!(validate_name("repository", "debian-12").is_ok());
        for bad in ["", "-a", "a-", "A", "a_b", "a/b", "..", &"a".repeat(64)] {
            assert!(validate_name("repository", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn safe_component() {
        assert_eq!(safe_file_component("../etc/passwd", 64), "_._etc_passwd");
        assert_eq!(safe_file_component("a b:c", 64), "a_b_c");
        assert_eq!(safe_file_component("", 64), "_");
    }

    #[test]
    fn limited_reader() {
        let data = [7u8; 100];
        let mut r = LimitedReader::new(&data[..], 100, "x");
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 100);
        let mut r = LimitedReader::new(&data[..], 99, "x");
        let mut out = Vec::new();
        assert!(r.read_to_end(&mut out).is_err());
    }
}
