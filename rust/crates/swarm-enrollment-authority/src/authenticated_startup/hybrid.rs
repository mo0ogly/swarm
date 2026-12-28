//! Explicit v2 proposal startup. The independent, dual-signature grant
//! journal is not a v2 journal. No fallback or implicit authority migration.
pub mod commitment;
pub mod coordinator;
pub mod declaration;

use super::protected_signer::{self, ProtectedHybridSigner};
use std::path::Path;
use swarm_enrollment_state::{self as state, current, BoundJournal, Context, Head};

/// Exact v2 request. These values never select a signing key or grant.
pub struct Change<'a> {
    pub base: &'a current::Head,
    pub operation: &'a str,
    pub id: &'a str,
    pub body: &'a [u8],
}

/// Encode the exact record body for an independent issuer. The issuer must
/// authorize the project, full key, generation and request separately.
/// Fixed field order, big-endian integers and byte lengths prevent ambiguous
/// joins. The enclosing signed grant binds its id and enrollment sequence.
/// This encoding does not validate or authorize the proposed v2 operation.
pub fn grant_body(
    authority: &current::Authority,
    project: [u8; 32],
    change: &Change<'_>,
) -> Vec<u8> {
    let mut out = b"swarm-enrollment-signing-grant-pair-v2\0swarm-enrollment-change-v2\0".to_vec();
    out.extend_from_slice(authority.public_bytes());
    out.extend_from_slice(&project);
    out.extend_from_slice(&change.base.sequence().to_be_bytes());
    for bytes in [
        change.base.digest().as_bytes(),
        change.operation.as_bytes(),
        change.id.as_bytes(),
        change.body,
    ] {
        out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// Non-exportable signing snapshot tied to one startup-selected grant record
/// and owned database connection. The caller retains responsibility for close.
pub struct Signer<'a> {
    key: ProtectedHybridSigner,
    authority: current::Authority,
    project: [u8; 32],
    grants: &'a BoundJournal,
    grant: String,
    generation: i64,
}

/// Load a protected pair for a trusted, independently pinned v2 declaration.
/// Both paths, full authority, project, grant id and enrollment sequence are
/// startup inputs only. No rights are inferred from the files. A bad pin or
/// failed descriptor close refuses the whole pair before any journal use.
pub fn open<'a>(
    ed: &Path,
    ml: &Path,
    authority: current::Authority,
    project: [u8; 32],
    grants: &'a BoundJournal,
    grant: &str,
    generation: i64,
) -> Result<Signer<'a>, super::Error> {
    if !grants.is_paired()
        || generation <= 0
        || grant.trim().is_empty()
        || grant.chars().any(char::is_control)
    {
        return Err(super::Error::Binding);
    }
    let key = protected_signer::load_hybrid(ed, ml, authority.public_bytes())
        .map_err(super::Error::Signing)?;
    Ok(Signer {
        key,
        authority,
        project,
        grants,
        grant: grant.into(),
        generation,
    })
}

impl Signer<'_> {
    /// Recheck the independently supplied current grant head under SQLite
    /// reservation, then sign and verify the same v2 frame before release.
    /// No bytes escape on grant, cancellation, codec or completion failure.
    /// No publication, one-shot consumption or rollback protection is implied.
    pub fn propose(
        &self,
        ctx: &Context,
        expected: &Head,
        change: &Change<'_>,
    ) -> Result<current::VerifiedProposal, state::Error> {
        let body = grant_body(&self.authority, self.project, change);
        self.grants
            .with_active(ctx, expected, &self.grant, |record| {
                if record.enrolled_sequence != self.generation || record.body != body {
                    return Err(state::Error::Context);
                }
                let raw = current::sign_change(
                    self.key.signing_key(),
                    &self.authority,
                    self.project,
                    change.base,
                    change.operation,
                    change.id,
                    change.body,
                )
                .map_err(state::Error::CurrentWire)?;
                current::verify_change(&raw, &self.authority, self.project, change.base)
                    .map_err(state::Error::CurrentWire)
            })
    }
}
