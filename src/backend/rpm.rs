//! Bounded RPM package parser and native signature verifier.
//!
//! Santa parses the lead, signature header and main header itself (a small,
//! auditable structure parser) and uses rPGP for all cryptography. The
//! verification chain accepted for publication is:
//!
//! 1. An OpenPGP header signature (`RPMSIGTAG_RSA`/`RPMSIGTAG_DSA`/
//!    `RPMSIGTAG_OPENPGP`) by an explicitly trusted key, computed over the
//!    *exact* main-header bytes as stored in the file;
//! 2. the SHA-256 header digest in the signature header matching those bytes;
//! 3. the signed header's `PAYLOADDIGEST` (SHA-256/384/512) matching the
//!    payload bytes as stored.
//!
//! Together these bind every byte after the signature header to the trusted
//! signature. Packages lacking a header-only signature or payload digest
//! (rpm < 4.14 formats) are rejected (fail closed). Payloads are never
//! decompressed or extracted; scriptlets are never executed.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::openpgp::TrustSet;
use crate::util::hex;

fn bad(msg: impl Into<String>) -> Error {
    Error::invalid("invalid_rpm", msg)
}

const LEAD_SIZE: u64 = 96;
const HEADER_MAGIC: [u8; 4] = [0x8e, 0xad, 0xe8, 0x01];

// Header entry data types.
const T_CHAR: u32 = 1;
const T_INT8: u32 = 2;
const T_INT16: u32 = 3;
const T_INT32: u32 = 4;
const T_INT64: u32 = 5;
const T_STRING: u32 = 6;
const T_BIN: u32 = 7;
const T_STRING_ARRAY: u32 = 8;
const T_I18NSTRING: u32 = 9;

// Signature header tags.
const SIG_SIZE: u32 = 1000;
const SIG_PAYLOADSIZE: u32 = 1007;
const SIG_DSA: u32 = 267;
const SIG_RSA: u32 = 268;
const SIG_LONGSIZE: u32 = 270;
const SIG_LONGARCHIVESIZE: u32 = 271;
const SIG_SHA256: u32 = 273;
const SIG_OPENPGP: u32 = 278;

// Main header tags.
mod tag {
    pub const NAME: u32 = 1000;
    pub const VERSION: u32 = 1001;
    pub const RELEASE: u32 = 1002;
    pub const EPOCH: u32 = 1003;
    pub const SUMMARY: u32 = 1004;
    pub const DESCRIPTION: u32 = 1005;
    pub const BUILDTIME: u32 = 1006;
    pub const BUILDHOST: u32 = 1007;
    pub const SIZE: u32 = 1009;
    pub const VENDOR: u32 = 1011;
    pub const LICENSE: u32 = 1014;
    pub const PACKAGER: u32 = 1015;
    pub const GROUP: u32 = 1016;
    pub const URL: u32 = 1020;
    pub const OS: u32 = 1021;
    pub const ARCH: u32 = 1022;
    pub const FILEMODES: u32 = 1030;
    pub const FILEFLAGS: u32 = 1037;
    pub const SOURCERPM: u32 = 1044;
    pub const PROVIDENAME: u32 = 1047;
    pub const REQUIREFLAGS: u32 = 1048;
    pub const REQUIRENAME: u32 = 1049;
    pub const REQUIREVERSION: u32 = 1050;
    pub const CONFLICTFLAGS: u32 = 1053;
    pub const CONFLICTNAME: u32 = 1054;
    pub const CONFLICTVERSION: u32 = 1055;
    pub const CHANGELOGTIME: u32 = 1080;
    pub const CHANGELOGNAME: u32 = 1081;
    pub const CHANGELOGTEXT: u32 = 1082;
    pub const OBSOLETENAME: u32 = 1090;
    pub const PROVIDEFLAGS: u32 = 1112;
    pub const PROVIDEVERSION: u32 = 1113;
    pub const OBSOLETEFLAGS: u32 = 1114;
    pub const OBSOLETEVERSION: u32 = 1115;
    pub const DIRINDEXES: u32 = 1116;
    pub const BASENAMES: u32 = 1117;
    pub const DIRNAMES: u32 = 1118;
    pub const PAYLOADFORMAT: u32 = 1124;
    pub const LONGSIZE: u32 = 5009;
    pub const RECOMMENDNAME: u32 = 5046;
    pub const RECOMMENDVERSION: u32 = 5047;
    pub const RECOMMENDFLAGS: u32 = 5048;
    pub const SUGGESTNAME: u32 = 5049;
    pub const SUGGESTVERSION: u32 = 5050;
    pub const SUGGESTFLAGS: u32 = 5051;
    pub const SUPPLEMENTNAME: u32 = 5052;
    pub const SUPPLEMENTVERSION: u32 = 5053;
    pub const SUPPLEMENTFLAGS: u32 = 5054;
    pub const ENHANCENAME: u32 = 5055;
    pub const ENHANCEVERSION: u32 = 5056;
    pub const ENHANCEFLAGS: u32 = 5057;
    pub const PAYLOADDIGEST: u32 = 5092;
    pub const PAYLOADDIGESTALGO: u32 = 5093;
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    tag: u32,
    ty: u32,
    offset: u32,
    count: u32,
}

/// A parsed header structure borrowing its data store.
pub struct Header<'a> {
    entries: Vec<Entry>,
    store: &'a [u8],
}

fn be32(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Reads the 16-byte header intro and returns `(nindex, hsize, total_len)`.
fn header_dims(intro: &[u8; 16], limits: &Limits) -> Result<(u32, u32, u64)> {
    if intro[0..4] != HEADER_MAGIC {
        return Err(bad("bad header magic"));
    }
    let nindex = be32(intro, 8);
    let hsize = be32(intro, 12);
    if nindex == 0 || nindex > 0xffff {
        return Err(bad("header index count out of range"));
    }
    let total = 16u64 + u64::from(nindex) * 16 + u64::from(hsize);
    if total > limits.max_metadata_bytes {
        return Err(Error::too_large(
            "metadata_too_large",
            "RPM header exceeds metadata limit",
        ));
    }
    Ok((nindex, hsize, total))
}

impl<'a> Header<'a> {
    /// Parses a complete header blob (starting with the magic).
    pub fn parse(blob: &'a [u8]) -> Result<Self> {
        if blob.len() < 16 {
            return Err(bad("truncated header"));
        }
        let nindex = be32(blob, 8) as usize;
        let hsize = be32(blob, 12) as usize;
        let idx_end = 16 + nindex * 16;
        if blob.len() != idx_end + hsize {
            return Err(bad("header length mismatch"));
        }
        let store = &blob[idx_end..];
        let mut entries = Vec::with_capacity(nindex);
        // Work budget: entries may legally overlap, but the total bytes
        // spanned must stay proportional to the header size (CPU bound
        // against many entries pointing at one large region).
        let budget = store.len().saturating_mul(4).saturating_add(1 << 20);
        let mut spanned: usize = 0;
        for i in 0..nindex {
            let o = 16 + i * 16;
            let e = Entry {
                tag: be32(blob, o),
                ty: be32(blob, o + 4),
                offset: be32(blob, o + 8),
                count: be32(blob, o + 12),
            };
            spanned = spanned.saturating_add(validate_entry(&e, store)?);
            if spanned > budget {
                return Err(bad("RPM header entries overlap excessively"));
            }
            entries.push(e);
        }
        let mut tags: Vec<u32> = entries.iter().map(|e| e.tag).collect();
        tags.sort_unstable();
        if tags.windows(2).any(|w| w[0] == w[1]) {
            return Err(bad("duplicate header tag"));
        }
        Ok(Header { entries, store })
    }

    fn find(&self, tag: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }

    fn strings(&self, e: &Entry) -> Result<Vec<&'a str>> {
        let mut out = Vec::with_capacity(e.count as usize);
        let mut pos = e.offset as usize;
        for _ in 0..e.count {
            let rest = &self.store[pos..];
            let nul = rest
                .iter()
                .position(|&c| c == 0)
                .ok_or_else(|| bad("unterminated string"))?;
            let s = std::str::from_utf8(&rest[..nul]).map_err(|_| {
                Error::invalid(
                    "unsupported_encoding",
                    "RPM header string is not valid UTF-8",
                )
            })?;
            out.push(s);
            pos += nul + 1;
        }
        Ok(out)
    }

    /// Single string (STRING, or first element of I18NSTRING/STRING_ARRAY).
    pub fn string(&self, tag: u32) -> Result<Option<&'a str>> {
        match self.find(tag) {
            None => Ok(None),
            Some(e) if matches!(e.ty, T_STRING | T_I18NSTRING | T_STRING_ARRAY) => {
                Ok(self.strings(e)?.into_iter().next())
            }
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }

    pub fn string_array(&self, tag: u32) -> Result<Vec<&'a str>> {
        match self.find(tag) {
            None => Ok(Vec::new()),
            Some(e) if matches!(e.ty, T_STRING_ARRAY | T_I18NSTRING) => self.strings(e),
            Some(e) if e.ty == T_STRING => self.strings(e),
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }

    pub fn u32_array(&self, tag: u32) -> Result<Vec<u32>> {
        match self.find(tag) {
            None => Ok(Vec::new()),
            Some(e) if e.ty == T_INT32 => {
                let o = e.offset as usize;
                Ok((0..e.count as usize)
                    .map(|i| be32(self.store, o + i * 4))
                    .collect())
            }
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }

    pub fn u16_array(&self, tag: u32) -> Result<Vec<u16>> {
        match self.find(tag) {
            None => Ok(Vec::new()),
            Some(e) if e.ty == T_INT16 => {
                let o = e.offset as usize;
                Ok((0..e.count as usize)
                    .map(|i| u16::from_be_bytes([self.store[o + i * 2], self.store[o + i * 2 + 1]]))
                    .collect())
            }
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }

    pub fn u64_array(&self, tag: u32) -> Result<Vec<u64>> {
        match self.find(tag) {
            None => Ok(Vec::new()),
            Some(e) if e.ty == T_INT64 => {
                let o = e.offset as usize;
                Ok((0..e.count as usize)
                    .map(|i| {
                        let mut b = [0u8; 8];
                        b.copy_from_slice(&self.store[o + i * 8..o + i * 8 + 8]);
                        u64::from_be_bytes(b)
                    })
                    .collect())
            }
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }

    pub fn u32(&self, tag: u32) -> Result<Option<u32>> {
        Ok(self.u32_array(tag)?.first().copied())
    }

    pub fn u64(&self, tag: u32) -> Result<Option<u64>> {
        Ok(self.u64_array(tag)?.first().copied())
    }

    pub fn bin(&self, tag: u32) -> Result<Option<&'a [u8]>> {
        match self.find(tag) {
            None => Ok(None),
            Some(e) if e.ty == T_BIN => {
                let o = e.offset as usize;
                Ok(Some(&self.store[o..o + e.count as usize]))
            }
            Some(_) => Err(bad(format!("tag {tag} has unexpected type"))),
        }
    }
}

/// Validates bounds/alignment/termination; returns the number of store bytes spanned.
fn validate_entry(e: &Entry, store: &[u8]) -> Result<usize> {
    let off = e.offset as usize;
    let count = e.count as usize;
    if e.ty == 0 {
        return Ok(0);
    }
    if count == 0 || off > store.len() {
        return Err(bad("header entry out of bounds"));
    }
    let fixed = |size: usize, align: usize| -> Result<usize> {
        if !off.is_multiple_of(align) {
            return Err(bad("misaligned header entry"));
        }
        let len = count
            .checked_mul(size)
            .ok_or_else(|| bad("header entry overflow"))?;
        let end = off
            .checked_add(len)
            .ok_or_else(|| bad("header entry overflow"))?;
        if end > store.len() {
            return Err(bad("header entry out of bounds"));
        }
        Ok(len)
    };
    match e.ty {
        T_CHAR | T_INT8 | T_BIN => fixed(1, 1),
        T_INT16 => fixed(2, 2),
        T_INT32 => fixed(4, 4),
        T_INT64 => fixed(8, 8),
        T_STRING | T_STRING_ARRAY | T_I18NSTRING => {
            if e.ty == T_STRING && count != 1 {
                return Err(bad("STRING entry with count != 1"));
            }
            if count > store.len() {
                return Err(bad("header entry out of bounds"));
            }
            let mut pos = off;
            for _ in 0..count {
                let rest = store
                    .get(pos..)
                    .ok_or_else(|| bad("header entry out of bounds"))?;
                let nul = rest
                    .iter()
                    .position(|&c| c == 0)
                    .ok_or_else(|| bad("unterminated string"))?;
                pos = pos + nul + 1;
            }
            Ok(pos - off)
        }
        _ => Err(bad("unknown header entry type")),
    }
}

/// An RPM dependency entry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dep {
    pub name: String,
    pub flags: u32,
    pub version: String,
}

/// A file entry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: String,
    /// "file", "dir" or "ghost".
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Changelog {
    pub author: String,
    pub date: u32,
    pub text: String,
}

/// Validated metadata of a verified binary RPM.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RpmInfo {
    pub name: String,
    pub epoch: u32,
    pub version: String,
    pub release: String,
    pub arch: String,
    pub summary: String,
    pub description: String,
    pub packager: String,
    pub url: String,
    pub license: String,
    pub vendor: String,
    pub group: String,
    pub buildhost: String,
    pub sourcerpm: String,
    pub build_time: u32,
    pub installed_size: u64,
    pub archive_size: u64,
    pub header_start: u64,
    pub header_end: u64,
    pub provides: Vec<Dep>,
    pub requires: Vec<Dep>,
    pub conflicts: Vec<Dep>,
    pub obsoletes: Vec<Dep>,
    pub recommends: Vec<Dep>,
    pub suggests: Vec<Dep>,
    pub supplements: Vec<Dep>,
    pub enhances: Vec<Dep>,
    pub files: Vec<FileEntry>,
    pub changelogs: Vec<Changelog>,
    /// Primary fingerprint of the trusted key that signed the package.
    pub signer: String,
    /// All trusted keys whose header signature verified at import.
    #[serde(default)]
    pub signers: Vec<String>,
    /// Full identity (primary and actual signing key) of every verified
    /// header signature (review N-01). `None` in records written before
    /// rc.3; such records are re-verified or refused, never inferred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer_keys: Option<Vec<crate::openpgp::SignerIdentity>>,
    pub payload_digest_algo: String,
}

impl RpmInfo {
    /// `name-[epoch:]version-release.arch`
    pub fn nevra(&self) -> String {
        if self.epoch == 0 {
            format!(
                "{}-{}-{}.{}",
                self.name, self.version, self.release, self.arch
            )
        } else {
            format!(
                "{}-{}:{}-{}.{}",
                self.name, self.epoch, self.version, self.release, self.arch
            )
        }
    }
}

fn read_exact_at<R: Read + Seek>(r: &mut R, off: u64, len: u64) -> Result<Vec<u8>> {
    r.seek(SeekFrom::Start(off))
        .map_err(|e| Error::io("rpm", e))?;
    let mut v = vec![0u8; usize::try_from(len).map_err(|_| bad("length overflow"))?];
    r.read_exact(&mut v).map_err(|_| bad("truncated RPM"))?;
    Ok(v)
}

fn read_header<R: Read + Seek>(
    r: &mut R,
    off: u64,
    file_len: u64,
    limits: &Limits,
) -> Result<Vec<u8>> {
    if off.checked_add(16).is_none_or(|e| e > file_len) {
        return Err(bad("truncated RPM header"));
    }
    let intro_v = read_exact_at(r, off, 16)?;
    let mut intro = [0u8; 16];
    intro.copy_from_slice(&intro_v);
    let (_, _, total) = header_dims(&intro, limits)?;
    if off.checked_add(total).is_none_or(|e| e > file_len) {
        return Err(bad("RPM header extends beyond end of file"));
    }
    read_exact_at(r, off, total)
}

fn valid_token(s: &str, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

fn deps(h: &Header<'_>, n: u32, f: u32, v: u32) -> Result<Vec<Dep>> {
    let names = h.string_array(n)?;
    let flags = h.u32_array(f)?;
    let vers = h.string_array(v)?;
    if names.is_empty() {
        return Ok(Vec::new());
    }
    if flags.len() != names.len() || vers.len() != names.len() {
        return Err(bad("inconsistent dependency arrays"));
    }
    Ok(names
        .into_iter()
        .zip(flags)
        .zip(vers)
        .map(|((n, f), v)| Dep {
            name: n.to_string(),
            flags: f,
            version: v.to_string(),
        })
        .collect())
}

/// Reads and bounds the lead, signature header and main header. Returns
/// `(signature header blob, main header blob, main header offset)`.
fn read_headers<R: Read + Seek>(
    r: &mut R,
    file_len: u64,
    limits: &Limits,
) -> Result<(Vec<u8>, Vec<u8>, u64)> {
    if file_len < LEAD_SIZE + 32 {
        return Err(bad("file too short for an RPM"));
    }
    let lead = read_exact_at(r, 0, LEAD_SIZE)?;
    if lead[0..4] != [0xed, 0xab, 0xee, 0xdb] {
        return Err(bad("not an RPM (bad lead magic)"));
    }
    if lead[4] != 3 && lead[4] != 4 {
        return Err(bad("unsupported RPM lead version"));
    }
    if u16::from_be_bytes([lead[6], lead[7]]) != 0 {
        return Err(Error::invalid(
            "unsupported_package",
            "source RPMs are not supported",
        ));
    }
    if u16::from_be_bytes([lead[78], lead[79]]) != 5 {
        return Err(bad("unsupported RPM signature type"));
    }
    let sig_blob = read_header(r, LEAD_SIZE, file_len, limits)?;
    let sig_len = sig_blob.len() as u64;
    let pad = (8 - (sig_len % 8)) % 8;
    let hdr_off = LEAD_SIZE + sig_len + pad;
    let hdr_blob = read_header(r, hdr_off, file_len, limits)?;
    Ok((sig_blob, hdr_blob, hdr_off))
}

/// Checks the SHA-256 header digest and returns the identity of every
/// header OpenPGP signature that verifies against `trust` over the exact
/// header bytes. Fails if none verifies.
fn header_signers(
    sig: &Header<'_>,
    hdr_blob: &[u8],
    trust: &TrustSet,
    now: i64,
) -> Result<Vec<crate::openpgp::SignerIdentity>> {
    let want = sig
        .string(SIG_SHA256)?
        .ok_or_else(|| Error::verification("missing_digest", "RPM has no SHA-256 header digest"))?;
    let got = crate::util::Sha256Digest::of(hdr_blob).hex();
    if !want.eq_ignore_ascii_case(&got) {
        return Err(Error::verification(
            "header_digest_mismatch",
            "RPM header digest mismatch",
        ));
    }
    let mut sig_packets: Vec<Vec<u8>> = Vec::new();
    for t in [SIG_RSA, SIG_DSA] {
        if let Some(b) = sig.bin(t)? {
            sig_packets.push(b.to_vec());
        }
    }
    if sig.find(SIG_OPENPGP).is_some() {
        use base64::Engine as _;
        for s in sig.string_array(SIG_OPENPGP)? {
            let b = base64::engine::general_purpose::STANDARD
                .decode(s.trim())
                .map_err(|_| {
                    Error::verification("bad_signature", "malformed OPENPGP signature tag")
                })?;
            sig_packets.push(b);
        }
    }
    if sig_packets.is_empty() {
        return Err(Error::verification(
            "unsigned_package",
            "RPM has no header OpenPGP signature",
        ));
    }
    // Every verifying signature is recorded with the key that made it, so
    // that current trust can be re-evaluated per key (review N-01).
    let mut ids: Vec<crate::openpgp::SignerIdentity> = Vec::new();
    let mut last_err = Error::verification("bad_signature", "no verifiable signature");
    for p in &sig_packets {
        let parsed = match crate::openpgp::parse_signatures(p) {
            Ok(v) => v,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        for s in &parsed {
            match trust.verify_signature_identity(s, hdr_blob, now) {
                Ok(id) => {
                    if !ids
                        .iter()
                        .any(|x| x.primary == id.primary && x.key == id.key)
                    {
                        ids.push(id);
                    }
                }
                Err(e) => last_err = e,
            }
        }
    }
    if ids.is_empty() {
        return Err(last_err);
    }
    Ok(ids)
}

/// Re-verifies only the header signatures of a stored RPM (no payload
/// read) and returns the verified signer identities. Used for records
/// that predate per-key signer evidence.
pub fn verify_header_signers<R: Read + Seek>(
    r: &mut R,
    file_len: u64,
    limits: &Limits,
    trust: &TrustSet,
    now: i64,
) -> Result<Vec<crate::openpgp::SignerIdentity>> {
    let (sig_blob, hdr_blob, _) = read_headers(r, file_len, limits)?;
    let sig = Header::parse(&sig_blob)?;
    header_signers(&sig, &hdr_blob, trust, now)
}

/// Parses an RPM and verifies its native signature chain against `trust`.
pub fn parse_and_verify<R: Read + Seek>(
    r: &mut R,
    file_len: u64,
    limits: &Limits,
    trust: &TrustSet,
    now: i64,
) -> Result<RpmInfo> {
    parse_inner(r, file_len, limits, Some((trust, now)))
}

/// Fuzzing-only entry point: runs structure parsing and metadata extraction
/// *without* the signature and digest checks, so that fuzzers can reach the
/// code behind verification. Never compiled into release builds.
#[cfg(feature = "fuzzing")]
pub fn parse_unverified_for_fuzzing<R: Read + Seek>(
    r: &mut R,
    file_len: u64,
    limits: &Limits,
) -> Result<RpmInfo> {
    parse_inner(r, file_len, limits, None)
}

fn parse_inner<R: Read + Seek>(
    r: &mut R,
    file_len: u64,
    limits: &Limits,
    verify: Option<(&TrustSet, i64)>,
) -> Result<RpmInfo> {
    let (sig_blob, hdr_blob, hdr_off) = read_headers(r, file_len, limits)?;
    let sig = Header::parse(&sig_blob)?;
    let hdr = Header::parse(&hdr_blob)?;
    let payload_off = hdr_off + hdr_blob.len() as u64;

    let (signer, signers, signer_keys, algo) = if let Some((trust, now)) = verify {
        // 1.-2. Header digest and header OpenPGP signatures.
        let ids = header_signers(&sig, &hdr_blob, trust, now)?;
        let mut signers: Vec<String> = Vec::new();
        for id in &ids {
            if !signers.contains(&id.primary) {
                signers.push(id.primary.clone());
            }
        }
        let signer = signers
            .first()
            .cloned()
            .ok_or_else(|| Error::verification("bad_signature", "no verifiable signature"))?;

        // 3. Payload digest from the (now authenticated) header.
        let algo = hdr.u32(tag::PAYLOADDIGESTALGO)?.unwrap_or(8);
        let digest_hex = hdr
            .string_array(tag::PAYLOADDIGEST)?
            .first()
            .map(|s| s.to_ascii_lowercase())
            .ok_or_else(|| {
                Error::verification(
                    "missing_payload_digest",
                    "RPM header has no payload digest; package integrity cannot be verified",
                )
            })?;
        let payload_len = file_len - payload_off;
        r.seek(SeekFrom::Start(payload_off))
            .map_err(|e| Error::io("rpm", e))?;
        let mut limited = r.take(payload_len);
        let computed = match algo {
            8 => hash_stream::<sha2::Sha256, _>(&mut limited)?,
            9 => hash_stream::<sha2::Sha384, _>(&mut limited)?,
            10 => hash_stream::<sha2::Sha512, _>(&mut limited)?,
            _ => {
                return Err(Error::verification(
                    "unsupported_digest",
                    "unsupported RPM payload digest algorithm",
                ));
            }
        };
        if computed != digest_hex {
            return Err(Error::verification(
                "payload_digest_mismatch",
                "RPM payload digest mismatch",
            ));
        }
        if let Some(sz) = sig.u64(SIG_LONGSIZE)?.or(sig.u32(SIG_SIZE)?.map(u64::from))
            && sz != file_len - hdr_off
        {
            return Err(bad("RPM size tag does not match file"));
        }
        (signer, signers, Some(ids), algo)
    } else {
        (
            String::new(),
            Vec::new(),
            None,
            hdr.u32(tag::PAYLOADDIGESTALGO)?.unwrap_or(8),
        )
    };

    // Metadata extraction from the authenticated header.
    let s = |t: u32| -> Result<String> { Ok(hdr.string(t)?.unwrap_or("").to_string()) };
    let name = s(tag::NAME)?;
    let version = s(tag::VERSION)?;
    let release = s(tag::RELEASE)?;
    let arch = s(tag::ARCH)?;
    let sourcerpm = s(tag::SOURCERPM)?;
    if !valid_token(&name, b"._+-") {
        return Err(bad("invalid package name"));
    }
    if !valid_token(&version, b"._+~^") || !valid_token(&release, b"._+~^") {
        return Err(bad("invalid version or release"));
    }
    if !valid_token(&arch, b"_") {
        return Err(bad("invalid architecture"));
    }
    if sourcerpm.is_empty() || arch == "src" || arch == "nosrc" {
        return Err(Error::invalid(
            "unsupported_package",
            "source RPMs are not supported",
        ));
    }
    if let Some(os) = hdr.string(tag::OS)?
        && !os.eq_ignore_ascii_case("linux")
    {
        return Err(Error::invalid(
            "unsupported_package",
            "only Linux RPMs are supported",
        ));
    }
    if let Some(pf) = hdr.string(tag::PAYLOADFORMAT)? {
        if pf != "cpio" && pf != "drpm" {
            // Accept the standard payload format; reject unknown encodings.
            return Err(Error::invalid(
                "unsupported_package",
                "unsupported RPM payload format",
            ));
        }
        if pf == "drpm" {
            return Err(Error::invalid(
                "unsupported_package",
                "delta RPMs are not supported",
            ));
        }
    }

    let basenames = hdr.string_array(tag::BASENAMES)?;
    let dirnames = hdr.string_array(tag::DIRNAMES)?;
    let dirindexes = hdr.u32_array(tag::DIRINDEXES)?;
    let modes = hdr.u16_array(tag::FILEMODES)?;
    let fflags = hdr.u32_array(tag::FILEFLAGS)?;
    if basenames.len() as u64 > u64::from(limits.max_rpm_files) {
        return Err(Error::too_large(
            "too_many_files",
            "RPM lists too many files",
        ));
    }
    if dirindexes.len() != basenames.len()
        || (!modes.is_empty() && modes.len() != basenames.len())
        || (!fflags.is_empty() && fflags.len() != basenames.len())
    {
        return Err(bad("inconsistent file arrays"));
    }
    let mut files = Vec::with_capacity(basenames.len());
    for (i, b) in basenames.iter().enumerate() {
        let d = dirnames
            .get(dirindexes[i] as usize)
            .ok_or_else(|| bad("file directory index out of range"))?;
        let mode = modes.get(i).copied().unwrap_or(0);
        let flags = fflags.get(i).copied().unwrap_or(0);
        let kind = if flags & 64 != 0 {
            "ghost"
        } else if mode & 0o170000 == 0o040000 {
            "dir"
        } else {
            "file"
        };
        files.push(FileEntry {
            path: format!("{d}{b}"),
            kind: kind.to_string(),
        });
    }

    let ct = hdr.u32_array(tag::CHANGELOGTIME)?;
    let cn = hdr.string_array(tag::CHANGELOGNAME)?;
    let cx = hdr.string_array(tag::CHANGELOGTEXT)?;
    if ct.len() != cn.len() || ct.len() != cx.len() {
        return Err(bad("inconsistent changelog arrays"));
    }
    let changelogs = ct
        .into_iter()
        .zip(cn)
        .zip(cx)
        .map(|((d, a), t)| Changelog {
            author: a.to_string(),
            date: d,
            text: t.to_string(),
        })
        .collect();

    let installed_size = match hdr.u64(tag::LONGSIZE)? {
        Some(v) => v,
        None => u64::from(hdr.u32(tag::SIZE)?.unwrap_or(0)),
    };
    let archive_size = match sig.u64(SIG_LONGARCHIVESIZE)? {
        Some(v) => v,
        None => u64::from(sig.u32(SIG_PAYLOADSIZE)?.unwrap_or(0)),
    };

    let info = RpmInfo {
        name,
        epoch: hdr.u32(tag::EPOCH)?.unwrap_or(0),
        version,
        release,
        arch,
        summary: s(tag::SUMMARY)?,
        description: s(tag::DESCRIPTION)?,
        packager: s(tag::PACKAGER)?,
        url: s(tag::URL)?,
        license: s(tag::LICENSE)?,
        vendor: s(tag::VENDOR)?,
        group: s(tag::GROUP)?,
        buildhost: s(tag::BUILDHOST)?,
        sourcerpm,
        build_time: hdr.u32(tag::BUILDTIME)?.unwrap_or(0),
        installed_size,
        archive_size,
        header_start: hdr_off,
        header_end: payload_off,
        provides: deps(
            &hdr,
            tag::PROVIDENAME,
            tag::PROVIDEFLAGS,
            tag::PROVIDEVERSION,
        )?,
        requires: deps(
            &hdr,
            tag::REQUIRENAME,
            tag::REQUIREFLAGS,
            tag::REQUIREVERSION,
        )?,
        conflicts: deps(
            &hdr,
            tag::CONFLICTNAME,
            tag::CONFLICTFLAGS,
            tag::CONFLICTVERSION,
        )?,
        obsoletes: deps(
            &hdr,
            tag::OBSOLETENAME,
            tag::OBSOLETEFLAGS,
            tag::OBSOLETEVERSION,
        )?,
        recommends: deps(
            &hdr,
            tag::RECOMMENDNAME,
            tag::RECOMMENDFLAGS,
            tag::RECOMMENDVERSION,
        )?,
        suggests: deps(
            &hdr,
            tag::SUGGESTNAME,
            tag::SUGGESTFLAGS,
            tag::SUGGESTVERSION,
        )?,
        supplements: deps(
            &hdr,
            tag::SUPPLEMENTNAME,
            tag::SUPPLEMENTFLAGS,
            tag::SUPPLEMENTVERSION,
        )?,
        enhances: deps(
            &hdr,
            tag::ENHANCENAME,
            tag::ENHANCEFLAGS,
            tag::ENHANCEVERSION,
        )?,
        files,
        changelogs,
        signer,
        signers,
        signer_keys,
        payload_digest_algo: match algo {
            8 => "sha256",
            9 => "sha384",
            _ => "sha512",
        }
        .to_string(),
    };
    crate::backend::rpmmd::validate_xml_text(&info)?;
    Ok(info)
}

fn hash_stream<D: sha2::Digest, R: Read>(r: &mut R) -> Result<String> {
    let mut h = D::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf).map_err(|e| Error::io("rpm payload", e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(entries: &[(u32, u32, u32, u32)], store: &[u8]) -> Vec<u8> {
        let mut v = vec![0x8e, 0xad, 0xe8, 0x01, 0, 0, 0, 0];
        v.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        v.extend_from_slice(&(store.len() as u32).to_be_bytes());
        for (t, ty, o, c) in entries {
            for x in [t, ty, o, c] {
                v.extend_from_slice(&x.to_be_bytes());
            }
        }
        v.extend_from_slice(store);
        v
    }

    #[test]
    fn header_bounds() {
        let ok = blob(&[(1000, T_STRING, 0, 1)], b"abc\0");
        let h = Header::parse(&ok).unwrap();
        assert_eq!(h.string(1000).unwrap(), Some("abc"));
        // Unterminated string.
        assert!(Header::parse(&blob(&[(1000, T_STRING, 0, 1)], b"abc")).is_err());
        // Out-of-bounds INT32.
        assert!(Header::parse(&blob(&[(1000, T_INT32, 0, 2)], b"abcd")).is_err());
        // Misaligned INT32.
        assert!(Header::parse(&blob(&[(1000, T_INT32, 1, 1)], b"abcdefgh")).is_err());
        // Count overflow.
        assert!(Header::parse(&blob(&[(1000, T_INT64, 0, u32::MAX)], b"abcdefgh")).is_err());
        // Duplicate tags.
        assert!(
            Header::parse(&blob(
                &[(1000, T_STRING, 0, 1), (1000, T_STRING, 0, 1)],
                b"a\0"
            ))
            .is_err()
        );
        // Unknown type.
        assert!(Header::parse(&blob(&[(1000, 42, 0, 1)], b"a\0")).is_err());
        // Length mismatch.
        let mut long = ok.clone();
        long.push(0);
        assert!(Header::parse(&long).is_err());
    }

    #[test]
    fn overlapping_entries_bounded() {
        // 4096 STRING_ARRAY entries all spanning the same 64 KiB region.
        let mut store = vec![b'a'; 65536];
        store.push(0);
        let entries: Vec<(u32, u32, u32, u32)> = (0..4096)
            .map(|i| (2000 + i, T_STRING_ARRAY, 0, 1))
            .collect();
        assert!(Header::parse(&blob(&entries, &store)).is_err());
        let few: Vec<(u32, u32, u32, u32)> =
            (0..4).map(|i| (2000 + i, T_STRING_ARRAY, 0, 1)).collect();
        assert!(Header::parse(&blob(&few, &store)).is_ok());
    }

    #[test]
    fn rejects_non_rpm() {
        let data = vec![0u8; 200];
        let mut c = std::io::Cursor::new(data);
        assert!(parse_and_verify(&mut c, 200, &Limits::default(), &TrustSet::new(), 0).is_err());
    }
}
