//! Closed v5 hybrid authenticated declaration. Strictly separate from classical
//! v3 (`AuthenticatedDocument`): no implicit migration, negotiation or classical
//! fallback. This is pinned startup data only, never current authority, a live
//! service, an adopted head or operational PRE-02 governance approval.
use super::*;
use std::{fmt, path::Path};
use swarm_enrollment_config::AuthorityPin;
use swarm_enrollment_state::{current, Head};
use swarm_identity_contract::{digest, text};

/// Ed25519 public-key prefix width inside `AuthorityPin::public_bytes()` (protocol constant).
const ED25519_PUBLIC_BYTES: usize = 32;

/// Closed v2 chain head for hybrid personal startup (`sequence > 0`, 128 lowercase
/// hex SHA3-512 digest). Never accepts v1 64-hex digests or genesis 0 as a base.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HybridHead {
    pub sequence: i64,
    pub digest: String,
}

impl fmt::Debug for HybridHead {
    /// Redact private head digests from ordinary debug formatting.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridHead")
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}

impl HybridHead {
    /// Convert to a validated v2 `current::Head` requiring a positive sequence
    /// and a 128-hex lowercase digest with room for a two-frame C07 batch.
    pub fn to_current_head(&self) -> Result<current::Head, Error> {
        if self.sequence <= 0 || self.sequence.checked_add(2).is_none() {
            return Err(Error::Document);
        }
        current::Head::new(self.sequence, &self.digest).map_err(|_| Error::Document)
    }
}

/// Dedicated classical enrollment-parent journal declaration. Its signing domain
/// (`authority_public_key`, `project_context_digest`) and storage root must remain
/// strictly distinct from both the business journal and the hybrid personal journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentParentDeclaration {
    pub authority_public_key: String,
    pub project_context_digest: String,
    pub journal_path: String,
    pub grant_id: String,
    pub grant_generation: i64,
    pub expected_head: Head,
}

impl EnrollmentParentDeclaration {
    /// Borrow the clean existing enrollment-parent journal directory name after
    /// structural validation. No IO or filesystem protection is established here.
    pub(crate) fn journal_directory(&self) -> Result<&str, Error> {
        Path::new(&self.journal_path)
            .parent()
            .and_then(Path::to_str)
            .filter(|p| clean_path(p))
            .ok_or(Error::Document)
    }
}

/// Explicit hybrid personal-journal declaration. Requires two distinct validated
/// Ed25519+ML-DSA-65 full public-key pins (`authority_public_key` for the v2
/// personal journal signer, `issuer_public_key` for the detached C07 approval),
/// a distinct project context, a v2 128-hex `bootstrap_head`, and dedicated
/// non-overlapping storage roots for the v2 WAL and `personal-pending-v2.bin`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HybridPersonalDeclaration {
    pub authority_public_key: String,
    pub issuer_public_key: String,
    pub project_context_digest: String,
    pub journal_path: String,
    pub checkpoint_directory: String,
    pub generation: i64,
    pub bootstrap_head: HybridHead,
}

impl HybridPersonalDeclaration {
    /// Borrow the clean existing hybrid personal journal directory name after
    /// structural validation. No IO or filesystem protection is established here.
    pub(crate) fn journal_directory(&self) -> Result<&str, Error> {
        Path::new(&self.journal_path)
            .parent()
            .and_then(Path::to_str)
            .filter(|p| clean_path(p))
            .ok_or(Error::Document)
    }
}

/// Canonical v5 composition combining the existing business control declaration,
/// a dedicated enrollment-parent journal declaration and a hybrid v2 personal
/// declaration. Strictly distinct from v3 (`schema_version = 3`). Contains no
/// private keys, passwords, secrets, caller actor fields or policy defaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HybridAuthenticatedDocument {
    pub schema_version: i64,
    pub control: ControlDocument,
    pub enrollment_parent: EnrollmentParentDeclaration,
    pub personal: HybridPersonalDeclaration,
}

impl HybridAuthenticatedDocument {
    /// Names of all six storage domains in fixed protocol order, never live
    /// observations or permissions. Caller validates the complete declaration first.
    pub(crate) fn storage_roots(&self) -> Result<Vec<&str>, Error> {
        Ok(vec![
            &self.control.installation.configuration_directory,
            &self.control.installation.witness_directory,
            self.control.journal_directory()?,
            self.enrollment_parent.journal_directory()?,
            &self.personal.checkpoint_directory,
            self.personal.journal_directory()?,
        ])
    }
}

/// Validate and canonically encode a closed v5 hybrid declaration.
///
/// Enforces:
/// - `schema_version == 5` and valid nested v2 `control` declaration;
/// - valid dual-signature pin for `enrollment_parent`, non-blank
///   `grant_id`, positive `grant_generation` and positive v1 `expected_head`;
/// - valid full hybrid Ed25519+ML-DSA-65 `AuthorityPin` for both
///   `personal.authority_public_key` and `personal.issuer_public_key`, with
///   strictly distinct keys (classical 32-byte keys are refused via `Error::HybridPin`);
/// - pairwise distinct `project_context_digest` values across business,
///   enrollment parent and hybrid personal domains;
/// - valid v2 128-hex `personal.bootstrap_head` with `sequence > 0`;
/// - all six storage root directories clean and pairwise non-overlapping.
///
/// Pure validation/encoding only: performs no IO and establishes no authority.
pub fn encode_hybrid_authenticated(d: &HybridAuthenticatedDocument) -> Result<Vec<u8>, Error> {
    super::encode_control_paired(&d.control)?;
    let ep = &d.enrollment_parent;
    let p = &d.personal;
    if d.schema_version != 5
        || !digest(ep.project_context_digest.as_bytes())
        || !digest(p.project_context_digest.as_bytes())
        || ep.project_context_digest == d.control.project_context_digest
        || p.project_context_digest == d.control.project_context_digest
        || p.project_context_digest == ep.project_context_digest
        || !text(ep.grant_id.as_bytes())
        || ep.grant_id.trim().is_empty()
        || ep.grant_id.trim() != ep.grant_id
        || ep.grant_generation <= 0
        || ep.grant_generation > ep.expected_head.sequence
        || !ep.expected_head.valid()
        || ep.expected_head.sequence <= 0
        || !clean_path(&ep.journal_path)
        || p.generation <= 0
        || !clean_path(&p.journal_path)
        || !clean_path(&p.checkpoint_directory)
    {
        return Err(Error::Document);
    }
    let mut parent_pins = d.control.installation.pins.clone();
    parent_pins.public_key = ep.authority_public_key.clone();
    parent_pins.validate_paired().map_err(Error::Binding)?;

    let personal_pin = AuthorityPin::parse(&p.authority_public_key).map_err(Error::HybridPin)?;
    let issuer_pin = AuthorityPin::parse(&p.issuer_public_key).map_err(Error::HybridPin)?;
    let p_bytes = personal_pin.public_bytes();
    let i_bytes = issuer_pin.public_bytes();
    let (p_ed, p_ml) = p_bytes.split_at(ED25519_PUBLIC_BYTES);
    let (i_ed, i_ml) = i_bytes.split_at(ED25519_PUBLIC_BYTES);
    if p_ed == i_ed || p_ml == i_ml {
        return Err(Error::Document);
    }
    p.bootstrap_head.to_current_head()?;

    let roots = d.storage_roots()?;
    for (index, root) in roots.iter().enumerate() {
        if roots[..index]
            .iter()
            .any(|previous| overlaps(root, previous))
        {
            return Err(Error::Document);
        }
    }
    wire::encode(d).map_err(Error::Frame)
}

/// Decode exact canonical closed v5 hybrid JSON. Unknown, ambiguous, null or
/// missing fields, v1/v2/v3 schemas, classical 32-byte personal keys, v1 64-hex
/// personal heads and alternate encodings refuse with zero fallback to v3.
pub fn decode_hybrid_authenticated(raw: &[u8]) -> Result<HybridAuthenticatedDocument, Error> {
    let d: HybridAuthenticatedDocument = wire::decode(raw).map_err(Error::Frame)?;
    if encode_hybrid_authenticated(&d)? != raw {
        return Err(Error::Document);
    }
    Ok(d)
}
