//! APT binary repository metadata: `Packages`, `Release`, `InRelease`,
//! `Release.gpg` and by-hash index paths (S-030..S-032).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::backend::GeneratedFile;
use crate::backend::deb::{DebInfo, packages_stanza, valid_architecture};
use crate::backend::rpmmd::gzip;
use crate::error::{Error, Result};
use crate::openpgp::SigningKey;
use crate::util::{Sha256Digest, rfc2822_utc};

fn default_valid_days() -> u32 {
    7
}

/// Per-repository APT settings that affect content interpretation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AptSettings {
    pub origin: String,
    pub label: String,
    pub suite: String,
    pub codename: String,
    pub components: Vec<String>,
    pub architectures: Vec<String>,
    /// Metadata validity (`Valid-Until` = issue time + this many days).
    #[serde(default = "default_valid_days")]
    pub valid_days: u32,
}

fn token_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

fn text_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.chars().all(|c| !c.is_control())
}

impl AptSettings {
    pub fn validate(&self) -> Result<()> {
        let bad = |m: &str| Err(Error::invalid("invalid_settings", m.to_string()));
        if !text_ok(&self.origin) || !text_ok(&self.label) {
            return bad("origin and label must be 1-128 printable characters");
        }
        if !token_ok(&self.suite) || !token_ok(&self.codename) {
            return bad("suite and codename must match [A-Za-z0-9][A-Za-z0-9._-]{0,63}");
        }
        if self.components.is_empty() || self.components.len() > 32 {
            return bad("between 1 and 32 components are required");
        }
        for c in &self.components {
            if !token_ok(c) || c.contains('.') {
                return bad("invalid component name");
            }
        }
        if self.architectures.is_empty() || self.architectures.len() > 32 {
            return bad("between 1 and 32 architectures are required");
        }
        for a in &self.architectures {
            if !valid_architecture(a) || a == "all" {
                return bad("architectures must be concrete Debian architectures (not 'all')");
            }
        }
        let mut c = self.components.clone();
        c.sort();
        c.dedup();
        let mut a = self.architectures.clone();
        a.sort();
        a.dedup();
        if c.len() != self.components.len() || a.len() != self.architectures.len() {
            return bad("duplicate components or architectures");
        }
        if self.valid_days == 0 || self.valid_days > 3650 {
            return bad("valid_days must be within 1..=3650");
        }
        Ok(())
    }
}

/// One package placed in a channel.
pub struct AptMember<'a> {
    pub component: &'a str,
    pub info: &'a DebInfo,
    pub sha256: Sha256Digest,
    pub size: u64,
    pub filename: String,
}

/// Relative pool path for a package object.
pub fn pool_path(info: &DebInfo, digest: &Sha256Digest) -> String {
    let ver = info
        .version
        .split_once(':')
        .map(|(_, v)| v)
        .unwrap_or(&info.version);
    let name = crate::util::safe_file_component(
        &format!("{}_{}_{}.deb", info.package, ver, info.architecture),
        200,
    );
    format!("pool/sha256/{}/{}", digest.hex(), name)
}

/// Builds unsigned indexes. Returns index files and the `Release` text.
pub fn build(
    settings: &AptSettings,
    members: &[AptMember<'_>],
    issued_at: i64,
) -> (Vec<GeneratedFile>, String) {
    let mut files = Vec::new();
    let mut hashes: Vec<(String, Sha256Digest, usize)> = Vec::new();
    let mut sorted: Vec<&AptMember<'_>> = members.iter().collect();
    sorted.sort_by(|a, b| {
        (
            a.component,
            &a.info.package,
            &a.info.version,
            &a.info.architecture,
            a.sha256,
        )
            .cmp(&(
                b.component,
                &b.info.package,
                &b.info.version,
                &b.info.architecture,
                b.sha256,
            ))
    });
    for comp in &settings.components {
        for arch in &settings.architectures {
            let mut text = String::new();
            for m in sorted.iter().filter(|m| {
                m.component == comp
                    && (m.info.architecture == *arch || m.info.architecture == "all")
            }) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&packages_stanza(
                    &m.info.control,
                    &m.filename,
                    m.size,
                    &m.sha256.hex(),
                ));
            }
            let dir = format!("{comp}/binary-{arch}");
            let plain = text.into_bytes();
            let gz = gzip(&plain);
            for (name, bytes) in [("Packages", plain), ("Packages.gz", gz)] {
                let d = Sha256Digest::of(&bytes);
                hashes.push((format!("{dir}/{name}"), d, bytes.len()));
                files.push(GeneratedFile::immutable(
                    format!("dists/{}/{dir}/by-hash/SHA256/{}", settings.suite, d.hex()),
                    bytes.clone(),
                ));
                // The plain path is a mutable alias of the by-hash object.
                files.push(GeneratedFile::mutable(
                    format!("dists/{}/{dir}/{name}", settings.suite),
                    bytes,
                ));
            }
        }
    }
    let valid_until = issued_at + i64::from(settings.valid_days) * 86_400;
    let mut r = String::new();
    let _ = writeln!(r, "Origin: {}", settings.origin);
    let _ = writeln!(r, "Label: {}", settings.label);
    let _ = writeln!(r, "Suite: {}", settings.suite);
    let _ = writeln!(r, "Codename: {}", settings.codename);
    let _ = writeln!(r, "Date: {}", rfc2822_utc(issued_at));
    let _ = writeln!(r, "Valid-Until: {}", rfc2822_utc(valid_until));
    let _ = writeln!(r, "Architectures: {}", settings.architectures.join(" "));
    let _ = writeln!(r, "Components: {}", settings.components.join(" "));
    let _ = writeln!(r, "Acquire-By-Hash: yes");
    let _ = writeln!(r, "No-Support-for-Architecture-all: Packages");
    let _ = writeln!(r, "SHA256:");
    let width = hashes
        .iter()
        .map(|h| h.2.to_string().len())
        .max()
        .unwrap_or(1)
        .max(8);
    for (path, d, len) in &hashes {
        let _ = writeln!(r, " {} {:>width$} {}", d.hex(), len, path);
    }
    (files, r)
}

/// Signs `Release`, producing `Release`, `Release.gpg` and `InRelease`.
pub fn sign_release(suite: &str, release: &str, key: &SigningKey) -> Result<Vec<GeneratedFile>> {
    let detached = key.sign_detached(release.as_bytes())?;
    let inrelease = key.sign_cleartext(release)?;
    Ok(vec![
        GeneratedFile::mutable(
            format!("dists/{suite}/Release"),
            release.as_bytes().to_vec(),
        ),
        GeneratedFile::mutable(format!("dists/{suite}/Release.gpg"), detached.into_bytes()),
        GeneratedFile::mutable(format!("dists/{suite}/InRelease"), inrelease.into_bytes()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> AptSettings {
        AptSettings {
            origin: "Example".into(),
            label: "Example".into(),
            suite: "stable".into(),
            codename: "stable".into(),
            components: vec!["main".into()],
            architectures: vec!["amd64".into(), "arm64".into()],
            valid_days: 7,
        }
    }

    #[test]
    fn empty_repository_is_valid() {
        let (files, release) = build(&settings(), &[], 0);
        // Packages + Packages.gz per arch, plus by-hash copies.
        assert_eq!(files.len(), 8);
        assert!(release.contains("Acquire-By-Hash: yes"));
        assert!(release.contains("main/binary-arm64/Packages.gz"));
        assert!(release.contains("Valid-Until: Thu, 08 Jan 1970 00:00:00 UTC"));
    }

    #[test]
    fn settings_validation() {
        let mut s = settings();
        assert!(s.validate().is_ok());
        s.architectures.push("all".into());
        assert!(s.validate().is_err());
        let mut s = settings();
        s.suite = "../x".into();
        assert!(s.validate().is_err());
        let mut s = settings();
        s.origin = "a\nb".into();
        assert!(s.validate().is_err());
    }
}
