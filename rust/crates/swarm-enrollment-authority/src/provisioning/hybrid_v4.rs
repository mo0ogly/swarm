//! Closed v5 hybrid provisioning producer, service-only handoff artifact and
//! staging declaration rebaser. Strictly separate from classical v3
//! (`provisioning::prepare` / `ServiceArtifact`): no classical personal fallback,
//! no file/journal/service/account creation and no PRE-02 operational approval.
use super::{encode_request, project, validate, Error, Request};
use crate::personal;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt, path::Path};
use subtle::ConstantTimeEq;
use swarm_enrollment_bootstrap::{
    self as bootstrap, ControlDocument, EnrollmentParentDeclaration, HybridAuthenticatedDocument,
    HybridHead, HybridPersonalDeclaration,
};
use swarm_enrollment_config::{AuthorityPin, Pins};
use swarm_enrollment_state::{self as state, current, Head};
use swarm_hybrid_signature::{SigningKey as HybridSigningKey, ED25519_PUBLIC_BYTES};
use swarm_identity_contract::{digest, text};
use swarm_wire_json as wire;
use zeroize::Zeroizing;

/// Closed operator-private package header for v5 hybrid provisioning.
/// Four raw 32-byte secrets (business seed for both components, personal Ed25519 seed,
/// personal ML-DSA-65 seed, installation proof) followed by canonical `HybridRequest`.
const PRIVATE_HEADER: &[u8] = b"swarm-initial-provisioning-v5\n";
const PRIVATE_SECRET_BYTES: usize = 4 * 32;

/// Closed service-only handoff header for v5 hybrid provisioning.
/// Contains ONLY the two 32-byte hybrid personal seeds plus length-prefixed
/// `[v5_declaration, business_initial, personal_initial]`. Never exports the
/// operator business key or installation proof.
const SERVICE_HEADER: &[u8] = b"swarm-service-handoff-v5\n";
const SERVICE_SEED_BYTES: usize = 2 * 32;

/// Explicit operator decision for v5 hybrid provisioning. Extends the validated
/// v1 `Request` with independently pinned enrollment-parent metadata and an
/// independently pinned detached C07 hybrid issuer key (never generated here).
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HybridRequest {
    pub schema_version: i64,
    pub base: Request,
    pub enrollment_parent_public_key: String,
    pub enrollment_parent_project_context_digest: String,
    pub enrollment_grant_id: String,
    pub enrollment_grant_generation: i64,
    pub enrollment_parent_expected_head: Head,
    pub issuer_public_key: String,
}

impl fmt::Debug for HybridRequest {
    /// Keep private operator paths, keys, subjects and rights out of logs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridInitialProvisioningRequest { <private> }")
    }
}

/// Validate a closed v5 provisioning request before any entropy draw or signing.
/// Returns the validated hybrid issuer pin and complete enrollment-parent key.
fn validate_hybrid_request(
    r: &HybridRequest,
) -> Result<(AuthorityPin, [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES]), Error> {
    validate(&r.base)?;
    if r.schema_version != 2
        || !digest(r.enrollment_parent_project_context_digest.as_bytes())
        || r.enrollment_parent_project_context_digest == r.base.grant.project_digest
        || r.enrollment_parent_project_context_digest == r.base.personal_project_context_digest
        || !text(r.enrollment_grant_id.as_bytes())
        || r.enrollment_grant_id.trim().is_empty()
        || r.enrollment_grant_id.trim() != r.enrollment_grant_id
        || r.enrollment_grant_generation <= 0
        || !r.enrollment_parent_expected_head.valid()
        || r.enrollment_parent_expected_head.sequence <= 0
        || r.enrollment_grant_generation > r.enrollment_parent_expected_head.sequence
    {
        return Err(Error::Request);
    }
    // Validate canonical Ed25519 + ML-DSA-65 enrollment parent public key.
    let parent_pins = Pins {
        installation_digest: r.base.installation_digest.clone(),
        public_key: r.enrollment_parent_public_key.clone(),
        principal: r.base.grant.principal.clone(),
    };
    parent_pins
        .validate_paired()
        .map_err(|e| Error::Declaration(bootstrap::Error::Binding(e)))?;
    let parent_ed: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES] = URL_SAFE_NO_PAD
        .decode(&r.enrollment_parent_public_key)
        .map_err(|_| Error::Request)?
        .try_into()
        .map_err(|_| Error::Request)?;

    // Validate full Ed25519+ML-DSA-65 detached approval issuer pin and reject Ed25519 overlap.
    let issuer_pin = AuthorityPin::parse(&r.issuer_public_key)
        .map_err(|e| Error::Declaration(bootstrap::Error::HybridPin(e)))?;
    let i_bytes = issuer_pin.public_bytes();
    let (i_ed, i_ml) = i_bytes.split_at(ED25519_PUBLIC_BYTES);
    if i_ed == &parent_ed[..ED25519_PUBLIC_BYTES] || i_ml == &parent_ed[ED25519_PUBLIC_BYTES..] {
        return Err(Error::Request);
    }
    Ok((issuer_pin, parent_ed))
}

/// Canonically encode a validated `HybridRequest`.
pub fn encode_hybrid_request(r: &HybridRequest) -> Result<Vec<u8>, Error> {
    validate_hybrid_request(r)?;
    encode_request(&r.base)?;
    wire::encode(r).map_err(Error::Frame)
}

/// Strictly decode canonical `HybridRequest` bytes, refusing unknown, missing,
/// duplicate or non-canonical representations.
pub fn decode_hybrid_request(raw: &[u8]) -> Result<HybridRequest, Error> {
    let r: HybridRequest = wire::decode(raw).map_err(Error::Frame)?;
    if encode_hybrid_request(&r)? != raw {
        return Err(Error::Request);
    }
    Ok(r)
}

/// Owned initial operator-private material for v5 hybrid provisioning.
/// Non-Clone and non-Serialize; dropping zeroizes all seed and proof buffers.
/// Never place this operator package in agent or personal-service storage.
pub struct PreparedHybrid {
    request: HybridRequest,
    business_key: HybridSigningKey,
    business_seed: Zeroizing<[u8; 32]>,
    personal_ed_seed: Zeroizing<[u8; 32]>,
    personal_ml_seed: Zeroizing<[u8; 32]>,
    personal_authority: current::Authority,
    proof: Zeroizing<[u8; 32]>,
    business_initial: Vec<u8>,
    personal_initial: Vec<u8>,
    personal_initial_head: current::Head,
}

impl fmt::Debug for PreparedHybrid {
    /// Never print seeds, proof, verifiers, keys or private request fields.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridInitialProvisioningMaterial { <private> }")
    }
}

/// Validate `request`, draw 128 bytes of OS entropy once without retry or
/// fallback, and build deterministic v5 business + hybrid personal proposals.
pub fn prepare_hybrid(request: &HybridRequest) -> Result<PreparedHybrid, Error> {
    prepare_hybrid_with_entropy(request, |bytes| {
        getrandom::fill(bytes).map_err(Error::Entropy)
    })
}

/// Internal injectable byte source solely for in-module refusal witnesses.
fn prepare_hybrid_with_entropy(
    request: &HybridRequest,
    entropy: impl FnOnce(&mut [u8]) -> Result<(), Error>,
) -> Result<PreparedHybrid, Error> {
    validate_hybrid_request(request)?;
    let mut raw = Zeroizing::new([0u8; PRIVATE_SECRET_BYTES]);
    entropy(raw.as_mut_slice())?;
    from_material(request, &raw)
}

/// Deterministically reconstruct v5 material from validated request + 128-byte
/// protected secret buffer. No IO, entropy or head discovery.
fn from_material(
    request: &HybridRequest,
    raw: &[u8; PRIVATE_SECRET_BYTES],
) -> Result<PreparedHybrid, Error> {
    let (issuer_pin, parent_ed) = validate_hybrid_request(request)?;
    let biz_seed: &[u8; 32] = raw[0..32].try_into().map_err(|_| Error::Request)?;
    let mut personal_ed_seed = Zeroizing::new([0u8; 32]);
    let mut personal_ml_seed = Zeroizing::new([0u8; 32]);
    let mut proof = Zeroizing::new([0u8; 32]);
    personal_ed_seed.copy_from_slice(&raw[32..64]);
    personal_ml_seed.copy_from_slice(&raw[64..96]);
    proof.copy_from_slice(&raw[96..128]);

    // Refuse identical seed halves or reuse of the business seed.
    if *personal_ed_seed == *personal_ml_seed
        || *personal_ed_seed == *biz_seed
        || *personal_ml_seed == *biz_seed
    {
        return Err(Error::Request);
    }

    let business_key = HybridSigningKey::from_legacy_ed25519_seed(biz_seed);
    let biz_ed = business_key.verifying_key().to_bytes();
    let (be, bm) = biz_ed.split_at(ED25519_PUBLIC_BYTES);
    let (pe, pm) = parent_ed.split_at(ED25519_PUBLIC_BYTES);
    if be == pe || bm == pm {
        return Err(Error::Request);
    }

    let personal_hybrid_key = HybridSigningKey::from_seeds(&personal_ed_seed, &personal_ml_seed);
    let personal_pub_b64 =
        URL_SAFE_NO_PAD.encode(personal_hybrid_key.verifying_key().to_bytes());
    let personal_pin = AuthorityPin::parse(&personal_pub_b64)
        .map_err(|e| Error::Declaration(bootstrap::Error::HybridPin(e)))?;

    // Require neither Ed25519 nor ML-DSA-65 half of personal or issuer key to collide with
    // each other, the business key, or the enrollment-parent key.
    let p_bytes = personal_pin.public_bytes();
    let i_bytes = issuer_pin.public_bytes();
    let (p_ed, p_ml) = p_bytes.split_at(ED25519_PUBLIC_BYTES);
    let (i_ed, i_ml) = i_bytes.split_at(ED25519_PUBLIC_BYTES);
    if p_ed == i_ed
        || p_ml == i_ml
        || p_ed == be
        || p_ml == bm
        || i_ed == be
        || i_ml == bm
        || p_ed == pe
        || p_ml == pm
        || i_ed == pe
        || i_ml == pm
    {
        return Err(Error::Request);
    }

    let personal_authority = current::Authority::new(&personal_pin)
        .map_err(|e| Error::Personal(personal::Error::State(state::Error::CurrentWire(e))))?;

    let business_initial = crate::sign_enrollment_paired(
        &business_key,
        project(&request.base.grant.project_digest)?,
        &Head::default(),
        &request.base.grant,
    )
    .map_err(Error::Authority)?;

    let bootstrap_record = personal::Bootstrap {
        schema_version: 1,
        installation_digest: request.base.installation_digest.clone(),
        principal: request.base.grant.principal.clone(),
        generation: request.base.personal_generation,
        parameters: request.base.parameters,
        proof_commitment: personal::commitment(&request.base.installation_digest, &proof)
            .map_err(Error::Personal)?,
    };
    let bootstrap_bytes =
        personal::encode_bootstrap(&bootstrap_record).map_err(Error::Personal)?;
    let personal_project = project(&request.base.personal_project_context_digest)?;
    let genesis = current::Head::genesis();
    let personal_initial = current::sign_change(
        &personal_hybrid_key,
        &personal_authority,
        personal_project,
        &genesis,
        "enroll",
        personal::BOOTSTRAP_ID,
        &bootstrap_bytes,
    )
    .map_err(|e| Error::Personal(personal::Error::State(state::Error::CurrentWire(e))))?;
    let personal_initial_head = current::verify_change(
        &personal_initial,
        &personal_authority,
        personal_project,
        &genesis,
    )
    .map_err(|e| Error::Personal(personal::Error::State(state::Error::CurrentWire(e))))?
    .next_head();

    let prepared = PreparedHybrid {
        request: request.clone(),
        business_key,
        business_seed: Zeroizing::new(*biz_seed),
        personal_ed_seed,
        personal_ml_seed,
        personal_authority,
        proof,
        business_initial,
        personal_initial,
        personal_initial_head,
    };
    prepared.declaration()?;
    Ok(prepared)
}

/// SHA-256 hex digest of exact signed v1 business frame bytes.
fn sha256_hex(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

impl PreparedHybrid {
    /// Borrow the validated operator `HybridRequest`.
    pub fn request(&self) -> &HybridRequest {
        &self.request
    }

    /// Borrow the signed v1 initial business enrollment frame.
    pub fn business_initial(&self) -> &[u8] {
        &self.business_initial
    }

    /// Borrow the signed v2 hybrid initial personal bootstrap frame.
    pub fn personal_initial(&self) -> &[u8] {
        &self.personal_initial
    }

    /// Borrow the computed v2 SHA3-512 initial bootstrap head H0.
    pub fn personal_initial_head(&self) -> &current::Head {
        &self.personal_initial_head
    }

    /// Build the canonical v5 `HybridAuthenticatedDocument` with the closed
    /// six-root layout under `request.base.root_directory`. Pure: no IO.
    pub fn declaration(&self) -> Result<HybridAuthenticatedDocument, Error> {
        let r = &self.request;
        let b = &r.base;
        let path = |p: &str| format!("{}/{}", b.root_directory, p);
        let d = HybridAuthenticatedDocument {
            schema_version: 5,
            control: ControlDocument {
                schema_version: 2,
                installation: bootstrap::Document {
                    schema_version: 1,
                    pins: Pins {
                        installation_digest: b.installation_digest.clone(),
                        public_key: URL_SAFE_NO_PAD
                            .encode(self.business_key.verifying_key().to_bytes()),
                        principal: b.grant.principal.clone(),
                    },
                    service_uid: b.service_uid,
                    controller_uid: b.controller_uid,
                    configuration_directory: path("configuration"),
                    witness_directory: path("configuration-witness"),
                },
                journal_path: path("business/journal.sqlite"),
                project_context_digest: b.grant.project_digest.clone(),
                authority_head: Head {
                    sequence: 1,
                    digest: sha256_hex(&self.business_initial),
                },
                enrollment_id: b.grant.enrollment_id.clone(),
                generation: 1,
                scope: b.grant.scope.clone(),
                trust_configuration_revision: b.grant.trust_revision,
            },
            enrollment_parent: EnrollmentParentDeclaration {
                authority_public_key: r.enrollment_parent_public_key.clone(),
                project_context_digest: r.enrollment_parent_project_context_digest.clone(),
                journal_path: path("enrollment-parent/journal.sqlite"),
                grant_id: r.enrollment_grant_id.clone(),
                grant_generation: r.enrollment_grant_generation,
                expected_head: r.enrollment_parent_expected_head.clone(),
            },
            personal: HybridPersonalDeclaration {
                authority_public_key: URL_SAFE_NO_PAD
                    .encode(self.personal_authority.public_bytes()),
                issuer_public_key: r.issuer_public_key.clone(),
                project_context_digest: b.personal_project_context_digest.clone(),
                journal_path: path("personal/journal.sqlite"),
                checkpoint_directory: path("personal-witness"),
                generation: b.personal_generation,
                bootstrap_head: HybridHead {
                    sequence: self.personal_initial_head.sequence(),
                    digest: self.personal_initial_head.digest().into(),
                },
            },
        };
        bootstrap::encode_hybrid_authenticated(&d).map_err(Error::Declaration)?;
        Ok(d)
    }

    /// Encode the operator-private package (including business key and proof).
    /// Never place this package in personal-service storage.
    pub fn encode_private(&self) -> Result<Zeroizing<Vec<u8>>, Error> {
        let request = encode_hybrid_request(&self.request)?;
        let size = PRIVATE_HEADER
            .len()
            .checked_add(PRIVATE_SECRET_BYTES)
            .and_then(|n| n.checked_add(request.len()))
            .ok_or(Error::Request)?;
        let mut raw = Zeroizing::new(Vec::new());
        raw.try_reserve_exact(size).map_err(Error::Allocation)?;
        raw.extend_from_slice(PRIVATE_HEADER);
        let business = Zeroizing::new(*self.business_seed);
        raw.extend_from_slice(&*business);
        raw.extend_from_slice(&*self.personal_ed_seed);
        raw.extend_from_slice(&*self.personal_ml_seed);
        raw.extend_from_slice(&*self.proof);
        raw.extend_from_slice(&request);
        Ok(raw)
    }

    /// Decode an operator-private v5 package with exact framing and canonical
    /// `HybridRequest`. Caller must independently pin and protect these bytes.
    pub fn decode_private(raw: &[u8]) -> Result<Self, Error> {
        let offset = PRIVATE_HEADER.len() + PRIVATE_SECRET_BYTES;
        if raw.len() <= offset || !raw.starts_with(PRIVATE_HEADER) {
            return Err(Error::Request);
        }
        let request = decode_hybrid_request(&raw[offset..])?;
        let mut secrets = Zeroizing::new([0u8; PRIVATE_SECRET_BYTES]);
        secrets.copy_from_slice(&raw[PRIVATE_HEADER.len()..offset]);
        from_material(&request, &secrets)
    }
}

/// Rebase ONLY the six protected storage paths of a validated v5 declaration
/// onto `stage_root` for prepublication staging. Keys, digests, projects,
/// grants, generations, UIDs and heads remain byte-for-byte identical.
pub fn stage_declaration(
    doc: &HybridAuthenticatedDocument,
    stage_root: &Path,
) -> Result<HybridAuthenticatedDocument, Error> {
    canonical_root(doc)?;
    let root = stage_root.to_str().ok_or(Error::Request)?;
    let p = |sub: &str| format!("{root}/{sub}");
    let mut staged = doc.clone();
    staged.control.installation.configuration_directory = p("configuration");
    staged.control.installation.witness_directory = p("configuration-witness");
    staged.control.journal_path = p("business/journal.sqlite");
    staged.enrollment_parent.journal_path = p("enrollment-parent/journal.sqlite");
    staged.personal.journal_path = p("personal/journal.sqlite");
    staged.personal.checkpoint_directory = p("personal-witness");
    bootstrap::encode_hybrid_authenticated(&staged).map_err(Error::Declaration)?;
    Ok(staged)
}

/// Verify the six canonical child paths of a v5 declaration and return its root.
fn canonical_root(doc: &HybridAuthenticatedDocument) -> Result<String, Error> {
    bootstrap::encode_hybrid_authenticated(doc).map_err(Error::Declaration)?;
    let c = &doc.control;
    let inst = &c.installation;
    let root = Path::new(&inst.configuration_directory)
        .parent()
        .and_then(Path::to_str)
        .filter(|p| !p.is_empty() && *p != "/")
        .ok_or(Error::Request)?;
    let child = |n: &str| format!("{root}/{n}");
    if inst.configuration_directory != child("configuration")
        || inst.witness_directory != child("configuration-witness")
        || c.journal_path != child("business/journal.sqlite")
        || doc.enrollment_parent.journal_path != child("enrollment-parent/journal.sqlite")
        || doc.personal.journal_path != child("personal/journal.sqlite")
        || doc.personal.checkpoint_directory != child("personal-witness")
    {
        return Err(Error::Request);
    }
    Ok(root.into())
}

/// Service-only v5 handoff artifact. Contains ONLY the two 32-byte hybrid
/// personal seeds, the canonical v5 declaration and the two initial frames.
/// Never carries the operator business signing key or installation proof.
pub struct HybridServiceArtifact {
    root_directory: String,
    personal_ed_seed: Zeroizing<[u8; 32]>,
    personal_ml_seed: Zeroizing<[u8; 32]>,
    document: HybridAuthenticatedDocument,
    business_initial: Vec<u8>,
    personal_initial: Vec<u8>,
}

impl fmt::Debug for HybridServiceArtifact {
    /// Never disclose seeds, keys, paths or initial frames in diagnostics.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridServiceArtifact { <private> }")
    }
}

/// Borrow one checked range without usize overflow.
fn take<'a>(raw: &'a [u8], offset: &mut usize, len: usize) -> Result<&'a [u8], Error> {
    let end = offset.checked_add(len).ok_or(Error::Request)?;
    let slice = raw.get(*offset..end).ok_or(Error::Request)?;
    *offset = end;
    Ok(slice)
}

/// Read one u64BE-prefixed byte frame.
fn take_piece<'a>(raw: &'a [u8], offset: &mut usize) -> Result<&'a [u8], Error> {
    let len_bytes = take(raw, offset, 8)?;
    let len = u64::from_be_bytes(len_bytes.try_into().map_err(|_| Error::Request)?);
    let len = usize::try_from(len).map_err(|_| Error::Request)?;
    take(raw, offset, len)
}

/// Verify that the two seeds, v5 declaration and two initial frames agree
/// cryptographically (full hybrid public key, v1 business SHA-256 head and v2
/// hybrid SHA3-512 personal bootstrap head).
fn verify_service_binding(
    ed_seed: &[u8; 32],
    ml_seed: &[u8; 32],
    doc: &HybridAuthenticatedDocument,
    business_initial: &[u8],
    personal_initial: &[u8],
) -> Result<String, Error> {
    let root = canonical_root(doc)?;
    if ed_seed == ml_seed || business_initial.is_empty() || personal_initial.is_empty() {
        return Err(Error::Request);
    }
    let key = HybridSigningKey::from_seeds(ed_seed, ml_seed);
    let pub_b64 = URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes());
    if pub_b64 != doc.personal.authority_public_key
        || doc.control.generation != 1
        || doc.control.authority_head.sequence != 1
        || doc.control.authority_head.digest != sha256_hex(business_initial)
    {
        return Err(Error::Request);
    }
    let pin = AuthorityPin::parse(&doc.personal.authority_public_key)
        .map_err(|e| Error::Declaration(bootstrap::Error::HybridPin(e)))?;
    let authority = current::Authority::new(&pin)
        .map_err(|e| Error::Personal(personal::Error::State(state::Error::CurrentWire(e))))?;
    let personal_project = project(&doc.personal.project_context_digest)?;
    let verified = current::verify_change(
        personal_initial,
        &authority,
        personal_project,
        &current::Head::genesis(),
    )
    .map_err(|e| Error::Personal(personal::Error::State(state::Error::CurrentWire(e))))?;
    if verified.operation() != "enroll" || verified.id() != personal::BOOTSTRAP_ID {
        return Err(Error::Request);
    }
    let bootstrap = personal::decode_bootstrap(verified.body()).map_err(Error::Personal)?;
    if bootstrap.installation_digest != doc.control.installation.pins.installation_digest
        || bootstrap.principal != doc.control.installation.pins.principal
        || bootstrap.generation != doc.personal.generation
    {
        return Err(Error::Request);
    }
    let expected_h0 = doc
        .personal
        .bootstrap_head
        .to_current_head()
        .map_err(Error::Declaration)?;
    if verified.next_head() != expected_h0 {
        return Err(Error::Request);
    }
    Ok(root)
}

impl HybridServiceArtifact {
    /// Project only service-bound material from `PreparedHybrid`, omitting the
    /// operator business signing key and installation proof.
    pub fn from_prepared(prepared: &PreparedHybrid) -> Result<Self, Error> {
        let document = prepared.declaration()?;
        let root_directory = verify_service_binding(
            &prepared.personal_ed_seed,
            &prepared.personal_ml_seed,
            &document,
            &prepared.business_initial,
            &prepared.personal_initial,
        )?;
        Ok(Self {
            root_directory,
            personal_ed_seed: prepared.personal_ed_seed.clone(),
            personal_ml_seed: prepared.personal_ml_seed.clone(),
            document,
            business_initial: prepared.business_initial.clone(),
            personal_initial: prepared.personal_initial.clone(),
        })
    }

    /// Borrow the canonical root directory bound into this artifact.
    pub fn root_directory(&self) -> &str {
        &self.root_directory
    }

    /// Borrow the validated v5 `HybridAuthenticatedDocument`.
    pub fn document(&self) -> &HybridAuthenticatedDocument {
        &self.document
    }

    /// Borrow the signed v1 initial business frame.
    pub fn business_initial(&self) -> &[u8] {
        &self.business_initial
    }

    /// Borrow the signed v2 hybrid initial personal bootstrap frame.
    pub fn personal_initial(&self) -> &[u8] {
        &self.personal_initial
    }

    /// Borrow the 32-byte Ed25519 half seed for protected startup provisioning.
    pub fn personal_ed_seed(&self) -> &[u8; 32] {
        &self.personal_ed_seed
    }

    /// Borrow the 32-byte ML-DSA-65 half seed for protected startup provisioning.
    pub fn personal_ml_seed(&self) -> &[u8; 32] {
        &self.personal_ml_seed
    }

    /// Compute the canonical SHA-256 hex pin of the encoded service-only handoff
    /// without exposing private seed bytes outside the temporary zeroizing buffer.
    pub fn pin(&self) -> Result<String, Error> {
        let raw = self.encode_private()?;
        Ok(sha256_hex(&raw))
    }

    /// Encode the closed service-only handoff frame into one zeroizing buffer.
    pub fn encode_private(&self) -> Result<Zeroizing<Vec<u8>>, Error> {
        let doc_bytes =
            bootstrap::encode_hybrid_authenticated(&self.document).map_err(Error::Declaration)?;
        let pieces = [
            doc_bytes.as_slice(),
            self.business_initial.as_slice(),
            self.personal_initial.as_slice(),
        ];
        let mut size = SERVICE_HEADER
            .len()
            .checked_add(SERVICE_SEED_BYTES)
            .ok_or(Error::Request)?;
        for piece in pieces {
            size = size
                .checked_add(8)
                .and_then(|n| n.checked_add(piece.len()))
                .ok_or(Error::Request)?;
        }
        let mut raw = Zeroizing::new(Vec::new());
        raw.try_reserve_exact(size).map_err(Error::Allocation)?;
        raw.extend_from_slice(SERVICE_HEADER);
        raw.extend_from_slice(&*self.personal_ed_seed);
        raw.extend_from_slice(&*self.personal_ml_seed);
        for piece in pieces {
            let len = u64::try_from(piece.len()).map_err(|_| Error::Request)?;
            raw.extend_from_slice(&len.to_be_bytes());
            raw.extend_from_slice(piece);
        }
        Ok(raw)
    }

    /// Decode ONLY under an independently supplied canonical SHA-256 pin before
    /// parsing any byte. Verifies header, two distinct seeds, canonical v5
    /// declaration, full hybrid public key, business SHA-256 head, personal
    /// hybrid v2 signature/SHA3-512 head and exact EOF.
    pub fn decode_private(raw: &[u8], expected_pin: &str) -> Result<Self, Error> {
        if !digest(expected_pin.as_bytes())
            || !bool::from(sha256_hex(raw).as_bytes().ct_eq(expected_pin.as_bytes()))
        {
            return Err(Error::Declaration(bootstrap::Error::Pin));
        }
        if !raw.starts_with(SERVICE_HEADER) {
            return Err(Error::Request);
        }
        let mut offset = SERVICE_HEADER.len();
        let mut personal_ed_seed = Zeroizing::new([0u8; 32]);
        let mut personal_ml_seed = Zeroizing::new([0u8; 32]);
        personal_ed_seed.copy_from_slice(take(raw, &mut offset, 32)?);
        personal_ml_seed.copy_from_slice(take(raw, &mut offset, 32)?);
        let doc_bytes = take_piece(raw, &mut offset)?;
        let business_initial = take_piece(raw, &mut offset)?.to_vec();
        let personal_initial = take_piece(raw, &mut offset)?.to_vec();
        if offset != raw.len() {
            return Err(Error::Request);
        }
        let document =
            bootstrap::decode_hybrid_authenticated(doc_bytes).map_err(Error::Declaration)?;
        let root_directory = verify_service_binding(
            &personal_ed_seed,
            &personal_ml_seed,
            &document,
            &business_initial,
            &personal_initial,
        )?;
        Ok(Self {
            root_directory,
            personal_ed_seed,
            personal_ml_seed,
            document,
            business_initial,
            personal_initial,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authenticated_startup::hybrid::declaration::load_hybrid_startup;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};
    use swarm_enrollment_config::AuthorityPinError;

    fn write_0600(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn mkdir_0700(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        p
    }

    fn valid_request(uid: u32) -> HybridRequest {
        let parent_key =
            swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x71u8; 32]);
        let issuer_key = HybridSigningKey::from_seeds(&[0x81u8; 32], &[0x82u8; 32]);
        let mut base: Request = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/paea_provisioning_request.json"
        ))
        .unwrap();
        base.root_directory = "/var/lib/swarm-hybrid-v5".into();
        base.service_uid = uid;
        base.controller_uid = uid.saturating_add(1);
        HybridRequest {
            schema_version: 2,
            base,
            enrollment_parent_public_key: URL_SAFE_NO_PAD
                .encode(parent_key.verifying_key().to_bytes()),
            enrollment_parent_project_context_digest: "2".repeat(64),
            enrollment_grant_id: "enroll-grant-1".into(),
            enrollment_grant_generation: 1,
            enrollment_parent_expected_head: Head {
                sequence: 1,
                digest: "c".repeat(64),
            },
            issuer_public_key: URL_SAFE_NO_PAD.encode(issuer_key.verifying_key().to_bytes()),
        }
    }

    #[test]
    fn v5_provisioning_produces_verified_service_artifact_stages_and_loads_into_hybrid_startup() {
        let uid = rustix::process::geteuid().as_raw();
        let req = valid_request(uid);

        // 1. Valid control: prepare with real OS entropy, roundtrip private package & service artifact.
        let prepared = prepare_hybrid(&req).unwrap();
        let doc = prepared.declaration().unwrap();
        assert_eq!(doc.schema_version, 5);
        assert_eq!(doc.personal.bootstrap_head.sequence, 1);
        assert_eq!(doc.personal.bootstrap_head.digest.len(), 128);
        assert!(!format!("{req:?}").contains("synthetic-human"));
        assert!(!format!("{prepared:?}").contains("swarm-hybrid-v5"));

        let private_bytes = prepared.encode_private().unwrap();
        let reopened_private = PreparedHybrid::decode_private(&private_bytes).unwrap();
        assert_eq!(reopened_private.declaration().unwrap(), doc);
        assert_eq!(reopened_private.personal_initial(), prepared.personal_initial());

        let artifact = HybridServiceArtifact::from_prepared(&prepared).unwrap();
        assert!(!format!("{artifact:?}").contains("swarm-hybrid-v5"));
        let service_bytes = artifact.encode_private().unwrap();
        let service_pin = sha256_hex(&service_bytes);
        // Operator business key and installation proof must NEVER appear in service handoff.
        let biz_seed = *prepared.business_seed;
        assert!(!service_bytes.windows(32).any(|w| w == biz_seed));
        assert!(!service_bytes.windows(32).any(|w| w == *prepared.proof));

        let decoded_artifact =
            HybridServiceArtifact::decode_private(&service_bytes, &service_pin).unwrap();
        assert_eq!(decoded_artifact.document(), &doc);
        assert_eq!(
            decoded_artifact.root_directory(),
            "/var/lib/swarm-hybrid-v5"
        );

        // 2. Stage v5 declaration to a real 0700 tree and load via load_hybrid_startup!
        let tmp = tempfile::tempdir().unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let stage_root = mkdir_0700(tmp.path(), "stage");
        let decl_dir = mkdir_0700(tmp.path(), "decl");
        let seed_dir = mkdir_0700(tmp.path(), "seeds");

        let _cfg = mkdir_0700(&stage_root, "configuration");
        let _wit = mkdir_0700(&stage_root, "configuration-witness");
        let biz_dir = mkdir_0700(&stage_root, "business");
        let parent_dir = mkdir_0700(&stage_root, "enrollment-parent");
        let _pending_dir = mkdir_0700(&stage_root, "personal-witness");
        let personal_dir = mkdir_0700(&stage_root, "personal");
        write_0600(&biz_dir.join("journal.sqlite"), b"biz");
        write_0600(&parent_dir.join("journal.sqlite"), b"parent");
        write_0600(&personal_dir.join("journal.sqlite"), b"personal");

        let ed_path = seed_dir.join("ed.seed");
        let ml_path = seed_dir.join("ml.seed");
        write_0600(&ed_path, decoded_artifact.personal_ed_seed());
        write_0600(&ml_path, decoded_artifact.personal_ml_seed());

        let staged_doc = stage_declaration(decoded_artifact.document(), &stage_root).unwrap();
        let staged_raw = bootstrap::encode_hybrid_authenticated(&staged_doc).unwrap();
        let staged_pin = sha256_hex(&staged_raw);
        let staged_path = decl_dir.join("hybrid-v5.json");
        write_0600(&staged_path, &staged_raw);

        let startup =
            load_hybrid_startup(staged_path.to_str().unwrap(), &staged_pin, &ed_path, &ml_path)
                .unwrap();
        assert_eq!(
            startup.inputs().bootstrap_head(),
            prepared.personal_initial_head()
        );
        assert_eq!(
            startup.signer().signing_key().verifying_key().to_bytes(),
            startup.inputs().personal_authority().public_bytes()
        );

        // 3. Refusals without mutation.
        // 3a. Classical 32-byte key as issuer_public_key refuses HybridPin(Length).
        let mut classical_issuer = req.clone();
        classical_issuer.issuer_public_key = URL_SAFE_NO_PAD.encode([9; 32]);
        assert!(matches!(
            prepare_hybrid(&classical_issuer),
            Err(Error::Declaration(bootstrap::Error::HybridPin(
                AuthorityPinError::Length
            )))
        ));

        // 3b. Colliding enrollment parent project or future grant generation refuses Request.
        let mut dup_proj = req.clone();
        dup_proj.enrollment_parent_project_context_digest =
            req.base.personal_project_context_digest.clone();
        assert!(matches!(prepare_hybrid(&dup_proj), Err(Error::Request)));

        let mut future_grant = req.clone();
        future_grant.enrollment_grant_generation = 2;
        assert!(matches!(prepare_hybrid(&future_grant), Err(Error::Request)));

        // 3c. OS entropy failure refuses Entropy without fallback.
        assert!(matches!(
            prepare_hybrid_with_entropy(&req, |_| Err(Error::Entropy(
                getrandom::Error::new_custom(9)
            ))),
            Err(Error::Entropy(_))
        ));

        // 3d. Identical personal Ed25519 and ML-DSA-65 seeds refuse Request.
        let mut dup_seeds = [0u8; PRIVATE_SECRET_BYTES];
        dup_seeds[0..32].fill(1);
        dup_seeds[32..64].fill(2);
        dup_seeds[64..96].fill(2);
        dup_seeds[96..128].fill(3);
        assert!(matches!(from_material(&req, &dup_seeds), Err(Error::Request)));

        // 3e. Wrong pin on HybridServiceArtifact::decode_private refuses Pin before parse.
        let wrong_pin = "0".repeat(64);
        assert!(matches!(
            HybridServiceArtifact::decode_private(&service_bytes, &wrong_pin),
            Err(Error::Declaration(bootstrap::Error::Pin))
        ));

        // 3f. Tampered personal seed or trailing byte in service handoff refuses.
        let mut bad_seed_bytes = service_bytes.to_vec();
        bad_seed_bytes[SERVICE_HEADER.len()] ^= 1;
        let bad_seed_pin = sha256_hex(&bad_seed_bytes);
        assert!(matches!(
            HybridServiceArtifact::decode_private(&bad_seed_bytes, &bad_seed_pin),
            Err(Error::Request)
        ));
        let mut trailing = service_bytes.to_vec();
        trailing.push(0);
        let trailing_pin = sha256_hex(&trailing);
        assert!(matches!(
            HybridServiceArtifact::decode_private(&trailing, &trailing_pin),
            Err(Error::Request)
        ));

        // 3g. Relative or trailing-slash stage_root and non-canonical source doc refuse.
        assert!(matches!(
            stage_declaration(&doc, Path::new("relative/stage")),
            Err(Error::Declaration(bootstrap::Error::Document))
        ));
        assert!(matches!(
            stage_declaration(&doc, Path::new("/tmp/stage/")),
            Err(Error::Declaration(bootstrap::Error::Document))
        ));
        let mut non_canon_doc = doc.clone();
        non_canon_doc.enrollment_parent.journal_path = "/var/lib/other-parent/journal.sqlite".into();
        assert!(matches!(
            stage_declaration(&non_canon_doc, Path::new("/tmp/stage")),
            Err(Error::Request)
        ));

        // 3h. Issuer Ed25519 half colliding with parent or business key, or personal Ed25519 half
        //     colliding with parent key refuses Request.
        let mut issuer_matches_parent = req.clone();
        let bad_issuer = HybridSigningKey::from_seeds(&[0x71u8; 32], &[0x89u8; 32]);
        issuer_matches_parent.issuer_public_key =
            URL_SAFE_NO_PAD.encode(bad_issuer.verifying_key().to_bytes());
        assert!(matches!(
            prepare_hybrid(&issuer_matches_parent),
            Err(Error::Request)
        ));
        let mut personal_matches_parent = [0u8; PRIVATE_SECRET_BYTES];
        personal_matches_parent[0..32].fill(0x51);
        personal_matches_parent[32..64].fill(0x71);
        personal_matches_parent[64..96].fill(0x52);
        personal_matches_parent[96..128].fill(0x53);
        assert!(matches!(
            from_material(&req, &personal_matches_parent),
            Err(Error::Request)
        ));
        let mut biz_matches_issuer = [0u8; PRIVATE_SECRET_BYTES];
        biz_matches_issuer[0..32].fill(0x81);
        biz_matches_issuer[32..64].fill(0x54);
        biz_matches_issuer[64..96].fill(0x55);
        biz_matches_issuer[96..128].fill(0x56);
        assert!(matches!(
            from_material(&req, &biz_matches_issuer),
            Err(Error::Request)
        ));

        // 3i. Non-bootstrap personal_initial frame (wrong ID, validly signed with matching H0)
        //     refuses Request in HybridServiceArtifact::decode_private.
        let fake_key = HybridSigningKey::from_seeds(
            artifact.personal_ed_seed(),
            artifact.personal_ml_seed(),
        );
        let fake_pin = AuthorityPin::parse(&doc.personal.authority_public_key).unwrap();
        let fake_auth = current::Authority::new(&fake_pin).unwrap();
        let fake_proj = project(&doc.personal.project_context_digest).unwrap();
        let non_bootstrap_frame = current::sign_change(
            &fake_key,
            &fake_auth,
            fake_proj,
            &current::Head::genesis(),
            "enroll",
            personal::ACCOUNT_ID,
            b"{}",
        )
        .unwrap();
        let fake_h0 = current::verify_change(
            &non_bootstrap_frame,
            &fake_auth,
            fake_proj,
            &current::Head::genesis(),
        )
        .unwrap()
        .next_head();
        let mut fake_doc = doc.clone();
        fake_doc.personal.bootstrap_head = HybridHead { sequence: fake_h0.sequence(), digest: fake_h0.digest().into() };
        let fake_doc_bytes = bootstrap::encode_hybrid_authenticated(&fake_doc).unwrap();
        let mut fake_raw = Vec::new();
        fake_raw.extend_from_slice(SERVICE_HEADER);
        fake_raw.extend_from_slice(artifact.personal_ed_seed());
        fake_raw.extend_from_slice(artifact.personal_ml_seed());
        for piece in [
            fake_doc_bytes.as_slice(),
            artifact.business_initial(),
            non_bootstrap_frame.as_slice(),
        ] {
            fake_raw.extend_from_slice(&(piece.len() as u64).to_be_bytes());
            fake_raw.extend_from_slice(piece);
        }
        let fake_pin_hex = sha256_hex(&fake_raw);
        assert!(matches!(
            HybridServiceArtifact::decode_private(&fake_raw, &fake_pin_hex),
            Err(Error::Request)
        ));

        // 3j. Tampered personal_initial frame preserves typed current::Error through source().
        let mut bad_frame_bytes = artifact.personal_initial().to_vec();
        let last = bad_frame_bytes.len() - 2;
        bad_frame_bytes[last] ^= 1;
        let mut bad_art_raw = Vec::new();
        bad_art_raw.extend_from_slice(SERVICE_HEADER);
        bad_art_raw.extend_from_slice(artifact.personal_ed_seed());
        bad_art_raw.extend_from_slice(artifact.personal_ml_seed());
        for piece in [
            bootstrap::encode_hybrid_authenticated(&doc).unwrap().as_slice(),
            artifact.business_initial(),
            bad_frame_bytes.as_slice(),
        ] {
            bad_art_raw.extend_from_slice(&(piece.len() as u64).to_be_bytes());
            bad_art_raw.extend_from_slice(piece);
        }
        let bad_art_pin = sha256_hex(&bad_art_raw);
        let wire_err =
            HybridServiceArtifact::decode_private(&bad_art_raw, &bad_art_pin).unwrap_err();
        assert!(matches!(
            wire_err,
            Error::Personal(personal::Error::State(state::Error::CurrentWire(_)))
        ));
        assert!(std::error::Error::source(&wire_err).is_some());

        // 4. Recovery: original service artifact still decodes and loads cleanly.
        let again = HybridServiceArtifact::decode_private(&service_bytes, &service_pin).unwrap();
        assert_eq!(again.document(), &doc);
    }
}
