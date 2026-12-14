//! Generic immutable artifacts with a signed exact-byte JSON manifest (S-050, S-051).
//!
//! The manifest's signed object is the exact byte sequence of
//! `manifest.json` as served. It is produced by serializing [`Manifest`] with
//! a fixed field order, no insignificant whitespace and a single trailing
//! newline. Consumers MUST verify the detached signature over the downloaded
//! bytes before parsing; Santa never canonicalizes caller-supplied JSON.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::openpgp::TrustSet;
use crate::util::{Sha256Digest, parse_rfc3339};

pub const SCHEMA_VERSION: u32 = 1;

/// Coordinates supplied explicitly at import time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenericInfo {
    pub name: String,
    pub version: String,
    pub variant: String,
    pub filename: String,
}

fn ok_chars(s: &str, max: usize, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

impl GenericInfo {
    pub fn validate(&self) -> Result<()> {
        if !ok_chars(&self.name, 128, b"._+-") {
            return Err(Error::invalid(
                "invalid_coordinate",
                "generic name must match [A-Za-z0-9][A-Za-z0-9._+-]{0,127}",
            ));
        }
        if !ok_chars(&self.version, 128, b"._+~-") {
            return Err(Error::invalid(
                "invalid_coordinate",
                "generic version must match [A-Za-z0-9][A-Za-z0-9._+~-]{0,127}",
            ));
        }
        if !ok_chars(&self.variant, 64, b"._-") {
            return Err(Error::invalid(
                "invalid_coordinate",
                "generic variant must match [A-Za-z0-9][A-Za-z0-9._-]{0,63}",
            ));
        }
        if !ok_chars(&self.filename, 200, b"._+~-") || self.filename.contains("..") {
            return Err(Error::invalid(
                "invalid_coordinate",
                "generic filename must be a safe file name ([A-Za-z0-9][A-Za-z0-9._+~-]{0,199}, no '..')",
            ));
        }
        Ok(())
    }
}

pub fn artifact_path(info: &GenericInfo, digest: &Sha256Digest) -> String {
    format!("files/sha256/{}/{}", digest.hex(), info.filename)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestEntry {
    pub name: String,
    pub version: String,
    pub variant: String,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    /// Relative to the channel root.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub repository: String,
    pub channel: String,
    pub snapshot: String,
    pub publication: String,
    pub issued_at: String,
    pub expires_at: String,
    pub artifacts: Vec<ManifestEntry>,
}

impl Manifest {
    /// Exact byte representation (compact JSON, declared field order, `\n`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = serde_json::to_vec(self).unwrap_or_default();
        v.push(b'\n');
        v
    }
}

/// Sorts entries deterministically by (name, version, variant, filename, sha256).
pub fn sort_entries(e: &mut [ManifestEntry]) {
    e.sort_by(|a, b| {
        (&a.name, &a.version, &a.variant, &a.filename, &a.sha256).cmp(&(
            &b.name,
            &b.version,
            &b.variant,
            &b.filename,
            &b.sha256,
        ))
    });
}

/// Verifies manifest bytes and signature; returns the parsed manifest.
pub fn verify_manifest(
    bytes: &[u8],
    sig: &[u8],
    trust: &TrustSet,
    now: i64,
    max: u64,
) -> Result<(Manifest, String)> {
    if bytes.len() as u64 > max {
        return Err(Error::too_large(
            "manifest_too_large",
            "manifest exceeds size limit",
        ));
    }
    let signer = trust.verify_detached(bytes, sig, now)?;
    let m: Manifest = serde_json::from_slice(bytes)
        .map_err(|_| Error::verification("invalid_manifest", "manifest does not match schema"))?;
    if m.schema_version != SCHEMA_VERSION {
        return Err(Error::verification(
            "invalid_manifest",
            "unsupported manifest schema version",
        ));
    }
    if m.to_bytes() != bytes {
        return Err(Error::verification(
            "invalid_manifest",
            "manifest is not in canonical form",
        ));
    }
    let issued = parse_rfc3339(&m.issued_at)
        .ok_or_else(|| Error::verification("invalid_manifest", "invalid issued_at"))?;
    let expires = parse_rfc3339(&m.expires_at)
        .ok_or_else(|| Error::verification("invalid_manifest", "invalid expires_at"))?;
    if issued > now + 86_400 {
        return Err(Error::verification(
            "invalid_manifest",
            "manifest issue time is in the future",
        ));
    }
    if expires < now {
        return Err(Error::verification(
            "expired_manifest",
            "manifest has expired",
        ));
    }
    for a in &m.artifacts {
        GenericInfo {
            name: a.name.clone(),
            version: a.version.clone(),
            variant: a.variant.clone(),
            filename: a.filename.clone(),
        }
        .validate()
        .map_err(|_| {
            Error::verification("invalid_manifest", "manifest entry has invalid coordinates")
        })?;
        Sha256Digest::parse(&a.sha256).map_err(|_| {
            Error::verification("invalid_manifest", "manifest entry has invalid digest")
        })?;
    }
    Ok((m, signer))
}

/// Checks a downloaded artifact against a verified manifest entry.
pub fn verify_artifact<R: std::io::Read>(entry: &ManifestEntry, reader: R) -> Result<()> {
    let limited = std::io::Read::take(reader, entry.size.saturating_add(1));
    let (d, n) = crate::util::sha256_reader(limited).map_err(|e| Error::io("artifact", e))?;
    if n != entry.size {
        return Err(Error::verification(
            "size_mismatch",
            "artifact size does not match manifest",
        ));
    }
    if d.hex() != entry.sha256 {
        return Err(Error::verification(
            "digest_mismatch",
            "artifact digest does not match manifest",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openpgp::{KeyProfile, SigningKey};

    fn manifest(issued: i64, expires: i64) -> Manifest {
        Manifest {
            schema_version: 1,
            repository: "tools".into(),
            channel: "stable".into(),
            snapshot: "snap-1".into(),
            publication: "pub-1".into(),
            issued_at: crate::util::rfc3339(issued),
            expires_at: crate::util::rfc3339(expires),
            artifacts: vec![ManifestEntry {
                name: "tool".into(),
                version: "1.0".into(),
                variant: "linux-amd64".into(),
                filename: "tool-1.0.tar.gz".into(),
                size: 3,
                sha256: Sha256Digest::of(b"abc").hex(),
                url: "files/sha256/x/tool-1.0.tar.gz".into(),
            }],
        }
    }

    #[test]
    fn manifest_sign_verify() {
        let k = SigningKey::generate("t", KeyProfile::Ed25519).unwrap();
        let mut ts = TrustSet::new();
        ts.add_certs(k.public_armored().unwrap().as_bytes())
            .unwrap();
        let now = crate::util::now_unix();
        let m = manifest(now - 100, now + 10_000);
        let b = m.to_bytes();
        let sig = k.sign_detached(&b).unwrap();
        let (got, _) = verify_manifest(&b, sig.as_bytes(), &ts, now, 1 << 20).unwrap();
        assert_eq!(got, m);
        verify_artifact(&got.artifacts[0], &b"abc"[..]).unwrap();
        assert!(verify_artifact(&got.artifacts[0], &b"abd"[..]).is_err());
        assert!(verify_artifact(&got.artifacts[0], &b"abcd"[..]).is_err());
        // Expired.
        assert_eq!(
            verify_manifest(&b, sig.as_bytes(), &ts, now + 20_000, 1 << 20)
                .unwrap_err()
                .code,
            "expired_manifest"
        );
        // Tampered.
        let mut t = b.clone();
        let i = t.iter().position(|&c| c == b'"').unwrap() + 1;
        t[i] = b'X';
        assert!(verify_manifest(&t, sig.as_bytes(), &ts, now, 1 << 20).is_err());
    }

    #[test]
    fn coordinates() {
        let mut g = GenericInfo {
            name: "a".into(),
            version: "1".into(),
            variant: "x".into(),
            filename: "a.bin".into(),
        };
        assert!(g.validate().is_ok());
        g.filename = "../a".into();
        assert!(g.validate().is_err());
        g.filename = ".hidden".into();
        assert!(g.validate().is_err());
        g.filename = "a/b".into();
        assert!(g.validate().is_err());
    }
}
