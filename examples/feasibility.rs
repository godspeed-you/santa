//! Phase 0 feasibility spike (retained as a tested spike, not production code):
//! builds a signed static APT or RPM-MD repository directory directly from
//! package files using Santa's backend library, with no external tools.
//!
//!   cargo run --example feasibility -- apt <out-dir> <pkg.deb>...
//!   cargo run --example feasibility -- rpm <out-dir> <trusted-key.asc>,... <pkg.rpm>...
//!
//! Writes `<out-dir>/repo/...` and `<out-dir>/repo-key.asc` (public key).

use std::fs;
use std::io::Cursor;
use std::path::Path;

use santa::backend::{GeneratedFile, apt, deb, rpm, rpmmd};
use santa::limits::Limits;
use santa::openpgp::{KeyProfile, SigningKey, TrustSet};
use santa::util::{Sha256Digest, now_unix};

fn write(root: &Path, f: &GeneratedFile) {
    let p = root.join(&f.path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, &f.bytes).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (kind, out) = (&args[0], Path::new(&args[1]));
    let profile = match std::env::var("SANTA_KEY_PROFILE").as_deref() {
        Ok("rsa4096") => KeyProfile::Rsa4096,
        _ => KeyProfile::Ed25519,
    };
    // Ephemeral test key; SANTA_TEST_KEY lets a second run reuse the key of the first.
    let key = match std::env::var("SANTA_TEST_KEY") {
        Ok(p) if !p.is_empty() && Path::new(&p).exists() => {
            SigningKey::from_armored(&fs::read_to_string(p).unwrap()).unwrap()
        }
        Ok(p) if !p.is_empty() => {
            let k = SigningKey::generate("Santa feasibility test key", profile).unwrap();
            fs::write(p, k.secret_armored().unwrap()).unwrap();
            k
        }
        _ => SigningKey::generate("Santa feasibility test key", profile).unwrap(),
    };
    let root = out.join("repo");
    fs::create_dir_all(&root).unwrap();
    fs::write(out.join("repo-key.asc"), key.public_armored().unwrap()).unwrap();
    let now = now_unix();
    let limits = Limits::default();
    match kind.as_str() {
        "apt" => {
            let mut infos = Vec::new();
            for p in &args[2..] {
                let b = fs::read(p).unwrap();
                let i = deb::parse(&mut Cursor::new(&b), b.len() as u64, &limits).unwrap();
                infos.push((i, Sha256Digest::of(&b), b));
            }
            let settings = apt::AptSettings {
                origin: "Santa Feasibility".into(),
                label: "Santa Feasibility".into(),
                suite: "stable".into(),
                codename: "stable".into(),
                components: vec!["main".into()],
                architectures: vec!["amd64".into(), "arm64".into()],
                valid_days: std::env::var("SANTA_VALID_DAYS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(7),
            };
            let issued = std::env::var("SANTA_ISSUED_AT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(now);
            let members: Vec<apt::AptMember<'_>> = infos
                .iter()
                .map(|(i, d, b)| apt::AptMember {
                    component: "main",
                    info: i,
                    sha256: *d,
                    size: b.len() as u64,
                    filename: apt::pool_path(i, d),
                })
                .collect();
            for (m, (_, _, b)) in members.iter().zip(&infos) {
                write(
                    &root,
                    &GeneratedFile::immutable(m.filename.clone(), b.clone()),
                );
            }
            let (files, release) = apt::build(&settings, &members, issued);
            for f in &files {
                write(&root, f);
            }
            for f in apt::sign_release("stable", &release, &key).unwrap() {
                write(&root, &f);
            }
        }
        "rpm" => {
            let mut trust = TrustSet::new();
            for k in args[2].split(',') {
                trust.add_certs(&fs::read(k).unwrap()).unwrap();
            }
            let mut infos = Vec::new();
            for p in &args[3..] {
                let b = fs::read(p).unwrap();
                let i = rpm::parse_and_verify(
                    &mut Cursor::new(&b),
                    b.len() as u64,
                    &limits,
                    &trust,
                    now,
                )
                .unwrap_or_else(|e| panic!("{p}: {e}"));
                infos.push((i, Sha256Digest::of(&b), b));
            }
            infos.sort_by(|a, b| a.0.nevra().cmp(&b.0.nevra()));
            let members: Vec<rpmmd::RpmMember<'_>> = infos
                .iter()
                .map(|(i, d, b)| rpmmd::RpmMember {
                    info: i,
                    sha256: *d,
                    size: b.len() as u64,
                    location: format!(
                        "packages/sha256/{}/{}.rpm",
                        d.hex(),
                        i.nevra().replace(':', "_")
                    ),
                })
                .collect();
            for (m, (_, _, b)) in members.iter().zip(&infos) {
                write(
                    &root,
                    &GeneratedFile::immutable(m.location.clone(), b.clone()),
                );
            }
            let (files, repomd) = rpmmd::build(&members, 1, now);
            for f in &files {
                write(&root, f);
            }
            let sig = key.sign_detached(&repomd).unwrap();
            write(
                &root,
                &GeneratedFile::mutable("repodata/repomd.xml", repomd),
            );
            write(
                &root,
                &GeneratedFile::mutable("repodata/repomd.xml.asc", sig.into_bytes()),
            );
        }
        _ => panic!("unknown kind"),
    }
    println!("{}", key.fingerprint());
}
