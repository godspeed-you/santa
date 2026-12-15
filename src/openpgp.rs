//! OpenPGP signing and verification boundary.
//!
//! All cryptography is delegated to the `pgp` (rPGP) crate. This module adds
//! Santa's trust policy on top: explicit trusted certificates, issuer
//! matching, signing-capability checks, revocation and expiry evaluation
//! (rPGP does not evaluate these semantically) and a minimum hash strength.
//!
//! Supported signing profile for repository metadata (proven against the
//! client matrix, see docs/ACCEPTANCE.md): OpenPGP v4 key, EdDSA over
//! Ed25519 (legacy encoding, algorithm 22), SHA-512 signature digests.

use std::io::Cursor;

use pgp::composed::{
    ArmorOptions, CleartextSignedMessage, Deserializable, DetachedSignature, KeyType,
    SecretKeyParamsBuilder, SignedPublicKey, SignedSecretKey,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::packet::{Signature, SignatureType};
use pgp::ser::Serialize;
use pgp::types::{KeyDetails, Password};

use crate::error::{Error, Result};
use crate::util::hex;

/// Upper-case hex fingerprint as displayed to operators.
pub fn fpr_string(f: &pgp::types::Fingerprint) -> String {
    hex(f.as_bytes()).to_ascii_uppercase()
}

fn sign_err(e: impl std::fmt::Display) -> Error {
    Error::new(
        crate::error::Kind::Internal,
        "signing_failed",
        format!("signing failed: {e}"),
    )
}

/// Key algorithm profiles Santa can generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProfile {
    /// v4 EdDSA/Ed25519 (legacy encoding). Default.
    Ed25519,
    /// v4 RSA 4096. Offered for environments that require RSA.
    Rsa4096,
}

impl std::str::FromStr for KeyProfile {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "ed25519" => Ok(KeyProfile::Ed25519),
            "rsa4096" => Ok(KeyProfile::Rsa4096),
            _ => Err(Error::invalid(
                "invalid_key_profile",
                "key profile must be ed25519 or rsa4096",
            )),
        }
    }
}

/// A repository signing key held by the management process.
pub struct SigningKey {
    secret: SignedSecretKey,
    public: SignedPublicKey,
    fingerprint: String,
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SigningKey({})", self.fingerprint)
    }
}

impl SigningKey {
    /// Generates a new signing key using OS entropy.
    pub fn generate(user_id: &str, profile: KeyProfile) -> Result<Self> {
        let key_type = match profile {
            KeyProfile::Ed25519 => KeyType::Ed25519Legacy,
            KeyProfile::Rsa4096 => KeyType::Rsa(4096),
        };
        let mut p = SecretKeyParamsBuilder::default();
        p.key_type(key_type)
            .can_certify(true)
            .can_sign(true)
            .primary_user_id(user_id.to_string())
            .preferred_hash_algorithms(smallvec_hashes());
        let params = p.build().map_err(sign_err)?;
        let rng = rand::rngs::OsRng;
        let secret = params.generate(rng).map_err(sign_err)?;
        Self::from_secret(secret)
    }

    fn from_secret(secret: SignedSecretKey) -> Result<Self> {
        let public = SignedPublicKey::from(secret.clone());
        public.verify_bindings().map_err(|_| {
            Error::invalid("invalid_key", "signing key self-signatures do not verify")
        })?;
        let fingerprint = fpr_string(&secret.fingerprint());
        Ok(SigningKey {
            secret,
            public,
            fingerprint,
        })
    }

    /// Loads an armored, unprotected secret key.
    pub fn from_armored(text: &str) -> Result<Self> {
        let (secret, _) = SignedSecretKey::from_string(text)
            .map_err(|_| Error::invalid("invalid_key", "cannot parse OpenPGP secret key"))?;
        if !secret.secret_subkeys.is_empty() {
            return Err(Error::invalid(
                "invalid_key",
                "signing keys must be single primary keys without subkeys",
            ));
        }
        Self::from_secret(secret)
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn public(&self) -> &SignedPublicKey {
        &self.public
    }

    pub fn secret_armored(&self) -> Result<String> {
        self.secret
            .to_armored_string(ArmorOptions::default())
            .map_err(sign_err)
    }

    pub fn public_armored(&self) -> Result<String> {
        self.public
            .to_armored_string(ArmorOptions::default())
            .map_err(sign_err)
    }

    /// Cleartext-signed message (used for APT `InRelease`).
    pub fn sign_cleartext(&self, text: &str) -> Result<String> {
        let rng = rand::rngs::OsRng;
        let msg =
            CleartextSignedMessage::sign(rng, text, &self.secret.primary_key, &Password::empty())
                .map_err(sign_err)?;
        msg.to_armored_string(ArmorOptions::default())
            .map_err(sign_err)
    }

    /// Armored detached binary-mode signature over exact bytes.
    pub fn sign_detached(&self, data: &[u8]) -> Result<String> {
        let rng = rand::rngs::OsRng;
        let sig = DetachedSignature::sign_binary_data(
            rng,
            &self.secret.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha512,
            data,
        )
        .map_err(sign_err)?;
        sig.to_armored_string(ArmorOptions::default())
            .map_err(sign_err)
    }
}

fn smallvec_hashes() -> smallvec::SmallVec<[HashAlgorithm; 8]> {
    let mut v = smallvec::SmallVec::new();
    v.push(HashAlgorithm::Sha512);
    v.push(HashAlgorithm::Sha256);
    v
}

/// One explicitly trusted certificate.
#[derive(Debug, Clone)]
pub struct TrustedCert {
    pub cert: SignedPublicKey,
    pub fingerprint: String,
}

/// An explicit set of trusted certificates for one purpose.
#[derive(Debug, Clone, Default)]
pub struct TrustSet {
    certs: Vec<TrustedCert>,
}

fn acceptable_hash(h: Option<HashAlgorithm>) -> bool {
    matches!(
        h,
        Some(
            HashAlgorithm::Sha256
                | HashAlgorithm::Sha384
                | HashAlgorithm::Sha512
                | HashAlgorithm::Sha3_256
                | HashAlgorithm::Sha3_512
        )
    )
}

impl TrustSet {
    pub fn new() -> Self {
        TrustSet::default()
    }

    /// Adds certificates from armored or binary OpenPGP data.
    pub fn add_certs(&mut self, data: &[u8]) -> Result<Vec<String>> {
        let bad = || Error::invalid("invalid_key", "cannot parse OpenPGP certificate");
        let certs: Vec<SignedPublicKey> = if data.starts_with(b"-----BEGIN") {
            let text = std::str::from_utf8(data).map_err(|_| bad())?;
            let (it, _) = SignedPublicKey::from_string_many(text).map_err(|_| bad())?;
            it.collect::<std::result::Result<_, _>>()
                .map_err(|_| bad())?
        } else {
            SignedPublicKey::from_bytes_many(Cursor::new(data))
                .map_err(|_| bad())?
                .collect::<std::result::Result<_, _>>()
                .map_err(|_| bad())?
        };
        if certs.is_empty() {
            return Err(bad());
        }
        let mut out = Vec::new();
        for cert in certs {
            cert.verify_bindings().map_err(|_| {
                Error::invalid("invalid_key", "certificate self-signatures do not verify")
            })?;
            let fingerprint = fpr_string(&cert.fingerprint());
            if !self.certs.iter().any(|c| c.fingerprint == fingerprint) {
                out.push(fingerprint.clone());
                self.certs.push(TrustedCert { cert, fingerprint });
            }
        }
        Ok(out)
    }

    pub fn fingerprints(&self) -> Vec<String> {
        self.certs.iter().map(|c| c.fingerprint.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.certs.is_empty()
    }

    /// Restricts to the given fingerprints (explicit per-repository trust).
    /// Whether `fpr` is a certificate in this set that is currently usable
    /// (present, not revoked, not expired). Used to re-evaluate the trust of
    /// artifacts verified earlier against the *current* policy.
    pub fn check_current(&self, fpr: &str, now: i64) -> Result<()> {
        let c = self
            .certs
            .iter()
            .find(|c| c.fingerprint.eq_ignore_ascii_case(fpr))
            .ok_or_else(|| {
                Error::verification(
                    "untrusted_signer",
                    "signing key is no longer a trusted certificate",
                )
            })?;
        check_primary_usable(&c.cert, now)
    }

    pub fn subset(&self, fprs: &[String]) -> TrustSet {
        TrustSet {
            certs: self
                .certs
                .iter()
                .filter(|c| fprs.iter().any(|f| f.eq_ignore_ascii_case(&c.fingerprint)))
                .cloned()
                .collect(),
        }
    }

    /// Verifies a parsed signature over `data` against the trust set.
    /// Returns the primary fingerprint of the trusted signer.
    pub fn verify_signature(&self, sig: &Signature, data: &[u8], now: i64) -> Result<String> {
        if !matches!(sig.typ(), Some(SignatureType::Binary | SignatureType::Text)) {
            return Err(Error::verification(
                "bad_signature",
                "unexpected OpenPGP signature type",
            ));
        }
        if !acceptable_hash(sig.hash_alg()) {
            return Err(Error::verification(
                "weak_signature",
                "signature digest algorithm is not SHA-256 or stronger",
            ));
        }
        let fprs = sig.issuer_fingerprint();
        let kids = sig.issuer_key_id();
        let mut matched_any = false;
        for c in &self.certs {
            // Primary key.
            let pk = &c.cert.primary_key;
            let pk_match = fprs.iter().any(|f| **f == pk.fingerprint())
                || kids.iter().any(|k| **k == pk.legacy_key_id());
            if pk_match {
                matched_any = true;
                check_primary_usable(&c.cert, now)?;
                if sig.verify(pk, Cursor::new(data)).is_ok() {
                    check_sig_time(sig, now)?;
                    return Ok(c.fingerprint.clone());
                }
            }
            for sk in &c.cert.public_subkeys {
                let m = fprs.iter().any(|f| **f == sk.key.fingerprint())
                    || kids.iter().any(|k| **k == sk.key.legacy_key_id());
                if !m {
                    continue;
                }
                matched_any = true;
                check_primary_usable(&c.cert, now)?;
                check_subkey_usable(&c.cert, sk, now)?;
                if sig.verify(&sk.key, Cursor::new(data)).is_ok() {
                    check_sig_time(sig, now)?;
                    return Ok(c.fingerprint.clone());
                }
            }
        }
        if matched_any {
            Err(Error::verification(
                "bad_signature",
                "signature does not verify",
            ))
        } else {
            Err(Error::verification(
                "untrusted_signer",
                "signature is not from a trusted key",
            ))
        }
    }

    /// Verifies an armored or binary detached signature over exact bytes.
    pub fn verify_detached(&self, data: &[u8], sig: &[u8], now: i64) -> Result<String> {
        let sigs = parse_signatures(sig)?;
        let mut last = Error::verification("bad_signature", "no signature");
        for s in &sigs {
            match self.verify_signature(s, data, now) {
                Ok(f) => return Ok(f),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Verifies a cleartext-signed message and returns the signed text.
    pub fn verify_cleartext(&self, armored: &str, now: i64) -> Result<(String, String)> {
        let (msg, _) = CleartextSignedMessage::from_string(armored)
            .map_err(|_| Error::verification("bad_signature", "malformed cleartext signature"))?;
        let text = msg.signed_text();
        let mut last = Error::verification("bad_signature", "no signature");
        for s in msg.signatures() {
            match self.verify_signature(s, text.as_bytes(), now) {
                Ok(f) => return Ok((msg.text().to_string(), f)),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

/// Parses one or more signature packets (armored or binary).
pub fn parse_signatures(data: &[u8]) -> Result<Vec<Signature>> {
    let bad = || Error::verification("bad_signature", "malformed OpenPGP signature");
    let sigs: Vec<DetachedSignature> = if data.starts_with(b"-----BEGIN") {
        let text = std::str::from_utf8(data).map_err(|_| bad())?;
        let (it, _) = DetachedSignature::from_string_many(text).map_err(|_| bad())?;
        it.collect::<std::result::Result<_, _>>()
            .map_err(|_| bad())?
    } else {
        DetachedSignature::from_bytes_many(Cursor::new(data))
            .map_err(|_| bad())?
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| bad())?
    };
    if sigs.is_empty() || sigs.len() > 8 {
        return Err(bad());
    }
    Ok(sigs.into_iter().map(|d| d.signature).collect())
}

fn check_sig_time(sig: &Signature, now: i64) -> Result<()> {
    // Reject signatures created implausibly far in the future (clock skew of
    // up to one day is tolerated).
    if let Some(c) = sig.created()
        && i64::from(c.as_secs()) > now + 86_400
    {
        return Err(Error::verification(
            "bad_signature",
            "signature creation time is in the future",
        ));
    }
    Ok(())
}

fn expired(created: u32, exp: Option<pgp::types::ExpirationDuration>, now: i64) -> bool {
    match exp {
        Some(pgp::types::ExpirationDuration::Expiring { duration }) => {
            i64::from(created) + i64::from(duration.get()) < now
        }
        _ => false,
    }
}

/// Self-signatures of the primary key that verify.
fn primary_self_sigs(cert: &SignedPublicKey) -> Vec<&Signature> {
    let mut v: Vec<&Signature> = Vec::new();
    for s in &cert.details.direct_signatures {
        if s.verify_key(&cert.primary_key).is_ok() {
            v.push(s);
        }
    }
    for u in &cert.details.users {
        for s in &u.signatures {
            if s.verify_certification(&cert.primary_key, pgp::types::Tag::UserId, &u.id)
                .is_ok()
            {
                v.push(s);
            }
        }
    }
    v
}

fn check_primary_usable(cert: &SignedPublicKey, now: i64) -> Result<()> {
    for r in &cert.details.revocation_signatures {
        if r.verify_key(&cert.primary_key).is_ok() {
            return Err(Error::verification("revoked_key", "signing key is revoked"));
        }
    }
    let sigs = primary_self_sigs(cert);
    let latest = sigs
        .iter()
        .max_by_key(|s| s.created().map(|t| t.as_secs()).unwrap_or(0));
    if let Some(s) = latest
        && expired(
            cert.primary_key.created_at().as_secs(),
            s.key_expiration_time(),
            now,
        )
    {
        return Err(Error::verification("expired_key", "signing key is expired"));
    }
    Ok(())
}

fn check_subkey_usable(
    cert: &SignedPublicKey,
    sk: &pgp::composed::SignedPublicSubKey,
    now: i64,
) -> Result<()> {
    let mut binding: Option<&Signature> = None;
    for s in &sk.signatures {
        match s.typ() {
            Some(SignatureType::SubkeyRevocation) => {
                if s.verify_subkey_binding(&cert.primary_key, &sk.key).is_ok() {
                    return Err(Error::verification(
                        "revoked_key",
                        "signing subkey is revoked",
                    ));
                }
            }
            Some(SignatureType::SubkeyBinding) => {
                if s.verify_subkey_binding(&cert.primary_key, &sk.key).is_ok()
                    && binding.is_none_or(|b| {
                        s.created().map(|t| t.as_secs()) > b.created().map(|t| t.as_secs())
                    })
                {
                    binding = Some(s);
                }
            }
            _ => {}
        }
    }
    let b = binding.ok_or_else(|| Error::verification("bad_key", "subkey has no valid binding"))?;
    if !b.key_flags().sign() {
        return Err(Error::verification(
            "bad_key",
            "subkey is not signing-capable",
        ));
    }
    if expired(sk.key.created_at().as_secs(), b.key_expiration_time(), now) {
        return Err(Error::verification(
            "expired_key",
            "signing subkey is expired",
        ));
    }
    Ok(())
}

/// Public certificate (armored) for an arbitrary trusted cert.
pub fn cert_armored(cert: &SignedPublicKey) -> Result<String> {
    cert.to_armored_string(ArmorOptions::default())
        .map_err(sign_err)
}

/// Binary transferable public key.
pub fn cert_binary(cert: &SignedPublicKey) -> Result<Vec<u8>> {
    cert.to_bytes().map_err(sign_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify_roundtrip() {
        let k = SigningKey::generate("Santa test key", KeyProfile::Ed25519).unwrap();
        let mut ts = TrustSet::new();
        ts.add_certs(k.public_armored().unwrap().as_bytes())
            .unwrap();
        let now = crate::util::now_unix();

        let data = b"Origin: x\nSuite: s\n";
        let sig = k.sign_detached(data).unwrap();
        assert_eq!(
            ts.verify_detached(data, sig.as_bytes(), now).unwrap(),
            k.fingerprint()
        );
        assert!(
            ts.verify_detached(b"Origin: y\nSuite: s\n", sig.as_bytes(), now)
                .is_err()
        );

        let clear = k.sign_cleartext("Origin: x\n-dash line\n").unwrap();
        let (text, f) = ts.verify_cleartext(&clear, now).unwrap();
        assert_eq!(f, k.fingerprint());
        assert!(text.contains("-dash line"));
        let tampered = clear.replace("Origin: x", "Origin: z");
        assert!(ts.verify_cleartext(&tampered, now).is_err());

        // Untrusted signer.
        let other = SigningKey::generate("other", KeyProfile::Ed25519).unwrap();
        let sig2 = other.sign_detached(data).unwrap();
        let e = ts.verify_detached(data, sig2.as_bytes(), now).unwrap_err();
        assert_eq!(e.code, "untrusted_signer");

        // Secret round trip.
        let k2 = SigningKey::from_armored(&k.secret_armored().unwrap()).unwrap();
        assert_eq!(k2.fingerprint(), k.fingerprint());
    }
}
