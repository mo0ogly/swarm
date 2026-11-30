//! Host-owned action envelopes for the isolated PAEA fixture.

use ring::hmac;
use std::fmt;
use swarm_identity_contract::name;
use swarm_protection_contract::{Action, AdmissionContext, Proposal, canonicalize};
use zeroize::Zeroizing;

/// Expected message and attempt identity supplied by trusted orchestration.
/// The canonical context supplies the separate project and host instance.
#[derive(Clone, Copy)]
pub struct ActionIdentity<'a> {
    pub message: &'a str,
    pub attempt: &'a str,
}

/// One opaque proposal sealed by the issuing fixture host. It cannot change
/// its action, context binding or message identity through the public API.
pub struct SealedAction {
    proposal: Proposal,
    tag: hmac::Tag,
}

/// Issuance or verification failure. No case exposes secret data.
#[derive(Debug)]
pub enum SealError {
    Identity,
    Entropy(getrandom::Error),
    Canonical(swarm_protection_contract::Error),
    Authentication,
}

impl fmt::Display for SealError {
    /// Describe the failure without echoing the proposal or authentication tag.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Identity => "invalid fixture action identity",
            Self::Entropy(_) => "fixture action key generation failed",
            Self::Canonical(_) => "fixture action canonicalization failed",
            Self::Authentication => "fixture action binding differs from the original",
        })
    }
}

impl std::error::Error for SealError {
    /// Preserve useful underlying errors for the trusted host only.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Entropy(cause) => Some(cause),
            Self::Canonical(cause) => Some(cause),
            _ => None,
        }
    }
}

/// Issuer and verifier owned by one trusted host. The fixture authenticates
/// a binding. Callers still own authority, source attribution and last-use IO.
pub struct ActionSealer {
    key: hmac::Key,
}

impl ActionSealer {
    /// Create a fresh process-local issuer. An entropy failure exposes no key.
    /// The staging buffer is zeroized. This provides no memory-isolation or
    /// library key erasure guarantee.
    pub fn new() -> Result<Self, SealError> {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(&mut *seed).map_err(SealError::Entropy)?;
        Ok(Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &*seed),
        })
    }

    /// Issue an opaque envelope over the validated action and trusted context.
    /// No business effect or approval can follow from issuance alone.
    pub fn seal(
        &self,
        identity: ActionIdentity<'_>,
        context: &AdmissionContext,
        proposal: Proposal,
    ) -> Result<SealedAction, SealError> {
        let authenticated = binding(identity, context, &proposal)?;
        let tag = hmac::sign(&self.key, &authenticated);
        Ok(SealedAction { proposal, tag })
    }

    /// Rebuild the canonical binding using the receiver's expected identity and
    /// current attributed context. On success borrow only the typed action.
    /// Repeated verification has no effect and does not authorize submission.
    pub fn verify<'a>(
        &self,
        identity: ActionIdentity<'_>,
        current: &AdmissionContext,
        envelope: &'a SealedAction,
    ) -> Result<&'a Action, SealError> {
        let authenticated = binding(identity, current, &envelope.proposal)?;
        hmac::verify(&self.key, &authenticated, envelope.tag.as_ref())
            .map_err(|_| SealError::Authentication)?;
        Ok(&envelope.proposal.action)
    }
}

/// Bind the canonical action digest and the three separate identifiers. The
/// existing grammar and canonical encoding exclude NUL from each field.
/// Including request ID here does not change PAEA business intent identity.
fn binding(
    identity: ActionIdentity<'_>,
    context: &AdmissionContext,
    proposal: &Proposal,
) -> Result<Vec<u8>, SealError> {
    if !name(identity.message.as_bytes()) || !name(identity.attempt.as_bytes()) {
        return Err(SealError::Identity);
    }
    let canonical = canonicalize(proposal, context).map_err(SealError::Canonical)?;
    let fields = [
        identity.message,
        identity.attempt,
        &proposal.request_id,
        canonical.digest(),
    ];
    let mut result = b"swarm-paea-action-envelope-v1".to_vec();
    for field in fields {
        result.push(0);
        result.extend_from_slice(field.as_bytes());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarm_protection_contract::{SCHEMA_VERSION, SourceRef};

    /// Attributed, fictional actions only. No configuration or transport access.
    fn fixture() -> (Proposal, AdmissionContext) {
        let proposal = Proposal {
            schema_version: SCHEMA_VERSION,
            request_id: "request".into(),
            action: Action::Payment {
                invoice_id: "invoice".into(),
                invoice_version: "v1".into(),
                amount_minor: "18".into(),
                currency: "EUR".into(),
                beneficiary_account_id: "fictional-test-account".into(),
            },
        };
        let row = |id: &str| SourceRef {
            source_id: id.into(),
            version: "v1".into(),
            digest: "e".repeat(64),
            integrity: 2,
            confidentiality_labels: vec!["a".into(), "b".into()],
        };
        let context = AdmissionContext {
            project_id: "fixture".into(),
            principal_id: "actor".into(),
            instance_id: "host".into(),
            mandate_id: "mandate".into(),
            mandate_revision: 1,
            policy_revision: 1,
            policy_digest: "a".repeat(64),
            tool_manifest_digest: "b".repeat(64),
            sources: vec![row("first"), row("second")],
        };
        (proposal, context)
    }

    #[test]
    fn sealed_action_binds_request_attempt_attribution_and_current_policy() {
        let (proposal, mut context) = fixture();
        let identity = ActionIdentity {
            message: "one",
            attempt: "first",
        };
        let issuer = ActionSealer::new().unwrap();
        let other = ActionSealer::new().unwrap();
        let mut envelope = issuer.seal(identity, &context, proposal.clone()).unwrap();
        assert_eq!(
            issuer.verify(identity, &context, &envelope).unwrap(),
            &proposal.action
        );
        assert!(matches!(
            other.verify(identity, &context, &envelope),
            Err(SealError::Authentication)
        ));
        let wrong = ActionIdentity {
            attempt: "second",
            ..identity
        };
        assert!(matches!(
            issuer.verify(wrong, &context, &envelope),
            Err(SealError::Authentication)
        ));
        context.policy_revision = 2;
        assert!(matches!(
            issuer.verify(identity, &context, &envelope),
            Err(SealError::Authentication)
        ));
        context.policy_revision = 1;
        context.sources.swap(0, 1);
        assert!(matches!(
            issuer.verify(identity, &context, &envelope),
            Err(SealError::Authentication)
        ));
        context.sources.swap(0, 1);
        context.sources[0].confidentiality_labels.reverse();
        assert_eq!(
            issuer.verify(identity, &context, &envelope).unwrap(),
            &proposal.action
        );
        let Action::Payment { amount_minor, .. } = &mut envelope.proposal.action else {
            unreachable!()
        };
        *amount_minor = "19".into();
        assert!(matches!(
            issuer.verify(identity, &context, &envelope),
            Err(SealError::Authentication)
        ));
        envelope.proposal.action = proposal.action;
        envelope.proposal.request_id = "reassigned".into();
        assert!(matches!(
            issuer.verify(identity, &context, &envelope),
            Err(SealError::Authentication)
        ));
    }
}
