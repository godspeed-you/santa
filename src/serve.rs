//! Anonymous read-only static distribution server (S-070, S-071).
//!
//! Serves only regular files below the published root: GET and HEAD,
//! single byte ranges, `ETag`/`Last-Modified` validators and conditional
//! requests. No listing, no writes, no catalog, no management routes.
//! Path resolution uses `openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS)`
//! so symlinks can never escape the root; dot-segments (`.staging`,
//! `.generations`, inventories) are never addressable.

use std::net::SocketAddr;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::HeaderValue;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;

use crate::config::ServeConfig;
use crate::error::{Error, Result};
use crate::http::{self, HttpBody};

pub struct ServeState {
    root: OwnedFd,
    root_path: PathBuf,
    /// `openat2(RESOLVE_BENEATH)` is available (Linux >= 5.6, not filtered).
    beneath: bool,
    health: String,
}

fn status(code: StatusCode) -> Response<HttpBody> {
    let mut r = Response::new(http::full(match code {
        StatusCode::NOT_FOUND => "not found\n",
        StatusCode::METHOD_NOT_ALLOWED => "method not allowed\n",
        StatusCode::BAD_REQUEST => "bad request\n",
        StatusCode::RANGE_NOT_SATISFIABLE => "range not satisfiable\n",
        _ => "error\n",
    }));
    *r.status_mut() = code;
    let h = r.headers_mut();
    h.insert(
        "content-type",
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    h.insert("cache-control", HeaderValue::from_static("no-store"));
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    if code == StatusCode::METHOD_NOT_ALLOWED {
        h.insert("allow", HeaderValue::from_static("GET, HEAD"));
    }
    r
}

/// Validates and decodes a request path into safe relative segments.
/// Rejects encoded slashes/backslashes/NULs, `.`/`..`, dot-files, empty
/// segments, control characters and over-long paths.
pub fn safe_path(raw: &str) -> Option<String> {
    if raw.len() > 2048 || !raw.starts_with('/') {
        return None;
    }
    let mut segs = Vec::new();
    for s in raw[1..].split('/') {
        if s.is_empty() {
            return None;
        }
        // Decode each segment exactly once; encoded separators are refused.
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                let v = u8::from_str_radix(h, 16).ok()?;
                if matches!(v, b'/' | b'\\' | 0 | b'%') {
                    return None;
                }
                out.push(v);
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        let d = String::from_utf8(out).ok()?;
        if d.starts_with('.')
            || d.contains('\\')
            || d.chars().any(char::is_control)
            || d.len() > 255
        {
            return None;
        }
        segs.push(d);
    }
    if segs.len() > 64 {
        return None;
    }
    Some(segs.join("/"))
}

/// Cache policy: content-addressed paths are immutable; everything else
/// (signed entrypoints, plain index aliases, keys) must revalidate.
pub fn cache_control(rel: &str) -> &'static str {
    let immutable = rel.contains("/by-hash/")
        || rel.contains("pool/sha256/")
        || rel.contains("packages/sha256/")
        || rel.contains("files/sha256/")
        || rel
            .split_once("/repodata/")
            .map(|(_, f)| {
                f.len() > 65
                    && f.as_bytes()[64] == b'-'
                    && f[..64].bytes().all(|c| c.is_ascii_hexdigit())
            })
            .unwrap_or(false);
    if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// Fallback containment when `openat2` is unavailable: canonicalize, require
/// the result to stay below the canonical root, and open it with O_NOFOLLOW.
/// The published tree is writable only by the management identity.
fn open_canonical(root: &Path, rel: &str) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let c = std::fs::canonicalize(root.join(rel))?;
    if !c.starts_with(root) || c == root {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    let rest = c
        .strip_prefix(root)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
    if dot_component_outside_generations(rest) {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(
            (rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK
                | rustix::fs::OFlags::NOCTTY)
                .bits() as i32,
        )
        .open(c)
}

fn open_contained(st: &ServeState, rel: &str) -> std::io::Result<std::fs::File> {
    if st.beneath {
        let f = open_beneath(&st.root, rel)?;
        // R-17: like the fallback, refuse files whose resolved location has a
        // dot component other than the leading `.generations` (e.g. an
        // in-tree link into `.staging`). Fails closed if it cannot be read.
        use std::os::fd::AsRawFd;
        let resolved = std::fs::read_link(format!("{PROC_FD}/{}", f.as_raw_fd()))?;
        let rest = resolved
            .strip_prefix(&st.root_path)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
        if dot_component_outside_generations(rest) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        Ok(f)
    } else {
        open_canonical(&st.root_path, rel)
    }
}

/// Where the kernel exposes the resolved path of open descriptors. Linux
/// runtime requirement in `openat2` mode (review N-03).
const PROC_FD: &str = "/proc/self/fd";

/// Startup check for the `openat2` containment mode: the resolved path of
/// the root descriptor must be readable through `proc_fd` and equal the
/// configured root. Without it every request would fail closed (404), so
/// `santa serve` refuses to start instead of serving nothing silently.
fn check_fd_resolution(root: &OwnedFd, root_path: &Path, proc_fd: &str) -> Result<()> {
    use std::os::fd::AsRawFd;
    match std::fs::read_link(format!("{proc_fd}/{}", root.as_raw_fd())) {
        Ok(p) if p == root_path => Ok(()),
        Ok(p) => Err(Error::invalid(
            "containment_unverifiable",
            format!(
                "{proc_fd} resolves the published root to {} instead of {}",
                p.display(),
                root_path.display()
            ),
        )),
        Err(e) => Err(Error::invalid(
            "containment_unverifiable",
            format!(
                "{proc_fd} is required to verify served paths in openat2 mode and is not readable ({e}); provide /proc (procfs) to santa serve"
            ),
        )),
    }
}

fn dot_component_outside_generations(rest: &Path) -> bool {
    rest.components().enumerate().any(|(i, c)| {
        let s = c.as_os_str().to_string_lossy();
        s.starts_with('.') && !(i == 0 && s == ".generations")
    })
}

fn openat2_supported(root: &OwnedFd) -> bool {
    open_beneath(root, ".").is_ok()
}

/// Attempts per lookup when `openat2` reports a resolution race.
const OPENAT2_ATTEMPTS: usize = 32;

fn open_beneath(root: &OwnedFd, rel: &str) -> std::io::Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, ResolveFlags};
    // With RESOLVE_BENEATH the kernel returns EAGAIN when it cannot ensure
    // that a ".." component — here inside the relative channel symlinks
    // `../../.generations/...` — did not escape, because a rename or mount
    // happened anywhere on the system during the lookup (openat2(2)). That
    // is a transient race, not a missing file: retry the complete,
    // unchanged RESOLVE_BENEATH lookup a bounded number of times
    // (review RP-02; previously the EAGAIN surfaced as 404).
    let mut attempt = 0;
    loop {
        match rustix::fs::openat2(
            root,
            rel,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS,
        ) {
            Ok(fd) => return Ok(std::fs::File::from(fd)),
            Err(rustix::io::Errno::AGAIN) if attempt + 1 < OPENAT2_ATTEMPTS => {
                attempt += 1;
                std::thread::yield_now();
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Parses a single `bytes=` range against `len`. `Ok(None)` = no/ignored range.
fn parse_range(h: &str, len: u64) -> std::result::Result<Option<(u64, u64)>, ()> {
    let Some(spec) = h.strip_prefix("bytes=") else {
        return Ok(None);
    };
    if spec.contains(',') {
        // Multiple ranges are not supported; serve the full representation.
        return Ok(None);
    }
    let (a, b) = spec.trim().split_once('-').ok_or(())?;
    let num = |s: &str| -> std::result::Result<u64, ()> {
        if s.is_empty() || s.len() > 19 || !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        s.parse().map_err(|_| ())
    };
    let (start, end) = if a.is_empty() {
        let n = num(b)?;
        if n == 0 || len == 0 {
            return Err(());
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let s = num(a)?;
        let e = if b.is_empty() {
            len.saturating_sub(1)
        } else {
            num(b)?.min(len.saturating_sub(1))
        };
        (s, e)
    };
    if len == 0 || start >= len || start > end {
        return Err(());
    }
    Ok(Some((start, end)))
}

async fn handle(st: Arc<ServeState>, req: Request<Incoming>) -> Response<HttpBody> {
    let resp = respond(&st, &req).await;
    crate::log::info(
        "serve",
        "request",
        serde_json::json!({"method": req.method().as_str(), "path": req.uri().path(), "status": resp.status().as_u16()}),
    );
    resp
}

async fn respond(st: &ServeState, req: &Request<Incoming>) -> Response<HttpBody> {
    let head = match *req.method() {
        Method::GET => false,
        Method::HEAD => true,
        _ => return status(StatusCode::METHOD_NOT_ALLOWED),
    };
    let raw = req.uri().path();
    if !st.health.is_empty() && raw == st.health {
        let mut r = Response::new(if head {
            http::empty()
        } else {
            http::full("ok\n")
        });
        r.headers_mut()
            .insert("cache-control", HeaderValue::from_static("no-store"));
        return r;
    }
    let Some(rel) = safe_path(raw) else {
        return status(StatusCode::NOT_FOUND);
    };
    if rel.is_empty() {
        return status(StatusCode::NOT_FOUND);
    }
    let file = match open_contained(st, &rel) {
        Ok(f) => f,
        Err(_) => return status(StatusCode::NOT_FOUND),
    };
    let Ok(meta) = file.metadata() else {
        return status(StatusCode::NOT_FOUND);
    };
    if !meta.is_file() {
        return status(StatusCode::NOT_FOUND);
    }
    let len = meta.len();
    let mtime = meta.mtime();
    let etag = format!(
        "\"{:x}-{:x}-{:x}\"",
        meta.ino(),
        len,
        meta.mtime_nsec() as u64 ^ (mtime as u64)
    );
    let last_mod = crate::util::http_date(mtime);
    let hdr = |n: &str| req.headers().get(n).and_then(|v| v.to_str().ok());
    let not_modified = match hdr("if-none-match") {
        Some(inm) => inm.split(',').any(|t| t.trim() == etag || t.trim() == "*"),
        None => hdr("if-modified-since")
            .and_then(crate::util::parse_http_date)
            .is_some_and(|t| mtime <= t),
    };
    let mut b = Response::builder()
        .header("content-type", http::mime_for(&rel))
        .header("cache-control", cache_control(&rel))
        .header("etag", &etag)
        .header("last-modified", &last_mod)
        .header("accept-ranges", "bytes")
        .header("x-content-type-options", "nosniff");
    if not_modified {
        return b
            .status(StatusCode::NOT_MODIFIED)
            .body(http::empty())
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR));
    }
    let mut range = None;
    if let Some(r) = hdr("range") {
        let if_range_ok = match hdr("if-range") {
            None => true,
            Some(v) => v == etag || v == last_mod,
        };
        if if_range_ok {
            match parse_range(r, len) {
                Ok(x) => range = x,
                Err(()) => {
                    let mut resp = status(StatusCode::RANGE_NOT_SATISFIABLE);
                    if let Ok(v) = HeaderValue::from_str(&format!("bytes */{len}")) {
                        resp.headers_mut().insert("content-range", v);
                    }
                    return resp;
                }
            }
        }
    }
    let (start, n, code) = match range {
        Some((s, e)) => {
            b = b.header("content-range", format!("bytes {s}-{e}/{len}"));
            (s, e - s + 1, StatusCode::PARTIAL_CONTENT)
        }
        None => (0, len, StatusCode::OK),
    };
    b = b.status(code).header("content-length", n);
    if head {
        return b
            .body(http::empty())
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR));
    }
    let mut tf = tokio::fs::File::from_std(file);
    if start > 0 {
        use tokio::io::AsyncSeekExt;
        if tf.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    b.body(BodyExt::boxed(http::FileBody::new(tf, n)))
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

fn open_root(p: &Path) -> Result<OwnedFd> {
    use rustix::fs::{Mode, OFlags};
    rustix::fs::open(
        p,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| Error::io("open published root", e.into()))
}

/// Startup checks for the serving role.
pub fn check_root(cfg: &ServeConfig) -> Result<PathBuf> {
    let root = crate::fsutil::canonical_dir(&cfg.published_root, "published_root")?;
    let writable = rustix::fs::access(&root, rustix::fs::Access::WRITE_OK).is_ok();
    if writable && !cfg.allow_writable_root {
        return Err(Error::invalid(
            "invalid_layout",
            "published_root is writable by the serving user; serve must run with read-only access",
        ));
    }
    Ok(root)
}

async fn serve_conn<S>(st: Arc<ServeState>, io: S, limits: &crate::limits::Limits)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let mut b = hyper::server::conn::http1::Builder::new();
    b.timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(limits.header_timeout_secs))
        .max_buf_size(limits.max_header_bytes.max(8192))
        .keep_alive(true);
    let svc = hyper::service::service_fn(move |req| {
        let st = st.clone();
        async move { Ok::<_, std::convert::Infallible>(handle(st, req).await) }
    });
    // No total-duration deadline: progressing transfers continue; stalled or
    // idle connections are ended by the no-progress and header deadlines
    // and reclaimed under pressure (crate::conn).
    let _ = b.serve_connection(TokioIo::new(io), svc).await;
}

/// Best-effort minimal refusal for connections that cannot be admitted.
fn refuse(s: &tokio::net::TcpStream) {
    let _ = s.try_write(b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
}

fn registry(l: &crate::limits::Limits) -> Arc<crate::conn::Registry> {
    crate::conn::Registry::with_queue(
        l.max_connections as usize,
        l.max_connections_per_ip as usize,
        Duration::from_secs(l.idle_timeout_secs),
        Duration::from_secs(l.evict_idle_secs),
        l.max_pending_connections as usize,
    )
}

/// Back-off after a failed `accept` (e.g. EMFILE), so that descriptor
/// exhaustion does not turn the accept loop into a busy loop.
pub(crate) async fn accept_backoff() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

pub async fn run_serve(cfg: ServeConfig) -> Result<()> {
    let root = check_root(&cfg)?;
    let fd = open_root(&root)?;
    let beneath = openat2_supported(&fd);
    if beneath {
        check_fd_resolution(&fd, &root, PROC_FD)?;
    }
    if !beneath {
        crate::log::warn(
            "serve",
            "openat2 unavailable; using canonical-path containment fallback",
            serde_json::json!({}),
        );
    }
    let st = Arc::new(ServeState {
        root: fd,
        root_path: root.clone(),
        beneath,
        health: cfg.health_path.clone(),
    });
    // One registry for all public listeners: plain and TLS share capacity.
    let conns = registry(&cfg.limits);
    let mut plain = Vec::new();
    for l in &cfg.listen {
        let addr: SocketAddr = l
            .parse()
            .map_err(|_| Error::invalid("invalid_config", "listen"))?;
        plain.push(
            TcpListener::bind(addr)
                .await
                .map_err(|e| Error::io("bind listener", e))?,
        );
    }
    let tls = match &cfg.tls {
        Some(t) => {
            let sc = crate::tls::server_config(&t.cert, &t.key)?;
            let addr: SocketAddr = t
                .listen
                .parse()
                .map_err(|_| Error::invalid("invalid_config", "tls.listen"))?;
            Some((
                TcpListener::bind(addr)
                    .await
                    .map_err(|e| Error::io("bind tls listener", e))?,
                tokio_rustls::TlsAcceptor::from(sc),
            ))
        }
        None => None,
    };
    crate::log::info(
        "serve",
        "listening",
        serde_json::json!({"listen": cfg.listen, "containment": if beneath { "openat2-resolve-beneath" } else { "canonical-fallback" }, "tls": cfg.tls.as_ref().map(|t| t.listen.clone()), "root": root.display().to_string()}),
    );
    let limits = Arc::new(cfg.limits.clone());
    let mut tasks = Vec::new();
    for l in plain {
        let (st, conns, limits) = (st.clone(), conns.clone(), limits.clone());
        tasks.push(tokio::spawn(async move {
            loop {
                let Ok((s, peer)) = l.accept().await else {
                    accept_backoff().await;
                    continue;
                };
                // Admission never waits here (review N-02): admitted now,
                // refused now, or resolved by a bounded waiter task.
                let pending = match conns.try_admit(Some(peer.ip())) {
                    crate::conn::TryAdmit::Ready(t) => Ok(t),
                    crate::conn::TryAdmit::Wait(w) => Err(w),
                    crate::conn::TryAdmit::Refused => {
                        refuse(&s);
                        continue;
                    }
                };
                let _ = s.set_nodelay(true);
                let (st, limits, conns) = (st.clone(), limits.clone(), conns.clone());
                tokio::spawn(async move {
                    let ticket = match pending {
                        Ok(t) => t,
                        Err(w) => match w
                            .wait(Duration::from_secs(limits.admission_wait_secs))
                            .await
                        {
                            Some(t) => t,
                            None => {
                                refuse(&s);
                                return;
                            }
                        },
                    };
                    let io = conns.guard(s, &ticket);
                    serve_conn(st, io, &limits).await;
                    drop(ticket);
                });
            }
        }));
    }
    if let Some((l, acc)) = tls {
        let (st, conns, limits) = (st.clone(), conns.clone(), limits.clone());
        tasks.push(tokio::spawn(async move {
            loop {
                let Ok((s, peer)) = l.accept().await else {
                    accept_backoff().await;
                    continue;
                };
                let pending = match conns.try_admit(Some(peer.ip())) {
                    crate::conn::TryAdmit::Ready(t) => Ok(t),
                    crate::conn::TryAdmit::Wait(w) => Err(w),
                    crate::conn::TryAdmit::Refused => {
                        drop(s);
                        continue;
                    }
                };
                let (st, limits, acc, conns) =
                    (st.clone(), limits.clone(), acc.clone(), conns.clone());
                tokio::spawn(async move {
                    let ticket = match pending {
                        Ok(t) => t,
                        Err(w) => {
                            match w
                                .wait(Duration::from_secs(limits.admission_wait_secs))
                                .await
                            {
                                Some(t) => t,
                                None => return,
                            }
                        }
                    };
                    let io = conns.guard(s, &ticket);
                    if let Ok(Ok(t)) = tokio::time::timeout(
                        Duration::from_secs(limits.header_timeout_secs),
                        acc.accept(io),
                    )
                    .await
                    {
                        serve_conn(st, t, &limits).await;
                    }
                    drop(ticket);
                });
            }
        }));
    }
    crate::api::shutdown_signal().await;
    crate::log::info("serve", "shutting down", serde_json::json!({}));
    for t in tasks {
        t.abort();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(
            safe_path("/apt/r/c/dists/stable/InRelease").as_deref(),
            Some("apt/r/c/dists/stable/InRelease")
        );
        assert_eq!(safe_path("/a/b%2Bc").as_deref(), Some("a/b+c"));
        for bad in [
            "/../etc/passwd",
            "/a/../b",
            "/a/./b",
            "/a//b",
            "/.staging/x",
            "/apt/r/c/.santa-inventory.json",
            "/a/%2e%2e/b",
            "/a%2fb",
            "/a%5cb",
            "/a%00",
            "/a/%2E%2E",
            "relative",
            "/a/%zz",
            "/a\\b",
            "/a/%25",
            "/a/%0a",
        ] {
            assert!(safe_path(bad).is_none(), "{bad}");
        }
    }

    /// RP-02: lookups through the relative channel symlink (".." inside
    /// RESOLVE_BENEATH) must not fail while renames happen elsewhere on the
    /// system; the kernel reports EAGAIN for such races and open_beneath
    /// retries. Without the retry this loop fails within a few thousand
    /// iterations on a host with concurrent renames.
    #[test]
    fn beneath_lookup_survives_concurrent_renames() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join(".generations/g/r/c/g1/files")).unwrap();
        std::fs::write(root.join(".generations/g/r/c/g1/files/a.txt"), b"x").unwrap();
        std::fs::create_dir_all(root.join("g/r")).unwrap();
        std::os::unix::fs::symlink("../../.generations/g/r/c/g1", root.join("g/r/c")).unwrap();
        let fd = open_root(&root).unwrap();
        if !openat2_supported(&fd) {
            return; // canonical-path fallback mode has no such race
        }
        let other = tempfile::tempdir().unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let renamer = {
            let (stop, dir) = (stop.clone(), other.path().to_path_buf());
            std::fs::write(dir.join("x"), b"").unwrap();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = std::fs::rename(dir.join("x"), dir.join("y"));
                    let _ = std::fs::rename(dir.join("y"), dir.join("x"));
                }
            })
        };
        let mut failures = 0;
        for _ in 0..50_000 {
            if open_beneath(&fd, "g/r/c/files/a.txt").is_err() {
                failures += 1;
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        renamer.join().unwrap();
        assert_eq!(failures, 0, "lookups failed under concurrent renames");
    }

    #[test]
    fn fd_resolution_is_required_in_openat2_mode() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let fd = open_root(&root).unwrap();
        check_fd_resolution(&fd, &root, PROC_FD).unwrap();
        let e = check_fd_resolution(&fd, &root, "/nonexistent-proc/self/fd").unwrap_err();
        assert_eq!(e.code, "containment_unverifiable");
        let other = tempfile::tempdir().unwrap();
        let e = check_fd_resolution(&fd, other.path(), PROC_FD).unwrap_err();
        assert_eq!(e.code, "containment_unverifiable");
    }

    #[test]
    fn containment_both_modes() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap().join("pub");
        let outside = root.parent().unwrap().join("secret");
        std::fs::create_dir_all(root.join(".generations/apt/r/c/g1/dists")).unwrap();
        std::fs::write(root.join(".generations/apt/r/c/g1/dists/InRelease"), b"ok").unwrap();
        std::fs::create_dir_all(root.join("apt/r")).unwrap();
        std::os::unix::fs::symlink("../../.generations/apt/r/c/g1", root.join("apt/r/c")).unwrap();
        std::fs::write(&outside, b"secret").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("apt/escape")).unwrap();
        std::os::unix::fs::symlink("../../secret", root.join("apt/rel-escape")).unwrap();
        std::fs::create_dir_all(root.join(".staging/g2")).unwrap();
        std::fs::write(root.join(".staging/g2/x"), b"partial").unwrap();
        std::os::unix::fs::symlink("../.staging/g2/x", root.join("apt/staged")).unwrap();
        let fd = open_root(&root).unwrap();
        for beneath in [true, false] {
            if beneath && !openat2_supported(&fd) {
                continue;
            }
            let st = ServeState {
                root: open_root(&root).unwrap(),
                root_path: root.clone(),
                beneath,
                health: String::new(),
            };
            let mut f = open_contained(&st, "apt/r/c/dists/InRelease").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            assert_eq!(s, "ok");
            assert!(
                open_contained(&st, "apt/escape").is_err(),
                "beneath={beneath}"
            );
            assert!(
                open_contained(&st, "apt/rel-escape").is_err(),
                "beneath={beneath}"
            );
            // R-17: identical in both modes.
            assert!(
                open_contained(&st, "apt/staged").is_err(),
                "beneath={beneath}"
            );
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-9", 100), Ok(Some((0, 9))));
        assert_eq!(parse_range("bytes=90-", 100), Ok(Some((90, 99))));
        assert_eq!(parse_range("bytes=-10", 100), Ok(Some((90, 99))));
        assert_eq!(parse_range("bytes=95-200", 100), Ok(Some((95, 99))));
        assert_eq!(parse_range("bytes=0-1,5-6", 100), Ok(None));
        assert_eq!(parse_range("items=0-1", 100), Ok(None));
        assert!(parse_range("bytes=100-", 100).is_err());
        assert!(parse_range("bytes=5-1", 100).is_err());
        assert!(parse_range("bytes=x-1", 100).is_err());
        assert!(parse_range("bytes=-0", 100).is_err());
        assert!(parse_range("bytes=99999999999999999999-", 100).is_err());
    }

    #[test]
    fn caching() {
        assert_eq!(cache_control("apt/r/c/dists/s/InRelease"), "no-cache");
        assert_eq!(
            cache_control("apt/r/c/dists/s/main/binary-amd64/Packages"),
            "no-cache"
        );
        assert!(
            cache_control("apt/r/c/dists/s/main/binary-amd64/by-hash/SHA256/ab")
                .contains("immutable")
        );
        assert!(
            cache_control(&format!(
                "rpm/r/c/repodata/{}-primary.xml.gz",
                "a".repeat(64)
            ))
            .contains("immutable")
        );
        assert_eq!(cache_control("rpm/r/c/repodata/repomd.xml"), "no-cache");
        assert!(cache_control("rpm/r/c/packages/sha256/ab/x.rpm").contains("immutable"));
    }
}
