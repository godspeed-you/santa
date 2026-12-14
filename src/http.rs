//! Shared HTTP plumbing (hyper 1) for the management API, the public server
//! and the CLI client.

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::BoxBody};
use hyper::body::{Body, Frame, SizeHint};
use hyper::{Response, StatusCode};

use crate::error::Error;

pub type HttpBody = BoxBody<Bytes, std::io::Error>;

pub fn full(b: impl Into<Bytes>) -> HttpBody {
    Full::new(b.into())
        .map_err(|e: Infallible| match e {})
        .boxed()
}

pub fn empty() -> HttpBody {
    full(Bytes::new())
}

/// JSON response with request ID header.
pub fn json(status: StatusCode, v: &serde_json::Value, request_id: &str) -> Response<HttpBody> {
    let mut body = serde_json::to_vec(v).unwrap_or_default();
    body.push(b'\n');
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .header("x-request-id", request_id)
        .header("x-content-type-options", "nosniff")
        .body(full(body))
        .unwrap_or_else(|_| Response::new(empty()))
}

/// Structured error body: `code`, `message`, `request_id` and optional safe `details`.
pub fn error(e: &Error, request_id: &str) -> Response<HttpBody> {
    let status = StatusCode::from_u16(e.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut v = serde_json::json!({"error": {"code": e.code, "message": e.message, "request_id": request_id}});
    if let Some(d) = &e.details {
        v["error"]["details"] = d.clone();
    }
    let mut r = json(status, &v, request_id);
    if e.kind == crate::error::Kind::Busy || e.kind == crate::error::Kind::Unavailable {
        r.headers_mut()
            .insert("retry-after", hyper::header::HeaderValue::from_static("5"));
    }
    r
}

/// A bounded streaming body over a tokio file, reading at most `len` bytes
/// in 64 KiB chunks. Memory use is independent of file size.
pub struct FileBody {
    file: tokio::fs::File,
    remaining: u64,
    buf: Vec<u8>,
}

impl FileBody {
    pub fn new(file: tokio::fs::File, len: u64) -> Self {
        FileBody {
            file,
            remaining: len,
            buf: vec![0u8; 64 * 1024],
        }
    }
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        use tokio::io::AsyncRead;
        let this = &mut *self;
        if this.remaining == 0 {
            return Poll::Ready(None);
        }
        let want = this
            .buf
            .len()
            .min(usize::try_from(this.remaining).unwrap_or(usize::MAX));
        let mut rb = tokio::io::ReadBuf::new(&mut this.buf[..want]);
        match Pin::new(&mut this.file).poll_read(cx, &mut rb) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) => {
                let n = rb.filled().len();
                if n == 0 {
                    return Poll::Ready(Some(Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "file shorter than expected",
                    ))));
                }
                this.remaining -= n as u64;
                Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(
                    &this.buf[..n],
                )))))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.remaining == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.remaining)
    }
}

/// Strict percent-decoding for query values (UTF-8 required).
pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = b.get(i + 1..i + 3)?;
                let v = u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
                out.push(v);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Parses a query string into key/value pairs; duplicate keys are rejected.
pub fn parse_query(q: Option<&str>) -> Result<std::collections::BTreeMap<String, String>, Error> {
    let mut m = std::collections::BTreeMap::new();
    let Some(q) = q else { return Ok(m) };
    if q.len() > 4096 {
        return Err(Error::invalid("malformed_request", "query string too long"));
    }
    for part in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let k = percent_decode(k)
            .ok_or_else(|| Error::invalid("malformed_request", "invalid query encoding"))?;
        let v = percent_decode(v)
            .ok_or_else(|| Error::invalid("malformed_request", "invalid query encoding"))?;
        if m.insert(k, v).is_some() {
            return Err(Error::invalid(
                "malformed_request",
                "duplicate query parameter",
            ));
        }
    }
    Ok(m)
}

pub fn percent_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Minimal MIME mapping for repository content.
pub fn mime_for(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "deb" => "application/vnd.debian.binary-package",
        "rpm" => "application/x-rpm",
        "gz" => "application/gzip",
        "xz" => "application/x-xz",
        "zst" => "application/zstd",
        "xml" => "application/xml",
        "json" => "application/json",
        "asc" | "gpg" => "application/pgp-signature",
        "tar" => "application/x-tar",
        "txt" => "text/plain; charset=utf-8",
        _ => match name {
            "InRelease" | "Release" | "Packages" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query() {
        let q = parse_query(Some("format=deb&display_name=a%20b.deb&x=")).unwrap();
        assert_eq!(q["display_name"], "a b.deb");
        assert!(parse_query(Some("a=1&a=2")).is_err());
        assert!(parse_query(Some("a=%zz")).is_err());
        assert!(parse_query(Some("a=%ff")).is_err());
        assert_eq!(percent_encode("a b/c"), "a%20b%2Fc");
    }
}
