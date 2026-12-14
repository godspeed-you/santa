//! Bounded Debian binary package (`.deb`) parser.
//!
//! Only the `ar` container structure, the `debian-binary` version, the
//! control archive and the data archive *header* are inspected. The data
//! payload is never decompressed or extracted, and maintainer scripts are
//! recorded as present but never executed.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Error, Result};
use crate::limits::Limits;

/// Compression of an archive member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Compression {
    None,
    Gzip,
    Xz,
    Zstd,
}

impl Compression {
    fn from_suffix(s: &str) -> Option<Self> {
        match s {
            "" => Some(Compression::None),
            ".gz" => Some(Compression::Gzip),
            ".xz" => Some(Compression::Xz),
            ".zst" => Some(Compression::Zstd),
            _ => None,
        }
    }
    fn magic_ok(self, head: &[u8]) -> bool {
        match self {
            Compression::Gzip => head.starts_with(&[0x1f, 0x8b]),
            Compression::Xz => head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]),
            Compression::Zstd => head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]),
            // An uncompressed tar member: ustar magic at offset 257 when long enough.
            Compression::None => head.len() < 263 || &head[257..262] == b"ustar",
        }
    }
}

/// One field of a deb822 paragraph. `value` holds the first-line text
/// (trimmed) followed by any continuation lines (each starting with
/// whitespace), joined with `\n`, exactly as they will be re-emitted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
}

/// A validated single deb822 control paragraph, in original field order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Control {
    pub fields: Vec<Field>,
}

impl Control {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map(|f| f.value.as_str())
    }
}

/// Validated information extracted from a `.deb`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DebInfo {
    pub package: String,
    pub version: String,
    pub architecture: String,
    pub control: Control,
    pub control_compression: Compression,
    pub data_compression: Compression,
    /// Maintainer scripts present in the control archive (recorded, never run).
    pub maintainer_scripts: Vec<String>,
}

const AR_MAGIC: &[u8; 8] = b"!<arch>\n";

/// Fields that Santa computes from the stored object and therefore drops from
/// the supplied control data (S-031).
const COMPUTED_FIELDS: &[&str] = &[
    "Filename",
    "Size",
    "MD5sum",
    "SHA1",
    "SHA256",
    "SHA512",
    "Description-md5",
];

struct Member {
    name: String,
    offset: u64,
    size: u64,
}

fn bad(msg: impl Into<String>) -> Error {
    Error::invalid("invalid_deb", msg)
}

fn read_members<R: Read + Seek>(r: &mut R, total: u64) -> Result<Vec<Member>> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)
        .map_err(|_| bad("file too short for an ar archive"))?;
    if &magic != AR_MAGIC {
        return Err(bad("not an ar archive"));
    }
    let mut pos: u64 = 8;
    let mut members = Vec::new();
    while pos < total {
        if members.len() >= 16 {
            return Err(bad("too many ar members"));
        }
        let mut hdr = [0u8; 60];
        r.read_exact(&mut hdr)
            .map_err(|_| bad("truncated ar member header"))?;
        if &hdr[58..60] != b"`\n" {
            return Err(bad("invalid ar member header"));
        }
        let raw_name =
            std::str::from_utf8(&hdr[0..16]).map_err(|_| bad("invalid ar member name"))?;
        let name = raw_name
            .trim_end_matches(' ')
            .trim_end_matches('/')
            .to_string();
        let size_s =
            std::str::from_utf8(&hdr[48..58]).map_err(|_| bad("invalid ar member size"))?;
        let size_s = size_s.trim_end_matches(' ');
        if size_s.is_empty() || !size_s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad("invalid ar member size"));
        }
        let size: u64 = size_s.parse().map_err(|_| bad("invalid ar member size"))?;
        let offset = pos.checked_add(60).ok_or_else(|| bad("size overflow"))?;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| bad("size overflow"))?;
        if end > total {
            return Err(bad("ar member extends beyond end of file"));
        }
        let padded = end
            .checked_add(size % 2)
            .ok_or_else(|| bad("size overflow"))?;
        if padded > total {
            return Err(bad("missing ar padding"));
        }
        members.push(Member { name, offset, size });
        pos = padded;
        r.seek(SeekFrom::Start(pos))
            .map_err(|e| Error::io("deb", e))?;
    }
    Ok(members)
}

fn read_member<R: Read + Seek>(r: &mut R, m: &Member, limit: u64) -> Result<Vec<u8>> {
    if m.size > limit {
        return Err(Error::too_large(
            "metadata_too_large",
            format!("deb member {} exceeds metadata limit", m.name),
        ));
    }
    r.seek(SeekFrom::Start(m.offset))
        .map_err(|e| Error::io("deb", e))?;
    let mut buf = vec![0u8; usize::try_from(m.size).map_err(|_| bad("member too large"))?];
    r.read_exact(&mut buf).map_err(|e| Error::io("deb", e))?;
    Ok(buf)
}

/// Decompresses a bounded control archive. Output above `limit` is an error
/// (decompression-bomb protection).
fn decompress(c: Compression, data: &[u8], limit: u64) -> Result<Vec<u8>> {
    use crate::util::LimitedReader;
    let map = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::InvalidData && e.to_string().contains("limit") {
            Error::too_large(
                "metadata_too_large",
                "decompressed control archive exceeds limit",
            )
        } else {
            bad("corrupt compressed control archive")
        }
    };
    let mut out = Vec::new();
    match c {
        Compression::None => {
            if data.len() as u64 > limit {
                return Err(Error::too_large(
                    "metadata_too_large",
                    "control archive exceeds limit",
                ));
            }
            out.extend_from_slice(data);
        }
        Compression::Gzip => {
            let d = flate2::read::GzDecoder::new(data);
            LimitedReader::new(d, limit, "control archive")
                .read_to_end(&mut out)
                .map_err(map)?;
        }
        Compression::Zstd => {
            let d = ruzstd::decoding::StreamingDecoder::new(data)
                .map_err(|_| bad("corrupt zstd control archive"))?;
            LimitedReader::new(d, limit, "control archive")
                .read_to_end(&mut out)
                .map_err(map)?;
        }
        Compression::Xz => {
            struct Bounded<'a> {
                out: &'a mut Vec<u8>,
                limit: u64,
            }
            impl std::io::Write for Bounded<'_> {
                fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                    if self.out.len() as u64 + b.len() as u64 > self.limit {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "control archive exceeds size limit",
                        ));
                    }
                    self.out.extend_from_slice(b);
                    Ok(b.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut input = std::io::BufReader::new(data);
            let mut w = Bounded {
                out: &mut out,
                limit,
            };
            if let Err(e) = lzma_rs::xz_decompress(&mut input, &mut w) {
                return Err(match e {
                    lzma_rs::error::Error::IoError(io) => map(io),
                    _ => bad("corrupt xz control archive"),
                });
            }
        }
    }
    Ok(out)
}

const KNOWN_CONTROL_MEMBERS: &[&str] = &[
    "control",
    "md5sums",
    "conffiles",
    "preinst",
    "postinst",
    "prerm",
    "postrm",
    "config",
    "templates",
    "shlibs",
    "symbols",
    "triggers",
    "clilibs",
    "isinstallable",
];
const SCRIPTS: &[&str] = &["preinst", "postinst", "prerm", "postrm", "config"];

/// Parses and validates a `.deb` from a seekable reader of known length.
pub fn parse<R: Read + Seek>(r: &mut R, total: u64, limits: &Limits) -> Result<DebInfo> {
    let members = read_members(r, total)?;
    let mut it = members.iter();
    let first = it.next().ok_or_else(|| bad("empty ar archive"))?;
    if first.name != "debian-binary" {
        return Err(bad("first member must be debian-binary"));
    }
    let ver = read_member(r, first, 64)?;
    let ok_ver = ver.starts_with(b"2.")
        && ver.ends_with(b"\n")
        && ver.len() >= 4
        && ver[2..ver.len() - 1].iter().all(u8::is_ascii_digit);
    if !ok_ver {
        return Err(bad("unsupported debian-binary format version"));
    }
    let mut control_m = None;
    let mut data_m = None;
    for m in it {
        if let Some(sfx) = m.name.strip_prefix("control.tar") {
            if control_m.is_some() || data_m.is_some() {
                return Err(bad("unexpected control member order"));
            }
            let c = Compression::from_suffix(sfx)
                .ok_or_else(|| bad("unsupported control archive compression"))?;
            control_m = Some((m, c));
        } else if let Some(sfx) = m.name.strip_prefix("data.tar") {
            if control_m.is_none() || data_m.is_some() {
                return Err(bad("unexpected data member order"));
            }
            let c = Compression::from_suffix(sfx)
                .ok_or_else(|| bad("unsupported data archive compression"))?;
            data_m = Some((m, c));
        } else if m.name.starts_with('_') && data_m.is_none() {
            // dpkg tolerates and ignores members starting with '_'.
            continue;
        } else {
            return Err(bad("unexpected ar member"));
        }
    }
    let (cm, cc) = control_m.ok_or_else(|| bad("missing control archive"))?;
    let (dm, dc) = data_m.ok_or_else(|| bad("missing data archive"))?;

    // Verify the data member's compression magic without decompressing.
    let head_len = dm.size.min(512);
    let head = read_member(
        r,
        &Member {
            name: dm.name.clone(),
            offset: dm.offset,
            size: head_len,
        },
        512,
    )?;
    if dm.size == 0 || !dc.magic_ok(&head) {
        return Err(bad(
            "data archive content does not match its compression suffix",
        ));
    }

    let compressed = read_member(r, cm, limits.max_metadata_bytes)?;
    if !cc.magic_ok(&compressed) {
        return Err(bad(
            "control archive content does not match its compression suffix",
        ));
    }
    let tar_bytes = decompress(cc, &compressed, limits.max_metadata_bytes)?;
    let (control_bytes, scripts) = read_control_tar(&tar_bytes, limits)?;
    let control = parse_control(&control_bytes, limits)?;

    let package = control.get("Package").unwrap_or_default().to_string();
    let version = control.get("Version").unwrap_or_default().to_string();
    let architecture = control.get("Architecture").unwrap_or_default().to_string();
    Ok(DebInfo {
        package,
        version,
        architecture,
        control,
        control_compression: cc,
        data_compression: dc,
        maintainer_scripts: scripts,
    })
}

fn read_control_tar(tar_bytes: &[u8], limits: &Limits) -> Result<(Vec<u8>, Vec<String>)> {
    let mut ar = tar::Archive::new(tar_bytes);
    let mut control: Option<Vec<u8>> = None;
    let mut scripts = Vec::new();
    let mut count: u32 = 0;
    let entries = ar.entries().map_err(|_| bad("corrupt control tar"))?;
    for e in entries {
        count += 1;
        if count > limits.max_archive_entries {
            return Err(Error::too_large(
                "too_many_entries",
                "control archive has too many entries",
            ));
        }
        let mut e = e.map_err(|_| bad("corrupt control tar entry"))?;
        let path = e.path_bytes().into_owned();
        let p = std::str::from_utf8(&path).map_err(|_| bad("non-UTF-8 control member name"))?;
        let p = p.strip_prefix("./").unwrap_or(p);
        if p.is_empty() || p == "." || p == "./" {
            continue;
        }
        if p.contains('/') || p == ".." {
            return Err(bad("unexpected path in control archive"));
        }
        if !KNOWN_CONTROL_MEMBERS.contains(&p) {
            // Unknown control files are tolerated but never interpreted.
            continue;
        }
        let kind = e.header().entry_type();
        if !kind.is_file() {
            return Err(bad("control archive member is not a regular file"));
        }
        if SCRIPTS.contains(&p) {
            if scripts.iter().any(|s: &String| s == p) {
                return Err(bad("duplicate maintainer script"));
            }
            scripts.push(p.to_string());
        }
        if p == "control" {
            if control.is_some() {
                return Err(bad("duplicate control file"));
            }
            let mut buf = Vec::new();
            crate::util::LimitedReader::new(
                &mut e,
                limits.max_field_bytes as u64 * 4,
                "control file",
            )
            .read_to_end(&mut buf)
            .map_err(|_| Error::too_large("metadata_too_large", "control file too large"))?;
            control = Some(buf);
        }
    }
    scripts.sort();
    Ok((
        control.ok_or_else(|| bad("control archive has no control file"))?,
        scripts,
    ))
}

fn valid_field_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && !n.starts_with('#')
        && !n.starts_with('-')
        && n.bytes().all(|c| (0x21..=0x7e).contains(&c) && c != b':')
}

/// Parses a single deb822 paragraph strictly.
pub fn parse_control(bytes: &[u8], limits: &Limits) -> Result<Control> {
    let text = std::str::from_utf8(bytes).map_err(|_| bad("control file is not valid UTF-8"))?;
    if text
        .bytes()
        .any(|c| (c < 0x20 && c != b'\n' && c != b'\t') || c == 0x7f)
    {
        return Err(bad("control file contains control characters"));
    }
    let mut fields: Vec<Field> = Vec::new();
    let mut ended = false;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            if !fields.is_empty() {
                ended = true;
            }
            continue;
        }
        if ended {
            return Err(bad("control file contains more than one paragraph"));
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            let last = fields
                .last_mut()
                .ok_or_else(|| bad("continuation line before any field"))?;
            last.value.push('\n');
            last.value.push_str(line.trim_end());
            if last.value.len() > limits.max_field_bytes {
                return Err(Error::too_large(
                    "metadata_too_large",
                    "control field too long",
                ));
            }
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| bad("malformed control line"))?;
        if !valid_field_name(name) {
            return Err(bad("invalid control field name"));
        }
        if fields.iter().any(|f| f.name.eq_ignore_ascii_case(name)) {
            return Err(bad(format!("duplicate control field {name}")));
        }
        if value.len() > limits.max_field_bytes {
            return Err(Error::too_large(
                "metadata_too_large",
                "control field too long",
            ));
        }
        fields.push(Field {
            name: name.to_string(),
            value: value.trim().to_string(),
        });
    }
    let c = Control { fields };
    validate_control(&c)?;
    Ok(c)
}

/// Debian package name: `[a-z0-9][a-z0-9+.-]+`.
pub fn valid_package_name(s: &str) -> bool {
    s.len() >= 2
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && !s.as_bytes()[0].is_ascii_uppercase()
        && s.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'+' | b'.' | b'-')
        })
}

/// Debian version syntax per Debian Policy 5.6.12.
pub fn valid_version(v: &str) -> bool {
    if v.is_empty() || v.len() > 256 {
        return false;
    }
    let (epoch, rest) = match v.split_once(':') {
        Some((e, r)) => (Some(e), r),
        None => (None, v),
    };
    if let Some(e) = epoch
        && (e.is_empty() || e.len() > 9 || !e.bytes().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let (upstream, revision) = match rest.rfind('-') {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    if upstream.is_empty() || !upstream.as_bytes()[0].is_ascii_digit() {
        return false;
    }
    let up_ok = upstream.bytes().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, b'.' | b'+' | b'~')
            || (c == b'-' && revision.is_some())
            || (c == b':' && epoch.is_some())
    });
    let rev_ok = revision.is_none_or(|r| {
        !r.is_empty()
            && r.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'~'))
    });
    up_ok && rev_ok
}

pub fn valid_architecture(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 64
        && a != "any"
        && a != "source"
        && a.as_bytes()[0].is_ascii_alphanumeric()
        && a.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn validate_control(c: &Control) -> Result<()> {
    for req in [
        "Package",
        "Version",
        "Architecture",
        "Maintainer",
        "Description",
    ] {
        match c.get(req) {
            Some(v) if !v.trim().is_empty() || req == "Description" => {}
            _ => return Err(bad(format!("missing required control field {req}"))),
        }
    }
    let p = c.get("Package").unwrap_or_default();
    if !valid_package_name(p) {
        return Err(bad("invalid Package name"));
    }
    if !valid_version(c.get("Version").unwrap_or_default()) {
        return Err(bad("invalid Version"));
    }
    if !valid_architecture(c.get("Architecture").unwrap_or_default()) {
        return Err(bad(
            "invalid Architecture (must be a single concrete architecture or 'all')",
        ));
    }
    if c.get("Description")
        .unwrap_or_default()
        .split('\n')
        .next()
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        return Err(bad("Description must have a synopsis line"));
    }
    if let Some(m) = c.get("Multi-Arch")
        && !matches!(m, "same" | "foreign" | "allowed" | "no")
    {
        return Err(bad("invalid Multi-Arch value"));
    }
    if let Some(s) = c.get("Installed-Size")
        && (s.is_empty() || s.len() > 20 || !s.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err(bad("invalid Installed-Size"));
    }
    for f in &c.fields {
        // Single-line fields must not be multi-line, except those that are
        // multiline by definition.
        let multiline_ok = matches!(
            f.name.to_ascii_lowercase().as_str(),
            "description" | "conffiles" | "built-using" | "checksums-sha256"
        ) || f.name.starts_with("X-")
            || f.name.starts_with("XB-")
            || f.name.starts_with("XC-");
        if f.value.contains('\n') && !multiline_ok {
            // Relationship fields may be folded across lines; they are
            // re-emitted exactly as supplied, which APT accepts.
            let folded_ok = matches!(
                f.name.to_ascii_lowercase().as_str(),
                "depends"
                    | "pre-depends"
                    | "recommends"
                    | "suggests"
                    | "enhances"
                    | "breaks"
                    | "conflicts"
                    | "replaces"
                    | "provides"
                    | "static-built-using"
            );
            if !folded_ok {
                return Err(bad(format!("field {} must be a single line", f.name)));
            }
        }
    }
    Ok(())
}

/// Builds the `Packages` stanza for a stored object. Supplied hash/location
/// fields are dropped and replaced with values computed from the object.
pub fn packages_stanza(c: &Control, filename: &str, size: u64, sha256_hex: &str) -> String {
    let mut out = String::new();
    let emit = |out: &mut String, f: &Field| {
        out.push_str(&f.name);
        out.push(':');
        if !f.value.is_empty() && !f.value.starts_with('\n') {
            out.push(' ');
        }
        out.push_str(&f.value);
        out.push('\n');
    };
    let computed = |n: &str| COMPUTED_FIELDS.iter().any(|c| c.eq_ignore_ascii_case(n));
    for f in &c.fields {
        if computed(&f.name) || f.name.eq_ignore_ascii_case("Description") {
            continue;
        }
        emit(&mut out, f);
    }
    out.push_str(&format!(
        "Filename: {filename}\nSize: {size}\nSHA256: {sha256_hex}\n"
    ));
    if let Some(d) = c
        .fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("Description"))
    {
        emit(&mut out, d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l() -> Limits {
        Limits::default()
    }

    const CTRL: &str = "Package: santa-hello\nVersion: 1:1.0-1\nArchitecture: amd64\nMaintainer: Example <pkg@example.invalid>\nDepends: libc6 (>= 2.31),\n santa-common\nSHA256: deadbeef\nDescription: greeting\n long text\n .\n more\n";

    #[test]
    fn control_roundtrip() {
        let c = parse_control(CTRL.as_bytes(), &l()).unwrap();
        assert_eq!(c.get("package"), Some("santa-hello"));
        assert_eq!(c.get("Depends"), Some("libc6 (>= 2.31),\n santa-common"));
        let s = packages_stanza(&c, "pool/x.deb", 10, "ab");
        assert!(!s.contains("deadbeef"));
        assert!(s.contains("Depends: libc6 (>= 2.31),\n santa-common\n"));
        assert!(s.ends_with("Description: greeting\n long text\n .\n more\n"));
        assert!(s.contains("Filename: pool/x.deb\nSize: 10\nSHA256: ab\n"));
    }

    #[test]
    fn control_rejects() {
        let cases = [
            "Package: a\nPackage: b\nVersion: 1\nArchitecture: all\nMaintainer: m\nDescription: d\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: all\nMaintainer: m\n\nDescription: d\n",
            "Package: ok-pkg\nVersion: x1\nArchitecture: all\nMaintainer: m\nDescription: d\n",
            "Package: Bad\nVersion: 1\nArchitecture: all\nMaintainer: m\nDescription: d\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: any\nMaintainer: m\nDescription: d\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: all\nDescription: d\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: all\nMaintainer: m\nDescription: d\r\n",
            " cont\nPackage: ok-pkg\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: all\nMaintainer: m\nMulti-Arch: maybe\nDescription: d\n",
            "Package: ok-pkg\nVersion: 1\nArchitecture: all\nMaintainer: m\nSection: a\n b\nDescription: d\n",
        ];
        for c in cases {
            assert!(parse_control(c.as_bytes(), &l()).is_err(), "{c:?}");
        }
    }

    #[test]
    fn versions() {
        for ok in [
            "1",
            "1.0",
            "1:2.0-1",
            "2.0~rc1+dfsg-0ubuntu1",
            "1.2-3-4",
            "0:1:2-3",
        ] {
            assert!(valid_version(ok), "{ok}");
        }
        for bad in ["", "a1", "1:", ":1", "1-", "1_0", "1:a", "1.0 1"] {
            assert!(!valid_version(bad), "{bad}");
        }
    }

    #[test]
    fn ar_rejects_garbage() {
        let mut c = std::io::Cursor::new(b"not an archive".to_vec());
        assert!(parse(&mut c, 14, &l()).is_err());
        let mut v = AR_MAGIC.to_vec();
        v.extend_from_slice(b"debian-binary   0           0     0     100644  999999999 `\n");
        let n = v.len() as u64;
        let mut c = std::io::Cursor::new(v);
        assert!(parse(&mut c, n, &l()).is_err());
    }
}
