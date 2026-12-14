//! Error type with stable machine-readable codes.
//!
//! Messages are written for operators and API callers; they never contain
//! secrets, raw package bytes or private filesystem paths. Internal causes are
//! logged by the caller where appropriate, not returned to clients.

use std::fmt;

/// Coarse classification that determines HTTP status and CLI exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Malformed request or invalid input (400/422).
    Invalid,
    /// Resource does not exist (404).
    NotFound,
    /// Revision mismatch, coordinate collision or state conflict (409).
    Conflict,
    /// Missing or unacceptable client identity (401).
    Unauthenticated,
    /// Authenticated but insufficient scope (403).
    Forbidden,
    /// Body or resource exceeds a configured limit (413).
    TooLarge,
    /// Concurrency limit reached; retry later (429).
    Busy,
    /// Service or dependency unavailable (503).
    Unavailable,
    /// Integrity, signature or trust verification failure (422).
    Verification,
    /// Storage exhausted or I/O failure (507/500).
    Storage,
    /// Unexpected internal failure (500).
    Internal,
}

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: Kind,
    pub code: &'static str,
    pub message: String,
    /// Optional safe structured details (e.g. an operation ID).
    pub details: Option<serde_json::Value>,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn new(kind: Kind, code: &'static str, message: impl Into<String>) -> Self {
        Error {
            kind,
            code,
            message: message.into(),
            details: None,
        }
    }
    pub fn with_details(mut self, d: serde_json::Value) -> Self {
        self.details = Some(d);
        self
    }
    pub fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::Invalid, code, message)
    }
    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::NotFound, code, message)
    }
    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::Conflict, code, message)
    }
    pub fn verification(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::Verification, code, message)
    }
    pub fn too_large(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::TooLarge, code, message)
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(Kind::Forbidden, "forbidden", message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Kind::Internal, "internal", message)
    }
    pub fn unavailable(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Kind::Unavailable, code, message)
    }
    pub fn storage(message: impl Into<String>) -> Self {
        Self::new(Kind::Storage, "storage_error", message)
    }

    /// Wraps an I/O error from a context that is safe to describe.
    pub fn io(context: &str, e: std::io::Error) -> Self {
        if e.raw_os_error() == Some(28) || e.kind() == std::io::ErrorKind::StorageFull {
            return Self::new(
                Kind::Storage,
                "insufficient_storage",
                format!("{context}: no space left on device"),
            );
        }
        if e.kind() == std::io::ErrorKind::InvalidData {
            // Limit and format errors surface as InvalidData from adapters.
            return Self::invalid("invalid_data", format!("{context}: {e}"));
        }
        Self::new(
            Kind::Storage,
            "io_error",
            format!("{context}: {}", e.kind()),
        )
    }

    pub fn http_status(&self) -> u16 {
        match self.kind {
            Kind::Invalid => match self.code {
                "malformed_request" => 400,
                "unsupported_media_type" => 415,
                "method_not_allowed" => 405,
                _ => 422,
            },
            Kind::NotFound => 404,
            Kind::Conflict => 409,
            Kind::Unauthenticated => 401,
            Kind::Forbidden => 403,
            Kind::TooLarge => 413,
            Kind::Busy => 429,
            Kind::Unavailable => 503,
            Kind::Verification => 422,
            Kind::Storage => {
                if self.code == "insufficient_storage" {
                    507
                } else {
                    500
                }
            }
            Kind::Internal => 500,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(f, _) = &e {
            if f.code == rusqlite::ErrorCode::DiskFull {
                return Error::new(Kind::Storage, "insufficient_storage", "catalog: disk full");
            }
            if f.code == rusqlite::ErrorCode::DatabaseBusy
                || f.code == rusqlite::ErrorCode::DatabaseLocked
            {
                return Error::new(Kind::Busy, "catalog_busy", "catalog is busy");
            }
        }
        Error::internal(format!("catalog error: {e}"))
    }
}
