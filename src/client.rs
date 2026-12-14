//! Management API client used by the CLI (local socket or remote mTLS).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;

use crate::http::{self, HttpBody};

/// CLI exit codes (stable).
pub mod exit {
    pub const OK: i32 = 0;
    pub const FAILURE: i32 = 1;
    pub const INVALID: i32 = 2;
    pub const AUTH: i32 = 3;
    pub const CONFLICT: i32 = 4;
    pub const UNAVAILABLE: i32 = 5;
}

#[derive(Debug)]
pub struct CliError {
    pub exit: i32,
    pub message: String,
    pub body: Option<serde_json::Value>,
}

impl CliError {
    pub fn new(exit: i32, m: impl Into<String>) -> Self {
        CliError {
            exit,
            message: m.into(),
            body: None,
        }
    }
}

impl From<crate::error::Error> for CliError {
    fn from(e: crate::error::Error) -> Self {
        use crate::error::Kind;
        let exit = match e.kind {
            Kind::Invalid | Kind::NotFound | Kind::TooLarge => exit::INVALID,
            Kind::Forbidden | Kind::Unauthenticated => exit::AUTH,
            Kind::Conflict => exit::CONFLICT,
            Kind::Busy | Kind::Unavailable => exit::UNAVAILABLE,
            _ => exit::FAILURE,
        };
        CliError {
            exit,
            message: e.to_string(),
            body: None,
        }
    }
}

pub fn exit_for_status(s: StatusCode) -> i32 {
    match s.as_u16() {
        200..=299 => exit::OK,
        401 | 403 => exit::AUTH,
        409 => exit::CONFLICT,
        429 | 502 | 503 | 504 => exit::UNAVAILABLE,
        400..=499 => exit::INVALID,
        _ => exit::FAILURE,
    }
}

#[derive(Clone)]
pub enum Endpoint {
    Unix(PathBuf),
    Tls {
        host: String,
        port: u16,
        config: Arc<rustls::ClientConfig>,
    },
}

#[derive(Clone)]
pub struct Client {
    ep: Endpoint,
    timeout: Duration,
}

trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Io for T {}

/// Parses `https://host:port` (no path, no plain HTTP).
pub fn parse_endpoint(url: &str) -> Result<(String, u16), CliError> {
    let rest = url.strip_prefix("https://").ok_or_else(|| {
        CliError::new(
            exit::INVALID,
            "remote endpoints must use https:// (mutual TLS)",
        )
    })?;
    let rest = rest.trim_end_matches('/');
    if rest.contains('/') || rest.contains('@') {
        return Err(CliError::new(
            exit::INVALID,
            "endpoint must be https://host:port",
        ));
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (
            h,
            p.parse()
                .map_err(|_| CliError::new(exit::INVALID, "invalid endpoint port"))?,
        ),
        _ => (rest, 443),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(CliError::new(exit::INVALID, "endpoint host missing"));
    }
    Ok((host.to_string(), port))
}

impl Client {
    pub fn new(ep: Endpoint, timeout: Duration) -> Self {
        Client { ep, timeout }
    }

    async fn connect(&self) -> Result<Box<dyn Io>, CliError> {
        let unavailable = |m: String| CliError::new(exit::UNAVAILABLE, m);
        match &self.ep {
            Endpoint::Unix(p) => {
                let s = tokio::net::UnixStream::connect(p).await.map_err(|e| {
                    unavailable(format!(
                        "cannot connect to management socket {}: {e}",
                        p.display()
                    ))
                })?;
                Ok(Box::new(s))
            }
            Endpoint::Tls { host, port, config } => {
                let tcp = tokio::net::TcpStream::connect((host.as_str(), *port))
                    .await
                    .map_err(|e| unavailable(format!("cannot connect to {host}:{port}: {e}")))?;
                let name = rustls::pki_types::ServerName::try_from(host.clone())
                    .map_err(|_| CliError::new(exit::INVALID, "invalid server name"))?;
                let tls = tokio_rustls::TlsConnector::from(config.clone())
                    .connect(name, tcp)
                    .await
                    .map_err(|e| {
                        CliError::new(exit::AUTH, format!("TLS handshake with {host} failed: {e}"))
                    })?;
                Ok(Box::new(tls))
            }
        }
    }

    pub async fn send(&self, req: Request<HttpBody>) -> Result<Response<Incoming>, CliError> {
        let fut = async {
            let io = self.connect().await?;
            let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
                .await
                .map_err(|e| {
                    CliError::new(exit::UNAVAILABLE, format!("HTTP handshake failed: {e}"))
                })?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            sender
                .send_request(req)
                .await
                .map_err(|e| CliError::new(exit::UNAVAILABLE, format!("request failed: {e}")))
        };
        tokio::time::timeout(self.timeout, fut).await.map_err(|_| {
            CliError::new(
                exit::UNAVAILABLE,
                "request timed out (the operation may still complete; check its status)",
            )
        })?
    }

    fn builder(&self, method: Method, path: &str) -> hyper::http::request::Builder {
        let host = match &self.ep {
            Endpoint::Unix(_) => "localhost".to_string(),
            Endpoint::Tls { host, port, .. } => format!("{host}:{port}"),
        };
        Request::builder()
            .method(method)
            .uri(path)
            .header("host", host)
            .header(
                "user-agent",
                concat!("santa-cli/", env!("CARGO_PKG_VERSION")),
            )
    }

    async fn read_json(resp: Response<Incoming>) -> Result<serde_json::Value, CliError> {
        let status = resp.status();
        let body = http_body_util::Limited::new(resp.into_body(), 64 * 1024 * 1024)
            .collect()
            .await
            .map_err(|_| CliError::new(exit::UNAVAILABLE, "failed to read response"))?
            .to_bytes();
        let v: serde_json::Value = serde_json::from_slice(&body)
            .unwrap_or_else(|_| serde_json::json!({"raw": String::from_utf8_lossy(&body)}));
        if status.is_success() {
            Ok(v)
        } else {
            let e = &v["error"];
            let msg = format!(
                "{} ({}): {} [request {}]",
                status.as_u16(),
                e["code"].as_str().unwrap_or("error"),
                e["message"].as_str().unwrap_or(""),
                e["request_id"].as_str().unwrap_or("-")
            );
            Err(CliError {
                exit: exit_for_status(status),
                message: msg,
                body: Some(v),
            })
        }
    }

    pub async fn json(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, CliError> {
        let b = self.builder(method, path);
        let req = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(http::full(serde_json::to_vec(&v).unwrap_or_default())),
            None => b.body(http::empty()),
        }
        .map_err(|_| CliError::new(exit::INVALID, "invalid request"))?;
        Self::read_json(self.send(req).await?).await
    }

    /// Streams a local file as the request body (never buffered whole).
    pub async fn upload(&self, path: &str, file: &Path) -> Result<serde_json::Value, CliError> {
        let f = tokio::fs::File::open(file).await.map_err(|e| {
            CliError::new(
                exit::INVALID,
                format!("cannot open {}: {e}", file.display()),
            )
        })?;
        let len = f
            .metadata()
            .await
            .map_err(|e| {
                CliError::new(
                    exit::INVALID,
                    format!("cannot stat {}: {e}", file.display()),
                )
            })?
            .len();
        let req = self
            .builder(Method::POST, path)
            .header("content-type", "application/octet-stream")
            .header("content-length", len)
            .body(BodyExt::boxed(http::FileBody::new(f, len)))
            .map_err(|_| CliError::new(exit::INVALID, "invalid request"))?;
        Self::read_json(self.send(req).await?).await
    }

    /// Streams a response body into `out` (temporary file + rename).
    pub async fn download(&self, path: &str, out: &Path) -> Result<u64, CliError> {
        use tokio::io::AsyncWriteExt;
        if out.exists() {
            return Err(CliError::new(
                exit::INVALID,
                format!("{} already exists", out.display()),
            ));
        }
        let req = self
            .builder(Method::GET, path)
            .body(http::empty())
            .map_err(|_| CliError::new(exit::INVALID, "invalid request"))?;
        let resp = self.send(req).await?;
        if !resp.status().is_success() {
            return Err(Self::read_json(resp)
                .await
                .err()
                .unwrap_or_else(|| CliError::new(exit::FAILURE, "download failed")));
        }
        let dir = out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let tmp = dir.join(format!(
            ".{}.partial",
            out.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download")
        ));
        let mut f = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&tmp)
            .await
            .map_err(|e| {
                CliError::new(
                    exit::INVALID,
                    format!("cannot create {}: {e}", tmp.display()),
                )
            })?;
        let mut body = resp.into_body();
        let mut n = 0u64;
        while let Some(fr) = body.frame().await {
            let fr = fr.map_err(|e| {
                CliError::new(exit::UNAVAILABLE, format!("download interrupted: {e}"))
            })?;
            if let Ok(d) = fr.into_data() {
                f.write_all(&d)
                    .await
                    .map_err(|e| CliError::new(exit::FAILURE, format!("write failed: {e}")))?;
                n += d.len() as u64;
            }
        }
        f.sync_all()
            .await
            .map_err(|e| CliError::new(exit::FAILURE, format!("sync failed: {e}")))?;
        tokio::fs::rename(&tmp, out)
            .await
            .map_err(|e| CliError::new(exit::FAILURE, format!("rename failed: {e}")))?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        assert_eq!(
            parse_endpoint("https://repo-admin.example.org:8443").unwrap(),
            ("repo-admin.example.org".into(), 8443)
        );
        assert_eq!(
            parse_endpoint("https://10.0.0.1").unwrap(),
            ("10.0.0.1".into(), 443)
        );
        assert!(parse_endpoint("http://x:1").is_err());
        assert!(parse_endpoint("https://x:1/path").is_err());
        assert!(parse_endpoint("https://user@x:1").is_err());
    }
}
