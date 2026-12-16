//! v0.1.1 maintenance regressions (SANTA-SPEC-01 §18.3, gates M01, M02,
//! M04): RP-01 digest normalization, RP-03 HTTP validators, MB-2 retry
//! exhaustion. Real `santa manage` / `santa serve` processes and the CLI.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;
use sha2::Digest;

const BIN: &str = env!("CARGO_BIN_EXE_santa");

struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
    _manage: Proc,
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

/// Starts `santa manage`; waits until the socket answers (any HTTP status).
fn start_manage(extra_cfg: &str) -> Setup {
    let env = env();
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
    while unix_get(&sock, "/v1/version").is_none() {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "manage did not start"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    Setup {
        env,
        sock,
        _manage: p,
    }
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
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

fn parse_resp(buf: &[u8], head_only: bool) -> Resp {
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
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(": ")
                .map(|(a, b)| (a.to_string(), b.to_string()))
        })
        .collect();
    let mut body = buf[split + 4..].to_vec();
    let chunked = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.eq_ignore_ascii_case("chunked")
    });
    if chunked && !head_only {
        let mut out = Vec::new();
        let mut rest = &body[..];
        loop {
            let nl = rest.windows(2).position(|w| w == b"\r\n").unwrap();
            let n = usize::from_str_radix(std::str::from_utf8(&rest[..nl]).unwrap().trim(), 16)
                .unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&rest[nl + 2..nl + 2 + n]);
            rest = &rest[nl + 2 + n + 2..];
        }
        body = out;
    }
    Resp {
        status,
        headers,
        body,
    }
}

fn unix_get(sock: &str, path: &str) -> Option<Resp> {
    let mut s = UnixStream::connect(sock).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .ok()?;
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    (!buf.is_empty()).then(|| parse_resp(&buf, false))
}

fn http(port: u16, method: &str, path: &str, extra: &str) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(
        format!("{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{extra}\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    parse_resp(&buf, method == "HEAD")
}

fn start_serve(root: &Path, envs: &[(&str, &str)]) -> (Proc, u16, PathBuf) {
    let port = free_port();
    let dir = root.parent().unwrap();
    let cfg = dir.join(format!("serve-{port}.toml"));
    let log = dir.join(format!("serve-{port}.log"));
    std::fs::write(&cfg, format!("config_version = 1\npublished_root = \"{}\"\nlisten = [\"127.0.0.1:{port}\"]\nallow_writable_root = true\n", root.display())).unwrap();
    let mut c = Command::new(BIN);
    c.args(["serve", "--config", cfg.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap());
    for (k, v) in envs {
        c.env(k, v);
    }
    let p = Proc(c.spawn().unwrap());
    let t = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(10), "serve did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    (p, port, log)
}

fn sha256_hex(b: &[u8]) -> String {
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn generic_repo(s: &Setup) -> Vec<String> {
    s.ok(&[
        "repo",
        "create",
        "gen",
        "--type",
        "generic",
        "--signing-key",
        &s.env.key,
    ]);
    s.ok(&["channel", "create", "gen", "stable"]);
    let mut d = Vec::new();
    for (name, body) in [("a", "first artifact\n"), ("b", "second artifact\n")] {
        let f = s.env.root().join(format!("{name}.txt"));
        std::fs::write(&f, body).unwrap();
        let v = s.ok(&[
            "artifact",
            "import",
            "--format",
            "generic",
            "--name",
            name,
            "--pkg-version",
            "1",
            "--variant",
            "any",
            "--filename",
            &format!("{name}.txt"),
            f.to_str().unwrap(),
        ]);
        d.push(v["sha256"].as_str().unwrap().to_string());
    }
    d
}

fn snapshot(s: &Setup) -> String {
    s.ok(&["snapshot", "create", "gen", "stable"])["id"]
        .as_str()
        .unwrap()
        .to_string()
}

// ---------------------------------------------------------------- RP-01 --

/// RP-01 / M01: `santa artifact show` accepts the bare and the documented
/// `sha256:` form, identically through the CLI and the API path; malformed
/// input is rejected locally before any request; absent digests keep the
/// documented not-found result.
#[test]
fn rp01_artifact_show_accepts_both_digest_forms() {
    let s = start_manage("");
    let d = generic_repo(&s)[0].clone();
    let hex = d.strip_prefix("sha256:").unwrap().to_string();
    assert_eq!(hex.len(), 64);

    // CLI: both forms, same artifact, same JSON shape, exit 0.
    let bare = s.ok(&["artifact", "show", &hex]);
    let pref = s.ok(&["artifact", "show", &d]);
    assert_eq!(bare, pref);
    assert_eq!(
        bare["sha256"],
        d.as_str(),
        "canonical storage identity unchanged"
    );
    // Human output too.
    let o = cli(&["--socket", &s.sock, "artifact", "show", &d]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains(&hex));

    // API path: literal `sha256:` and bare form return the same artifact.
    let a1 = unix_get(&s.sock, &format!("/v1/artifacts/{hex}")).unwrap();
    let a2 = unix_get(&s.sock, &format!("/v1/artifacts/{d}")).unwrap();
    assert_eq!((a1.status, a2.status), (200, 200));
    assert_eq!(a1.json(), a2.json());
    assert_eq!(a1.json(), bare);

    // Malformed input: rejected by the CLI with exit 2 (invalid input)
    // before any connection — proven with a socket that does not exist
    // (a request would have failed with exit 5, unavailable).
    let nosock = s.env.root().join("no-such.sock");
    let upper = hex.to_uppercase();
    let sha512 = format!("sha512:{hex}");
    let doubled = format!("sha256:{d}");
    let short = format!("sha256:{}", &hex[..63]);
    let long = format!("{hex}0");
    let with_path = format!("{hex}/../../x");
    let with_query = format!("{hex}?format=deb");
    let encoded = format!("sha256%3A{hex}");
    let spaced = format!(" {hex}");
    for bad in [
        upper.as_str(),
        &format!("SHA256:{hex}"),
        &sha512,
        &doubled,
        &short,
        &long,
        "sha256:",
        "",
        &with_path,
        &with_query,
        &encoded,
        &spaced,
        "../../../../etc/passwd",
    ] {
        let o = cli(&[
            "--socket",
            nosock.to_str().unwrap(),
            "--json",
            "artifact",
            "show",
            bad,
        ]);
        assert_eq!(o.code, 2, "{bad:?}: {} {}", o.stdout, o.stderr);
        assert!(o.stderr.contains("invalid_digest"), "{bad:?}: {}", o.stderr);
        assert!(o.stdout.is_empty(), "no JSON result for {bad:?}");
    }

    // Valid but absent digest: documented not-found (HTTP 404, exit 2), both forms.
    let absent = "0".repeat(64);
    for form in [absent.clone(), format!("sha256:{absent}")] {
        let o = s.cli(&["artifact", "show", &form]);
        assert_eq!(o.code, 2, "{}", o.stderr);
        assert!(o.stderr.contains("artifact_not_found"), "{}", o.stderr);
        let r = unix_get(&s.sock, &format!("/v1/artifacts/{form}")).unwrap();
        assert_eq!(r.status, 404);
        assert_eq!(r.json()["error"]["code"], "artifact_not_found");
    }

    // API boundary: forms outside the grammar never reach the catalog.
    for (path, status, code) in [
        (format!("/v1/artifacts/sha256%3A{hex}"), 404, "not_found"),
        (format!("/v1/artifacts/SHA256:{hex}"), 422, "invalid_digest"),
        (format!("/v1/artifacts/{upper}"), 422, "invalid_digest"),
        (format!("/v1/artifacts/sha512:{hex}"), 422, "invalid_digest"),
        (format!("/v1/artifacts/{hex}/extra"), 404, "not_found"),
        (format!("/v1/artifacts/{hex}/..%2F..%2Fx"), 404, "not_found"),
        ("/v1/artifacts/".to_string(), 404, "not_found"),
    ] {
        let r = unix_get(&s.sock, &path).unwrap();
        assert_eq!(r.status, status, "{path}");
        assert_eq!(r.json()["error"]["code"], code, "{path}");
    }
}

/// RP-01 / M01: authorization is unchanged — a local peer without a scope
/// is denied (exit 3, HTTP 403) for both digest forms.
#[test]
fn rp01_artifact_show_authorization_unchanged() {
    if rustix::process::geteuid().as_raw() == 0 {
        return; // root is the administrator in this configuration
    }
    // Only uid 0 is an administrator; other peers get no scope.
    let s = start_manage("[socket]\nadmin_uids = [0]\n");
    let hex = "1".repeat(64);
    for form in [hex.clone(), format!("sha256:{hex}")] {
        let o = s.cli(&["artifact", "show", &form]);
        assert_eq!(o.code, 3, "{form}: {}", o.stderr);
        let r = unix_get(&s.sock, &format!("/v1/artifacts/{form}")).unwrap();
        assert_eq!(r.status, 403, "{form}");
    }
}

// ---------------------------------------------------------------- RP-03 --

fn http_date_secs(v: &str) -> i64 {
    santa::util::parse_http_date(v).unwrap_or_else(|| panic!("not an IMF-fixdate: {v}"))
}

/// Asserts the RP-03 invariants of every successful response: a Date, and
/// a Last-Modified (if any) that is not later than it.
fn check_dates(r: &Resp) {
    let date = http_date_secs(r.h("date").expect("Date header"));
    if let Some(lm) = r.h("last-modified") {
        assert!(
            http_date_secs(lm) <= date,
            "Last-Modified {lm} later than Date"
        );
    }
}

/// RP-03 / M02: rapid publications, rollback and refresh within about one
/// second never yield a false 304 for mutable metadata, `Last-Modified` is
/// never later than `Date`, `If-None-Match` takes precedence, and bodies are
/// the current published bytes (verified by digest), for GET and HEAD.
#[test]
fn rp03_validators_across_rapid_publications() {
    let s = start_manage("");
    let d = generic_repo(&s);
    s.ok(&["draft", "add", "gen", "stable", &d[0]]);
    let snap_a = snapshot(&s);
    s.ok(&["draft", "add", "gen", "stable", &d[1]]);
    let snap_b = snapshot(&s);
    let pubroot = s.env.published();
    let (_serve, port, _) = start_serve(&pubroot, &[]);
    let m = "/generic/gen/stable/manifest.json";
    let on_disk = || std::fs::read(pubroot.join("generic/gen/stable/manifest.json")).unwrap();

    let mut prev: Option<(String, Vec<u8>, String)> = None;
    let mut etags = Vec::new();
    let steps: Vec<Vec<&str>> = vec![
        vec!["publish", "gen", "stable", "--snapshot", &snap_a],
        vec!["publish", "gen", "stable", "--snapshot", &snap_b],
        vec!["rollback", "gen", "stable", "--snapshot", &snap_a],
        vec!["publish", "gen", "stable", "--snapshot", &snap_b],
        vec!["publish", "gen", "stable", "--refresh"],
    ];
    let t0 = Instant::now();
    for step in &steps {
        s.ok(step);
        let cur = on_disk();
        let r = http(port, "GET", m, "");
        assert_eq!(r.status, 200, "{step:?}");
        check_dates(&r);
        assert_eq!(r.h("cache-control"), Some("no-cache"));
        assert!(
            r.h("last-modified").is_none(),
            "mutable entrypoints carry no Last-Modified"
        );
        assert_eq!(
            sha256_hex(&r.body),
            sha256_hex(&cur),
            "{step:?}: current bytes"
        );
        let etag = r.h("etag").unwrap().to_string();
        assert!(
            !etags.contains(&etag),
            "{step:?}: every generation is a new representation"
        );
        etags.push(etag.clone());
        // Current tag: 304 without body, same tag, GET and HEAD.
        for method in ["GET", "HEAD"] {
            let n = http(port, method, m, &format!("If-None-Match: {etag}\r\n"));
            assert_eq!(n.status, 304, "{method} {step:?}");
            assert!(n.body.is_empty());
            assert_eq!(n.h("etag"), Some(etag.as_str()));
            check_dates(&n);
        }
        if let Some((old_etag, old_body, old_date)) = &prev {
            // Stale tag (previous generation, same second or not): fresh 200.
            let r = http(port, "GET", m, &format!("If-None-Match: {old_etag}\r\n"));
            assert_eq!(r.status, 200, "{step:?}: stale ETag must not validate");
            assert_eq!(sha256_hex(&r.body), sha256_hex(&cur));
            let h = http(port, "HEAD", m, &format!("If-None-Match: {old_etag}\r\n"));
            assert_eq!(h.status, 200);
            assert_eq!(h.h("content-length"), Some(cur.len().to_string().as_str()));
            assert!(h.body.is_empty());
            // Timestamp-only validation (the previous response's Date, as a
            // client cache would send it) never yields 304 here.
            let r = http(
                port,
                "GET",
                m,
                &format!("If-Modified-Since: {old_date}\r\n"),
            );
            assert_eq!(r.status, 200, "{step:?}: If-Modified-Since alone");
            assert_eq!(sha256_hex(&r.body), sha256_hex(&cur));
            if old_body != &cur {
                assert_ne!(sha256_hex(&r.body), sha256_hex(old_body));
            }
            // Combined: If-None-Match decides (RFC 9110 §13.2.2).
            let far = santa::util::http_date(santa::util::now_unix() + 86_400);
            let r = http(
                port,
                "GET",
                m,
                &format!("If-None-Match: {old_etag}\r\nIf-Modified-Since: {far}\r\n"),
            );
            assert_eq!(r.status, 200, "stale ETag + future IMS");
            let r = http(
                port,
                "GET",
                m,
                &format!(
                    "If-None-Match: {etag}\r\nIf-Modified-Since: Thu, 01 Jan 1970 00:00:00 GMT\r\n"
                ),
            );
            assert_eq!(r.status, 304, "current ETag + old IMS");
        }
        prev = Some((etag, cur, r.h("date").unwrap().to_string()));
    }
    // The sequence normally completes within a few seconds; several steps
    // share a second, which is exactly the case D-11 used to paper over.
    eprintln!("5 publications in {:?}", t0.elapsed());
}

/// RP-03 / M02: immutable content-addressed paths keep `Last-Modified`
/// (clamped to `Date` for future filesystem mtimes, equivalent to a clock
/// moved backwards), date validation, `If-Range` and ranges.
#[test]
fn rp03_immutable_paths_and_future_mtimes() {
    let s = start_manage("");
    let d = generic_repo(&s);
    s.ok(&["draft", "add", "gen", "stable", &d[0]]);
    let snap = snapshot(&s);
    s.ok(&["publish", "gen", "stable", "--snapshot", &snap]);
    let pubroot = s.env.published();
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(pubroot.join("generic/gen/stable/manifest.json")).unwrap(),
    )
    .unwrap();
    let url = manifest["artifacts"][0]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/generic/gen/stable/{url}");
    let (_serve, port, _) = start_serve(&pubroot, &[]);
    let r = http(port, "GET", &path, "");
    assert_eq!(r.status, 200, "{path}");
    assert_eq!(r.body, b"first artifact\n");
    assert_eq!(
        r.h("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    check_dates(&r);
    let lm = r
        .h("last-modified")
        .expect("immutable path has Last-Modified")
        .to_string();
    let etag = r.h("etag").unwrap().to_string();
    let lm_s = http_date_secs(&lm);
    for (extra, want) in [
        (format!("If-Modified-Since: {lm}\r\n"), 304),
        (
            format!(
                "If-Modified-Since: {}\r\n",
                santa::util::http_date(lm_s - 1)
            ),
            200,
        ),
        (format!("If-None-Match: {etag}\r\n"), 304),
        (
            format!("If-None-Match: \"other\"\r\nIf-Modified-Since: {lm}\r\n"),
            200,
        ),
    ] {
        for method in ["GET", "HEAD"] {
            let x = http(port, method, &path, &extra);
            assert_eq!(x.status, want, "{method} {extra}");
            check_dates(&x);
        }
    }
    let x = http(
        port,
        "GET",
        &path,
        &format!("Range: bytes=0-4\r\nIf-Range: {lm}\r\n"),
    );
    assert_eq!((x.status, x.body.as_slice()), (206, &b"first"[..]));
    let x = http(
        port,
        "GET",
        &path,
        &format!("Range: bytes=0-4\r\nIf-Range: {etag}\r\n"),
    );
    assert_eq!(x.status, 206);
    let x = http(
        port,
        "GET",
        &path,
        &format!(
            "Range: bytes=0-4\r\nIf-Range: {}\r\n",
            santa::util::http_date(lm_s - 1)
        ),
    );
    assert_eq!(
        (x.status, x.body.as_slice()),
        (200, &b"first artifact\n"[..])
    );

    // Future filesystem mtimes (a clock that moved backwards after the
    // files were written): Last-Modified is clamped to Date; mutable files
    // still carry none.
    let future = santa::util::now_unix() + 30 * 86_400;
    let real = |rel: &str| std::fs::canonicalize(pubroot.join(rel)).unwrap();
    for rel in [
        format!("generic/gen/stable/{url}"),
        "generic/gen/stable/manifest.json".to_string(),
    ] {
        let st = Command::new("touch")
            .args(["-h", "-d", &format!("@{future}")])
            .arg(real(&rel))
            .status()
            .unwrap();
        assert!(st.success());
    }
    let r = http(port, "GET", &path, "");
    check_dates(&r);
    assert_eq!(r.h("last-modified"), r.h("date"), "clamped to Date");
    let m = http(port, "GET", "/generic/gen/stable/manifest.json", "");
    check_dates(&m);
    assert!(m.h("last-modified").is_none());
    let ims = santa::util::http_date(future + 1);
    let m = http(
        port,
        "GET",
        "/generic/gen/stable/manifest.json",
        &format!("If-Modified-Since: {ims}\r\n"),
    );
    assert_eq!(m.status, 200, "future IMS cannot validate mutable metadata");
}

/// RP-03: publication no longer invents future timestamps (D-11
/// superseded): after many publications within the same second, no
/// published file has an mtime later than the clock.
#[test]
fn rp03_publication_never_writes_future_mtimes() {
    use std::os::unix::fs::MetadataExt;
    let s = start_manage("");
    let d = generic_repo(&s);
    s.ok(&["draft", "add", "gen", "stable", &d[0]]);
    let snap = snapshot(&s);
    for _ in 0..6 {
        s.ok(&["publish", "gen", "stable", "--snapshot", &snap]);
    }
    let now = santa::util::now_unix();
    let mut n = 0;
    let mut stack = vec![s.env.published()];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).unwrap() {
            let e = e.unwrap();
            let m = std::fs::symlink_metadata(e.path()).unwrap();
            assert!(
                m.mtime() <= now,
                "{} has a future mtime",
                e.path().display()
            );
            n += 1;
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    assert!(n > 10);
}

// ----------------------------------------------------------------- MB-2 --

fn serve_tree() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(d.path()).unwrap();
    let p = base.join("pub");
    std::fs::create_dir_all(p.join(".generations/generic/r/c/g1/files")).unwrap();
    std::fs::write(
        p.join(".generations/generic/r/c/g1/files/a.txt"),
        b"hello\n",
    )
    .unwrap();
    std::fs::create_dir_all(p.join("generic/r")).unwrap();
    std::os::unix::fs::symlink("../../.generations/generic/r/c/g1", p.join("generic/r/c")).unwrap();
    std::fs::write(base.join("outside.txt"), b"outside secret\n").unwrap();
    std::os::unix::fs::symlink(base.join("outside.txt"), p.join("generic/escape.txt")).unwrap();
    std::os::unix::fs::symlink("../../outside.txt", p.join("generic/escape-rel.txt")).unwrap();
    (d, p)
}

fn beneath_mode(log: &Path) -> bool {
    let t = Instant::now();
    loop {
        let l = std::fs::read_to_string(log).unwrap_or_default();
        if l.contains("openat2-resolve-beneath") {
            return true;
        }
        if l.contains("beneath-walk-fallback") || t.elapsed() > Duration::from_secs(5) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// MB-2 / M04: deterministic exhaustion of the bounded openat2 retry gives
/// a bounded, non-cacheable 503 without validators or private paths;
/// eventual success within the bound serves the file; genuine absence and
/// containment refusals stay 404; health is unaffected.
#[test]
fn mb2_retry_exhaustion_is_transient_503() {
    let (_d, p) = serve_tree();
    let root = p.display().to_string();
    // Every lookup attempt reports EAGAIN (more than the 32-attempt bound).
    let (_s, port, log) = start_serve(&p, &[("SANTA_FAULT", "serve.openat2_eagain:1000")]);
    if !beneath_mode(&log) {
        eprintln!("SKIP: openat2 unavailable on this host (fallback mode has no EAGAIN race)");
        return;
    }
    for method in ["GET", "HEAD"] {
        let r = http(port, method, "/generic/r/c/files/a.txt", "");
        assert_eq!(r.status, 503, "{method}");
        assert_eq!(r.h("cache-control"), Some("no-store"));
        assert_eq!(r.h("retry-after"), Some("1"));
        assert!(r.h("etag").is_none() && r.h("last-modified").is_none());
        assert!(r.h("content-range").is_none());
        if method == "GET" {
            assert_eq!(r.body, b"temporarily unavailable\n");
        } else {
            assert!(r.body.is_empty());
        }
        let all = format!("{:?}{}", r.headers, String::from_utf8_lossy(&r.body));
        assert!(!all.contains(&root) && !all.contains(".generations"));
    }
    // Conditional and range requests do not change the outcome.
    let r = http(
        port,
        "GET",
        "/generic/r/c/files/a.txt",
        "Range: bytes=0-1\r\nIf-None-Match: *\r\n",
    );
    assert_eq!(r.status, 503);
    assert_eq!(http(port, "GET", "/healthz", "").status, 200);
    // Rejected-by-grammar paths never reach the lookup: still 404.
    assert_eq!(
        http(port, "GET", "/generic/r/c/../c/files/a.txt", "").status,
        404
    );
    drop(_s);

    // 31 EAGAIN then success: served, with the right bytes.
    let (_s, port, _) = start_serve(&p, &[("SANTA_FAULT", "serve.openat2_eagain:31")]);
    let r = http(port, "GET", "/generic/r/c/files/a.txt", "");
    assert_eq!((r.status, r.body.as_slice()), (200, &b"hello\n"[..]));
    drop(_s);

    // No fault: absent paths stay 404, escapes stay denied (404), content never leaks.
    let (_s, port, _) = start_serve(&p, &[]);
    assert_eq!(
        http(port, "GET", "/generic/r/c/files/a.txt", "").status,
        200
    );
    for path in [
        "/generic/r/c/files/absent.txt",
        "/generic/r/absent/files/a.txt",
        "/generic/escape.txt",
        "/generic/escape-rel.txt",
    ] {
        let r = http(port, "GET", path, "");
        assert_eq!(r.status, 404, "{path}");
        assert!(!String::from_utf8_lossy(&r.body).contains("outside secret"));
    }
}
