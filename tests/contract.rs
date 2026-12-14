//! OpenAPI contract check (G11): every documented path/method is routed by
//! the implementation, undocumented methods on documented paths return 405,
//! and undocumented paths return 404. Exercised against the real server.

mod common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

/// Minimal reader for the constrained YAML layout of docs/openapi.yaml:
/// two-space indented path keys under `paths:` and four-space method keys.
fn documented() -> BTreeMap<String, Vec<String>> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/openapi.yaml"),
    )
    .unwrap();
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut in_paths = false;
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if line == "paths:" {
            in_paths = true;
            continue;
        }
        if in_paths && !line.starts_with(' ') && !line.is_empty() {
            break;
        }
        if !in_paths {
            continue;
        }
        if let Some(p) = line.strip_prefix("  /") {
            let p = format!("/{}", p.trim_end_matches(':'));
            out.insert(p.clone(), vec![]);
            cur = Some(p);
        } else if let Some(m) = line.strip_prefix("    ").and_then(|l| l.split(':').next()) {
            if ["get", "post", "put", "delete", "patch"].contains(&m) {
                out.get_mut(cur.as_ref().unwrap())
                    .unwrap()
                    .push(m.to_uppercase());
            }
        }
    }
    out
}

fn request(sock: &str, method: &str, path: &str) -> (u16, String) {
    let mut c = UnixStream::connect(sock).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = if matches!(method, "POST" | "PUT") {
        "{}"
    } else {
        ""
    };
    let ct = if body.is_empty() {
        ""
    } else {
        "Content-Type: application/json\r\n"
    };
    let _ = c.write_all(format!("{method} {path} HTTP/1.1\r\nHost: x\r\n{ct}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    let mut b = String::new();
    let _ = c.read_to_string(&mut b);
    let status = b
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, b)
}

#[test]
fn openapi_matches_routes() {
    let doc = documented();
    assert!(
        doc.len() >= 24,
        "expected the full minimum API surface, got {}",
        doc.len()
    );
    for required in [
        "/v1/health",
        "/v1/version",
        "/v1/repositories",
        "/v1/repositories/{repo}",
        "/v1/repositories/{repo}/channels",
        "/v1/repositories/{repo}/channels/{channel}",
        "/v1/artifacts",
        "/v1/artifacts/{sha256}",
        "/v1/repositories/{repo}/channels/{channel}/draft",
        "/v1/repositories/{repo}/snapshots",
        "/v1/repositories/{repo}/snapshots/{snapshot}",
        "/v1/repositories/{repo}/channels/{channel}/promote",
        "/v1/repositories/{repo}/channels/{channel}/publish",
        "/v1/repositories/{repo}/channels/{channel}/rollback",
        "/v1/repositories/{repo}/channels/{channel}/publications",
        "/v1/operations/{id}",
        "/v1/publications/{id}/export",
        "/v1/gc/plan",
        "/v1/gc/apply",
        "/v1/audit",
        "/v1/keys",
    ] {
        assert!(
            doc.contains_key(required),
            "spec S-081 path {required} missing from OpenAPI"
        );
    }
    let env = env();
    let cfg = env.root().join("manage.toml");
    std::fs::write(&cfg, config_text(env.root(), "")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_santa"))
        .args(["manage", "--config", cfg.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let sock = env.cfg.paths.socket.display().to_string();
    let t = Instant::now();
    while UnixStream::connect(&sock).is_err() {
        assert!(t.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    let concrete = |p: &str| {
        p.replace("{repo}", "r1")
            .replace("{channel}", "c1")
            .replace("{snapshot}", "snap-00000000000000000000000000000000")
            .replace("{sha256}", &format!("sha256:{}", "0".repeat(64)))
            .replace("{id}", "pub-00")
    };
    for (path, methods) in &doc {
        let p = concrete(path);
        for m in methods {
            let (st, body) = request(&sock, m, &p);
            // Routed: anything but the generic unknown-resource 404 or 405.
            let generic_404 = st == 404 && body.contains("\"code\":\"not_found\"");
            assert!(
                !generic_404 && st != 405 && st != 0,
                "{m} {path} not routed: {st} {body}"
            );
        }
        for m in ["GET", "POST", "PUT", "DELETE", "PATCH"] {
            if !methods.iter().any(|x| x == m) {
                let (st, body) = request(&sock, m, &p);
                assert!(
                    st == 405 || (st == 404 && !body.contains("\"code\":\"not_found\"")),
                    "{m} {path} undocumented but returned {st}"
                );
            }
        }
    }
    let (st, _) = request(&sock, "GET", "/v1/undocumented");
    assert_eq!(st, 404);
    let _ = child.kill();
    let _ = child.wait();
}
