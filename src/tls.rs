//! TLS configuration (rustls + ring). Certificates and keys are operator
//! provisioned PEM files; private key files must not be group/other readable.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::error::{Error, Result};

fn bad(m: impl Into<String>) -> Error {
    Error::invalid("invalid_tls", m)
}

pub fn load_certs(p: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let certs: Vec<_> = CertificateDer::pem_file_iter(p)
        .map_err(|_| bad("cannot read certificate file"))?
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| bad("invalid certificate PEM"))?;
    if certs.is_empty() {
        return Err(bad("certificate file contains no certificates"));
    }
    Ok(certs)
}

pub fn load_key(p: &Path) -> Result<PrivateKeyDer<'static>> {
    let m = std::fs::metadata(p).map_err(|_| bad("cannot read private key file"))?;
    if m.permissions().mode() & 0o077 != 0 {
        return Err(bad(
            "TLS private key file must not be accessible by group or others",
        ));
    }
    PrivateKeyDer::from_pem_file(p).map_err(|_| bad("invalid private key PEM"))
}

// ring is used (instead of aws-lc-rs) to keep the static musl build free of
// cmake/NASM-built C; its provider is marked deprecated only because it lacks
// post-quantum key exchange.
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Server config without client authentication (public serving).
pub fn server_config(cert: &Path, key: &Path) -> Result<Arc<rustls::ServerConfig>> {
    let c = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| bad("TLS protocol configuration"))?
        .with_no_client_auth()
        .with_single_cert(load_certs(cert)?, load_key(key)?)
        .map_err(|_| bad("certificate and key do not match"))?;
    let mut c = c;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

/// Server config requiring client certificates chaining to `client_ca`.
pub fn mtls_server_config(
    cert: &Path,
    key: &Path,
    client_ca: &Path,
) -> Result<Arc<rustls::ServerConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    for c in load_certs(client_ca)? {
        roots
            .add(c)
            .map_err(|_| bad("invalid client CA certificate"))?;
    }
    let verifier =
        rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider())
            .build()
            .map_err(|_| bad("client verifier configuration"))?;
    let mut c = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| bad("TLS protocol configuration"))?
        .with_client_cert_verifier(verifier)
        .with_single_cert(load_certs(cert)?, load_key(key)?)
        .map_err(|_| bad("certificate and key do not match"))?;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

/// Client config verifying the server against `ca` and presenting a client certificate.
pub fn client_config(
    ca: &Path,
    cert: Option<&Path>,
    key: Option<&Path>,
) -> Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    for c in load_certs(ca)? {
        roots.add(c).map_err(|_| bad("invalid CA certificate"))?;
    }
    let b = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| bad("TLS protocol configuration"))?
        .with_root_certificates(roots);
    let c = match (cert, key) {
        (Some(c), Some(k)) => b
            .with_client_auth_cert(load_certs(c)?, load_key(k)?)
            .map_err(|_| bad("client certificate and key do not match"))?,
        (None, None) => b.with_no_client_auth(),
        _ => return Err(bad("--client-cert and --client-key must be given together")),
    };
    Ok(Arc::new(c))
}

/// `sha256:<hex>` of a DER certificate (identity mapping key).
pub fn cert_fingerprint(der: &[u8]) -> String {
    crate::util::Sha256Digest::of(der).prefixed()
}
