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
    /// The resolved location of opened files can be read from
    /// `/proc/self/fd` (mandatory in `openat2` mode; used by the fallback
    /// walk as its completion check whenever available).
    proc_fd: bool,
    health: String,
}

fn status(code: StatusCode) -> Response<HttpBody> {
    let mut r = Response::new(http::full(match code {
        StatusCode::NOT_FOUND => "not found\n",
        StatusCode::METHOD_NOT_ALLOWED => "method not allowed\n",
        StatusCode::BAD_REQUEST => "bad request\n",
        StatusCode::RANGE_NOT_SATISFIABLE => "range not satisfiable\n",
        StatusCode::SERVICE_UNAVAILABLE => "temporarily unavailable\n",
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

/// Most symbolic links followed in one lookup (the kernel's limit).
const WALK_MAX_LINKS: usize = 40;
/// Most path components processed in one lookup (bounds link expansion).
const WALK_MAX_STEPS: usize = 4096;

/// Identity of a directory or file: `(st_dev, st_ino)`.
fn fd_id(fd: &OwnedFd) -> std::io::Result<(u64, u64)> {
    let st = rustix::fs::fstat(fd)?;
    Ok((st.st_dev as u64, st.st_ino as u64))
}

/// Opens the kernel's parent of `dir` and accepts it only if it is the
/// directory `expected` recorded by the walk; otherwise `dir` was moved
/// (or replaced) since the walk entered it.
fn parent_if(dir: &OwnedFd, expected: (u64, u64)) -> std::io::Result<OwnedFd> {
    use rustix::fs::{Mode, OFlags};
    let p = rustix::fs::openat(
        dir,
        "..",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if fd_id(&p)? != expected {
        return Err(rustix::io::Errno::XDEV.into());
    }
    Ok(p)
}

/// Fallback containment when `openat2` is unavailable (old kernels,
/// seccomp filters, qemu-user): a userspace counterpart of
/// `RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS`.
///
/// * Every component is opened relative to the directory the walk is in,
///   with `O_NOFOLLOW` (intermediate components as `O_PATH`); symbolic
///   links are read from the opened link and expanded by the walk;
///   absolute links are refused (`EXDEV`); at most 40 links, 4,096 steps.
/// * The walk records the identity `(st_dev, st_ino)` of every directory it
///   descends into, but holds only the descriptor of the current directory
///   (review NF-12: constant descriptor use at any depth). `..` opens the
///   kernel's parent of the current directory and is accepted only if it is
///   the recorded parent, so a directory moved out of the tree cannot lead
///   out of it, and `..` never goes above the root.
/// * Completion check (review NF-5, like the kernel's `path_is_under` at
///   the end of a scoped lookup): after the final open, the final name must
///   still refer to the opened file and the chain of `..` from the final
///   directory must lead through the recorded ancestors to the root. A
///   file that is not inside the published tree at that moment is refused.
///
/// A concurrent rename can make a lookup fail (404); the object served is
/// inside the published root when the lookup completes (review finding
/// F-1, v0.1.1: the v0.1.0 canonicalize-then-open fallback served objects
/// outside it). Returns the file and the resolved components below the
/// root.
fn open_walk(root: &OwnedFd, rel: &str) -> std::io::Result<(std::fs::File, Vec<String>)> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags};
    use rustix::io::Errno;
    let root_id = fd_id(root)?;
    // Directories below the root on the current path: (identity, name).
    let mut stack: Vec<((u64, u64), String)> = Vec::new();
    let mut cur: Option<OwnedFd> = None; // None: at the root
    let mut pending: std::collections::VecDeque<String> = rel
        .split('/')
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
        .collect();
    let (mut links, mut steps) = (0usize, 0usize);
    // Expands a link target in front of the remaining components.
    let expand = |target: std::ffi::CString,
                  pending: &mut std::collections::VecDeque<String>,
                  links: &mut usize|
     -> std::io::Result<()> {
        *links += 1;
        let t = target
            .into_string()
            .map_err(|_| std::io::Error::from(Errno::ACCESS))?;
        if *links > WALK_MAX_LINKS {
            return Err(Errno::LOOP.into());
        }
        if t.starts_with('/') {
            return Err(Errno::XDEV.into()); // absolute links leave the root
        }
        for c in t.split('/').filter(|c| !c.is_empty()).rev() {
            pending.push_front(c.to_owned());
        }
        Ok(())
    };
    while let Some(comp) = pending.pop_front() {
        steps += 1;
        if steps > WALK_MAX_STEPS {
            return Err(Errno::LOOP.into());
        }
        if comp == "." {
            continue;
        }
        if comp == ".." {
            let Some(here) = cur.take() else {
                return Err(Errno::XDEV.into()); // would escape the root
            };
            stack.pop();
            let expected = stack.last().map(|(id, _)| *id).unwrap_or(root_id);
            let parent = parent_if(&here, expected)?;
            cur = (!stack.is_empty()).then_some(parent);
            continue;
        }
        let dir: &OwnedFd = cur.as_ref().unwrap_or(root);
        if pending.is_empty() {
            // Final component: opened for reading without following a link,
            // directly below the current directory of this walk.
            match rustix::fs::openat(
                dir,
                comp.as_str(),
                OFlags::RDONLY
                    | OFlags::NOFOLLOW
                    | OFlags::NONBLOCK
                    | OFlags::NOCTTY
                    | OFlags::CLOEXEC,
                Mode::empty(),
            ) {
                Ok(fd) => {
                    // Completion check: the name still refers to this file
                    // and its directory is still below the root.
                    let st = rustix::fs::statat(dir, comp.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
                    if (st.st_dev as u64, st.st_ino as u64) != fd_id(&fd)? {
                        return Err(Errno::XDEV.into());
                    }
                    if let Some(c) = cur.as_ref() {
                        if fd_id(c)? != stack.last().map(|(id, _)| *id).unwrap_or(root_id) {
                            return Err(Errno::XDEV.into());
                        }
                        let mut up = parent_if(
                            c,
                            stack
                                .iter()
                                .rev()
                                .nth(1)
                                .map(|(id, _)| *id)
                                .unwrap_or(root_id),
                        )?;
                        for i in (0..stack.len().saturating_sub(1)).rev() {
                            let expected = if i == 0 { root_id } else { stack[i - 1].0 };
                            up = parent_if(&up, expected)?;
                        }
                    }
                    let mut names: Vec<String> = stack.into_iter().map(|(_, n)| n).collect();
                    names.push(comp);
                    return Ok((std::fs::File::from(fd), names));
                }
                Err(Errno::LOOP) => {
                    let t = rustix::fs::readlinkat(dir, comp.as_str(), Vec::new())?;
                    expand(t, &mut pending, &mut links)?;
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            // Intermediate component: an O_PATH handle of exactly the object
            // the name refers to now; a link is read from that handle.
            let fd = rustix::fs::openat(
                dir,
                comp.as_str(),
                OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            let st = rustix::fs::fstat(&fd)?;
            match FileType::from_raw_mode(st.st_mode) {
                FileType::Directory => {
                    stack.push(((st.st_dev as u64, st.st_ino as u64), comp));
                    cur = Some(fd);
                }
                FileType::Symlink => {
                    let t = rustix::fs::readlinkat(&fd, "", Vec::new())?;
                    expand(t, &mut pending, &mut links)?;
                }
                _ => return Err(Errno::NOTDIR.into()),
            }
        }
    }
    // The path ended in "." or ".." (a directory, never a servable file).
    Err(Errno::ISDIR.into())
}

fn open_contained(st: &ServeState, rel: &str) -> std::io::Result<std::fs::File> {
    let (f, names) = if st.beneath {
        (open_beneath(&st.root, rel)?, None)
    } else {
        let (f, names) = open_walk(&st.root, rel)?;
        (f, Some(names))
    };
    if st.proc_fd {
        // Where the opened file is NOW, computed by the kernel in one
        // consistent snapshot: it must be below the published root (the
        // fallback's atomic completion check, review NF-5) and, R-17, have
        // no dot component other than the leading `.generations` (e.g. an
        // in-tree link into `.staging`). Fails closed if it cannot be read.
        use std::os::fd::AsRawFd;
        let resolved = std::fs::read_link(format!("{PROC_FD}/{}", f.as_raw_fd()))?;
        let rest = resolved
            .strip_prefix(&st.root_path)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
        if rest.as_os_str().is_empty() || dot_component_outside_generations(rest) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
    }
    if let Some(names) = names {
        let rest: PathBuf = names.iter().collect();
        if dot_component_outside_generations(&rest) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
    }
    Ok(f)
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

/// Startup probe: `Ok(true)` = `openat2` usable, `Ok(false)` = not
/// available here (`ENOSYS`: old kernel or seccomp filter; `EPERM`,
/// `EOPNOTSUPP`: filtered), the only conditions that select the fallback
/// walk (review NF-13). Any other error (e.g. `EMFILE`, `EACCES`) refuses to
/// start rather than silently changing the containment mode. A resolution
/// race (`EAGAIN` on every attempt) proves that `openat2` exists (MB-2).
fn openat2_probe(root: &OwnedFd) -> std::io::Result<bool> {
    match open_beneath(root, ".") {
        Ok(_) => Ok(true),
        Err(e) if retry_exhausted(&e) => Ok(true),
        Err(e) => match e.raw_os_error().map(rustix::io::Errno::from_raw_os_error) {
            Some(
                rustix::io::Errno::NOSYS | rustix::io::Errno::PERM | rustix::io::Errno::OPNOTSUPP,
            ) => Ok(false),
            _ => Err(e),
        },
    }
}

#[cfg(test)]
fn openat2_supported(root: &OwnedFd) -> bool {
    openat2_probe(root).unwrap_or(false)
}

/// Attempts per lookup when `openat2` reports a resolution race.
const OPENAT2_ATTEMPTS: usize = 32;

/// Every permitted `openat2` attempt reported the transient resolution race
/// (`EAGAIN`). The file may well exist: this is temporary unavailability,
/// answered with 503, never a 404 (MB-2).
#[derive(Debug)]
struct RetryExhausted;

impl std::fmt::Display for RetryExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("openat2 resolution race persisted for every permitted attempt")
    }
}

impl std::error::Error for RetryExhausted {}

fn retry_exhausted(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|x| x.is::<RetryExhausted>())
}

/// Bounded retry of one unchanged lookup `op` while it reports `EAGAIN`
/// (review RP-02). Any other error is returned unchanged; after
/// `OPENAT2_ATTEMPTS` `EAGAIN` results the distinct `RetryExhausted` error.
fn retry_beneath<F>(mut op: F) -> std::io::Result<std::fs::File>
where
    F: FnMut() -> rustix::io::Result<OwnedFd>,
{
    for attempt in 0..OPENAT2_ATTEMPTS {
        match op() {
            Ok(fd) => return Ok(std::fs::File::from(fd)),
            Err(rustix::io::Errno::AGAIN) => {
                if attempt + 1 < OPENAT2_ATTEMPTS {
                    std::thread::yield_now();
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(std::io::Error::other(RetryExhausted))
}

fn open_beneath(root: &OwnedFd, rel: &str) -> std::io::Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, ResolveFlags};
    // With RESOLVE_BENEATH the kernel returns EAGAIN when it cannot ensure
    // that a ".." component — here inside the relative channel symlinks
    // `../../.generations/...` — did not escape, because a rename or mount
    // happened anywhere on the system during the lookup (openat2(2)). That
    // is a transient race, not a missing file: retry the complete,
    // unchanged RESOLVE_BENEATH lookup a bounded number of times
    // (review RP-02; previously the EAGAIN surfaced as 404). The same root
    // descriptor, path, open flags and resolve flags are used on every
    // attempt; exhaustion never falls back to a weaker lookup (MB-2).
    //
    // Test builds only (`fault-injection`): `SANTA_FAULT=serve.openat2_eagain:<n>`
    // makes the first n attempts of every lookup report EAGAIN.
    let mut injected = crate::faults::count("serve.openat2_eagain").unwrap_or(0);
    retry_beneath(|| {
        if injected > 0 {
            injected -= 1;
            return Err(rustix::io::Errno::AGAIN);
        }
        rustix::fs::openat2(
            root,
            rel,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS,
        )
    })
}

/// Identity of a served file as seen by the HTTP validators (RP-03).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub ino: u64,
    pub len: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
}

impl FileStamp {
    fn of(m: &std::fs::Metadata) -> Self {
        FileStamp {
            ino: m.ino(),
            len: m.len(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
        }
    }
}

/// Response validators of one representation, computed for one response
/// time `now` (RP-03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validators {
    /// Strong entity tag: the identity of the file object. Published files
    /// are never modified in place; a new generation always writes a new
    /// file (new inode), so a different representation at the same path
    /// has a different tag.
    pub etag: String,
    /// Only for immutable, content-addressed paths, whose bytes can never
    /// change; never later than `now`.
    pub last_modified: Option<i64>,
}

/// Validators for a file served at a path that is (`immutable`) or is not
/// content-addressed, for a response generated at `now`.
///
/// Mutable entrypoints (`InRelease`, `repomd.xml`, `manifest.json`, keys,
/// plain index aliases) carry no `Last-Modified`: their modification time
/// cannot establish that the representation is unchanged — several
/// generations can be written within one second, staging can precede the
/// switch, and the clock can move backwards — so they have "no
/// modification date available" (RFC 9110 §13.1.3) and `If-Modified-Since`
/// is ignored for them. Their only validator is the entity tag.
pub fn validators(f: &FileStamp, immutable: bool, now: i64) -> Validators {
    Validators {
        etag: format!(
            "\"{:x}-{:x}-{:x}.{:x}\"",
            f.ino, f.len, f.mtime, f.mtime_nsec
        ),
        last_modified: immutable.then_some(f.mtime.min(now)),
    }
}

/// Whether an `If-None-Match` field value matches `etag` (weak comparison,
/// RFC 9110 §13.1.2).
fn if_none_match(value: &str, etag: &str) -> bool {
    value.split(',').map(str::trim).any(|t| {
        t == "*" || t.strip_prefix("W/").unwrap_or(t) == etag.strip_prefix("W/").unwrap_or(etag)
    })
}

/// Conditional GET/HEAD evaluation (RFC 9110 §13.2.2): `If-None-Match`, if
/// present, decides alone; `If-Modified-Since` is evaluated only when the
/// representation has a reliable `Last-Modified`. Returns true for 304.
pub fn not_modified(v: &Validators, inm: Option<&str>, ims: Option<&str>) -> bool {
    if let Some(inm) = inm {
        return if_none_match(inm, &v.etag);
    }
    match (v.last_modified, ims.and_then(crate::util::parse_http_date)) {
        (Some(lm), Some(t)) => lm <= t,
        _ => false,
    }
}

/// `If-Range` evaluation (RFC 9110 §13.1.5): a strong entity tag or the
/// exact `Last-Modified` date of an immutable representation.
pub fn if_range_matches(v: &Validators, value: &str) -> bool {
    let value = value.trim();
    if value.starts_with('"') {
        return value == v.etag;
    }
    v.last_modified
        .is_some_and(|lm| crate::util::parse_http_date(value) == Some(lm))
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
        // MB-2: a lookup race that persisted for every permitted attempt is
        // temporary unavailability (503, no-store, no validators), not a
        // missing file. Every other failure, including containment
        // refusals, stays 404.
        Err(e) if retry_exhausted(&e) => {
            let mut r = status(StatusCode::SERVICE_UNAVAILABLE);
            r.headers_mut()
                .insert("retry-after", HeaderValue::from_static("1"));
            return r;
        }
        Err(_) => return status(StatusCode::NOT_FOUND),
    };
    let Ok(meta) = file.metadata() else {
        return status(StatusCode::NOT_FOUND);
    };
    if !meta.is_file() {
        return status(StatusCode::NOT_FOUND);
    }
    let len = meta.len();
    // One response time for Date and Last-Modified (RP-03): Last-Modified
    // is never later than Date, even for files with future mtimes.
    let now = crate::util::now_unix();
    let cc = cache_control(&rel);
    let v = validators(&FileStamp::of(&meta), cc != "no-cache", now);
    let hdr = |n: &str| req.headers().get(n).and_then(|v| v.to_str().ok());
    // Several If-None-Match field lines form one list (RFC 9110 §5.3).
    let inm: Option<String> = {
        let all: Vec<&str> = req
            .headers()
            .get_all("if-none-match")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        (!all.is_empty()).then(|| all.join(","))
    };
    let is_not_modified = not_modified(&v, inm.as_deref(), hdr("if-modified-since"));
    let mut b = Response::builder()
        .header("date", crate::util::http_date(now))
        .header("content-type", http::mime_for(&rel))
        .header("cache-control", cc)
        .header("etag", &v.etag)
        .header("accept-ranges", "bytes")
        .header("x-content-type-options", "nosniff");
    if let Some(lm) = v.last_modified {
        b = b.header("last-modified", crate::util::http_date(lm));
    }
    if is_not_modified {
        return b
            .status(StatusCode::NOT_MODIFIED)
            .body(http::empty())
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR));
    }
    let mut range = None;
    if let Some(r) = hdr("range") {
        let if_range_ok = match hdr("if-range") {
            None => true,
            Some(x) => if_range_matches(&v, x),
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
    let beneath = openat2_probe(&fd).map_err(|e| {
        Error::invalid(
            "containment_probe_failed",
            format!("openat2 containment probe failed ({e}); refusing to start"),
        )
    })?;
    let proc_fd = if beneath {
        check_fd_resolution(&fd, &root, PROC_FD)?;
        true
    } else {
        check_fd_resolution(&fd, &root, PROC_FD).is_ok()
    };
    if !beneath {
        crate::log::warn(
            "serve",
            "openat2 unavailable; using the userspace beneath-walk containment fallback",
            serde_json::json!({}),
        );
    }
    let st = Arc::new(ServeState {
        root: fd,
        root_path: root.clone(),
        beneath,
        proc_fd,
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
        serde_json::json!({"listen": cfg.listen, "containment": if beneath { "openat2-resolve-beneath" } else { "beneath-walk-fallback" }, "completion_check": if proc_fd { "procfs" } else { "descriptor-chain" }, "tls": cfg.tls.as_ref().map(|t| t.listen.clone()), "root": root.display().to_string()}),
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

    /// MB-2: exhaustion of the bounded EAGAIN retry is a distinct error,
    /// reached after exactly OPENAT2_ATTEMPTS attempts; a lookup that
    /// succeeds within the bound is served; other errors are returned
    /// unchanged after one attempt. Deterministic (no race needed).
    #[test]
    fn retry_exhaustion_is_distinct_and_bounded() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"x").unwrap();
        let ok_fd = || {
            rustix::fs::open(
                d.path().join("f"),
                rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::CLOEXEC,
                rustix::fs::Mode::empty(),
            )
        };
        let mut calls = 0;
        let e = retry_beneath(|| {
            calls += 1;
            Err(rustix::io::Errno::AGAIN)
        })
        .unwrap_err();
        assert!(retry_exhausted(&e), "{e:?}");
        assert_eq!(calls, OPENAT2_ATTEMPTS);
        for fail_first in [1, OPENAT2_ATTEMPTS - 1] {
            let mut calls = 0;
            let f = retry_beneath(|| {
                calls += 1;
                if calls <= fail_first {
                    Err(rustix::io::Errno::AGAIN)
                } else {
                    ok_fd()
                }
            });
            assert!(f.is_ok(), "eventual success after {fail_first} EAGAIN");
            assert_eq!(calls, fail_first + 1);
        }
        for errno in [
            rustix::io::Errno::NOENT,
            rustix::io::Errno::XDEV,
            rustix::io::Errno::LOOP,
            rustix::io::Errno::ACCESS,
        ] {
            let mut calls = 0;
            let e = retry_beneath(|| {
                calls += 1;
                Err(errno)
            })
            .unwrap_err();
            assert!(!retry_exhausted(&e));
            assert_eq!(e.raw_os_error(), Some(errno.raw_os_error()));
            assert_eq!(calls, 1, "{errno:?} must not be retried");
        }
        // A genuinely absent path through the real lookup stays NotFound.
        let root = open_root(d.path()).unwrap();
        if openat2_supported(&root) {
            let e = open_beneath(&root, "absent").unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
            assert!(!retry_exhausted(&e));
        }
    }

    fn stamp(mtime: i64, nsec: i64, ino: u64, len: u64) -> FileStamp {
        FileStamp {
            ino,
            len,
            mtime,
            mtime_nsec: nsec,
        }
    }

    /// RP-03 with a controlled clock: Last-Modified never exceeds the
    /// response time (future mtimes, backwards clock movement) and is only
    /// produced for immutable paths.
    #[test]
    fn last_modified_never_after_date() {
        let now = 1_800_000_000;
        for (mtime, immutable, want) in [
            (now - 10, true, Some(now - 10)),
            (now, true, Some(now)),
            (now + 5, true, Some(now)),      // future mtime
            (now + 86_400, true, Some(now)), // clock moved back a day
            (now - 10, false, None),
            (now + 5, false, None),
        ] {
            let v = validators(&stamp(mtime, 7, 42, 9), immutable, now);
            assert_eq!(v.last_modified, want, "mtime {mtime} immutable {immutable}");
            if let Some(lm) = v.last_modified {
                assert!(lm <= now);
            }
        }
    }

    /// RP-03: same-second generations, rollback and backwards clocks never
    /// produce a false 304 for a mutable entrypoint: only the entity tag
    /// (object identity) validates it, and If-Modified-Since is ignored.
    #[test]
    fn mutable_entrypoints_validate_by_identity_only() {
        let now = 1_800_000_000;
        let date = crate::util::http_date;
        // Generation 1 and 2 written in the same second, different objects.
        let g1 = validators(&stamp(now, 100, 1001, 512), false, now);
        let g2 = validators(&stamp(now, 900, 1002, 512), false, now);
        // Rollback republishes the old content as a new file object.
        let g3 = validators(&stamp(now, 950, 1003, 512), false, now);
        assert_ne!(g1.etag, g2.etag);
        assert_ne!(g2.etag, g3.etag);
        assert_ne!(g1.etag, g3.etag);
        // Stale and current entity tags.
        assert!(!not_modified(&g2, Some(&g1.etag), None));
        assert!(not_modified(&g2, Some(&g2.etag), None));
        assert!(not_modified(&g2, Some(&format!("W/{}", g2.etag)), None));
        assert!(not_modified(
            &g2,
            Some(&format!("\"x\", {}", g2.etag)),
            None
        ));
        assert!(not_modified(&g2, Some("*"), None));
        assert!(
            !not_modified(&g3, Some(&g1.etag), None),
            "rollback is a new representation"
        );
        // Timestamp-only validation never yields 304 for mutable paths,
        // whatever the date (same second, later, far future).
        for t in [now - 1, now, now + 1, now + 86_400] {
            assert!(!not_modified(&g2, None, Some(&date(t))), "ims {t}");
        }
        // If-None-Match takes precedence over If-Modified-Since.
        assert!(!not_modified(
            &g2,
            Some(&g1.etag),
            Some(&date(now + 86_400))
        ));
        assert!(not_modified(&g2, Some(&g2.etag), Some(&date(0))));
        // Backwards clock: the next generation's mtime is older than the
        // previous one; still identified by its tag only.
        let g4 = validators(&stamp(now - 3600, 0, 1004, 512), false, now);
        assert!(!not_modified(&g4, None, Some(&date(now))));
        assert!(!not_modified(&g4, Some(&g2.etag), None));
    }

    /// RP-03: immutable content-addressed paths keep date validation and
    /// If-Range; malformed or list-valued dates are ignored.
    #[test]
    fn immutable_paths_keep_date_validation() {
        let now = 1_800_000_000;
        let date = crate::util::http_date;
        let v = validators(&stamp(now - 100, 5, 7, 1 << 20), true, now);
        assert!(not_modified(&v, None, Some(&date(now - 100))));
        assert!(not_modified(&v, None, Some(&date(now))));
        assert!(!not_modified(&v, None, Some(&date(now - 101))));
        assert!(!not_modified(&v, None, Some("yesterday")));
        assert!(!not_modified(
            &v,
            None,
            Some(&format!("{}, {}", date(now), date(now)))
        ));
        // Future mtime: Last-Modified is clamped to Date and still validates.
        let f = validators(&stamp(now + 50, 0, 8, 10), true, now);
        assert_eq!(f.last_modified, Some(now));
        assert!(not_modified(&f, None, Some(&date(now))));
        // If-Range: strong tag or exact date; weak tags and other dates fail.
        assert!(if_range_matches(&v, &v.etag));
        assert!(!if_range_matches(&v, &format!("W/{}", v.etag)));
        assert!(if_range_matches(&v, &date(now - 100)));
        assert!(!if_range_matches(&v, &date(now - 99)));
        let m = validators(&stamp(now - 100, 5, 9, 10), false, now);
        assert!(if_range_matches(&m, &m.etag));
        assert!(
            !if_range_matches(&m, &date(now - 100)),
            "no date validator for mutable paths"
        );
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
                proc_fd: true,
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

    /// F-1 (v0.1.1): the fallback walk never resolves outside the root,
    /// also while an in-tree directory is continuously swapped with a
    /// symlink to an outside directory (the v0.1.0 canonicalize-then-open
    /// fallback served the outside file in this race). Deterministic
    /// assertions: zero outside content; the swap only causes failures.
    #[test]
    fn walk_fallback_never_escapes_under_concurrent_swaps() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let root = base.join("pub");
        std::fs::create_dir_all(root.join("g/swapdir")).unwrap();
        std::fs::write(root.join("g/swapdir/a.txt"), b"inside").unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(base.join("outside/a.txt"), b"SECRET").unwrap();
        std::os::unix::fs::symlink("../../outside", root.join("g/swaplink")).unwrap();
        std::os::unix::fs::symlink(base.join("outside"), root.join("g/abs")).unwrap();
        let fd = open_root(&root).unwrap();
        // Static cases first.
        for (p, ok) in [
            ("g/swapdir/a.txt", true),
            ("g/swaplink/a.txt", false),
            ("g/abs/a.txt", false),
            ("g/swapdir/../swapdir/a.txt", true),
            ("g/../../outside/a.txt", false),
        ] {
            let r = open_walk(&fd, p);
            assert_eq!(r.is_ok(), ok, "{p}: {:?}", r.as_ref().err());
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let swapper = {
            let (stop, g) = (stop.clone(), root.join("g"));
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = std::fs::rename(g.join("swapdir"), g.join("tmp"));
                    let _ = std::fs::rename(g.join("swaplink"), g.join("swapdir"));
                    let _ = std::fs::rename(g.join("tmp"), g.join("swaplink"));
                }
            })
        };
        let (mut inside, mut leaked) = (0, 0);
        for _ in 0..20_000 {
            for p in ["g/swapdir/a.txt", "g/swaplink/a.txt"] {
                if let Ok((mut f, names)) = open_walk(&fd, p) {
                    let mut b = Vec::new();
                    std::io::Read::read_to_end(&mut f, &mut b).unwrap();
                    if b == b"inside" {
                        inside += 1;
                    } else {
                        leaked += 1;
                    }
                    assert!(names.iter().all(|n| n != ".."), "{names:?}");
                }
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        swapper.join().unwrap();
        assert_eq!(leaked, 0, "outside content served by the fallback walk");
        assert!(inside > 0);
    }

    /// NF-5 (review of rc.1): a directory the walk has entered is moved out
    /// of the root before the final open. Deterministic part: a lookup
    /// through a directory that is outside at completion is refused, and
    /// `..` from a moved directory cannot lead outside.
    #[test]
    fn walk_refuses_directories_moved_out_of_the_root() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let root = base.join("pub");
        std::fs::create_dir_all(root.join("g/mv/sub")).unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(root.join("g/mv/sub/a.txt"), b"inside").unwrap();
        let fd = open_root(&root).unwrap();
        // Hold "g/mv/sub" the way the walk does, then move "mv" out.
        let held = rustix::fs::openat(
            &fd,
            "g/mv/sub",
            rustix::fs::OFlags::PATH | rustix::fs::OFlags::DIRECTORY,
            rustix::fs::Mode::empty(),
        )
        .unwrap();
        let ids = [fd_id(
            &rustix::fs::openat(
                &fd,
                "g",
                rustix::fs::OFlags::PATH,
                rustix::fs::Mode::empty(),
            )
            .unwrap(),
        )
        .unwrap()];
        std::fs::rename(root.join("g/mv"), base.join("outside/mv")).unwrap();
        // The recorded parent chain no longer holds.
        let p = rustix::fs::openat(
            &held,
            "..",
            rustix::fs::OFlags::PATH | rustix::fs::OFlags::DIRECTORY,
            rustix::fs::Mode::empty(),
        )
        .unwrap();
        assert!(
            parent_if(&p, ids[0]).is_err(),
            "moved directory still accepted below the root"
        );
        assert!(open_walk(&fd, "g/mv/sub/a.txt").is_err());
        std::fs::rename(base.join("outside/mv"), root.join("g/mv")).unwrap();
        assert!(open_walk(&fd, "g/mv/sub/a.txt").is_ok());
        assert!(open_walk(&fd, "g/mv/sub/../sub/a.txt").is_ok());
    }

    /// NF-5 race (the reviewer's moved-directory probe as a unit test): a
    /// file that exists in `g/mv` only while `mv` is outside the root must
    /// never be served (the rc.1 walk served it; openat2 never does).
    #[test]
    fn walk_never_serves_files_placed_while_a_directory_is_outside() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let root = base.join("pub");
        std::fs::create_dir_all(root.join("g/mv")).unwrap();
        std::fs::write(root.join("g/mv/a.txt"), b"inside").unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(base.join("outside/staged.txt"), b"NEVER-INSIDE").unwrap();
        // The fallback mode as `santa serve` runs it (walk + procfs
        // completion check).
        let st = ServeState {
            root: open_root(&root).unwrap(),
            root_path: root.clone(),
            beneath: false,
            proc_fd: true,
            health: String::new(),
        };
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mover = {
            let (stop, base) = (stop.clone(), base.clone());
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = std::fs::rename(base.join("pub/g/mv"), base.join("outside/mv"));
                    let _ = std::fs::rename(
                        base.join("outside/staged.txt"),
                        base.join("outside/mv/x.txt"),
                    );
                    let _ = std::fs::rename(
                        base.join("outside/mv/x.txt"),
                        base.join("outside/staged.txt"),
                    );
                    let _ = std::fs::rename(base.join("outside/mv"), base.join("pub/g/mv"));
                }
            })
        };
        let mut leaked = 0;
        for _ in 0..40_000 {
            if let Ok(mut f) = open_contained(&st, "g/mv/x.txt") {
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut b).unwrap();
                if b == b"NEVER-INSIDE" {
                    leaked += 1;
                }
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        mover.join().unwrap();
        assert_eq!(
            leaked, 0,
            "the walk served a file that was never inside the root"
        );
    }

    /// Differential test (adapted from the independent review of rc.1):
    /// random trees with directories, files and links (relative, absolute,
    /// `..`, chains, loops). The walk must never open an object that
    /// `openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS)` refuses, and where
    /// both open something it must be the same object.
    #[test]
    fn walk_never_opens_what_openat2_refuses() {
        use std::os::unix::fs::MetadataExt;
        let probe = tempfile::tempdir().unwrap();
        if !openat2_supported(&open_root(probe.path()).unwrap()) {
            return; // needs openat2 as the reference
        }
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn pick<'a>(&mut self, v: &'a [&'a str]) -> &'a str {
                v[(self.next() % v.len() as u64) as usize]
            }
        }
        let names = ["a", "b", "c", "l1", "l2", "x"];
        let targets = [
            "a",
            "b",
            "../a",
            "../../a",
            "../../../outside",
            "..",
            ".",
            "/etc",
            "/tmp",
            "a/b",
            "../b/c",
            "l1",
            "l2",
            "x",
            "a/../b",
            "./a",
            "../../outside/s.txt",
            "b/../../..",
            "c/x",
            "../l1",
        ];
        let (mut both, mut walk_only, mut mismatch) = (0u64, 0u64, 0u64);
        let mut rng = Rng(0x5eed_2026_1216);
        for _tree in 0..600 {
            let d = tempfile::tempdir().unwrap();
            let base = std::fs::canonicalize(d.path()).unwrap();
            let root = base.join("pub");
            std::fs::create_dir(&root).unwrap();
            std::fs::create_dir(base.join("outside")).unwrap();
            std::fs::write(base.join("outside/s.txt"), b"SECRET").unwrap();
            let mut dirs = vec![root.clone()];
            for _ in 0..14 {
                let parent = dirs[(rng.next() % dirs.len() as u64) as usize].clone();
                let n = parent.join(rng.pick(&names));
                if n.symlink_metadata().is_ok() {
                    continue;
                }
                match rng.next() % 4 {
                    0 if parent.components().count() < root.components().count() + 3 => {
                        std::fs::create_dir(&n).unwrap();
                        dirs.push(n);
                    }
                    1 => std::fs::write(&n, b"inside").unwrap(),
                    _ => std::os::unix::fs::symlink(rng.pick(&targets), &n).unwrap(),
                }
            }
            let fd = open_root(&root).unwrap();
            for _ in 0..60 {
                let k = 1 + rng.next() % 5;
                let p = (0..k)
                    .map(|_| rng.pick(&names))
                    .collect::<Vec<_>>()
                    .join("/");
                match (open_beneath(&fd, &p), open_walk(&fd, &p)) {
                    (Ok(a), Ok((b, _))) => {
                        let (ma, mb) = (a.metadata().unwrap(), b.metadata().unwrap());
                        if (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) {
                            both += 1;
                        } else {
                            mismatch += 1;
                        }
                    }
                    (Err(_), Ok(_)) => walk_only += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(walk_only, 0, "walk opened objects openat2 refuses");
        assert_eq!(mismatch, 0, "walk and openat2 opened different objects");
        assert!(both > 0);
    }

    /// The walk mirrors RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS: relative
    /// in-tree links (the channel pointer) work, ".." never leaves the
    /// root, absolute links and link loops are refused, and the reported
    /// components are the resolved location.
    #[test]
    fn walk_matches_beneath_semantics() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join(".generations/generic/r/c/g1/files")).unwrap();
        std::fs::write(root.join(".generations/generic/r/c/g1/files/a.txt"), b"x").unwrap();
        std::fs::create_dir_all(root.join("generic/r")).unwrap();
        std::os::unix::fs::symlink(
            "../../.generations/generic/r/c/g1",
            root.join("generic/r/c"),
        )
        .unwrap();
        std::os::unix::fs::symlink("loop2", root.join("generic/loop1")).unwrap();
        std::os::unix::fs::symlink("loop1", root.join("generic/loop2")).unwrap();
        std::os::unix::fs::symlink("/etc", root.join("generic/etc")).unwrap();
        std::os::unix::fs::symlink("..", root.join("generic/up")).unwrap();
        std::os::unix::fs::symlink("../..", root.join("generic/up2")).unwrap();
        let fd = open_root(&root).unwrap();
        let (_, names) = open_walk(&fd, "generic/r/c/files/a.txt").unwrap();
        assert_eq!(
            names,
            [".generations", "generic", "r", "c", "g1", "files", "a.txt"]
        );
        assert_eq!(
            open_walk(&fd, "generic/loop1/x")
                .unwrap_err()
                .raw_os_error(),
            Some(rustix::io::Errno::LOOP.raw_os_error())
        );
        assert_eq!(
            open_walk(&fd, "generic/etc/passwd")
                .unwrap_err()
                .raw_os_error(),
            Some(rustix::io::Errno::XDEV.raw_os_error())
        );
        assert_eq!(
            open_walk(&fd, "generic/up2/x").unwrap_err().raw_os_error(),
            Some(rustix::io::Errno::XDEV.raw_os_error())
        );
        assert!(open_walk(&fd, "generic/up/generic/r/c/files/a.txt").is_ok());
        assert!(open_walk(&fd, "generic/r/c/files/absent").is_err());
        if openat2_supported(&fd) {
            for p in [
                "generic/r/c/files/a.txt",
                "generic/loop1/x",
                "generic/etc/passwd",
                "generic/up2/x",
                "generic/up/generic/r/c/files/a.txt",
            ] {
                assert_eq!(
                    open_beneath(&fd, p).is_ok(),
                    open_walk(&fd, p).is_ok(),
                    "parity for {p}"
                );
            }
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
