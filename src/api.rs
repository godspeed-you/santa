//! Versioned REST management API (`/v1`) over a Unix socket and optional
//! HTTPS with mutual TLS (S-080..S-082). Handlers are thin: they
//! authenticate, bound and parse input, and delegate to [`Manager`].

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::Semaphore;

use crate::config::{ManageConfig, Scope};
use crate::error::{Error, Kind, Result};
use crate::http::{self, HttpBody};
use crate::manager::artifacts::ImportRequest;
use crate::manager::publish::{PublishKind, PublishRequest};
use crate::manager::repos::{CreateRepository, PutDraft};
use crate::manager::{Actor, Manager};

pub const API_VERSION: &str = "v1";

/// Connection-level identity established by the transport.
#[derive(Debug, Clone)]
pub struct Identity {
    pub id: String,
    /// `None`: authenticated transport but no authorization mapping.
    pub scope: Option<Scope>,
    /// Arrived over the local Unix socket (separate capacity from remote).
    pub local: bool,
}

pub struct ApiState {
    pub mgr: Arc<Manager>,
    /// Import concurrency is reserved per transport so remote clients can
    /// never occupy the slots a local administrator needs.
    imports_local: Arc<Semaphore>,
    imports_remote: Arc<Semaphore>,
}

impl ApiState {
    pub fn new(mgr: Arc<Manager>) -> Arc<Self> {
        let n = mgr.cfg.limits.max_concurrent_imports as usize;
        Arc::new(ApiState {
            mgr,
            imports_local: Arc::new(Semaphore::new(n)),
            imports_remote: Arc::new(Semaphore::new(n)),
        })
    }
}

/// Scope a route requires, decided from method and path alone so that it is
/// enforced *before* any request body is read (R-03). `None` for unknown
/// routes (the router answers 404/405 without reading a body).
pub fn required_scope(seg: &[&str], m: &Method) -> Option<Scope> {
    use Scope::*;
    let get = *m == Method::GET;
    Some(match (seg, m) {
        (["audit"], _) if get => Administrator,
        (["publications", _, "export"], _) if get => Publisher,
        (_, _) if get => Reader,
        (["repositories"], &Method::POST) => Administrator,
        (["repositories", _], &Method::DELETE) => Administrator,
        (["repositories", _, "channels"], &Method::POST) => Administrator,
        (["repositories", _, "signing-key" | "trusted-keys"], &Method::PUT) => Administrator,
        (["repositories", _, "channels", _, "draft"], &Method::PUT) => Publisher,
        (
            [
                "repositories",
                _,
                "channels",
                _,
                "promote" | "publish" | "rollback",
            ],
            &Method::POST,
        ) => Publisher,
        (["repositories", _, "snapshots"], &Method::POST) => Publisher,
        (["repositories", _, "snapshots", _], &Method::DELETE) => Administrator,
        (["repositories", _, "snapshots", _, "pin"], &Method::POST) => Publisher,
        (["artifacts"], &Method::POST) => Publisher,
        (["publications", _, "export"], &Method::POST) => Publisher,
        (["gc", "plan" | "apply"], &Method::POST) => Administrator,
        _ => return None,
    })
}

fn method_not_allowed(allow: &str, rid: &str) -> Response<HttpBody> {
    let mut r = http::error(
        &Error::invalid("method_not_allowed", "method not allowed for this resource"),
        rid,
    );
    if let Ok(v) = hyper::header::HeaderValue::from_str(allow) {
        r.headers_mut().insert("allow", v);
    }
    r
}

fn segment_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c))
}

async fn read_json<T: serde::de::DeserializeOwned>(
    req: Request<Incoming>,
    max: u64,
    allow_empty: bool,
) -> Result<T> {
    let deadline = Duration::from_secs(BODY_TIMEOUT.load(std::sync::atomic::Ordering::Relaxed));
    tokio::time::timeout(deadline, read_json_inner(req, max, allow_empty))
        .await
        .map_err(|_| {
            Error::invalid(
                "malformed_request",
                "request body not received within the body deadline",
            )
        })?
}

/// JSON body deadline (seconds), set from configuration at startup.
static BODY_TIMEOUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(30);

async fn read_json_inner<T: serde::de::DeserializeOwned>(
    req: Request<Incoming>,
    max: u64,
    allow_empty: bool,
) -> Result<T> {
    let ct = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let body =
        http_body_util::Limited::new(req.into_body(), usize::try_from(max).unwrap_or(usize::MAX));
    let bytes = body
        .collect()
        .await
        .map_err(|_| {
            Error::too_large(
                "body_too_large",
                "request body exceeds limit or is malformed",
            )
        })?
        .to_bytes();
    let bytes = if bytes.is_empty() && allow_empty {
        Bytes::from_static(b"{}")
    } else {
        bytes
    };
    if !(ct.starts_with("application/json") || (ct.is_empty() && bytes.as_ref() == b"{}")) {
        return Err(Error::invalid(
            "unsupported_media_type",
            "request body must be application/json",
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| Error::invalid("invalid_request", format!("invalid JSON request: {e}")))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| Error::internal("worker task failed"))?
}

fn ok(v: serde_json::Value, rid: &str) -> Result<Response<HttpBody>> {
    Ok(http::json(StatusCode::OK, &v, rid))
}

fn to_value<T: serde::Serialize>(v: T) -> serde_json::Value {
    serde_json::to_value(v).unwrap_or_default()
}

/// Handles one request.
pub async fn handle(
    st: Arc<ApiState>,
    ident: Identity,
    req: Request<Incoming>,
) -> Response<HttpBody> {
    let rid = crate::util::new_id("req");
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let res = match ident.scope {
        None => Err(Error::new(
            Kind::Forbidden,
            "unknown_identity",
            "client identity is not authorized for this API",
        )),
        Some(scope) => {
            let actor = Actor {
                id: ident.id.clone(),
                scope,
                request_id: rid.clone(),
            };
            route(&st, actor, ident.local, req, &rid).await
        }
    };
    let resp = match res {
        Ok(r) => r,
        Err(e) => {
            if matches!(e.kind, Kind::Forbidden | Kind::Unauthenticated) {
                let actor = Actor {
                    id: ident.id.clone(),
                    scope: ident.scope.unwrap_or(Scope::Reader),
                    request_id: rid.clone(),
                };
                let mgr = st.mgr.clone();
                let p = path.clone();
                let e2 = e.clone();
                let m = method.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    mgr.audit_failure(&actor, &format!("authorization.denied {m}"), &p, &e2)
                })
                .await;
            }
            if e.kind == Kind::Internal {
                crate::log::error(
                    "manage",
                    "request failed",
                    serde_json::json!({"request_id": rid, "code": e.code, "detail": e.message}),
                );
                http::error(&Error::internal("internal error"), &rid)
            } else {
                http::error(&e, &rid)
            }
        }
    };
    crate::log::info(
        "manage",
        "request",
        serde_json::json!({"request_id": rid, "identity": ident.id, "method": method.as_str(), "path": path, "status": resp.status().as_u16()}),
    );
    resp
}

async fn route(
    st: &Arc<ApiState>,
    actor: Actor,
    local: bool,
    req: Request<Incoming>,
    rid: &str,
) -> Result<Response<HttpBody>> {
    let path = req.uri().path().to_string();
    let query = http::parse_query(req.uri().query())?;
    let Some(rest) = path.strip_prefix("/v1/") else {
        return Err(Error::not_found("not_found", "no such API resource"));
    };
    let seg: Vec<&str> = rest.split('/').collect();
    if seg.iter().any(|s| !segment_ok(s)) {
        return Err(Error::not_found("not_found", "no such API resource"));
    }
    if let Some(sc) = required_scope(&seg, req.method()) {
        actor.require(sc)?;
    }
    let m = st.mgr.clone();
    let max_json = m.cfg.limits.max_json_body_bytes;
    let limit: u32 = query
        .get("limit")
        .map(|l| {
            l.parse()
                .map_err(|_| Error::invalid("invalid_limit", "limit must be a positive integer"))
        })
        .transpose()?
        .unwrap_or(100);
    let cursor = query.get("cursor").cloned();
    let method = req.method().clone();
    let a = actor.clone();
    use Method as M;
    match (seg.as_slice(), &method) {
        (["health"], &M::GET) => ok(serde_json::json!({"status": "ready"}), rid),
        (["health"], _) => Ok(method_not_allowed("GET", rid)),
        (["version"], &M::GET) => ok(
            serde_json::json!({
                "name": "santa", "version": env!("CARGO_PKG_VERSION"), "api": API_VERSION,
                "source": {"commit": env!("SANTA_SOURCE_COMMIT_EMBEDDED"), "tree": env!("SANTA_SOURCE_TREE_EMBEDDED")},
                "formats": ["apt", "rpm", "generic"],
                "capabilities": ["artifacts.stream-import", "drafts.revisioned", "snapshots", "promote", "publish", "refresh", "rollback", "export", "gc", "audit", "idempotency-keys"],
                "identity": {"id": actor.id, "scope": actor.scope.as_str()},
            }),
            rid,
        ),
        (["status"], &M::GET) => ok(blocking(move || m.status()).await?, rid),
        (["keys"], &M::GET) => ok(m.keys(), rid),
        (["audit"], &M::GET) => {
            a.require(Scope::Administrator)?;
            ok(
                to_value(blocking(move || m.audit_page(limit, cursor.as_deref())).await?),
                rid,
            )
        }
        (["repositories"], &M::GET) => ok(
            to_value(blocking(move || m.list_repositories(limit, cursor.as_deref())).await?),
            rid,
        ),
        (["repositories"], &M::POST) => {
            let body: CreateRepository = read_json(req, max_json, false).await?;
            let v = blocking(move || m.create_repository(&a, body)).await?;
            Ok(http::json(StatusCode::CREATED, &v, rid))
        }
        (["repositories"], _) => Ok(method_not_allowed("GET, POST", rid)),
        (["repositories", repo], &M::GET) => {
            let r = repo.to_string();
            ok(blocking(move || m.get_repository(&r)).await?, rid)
        }
        (["repositories", repo], &M::DELETE) => {
            let r = repo.to_string();
            let confirm = query.get("confirm").cloned();
            blocking(move || m.delete_repository(&a, &r, confirm.as_deref())).await?;
            ok(serde_json::json!({"deleted": repo}), rid)
        }
        (["repositories", _], _) => Ok(method_not_allowed("GET, DELETE", rid)),
        (["repositories", repo, "signing-key"], &M::PUT) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                signing_key: String,
            }
            let b: B = read_json(req, max_json, false).await?;
            let r = repo.to_string();
            ok(
                blocking(move || m.set_signing_key(&a, &r, &b.signing_key)).await?,
                rid,
            )
        }
        (["repositories", _, "signing-key"], _) => Ok(method_not_allowed("PUT", rid)),
        (["repositories", repo, "trusted-keys"], &M::PUT) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                trusted_keys: Vec<String>,
            }
            let b: B = read_json(req, max_json, false).await?;
            let r = repo.to_string();
            ok(
                blocking(move || m.set_trusted_keys(&a, &r, &b.trusted_keys)).await?,
                rid,
            )
        }
        (["repositories", _, "trusted-keys"], _) => Ok(method_not_allowed("PUT", rid)),
        (["repositories", repo, "channels"], &M::GET) => {
            let r = repo.to_string();
            ok(to_value(blocking(move || m.list_channels(&r)).await?), rid)
        }
        (["repositories", repo, "channels"], &M::POST) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                name: String,
            }
            let b: B = read_json(req, max_json, false).await?;
            let r = repo.to_string();
            let v = blocking(move || m.create_channel(&a, &r, &b.name)).await?;
            Ok(http::json(StatusCode::CREATED, &v, rid))
        }
        (["repositories", _, "channels"], _) => Ok(method_not_allowed("GET, POST", rid)),
        (["repositories", repo, "channels", ch], &M::GET) => {
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(blocking(move || m.get_channel(&r, &c)).await?, rid)
        }
        (["repositories", _, "channels", _], _) => Ok(method_not_allowed("GET", rid)),
        (["repositories", repo, "channels", ch, "draft"], &M::GET) => {
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(blocking(move || m.get_draft(&r, &c)).await?, rid)
        }
        (["repositories", repo, "channels", ch, "draft"], &M::PUT) => {
            let body: PutDraft = read_json(req, max_json, false).await?;
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(blocking(move || m.put_draft(&a, &r, &c, body)).await?, rid)
        }
        (["repositories", _, "channels", _, "draft"], _) => Ok(method_not_allowed("GET, PUT", rid)),
        (["repositories", repo, "channels", ch, "promote"], &M::POST) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                snapshot: String,
                expected_revision: i64,
            }
            let b: B = read_json(req, max_json, false).await?;
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(
                blocking(move || m.promote(&a, &r, &c, &b.snapshot, b.expected_revision)).await?,
                rid,
            )
        }
        (
            [
                "repositories",
                repo,
                "channels",
                ch,
                op @ ("publish" | "rollback"),
            ],
            &M::POST,
        ) => {
            let body: PublishRequest = read_json(req, max_json, true).await?;
            let kind = match (*op, body.refresh) {
                ("rollback", false) => PublishKind::Rollback,
                ("rollback", true) => {
                    return Err(Error::invalid(
                        "invalid_request",
                        "rollback does not take refresh",
                    ));
                }
                (_, true) => PublishKind::Refresh,
                _ => PublishKind::Publish,
            };
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(
                blocking(move || m.publish(&a, &r, &c, kind, body)).await?,
                rid,
            )
        }
        (["repositories", repo, "channels", ch, "publications"], &M::GET) => {
            let (r, c) = (repo.to_string(), ch.to_string());
            ok(
                to_value(blocking(move || m.publications(&r, &c)).await?),
                rid,
            )
        }
        (["repositories", _, "channels", _, _], _) => Ok(method_not_allowed("POST", rid)),
        (["repositories", repo, "snapshots"], &M::GET) => {
            let r = repo.to_string();
            ok(
                to_value(blocking(move || m.list_snapshots(&r, limit, cursor.as_deref())).await?),
                rid,
            )
        }
        (["repositories", repo, "snapshots"], &M::POST) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                channel: String,
                #[serde(default)]
                expected_revision: Option<i64>,
                #[serde(default)]
                pinned: bool,
            }
            let b: B = read_json(req, max_json, false).await?;
            let r = repo.to_string();
            let v = blocking(move || {
                m.create_snapshot(&a, &r, &b.channel, b.expected_revision, b.pinned)
            })
            .await?;
            Ok(http::json(StatusCode::CREATED, &v, rid))
        }
        (["repositories", _, "snapshots"], _) => Ok(method_not_allowed("GET, POST", rid)),
        (["repositories", repo, "snapshots", id], &M::GET) => {
            let (r, i) = (repo.to_string(), id.to_string());
            ok(blocking(move || m.get_snapshot(&r, &i)).await?, rid)
        }
        (["repositories", repo, "snapshots", id], &M::DELETE) => {
            let (r, i) = (repo.to_string(), id.to_string());
            let confirm = query.get("confirm").map(|c| c == "true").unwrap_or(false);
            blocking(move || m.delete_snapshot(&a, &r, &i, confirm)).await?;
            ok(serde_json::json!({"deleted": id}), rid)
        }
        (["repositories", _, "snapshots", _], _) => Ok(method_not_allowed("GET, DELETE", rid)),
        (["repositories", repo, "snapshots", id, "pin"], &M::POST) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                pinned: bool,
            }
            let b: B = read_json(req, max_json, false).await?;
            let (r, i) = (repo.to_string(), id.to_string());
            ok(
                blocking(move || m.set_snapshot_pin(&a, &r, &i, b.pinned)).await?,
                rid,
            )
        }
        (["artifacts"], &M::GET) => {
            let fmt = query.get("format").cloned();
            ok(
                to_value(
                    blocking(move || m.list_artifacts(limit, cursor.as_deref(), fmt.as_deref()))
                        .await?,
                ),
                rid,
            )
        }
        (["artifacts"], &M::POST) => import(st, a, local, req, query, rid).await,
        (["artifacts"], _) => Ok(method_not_allowed("GET, POST", rid)),
        (["artifacts", d], &M::GET) => {
            let d = d.to_string();
            ok(blocking(move || m.artifact_with_trust(&d)).await?, rid)
        }
        (["operations", id], &M::GET) => {
            let i = id.to_string();
            ok(blocking(move || m.operation(&i)).await?, rid)
        }
        (["publications", id], &M::GET) => {
            let i = id.to_string();
            ok(blocking(move || m.publication(&i)).await?, rid)
        }
        (["publications", id, "export"], &M::POST) => {
            let _: serde_json::Value = read_json(req, max_json, true).await?;
            let i = id.to_string();
            let v = blocking(move || m.export_prepare(&a, &i)).await?;
            Ok(http::json(StatusCode::CREATED, &v, rid))
        }
        (["publications", id, "export"], &M::GET) => {
            a.require(Scope::Publisher)?;
            let i = id.to_string();
            let want_meta = query.get("metadata").map(|v| v == "true").unwrap_or(false);
            if want_meta {
                return ok(blocking(move || m.export_meta(&i)).await?, rid);
            }
            let (p, len) = blocking(move || m.export_file(&i)).await?;
            let f = tokio::fs::File::open(&p)
                .await
                .map_err(|e| Error::io("open export", e))?;
            Ok(Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/x-tar")
                .header("content-length", len)
                .header("x-request-id", rid)
                .body(BodyExt::boxed(http::FileBody::new(f, len)))
                .map_err(|_| Error::internal("response"))?)
        }
        (["publications", _, "export"], _) => Ok(method_not_allowed("GET, POST", rid)),
        (["gc", "plan"], &M::POST) => {
            let _: serde_json::Value = read_json(req, max_json, true).await?;
            ok(blocking(move || m.gc_plan(&a)).await?, rid)
        }
        (["gc", "apply"], &M::POST) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct B {
                plan: String,
                #[serde(default)]
                confirm: bool,
            }
            let b: B = read_json(req, max_json, false).await?;
            ok(
                blocking(move || m.gc_apply(&a, &b.plan, b.confirm)).await?,
                rid,
            )
        }
        (["gc", _], _) => Ok(method_not_allowed("POST", rid)),
        (["version" | "status" | "keys" | "audit"], _)
        | (["artifacts", _], _)
        | (["operations", _], _)
        | (["publications", _], _) => Ok(method_not_allowed("GET", rid)),
        (["repositories", _, "snapshots", _, "pin"], _) => Ok(method_not_allowed("POST", rid)),
        _ => Err(Error::not_found("not_found", "no such API resource")),
    }
}

async fn import(
    st: &Arc<ApiState>,
    actor: Actor,
    local: bool,
    req: Request<Incoming>,
    q: BTreeMap<String, String>,
    rid: &str,
) -> Result<Response<HttpBody>> {
    actor.require(Scope::Publisher)?;
    let ct = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct != "application/octet-stream" {
        return Err(Error::invalid(
            "unsupported_media_type",
            "artifact uploads must use application/octet-stream",
        ));
    }
    for k in q.keys() {
        if !matches!(
            k.as_str(),
            "format"
                | "display_name"
                | "name"
                | "version"
                | "variant"
                | "filename"
                | "expected_sha256"
        ) {
            return Err(Error::invalid(
                "invalid_request",
                format!("unknown import parameter {k}"),
            ));
        }
    }
    let format = q
        .get("format")
        .cloned()
        .ok_or_else(|| Error::invalid("missing_format", "format query parameter is required"))?;
    let generic = if format == "generic" {
        Some(crate::backend::generic::GenericInfo {
            name: q.get("name").cloned().unwrap_or_default(),
            version: q.get("version").cloned().unwrap_or_default(),
            variant: q.get("variant").cloned().unwrap_or_default(),
            filename: q.get("filename").cloned().unwrap_or_default(),
        })
    } else {
        None
    };
    let ireq = ImportRequest {
        format,
        display_name: q.get("display_name").cloned(),
        generic,
        expected_sha256: q.get("expected_sha256").cloned(),
    };
    let declared: Option<u64> = req
        .headers()
        .get("content-length")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| Error::invalid("malformed_request", "invalid Content-Length"))
        })
        .transpose()?;
    let pool = if local {
        &st.imports_local
    } else {
        &st.imports_remote
    };
    let permit = pool.clone().try_acquire_owned().map_err(|_| {
        Error::new(
            Kind::Busy,
            "too_many_imports",
            "concurrent import limit reached; retry later",
        )
    })?;
    let m = st.mgr.clone();
    let a2 = actor.clone();
    let mut body = req.into_body();
    let mut staging = match blocking(move || m.staging_begin(&a2, declared)).await {
        Ok(s) => s,
        Err(e) => {
            drain(&mut body, 8 * 1024 * 1024).await;
            return Err(e);
        }
    };
    let stall = Duration::from_secs(st.mgr.cfg.limits.idle_timeout_secs);
    loop {
        // No-progress deadline per frame: a stalled upload releases its
        // import slot and staging reservation (dropped with `staging`).
        let next = match tokio::time::timeout(stall, body.frame()).await {
            Ok(n) => n,
            Err(_) => {
                return Err(Error::invalid(
                    "malformed_request",
                    "upload made no progress within the idle deadline",
                ));
            }
        };
        let Some(frame) = next else { break };
        let frame = frame.map_err(|_| Error::invalid("malformed_request", "upload interrupted"))?;
        if let Ok(data) = frame.into_data()
            && let Err(e) = tokio::task::block_in_place(|| staging.write(&data))
        {
            drop(staging);
            drain(&mut body, 8 * 1024 * 1024).await;
            return Err(e);
        }
    }
    if let Some(n) = declared
        && n != staging.written()
    {
        return Err(Error::invalid(
            "malformed_request",
            "upload length does not match Content-Length",
        ));
    }
    let m = st.mgr.clone();
    let (view, created) = blocking(move || m.import_commit(&actor, staging, &ireq)).await?;
    drop(permit);
    let mut v = to_value(view);
    v["created"] = serde_json::json!(created);
    Ok(http::json(
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &v,
        rid,
    ))
}

/// Discards the rest of a rejected upload from an authenticated publisher so
/// the client receives the structured error instead of a broken pipe.
/// Bounded by bytes and time; nothing is stored.
async fn drain(body: &mut Incoming, max: u64) {
    let mut n: u64 = 0;
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(f)) = body.frame().await {
            if let Ok(d) = f.into_data() {
                n = n.saturating_add(d.len() as u64);
                if n > max {
                    break;
                }
            }
        }
    })
    .await;
}

fn http1(limits: &crate::limits::Limits) -> hyper::server::conn::http1::Builder {
    let mut b = hyper::server::conn::http1::Builder::new();
    b.timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(limits.header_timeout_secs))
        .max_buf_size(limits.max_header_bytes.max(8192))
        .keep_alive(true);
    b
}

/// Prepares the Unix socket: parent directory must not be writable by
/// others; a stale socket is replaced (the root lock guarantees exclusivity).
fn bind_socket(cfg: &ManageConfig) -> Result<UnixListener> {
    let p = &cfg.paths.socket;
    let parent = p
        .parent()
        .ok_or_else(|| Error::invalid("invalid_config", "socket path has no parent"))?;
    let pm = std::fs::metadata(parent).map_err(|e| Error::io("socket directory", e))?;
    if pm.permissions().mode() & 0o002 != 0 {
        return Err(Error::invalid(
            "invalid_layout",
            "socket directory must not be writable by others",
        ));
    }
    if let Ok(m) = std::fs::symlink_metadata(p) {
        if !m.file_type().is_socket() {
            return Err(Error::invalid(
                "invalid_layout",
                "socket path exists and is not a socket",
            ));
        }
        if m.uid() != rustix::process::geteuid().as_raw() {
            return Err(Error::invalid(
                "invalid_layout",
                "existing socket is owned by another user",
            ));
        }
        std::fs::remove_file(p).map_err(|e| Error::io("remove stale socket", e))?;
    }
    // Create with restrictive permissions from the start.
    let old = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o177));
    let l = UnixListener::bind(p);
    rustix::process::umask(old);
    let l = l.map_err(|e| Error::io("bind socket", e))?;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(cfg.socket_mode()))
        .map_err(|e| Error::io("chmod socket", e))?;
    Ok(l)
}

fn local_identity(cfg: &ManageConfig, uid: Option<u32>, gid: Option<u32>) -> Identity {
    let id = format!(
        "local:uid={}:gid={}",
        uid.map(|u| u.to_string()).unwrap_or("?".into()),
        gid.map(|u| u.to_string()).unwrap_or("?".into())
    );
    let s = &cfg.socket;
    let scope = if s.admin_uids.is_empty() || uid.is_some_and(|u| s.admin_uids.contains(&u)) {
        Some(s.local_scope)
    } else {
        s.other_scope
    };
    Identity {
        id,
        scope,
        local: true,
    }
}

/// Runs the management service until SIGTERM/SIGINT.
pub async fn run_manage(cfg: ManageConfig) -> Result<()> {
    let c2 = cfg.clone();
    let mgr = blocking(move || Manager::open(c2)).await?;
    BODY_TIMEOUT.store(
        cfg.limits.body_timeout_secs,
        std::sync::atomic::Ordering::Relaxed,
    );
    let st = ApiState::new(mgr.clone());
    let unix = bind_socket(&cfg)?;
    let limits = Arc::new(cfg.limits.clone());
    // Independent capacity: remote clients can never take the slots that
    // local administration needs (R-03).
    let mk = |per_ip: u32| {
        crate::conn::Registry::with_queue(
            limits.max_connections as usize,
            per_ip as usize,
            Duration::from_secs(limits.idle_timeout_secs),
            Duration::from_secs(limits.evict_idle_secs),
            limits.max_pending_connections as usize,
        )
    };
    let local_reg = mk(0);
    let remote_reg = mk(limits.max_connections_per_ip);
    crate::log::info(
        "manage",
        "listening",
        serde_json::json!({"socket": cfg.paths.socket.display().to_string(), "remote": cfg.remote.as_ref().map(|r| r.listen.clone())}),
    );
    let mut tasks = Vec::new();
    {
        let (st, limits, reg, cfg) = (st.clone(), limits.clone(), local_reg.clone(), cfg.clone());
        tasks.push(tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = unix.accept().await else {
                    crate::serve::accept_backoff().await;
                    continue;
                };
                // Never wait in the accept loop (review N-02).
                let pending = match reg.try_admit(None) {
                    crate::conn::TryAdmit::Ready(t) => Ok(t),
                    crate::conn::TryAdmit::Wait(w) => Err(w),
                    crate::conn::TryAdmit::Refused => continue,
                };
                let cred = stream.peer_cred().ok();
                let ident = local_identity(
                    &cfg,
                    cred.as_ref().map(|c| c.uid()),
                    cred.as_ref().map(|c| c.gid()),
                );
                let (st, limits, reg) = (st.clone(), limits.clone(), reg.clone());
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
                    let io = reg.guard(stream, &ticket);
                    let svc = hyper::service::service_fn(move |req| {
                        let st = st.clone();
                        let id = ident.clone();
                        async move { Ok::<_, std::convert::Infallible>(handle(st, id, req).await) }
                    });
                    let _ = tokio::time::timeout(
                        Duration::from_secs(limits.request_timeout_secs),
                        http1(&limits).serve_connection(TokioIo::new(io), svc),
                    )
                    .await;
                    drop(ticket);
                });
            }
        }));
    }
    if let Some(r) = &cfg.remote {
        let sc = crate::tls::mtls_server_config(&r.cert, &r.key, &r.client_ca)?;
        let addr: SocketAddr = r
            .listen
            .parse()
            .map_err(|_| Error::invalid("invalid_config", "remote.listen"))?;
        let l = TcpListener::bind(addr)
            .await
            .map_err(|e| Error::io("bind remote listener", e))?;
        let map: Arc<BTreeMap<String, (String, Scope)>> = Arc::new(
            r.clients
                .iter()
                .map(|c| {
                    (
                        c.fingerprint.to_ascii_lowercase(),
                        (c.name.clone(), c.scope),
                    )
                })
                .collect(),
        );
        let acc = tokio_rustls::TlsAcceptor::from(sc);
        let (st, limits, reg) = (st.clone(), limits.clone(), remote_reg.clone());
        tasks.push(tokio::spawn(async move {
            loop {
                let Ok((stream, peer)) = l.accept().await else {
                    crate::serve::accept_backoff().await;
                    continue;
                };
                let pending = match reg.try_admit(Some(peer.ip())) {
                    crate::conn::TryAdmit::Ready(t) => Ok(t),
                    crate::conn::TryAdmit::Wait(w) => Err(w),
                    crate::conn::TryAdmit::Refused => {
                        drop(stream);
                        continue;
                    }
                };
                let (acc, map, st, limits, reg) = (
                    acc.clone(),
                    map.clone(),
                    st.clone(),
                    limits.clone(),
                    reg.clone(),
                );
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
                    let io = reg.guard(stream, &ticket);
                    let Ok(Ok(tls)) = tokio::time::timeout(
                        Duration::from_secs(limits.header_timeout_secs),
                        acc.accept(io),
                    )
                    .await
                    else {
                        crate::log::warn(
                            "manage",
                            "tls handshake failed",
                            serde_json::json!({"peer": peer.ip().to_string()}),
                        );
                        return;
                    };
                    let fp = tls
                        .get_ref()
                        .1
                        .peer_certificates()
                        .and_then(|c| c.first())
                        .map(|c| crate::tls::cert_fingerprint(c.as_ref()));
                    let ident = match fp.as_ref().and_then(|f| map.get(f)) {
                        Some((name, scope)) => Identity {
                            id: format!("mtls:{name}"),
                            scope: Some(*scope),
                            local: false,
                        },
                        None => Identity {
                            id: format!("mtls-unmapped:{}", fp.unwrap_or_default()),
                            scope: None,
                            local: false,
                        },
                    };
                    let svc = hyper::service::service_fn(move |req| {
                        let st = st.clone();
                        let id = ident.clone();
                        async move { Ok::<_, std::convert::Infallible>(handle(st, id, req).await) }
                    });
                    let _ = tokio::time::timeout(
                        Duration::from_secs(limits.request_timeout_secs),
                        http1(&limits).serve_connection(TokioIo::new(tls), svc),
                    )
                    .await;
                    drop(ticket);
                });
            }
        }));
    }
    shutdown_signal().await;
    crate::log::info("manage", "shutting down", serde_json::json!({}));
    for t in &tasks {
        t.abort();
    }
    let _ = std::fs::remove_file(&cfg.paths.socket);
    // Wait briefly for in-flight requests (bounded).
    let t0 = std::time::Instant::now();
    while (local_reg.live() > 0 || remote_reg.live() > 0) && t0.elapsed() < Duration::from_secs(30)
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

pub async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = match signal(SignalKind::terminate()) {
        Ok(s) => s,
        Err(_) => return std::future::pending().await,
    };
    tokio::select! {
        _ = term.recv() => {},
        _ = tokio::signal::ctrl_c() => {},
    }
}
