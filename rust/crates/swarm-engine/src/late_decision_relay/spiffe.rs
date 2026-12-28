//! Strict Post-Quantum (`ML-DSA-65`, FIPS 204) federated SPIFFE / SVID identity
//! verification and envelope authentication (`_LD 11 · APEX · Hamada · SPIFFE &
//! identité fédérée`).
//!
//! # Security boundary (Swarm Rust strict post-quantum mandate, 28 Dec 2026)
//! - **Strict PQ only — zero pre-quantum, zero hybrid**: every federated trust
//!   anchor, X.509-SVID chain, JWT-SVID, and Hamada envelope signature MUST use
//!   `ML-DSA-65` (FIPS 204, OID `2.16.840.1.101.3.4.3.18`, JWS `alg: "ML-DSA-65"`).
//!   Classical algorithms (`Ed25519`, `ECDSA`, `RSA`, `ES256`, `ES384`, `RS256`,
//!   `EdDSA`, `none`) AND hybrid combinations (`ed25519+ml-dsa-65`) are
//!   explicitly refused with zero side effects.
//! - **Identity != business authority**: a [`VerifiedFederatedAuthorship`]
//!   establishes content integrity, workload SVID authenticity, and `ML-DSA-65`
//!   authorship only; it confers zero scope-closure, evidence-read, or
//!   revocation authority.
//! - **Deterministic & offline**: all trust bundles, revocation lists,
//!   audiences, `SpiffeFederationPolicy`, and `evaluated_at` timestamps are
//!   supplied explicitly by the caller. Zero hidden clock, network call, or
//!   retry policy exists here.

use base64::Engine as _;
use ml_dsa::{KeyInit as _, Keypair as _, MlDsa65};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_512};
use std::collections::{BTreeMap, BTreeSet};
use swarm_identity_contract::{Principal, SpiffeId};

use super::{
    identity::{
        sha3_512_hex, DecisionProposalEnvelope, DeputyReceiptEnvelope, EvidenceReadEnvelope,
        LocalIdentityRegistry, ProposalAuthFailure, RevocationOrderEnvelope, SHA3_512_HEX_LEN,
    },
    LateDecisionError,
};

/// Fixed authentication scheme identifier recorded in provenance rows for
/// strict post-quantum SPIFFE + `ML-DSA-65` (FIPS 204) verification.
pub const AUTH_SCHEME_SPIFFE_PQ: &str = "spiffe-svid+ml-dsa-65-strict";

/// Exact `ML-DSA-65` (FIPS 204) public key length in bytes.
pub const ML_DSA_65_PUBLIC_KEY_BYTES: usize = 1952;

/// Exact `ML-DSA-65` (FIPS 204) signature length in bytes.
pub const ML_DSA_65_SIGNATURE_BYTES: usize = 3309;

/// Official NIST / IETF OID bytes for `id-ml-dsa-65` (`2.16.840.1.101.3.4.3.18`).
pub const OID_ML_DSA_65: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x12];

/// Strict post-quantum `ML-DSA-65` (FIPS 204) signing key.
/// `Debug` is intentionally omitted; underlying key material zeroizes on drop.
pub struct PqSigningKey {
    inner: ml_dsa::SigningKey<MlDsa65>,
}

impl PqSigningKey {
    /// Derive a deterministic `ML-DSA-65` signing key from a 32-byte seed.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            inner: ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from(*seed)),
        }
    }

    /// Return the corresponding `ML-DSA-65` verifying key.
    pub fn verifying_key(&self) -> PqVerifyingKey {
        PqVerifyingKey {
            inner: self.inner.verifying_key(),
        }
    }

    /// Sign `domain || message` using deterministic `ML-DSA-65` (empty context).
    pub fn sign(&self, domain: &[u8], message: &[u8]) -> Result<Vec<u8>, LateDecisionError> {
        let mut bytes = Vec::with_capacity(domain.len() + message.len());
        bytes.extend_from_slice(domain);
        bytes.extend_from_slice(message);
        self.sign_raw(&bytes)
    }

    /// Sign raw `bytes` using deterministic `ML-DSA-65` (for X.509 TBS / JWS input).
    pub fn sign_raw(&self, bytes: &[u8]) -> Result<Vec<u8>, LateDecisionError> {
        let sig = ml_dsa::signature::Signer::try_sign(&self.inner, bytes)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-pq-signing-failed"))?;
        Ok(sig.encode().to_vec())
    }
}

/// Strict post-quantum `ML-DSA-65` (FIPS 204) public verifying key.
///
/// Refuses classical (`Ed25519` 32 B) and hybrid (`ed25519+ml-dsa-65` 1984 B)
/// key encodings explicitly.
#[derive(Clone, Debug, PartialEq)]
pub struct PqVerifyingKey {
    inner: ml_dsa::VerifyingKey<MlDsa65>,
}

impl PqVerifyingKey {
    /// Decode an exact 1952-byte `ML-DSA-65` public key.
    ///
    /// Refuses classical or hybrid keys (`spiffe-pq-hybrid-or-classical-refused`).
    pub fn from_bytes(raw: &[u8]) -> Result<Self, LateDecisionError> {
        if raw.len() == swarm_hybrid_signature::ED25519_PUBLIC_BYTES
            || raw.len() == swarm_hybrid_signature::PUBLIC_KEY_BYTES
        {
            return Err(LateDecisionError::Spiffe(
                "spiffe-pq-hybrid-or-classical-refused",
            ));
        }
        if raw.len() != ML_DSA_65_PUBLIC_KEY_BYTES {
            return Err(LateDecisionError::Spiffe("spiffe-pq-key-invalid"));
        }
        let inner = ml_dsa::VerifyingKey::<MlDsa65>::new_from_slice(raw)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-pq-key-invalid"))?;
        Ok(Self { inner })
    }

    /// Encode this `ML-DSA-65` public key as 1952 raw bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.inner.encode().to_vec()
    }

    /// Verify a 3309-byte `ML-DSA-65` signature over `domain || message`.
    pub fn verify(
        &self,
        domain: &[u8],
        message: &[u8],
        sig_bytes: &[u8],
    ) -> Result<(), LateDecisionError> {
        let mut bytes = Vec::with_capacity(domain.len() + message.len());
        bytes.extend_from_slice(domain);
        bytes.extend_from_slice(message);
        self.verify_raw(&bytes, sig_bytes)
    }

    /// Verify a 3309-byte `ML-DSA-65` signature over raw `bytes`.
    pub fn verify_raw(&self, bytes: &[u8], sig_bytes: &[u8]) -> Result<(), LateDecisionError> {
        if sig_bytes.len() == swarm_hybrid_signature::ED25519_SIGNATURE_BYTES
            || sig_bytes.len() == swarm_hybrid_signature::SIGNATURE_BYTES
        {
            return Err(LateDecisionError::Spiffe(
                "spiffe-pq-hybrid-or-classical-refused",
            ));
        }
        if sig_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
            return Err(LateDecisionError::Spiffe("spiffe-pq-signature-malformed"));
        }
        let decoded = ml_dsa::Signature::<MlDsa65>::try_from(sig_bytes)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-pq-signature-malformed"))?;
        ml_dsa::signature::Verifier::verify(&self.inner, bytes, &decoded)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-pq-signature-invalid"))
    }
}

/// Strict `ML-DSA-65` signed decision proposal for federated LD11 workflows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqSignedDecisionProposal {
    /// Complete proposal metadata.
    pub envelope: DecisionProposalEnvelope,
    /// Exact 3309-byte `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl PqSignedDecisionProposal {
    /// Validate and sign `envelope` with strict `ML-DSA-65` under [`super::PROPOSAL_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: DecisionProposalEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key.sign(super::PROPOSAL_SIGNATURE_DOMAIN, &canonical)?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }

    /// Compute the canonical SHA3-512 request fingerprint binding envelope,
    /// `ML-DSA-65` signature bytes, and evidence bytes.
    pub fn canonical_request_digest(&self, evidence_bytes: &[u8]) -> Result<String, LateDecisionError> {
        let canonical_envelope = self.envelope.canonical_bytes()?;
        let mut hasher = Sha3_512::new();
        hasher.update(b"swarm-hamada-pq-request-v1\0");
        hasher.update((canonical_envelope.len() as u64).to_be_bytes());
        hasher.update(&canonical_envelope);
        hasher.update((self.signature_bytes.len() as u64).to_be_bytes());
        hasher.update(&self.signature_bytes);
        hasher.update((evidence_bytes.len() as u64).to_be_bytes());
        hasher.update(evidence_bytes);
        let digest = hasher.finalize();
        let mut out = String::with_capacity(SHA3_512_HEX_LEN);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{byte:02x}");
        }
        Ok(out)
    }
}

/// Strict `ML-DSA-65` signed evidence read request for federated LD11 workflows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqSignedReadRequest {
    /// Complete read request metadata.
    pub envelope: EvidenceReadEnvelope,
    /// Exact 3309-byte `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl PqSignedReadRequest {
    /// Validate and sign `envelope` with strict `ML-DSA-65` under [`super::READ_REQUEST_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: EvidenceReadEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key.sign(super::READ_REQUEST_SIGNATURE_DOMAIN, &canonical)?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }
}

/// Strict `ML-DSA-65` signed deputy handover receipt for federated LD11 workflows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqSignedDeputyReceipt {
    /// Complete receipt metadata.
    pub envelope: DeputyReceiptEnvelope,
    /// Exact 3309-byte `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl PqSignedDeputyReceipt {
    /// Validate and sign `envelope` with strict `ML-DSA-65` under [`super::RECEIPT_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: DeputyReceiptEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key.sign(super::RECEIPT_SIGNATURE_DOMAIN, &canonical)?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }
}

/// Strict `ML-DSA-65` signed revocation order for federated LD11 workflows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PqSignedRevocationOrder {
    /// Complete revocation order payload.
    pub envelope: RevocationOrderEnvelope,
    /// Exact 3309-byte `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl PqSignedRevocationOrder {
    /// Validate and sign `envelope` with strict `ML-DSA-65` under [`super::REVOCATION_ORDER_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: RevocationOrderEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes =
            signing_key.sign(super::REVOCATION_ORDER_SIGNATURE_DOMAIN, &canonical)?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }
}

/// Supported SVID document formats for offline strict-PQ federated verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SvidKind {
    /// Strict `ML-DSA-65` X.509-SVID certificate chain carrying a single SPIFFE URI SAN.
    X509Svid,
    /// Strict `ML-DSA-65` JWT-SVID compact JWS carrying `sub == spiffe_id`, `aud`, and `exp`.
    JwtSvid,
}

impl SvidKind {
    /// Stable lowercase identifier for SQLite provenance storage.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X509Svid => "x509_svid",
            Self::JwtSvid => "jwt_svid",
        }
    }
}

/// Allowed JWS algorithm for JWT-SVID verification (strict PQ only: `ML-DSA-65`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JwtSvidAlgorithm {
    /// FIPS 204 `ML-DSA-65` post-quantum digital signature algorithm.
    #[serde(rename = "ML-DSA-65")]
    MlDsa65,
}

impl JwtSvidAlgorithm {
    /// Stable JOSE `alg` header string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MlDsa65 => "ML-DSA-65",
        }
    }
}

/// Explicit public `ML-DSA-65` JWK verification key inside a [`SpiffeTrustBundle`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpiffeJwkKey {
    /// Key identifier matched against the JWT-SVID JOSE header `kid`.
    pub kid: String,
    /// Strict post-quantum JWS verification algorithm (`ML-DSA-65` only).
    pub alg: JwtSvidAlgorithm,
    /// Standard base64-encoded 1952-byte `ML-DSA-65` public key.
    pub public_key_base64: String,
}

impl SpiffeJwkKey {
    /// Validate structural and strict-PQ invariants of this JWK key entry.
    pub fn validate(&self) -> Result<PqVerifyingKey, LateDecisionError> {
        if !swarm_identity_contract::name(self.kid.as_bytes()) {
            return Err(LateDecisionError::Spiffe("spiffe-jwk-kid-invalid"));
        }
        let raw = base64::engine::general_purpose::STANDARD
            .decode(self.public_key_base64.as_bytes())
            .map_err(|_| LateDecisionError::Spiffe("spiffe-jwk-key-base64-invalid"))?;
        PqVerifyingKey::from_bytes(&raw)
    }
}

/// Versioned trust domain bundle containing strict `ML-DSA-65` X.509 root CA
/// certificates (DER), `ML-DSA-65` JWT-SVID public signing keys, and explicit
/// revocation lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpiffeTrustBundle {
    /// Validated lowercase SPIFFE trust domain name (without `spiffe://`).
    pub trust_domain: String,
    /// Caller/operator-assigned monotonic bundle version identifier.
    pub bundle_version: String,
    /// Standard base64-encoded DER `ML-DSA-65` X.509 trust anchor certificates.
    #[serde(default)]
    pub x509_root_authorities_der_base64: Vec<String>,
    /// Public `ML-DSA-65` JWK signing keys for JWT-SVID verification.
    #[serde(default)]
    pub jwt_signing_keys: Vec<SpiffeJwkKey>,
    /// Explicit lowercase hexadecimal X.509 leaf certificate serial numbers
    /// revoked/tainted for this trust domain.
    #[serde(default)]
    pub revoked_x509_serials_hex: Vec<String>,
    /// Explicit JWT `kid` values revoked/tainted for this trust domain.
    #[serde(default)]
    pub revoked_jwt_kids: Vec<String>,
    /// Strict RFC 3339 timestamp when this bundle snapshot was issued.
    pub issued_at: String,
    /// Optional informational `spiffe_refresh_hint` in seconds from the bundle.
    #[serde(default)]
    pub refresh_hint_seconds: Option<u64>,
}

impl SpiffeTrustBundle {
    /// Validate structural and strict-PQ invariants of the trust bundle without
    /// performing network IO or clock checks.
    pub fn validate(&self) -> Result<(), LateDecisionError> {
        if !swarm_identity_contract::spiffe_trust_domain(self.trust_domain.as_bytes()) {
            return Err(LateDecisionError::Spiffe("spiffe-trust-domain-invalid"));
        }
        if !swarm_identity_contract::name(self.bundle_version.as_bytes()) {
            return Err(LateDecisionError::Spiffe("spiffe-bundle-version-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(&self.issued_at)
            .map_err(|e| LateDecisionError::Timestamp("spiffe-bundle-issued-at-invalid", e))?;
        if self.x509_root_authorities_der_base64.is_empty() && self.jwt_signing_keys.is_empty() {
            return Err(LateDecisionError::Spiffe("spiffe-bundle-empty"));
        }
        for root_b64 in &self.x509_root_authorities_der_base64 {
            let der = base64::engine::general_purpose::STANDARD
                .decode(root_b64.as_bytes())
                .map_err(|_| LateDecisionError::Spiffe("spiffe-bundle-root-base64-invalid"))?;
            let parsed = parse_pq_x509_cert(&der)?;
            if !parsed.is_ca {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-root-not-ca"));
            }
            // Root CA must be self-signed with strict ML-DSA-65.
            parsed
                .public_key
                .verify_raw(&parsed.tbs_der, &parsed.signature_bytes)
                .map_err(|_| LateDecisionError::Spiffe("spiffe-bundle-root-signature-invalid"))?;
        }
        let mut seen_kids = BTreeSet::new();
        for jwk in &self.jwt_signing_keys {
            jwk.validate()?;
            if !seen_kids.insert(jwk.kid.as_str()) {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-duplicate-jwk-kid"));
            }
        }
        for serial in &self.revoked_x509_serials_hex {
            if !is_valid_serial_hex(serial) {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-serial-invalid"));
            }
        }
        for kid in &self.revoked_jwt_kids {
            if !swarm_identity_contract::name(kid.as_bytes()) {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-revoked-kid-invalid"));
            }
        }
        Ok(())
    }

    /// Compute the deterministic domain-separated SHA3-512 digest of this bundle.
    pub fn canonical_digest(&self) -> Result<String, LateDecisionError> {
        self.validate()?;
        let canonical = serde_json::to_vec(self)
            .map_err(|e| LateDecisionError::Encode("spiffe-bundle-encode", e))?;
        let mut hasher = Sha3_512::new();
        hasher.update(b"swarm-hamada-spiffe-pq-bundle-v1\0");
        hasher.update((canonical.len() as u64).to_be_bytes());
        hasher.update(&canonical);
        let digest = hasher.finalize();
        let mut out = String::with_capacity(SHA3_512_HEX_LEN);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{byte:02x}");
        }
        Ok(out)
    }

    fn decode_x509_roots(&self) -> Result<Vec<ParsedPqX509Cert>, LateDecisionError> {
        let mut out = Vec::with_capacity(self.x509_root_authorities_der_base64.len());
        for root_b64 in &self.x509_root_authorities_der_base64 {
            let der = base64::engine::general_purpose::STANDARD
                .decode(root_b64.as_bytes())
                .map_err(|_| LateDecisionError::Spiffe("spiffe-bundle-root-base64-invalid"))?;
            let parsed = parse_pq_x509_cert(&der)?;
            if !parsed.is_ca {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-root-not-ca"));
            }
            out.push(parsed);
        }
        Ok(out)
    }
}

/// Injective binding between a Swarm `principal_id` (`swarm_identity_contract::name`),
/// a validated workload [`SpiffeId`], and its strict `ML-DSA-65` [`PqVerifyingKey`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpiffePrincipalBinding {
    principal: Principal,
    spiffe_id: SpiffeId,
    verifying_key: PqVerifyingKey,
}

impl SpiffePrincipalBinding {
    /// Construct a validated strict-PQ federated principal binding.
    pub fn new(
        principal_id: impl Into<String>,
        spiffe_id_raw: &str,
        verifying_key: PqVerifyingKey,
    ) -> Result<Self, LateDecisionError> {
        let spiffe_id = SpiffeId::parse(spiffe_id_raw)
            .ok_or(LateDecisionError::Spiffe("spiffe-id-invalid"))?;
        let principal = Principal::spiffe_service(principal_id, &spiffe_id)
            .ok_or(LateDecisionError::InvalidInput("spiffe-principal-id-invalid"))?;
        Ok(Self {
            principal,
            spiffe_id,
            verifying_key,
        })
    }

    /// Return the validated `service` principal descriptor.
    pub fn principal(&self) -> &Principal {
        &self.principal
    }

    /// Return the bound Swarm `principal_id`.
    pub fn principal_id(&self) -> &str {
        &self.principal.id
    }

    /// Return the bound workload [`SpiffeId`].
    pub fn spiffe_id(&self) -> &SpiffeId {
        &self.spiffe_id
    }

    /// Return the bound lowercase trust domain.
    pub fn trust_domain(&self) -> &str {
        self.spiffe_id.trust_domain()
    }

    /// Return the strict `ML-DSA-65` verifying key.
    pub fn verifying_key(&self) -> &PqVerifyingKey {
        &self.verifying_key
    }

    /// Return the SHA3-512 hex digest of the 1952-byte `ML-DSA-65` verifying key.
    pub fn pq_key_sha3_512(&self) -> String {
        sha3_512_hex(&self.verifying_key.to_bytes())
    }
}

/// Wire JSON representation of a [`SpiffePrincipalBinding`] (strict `ML-DSA-65` public key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpiffePrincipalBindingWire {
    /// Swarm principal identifier (`swarm_identity_contract::name`).
    pub principal_id: String,
    /// Workload SPIFFE ID URI (`spiffe://<trust-domain>/<path>`).
    pub spiffe_id: String,
    /// Standard base64 encoding of the 1952-byte `ML-DSA-65` public key.
    pub verifying_key_base64: String,
}

impl SpiffePrincipalBindingWire {
    /// Encode a [`SpiffePrincipalBinding`] for JSON wire transport.
    pub fn from_binding(binding: &SpiffePrincipalBinding) -> Self {
        Self {
            principal_id: binding.principal_id().to_owned(),
            spiffe_id: binding.spiffe_id().as_str().to_owned(),
            verifying_key_base64: base64::engine::general_purpose::STANDARD
                .encode(binding.verifying_key().to_bytes()),
        }
    }

    /// Decode and validate a strict-PQ wire federated principal binding.
    ///
    /// Refuses classical (`Ed25519`) and hybrid (`ed25519+ml-dsa-65`) keys.
    pub fn to_binding(&self) -> Result<SpiffePrincipalBinding, LateDecisionError> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(self.verifying_key_base64.as_bytes())
            .map_err(|_| LateDecisionError::InvalidInput("identity-key-base64-invalid"))?;
        let key = PqVerifyingKey::from_bytes(&raw)?;
        SpiffePrincipalBinding::new(&self.principal_id, &self.spiffe_id, key)
    }
}

/// Caller-supplied SVID document presented alongside a strict `ML-DSA-65` Hamada envelope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PresentedSvid {
    /// Strict `ML-DSA-65` X.509-SVID leaf certificate plus optional intermediates (DER base64).
    X509Svid {
        /// Standard base64-encoded DER leaf X.509-SVID certificate.
        leaf_der_base64: String,
        /// Optional standard base64-encoded DER intermediate CA certificates.
        #[serde(default)]
        intermediates_der_base64: Vec<String>,
    },
    /// Strict `ML-DSA-65` JWT-SVID compact JWS string plus required audience.
    JwtSvid {
        /// Compact JWS token (`header.payload.signature`).
        token: String,
        /// Exact required audience that must appear in the JWT `aud` claim.
        expected_audience: String,
    },
}

/// Cryptographically verified strict-PQ SVID claims against a [`SpiffeTrustBundle`]
/// at a caller-supplied `evaluated_at` instant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedSvidClaims {
    /// Verified workload SPIFFE ID extracted from the SVID.
    pub spiffe_id: String,
    /// Verified lowercase trust domain.
    pub trust_domain: String,
    /// SVID format (`x509_svid` or `jwt_svid`).
    pub svid_kind: SvidKind,
    /// Trust bundle version used for verification.
    pub bundle_version: String,
    /// Lowercase SHA3-512 hex fingerprint of the verified leaf DER or JWT bytes.
    pub svid_fingerprint_sha3_512: String,
    /// Strict RFC 3339 expiration instant of the verified SVID.
    pub expires_at: String,
}

/// Complete strict-PQ federated authorship result combining verified `ML-DSA-65`
/// SVID claims with verified `ML-DSA-65` envelope signature.
///
/// Establishes content integrity and federated workload authorship only; never
/// grants closure, read, or revocation authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedFederatedAuthorship {
    /// Verified Swarm `principal_id`.
    pub principal_id: String,
    /// SHA3-512 hex digest of the bound `ML-DSA-65` verifying key.
    pub pq_key_sha3_512: String,
    /// Optional content digest (present for proposals/receipts).
    pub evidence_digest: Option<String>,
    /// Verified strict-PQ SVID claims.
    pub svid: VerifiedSvidClaims,
}

/// Caller-supplied registry of strict-PQ federated SPIFFE bindings, trust
/// bundles, and optional legacy local registry (never accepted for federated ops).
#[derive(Clone, Debug, Default)]
pub struct FederatedIdentityRegistry {
    local: LocalIdentityRegistry,
    bindings: BTreeMap<String, SpiffePrincipalBinding>,
    spiffe_to_principal: BTreeMap<String, String>,
    bundles: BTreeMap<String, SpiffeTrustBundle>,
}

impl FederatedIdentityRegistry {
    /// Create an empty federated identity registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a federated registry pre-populated with local identities.
    pub fn with_local(local: LocalIdentityRegistry) -> Self {
        Self {
            local,
            ..Self::default()
        }
    }

    /// Access the underlying local identity registry.
    pub fn local(&self) -> &LocalIdentityRegistry {
        &self.local
    }

    /// Register a validated strict-PQ [`SpiffeTrustBundle`] for its trust domain.
    pub fn register_bundle(&mut self, bundle: SpiffeTrustBundle) -> Result<(), LateDecisionError> {
        bundle.validate()?;
        if let Some(existing) = self.bundles.get(&bundle.trust_domain) {
            if existing != &bundle {
                return Err(LateDecisionError::Spiffe("spiffe-bundle-conflict"));
            }
            return Ok(());
        }
        self.bundles.insert(bundle.trust_domain.clone(), bundle);
        Ok(())
    }

    /// Register a validated injective strict-PQ [`SpiffePrincipalBinding`].
    pub fn register_binding(
        &mut self,
        binding: SpiffePrincipalBinding,
    ) -> Result<(), LateDecisionError> {
        let pid = binding.principal_id().to_owned();
        let sid = binding.spiffe_id().as_str().to_owned();
        if self.local.get(&pid).is_some() {
            return Err(LateDecisionError::Spiffe(
                "spiffe-principal-collides-with-local",
            ));
        }
        if let Some(existing) = self.bindings.get(&pid) {
            if existing != &binding {
                return Err(LateDecisionError::Spiffe("spiffe-binding-conflict"));
            }
            return Ok(());
        }
        if let Some(other_pid) = self.spiffe_to_principal.get(&sid) {
            if other_pid != &pid {
                return Err(LateDecisionError::Spiffe("spiffe-id-already-bound"));
            }
        }
        self.spiffe_to_principal.insert(sid, pid.clone());
        self.bindings.insert(pid, binding);
        Ok(())
    }

    /// Look up a federated principal binding by Swarm `principal_id`.
    pub fn binding(&self, principal_id: &str) -> Option<&SpiffePrincipalBinding> {
        self.bindings.get(principal_id)
    }

    /// Look up a registered trust bundle by lowercase `trust_domain`.
    pub fn bundle(&self, trust_domain: &str) -> Option<&SpiffeTrustBundle> {
        self.bundles.get(trust_domain)
    }

    /// Verify a [`PresentedSvid`] against the registered trust bundle for the
    /// bound `principal_id` at the explicit `evaluated_at` RFC 3339 instant,
    /// enforcing the persisted [`crate::SpiffeFederationPolicy`].
    pub fn verify_svid_for_principal(
        &self,
        principal_id: &str,
        presented: &PresentedSvid,
        evaluated_at: &str,
        policy: &crate::SpiffeFederationPolicy,
    ) -> Result<(&SpiffePrincipalBinding, VerifiedSvidClaims), LateDecisionError> {
        let binding = self
            .bindings
            .get(principal_id)
            .ok_or(LateDecisionError::Spiffe("spiffe-principal-unknown"))?;
        let jwt_aud = match presented {
            PresentedSvid::JwtSvid {
                expected_audience, ..
            } => Some(expected_audience.as_str()),
            PresentedSvid::X509Svid { .. } => None,
        };
        policy.enforce_federated_access(binding.trust_domain(), jwt_aud)?;
        let bundle = self
            .bundles
            .get(binding.trust_domain())
            .ok_or(LateDecisionError::Spiffe("spiffe-trust-domain-unknown"))?;
        let claims = verify_presented_svid(presented, binding.spiffe_id(), bundle, evaluated_at)?;
        Ok((binding, claims))
    }
}

/// Verify a [`PqSignedDecisionProposal`] with strict end-to-end `ML-DSA-65`:
/// (1) SHA3-512 evidence digest, (2) `SpiffeFederationPolicy` enforcement,
/// (3) strict `ML-DSA-65` SVID verification at `evaluated_at`, and
/// (4) strict `ML-DSA-65` envelope signature verification.
pub fn verify_federated_proposal(
    proposal: &PqSignedDecisionProposal,
    evidence_bytes: &[u8],
    presented_svid: &PresentedSvid,
    evaluated_at: &str,
    policy: &crate::SpiffeFederationPolicy,
    registry: &FederatedIdentityRegistry,
) -> Result<VerifiedFederatedAuthorship, ProposalAuthFailure> {
    let observed_digest = sha3_512_hex(evidence_bytes);
    if observed_digest != proposal.envelope.evidence_digest {
        return Err(ProposalAuthFailure::EvidenceDigestMismatch);
    }
    let Some(binding) = registry.binding(&proposal.envelope.author_principal_id) else {
        return Err(ProposalAuthFailure::UnknownPrincipal);
    };
    let jwt_aud = match presented_svid {
        PresentedSvid::JwtSvid {
            expected_audience, ..
        } => Some(expected_audience.as_str()),
        PresentedSvid::X509Svid { .. } => None,
    };
    if let Err(err) = policy.enforce_federated_access(binding.trust_domain(), jwt_aud) {
        return Err(map_spiffe_error_to_proposal_failure(err));
    }
    let Some(bundle) = registry.bundle(binding.trust_domain()) else {
        return Err(ProposalAuthFailure::SvidTrustDomainUnknown);
    };
    let svid = verify_presented_svid(presented_svid, binding.spiffe_id(), bundle, evaluated_at)
        .map_err(map_spiffe_error_to_proposal_failure)?;
    let Ok(canonical) = proposal.envelope.canonical_bytes() else {
        return Err(ProposalAuthFailure::SignatureInvalid);
    };
    if binding
        .verifying_key()
        .verify(super::PROPOSAL_SIGNATURE_DOMAIN, &canonical, &proposal.signature_bytes)
        .is_err()
    {
        return Err(ProposalAuthFailure::SignatureInvalid);
    }
    Ok(VerifiedFederatedAuthorship {
        principal_id: binding.principal_id().to_owned(),
        pq_key_sha3_512: binding.pq_key_sha3_512(),
        evidence_digest: Some(observed_digest),
        svid,
    })
}

/// Verify a [`PqSignedReadRequest`] with strict `ML-DSA-65` SVID + envelope proof.
pub fn verify_federated_read(
    request: &PqSignedReadRequest,
    presented_svid: &PresentedSvid,
    evaluated_at: &str,
    policy: &crate::SpiffeFederationPolicy,
    registry: &FederatedIdentityRegistry,
) -> Result<VerifiedFederatedAuthorship, LateDecisionError> {
    request.envelope.validate_structure()?;
    let (binding, svid) = registry.verify_svid_for_principal(
        &request.envelope.reader_principal_id,
        presented_svid,
        evaluated_at,
        policy,
    )?;
    let canonical = request.envelope.canonical_bytes()?;
    binding.verifying_key().verify(
        super::READ_REQUEST_SIGNATURE_DOMAIN,
        &canonical,
        &request.signature_bytes,
    )?;
    Ok(VerifiedFederatedAuthorship {
        principal_id: binding.principal_id().to_owned(),
        pq_key_sha3_512: binding.pq_key_sha3_512(),
        evidence_digest: None,
        svid,
    })
}

/// Verify a [`PqSignedDeputyReceipt`] with strict `ML-DSA-65` SVID + envelope proof.
pub fn verify_federated_receipt(
    receipt: &PqSignedDeputyReceipt,
    presented_svid: &PresentedSvid,
    evaluated_at: &str,
    policy: &crate::SpiffeFederationPolicy,
    registry: &FederatedIdentityRegistry,
) -> Result<VerifiedFederatedAuthorship, LateDecisionError> {
    receipt.envelope.validate_structure()?;
    let (binding, svid) = registry.verify_svid_for_principal(
        &receipt.envelope.deputy_principal_id,
        presented_svid,
        evaluated_at,
        policy,
    )?;
    let canonical = receipt.envelope.canonical_bytes()?;
    binding.verifying_key().verify(
        super::RECEIPT_SIGNATURE_DOMAIN,
        &canonical,
        &receipt.signature_bytes,
    )?;
    Ok(VerifiedFederatedAuthorship {
        principal_id: binding.principal_id().to_owned(),
        pq_key_sha3_512: binding.pq_key_sha3_512(),
        evidence_digest: Some(receipt.envelope.evidence_digest.clone()),
        svid,
    })
}

/// Verify a [`PqSignedRevocationOrder`] with strict `ML-DSA-65` SVID + envelope proof.
pub fn verify_federated_revocation(
    order: &PqSignedRevocationOrder,
    presented_svid: &PresentedSvid,
    evaluated_at: &str,
    policy: &crate::SpiffeFederationPolicy,
    registry: &FederatedIdentityRegistry,
) -> Result<VerifiedFederatedAuthorship, LateDecisionError> {
    order.envelope.validate_structure()?;
    let (binding, svid) = registry.verify_svid_for_principal(
        &order.envelope.authority_principal_id,
        presented_svid,
        evaluated_at,
        policy,
    )?;
    let canonical = order.envelope.canonical_bytes()?;
    binding.verifying_key().verify(
        super::REVOCATION_ORDER_SIGNATURE_DOMAIN,
        &canonical,
        &order.signature_bytes,
    )?;
    Ok(VerifiedFederatedAuthorship {
        principal_id: binding.principal_id().to_owned(),
        pq_key_sha3_512: binding.pq_key_sha3_512(),
        evidence_digest: None,
        svid,
    })
}

/// Offline strict-PQ (`ML-DSA-65`) cryptographic verification of a [`PresentedSvid`]
/// against an explicit [`SpiffeTrustBundle`] and expected workload [`SpiffeId`]
/// at `evaluated_at`.
pub fn verify_presented_svid(
    presented: &PresentedSvid,
    expected_spiffe_id: &SpiffeId,
    bundle: &SpiffeTrustBundle,
    evaluated_at: &str,
) -> Result<VerifiedSvidClaims, LateDecisionError> {
    bundle.validate()?;
    if bundle.trust_domain != expected_spiffe_id.trust_domain() {
        return Err(LateDecisionError::Spiffe("spiffe-trust-domain-mismatch"));
    }
    let eval_dt = swarm_wire_json::go_rfc3339::parse(evaluated_at)
        .map_err(|e| LateDecisionError::Timestamp("spiffe-evaluated-at-invalid", e))?;
    let eval_unix = eval_dt.unix_timestamp();
    if eval_unix < 0 {
        return Err(LateDecisionError::Spiffe("spiffe-evaluated-at-before-epoch"));
    }
    match presented {
        PresentedSvid::X509Svid {
            leaf_der_base64,
            intermediates_der_base64,
        } => verify_pq_x509_svid(
            leaf_der_base64,
            intermediates_der_base64,
            expected_spiffe_id,
            bundle,
            eval_unix,
        ),
        PresentedSvid::JwtSvid {
            token,
            expected_audience,
        } => verify_pq_jwt_svid(
            token,
            expected_audience,
            expected_spiffe_id,
            bundle,
            eval_unix,
        ),
    }
}

fn verify_pq_x509_svid(
    leaf_der_base64: &str,
    intermediates_der_base64: &[String],
    expected_spiffe_id: &SpiffeId,
    bundle: &SpiffeTrustBundle,
    eval_unix: i64,
) -> Result<VerifiedSvidClaims, LateDecisionError> {
    let leaf_der = base64::engine::general_purpose::STANDARD
        .decode(leaf_der_base64.as_bytes())
        .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-leaf-base64-invalid"))?;
    let leaf = parse_pq_x509_cert(&leaf_der)?;
    if leaf.is_ca {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-must-not-be-ca"));
    }
    if leaf.uri_sans.len() != 1 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-uri-san-count-invalid"));
    }
    let observed_spiffe = SpiffeId::parse(&leaf.uri_sans[0])
        .ok_or(LateDecisionError::Spiffe("spiffe-x509-uri-san-invalid"))?;
    if &observed_spiffe != expected_spiffe_id {
        return Err(LateDecisionError::Spiffe("spiffe-id-mismatch"));
    }
    if bundle
        .revoked_x509_serials_hex
        .iter()
        .any(|s| s == &leaf.serial_hex)
    {
        return Err(LateDecisionError::Spiffe("spiffe-x509-serial-revoked"));
    }
    check_cert_validity(&leaf, eval_unix)?;

    let mut intermediates = Vec::with_capacity(intermediates_der_base64.len());
    for inter_b64 in intermediates_der_base64 {
        let der = base64::engine::general_purpose::STANDARD
            .decode(inter_b64.as_bytes())
            .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-intermediate-base64-invalid"))?;
        let parsed = parse_pq_x509_cert(&der)?;
        if !parsed.is_ca {
            return Err(LateDecisionError::Spiffe("spiffe-x509-intermediate-not-ca"));
        }
        check_cert_validity(&parsed, eval_unix)?;
        intermediates.push(parsed);
    }

    let roots = bundle.decode_x509_roots()?;
    if roots.is_empty() {
        return Err(LateDecisionError::Spiffe("spiffe-bundle-no-x509-roots"));
    }

    // Verify strict ML-DSA-65 chain: leaf -> intermediates[0] -> ... -> root in bundle.
    let mut current = &leaf;
    for inter in &intermediates {
        if current.issuer_der != inter.subject_der {
            return Err(LateDecisionError::Spiffe("spiffe-x509-chain-invalid"));
        }
        inter
            .public_key
            .verify_raw(&current.tbs_der, &current.signature_bytes)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-chain-invalid"))?;
        current = inter;
    }

    let mut trusted = false;
    for root in &roots {
        if check_cert_validity(root, eval_unix).is_err() {
            continue;
        }
        if current.issuer_der == root.subject_der
            && root
                .public_key
                .verify_raw(&current.tbs_der, &current.signature_bytes)
                .is_ok()
        {
            trusted = true;
            break;
        }
    }
    if !trusted {
        return Err(LateDecisionError::Spiffe("spiffe-x509-chain-invalid"));
    }

    Ok(VerifiedSvidClaims {
        spiffe_id: observed_spiffe.as_str().to_owned(),
        trust_domain: observed_spiffe.trust_domain().to_owned(),
        svid_kind: SvidKind::X509Svid,
        bundle_version: bundle.bundle_version.clone(),
        svid_fingerprint_sha3_512: sha3_512_hex(&leaf_der),
        expires_at: leaf.not_after_rfc3339,
    })
}

fn check_cert_validity(cert: &ParsedPqX509Cert, eval_unix: i64) -> Result<(), LateDecisionError> {
    if eval_unix < cert.not_before_unix {
        return Err(LateDecisionError::Spiffe("spiffe-svid-not-yet-valid"));
    }
    if eval_unix >= cert.not_after_unix {
        return Err(LateDecisionError::Spiffe("spiffe-svid-expired"));
    }
    Ok(())
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default)]
    typ: Option<String>,
    #[serde(default)]
    crit: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct JwtClaims {
    sub: String,
    aud: JwtAudience,
    exp: i64,
    #[serde(default)]
    iat: Option<i64>,
    #[serde(default)]
    nbf: Option<i64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JwtAudience {
    Single(String),
    Multiple(Vec<String>),
}

impl JwtAudience {
    fn contains(&self, expected: &str) -> bool {
        match self {
            Self::Single(s) => s == expected,
            Self::Multiple(list) => list.iter().any(|s| s == expected),
        }
    }
}

fn verify_pq_jwt_svid(
    token: &str,
    expected_audience: &str,
    expected_spiffe_id: &SpiffeId,
    bundle: &SpiffeTrustBundle,
    eval_unix: i64,
) -> Result<VerifiedSvidClaims, LateDecisionError> {
    if expected_audience.is_empty()
        || expected_audience.trim() != expected_audience
        || expected_audience.chars().any(char::is_control)
    {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-audience-invalid"));
    }
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty()) {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-format-invalid"));
    }
    let header_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[0].as_bytes())
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-header-base64-invalid"))?;
    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[1].as_bytes())
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-payload-base64-invalid"))?;
    let sig_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[2].as_bytes())
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-signature-base64-invalid"))?;

    let header: JwtHeader = serde_json::from_slice(&header_bytes)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-header-json-invalid"))?;
    if header.crit.is_some() {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-crit-unsupported"));
    }
    if let Some(typ) = header.typ.as_deref() {
        if typ != "JWT" && typ != "JOSE" {
            return Err(LateDecisionError::Spiffe("spiffe-jwt-typ-invalid"));
        }
    }
    if header.alg != JwtSvidAlgorithm::MlDsa65.as_str() {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-non-pq-alg-refused"));
    }
    let kid = header
        .kid
        .as_deref()
        .ok_or(LateDecisionError::Spiffe("spiffe-jwt-kid-missing"))?;
    if bundle.revoked_jwt_kids.iter().any(|k| k == kid) {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-kid-revoked"));
    }
    let jwk = bundle
        .jwt_signing_keys
        .iter()
        .find(|k| k.kid == kid)
        .ok_or(LateDecisionError::Spiffe("spiffe-jwt-kid-unknown"))?;
    let pq_vk = jwk.validate()?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    pq_vk
        .verify_raw(signing_input.as_bytes(), &sig_bytes)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-signature-invalid"))?;

    let claims: JwtClaims = serde_json::from_slice(&payload_bytes)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-payload-json-invalid"))?;
    let observed_spiffe = SpiffeId::parse(&claims.sub)
        .ok_or(LateDecisionError::Spiffe("spiffe-jwt-sub-invalid"))?;
    if &observed_spiffe != expected_spiffe_id {
        return Err(LateDecisionError::Spiffe("spiffe-id-mismatch"));
    }
    if !claims.aud.contains(expected_audience) {
        return Err(LateDecisionError::Spiffe("spiffe-jwt-audience-mismatch"));
    }
    if eval_unix >= claims.exp {
        return Err(LateDecisionError::Spiffe("spiffe-svid-expired"));
    }
    if let Some(nbf) = claims.nbf {
        if eval_unix < nbf {
            return Err(LateDecisionError::Spiffe("spiffe-svid-not-yet-valid"));
        }
    }
    if let Some(iat) = claims.iat {
        if eval_unix < iat {
            return Err(LateDecisionError::Spiffe("spiffe-svid-not-yet-valid"));
        }
    }
    let exp_dt = time::OffsetDateTime::from_unix_timestamp(claims.exp)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-exp-invalid"))?;
    let expires_at = exp_dt
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-jwt-exp-invalid"))?;

    Ok(VerifiedSvidClaims {
        spiffe_id: observed_spiffe.as_str().to_owned(),
        trust_domain: observed_spiffe.trust_domain().to_owned(),
        svid_kind: SvidKind::JwtSvid,
        bundle_version: bundle.bundle_version.clone(),
        svid_fingerprint_sha3_512: sha3_512_hex(token.as_bytes()),
        expires_at,
    })
}

fn map_spiffe_error_to_proposal_failure(err: LateDecisionError) -> ProposalAuthFailure {
    match err.code() {
        "spiffe-svid-expired" | "spiffe-svid-not-yet-valid" => ProposalAuthFailure::SvidExpired,
        "spiffe-x509-serial-revoked" | "spiffe-jwt-kid-revoked" => ProposalAuthFailure::SvidRevoked,
        "spiffe-trust-domain-unknown"
        | "spiffe-trust-domain-mismatch"
        | "spiffe-policy-trust-domain-denied" => ProposalAuthFailure::SvidTrustDomainUnknown,
        "spiffe-id-mismatch" => ProposalAuthFailure::SvidIdentityMismatch,
        _ => ProposalAuthFailure::SvidInvalid,
    }
}

fn is_valid_serial_hex(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---------------------------------------------------------------------------
// Strict, bounds-checked ASN.1 DER X.509 ML-DSA-65 parser (zero unsafe, zero panic)
// Refuses any non-ML-DSA-65 signatureAlgorithm or SubjectPublicKeyInfo OID.
// ---------------------------------------------------------------------------

struct ParsedPqX509Cert {
    tbs_der: Vec<u8>,
    signature_bytes: Vec<u8>,
    serial_hex: String,
    issuer_der: Vec<u8>,
    subject_der: Vec<u8>,
    not_before_unix: i64,
    not_after_unix: i64,
    not_after_rfc3339: String,
    public_key: PqVerifyingKey,
    is_ca: bool,
    uri_sans: Vec<String>,
}

const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13]; // 2.5.29.19
const OID_SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11]; // 2.5.29.17

fn read_der_tlv<'a>(input: &'a [u8]) -> Result<(u8, &'a [u8], &'a [u8], &'a [u8]), LateDecisionError> {
    if input.len() < 2 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-der-truncated"));
    }
    let tag = input[0];
    let first_len = input[1];
    let (len, header_len) = if first_len & 0x80 == 0 {
        (first_len as usize, 2usize)
    } else {
        let count = (first_len & 0x7f) as usize;
        if count == 0 || count > 4 || input.len() < 2 + count {
            return Err(LateDecisionError::Spiffe("spiffe-x509-der-length-invalid"));
        }
        let mut len = 0usize;
        for &b in &input[2..2 + count] {
            len = (len << 8) | (b as usize);
        }
        (len, 2 + count)
    };
    let end = header_len
        .checked_add(len)
        .ok_or(LateDecisionError::Spiffe("spiffe-x509-der-length-overflow"))?;
    if end > input.len() {
        return Err(LateDecisionError::Spiffe("spiffe-x509-der-truncated"));
    }
    Ok((tag, &input[header_len..end], &input[..end], &input[end..]))
}

fn verify_alg_id_is_ml_dsa_65(alg_seq: &[u8]) -> Result<(), LateDecisionError> {
    let (oid_tag, oid_bytes, _, rem) = read_der_tlv(alg_seq)?;
    if oid_tag != 0x06 || !rem.is_empty() {
        return Err(LateDecisionError::Spiffe("spiffe-x509-non-pq-algorithm-refused"));
    }
    if oid_bytes != OID_ML_DSA_65 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-non-pq-algorithm-refused"));
    }
    Ok(())
}

fn parse_pq_x509_cert(der: &[u8]) -> Result<ParsedPqX509Cert, LateDecisionError> {
    let (tag, cert_seq, _, rem) = read_der_tlv(der)?;
    if tag != 0x30 || !rem.is_empty() {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    let (tbs_tag, tbs_val, tbs_full, after_tbs) = read_der_tlv(cert_seq)?;
    if tbs_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    let (outer_alg_tag, outer_alg_val, _, after_alg) = read_der_tlv(after_tbs)?;
    if outer_alg_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    verify_alg_id_is_ml_dsa_65(outer_alg_val)?;

    let (sig_tag, sig_bits, _, sig_rem) = read_der_tlv(after_alg)?;
    if sig_tag != 0x03 || !sig_rem.is_empty() || sig_bits.is_empty() || sig_bits[0] != 0x00 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-signature-malformed"));
    }
    let signature_bytes = sig_bits[1..].to_vec();
    if signature_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
        return Err(LateDecisionError::Spiffe("spiffe-x509-non-pq-algorithm-refused"));
    }

    // Parse TBSCertificate
    let (next_tag, next_val, _, next_rem) = read_der_tlv(tbs_val)?;
    let (serial_bytes, after_serial) = if next_tag == 0xa0 {
        let (s_tag, s_val, _, s_rem) = read_der_tlv(next_rem)?;
        if s_tag != 0x02 || s_val.is_empty() {
            return Err(LateDecisionError::Spiffe("spiffe-x509-serial-malformed"));
        }
        (s_val, s_rem)
    } else if next_tag == 0x02 && !next_val.is_empty() {
        (next_val, next_rem)
    } else {
        return Err(LateDecisionError::Spiffe("spiffe-x509-serial-malformed"));
    };
    let trimmed_serial = match serial_bytes.iter().position(|&b| b != 0) {
        Some(idx) => &serial_bytes[idx..],
        None => &serial_bytes[serial_bytes.len() - 1..],
    };
    let mut serial_hex = String::with_capacity(trimmed_serial.len() * 2);
    for byte in trimmed_serial {
        use std::fmt::Write as _;
        let _ = write!(&mut serial_hex, "{byte:02x}");
    }

    let (tbs_alg_tag, tbs_alg_val, _, cur) = read_der_tlv(after_serial)?;
    if tbs_alg_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    verify_alg_id_is_ml_dsa_65(tbs_alg_val)?;

    let (iss_tag, _, issuer_full, cur) = read_der_tlv(cur)?;
    if iss_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    let (val_tag, validity_seq, _, cur) = read_der_tlv(cur)?;
    if val_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-validity-malformed"));
    }
    let (nb_tag, nb_bytes, _, val_rem) = read_der_tlv(validity_seq)?;
    let (na_tag, na_bytes, _, _) = read_der_tlv(val_rem)?;
    let (not_before_unix, _) = parse_x509_time_strict(nb_tag, nb_bytes)?;
    let (not_after_unix, not_after_rfc3339) = parse_x509_time_strict(na_tag, na_bytes)?;

    let (sub_tag, _, subject_full, cur) = read_der_tlv(cur)?;
    if sub_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-leaf-malformed"));
    }
    let (spki_tag, spki_val, _, mut cur) = read_der_tlv(cur)?;
    if spki_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-spki-malformed"));
    }
    let (spki_alg_tag, spki_alg_val, _, after_spki_alg) = read_der_tlv(spki_val)?;
    if spki_alg_tag != 0x30 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-spki-malformed"));
    }
    verify_alg_id_is_ml_dsa_65(spki_alg_val)?;
    let (pk_tag, pk_bits, _, pk_rem) = read_der_tlv(after_spki_alg)?;
    if pk_tag != 0x03 || !pk_rem.is_empty() || pk_bits.is_empty() || pk_bits[0] != 0x00 {
        return Err(LateDecisionError::Spiffe("spiffe-x509-spki-malformed"));
    }
    let public_key = PqVerifyingKey::from_bytes(&pk_bits[1..])?;

    let mut is_ca = false;
    let mut uri_sans = Vec::new();
    while !cur.is_empty() {
        let (field_tag, field_val, _, field_rem) = read_der_tlv(cur)?;
        cur = field_rem;
        if field_tag == 0xa3 {
            let (exts_tag, mut exts_cur, _, _) = read_der_tlv(field_val)?;
            if exts_tag != 0x30 {
                return Err(LateDecisionError::Spiffe("spiffe-x509-extensions-malformed"));
            }
            while !exts_cur.is_empty() {
                let (ext_tag, ext_val, _, ext_rem) = read_der_tlv(exts_cur)?;
                exts_cur = ext_rem;
                if ext_tag != 0x30 {
                    return Err(LateDecisionError::Spiffe("spiffe-x509-extensions-malformed"));
                }
                let (oid_tag, oid_bytes, _, after_oid) = read_der_tlv(ext_val)?;
                if oid_tag != 0x06 {
                    return Err(LateDecisionError::Spiffe("spiffe-x509-extensions-malformed"));
                }
                let (t2, v2, _, r2) = read_der_tlv(after_oid)?;
                let extn_value = if t2 == 0x01 {
                    let (t3, v3, _, _) = read_der_tlv(r2)?;
                    if t3 != 0x04 {
                        return Err(LateDecisionError::Spiffe("spiffe-x509-extensions-malformed"));
                    }
                    v3
                } else if t2 == 0x04 {
                    v2
                } else {
                    return Err(LateDecisionError::Spiffe("spiffe-x509-extensions-malformed"));
                };
                if oid_bytes == OID_BASIC_CONSTRAINTS {
                    let (bc_tag, bc_val, _, _) = read_der_tlv(extn_value)?;
                    if bc_tag != 0x30 {
                        return Err(LateDecisionError::Spiffe("spiffe-x509-bc-malformed"));
                    }
                    if !bc_val.is_empty() {
                        let (b_tag, b_val, _, _) = read_der_tlv(bc_val)?;
                        if b_tag == 0x01 && !b_val.is_empty() && b_val[0] != 0 {
                            is_ca = true;
                        }
                    }
                } else if oid_bytes == OID_SUBJECT_ALT_NAME {
                    let (san_tag, mut san_cur, _, _) = read_der_tlv(extn_value)?;
                    if san_tag != 0x30 {
                        return Err(LateDecisionError::Spiffe("spiffe-x509-san-malformed"));
                    }
                    while !san_cur.is_empty() {
                        let (gn_tag, gn_val, _, gn_rem) = read_der_tlv(san_cur)?;
                        san_cur = gn_rem;
                        if gn_tag == 0x86 {
                            let uri = std::str::from_utf8(gn_val).map_err(|_| {
                                LateDecisionError::Spiffe("spiffe-x509-uri-san-invalid")
                            })?;
                            uri_sans.push(uri.to_owned());
                        }
                    }
                }
            }
        }
    }

    Ok(ParsedPqX509Cert {
        tbs_der: tbs_full.to_vec(),
        signature_bytes,
        serial_hex,
        issuer_der: issuer_full.to_vec(),
        subject_der: subject_full.to_vec(),
        not_before_unix,
        not_after_unix,
        not_after_rfc3339,
        public_key,
        is_ca,
        uri_sans,
    })
}

fn parse_x509_time_strict(tag: u8, bytes: &[u8]) -> Result<(i64, String), LateDecisionError> {
    let raw = std::str::from_utf8(bytes)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-time-malformed"))?;
    let rfc3339 = match tag {
        0x17 => {
            if raw.len() != 13 || !raw.ends_with('Z') || !raw[..12].bytes().all(|b| b.is_ascii_digit()) {
                return Err(LateDecisionError::Spiffe("spiffe-x509-time-malformed"));
            }
            let yy: u16 = raw[0..2]
                .parse()
                .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-time-malformed"))?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            format!(
                "{year:04}-{}-{}T{}:{}:{}Z",
                &raw[2..4],
                &raw[4..6],
                &raw[6..8],
                &raw[8..10],
                &raw[10..12]
            )
        }
        0x18 => {
            if raw.len() != 15 || !raw.ends_with('Z') || !raw[..14].bytes().all(|b| b.is_ascii_digit()) {
                return Err(LateDecisionError::Spiffe("spiffe-x509-time-malformed"));
            }
            format!(
                "{}-{}-{}T{}:{}:{}Z",
                &raw[0..4],
                &raw[4..6],
                &raw[6..8],
                &raw[8..10],
                &raw[10..12],
                &raw[12..14]
            )
        }
        _ => return Err(LateDecisionError::Spiffe("spiffe-x509-time-malformed")),
    };
    let dt = swarm_wire_json::go_rfc3339::parse(&rfc3339)
        .map_err(|_| LateDecisionError::Spiffe("spiffe-x509-time-malformed"))?;
    Ok((dt.unix_timestamp(), rfc3339))
}
