//! Availability regression tests for review findings R-03, R-04 and R-10
//! (docs/REMEDIATION-V010-RC2.md) and re-review finding N-02
//! (docs/REMEDIATION-V010-RC3.md). Run against the real executable.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_port(port: u16) {
    let t = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Published tree with a large file, served by `santa serve`.
fn serve_with(limits: &str) -> (tempfile::TempDir, Proc, u16, Vec<u8>) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("pub");
    std::fs::create_dir_all(root.join("files")).unwrap();
    let big: Vec<u8> = (0..32 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    std::fs::write(root.join("files/big.bin"), &big).unwrap();
    let port = free_port();
    let cfg = d.path().join("serve.toml");
    std::fs::write(&cfg, format!("config_version = 1\npublished_root = \"{}\"\nlisten = [\"127.0.0.1:{port}\"]\nallow_writable_root = true\n[limits]\n{limits}\n", root.display())).unwrap();
    let p = Proc(
        Command::new(BIN)
            .args(["serve", "--config", cfg.to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_port(port);
    (d, p, port, big)
}

/// A client that requests the big file, reads a little, then stops reading.
fn stalled_reader(port: u16) -> TcpStream {
    let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    s.set_recv_buffer_size(4096).unwrap();
    s.connect(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into())
        .unwrap();
    let mut s: TcpStream = s.into();
    s.write_all(b"GET /files/big.bin HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    let mut b = [0u8; 1024];
    let _ = s.read(&mut b);
    s
}

fn get_status(port: u16, path: &str, timeout: Duration) -> Option<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(timeout)).ok()?;
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes())
        .ok()?;
    let mut b = vec![0u8; 256];
    let n = s.read(&mut b).ok()?;
    String::from_utf8_lossy(&b[..n])
        .lines()
        .next()
        .map(str::to_string)
}

fn download(port: u16, extra: &str, throttle: Option<(usize, Duration)>) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    s.write_all(
        format!("GET /files/big.bin HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{extra}\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut all = Vec::new();
    let mut buf = vec![0u8; throttle.map(|t| t.0).unwrap_or(1 << 16)];
    loop {
        let n = s.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        all.extend_from_slice(&buf[..n]);
        if let Some((_, d)) = throttle {
            std::thread::sleep(d);
        }
    }
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8_lossy(&all[..split])
            .lines()
            .next()
            .unwrap()
            .to_string(),
        all[split + 4..].to_vec(),
    )
}

/// R-04 (reviewer reproduction): stalled readers occupying every slot no
/// longer deny service; capacity is reclaimed and recovers afterwards.
#[test]
fn stalled_readers_cannot_monopolize_serving() {
    let (_d, _p, port, _) = serve_with(
        "max_connections = 4\nmax_connections_per_ip = 0\nevict_idle_secs = 1\nidle_timeout_secs = 30\n",
    );
    let held: Vec<_> = (0..4).map(|_| stalled_reader(port)).collect();
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    let st = get_status(port, "/healthz", Duration::from_secs(15)).expect("victim got no response");
    assert!(st.contains("200"), "{st}");
    assert!(
        t.elapsed() < Duration::from_secs(8),
        "victim waited {:?}",
        t.elapsed()
    );
    drop(held);
    // Capacity fully recovers.
    for _ in 0..4 {
        assert!(
            get_status(port, "/healthz", Duration::from_secs(5))
                .unwrap()
                .contains("200")
        );
    }
}

/// R-04/R-10: a stalled write is ended by the no-progress deadline even
/// without pressure; the slot is reclaimed.
#[test]
fn write_stall_deadline_closes_stalled_transfer() {
    let (_d, _p, port, _) = serve_with(
        "max_connections = 1\nmax_connections_per_ip = 0\nevict_idle_secs = 600\nidle_timeout_secs = 2\n",
    );
    let mut s = stalled_reader(port);
    let t = Instant::now();
    // The only slot is held by the stalled reader; it is freed by the 2 s deadline.
    let st = get_status(port, "/healthz", Duration::from_secs(10)).expect("slot never reclaimed");
    assert!(st.contains("200"));
    assert!(
        t.elapsed() >= Duration::from_secs(1) && t.elapsed() < Duration::from_secs(9),
        "{:?}",
        t.elapsed()
    );
    // The stalled connection has been closed by the server.
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut sink = vec![0u8; 1 << 20];
    // Drain whatever the kernel already buffered; then EOF/reset must follow.
    let mut closed = false;
    let t2 = Instant::now();
    while t2.elapsed() < Duration::from_secs(15) {
        match s.read(&mut sink) {
            Ok(0) | Err(_) => {
                closed = true;
                break;
            }
            Ok(_) => {}
        }
    }
    assert!(closed, "stalled connection not closed");
}

/// Legitimate large, slow-but-progressing and ranged downloads complete
/// with correct bytes while attackers stall the other slots.
#[test]
fn legitimate_downloads_survive_adversarial_clients() {
    let (_d, _p, port, big) = serve_with(
        "max_connections = 6\nmax_connections_per_ip = 0\nevict_idle_secs = 1\nidle_timeout_secs = 30\n",
    );
    let attackers: Vec<_> = (0..3).map(|_| stalled_reader(port)).collect();
    let slow = std::thread::spawn(move || {
        download(port, "", Some((256 * 1024, Duration::from_millis(40))))
    });
    let fast = std::thread::spawn(move || download(port, "", None));
    let ranged = std::thread::spawn(move || download(port, "Range: bytes=1000-1999999\r\n", None));
    // More attackers keep arriving while the transfers run.
    std::thread::sleep(Duration::from_millis(500));
    let more: Vec<_> = (0..3).map(|_| stalled_reader(port)).collect();
    let (s1, b1) = slow.join().unwrap();
    let (s2, b2) = fast.join().unwrap();
    let (s3, b3) = ranged.join().unwrap();
    assert!(
        s1.contains("200") && b1 == big,
        "slow progressing download damaged"
    );
    assert!(s2.contains("200") && b2 == big);
    assert!(s3.contains("206") && b3 == big[1000..2_000_000]);
    drop(attackers);
    drop(more);
    // Interrupted download then resumed with a range request.
    {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"GET /files/big.bin HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut b = vec![0u8; 100_000];
        let _ = s.read(&mut b);
    }
    let (s4, b4) = download(port, "Range: bytes=500000-\r\n", None);
    assert!(s4.contains("206") && b4 == big[500_000..]);
}

/// Per-source cap: excess connections from one address are refused fast
/// with 503 instead of queueing behind the cap.
#[test]
fn per_ip_connection_cap() {
    let (_d, _p, port, _) = serve_with(
        "max_connections = 16\nmax_connections_per_ip = 2\nevict_idle_secs = 600\nidle_timeout_secs = 30\n",
    );
    let _a = stalled_reader(port);
    let _b = stalled_reader(port);
    let st = get_status(port, "/healthz", Duration::from_secs(5)).expect("no response");
    assert!(st.contains("503"), "{st}");
}

/// Memory and file descriptors stay bounded under many stalled clients.
#[test]
fn bounded_fds_and_memory_under_stalled_clients() {
    let (_d, p, port, _) = serve_with(
        "max_connections = 8\nmax_connections_per_ip = 0\nevict_idle_secs = 1\nidle_timeout_secs = 5\nmax_pending_connections = 4\n",
    );
    let pid = p.0.id();
    let fds = || {
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .count()
    };
    let rss = || -> u64 {
        std::fs::read_to_string(format!("/proc/{pid}/status"))
            .unwrap()
            .lines()
            .find(|l| l.starts_with("VmRSS"))
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    };
    let base = fds();
    let mut held = Vec::new();
    for _ in 0..40 {
        if let Ok(s) = std::panic::catch_unwind(|| stalled_reader(port)) {
            held.push(s);
        }
    }
    std::thread::sleep(Duration::from_secs(2));
    // Each admitted connection holds a socket and an open file (<= 2 per
    // slot); each waiting connection holds its socket (<= queue size).
    assert!(fds() <= base + 2 * 8 + 4 + 2, "fds {} (base {base})", fds());
    assert!(rss() < 64 * 1024, "rss {} KiB", rss());
    drop(held);
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        get_status(port, "/healthz", Duration::from_secs(5))
            .unwrap()
            .contains("200")
    );
}

// ---------------------------------------------------------------------------
// N-02: bounded, non-serialized admission
// ---------------------------------------------------------------------------

/// Status line and latency of one request (None = no response at all).
fn timed_status(port: u16, timeout: Duration) -> (Option<String>, Duration) {
    let t = Instant::now();
    (get_status(port, "/healthz", timeout), t.elapsed())
}

/// All slots held by connections that cannot be reclaimed (they are not
/// stalled long enough; `evict_idle_secs` = 600 models progressing
/// clients). Concurrent new clients each wait at most
/// `admission_wait_secs` and are refused at about the same time: waiting
/// no longer accumulates across clients (rc.2: 10, 20, 30 … s).
#[test]
fn concurrent_admission_waits_do_not_accumulate() {
    let (_d, _p, port, _) = serve_with(
        "max_connections = 4\nmax_connections_per_ip = 0\nevict_idle_secs = 600\nadmission_wait_secs = 2\nmax_pending_connections = 16\n",
    );
    let _held: Vec<_> = (0..4).map(|_| stalled_reader(port)).collect();
    let hs: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(move || timed_status(port, Duration::from_secs(30))))
        .collect();
    let res: Vec<_> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    for (st, el) in &res {
        let st = st.as_deref().unwrap_or("no response");
        assert!(st.contains("503"), "{st}");
        assert!(
            *el >= Duration::from_millis(1500) && *el < Duration::from_secs(5),
            "refused after {el:?}, expected about 2 s for every client"
        );
    }
}

/// When the bounded wait queue is full, further clients are refused at
/// once instead of piling up tasks and descriptors.
#[test]
fn full_wait_queue_refuses_immediately() {
    let (_d, p, port, _) = serve_with(
        "max_connections = 4\nmax_connections_per_ip = 0\nevict_idle_secs = 600\nadmission_wait_secs = 5\nmax_pending_connections = 2\n",
    );
    let pid = p.0.id();
    let fds = || {
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .count()
    };
    let base = fds();
    let _held: Vec<_> = (0..4).map(|_| stalled_reader(port)).collect();
    // Two waiters occupy the queue.
    let waiters: Vec<_> = (0..2)
        .map(|_| std::thread::spawn(move || timed_status(port, Duration::from_secs(30))))
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..6 {
        let (st, el) = timed_status(port, Duration::from_secs(30));
        assert!(st.as_deref().unwrap_or("").contains("503"), "{st:?}");
        assert!(el < Duration::from_secs(1), "refused after {el:?}");
    }
    assert!(fds() <= base + 2 * 4 + 2 + 2, "fds {} (base {base})", fds());
    for w in waiters {
        let (st, el) = w.join().unwrap();
        assert!(st.unwrap().contains("503"));
        assert!(
            el >= Duration::from_secs(4) && el < Duration::from_secs(8),
            "{el:?}"
        );
    }
}

/// A waiting client gets the slot freed by a disconnecting client, and
/// capacity is fully available again after the holders disconnect.
#[test]
fn waiting_client_receives_freed_slot() {
    let (_d, _p, port, _) = serve_with(
        "max_connections = 2\nmax_connections_per_ip = 0\nevict_idle_secs = 600\nadmission_wait_secs = 10\n",
    );
    let mut held: Vec<_> = (0..2).map(|_| stalled_reader(port)).collect();
    let w = std::thread::spawn(move || timed_status(port, Duration::from_secs(30)));
    std::thread::sleep(Duration::from_secs(1));
    drop(held.pop());
    let (st, el) = w.join().unwrap();
    assert!(st.unwrap().contains("200"));
    assert!(el < Duration::from_secs(5), "{el:?}");
    drop(held);
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..2 {
        assert!(
            get_status(port, "/healthz", Duration::from_secs(5))
                .unwrap()
                .contains("200")
        );
    }
}

// ---------------------------------------------------------------------------
// R-03: management
// ---------------------------------------------------------------------------

fn write_key(p: &Path, pem: &str) {
    std::fs::write(p, pem).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// Starts `santa manage` with an mTLS listener; returns identities' paths.
fn manage_with_remote(env: &Env, extra_limits: &str) -> (Proc, u16, std::path::PathBuf) {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    };
    let dir = env.root().join("tls");
    std::fs::create_dir_all(&dir).unwrap();
    let mut ca_p = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_p.distinguished_name
        .push(DnType::CommonName, "Santa Test CA");
    let ca_k = KeyPair::generate().unwrap();
    let ca = ca_p.self_signed(&ca_k).unwrap();
    std::fs::write(dir.join("ca.pem"), ca.pem()).unwrap();
    let issuer = Issuer::new(ca_p, ca_k);
    let mut sp = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    sp.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let sk = KeyPair::generate().unwrap();
    std::fs::write(
        dir.join("server.pem"),
        sp.signed_by(&sk, &issuer).unwrap().pem(),
    )
    .unwrap();
    write_key(&dir.join("server.key"), &sk.serialize_pem());
    let mut fps = Vec::new();
    for name in ["reader", "publisher"] {
        let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
        p.distinguished_name.push(DnType::CommonName, name);
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let k = KeyPair::generate().unwrap();
        let c = p.signed_by(&k, &issuer).unwrap();
        std::fs::write(dir.join(format!("{name}.pem")), c.pem()).unwrap();
        write_key(&dir.join(format!("{name}.key")), &k.serialize_pem());
        fps.push(santa::tls::cert_fingerprint(c.der()));
    }
    let port = free_port();
    let extra = format!(
        "[limits]\n{extra_limits}\n[remote]\nlisten = \"127.0.0.1:{port}\"\ncert = \"{d}/server.pem\"\nkey = \"{d}/server.key\"\nclient_ca = \"{d}/ca.pem\"\n\
         [[remote.clients]]\nname = \"reader\"\nfingerprint = \"{}\"\nscope = \"reader\"\n[[remote.clients]]\nname = \"publisher\"\nfingerprint = \"{}\"\nscope = \"publisher\"\n",
        fps[0],
        fps[1],
        d = dir.display()
    );
    let cfg = env.root().join("manage.toml");
    std::fs::write(&cfg, config_text(env.root(), &extra)).unwrap();
    let p = Proc(
        Command::new(BIN)
            .args(["manage", "--config", cfg.to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_port(port);
    (p, port, dir)
}

fn tls_client(
    dir: &Path,
    who: &str,
    port: u16,
) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let cfg = santa::tls::client_config(
        &dir.join("ca.pem"),
        Some(&dir.join(format!("{who}.pem"))),
        Some(&dir.join(format!("{who}.key"))),
    )
    .unwrap();
    let conn = rustls::ClientConnection::new(cfg, "localhost".try_into().unwrap()).unwrap();
    let sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    rustls::StreamOwned::new(conn, sock)
}

fn local_status(env: &Env, timeout: Duration) -> Option<Duration> {
    let sock = env.cfg.paths.socket.display().to_string();
    let t = Instant::now();
    let mut c = Command::new(BIN)
        .args([
            "--socket",
            &sock,
            "--json",
            "--timeout",
            &timeout.as_secs().to_string(),
            "status",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    loop {
        if let Some(st) = c.try_wait().unwrap() {
            return st.success().then(|| t.elapsed());
        }
        if t.elapsed() > timeout + Duration::from_secs(2) {
            let _ = c.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// R-03 (reviewer reproduction): reader-scope clients sending slow bodies
/// to mutating routes are refused before the body is read and cannot lock
/// out local administration, even with the remote pool saturated.
#[test]
fn reader_slow_bodies_cannot_lock_out_local_admin() {
    let env = env();
    let (_m, port, dir) = manage_with_remote(
        &env,
        "max_connections = 4\nbody_timeout_secs = 5\nidle_timeout_secs = 5\n",
    );
    let mut conns = Vec::new();
    for _ in 0..4 {
        let mut c = tls_client(&dir, "reader", port);
        c.write_all(b"POST /v1/repositories HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 1000000\r\n\r\n").unwrap();
        let mut b = vec![0u8; 512];
        let n = c.read(&mut b).unwrap();
        let head = String::from_utf8_lossy(&b[..n]).to_string();
        assert!(
            head.starts_with("HTTP/1.1 403"),
            "scope must be enforced before the body: {head}"
        );
        conns.push(c);
    }
    let d = local_status(&env, Duration::from_secs(10)).expect("local administration locked out");
    assert!(d < Duration::from_secs(3), "local admin delayed {d:?}");
}

/// R-03: slow-but-authorized bodies are bounded by the body deadline; the
/// remote pool and local administration both recover.
#[test]
fn slow_authorized_bodies_are_bounded() {
    let env = env();
    let (_m, port, dir) = manage_with_remote(
        &env,
        "max_connections = 2\nbody_timeout_secs = 2\nidle_timeout_secs = 2\n",
    );
    let t = Instant::now();
    let mut c = tls_client(&dir, "publisher", port);
    c.write_all(b"PUT /v1/repositories/x/channels/y/draft HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{").unwrap();
    let mut b = vec![0u8; 512];
    let n = c.read(&mut b).unwrap_or(0);
    let head = String::from_utf8_lossy(&b[..n]).to_string();
    assert!(head.starts_with("HTTP/1.1 400"), "{head}");
    assert!(t.elapsed() < Duration::from_secs(8));
    assert!(local_status(&env, Duration::from_secs(5)).is_some());
}

/// R-03: an unauthorized upload never occupies an import slot or staging,
/// and a cancelled authorized upload releases both.
#[test]
fn unauthorized_and_cancelled_uploads_release_resources() {
    let env = env();
    let (_m, port, dir) = manage_with_remote(
        &env,
        "max_connections = 8\nmax_concurrent_imports = 1\nidle_timeout_secs = 2\n",
    );
    let sock = env.cfg.paths.socket.display().to_string();
    let status = || -> serde_json::Value {
        let o = Command::new(BIN)
            .args(["--socket", &sock, "--json", "status"])
            .output()
            .unwrap();
        serde_json::from_slice(&o.stdout).unwrap()
    };
    // Reader upload: 403 without the body being read.
    let mut r = tls_client(&dir, "reader", port);
    r.write_all(b"POST /v1/artifacts?format=generic&name=a&version=1&variant=x&filename=a.bin HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: 100000000\r\n\r\n").unwrap();
    let mut b = vec![0u8; 256];
    let n = r.read(&mut b).unwrap();
    assert!(String::from_utf8_lossy(&b[..n]).starts_with("HTTP/1.1 403"));
    assert_eq!(status()["staging_bytes_in_use"], 0);
    // Publisher starts an upload, sends part of it, then disconnects.
    {
        let mut p = tls_client(&dir, "publisher", port);
        p.write_all(b"POST /v1/artifacts?format=generic&name=a&version=1&variant=x&filename=a.bin HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: 1000000\r\n\r\n").unwrap();
        p.write_all(&[1u8; 4096]).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(status()["staging_bytes_in_use"].as_u64().unwrap() > 0);
    }
    let t = Instant::now();
    while status()["staging_bytes_in_use"].as_u64().unwrap() > 0 {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "staging reservation not released after disconnect"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // The single import slot is free again: a local import succeeds.
    let f = env.root().join("a.bin");
    std::fs::write(&f, b"payload").unwrap();
    let o = Command::new(BIN)
        .args([
            "--socket",
            &sock,
            "--json",
            "artifact",
            "import",
            "--format",
            "generic",
            "--name",
            "a",
            "--pkg-version",
            "1",
            "--variant",
            "x",
            "--filename",
            "a.bin",
            f.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // A stalled authorized upload is ended by the no-progress deadline.
    let mut p = tls_client(&dir, "publisher", port);
    p.write_all(b"POST /v1/artifacts?format=generic&name=b&version=1&variant=x&filename=b.bin HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: 1000000\r\n\r\n").unwrap();
    p.write_all(&[2u8; 100]).unwrap();
    let mut b = vec![0u8; 512];
    let n = p.read(&mut b).unwrap_or(0);
    assert!(
        String::from_utf8_lossy(&b[..n]).starts_with("HTTP/1.1 400"),
        "{}",
        String::from_utf8_lossy(&b[..n])
    );
}
