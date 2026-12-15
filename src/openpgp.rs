//! OpenPGP signing and verification boundary.
//!
//! All cryptography is delegated to the `pgp` (rPGP) crate. This module adds
//! Santa's trust policy on top: explicit trusted certificates, issuer
//! matching, signing-capability checks, revocation and expiry evaluation
//! (rPGP does not evaluate these semantically) and a minimum hash strength.
//!
//! Santa's own signing (repository metadata, manifests, export inventories)
//! is restricted to the proven profile: OpenPGP v4, EdDSA over Ed25519
//! (legacy encoding, algorithm 22), SHA-512 digests. Keys of any other type
//! are refused at generation and load, so no RSA (or NIST/448-curve)
//! private-key operation is reachable (review R-11).
//!
//! Verification policy for externally signed data: binary signatures for
//! detached data and text signatures for cleartext only; SHA-256 or
//! stronger; the signing component must be EdDSA/Ed25519 or RSA with at
//! least 2048 bits; a primary key must carry the signing flag; signature
//! and key expiry and revocation are evaluated.
//!
//! Signer identity and current authorization (review N-01): a successful
//! verification yields a [`SignerIdentity`] — the primary certificate
//! fingerprint *and* the fingerprint of the key (primary or subkey) whose
//! signature verified. That historical result is recorded; whether the same
//! signature may be used *now* is decided separately by
//! [`TrustSet::check_current_key`], which re-evaluates exactly that key
//! (binding, signing capability, algorithm policy, revocation, expiry) and
//! the primary key against the currently loaded certificates. Any verified
//! revocation of the primary or of the signing key withdraws authorization
//! for every signature by that key, regardless of the signature's creation
//! time or the revocation reason. Several copies of one certificate are
//! merged (signatures are only ever added), so loading an older copy next
//! to a newer one cannot drop revocations.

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

/// Identity of a signer established by a *successful* verification.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SignerIdentity {
    /// Primary key fingerprint of the trusted certificate.
    pub primary: String,
    /// Fingerprint of the key whose signature verified (the primary key or
    /// one of its subkeys).
    pub key: String,
    /// Signature creation time (Unix seconds), when present.
    #[serde(default)]
    pub signature_created: Option<i64>,
}

/// A verified revocation signature of a trusted certificate, kept by the
/// management catalog so that later loading an older copy of the
/// certificate cannot resurrect the revoked key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevocationRecord {
    pub primary: String,
    /// Revoked key: the primary fingerprint or a subkey fingerprint.
    pub key: String,
    /// The revocation signature packet (binary, with packet header).
    pub packet: Vec<u8>,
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
    /// v4 EdDSA/Ed25519 (legacy encoding): the only supported signing profile.
    Ed25519,
}

impl std::str::FromStr for KeyProfile {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "ed25519" => Ok(KeyProfile::Ed25519),
            _ => Err(Error::invalid(
                "invalid_key_profile",
                "Santa signing keys are Ed25519 only",
            )),
        }
    }
}

/// True for the single supported signing-key profile (v4 EdDSA Ed25519).
fn is_supported_signing_key(k: &impl KeyDetails) -> bool {
    use pgp::types::{EddsaLegacyPublicParams, KeyVersion, PublicParams};
    k.version() == KeyVersion::V4
        && matches!(
            k.public_params(),
            PublicParams::EdDSALegacy(EddsaLegacyPublicParams::Ed25519 { .. })
        )
}

/// Verification key policy (R-07): EdDSA/Ed25519, or RSA >= 2048 bits.
fn check_verifying_key(k: &impl KeyDetails) -> Result<()> {
    use pgp::types::{EddsaLegacyPublicParams, PublicParams};
    use rsa::traits::PublicKeyParts;
    match k.public_params() {
        PublicParams::EdDSALegacy(EddsaLegacyPublicParams::Ed25519 { .. })
        | PublicParams::Ed25519(_) => Ok(()),
        PublicParams::RSA(p) if p.key.size() * 8 >= 2048 => Ok(()),
        PublicParams::RSA(_) => Err(Error::verification(
            "weak_key",
            "RSA signing keys shorter than 2048 bits are not accepted",
        )),
        _ => Err(Error::verification(
            "unsupported_key_algorithm",
            "only Ed25519 and RSA (>= 2048 bits) signing keys are accepted",
        )),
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
        if !is_supported_signing_key(&secret.primary_key) {
            return Err(Error::invalid(
                "unsupported_signing_key",
                "Santa signing keys must be OpenPGP v4 Ed25519 (EdDSA) keys",
            ));
        }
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
            match self.certs.iter_mut().find(|c| c.fingerprint == fingerprint) {
                // Another copy of a known certificate (e.g. an update that
                // carries a revocation, or an older copy): merge. Signatures
                // are only added, never dropped, so revocations survive.
                Some(existing) => {
                    let mut merged = existing.cert.clone();
                    merge_cert(&mut merged, cert);
                    merged.verify_bindings().map_err(|_| {
                        Error::invalid("invalid_key", "certificate self-signatures do not verify")
                    })?;
                    existing.cert = merged;
                }
                None => {
                    out.push(fingerprint.clone());
                    self.certs.push(TrustedCert { cert, fingerprint });
                }
            }
        }
        Ok(out)
    }

    /// Every verified revocation signature (primary-key and subkey
    /// revocations) of the loaded certificates.
    pub fn revocations(&self) -> Vec<RevocationRecord> {
        use pgp::packet::PacketTrait;
        let ser = |s: &Signature| {
            let mut v = Vec::new();
            s.to_writer_with_header(&mut v).ok().map(|()| v)
        };
        let mut out = Vec::new();
        for c in &self.certs {
            let pk = &c.cert.primary_key;
            for r in &c.cert.details.revocation_signatures {
                if r.verify_key(pk).is_ok()
                    && let Some(packet) = ser(r)
                {
                    out.push(RevocationRecord {
                        primary: c.fingerprint.clone(),
                        key: c.fingerprint.clone(),
                        packet,
                    });
                }
            }
            for sk in &c.cert.public_subkeys {
                for r in &sk.signatures {
                    if r.typ() == Some(SignatureType::SubkeyRevocation)
                        && r.verify_subkey_binding(pk, &sk.key).is_ok()
                        && let Some(packet) = ser(r)
                    {
                        out.push(RevocationRecord {
                            primary: c.fingerprint.clone(),
                            key: fpr_string(&sk.key.fingerprint()),
                            packet,
                        });
                    }
                }
            }
        }
        out
    }

    /// Re-attaches a previously recorded revocation to the loaded
    /// certificate it belongs to. The signature is verified again; records
    /// that do not verify, or whose certificate is not loaded, are ignored.
    /// Returns whether the certificate changed (i.e. the loaded copy lacked
    /// the revocation).
    pub fn apply_revocation(&mut self, r: &RevocationRecord) -> bool {
        use pgp::packet::{Packet, PacketParser};
        let Some(c) = self
            .certs
            .iter_mut()
            .find(|c| c.fingerprint.eq_ignore_ascii_case(&r.primary))
        else {
            return false;
        };
        let sig = match PacketParser::new(std::io::BufReader::new(Cursor::new(&r.packet))).next() {
            Some(Ok(Packet::Signature(s))) => s,
            _ => return false,
        };
        let pk = c.cert.primary_key.clone();
        if r.key.eq_ignore_ascii_case(&r.primary) {
            if sig.typ() != Some(SignatureType::KeyRevocation) || sig.verify_key(&pk).is_err() {
                return false;
            }
            if c.cert.details.revocation_signatures.contains(&sig) {
                return false;
            }
            c.cert.details.revocation_signatures.push(sig);
            return true;
        }
        let Some(sk) = c
            .cert
            .public_subkeys
            .iter_mut()
            .find(|sk| fpr_string(&sk.key.fingerprint()).eq_ignore_ascii_case(&r.key))
        else {
            return false;
        };
        if sig.typ() != Some(SignatureType::SubkeyRevocation)
            || sig.verify_subkey_binding(&pk, &sk.key).is_err()
            || sk.signatures.contains(&sig)
        {
            return false;
        }
        sk.signatures.push(sig);
        true
    }

    pub fn fingerprints(&self) -> Vec<String> {
        self.certs.iter().map(|c| c.fingerprint.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.certs.is_empty()
    }

    /// Whether `fpr` is a certificate in this set whose *primary key* is
    /// currently usable (present, not revoked, not expired). This says
    /// nothing about subkeys; use [`TrustSet::check_current_key`] to decide
    /// whether a recorded signature may be used now.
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

    /// Current authorization of a signature recorded as `id` (review N-01):
    /// the certificate must be loaded, its primary key unrevoked and
    /// unexpired, and the *specific* key that made the signature must still
    /// be part of the certificate, validly bound, signing-capable, within
    /// the algorithm policy, unrevoked and unexpired at `now`.
    pub fn check_current_key(&self, id: &SignerIdentity, now: i64) -> Result<()> {
        let c = self
            .certs
            .iter()
            .find(|c| c.fingerprint.eq_ignore_ascii_case(&id.primary))
            .ok_or_else(|| {
                Error::verification(
                    "untrusted_signer",
                    "signing key is no longer a trusted certificate",
                )
            })?;
        check_primary_usable(&c.cert, now)?;
        if id.key.eq_ignore_ascii_case(&c.fingerprint) {
            check_primary_can_sign(&c.cert)?;
            return check_verifying_key(&c.cert.primary_key);
        }
        let sk = c
            .cert
            .public_subkeys
            .iter()
            .find(|sk| fpr_string(&sk.key.fingerprint()).eq_ignore_ascii_case(&id.key))
            .ok_or_else(|| {
                Error::verification(
                    "untrusted_signer",
                    "the signing subkey is not part of the current certificate",
                )
            })?;
        check_subkey_usable(&c.cert, sk, now)?;
        check_verifying_key(&sk.key)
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

    /// Verifies a parsed **binary** signature over exact bytes (detached
    /// data, RPM headers). Returns the primary fingerprint of the trusted
    /// signer.
    pub fn verify_signature(&self, sig: &Signature, data: &[u8], now: i64) -> Result<String> {
        self.verify_typed(sig, data, now, SignatureType::Binary)
            .map(|id| id.primary)
    }

    /// As [`TrustSet::verify_signature`], returning the full identity of
    /// the key whose signature verified.
    pub fn verify_signature_identity(
        &self,
        sig: &Signature,
        data: &[u8],
        now: i64,
    ) -> Result<SignerIdentity> {
        self.verify_typed(sig, data, now, SignatureType::Binary)
    }

    fn verify_typed(
        &self,
        sig: &Signature,
        data: &[u8],
        now: i64,
        want: SignatureType,
    ) -> Result<SignerIdentity> {
        if sig.typ() != Some(want) {
            return Err(Error::verification(
                "bad_signature",
                "unexpected OpenPGP signature type",
            ));
        }
        // Signature Expiration Time (R-06).
        if let (Some(c), Some(pgp::types::ExpirationDuration::Expiring { duration })) =
            (sig.created(), sig.signature_expiration_time())
            && i64::from(c.as_secs()) + i64::from(duration.get()) < now
        {
            return Err(Error::verification(
                "expired_signature",
                "signature has expired",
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
                check_primary_can_sign(&c.cert)?;
                check_verifying_key(pk)?;
                if sig.verify(pk, Cursor::new(data)).is_ok() {
                    check_sig_time(sig, now)?;
                    return Ok(SignerIdentity {
                        primary: c.fingerprint.clone(),
                        key: c.fingerprint.clone(),
                        signature_created: sig.created().map(|t| i64::from(t.as_secs())),
                    });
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
                check_verifying_key(&sk.key)?;
                if sig.verify(&sk.key, Cursor::new(data)).is_ok() {
                    check_sig_time(sig, now)?;
                    return Ok(SignerIdentity {
                        primary: c.fingerprint.clone(),
                        key: fpr_string(&sk.key.fingerprint()),
                        signature_created: sig.created().map(|t| i64::from(t.as_secs())),
                    });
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
            match self.verify_typed(s, text.as_bytes(), now, SignatureType::Text) {
                Ok(id) => return Ok((msg.text().to_string(), id.primary)),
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

/// The latest valid primary self-signature must grant signing (R-05).
fn check_primary_can_sign(cert: &SignedPublicKey) -> Result<()> {
    let sigs = primary_self_sigs(cert);
    let latest = sigs
        .iter()
        .max_by_key(|s| s.created().map(|t| t.as_secs()).unwrap_or(0));
    match latest {
        Some(s) if s.key_flags().sign() => Ok(()),
        _ => Err(Error::verification(
            "bad_key",
            "primary key is not signing-capable",
        )),
    }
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

fn push_unique<T: PartialEq>(dst: &mut Vec<T>, src: Vec<T>) {
    for x in src {
        if !dst.contains(&x) {
            dst.push(x);
        }
    }
}

/// Union of two copies of the same certificate (same primary key): every
/// signature, user ID and subkey of `src` that `dst` lacks is added.
fn merge_cert(dst: &mut SignedPublicKey, src: SignedPublicKey) {
    push_unique(
        &mut dst.details.revocation_signatures,
        src.details.revocation_signatures,
    );
    push_unique(
        &mut dst.details.direct_signatures,
        src.details.direct_signatures,
    );
    for u in src.details.users {
        match dst.details.users.iter_mut().find(|d| d.id == u.id) {
            Some(d) => push_unique(&mut d.signatures, u.signatures),
            None => dst.details.users.push(u),
        }
    }
    push_unique(
        &mut dst.details.user_attributes,
        src.details.user_attributes,
    );
    for sk in src.public_subkeys {
        match dst
            .public_subkeys
            .iter_mut()
            .find(|d| d.key.fingerprint() == sk.key.fingerprint())
        {
            Some(d) => push_unique(&mut d.signatures, sk.signatures),
            None => dst.public_subkeys.push(sk),
        }
    }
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
