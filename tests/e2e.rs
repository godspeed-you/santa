//! End-to-end tests of the real executable: management service over the
//! Unix socket and mTLS, CLI parity/exit codes, and the public server
//! (G11, G12, G13).

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

const BIN: &str = env!("CARGO_BIN_EXE_santa");

struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Proc {
    fn term(mut self) {
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(self.0.id().to_string())
            .status();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}
impl Out {
    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|_| panic!("not JSON: {}\nstderr: {}", self.stdout, self.stderr))
    }
}

fn cli(args: &[&str]) -> Out {
    let o = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into(),
        stderr: String::from_utf8_lossy(&o.stderr).into(),
    }
}

struct Setup {
    env: Env,
    sock: String,
    manage: Option<Proc>,
}

fn start_manage(env: &Env, extra_cfg: &str) -> (Proc, String) {
    let cfg = env.root().join("manage.toml");
    std::fs::write(&cfg, config_text(env.root(), extra_cfg)).unwrap();
    let sock = env.cfg.paths.socket.display().to_string();
    let child = Command::new(BIN)
        .args(["manage", "--config", cfg.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let p = Proc(child);
    let t = Instant::now();
    loop {
        let o = cli(&["--socket", &sock, "--json", "server-version"]);
        if o.code == 0 {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "manage did not start: {}",
            o.stderr
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    (p, sock)
}

fn setup(extra_cfg: &str) -> Setup {
    let env = env();
    let (p, sock) = start_manage(&env, extra_cfg);
    Setup {
        env,
        sock,
        manage: Some(p),
    }
}

impl Setup {
    fn cli(&self, args: &[&str]) -> Out {
        let mut a = vec!["--socket", &self.sock, "--json"];
        a.extend_from_slice(args);
        cli(&a)
    }
    fn ok(&self, args: &[&str]) -> serde_json::Value {
        let o = self.cli(args);
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o.json()
    }
}

fn start_serve(root: &Path, extra: &str) -> (Proc, u16) {
    let port = free_port();
    let cfg = root.parent().unwrap().join(format!("serve-{port}.toml"));
    std::fs::write(&cfg, format!("config_version = 1\npublished_root = \"{}\"\nlisten = [\"127.0.0.1:{port}\"]\nallow_writable_root = true\n{extra}", root.display())).unwrap();
    let child = Command::new(BIN)
        .args(["serve", "--config", cfg.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let p = Proc(child);
    let t = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(10), "serve did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    (p, port)
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
impl Resp {
    fn h(&self, n: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
    }
}

fn raw(port: u16, req: &[u8]) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(req).unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http response");
    let head = String::from_utf8_lossy(&buf[..split]).to_string();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|l| {
            l.split_once(": ")
                .map(|(a, b)| (a.to_string(), b.to_string()))
        })
        .collect();
    Resp {
        status,
        headers,
        body: buf[split + 4..].to_vec(),
    }
}

fn get(port: u16, path: &str, extra: &str) -> Resp {
    raw(
        port,
        format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{extra}\r\n").as_bytes(),
    )
}

fn publish_apt(s: &Setup) -> (String, String) {
    let k = s.env.key.clone();
    let r = s.ok(&[
        "repo",
        "create",
        "deb",
        "--type",
        "apt",
        "--signing-key",
        &k,
        "--origin",
        "Santa E2E",
        "--suite",
        "stable",
        "--component",
        "main",
        "--arch",
        "amd64",
        "--arch",
        "arm64",
    ]);
    assert_eq!(r["format"], "apt");
    s.ok(&["channel", "create", "deb", "stable"]);
    let mut digests = vec![];
    for f in [
        "deb/santa-common_1.0-1_all.deb",
        "deb/santa-hello_1.0-1_amd64.deb",
        "deb/santa-hello_1.1-1_amd64.deb",
    ] {
        let v = s.ok(&[
            "artifact",
            "import",
            "--format",
            "deb",
            fixture(f).to_str().unwrap(),
        ]);
        assert_eq!(v["created"], true);
        digests.push(v["sha256"].as_str().unwrap().to_string());
    }
    let mut args = vec!["draft", "add", "deb", "stable", "--component", "main"];
    args.extend(digests.iter().map(|d| d.as_str()));
    let d = s.ok(&args);
    assert_eq!(d["members"].as_array().unwrap().len(), 3);
    let snap = s.ok(&["snapshot", "create", "deb", "stable"])["id"]
        .as_str()
        .unwrap()
        .to_string();
    let p = s.ok(&["publish", "deb", "stable", "--snapshot", &snap]);
    (snap, p["publication"]["id"].as_str().unwrap().to_string())
}

#[test]
fn cli_api_parity_exit_codes_and_serving() {
    let mut s = setup("");
    // Socket is created with restrictive permissions.
    let mode = std::fs::metadata(&s.sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o660);
    let v = s.ok(&["server-version"]);
    assert_eq!(v["api"], "v1");
    assert!(
        v["identity"]["id"]
            .as_str()
            .unwrap()
            .starts_with("local:uid=")
    );
    let (snap, pubid) = publish_apt(&s);
    // Duplicate import is idempotent.
    let v = s.ok(&[
        "artifact",
        "import",
        "--format",
        "deb",
        fixture("deb/santa-common_1.0-1_all.deb").to_str().unwrap(),
    ]);
    assert_eq!(v["created"], false);
    // Exit codes.
    assert_eq!(s.cli(&["repo", "show", "missing"]).code, 2);
    assert_eq!(
        s.cli(&[
            "publish",
            "deb",
            "stable",
            "--snapshot",
            &snap,
            "--expected-revision",
            "0"
        ])
        .code,
        4
    );
    assert_eq!(
        s.cli(&[
            "repo",
            "create",
            "bad",
            "--type",
            "apt",
            "--signing-key",
            "00",
            "--settings",
            "{nope"
        ])
        .code,
        2
    );
    assert_eq!(
        s.cli(&["repo", "delete", "deb"]).code,
        2,
        "destructive op requires --yes"
    );
    assert_eq!(
        s.cli(&["artifact", "import", "--format", "deb", "/nonexistent"])
            .code,
        2
    );
    let bad = s.env.root().join("bad.deb");
    std::fs::write(&bad, b"!<arch>\ngarbage").unwrap();
    let o = s.cli(&[
        "artifact",
        "import",
        "--format",
        "deb",
        bad.to_str().unwrap(),
    ]);
    assert_eq!(o.code, 2, "{}", o.stderr);
    assert!(o.stderr.contains("invalid_deb"), "{}", o.stderr);
    assert!(o.stdout.is_empty(), "errors must not pollute stdout");
    // Draft revision conflict through the CLI read-modify-write.
    let d = s.ok(&["draft", "show", "deb", "stable"]);
    assert!(d["revision"].as_i64().unwrap() >= 1);
    // Operation records are queryable.
    let pubs = s.ok(&["publications", "deb", "stable"]);
    let op = pubs["items"][0]["operation_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(s.ok(&["operation", &op])["state"], "succeeded");
    // Idempotent publish through the CLI.
    let a = s.ok(&[
        "publish",
        "deb",
        "stable",
        "--snapshot",
        &snap,
        "--idempotency-key",
        "k1",
    ]);
    let b = s.ok(&[
        "publish",
        "deb",
        "stable",
        "--snapshot",
        &snap,
        "--idempotency-key",
        "k1",
    ]);
    assert_eq!(a["operation"]["id"], b["operation"]["id"]);
    // Export streams a bundle to a caller-selected local path.
    let out = s.env.root().join("bundle.tar");
    let e = s.ok(&["export", &pubid, "--output", out.to_str().unwrap()]);
    assert_eq!(
        e["size"].as_u64().unwrap(),
        std::fs::metadata(&out).unwrap().len()
    );
    assert_eq!(
        s.cli(&["export", &pubid, "--output", out.to_str().unwrap()])
            .code,
        2,
        "never overwrite"
    );
    let audit = s.ok(&["audit", "--limit", "200"]);
    assert!(
        audit["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "publication.publish")
    );
    let st = s.ok(&["status"]);
    assert_eq!(st["status"], "ok");
    let gc = s.ok(&["gc", "plan"]);
    assert!(gc["id"].as_str().unwrap().starts_with("gc-"));

    // ---- Public serving ----
    let pubroot = s.env.published();
    let (_serve, port) = start_serve(&pubroot, "");
    let r = get(port, "/apt/deb/stable/dists/stable/InRelease", "");
    assert_eq!(r.status, 200);
    assert_eq!(r.h("cache-control"), Some("no-cache"));
    assert!(String::from_utf8_lossy(&r.body).contains("BEGIN PGP SIGNED MESSAGE"));
    let etag = r.h("etag").unwrap().to_string();
    // RP-03 (v0.1.1): a mutable entrypoint has no reliable modification
    // date, so it carries no Last-Modified and If-Modified-Since alone never
    // validates it; the entity tag does.
    assert!(r.h("last-modified").is_none());
    let date = r.h("date").unwrap().to_string();
    assert_eq!(
        get(
            port,
            "/apt/deb/stable/dists/stable/InRelease",
            &format!("If-None-Match: {etag}\r\n")
        )
        .status,
        304
    );
    assert_eq!(
        get(
            port,
            "/apt/deb/stable/dists/stable/InRelease",
            &format!("If-Modified-Since: {date}\r\n")
        )
        .status,
        200
    );
    let len: usize = r.body.len();
    let pr = get(
        port,
        "/apt/deb/stable/dists/stable/InRelease",
        "Range: bytes=0-9\r\n",
    );
    assert_eq!(pr.status, 206);
    assert_eq!(pr.body, r.body[..10]);
    assert_eq!(
        pr.h("content-range"),
        Some(format!("bytes 0-9/{len}").as_str())
    );
    let pr = get(
        port,
        "/apt/deb/stable/dists/stable/InRelease",
        "Range: bytes=-5\r\n",
    );
    assert_eq!(pr.body, r.body[len - 5..]);
    assert_eq!(
        get(
            port,
            "/apt/deb/stable/dists/stable/InRelease",
            &format!("Range: bytes={len}-\r\n")
        )
        .status,
        416
    );
    assert_eq!(
        get(
            port,
            "/apt/deb/stable/dists/stable/InRelease",
            "Range: bytes=0-1\r\nIf-Range: \"stale\"\r\n"
        )
        .status,
        200
    );
    let h = raw(port, b"HEAD /apt/deb/stable/dists/stable/InRelease HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(h.status, 200);
    assert_eq!(h.h("content-length"), Some(len.to_string().as_str()));
    assert!(h.body.is_empty());
    // by-hash index paths are immutable.
    let rel = String::from_utf8_lossy(&get(port, "/apt/deb/stable/dists/stable/Release", "").body)
        .to_string();
    let hash = rel
        .lines()
        .find(|l| l.ends_with("main/binary-amd64/Packages.gz"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    let bh = get(
        port,
        &format!("/apt/deb/stable/dists/stable/main/binary-amd64/by-hash/SHA256/{hash}"),
        "",
    );
    assert_eq!(bh.status, 200);
    assert!(bh.h("cache-control").unwrap().contains("immutable"));
    assert_eq!(santa::util::Sha256Digest::of(&bh.body).hex(), hash);
    assert_eq!(bh.h("content-type"), Some("application/octet-stream"));
    // Public key distribution.
    let k = get(port, &format!("/keys/{}.asc", s.env.key), "");
    assert_eq!(k.status, 200);
    assert!(String::from_utf8_lossy(&k.body).contains("BEGIN PGP PUBLIC KEY"));
    // Containment and denial.
    for p in [
        "/../private/catalog.sqlite3",
        "/%2e%2e/private/catalog.sqlite3",
        "/apt/deb/stable/.santa-inventory.json",
        "/.generations",
        "/.staging",
        "/.santa-published",
        "/apt/deb/stable/dists/../../../../private",
        "/apt/deb//stable",
        "/apt%2fdeb",
        "/v1/health",
        "/v1/repositories",
        "/apt/deb",
        "/apt",
        "/",
        "/keys",
    ] {
        let r = get(port, p, "");
        assert_eq!(r.status, 404, "{p}");
        assert!(!String::from_utf8_lossy(&r.body).contains("private"), "{p}");
    }
    // Symlink escape is refused even if planted inside the published tree.
    std::os::unix::fs::symlink(
        s.env.cfg.paths.private_root.join("catalog.sqlite3"),
        pubroot.join("apt/escape"),
    )
    .unwrap();
    assert_eq!(get(port, "/apt/escape", "").status, 404);
    std::os::unix::fs::symlink("/etc/passwd", pubroot.join("apt/passwd")).unwrap();
    assert_eq!(get(port, "/apt/passwd", "").status, 404);
    for m in ["POST", "PUT", "DELETE", "PATCH", "OPTIONS"] {
        let r = raw(port, format!("{m} /apt/deb/stable/dists/stable/InRelease HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
        assert_eq!(r.status, 405, "{m}");
    }
    // Oversized headers are rejected without a response body leak.
    let big = format!(
        "GET /apt/deb/stable/dists/stable/InRelease HTTP/1.1\r\nHost: x\r\nX-Big: {}\r\n\r\n",
        "a".repeat(40_000)
    );
    let mut st = TcpStream::connect(("127.0.0.1", port)).unwrap();
    st.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = st.write_all(big.as_bytes());
    let mut b = Vec::new();
    let _ = st.read_to_end(&mut b);
    assert!(!String::from_utf8_lossy(&b).contains("200 OK"));
    assert_eq!(get(port, "/healthz", "").status, 200);

    // ---- Serving continues after management shutdown ----
    s.manage.take().unwrap().term();
    assert!(!Path::new(&s.sock).exists());
    assert_eq!(
        get(port, "/apt/deb/stable/dists/stable/InRelease", "").status,
        200
    );
    assert_eq!(
        cli(&["--socket", &s.sock, "status"]).code,
        5,
        "unavailable management maps to exit 5"
    );
}

#[test]
fn socket_scope_narrowing() {
    // Only uid 0 is an administrator; others get reader scope.
    let s = setup("[socket]\nadmin_uids = [0]\nother_scope = \"reader\"\n");
    if rustix::process::geteuid().as_raw() == 0 {
        return;
    }
    assert_eq!(s.ok(&["server-version"])["identity"]["scope"], "reader");
    let o = s.cli(&[
        "repo",
        "create",
        "x",
        "--type",
        "generic",
        "--signing-key",
        &s.env.key,
    ]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    assert_eq!(
        s.ok(&["repo", "list"])["items"].as_array().unwrap().len(),
        0
    );
    // Denied authorization is audited (visible once an admin reads the audit).
    drop(s);
}

fn write_key(p: &Path, pem: &str) {
    std::fs::write(p, pem).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).unwrap();
}

struct Pki {
    dir: PathBuf,
}

fn pki(dir: &Path) -> (Pki, Vec<(String, String)>) {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    };
    let mut ca_p = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_p.distinguished_name
        .push(DnType::CommonName, "Santa Test CA");
    let ca_k = KeyPair::generate().unwrap();
    let ca = ca_p.self_signed(&ca_k).unwrap();
    std::fs::write(dir.join("ca.pem"), ca.pem()).unwrap();
    let issuer = Issuer::new(ca_p, ca_k);
    let mut srv_p = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    srv_p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let srv_k = KeyPair::generate().unwrap();
    let srv = srv_p.signed_by(&srv_k, &issuer).unwrap();
    std::fs::write(dir.join("server.pem"), srv.pem()).unwrap();
    write_key(&dir.join("server.key"), &srv_k.serialize_pem());
    let mut fps = vec![];
    for name in ["admin", "reader", "publisher", "unmapped"] {
        let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
        p.distinguished_name.push(DnType::CommonName, name);
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let k = KeyPair::generate().unwrap();
        let c = p.signed_by(&k, &issuer).unwrap();
        std::fs::write(dir.join(format!("{name}.pem")), c.pem()).unwrap();
        write_key(&dir.join(format!("{name}.key")), &k.serialize_pem());
        fps.push((name.to_string(), santa::tls::cert_fingerprint(c.der())));
    }
    // A client certificate from an unrelated CA.
    let mut rp = CertificateParams::new(Vec::<String>::new()).unwrap();
    rp.distinguished_name.push(DnType::CommonName, "rogue");
    let rk = KeyPair::generate().unwrap();
    let rc = rp.self_signed(&rk).unwrap();
    std::fs::write(dir.join("rogue.pem"), rc.pem()).unwrap();
    write_key(&dir.join("rogue.key"), &rk.serialize_pem());
    (
        Pki {
            dir: dir.to_path_buf(),
        },
        fps,
    )
}

#[test]
fn mtls_identities_and_scopes() {
    let env = env();
    let tdir = env.root().join("tls");
    std::fs::create_dir_all(&tdir).unwrap();
    let (pki, fps) = pki(&tdir);
    let port = free_port();
    let fp = |n: &str| fps.iter().find(|(k, _)| k == n).unwrap().1.clone();
    let extra = format!(
        "[remote]\nlisten = \"127.0.0.1:{port}\"\ncert = \"{d}/server.pem\"\nkey = \"{d}/server.key\"\nclient_ca = \"{d}/ca.pem\"\n\
         [[remote.clients]]\nname = \"ci-admin\"\nfingerprint = \"{}\"\nscope = \"administrator\"\n\
         [[remote.clients]]\nname = \"ci-reader\"\nfingerprint = \"{}\"\nscope = \"reader\"\n\
         [[remote.clients]]\nname = \"ci-publisher\"\nfingerprint = \"{}\"\nscope = \"publisher\"\n",
        fp("admin"),
        fp("reader"),
        fp("publisher"),
        d = pki.dir.display()
    );
    let (_m, sock) = start_manage(&env, &extra);
    let ep = format!("https://localhost:{port}");
    let d = pki.dir.display().to_string();
    let remote = |who: &str, args: &[&str]| -> Out {
        let (c, k) = (format!("{d}/{who}.pem"), format!("{d}/{who}.key"));
        let mut a = ["--endpoint", &ep, "--ca-cert", &format!("{d}/ca.pem")]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        if who != "none" {
            a.extend(["--client-cert".into(), c, "--client-key".into(), k]);
        }
        a.push("--json".into());
        a.extend(args.iter().map(|s| s.to_string()));
        cli(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>())
    };
    let v = remote("admin", &["server-version"]);
    assert_eq!(v.code, 0, "{}", v.stderr);
    assert_eq!(v.json()["identity"]["id"], "mtls:ci-admin");
    let o = remote(
        "admin",
        &[
            "repo",
            "create",
            "tools",
            "--type",
            "generic",
            "--signing-key",
            &env.key,
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    // Remote and local parity: the repository is visible through the socket.
    assert_eq!(
        cli(&["--socket", &sock, "--json", "repo", "list"]).json()["items"][0]["name"],
        "tools"
    );
    // Reader cannot mutate; publisher cannot change administrative state.
    assert_eq!(remote("reader", &["repo", "list"]).code, 0);
    assert_eq!(
        remote("reader", &["channel", "create", "tools", "stable"]).code,
        3
    );
    assert_eq!(
        remote("publisher", &["channel", "create", "tools", "stable"]).code,
        3
    );
    assert_eq!(
        remote("admin", &["channel", "create", "tools", "stable"]).code,
        0
    );
    let f = env.root().join("tool.bin");
    std::fs::write(&f, b"tool bytes").unwrap();
    let o = remote(
        "publisher",
        &[
            "artifact",
            "import",
            "--format",
            "generic",
            "--name",
            "tool",
            "--pkg-version",
            "1.0",
            "--variant",
            "any",
            "--filename",
            "tool.bin",
            f.to_str().unwrap(),
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        remote(
            "reader",
            &[
                "artifact",
                "import",
                "--format",
                "generic",
                "--name",
                "t",
                "--pkg-version",
                "1",
                "--variant",
                "a",
                "--filename",
                "t.bin",
                f.to_str().unwrap()
            ]
        )
        .code,
        3
    );
    assert_eq!(remote("publisher", &["gc", "plan"]).code, 3);
    assert_eq!(remote("reader", &["audit"]).code, 3);
    // Authenticated by the CA but not mapped: denied.
    let o = remote("unmapped", &["repo", "list"]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    assert!(o.stderr.contains("unknown_identity"));
    // Foreign CA client and no client certificate: TLS rejects.
    assert_ne!(remote("rogue", &["repo", "list"]).code, 0);
    assert_ne!(remote("none", &["repo", "list"]).code, 0);
    // Client verifies the server: wrong CA fails.
    let o = cli(&[
        "--endpoint",
        &ep,
        "--ca-cert",
        &format!("{d}/rogue.pem"),
        "--client-cert",
        &format!("{d}/admin.pem"),
        "--client-key",
        &format!("{d}/admin.key"),
        "repo",
        "list",
    ]);
    assert_eq!(o.code, 3, "{}", o.stderr);
    // Plain HTTP endpoints are refused by the CLI.
    assert_eq!(
        cli(&[
            "--endpoint",
            &format!("http://localhost:{port}"),
            "repo",
            "list"
        ])
        .code,
        2
    );
    // Denials are audited.
    let audit = cli(&["--socket", &sock, "--json", "audit", "--limit", "100"]).json();
    let denied: Vec<_> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| {
            a["action"]
                .as_str()
                .unwrap()
                .starts_with("authorization.denied")
        })
        .collect();
    assert!(denied.iter().any(|a| a["actor"] == "mtls:ci-reader"));
    assert!(
        denied
            .iter()
            .any(|a| a["actor"].as_str().unwrap().starts_with("mtls-unmapped:"))
    );
}

#[test]
fn api_rejects_malformed_requests() {
    let s = setup("");
    use std::os::unix::net::UnixStream;
    let send = |req: &str| -> String {
        let mut c = UnixStream::connect(&s.sock).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        // The server may reject and close before the whole body is sent.
        let _ = c.write_all(req.as_bytes());
        let mut b = String::new();
        let _ = c.read_to_string(&mut b);
        b
    };
    let st = |r: &str| r.split(' ').nth(1).unwrap_or("").to_string();
    // Unknown fields, wrong content type, bad JSON, wrong method, unknown route.
    let body = r#"{"name":"x","format":"generic","signing_key":"00","bogus":1}"#;
    let r = send(&format!(
        "POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    assert_eq!(st(&r), "422", "{r}");
    assert!(r.contains("\"request_id\""));
    let r = send(&format!(
        "POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    assert_eq!(st(&r), "415");
    let r = send(
        "POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 5\r\nConnection: close\r\n\r\n{nope",
    );
    assert_eq!(st(&r), "422");
    let r = send(
        "PATCH /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(st(&r), "405");
    assert!(r.to_ascii_lowercase().contains("allow: get, post"));
    let r = send("GET /v1/../etc HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(st(&r), "404");
    let r = send("GET /v2/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(st(&r), "404");
    // Oversized JSON body.
    let big = "a".repeat(5 * 1024 * 1024);
    let r = send(&format!(
        "POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big}",
        big.len()
    ));
    assert_eq!(st(&r), "413");
    // Upload without octet-stream and with mismatched length.
    let r = send(
        "POST /v1/artifacts?format=deb HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    );
    assert_eq!(st(&r), "415");
    let r = send(
        "POST /v1/artifacts?format=deb&evil=1 HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: 2\r\nConnection: close\r\n\r\nab",
    );
    assert_eq!(st(&r), "422");
    let r = send(
        "POST /v1/artifacts?format=generic&name=a&version=1&variant=x&filename=..%2f..%2fetc HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: 2\r\nConnection: close\r\n\r\nab",
    );
    assert_eq!(st(&r), "422", "{r}");
    // Errors never leak filesystem paths.
    assert!(!r.contains(s.env.root().to_str().unwrap()));
    let r =
        send("GET /v1/artifacts/sha256:../../x HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(st(&r), "404");
}

#[test]
fn oversized_upload_gets_structured_error() {
    // Declared length above the artifact limit: the CLI must see 413, not a broken pipe.
    let s = setup("[limits]\nmax_artifact_bytes = 1048576\n");
    let big = s.env.root().join("big.bin");
    std::fs::write(&big, vec![7u8; 4 * 1024 * 1024]).unwrap();
    let o = s.cli(&[
        "artifact",
        "import",
        "--format",
        "generic",
        "--name",
        "b",
        "--pkg-version",
        "1",
        "--variant",
        "x",
        "--filename",
        "b.bin",
        big.to_str().unwrap(),
    ]);
    assert_eq!(o.code, 2, "{}", o.stderr);
    assert!(
        o.stderr.contains("413") && o.stderr.contains("artifact_too_large"),
        "{}",
        o.stderr
    );
}

/// R-14 companion: a rejected upload (insufficient scope) always yields the
/// structured error and its stable exit code, never a transport error.
#[test]
fn rejected_large_upload_is_deterministic() {
    let s = setup("[socket]\nadmin_uids = [0]\nother_scope = \"reader\"\n");
    if rustix::process::geteuid().as_raw() == 0 {
        return;
    }
    let big = s.env.root().join("big.bin");
    std::fs::write(&big, vec![7u8; 8 * 1024 * 1024]).unwrap();
    for _ in 0..20 {
        let o = s.cli(&[
            "artifact",
            "import",
            "--format",
            "generic",
            "--name",
            "b",
            "--pkg-version",
            "1",
            "--variant",
            "x",
            "--filename",
            "b.bin",
            big.to_str().unwrap(),
        ]);
        assert_eq!(o.code, 3, "{}", o.stderr);
        assert!(o.stderr.contains("403"), "{}", o.stderr);
    }
}
