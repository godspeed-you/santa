//! RPM-MD (repodata) generation: primary, filelists, other and repomd.xml.
//!
//! Output is deterministic for a given membership and issue time. All text is
//! XML-escaped; characters that are not representable in XML 1.0 cause the
//! package to be rejected at import rather than silently altered.

use std::fmt::Write as _;

use crate::backend::GeneratedFile;
use crate::backend::rpm::{Dep, RpmInfo};
use crate::error::{Error, Result};
use crate::util::Sha256Digest;

pub const NS_COMMON: &str = "http://linux.duke.edu/metadata/common";
pub const NS_RPM: &str = "http://linux.duke.edu/metadata/rpm";
pub const NS_FILELISTS: &str = "http://linux.duke.edu/metadata/filelists";
pub const NS_OTHER: &str = "http://linux.duke.edu/metadata/other";
pub const NS_REPO: &str = "http://linux.duke.edu/metadata/repo";

fn xml_char_ok(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// Rejects package metadata containing characters not representable in XML.
pub fn validate_xml_text(p: &RpmInfo) -> Result<()> {
    let mut all: Vec<&str> = vec![
        &p.name,
        &p.version,
        &p.release,
        &p.arch,
        &p.summary,
        &p.description,
        &p.packager,
        &p.url,
        &p.license,
        &p.vendor,
        &p.group,
        &p.buildhost,
        &p.sourcerpm,
    ];
    for d in p
        .provides
        .iter()
        .chain(&p.requires)
        .chain(&p.conflicts)
        .chain(&p.obsoletes)
        .chain(&p.recommends)
        .chain(&p.suggests)
        .chain(&p.supplements)
        .chain(&p.enhances)
    {
        all.push(&d.name);
        all.push(&d.version);
    }
    for f in &p.files {
        all.push(&f.path);
    }
    for c in &p.changelogs {
        all.push(&c.author);
        all.push(&c.text);
    }
    if all.iter().any(|s| !s.chars().all(xml_char_ok)) {
        return Err(Error::invalid(
            "unsupported_encoding",
            "RPM metadata contains characters not representable in XML",
        ));
    }
    Ok(())
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            '\r' => o.push_str("&#13;"),
            _ => o.push(c),
        }
    }
    o
}

/// Splits `[epoch:]version[-release]` into its parts.
fn evr(s: &str) -> (Option<&str>, &str, Option<&str>) {
    let (e, rest) = match s.split_once(':') {
        Some((e, r)) if !e.is_empty() && e.bytes().all(|c| c.is_ascii_digit()) => (Some(e), r),
        _ => (None, s),
    };
    match rest.rsplit_once('-') {
        Some((v, r)) => (e, v, Some(r)),
        None => (e, rest, None),
    }
}

fn dep_flags(f: u32) -> Option<&'static str> {
    match f & 0x0e {
        2 => Some("LT"),
        4 => Some("GT"),
        8 => Some("EQ"),
        10 => Some("LE"),
        12 => Some("GE"),
        _ => None,
    }
}

const PREREQ_MASK: u32 = (1 << 6) | (1 << 7) | (1 << 9) | (1 << 10);
const RPMLIB: u32 = 1 << 24;

fn write_deps(o: &mut String, element: &str, deps: &[Dep], is_requires: bool) {
    let mut seen: Vec<(&str, u32, &str)> = Vec::new();
    let mut entries = Vec::new();
    for d in deps {
        if is_requires && (d.name.starts_with("rpmlib(") || d.flags & RPMLIB != 0) {
            continue;
        }
        let key = (d.name.as_str(), d.flags & 0x0e, d.version.as_str());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        entries.push(d);
    }
    if entries.is_empty() {
        return;
    }
    let _ = writeln!(o, "    <rpm:{element}>");
    for d in entries {
        let _ = write!(o, "      <rpm:entry name=\"{}\"", esc(&d.name));
        if let (Some(fl), false) = (dep_flags(d.flags), d.version.is_empty()) {
            let (e, v, r) = evr(&d.version);
            let _ = write!(
                o,
                " flags=\"{fl}\" epoch=\"{}\" ver=\"{}\"",
                esc(e.unwrap_or("0")),
                esc(v)
            );
            if let Some(r) = r {
                let _ = write!(o, " rel=\"{}\"", esc(r));
            }
        }
        if is_requires && d.flags & PREREQ_MASK != 0 {
            o.push_str(" pre=\"1\"");
        }
        o.push_str("/>\n");
    }
    let _ = writeln!(o, "    </rpm:{element}>");
}

/// createrepo's primary file-list rule.
fn primary_file(path: &str) -> bool {
    path.starts_with("/etc/") || path.contains("bin/") || path == "/usr/lib/sendmail"
}

fn file_line(o: &mut String, indent: &str, f: &crate::backend::rpm::FileEntry) {
    match f.kind.as_str() {
        "dir" => {
            let _ = writeln!(o, "{indent}<file type=\"dir\">{}</file>", esc(&f.path));
        }
        "ghost" => {
            let _ = writeln!(o, "{indent}<file type=\"ghost\">{}</file>", esc(&f.path));
        }
        _ => {
            let _ = writeln!(o, "{indent}<file>{}</file>", esc(&f.path));
        }
    }
}

/// One package as placed in a channel.
pub struct RpmMember<'a> {
    pub info: &'a RpmInfo,
    pub sha256: Sha256Digest,
    pub size: u64,
    pub location: String,
}

fn version_attrs(p: &RpmInfo) -> String {
    format!(
        "epoch=\"{}\" ver=\"{}\" rel=\"{}\"",
        p.epoch,
        esc(&p.version),
        esc(&p.release)
    )
}

/// File paths that any member requires as a file dependency. They are listed
/// in primary metadata so that clients which do not load filelists by default
/// (DNF >= 4.19, DNF5) can resolve file-based dependencies within the
/// repository.
fn required_paths(members: &[RpmMember<'_>]) -> std::collections::BTreeSet<String> {
    let mut set = std::collections::BTreeSet::new();
    for m in members {
        let p = m.info;
        for d in p
            .requires
            .iter()
            .chain(&p.recommends)
            .chain(&p.suggests)
            .chain(&p.supplements)
            .chain(&p.enhances)
            .chain(&p.conflicts)
            .chain(&p.obsoletes)
        {
            if d.name.starts_with('/') {
                set.insert(d.name.clone());
            }
        }
    }
    set
}

pub fn primary_xml(members: &[RpmMember<'_>]) -> String {
    let required = required_paths(members);
    let mut o = String::new();
    let _ = writeln!(o, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        o,
        "<metadata xmlns=\"{NS_COMMON}\" xmlns:rpm=\"{NS_RPM}\" packages=\"{}\">",
        members.len()
    );
    for m in members {
        let p = m.info;
        let _ = writeln!(o, "<package type=\"rpm\">");
        let _ = writeln!(o, "  <name>{}</name>", esc(&p.name));
        let _ = writeln!(o, "  <arch>{}</arch>", esc(&p.arch));
        let _ = writeln!(o, "  <version {}/>", version_attrs(p));
        let _ = writeln!(
            o,
            "  <checksum type=\"sha256\" pkgid=\"YES\">{}</checksum>",
            m.sha256.hex()
        );
        let _ = writeln!(o, "  <summary>{}</summary>", esc(&p.summary));
        let _ = writeln!(o, "  <description>{}</description>", esc(&p.description));
        let _ = writeln!(o, "  <packager>{}</packager>", esc(&p.packager));
        let _ = writeln!(o, "  <url>{}</url>", esc(&p.url));
        let _ = writeln!(
            o,
            "  <time file=\"{}\" build=\"{}\"/>",
            p.build_time, p.build_time
        );
        let _ = writeln!(
            o,
            "  <size package=\"{}\" installed=\"{}\" archive=\"{}\"/>",
            m.size, p.installed_size, p.archive_size
        );
        let _ = writeln!(o, "  <location href=\"{}\"/>", esc(&m.location));
        let _ = writeln!(o, "  <format>");
        let _ = writeln!(o, "    <rpm:license>{}</rpm:license>", esc(&p.license));
        let _ = writeln!(o, "    <rpm:vendor>{}</rpm:vendor>", esc(&p.vendor));
        let _ = writeln!(o, "    <rpm:group>{}</rpm:group>", esc(&p.group));
        let _ = writeln!(
            o,
            "    <rpm:buildhost>{}</rpm:buildhost>",
            esc(&p.buildhost)
        );
        let _ = writeln!(
            o,
            "    <rpm:sourcerpm>{}</rpm:sourcerpm>",
            esc(&p.sourcerpm)
        );
        let _ = writeln!(
            o,
            "    <rpm:header-range start=\"{}\" end=\"{}\"/>",
            p.header_start, p.header_end
        );
        write_deps(&mut o, "provides", &p.provides, false);
        write_deps(&mut o, "requires", &p.requires, true);
        write_deps(&mut o, "conflicts", &p.conflicts, false);
        write_deps(&mut o, "obsoletes", &p.obsoletes, false);
        write_deps(&mut o, "suggests", &p.suggests, false);
        write_deps(&mut o, "enhances", &p.enhances, false);
        write_deps(&mut o, "recommends", &p.recommends, false);
        write_deps(&mut o, "supplements", &p.supplements, false);
        for f in p
            .files
            .iter()
            .filter(|f| primary_file(&f.path) || required.contains(&f.path))
        {
            file_line(&mut o, "    ", f);
        }
        let _ = writeln!(o, "  </format>");
        let _ = writeln!(o, "</package>");
    }
    o.push_str("</metadata>\n");
    o
}

pub fn filelists_xml(members: &[RpmMember<'_>]) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        o,
        "<filelists xmlns=\"{NS_FILELISTS}\" packages=\"{}\">",
        members.len()
    );
    for m in members {
        let p = m.info;
        let _ = writeln!(
            o,
            "<package pkgid=\"{}\" name=\"{}\" arch=\"{}\">",
            m.sha256.hex(),
            esc(&p.name),
            esc(&p.arch)
        );
        let _ = writeln!(o, "  <version {}/>", version_attrs(p));
        for f in &p.files {
            file_line(&mut o, "  ", f);
        }
        let _ = writeln!(o, "</package>");
    }
    o.push_str("</filelists>\n");
    o
}

pub fn other_xml(members: &[RpmMember<'_>]) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        o,
        "<otherdata xmlns=\"{NS_OTHER}\" packages=\"{}\">",
        members.len()
    );
    for m in members {
        let p = m.info;
        let _ = writeln!(
            o,
            "<package pkgid=\"{}\" name=\"{}\" arch=\"{}\">",
            m.sha256.hex(),
            esc(&p.name),
            esc(&p.arch)
        );
        let _ = writeln!(o, "  <version {}/>", version_attrs(p));
        for c in &p.changelogs {
            let _ = writeln!(
                o,
                "  <changelog author=\"{}\" date=\"{}\">{}</changelog>",
                esc(&c.author),
                c.date,
                esc(&c.text)
            );
        }
        let _ = writeln!(o, "</package>");
    }
    o.push_str("</otherdata>\n");
    o
}

/// Deterministic gzip (no file name, zero mtime).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::new(9));
    // Writing into a Vec cannot fail.
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

/// Generates repodata files (unsigned). Returns the files and `repomd.xml`.
/// `members` must already be in canonical order.
pub fn build(
    members: &[RpmMember<'_>],
    revision: u64,
    issued_at: i64,
) -> (Vec<GeneratedFile>, Vec<u8>) {
    let mut files = Vec::new();
    let mut repomd = String::new();
    let _ = writeln!(repomd, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        repomd,
        "<repomd xmlns=\"{NS_REPO}\" xmlns:rpm=\"{NS_RPM}\">"
    );
    let _ = writeln!(repomd, "  <revision>{revision}</revision>");
    for (kind, xml) in [
        ("primary", primary_xml(members)),
        ("filelists", filelists_xml(members)),
        ("other", other_xml(members)),
    ] {
        let open = xml.into_bytes();
        let gz = gzip(&open);
        let gz_d = Sha256Digest::of(&gz);
        let open_d = Sha256Digest::of(&open);
        let href = format!("repodata/{}-{kind}.xml.gz", gz_d.hex());
        let _ = writeln!(repomd, "  <data type=\"{kind}\">");
        let _ = writeln!(
            repomd,
            "    <checksum type=\"sha256\">{}</checksum>",
            gz_d.hex()
        );
        let _ = writeln!(
            repomd,
            "    <open-checksum type=\"sha256\">{}</open-checksum>",
            open_d.hex()
        );
        let _ = writeln!(repomd, "    <location href=\"{href}\"/>");
        let _ = writeln!(repomd, "    <timestamp>{issued_at}</timestamp>");
        let _ = writeln!(repomd, "    <size>{}</size>", gz.len());
        let _ = writeln!(repomd, "    <open-size>{}</open-size>", open.len());
        let _ = writeln!(repomd, "  </data>");
        files.push(GeneratedFile::immutable(href, gz));
    }
    repomd.push_str("</repomd>\n");
    (files, repomd.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_and_evr() {
        assert_eq!(esc("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
        assert_eq!(evr("1:2.0-3"), (Some("1"), "2.0", Some("3")));
        assert_eq!(evr("2.0"), (None, "2.0", None));
        assert_eq!(dep_flags(12), Some("GE"));
        assert_eq!(dep_flags(0), None);
    }

    #[test]
    fn gzip_deterministic() {
        assert_eq!(gzip(b"hello"), gzip(b"hello"));
    }
}
