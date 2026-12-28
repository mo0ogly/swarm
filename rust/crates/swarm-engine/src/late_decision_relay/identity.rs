//! Local cryptographic identity and domain-separated signing for late-decision
//! proposals, deputy evidence reads, deputy handover receipts, and mandate
//! revocation orders (`SWARM-APEX-HAMADA-R1` lot A1 and `P1-08-Hamada-R4`).
//!
//! # Security boundary (Swarm Rust strict post-quantum mandate, 28 Dec 2026)
//! - **Strict post-quantum only — zero pre-quantum, zero hybrid**: every local
//!   identity key and signature uses `ML-DSA-65` (FIPS 204, 1952-byte public key,
//!   3309-byte signature). Classical (`Ed25519` 32 B / 64 B) and hybrid
//!   (`ed25519+ml-dsa-65` 1984 B / 3373 B) keys and signatures are explicitly
//!   refused with zero side effects.
//! - A content digest (`SHA3-512`) identifies bytes only; it establishes neither
//!   authorship nor authority.
//! - A verified `ML-DSA-65` signature under a pinned local public key
//!   authenticates authorship of those bytes only; it confers no business right
//!   to close a scope, revoke a mandate, or read handover evidence.

use ml_dsa::{KeyInit as _, Keypair as _, MlDsa65};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_512};
use std::collections::BTreeMap;
use swarm_identity_contract::Principal;

use super::LateDecisionError;

/// Fixed authentication scheme identifier for strict post-quantum local
/// `ML-DSA-65` (FIPS 204) identities (zero Ed25519, zero hybrid).
pub const AUTH_SCHEME_LOCAL_PQ: &str = "local-ml-dsa-65-strict";

/// Exact `ML-DSA-65` (FIPS 204) public key length in bytes.
pub const ML_DSA_65_PUBLIC_KEY_BYTES: usize = 1952;

/// Exact `ML-DSA-65` (FIPS 204) signature length in bytes.
pub const ML_DSA_65_SIGNATURE_BYTES: usize = 3309;

/// Refused classical `Ed25519` public key length in bytes (protocol invariant
/// for explicit pre-quantum downgrade rejection, zero `ed25519` dependency).
const REFUSED_CLASSICAL_ED25519_PUBLIC_BYTES: usize = 32;

/// Refused hybrid `ed25519+ml-dsa-65` public key length in bytes (`32 + 1952`).
const REFUSED_HYBRID_ED25519_ML_DSA_65_PUBLIC_BYTES: usize = 1984;

/// Refused classical `Ed25519` signature length in bytes.
const REFUSED_CLASSICAL_ED25519_SIGNATURE_BYTES: usize = 64;

/// Refused hybrid `ed25519+ml-dsa-65` signature length in bytes (`64 + 3309`).
const REFUSED_HYBRID_ED25519_ML_DSA_65_SIGNATURE_BYTES: usize = 3373;

/// Strict post-quantum `ML-DSA-65` (FIPS 204) signing key shared by both local
/// (`A1`/`R4`) and federated (`LD11` SPIFFE) Hamada workflows.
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
    ///
    /// Errors: returns [`LateDecisionError::Spiffe`] (`spiffe-pq-signing-failed`)
    /// if the underlying FIPS 204 signer rejects the input.
    pub fn sign(&self, domain: &[u8], message: &[u8]) -> Result<Vec<u8>, LateDecisionError> {
        let mut bytes = Vec::with_capacity(domain.len() + message.len());
        bytes.extend_from_slice(domain);
        bytes.extend_from_slice(message);
        self.sign_raw(&bytes)
    }

    /// Sign raw `bytes` using deterministic `ML-DSA-65` (for X.509 TBS / JWS input).
    ///
    /// Errors: returns [`LateDecisionError::Spiffe`] (`spiffe-pq-signing-failed`)
    /// if the underlying FIPS 204 signer fails.
    pub fn sign_raw(&self, bytes: &[u8]) -> Result<Vec<u8>, LateDecisionError> {
        let sig = ml_dsa::signature::Signer::try_sign(&self.inner, bytes)
            .map_err(|_| LateDecisionError::Spiffe("spiffe-pq-signing-failed"))?;
        Ok(sig.encode().to_vec())
    }
}

/// Strict post-quantum `ML-DSA-65` (FIPS 204) public verifying key.
///
/// Refuses classical (`Ed25519` 32 B) and hybrid (`ed25519+ml-dsa-65` 1984 B)
/// key encodings explicitly without any classical dependency or fallback.
#[derive(Clone, Debug, PartialEq)]
pub struct PqVerifyingKey {
    inner: ml_dsa::VerifyingKey<MlDsa65>,
}

impl PqVerifyingKey {
    /// Decode an exact 1952-byte `ML-DSA-65` public key.
    ///
    /// Errors: returns [`LateDecisionError::Spiffe`] with code
    /// `spiffe-pq-hybrid-or-classical-refused` on classical (`32 B`) or hybrid
    /// (`1984 B`) keys, or `spiffe-pq-key-invalid` on any other length or
    /// malformed FIPS 204 encoding. Local wire wrappers remap these codes to
    /// [`LateDecisionError::Signature`] / [`LateDecisionError::InvalidInput`].
    pub fn from_bytes(raw: &[u8]) -> Result<Self, LateDecisionError> {
        if raw.len() == REFUSED_CLASSICAL_ED25519_PUBLIC_BYTES
            || raw.len() == REFUSED_HYBRID_ED25519_ML_DSA_65_PUBLIC_BYTES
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
    ///
    /// Errors: returns [`LateDecisionError::Spiffe`] with code
    /// `spiffe-pq-hybrid-or-classical-refused` on classical (`64 B`) or hybrid
    /// (`3373 B`) signatures, `spiffe-pq-signature-malformed` on any other
    /// length/encoding error, or `spiffe-pq-signature-invalid` on cryptographic
    /// verification failure. Local wrappers remap these codes to
    /// [`LateDecisionError::Signature`].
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
    ///
    /// Errors: returns [`LateDecisionError::Spiffe`] with code
    /// `spiffe-pq-hybrid-or-classical-refused`, `spiffe-pq-signature-malformed`,
    /// or `spiffe-pq-signature-invalid`.
    pub fn verify_raw(&self, bytes: &[u8], sig_bytes: &[u8]) -> Result<(), LateDecisionError> {
        if sig_bytes.len() == REFUSED_CLASSICAL_ED25519_SIGNATURE_BYTES
            || sig_bytes.len() == REFUSED_HYBRID_ED25519_ML_DSA_65_SIGNATURE_BYTES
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

fn is_refused_legacy_key_len(len: usize) -> bool {
    len == REFUSED_CLASSICAL_ED25519_PUBLIC_BYTES
        || len == REFUSED_HYBRID_ED25519_ML_DSA_65_PUBLIC_BYTES
}

fn is_refused_legacy_sig_len(len: usize) -> bool {
    len == REFUSED_CLASSICAL_ED25519_SIGNATURE_BYTES
        || len == REFUSED_HYBRID_ED25519_ML_DSA_65_SIGNATURE_BYTES
}

/// Protocol schema version for signed decision proposal envelopes.
/// This is a wire-format invariant, not an operator policy.
pub const PROPOSAL_ENVELOPE_SCHEMA_VERSION: u32 = 1;

/// Cryptographic digest length in lowercase hexadecimal characters for SHA3-512.
pub const SHA3_512_HEX_LEN: usize = 128;

/// Local issuer URI mandated by `swarm_identity_contract::Principal` for local principals.
pub const LOCAL_PRINCIPAL_ISSUER: &str = "urn:swarm:local";

/// Fixed domain separator for signed late-decision proposals.
pub const PROPOSAL_SIGNATURE_DOMAIN: &[u8] = b"swarm-hamada-proposal-v1\0";

/// Fixed domain separator for signed deputy evidence read requests.
pub const READ_REQUEST_SIGNATURE_DOMAIN: &[u8] = b"swarm-hamada-read-v1\0";

/// Fixed domain separator for signed deputy handover receipts.
pub const RECEIPT_SIGNATURE_DOMAIN: &[u8] = b"swarm-hamada-receipt-v1\0";

/// Protocol schema version for signed revocation order envelopes (`P1-08-Hamada-R4`).
/// This is a wire-format invariant, not an operator policy.
pub const REVOCATION_ORDER_SCHEMA_VERSION: u32 = 1;

/// Fixed domain separator for signed revocation orders (`P1-08-Hamada-R4`).
pub const REVOCATION_ORDER_SIGNATURE_DOMAIN: &[u8] = b"swarm-hamada-revocation-v1\0";

/// Compute the lowercase hexadecimal SHA3-512 digest of complete `bytes`.
///
/// Pure function with no IO or authority. The resulting digest identifies bytes
/// only and never proves authorship, freshness, or permission.
pub fn sha3_512_hex(bytes: &[u8]) -> String {
    let digest = Sha3_512::digest(bytes);
    let mut out = String::with_capacity(SHA3_512_HEX_LEN);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Validate that `raw` is an exact lowercase 128-hex-character SHA3-512 digest.
///
/// Pure syntactic check; establishes no content provenance or authenticity.
pub fn is_valid_sha3_512_hex(raw: &str) -> bool {
    raw.len() == SHA3_512_HEX_LEN
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A pinned local identity pairing a validated `swarm_identity_contract::Principal`
/// (`principal_kind == "local"`) with its strict post-quantum `ML-DSA-65`
/// ([`PqVerifyingKey`]) public verifying key.
///
/// Holding a `LocalPrincipalIdentity` authenticates signatures only; it never
/// grants scope closure, revocation, or evidence read rights by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalPrincipalIdentity {
    principal: Principal,
    verifying_key: PqVerifyingKey,
}

impl LocalPrincipalIdentity {
    /// Construct a validated local identity pinned to a strict `ML-DSA-65` [`PqVerifyingKey`].
    ///
    /// Preconditions: `principal_id` must satisfy `swarm_identity_contract::name`.
    /// Errors: returns [`LateDecisionError::InvalidInput`] if `principal_id` is invalid.
    /// Limits: pure in-memory binding; performs no OS account or SPIFFE lookup.
    pub fn new(
        principal_id: impl Into<String>,
        verifying_key: PqVerifyingKey,
    ) -> Result<Self, LateDecisionError> {
        let id = principal_id.into();
        let principal = Principal {
            id: id.clone(),
            kind: "local".into(),
            issuer: LOCAL_PRINCIPAL_ISSUER.into(),
            subject: id,
        };
        if !principal.valid() {
            return Err(LateDecisionError::InvalidInput("local-principal-invalid"));
        }
        Ok(Self {
            principal,
            verifying_key,
        })
    }

    /// Return the validated local principal descriptor.
    pub fn principal(&self) -> &Principal {
        &self.principal
    }

    /// Return the pinned strict post-quantum `ML-DSA-65` verifying key.
    pub fn verifying_key(&self) -> &PqVerifyingKey {
        &self.verifying_key
    }
}

/// Caller-supplied registry of pinned local identities.
///
/// Registration is explicit and refuses duplicate IDs with conflicting keys so
/// callers cannot silently overwrite a pinned principal key.
#[derive(Clone, Debug, Default)]
pub struct LocalIdentityRegistry {
    principals: BTreeMap<String, LocalPrincipalIdentity>,
}

impl LocalIdentityRegistry {
    /// Create an empty local identity registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pin a local principal and its strict `ML-DSA-65` verifying key in the registry.
    ///
    /// Idempotent when the exact same principal and key are re-registered.
    /// Errors: returns [`LateDecisionError::InvalidInput`] if the same `principal_id`
    /// is already registered with a different verifying key.
    pub fn register(
        &mut self,
        identity: LocalPrincipalIdentity,
    ) -> Result<(), LateDecisionError> {
        let id = identity.principal.id.clone();
        if let Some(existing) = self.principals.get(&id) {
            if existing != &identity {
                return Err(LateDecisionError::InvalidInput(
                    "local-principal-key-conflict",
                ));
            }
            return Ok(());
        }
        self.principals.insert(id, identity);
        Ok(())
    }

    /// Look up a pinned local identity by `principal_id`.
    pub fn get(&self, principal_id: &str) -> Option<&LocalPrincipalIdentity> {
        self.principals.get(principal_id)
    }
}

/// Action requested by a signed decision proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalAction {
    /// Request closure of the target scope.
    CloseScope,
    /// Record an explicit non-closing observation only.
    Observe,
}

impl ProposalAction {
    /// Stable lowercase identifier for SQLite storage and canonical encoding.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CloseScope => "close_scope",
            Self::Observe => "observe",
        }
    }
}

/// Canonical decision proposal envelope binding author, identifier, scope,
/// mandate generation, state revision, action, evidence digest, and expiration.
///
/// Unknown JSON fields are rejected (`deny_unknown_fields`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionProposalEnvelope {
    /// Wire schema version (must equal [`PROPOSAL_ENVELOPE_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Stable caller-chosen proposal identifier used for replay and conflict detection.
    pub proposal_id: String,
    /// Work identifier owning the scope.
    pub work_id: String,
    /// Target scope identifier.
    pub scope_id: String,
    /// Declared local principal ID claiming authorship; verified against pinned key.
    pub author_principal_id: String,
    /// Mandate generation under which the proposal was authored.
    pub generation: i64,
    /// Scope state revision under which the proposal was authored.
    pub scope_revision: i64,
    /// Requested action (`close_scope` or `observe`).
    pub action: ProposalAction,
    /// Lowercase SHA3-512 hex digest of the attached evidence piece bytes.
    pub evidence_digest: String,
    /// Strict RFC 3339 expiration instant; `evaluated_at >= expires_at` is refused.
    pub expires_at: String,
    /// Non-empty human/operator justification for the proposal.
    pub reason: String,
}

impl DecisionProposalEnvelope {
    /// Validate structural invariants of the envelope without checking signatures,
    /// clock freshness, or mandate authority.
    ///
    /// Errors: returns [`LateDecisionError::InvalidInput`] on schema mismatch,
    /// invalid identifiers, non-positive generation/revision, malformed SHA3-512
    /// digest, or empty `reason`, and [`LateDecisionError::Timestamp`] on
    /// invalid RFC 3339 `expires_at`.
    pub fn validate_structure(&self) -> Result<(), LateDecisionError> {
        if self.schema_version != PROPOSAL_ENVELOPE_SCHEMA_VERSION {
            return Err(LateDecisionError::InvalidInput("proposal-schema-invalid"));
        }
        if !swarm_identity_contract::name(self.proposal_id.as_bytes())
            || !swarm_identity_contract::name(self.work_id.as_bytes())
            || !swarm_identity_contract::name(self.scope_id.as_bytes())
            || !swarm_identity_contract::name(self.author_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("proposal-identity-invalid"));
        }
        if self.generation <= 0 || self.scope_revision <= 0 {
            return Err(LateDecisionError::InvalidInput(
                "proposal-generation-or-revision-invalid",
            ));
        }
        if !is_valid_sha3_512_hex(&self.evidence_digest) {
            return Err(LateDecisionError::InvalidInput(
                "proposal-evidence-digest-invalid",
            ));
        }
        swarm_wire_json::go_rfc3339::parse(&self.expires_at)
            .map_err(|e| LateDecisionError::Timestamp("proposal-expires-at-invalid", e))?;
        if !crate::text::nonempty(&self.reason) {
            return Err(LateDecisionError::InvalidInput("proposal-reason-empty"));
        }
        Ok(())
    }

    /// Encode the envelope deterministically into canonical JSON bytes for signing.
    ///
    /// Errors: returns [`LateDecisionError::Encode`] if serialization fails.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, LateDecisionError> {
        serde_json::to_vec(self)
            .map_err(|e| LateDecisionError::Encode("proposal-envelope-encode", e))
    }
}

/// Signed decision proposal pairing a [`DecisionProposalEnvelope`] with a
/// mandatory strict post-quantum `ML-DSA-65` (FIPS 204) signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedDecisionProposal {
    /// Complete proposal metadata.
    pub envelope: DecisionProposalEnvelope,
    /// Exact 3309-byte `ML-DSA-65` signature bytes ([`ML_DSA_65_SIGNATURE_BYTES`]).
    pub signature_bytes: Vec<u8>,
}

impl SignedDecisionProposal {
    /// Validate and sign `envelope` with `signing_key` under [`PROPOSAL_SIGNATURE_DOMAIN`].
    ///
    /// Preconditions: `envelope` must pass [`DecisionProposalEnvelope::validate_structure`].
    /// Errors: returns [`LateDecisionError::InvalidInput`], [`LateDecisionError::Timestamp`],
    /// [`LateDecisionError::Encode`], or [`LateDecisionError::Signature`].
    pub fn sign(
        envelope: DecisionProposalEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key
            .sign(PROPOSAL_SIGNATURE_DOMAIN, &canonical)
            .map_err(|_| LateDecisionError::Signature("proposal-sign-failed"))?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }

    /// Compute a canonical SHA3-512 request fingerprint binding the envelope,
    /// signature bytes, and attached evidence bytes together.
    ///
    /// Used by the store to distinguish an identical replay from a modified
    /// payload reusing the same `proposal_id`. Never establishes authorship.
    pub fn canonical_request_digest(
        &self,
        evidence_bytes: &[u8],
    ) -> Result<String, LateDecisionError> {
        let canonical_envelope = self.envelope.canonical_bytes()?;
        let mut hasher = Sha3_512::new();
        hasher.update(b"swarm-hamada-request-v1\0");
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

    /// Verify both the attached evidence digest and the strict `ML-DSA-65`
    /// signature against `registry`.
    ///
    /// Classical (`Ed25519` 64 B) and hybrid (`ed25519+ml-dsa-65` 3373 B)
    /// signatures are explicitly refused with
    /// [`ProposalAuthFailure::PreQuantumOrHybridRefused`].
    ///
    /// Returns the verified local principal ID on success. A successful return
    /// proves **content integrity and authorship only**; it establishes neither
    /// freshness nor current scope authority.
    pub fn verify_content_and_signature(
        &self,
        evidence_bytes: &[u8],
        registry: &LocalIdentityRegistry,
    ) -> Result<VerifiedAuthorship, ProposalAuthFailure> {
        let observed_digest = sha3_512_hex(evidence_bytes);
        if observed_digest != self.envelope.evidence_digest {
            return Err(ProposalAuthFailure::EvidenceDigestMismatch);
        }
        if is_refused_legacy_sig_len(self.signature_bytes.len()) {
            return Err(ProposalAuthFailure::PreQuantumOrHybridRefused);
        }
        let Some(identity) = registry.get(&self.envelope.author_principal_id) else {
            return Err(ProposalAuthFailure::UnknownPrincipal);
        };
        let Ok(canonical) = self.envelope.canonical_bytes() else {
            return Err(ProposalAuthFailure::SignatureInvalid);
        };
        if identity
            .verifying_key()
            .verify(PROPOSAL_SIGNATURE_DOMAIN, &canonical, &self.signature_bytes)
            .is_err()
        {
            return Err(ProposalAuthFailure::SignatureInvalid);
        }
        Ok(VerifiedAuthorship {
            principal_id: identity.principal.id.clone(),
            evidence_digest: observed_digest,
        })
    }
}

/// Cryptographic proof of authorship and evidence-digest match only.
///
/// Deliberately carries no closure or read authorization; callers must check
/// freshness and the persisted current mandate separately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedAuthorship {
    /// Verified local principal ID from the pinned registry.
    pub principal_id: String,
    /// Verified SHA3-512 hex digest matching the attached evidence bytes.
    pub evidence_digest: String,
}

/// Typed failure of cryptographic authorship or content-digest verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalAuthFailure {
    /// Attached evidence bytes do not match `envelope.evidence_digest`.
    EvidenceDigestMismatch,
    /// Classical (`Ed25519`) or hybrid (`ed25519+ml-dsa-65`) signature refused
    /// under the strict post-quantum (`ML-DSA-65`) mandate.
    PreQuantumOrHybridRefused,
    /// Declared `author_principal_id` is not pinned in the local identity registry.
    UnknownPrincipal,
    /// Strict `ML-DSA-65` signature is missing, malformed, or invalid.
    SignatureInvalid,
    /// Presented SPIFFE SVID failed structural or cryptographic validation.
    SvidInvalid,
    /// Presented SPIFFE SVID is expired or not yet valid at `evaluated_at`.
    SvidExpired,
    /// Presented SPIFFE SVID (or its signing key) is explicitly revoked.
    SvidRevoked,
    /// Trust domain of the bound SPIFFE ID has no registered trust bundle.
    SvidTrustDomainUnknown,
    /// Verified SPIFFE ID in the SVID does not match the bound principal's SPIFFE ID.
    SvidIdentityMismatch,
}

/// Canonical payload signed by a caller requesting authorized read access to a
/// preserved evidence piece (`HAMADA-A3`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceReadEnvelope {
    /// Logical identifier of the preserved evidence piece.
    pub piece_id: String,
    /// Work identifier owning the scope.
    pub work_id: String,
    /// Scope identifier owning the piece.
    pub scope_id: String,
    /// Local principal ID requesting read access.
    pub reader_principal_id: String,
    /// RFC 3339 timestamp of the read request.
    pub requested_at: String,
}

impl EvidenceReadEnvelope {
    /// Validate structural invariants of the read request envelope.
    pub fn validate_structure(&self) -> Result<(), LateDecisionError> {
        if !swarm_identity_contract::name(self.piece_id.as_bytes())
            || !swarm_identity_contract::name(self.work_id.as_bytes())
            || !swarm_identity_contract::name(self.scope_id.as_bytes())
            || !swarm_identity_contract::name(self.reader_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("read-request-identity-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(&self.requested_at)
            .map_err(|e| LateDecisionError::Timestamp("read-request-timestamp-invalid", e))?;
        Ok(())
    }

    /// Encode canonically for signing/verification.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, LateDecisionError> {
        serde_json::to_vec(self)
            .map_err(|e| LateDecisionError::Encode("read-request-encode", e))
    }
}

/// Signed request for reading a preserved evidence piece (`HAMADA-A3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedReadRequest {
    /// Complete read request metadata.
    pub envelope: EvidenceReadEnvelope,
    /// Exact 3309-byte strict `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl SignedReadRequest {
    /// Validate and sign `envelope` under [`READ_REQUEST_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: EvidenceReadEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key
            .sign(READ_REQUEST_SIGNATURE_DOMAIN, &canonical)
            .map_err(|_| LateDecisionError::Signature("read-request-sign-failed"))?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }

    /// Verify the reader's pinned strict `ML-DSA-65` signature against `registry`.
    ///
    /// Refuses classical (`Ed25519`) and hybrid (`ed25519+ml-dsa-65`) signatures
    /// explicitly with `local-pq-hybrid-or-classical-refused`.
    /// Proves reader identity only; scope authorization is enforced separately
    /// by the store against the current persisted mandate.
    pub fn verify_identity(
        &self,
        registry: &LocalIdentityRegistry,
    ) -> Result<String, LateDecisionError> {
        self.envelope.validate_structure()?;
        if is_refused_legacy_sig_len(self.signature_bytes.len()) {
            return Err(LateDecisionError::Signature(
                "local-pq-hybrid-or-classical-refused",
            ));
        }
        let identity = registry
            .get(&self.envelope.reader_principal_id)
            .ok_or(LateDecisionError::UnauthorizedReader("reader-principal-unknown"))?;
        if self.signature_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
            return Err(LateDecisionError::Signature(
                "read-request-signature-malformed",
            ));
        }
        let canonical = self.envelope.canonical_bytes()?;
        identity
            .verifying_key()
            .verify(READ_REQUEST_SIGNATURE_DOMAIN, &canonical, &self.signature_bytes)
            .map_err(|_| LateDecisionError::Signature("read-request-signature-invalid"))?;
        Ok(identity.principal.id.clone())
    }
}

/// Canonical receipt payload signed by the authorized deputy upon effective
/// reception of a handed-over evidence piece (`HAMADA-A3`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeputyReceiptEnvelope {
    /// Stable receipt identifier chosen by the deputy or its inbox.
    pub receipt_id: String,
    /// Logical identifier of the preserved evidence piece received.
    pub piece_id: String,
    /// Work identifier owning the scope.
    pub work_id: String,
    /// Scope identifier owning the piece.
    pub scope_id: String,
    /// Post-relay mandate generation under which the deputy received the piece.
    pub relay_generation: i64,
    /// Verified SHA3-512 hex digest of the received evidence bytes.
    pub evidence_digest: String,
    /// Local principal ID of the deputy issuing the receipt.
    pub deputy_principal_id: String,
    /// Strict RFC 3339 timestamp of verified deputy reception.
    pub received_at: String,
}

impl DeputyReceiptEnvelope {
    /// Validate structural invariants of the deputy receipt envelope.
    pub fn validate_structure(&self) -> Result<(), LateDecisionError> {
        if !swarm_identity_contract::name(self.receipt_id.as_bytes())
            || !swarm_identity_contract::name(self.piece_id.as_bytes())
            || !swarm_identity_contract::name(self.work_id.as_bytes())
            || !swarm_identity_contract::name(self.scope_id.as_bytes())
            || !swarm_identity_contract::name(self.deputy_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("receipt-identity-invalid"));
        }
        if self.relay_generation <= 0 {
            return Err(LateDecisionError::InvalidInput("receipt-generation-invalid"));
        }
        if !is_valid_sha3_512_hex(&self.evidence_digest) {
            return Err(LateDecisionError::InvalidInput("receipt-digest-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(&self.received_at)
            .map_err(|e| LateDecisionError::Timestamp("receipt-received-at-invalid", e))?;
        Ok(())
    }

    /// Encode canonically for signing/verification.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, LateDecisionError> {
        serde_json::to_vec(self)
            .map_err(|e| LateDecisionError::Encode("receipt-envelope-encode", e))
    }
}

/// Signed deputy handover receipt proving effective reception by a pinned local
/// deputy identity (`HAMADA-A3`). Distinct from any internal engine acknowledgement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedDeputyReceipt {
    /// Complete receipt metadata.
    pub envelope: DeputyReceiptEnvelope,
    /// Exact 3309-byte strict `ML-DSA-65` signature bytes.
    pub signature_bytes: Vec<u8>,
}

impl SignedDeputyReceipt {
    /// Validate and sign `envelope` with the deputy's strict `ML-DSA-65` key
    /// under [`RECEIPT_SIGNATURE_DOMAIN`].
    pub fn sign(
        envelope: DeputyReceiptEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key
            .sign(RECEIPT_SIGNATURE_DOMAIN, &canonical)
            .map_err(|_| LateDecisionError::Signature("receipt-sign-failed"))?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }

    /// Verify the deputy's pinned strict `ML-DSA-65` signature against `registry`.
    ///
    /// Refuses classical (`Ed25519`) and hybrid (`ed25519+ml-dsa-65`) signatures
    /// explicitly with `local-pq-hybrid-or-classical-refused`.
    /// Proves cryptographic authorship of the receipt only; binding to the
    /// exact piece, digest, generation, and current deputy authority is checked
    /// by the store.
    pub fn verify_identity(
        &self,
        registry: &LocalIdentityRegistry,
    ) -> Result<String, LateDecisionError> {
        self.envelope.validate_structure()?;
        if is_refused_legacy_sig_len(self.signature_bytes.len()) {
            return Err(LateDecisionError::Signature(
                "local-pq-hybrid-or-classical-refused",
            ));
        }
        let identity = registry
            .get(&self.envelope.deputy_principal_id)
            .ok_or(LateDecisionError::InvalidReceipt("receipt-deputy-unknown"))?;
        if self.signature_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
            return Err(LateDecisionError::Signature("receipt-signature-malformed"));
        }
        let canonical = self.envelope.canonical_bytes()?;
        identity
            .verifying_key()
            .verify(RECEIPT_SIGNATURE_DOMAIN, &canonical, &self.signature_bytes)
            .map_err(|_| LateDecisionError::Signature("receipt-signature-invalid"))?;
        Ok(identity.principal.id.clone())
    }
}

/// Canonical payload of an authority-issued mandate revocation and relay order
/// (`P1-08-Hamada-R4`).
///
/// Binds `order_id`, target `(work_id, scope_id)`, issuing authority principal,
/// explicit `policy_version`, `expected_current_generation`, designated deputy,
/// reader set, and issuance timestamp. No hidden timeout or default policy
/// version exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevocationOrderEnvelope {
    /// Wire schema version (must equal [`REVOCATION_ORDER_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Stable revocation order identifier used for idempotent duplicate vs conflict detection.
    pub order_id: String,
    /// Target work identifier.
    pub work_id: String,
    /// Target scope identifier within `work_id`.
    pub scope_id: String,
    /// Local principal ID of the authority issuing this revocation order.
    pub authority_principal_id: String,
    /// Explicit policy version under which this revocation order was evaluated.
    /// Must satisfy `swarm_identity_contract::name` (ASCII `[A-Za-z0-9_-]`,
    /// 1..=100 bytes, e.g. `"policy-v1"`).
    pub policy_version: String,
    /// Expected active mandate generation prior to applying this revocation order.
    pub expected_current_generation: i64,
    /// Local principal ID of the deputy receiving the relayed mandate.
    pub deputy_principal_id: String,
    /// Whether the deputy holds scope-closure authority on the new generation.
    pub deputy_can_close: bool,
    /// Optional additional read-only principals authorized to inspect handover
    /// evidence for the new generation (never granted closure or receipt signing).
    pub extra_authorized_readers: Vec<String>,
    /// Strict RFC 3339 issuance timestamp of the revocation order.
    pub issued_at: String,
}

impl RevocationOrderEnvelope {
    /// Validate structural invariants of the revocation order envelope without
    /// checking signatures, scope state, or revocation authority grants.
    ///
    /// Errors: returns [`LateDecisionError::InvalidInput`] on schema mismatch,
    /// invalid identifiers (including `policy_version`, which must satisfy
    /// `swarm_identity_contract::name`, ASCII `[A-Za-z0-9_-]`, 1..=100 bytes),
    /// non-positive `expected_current_generation`, or
    /// duplicate reader entries, and [`LateDecisionError::Timestamp`] on
    /// invalid RFC 3339 `issued_at`.
    pub fn validate_structure(&self) -> Result<(), LateDecisionError> {
        if self.schema_version != REVOCATION_ORDER_SCHEMA_VERSION {
            return Err(LateDecisionError::InvalidInput(
                "revocation-schema-version-invalid",
            ));
        }
        if !swarm_identity_contract::name(self.order_id.as_bytes())
            || !swarm_identity_contract::name(self.work_id.as_bytes())
            || !swarm_identity_contract::name(self.scope_id.as_bytes())
            || !swarm_identity_contract::name(self.authority_principal_id.as_bytes())
            || !swarm_identity_contract::name(self.policy_version.as_bytes())
            || !swarm_identity_contract::name(self.deputy_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput(
                "revocation-identity-invalid",
            ));
        }
        if self.expected_current_generation <= 0 {
            return Err(LateDecisionError::InvalidInput(
                "revocation-generation-invalid",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for reader in &self.extra_authorized_readers {
            if !swarm_identity_contract::name(reader.as_bytes()) {
                return Err(LateDecisionError::InvalidInput("revocation-reader-invalid"));
            }
            if !seen.insert(reader.as_str()) {
                return Err(LateDecisionError::InvalidInput(
                    "revocation-reader-duplicate",
                ));
            }
        }
        swarm_wire_json::go_rfc3339::parse(&self.issued_at)
            .map_err(|e| LateDecisionError::Timestamp("revocation-issued-at-invalid", e))?;
        Ok(())
    }

    /// Encode the revocation order envelope canonically into deterministic JSON bytes.
    ///
    /// Errors: returns [`LateDecisionError::Encode`] if serialization fails.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, LateDecisionError> {
        serde_json::to_vec(self)
            .map_err(|e| LateDecisionError::Encode("revocation-envelope-encode", e))
    }

    /// Compute the domain-separated SHA3-512 digest of the canonical envelope.
    ///
    /// Used by the store to distinguish an identical duplicate delivery from a
    /// policy-version or payload conflict under the same `order_id`. Never
    /// proves authorship or authority on its own.
    pub fn canonical_envelope_digest(&self) -> Result<String, LateDecisionError> {
        let canonical = self.canonical_bytes()?;
        let mut hasher = Sha3_512::new();
        hasher.update(b"swarm-hamada-revocation-envelope-v1\0");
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
}

/// Signed mandate revocation order pairing a [`RevocationOrderEnvelope`] with a
/// pinned local strict post-quantum `ML-DSA-65` signature (`P1-08-Hamada-R4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRevocationOrder {
    /// Complete revocation order payload.
    pub envelope: RevocationOrderEnvelope,
    /// Exact 3309-byte strict `ML-DSA-65` signature bytes ([`ML_DSA_65_SIGNATURE_BYTES`]).
    pub signature_bytes: Vec<u8>,
}

impl SignedRevocationOrder {
    /// Validate and sign `envelope` with `signing_key` under
    /// [`REVOCATION_ORDER_SIGNATURE_DOMAIN`].
    ///
    /// Preconditions: `envelope` must pass [`RevocationOrderEnvelope::validate_structure`].
    /// Errors: returns [`LateDecisionError::InvalidInput`], [`LateDecisionError::Timestamp`],
    /// [`LateDecisionError::Encode`], or [`LateDecisionError::Signature`].
    pub fn sign(
        envelope: RevocationOrderEnvelope,
        signing_key: &PqSigningKey,
    ) -> Result<Self, LateDecisionError> {
        envelope.validate_structure()?;
        let canonical = envelope.canonical_bytes()?;
        let signature_bytes = signing_key
            .sign(REVOCATION_ORDER_SIGNATURE_DOMAIN, &canonical)
            .map_err(|_| LateDecisionError::Signature("revocation-sign-failed"))?;
        Ok(Self {
            envelope,
            signature_bytes,
        })
    }

    /// Verify the issuer's pinned strict `ML-DSA-65` signature against `registry`.
    ///
    /// Refuses classical (`Ed25519`) and hybrid (`ed25519+ml-dsa-65`) signatures
    /// explicitly with `local-pq-hybrid-or-classical-refused`.
    /// Proves cryptographic authorship of the order only; scope-level revocation
    /// authority is checked separately by [`super::LateDecisionRelayStore::apply_revocation_order`].
    /// Errors: returns [`LateDecisionError::UnauthorizedRevocation`] if the issuer
    /// is not pinned in `registry`, or [`LateDecisionError::Signature`] if the
    /// signature is classical/hybrid, malformed, or invalid.
    pub fn verify_identity(
        &self,
        registry: &LocalIdentityRegistry,
    ) -> Result<String, LateDecisionError> {
        self.envelope.validate_structure()?;
        if is_refused_legacy_sig_len(self.signature_bytes.len()) {
            return Err(LateDecisionError::Signature(
                "local-pq-hybrid-or-classical-refused",
            ));
        }
        let identity = registry
            .get(&self.envelope.authority_principal_id)
            .ok_or(LateDecisionError::UnauthorizedRevocation(
                "revocation-authority-unknown",
            ))?;
        if self.signature_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
            return Err(LateDecisionError::Signature(
                "revocation-signature-malformed",
            ));
        }
        let canonical = self.envelope.canonical_bytes()?;
        identity
            .verifying_key()
            .verify(
                REVOCATION_ORDER_SIGNATURE_DOMAIN,
                &canonical,
                &self.signature_bytes,
            )
            .map_err(|_| LateDecisionError::Signature("revocation-signature-invalid"))?;
        Ok(identity.principal.id.clone())
    }
}

/// Wire JSON representation of a pinned local principal public key
/// (strict `ML-DSA-65`, 1952 bytes, standard base64, zero private key material).
///
/// Used by CLI and HTTP surfaces to construct a [`LocalIdentityRegistry`]
/// without exposing or accepting private signing keys. Classical (`Ed25519`)
/// and hybrid (`ed25519+ml-dsa-65`) keys are explicitly refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedPrincipalKeyWire {
    /// Local principal identifier (`swarm_identity_contract::name`).
    pub principal_id: String,
    /// Standard base64 encoding of [`PqVerifyingKey::to_bytes`] (1952 bytes).
    pub verifying_key_base64: String,
}

impl PinnedPrincipalKeyWire {
    /// Encode an existing [`LocalPrincipalIdentity`] for wire transport.
    pub fn from_identity(identity: &LocalPrincipalIdentity) -> Self {
        use base64::Engine as _;
        Self {
            principal_id: identity.principal.id.clone(),
            verifying_key_base64: base64::engine::general_purpose::STANDARD
                .encode(identity.verifying_key().to_bytes()),
        }
    }

    /// Decode and validate a pinned local strict `ML-DSA-65` public key.
    ///
    /// Errors: [`LateDecisionError::InvalidInput`] on invalid base64 or principal
    /// name; [`LateDecisionError::Signature`] with
    /// `local-pq-hybrid-or-classical-refused` on classical/hybrid keys or
    /// `identity-key-invalid` on any other malformed key bytes.
    pub fn to_identity(&self) -> Result<LocalPrincipalIdentity, LateDecisionError> {
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(self.verifying_key_base64.as_bytes())
            .map_err(|_| LateDecisionError::InvalidInput("identity-key-base64-invalid"))?;
        if is_refused_legacy_key_len(raw.len()) {
            return Err(LateDecisionError::Signature(
                "local-pq-hybrid-or-classical-refused",
            ));
        }
        let key = PqVerifyingKey::from_bytes(&raw)
            .map_err(|_| LateDecisionError::Signature("identity-key-invalid"))?;
        LocalPrincipalIdentity::new(&self.principal_id, key)
    }
}

/// Wire JSON representation of a [`SignedRevocationOrder`] (`P1-08-Hamada-R4`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedRevocationOrderWire {
    /// Complete signed revocation order envelope.
    pub envelope: RevocationOrderEnvelope,
    /// Standard base64 encoding of the strict `ML-DSA-65` signature bytes (3309 bytes).
    pub signature_base64: String,
}

impl SignedRevocationOrderWire {
    /// Encode a [`SignedRevocationOrder`] into its JSON wire representation.
    pub fn from_signed(order: &SignedRevocationOrder) -> Self {
        use base64::Engine as _;
        Self {
            envelope: order.envelope.clone(),
            signature_base64: base64::engine::general_purpose::STANDARD
                .encode(&order.signature_bytes),
        }
    }

    /// Decode and structurally validate a wire revocation order before signature
    /// verification.
    ///
    /// Errors: [`LateDecisionError::Signature`] (`local-pq-hybrid-or-classical-refused`)
    /// on classical/hybrid signature lengths; [`LateDecisionError::InvalidInput`]
    /// or [`LateDecisionError::Timestamp`] on malformed base64, other invalid
    /// signature byte lengths, or invalid envelope fields.
    pub fn to_signed(&self) -> Result<SignedRevocationOrder, LateDecisionError> {
        use base64::Engine as _;
        self.envelope.validate_structure()?;
        let signature_bytes = base64::engine::general_purpose::STANDARD
            .decode(self.signature_base64.as_bytes())
            .map_err(|_| LateDecisionError::InvalidInput("revocation-signature-base64-invalid"))?;
        if is_refused_legacy_sig_len(signature_bytes.len()) {
            return Err(LateDecisionError::Signature(
                "local-pq-hybrid-or-classical-refused",
            ));
        }
        if signature_bytes.len() != ML_DSA_65_SIGNATURE_BYTES {
            return Err(LateDecisionError::InvalidInput(
                "revocation-signature-length-invalid",
            ));
        }
        Ok(SignedRevocationOrder {
            envelope: self.envelope.clone(),
            signature_bytes,
        })
    }
}

/// Build a [`LocalIdentityRegistry`] from explicit wire public keys.
///
/// Refuses conflicting duplicate principal IDs (re-registering the exact same
/// `principal_id` with identical verifying key bytes is idempotent), malformed
/// base64, classical/hybrid keys, or invalid `ML-DSA-65` verifying keys. Passing
/// an empty slice yields an empty registry (which will refuse any unknown
/// principal on signature verification).
pub fn build_registry_from_wire(
    keys: &[PinnedPrincipalKeyWire],
) -> Result<LocalIdentityRegistry, LateDecisionError> {
    let mut registry = LocalIdentityRegistry::new();
    for item in keys {
        registry.register(item.to_identity()?)?;
    }
    Ok(registry)
}
