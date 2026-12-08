//! Host-owned action envelopes for the isolated PAEA fixture.

pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use crate::{BibaAccess, BibaDenied, Integrity, check_biba};
use ring::hmac;
use std::{fmt, io};
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Policy};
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

impl SealError {
    /// Report an envelope refusal to the trusted host's journal and console.
    /// Both sinks must be authorized to observe the refusal. Every cause uses
    /// the same code. The underlying error and input are never formatted here.
    /// Returns independent write or flush failures without retrying the action.
    pub fn write_refusal_diagnostics(
        &self,
        journal: &mut impl io::Write,
        console: &mut impl io::Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics(
            "WARN biba-action-envelope",
            "action-envelope-refused",
            journal,
            console,
        )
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

/// Immutable attribution and concrete receiver selected by the trusted fixture
/// registry. The sink is passed through this same record at last use.
pub struct ToolDestination<T> {
    id: String,
    manifest_digest: String,
    classification: Classification,
    integrity: Integrity,
    receiver: T,
}

impl<T> ToolDestination<T> {
    /// Associate a receiver with its trusted registry metadata. The caller
    /// provides the actual attribution and owns transport and registry locking.
    pub fn from_registry(
        id: String,
        manifest_digest: String,
        classification: Classification,
        integrity: Integrity,
        receiver: T,
    ) -> Self {
        Self {
            id,
            manifest_digest,
            classification,
            integrity,
            receiver,
        }
    }
}

/// Current write authority supplied by the isolated controller. The snapshot
/// must come from the same observation as the current attributed action.
pub struct ToolWriteAuthority<'a> {
    pub domain: &'a ExecutionDomain,
    pub policy: &'a Policy,
    pub subject_integrity: Integrity,
}

/// Refusal before calling the selected tool, or the tool's own result error.
pub enum ToolWriteError<E> {
    Seal(SealError),
    /// A recognized data contract has no receiver on this invocation path.
    UnsupportedAction,
    DestinationMismatch,
    Confidentiality(ConfidentialityError),
    Integrity(BibaDenied),
    Effect(E),
}

impl<E> fmt::Display for ToolWriteError<E> {
    /// Distinguish an admission refusal from an effect error without echoing inputs.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Seal(_) => "sealed action verification failed",
            Self::UnsupportedAction => "tool write action has no receiver",
            Self::DestinationMismatch => "tool destination or registry differs",
            Self::Confidentiality(_) => "tool write confidentiality refused",
            Self::Integrity(_) => "tool write integrity refused",
            Self::Effect(_) => "tool reported an error; verify its effect before retry",
        })
    }
}

impl<E> fmt::Debug for ToolWriteError<E> {
    /// Render the operator message without including the nested error.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

impl<E: std::error::Error + 'static> std::error::Error for ToolWriteError<E> {
    /// Retain the original refusal or effect diagnostic for the trusted caller.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Seal(cause) => Some(cause),
            Self::UnsupportedAction | Self::DestinationMismatch => None,
            Self::Confidentiality(cause) => Some(cause),
            Self::Integrity(cause) => Some(cause),
            Self::Effect(cause) => Some(cause),
        }
    }
}

impl<E> ToolWriteError<E> {
    /// Write and flush the safe failure message to the caller's authorized journal
    /// and operational console. The caller must authorize both recipients to
    /// observe this failure category. Both outputs are attempted. Write/flush
    /// errors are returned separately and leave this operation error intact.
    /// No tool action or replay is triggered.
    pub fn write_diagnostics(
        &self,
        journal: &mut impl io::Write,
        console: &mut impl io::Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("ERROR biba-tool-write", self, journal, console)
    }
}

impl ActionSealer {
    /// Revalidate the exact action and receiver before the fixture effect.
    /// The output classification and Biba write requirements are cumulative.
    /// The authority and registry are trusted caller inputs. The callback runs
    /// once on this receiver only. Its errors do not establish lack of effect.
    pub fn write_to<T, R, E>(
        &self,
        identity: ActionIdentity<'_>,
        context: &AdmissionContext,
        envelope: &SealedAction,
        authority: &ToolWriteAuthority<'_>,
        destination: &mut ToolDestination<T>,
        emit: impl FnOnce(&mut T, &Action) -> Result<R, E>,
    ) -> Result<R, ToolWriteError<E>> {
        let action = self
            .verify(identity, context, envelope)
            .map_err(ToolWriteError::Seal)?;
        let expected_destination = match action {
            Action::Payment {
                beneficiary_account_id,
                ..
            } => beneficiary_account_id,
            Action::Git { repository_id, .. } => repository_id,
            Action::FileReplace { .. } => return Err(ToolWriteError::UnsupportedAction),
        };
        if destination.id != *expected_destination
            || destination.manifest_digest != context.tool_manifest_digest
        {
            return Err(ToolWriteError::DestinationMismatch);
        }
        let revision = u64::try_from(context.policy_revision)
            .map_err(|_| ToolWriteError::Confidentiality(ConfidentialityError::InvalidPolicy))?;
        authority
            .domain
            .check_output(
                authority.policy,
                revision,
                Some(&destination.classification),
            )
            .map_err(ToolWriteError::Confidentiality)?;
        check_biba(
            authority.subject_integrity,
            destination.integrity,
            BibaAccess::Write,
        )
        .map_err(ToolWriteError::Integrity)?;
        emit(&mut destination.receiver, action).map_err(ToolWriteError::Effect)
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
        let refusal = other.verify(identity, &context, &envelope).err().unwrap();
        assert!(matches!(refusal, SealError::Authentication));
        for failure in [refusal, SealError::Identity] {
            let mut journal = Vec::new();
            let mut console = Vec::new();
            let outputs = failure.write_refusal_diagnostics(&mut journal, &mut console);
            assert!(outputs.journal.is_none() && outputs.console.is_none());
            assert_eq!(
                journal,
                b"WARN biba-action-envelope: action-envelope-refused\n"
            );
            assert_eq!(console, b"action-envelope-refused\n");
        }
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

    #[test]
    fn sealed_tool_write_checks_both_guards_and_the_exact_destination_before_effect() {
        use std::{collections::BTreeMap, convert::Infallible};
        use swarm_confidentiality::Level;
        let (proposal, context) = fixture();
        let identity = ActionIdentity {
            message: "one",
            attempt: "first",
        };
        let issuer = ActionSealer::new().unwrap();
        let envelope = issuer.seal(identity, &context, proposal).unwrap();
        let at = Classification {
            level: "private".into(),
            compartments: vec!["a".into()],
        };
        let policy = Policy {
            schema_version: 1,
            levels: ["public", "private"]
                .into_iter()
                .map(|name| Level {
                    id: name.into(),
                    name_fr: name.into(),
                    name_en: name.into(),
                })
                .collect(),
            compartments: vec!["a".into()],
            clearances: BTreeMap::from([(context.principal_id.clone(), at.clone())]),
            preparation_quarantine: false,
            provider_internet_denied: false,
        };
        let domain =
            ExecutionDomain::prepare(&policy, 1, &context.principal_id, &[Some(at.clone())])
                .unwrap();
        let authority = ToolWriteAuthority {
            domain: &domain,
            policy: &policy,
            subject_integrity: Integrity::I2,
        };
        let id = String::from("fictional-test-account");
        let make = |receiver, classification, integrity, digest| {
            ToolDestination::from_registry(
                receiver,
                digest,
                classification,
                integrity,
                Vec::<&'static str>::new(),
            )
        };
        let mut high = make(
            id.clone(),
            at.clone(),
            Integrity::I3,
            context.tool_manifest_digest.clone(),
        );
        let mut down = make(
            id.clone(),
            Classification {
                level: "public".into(),
                compartments: vec![],
            },
            Integrity::I1,
            context.tool_manifest_digest.clone(),
        );
        let mut wrong = make(
            "other-account".into(),
            at.clone(),
            Integrity::I1,
            context.tool_manifest_digest.clone(),
        );
        let mut old_registry = make(id.clone(), at.clone(), Integrity::I1, "d".repeat(64));
        let mut allowed = make(id, at, Integrity::I1, context.tool_manifest_digest.clone());
        let emit = |target: &mut Vec<_>, _: &Action| {
            target.push("recorded");
            Ok::<_, Infallible>(())
        };
        let invoke = |target: &mut ToolDestination<_>| {
            issuer.write_to(identity, &context, &envelope, &authority, target, emit)
        };
        assert!(matches!(
            invoke(&mut high),
            Err(ToolWriteError::Integrity(_))
        ));
        assert!(matches!(
            invoke(&mut down),
            Err(ToolWriteError::Confidentiality(_))
        ));
        assert!(matches!(
            invoke(&mut wrong),
            Err(ToolWriteError::DestinationMismatch)
        ));
        assert!(matches!(
            invoke(&mut old_registry),
            Err(ToolWriteError::DestinationMismatch)
        ));
        let mut changed = policy.clone();
        changed.clearances.clear();
        let stale = ToolWriteAuthority {
            policy: &changed,
            ..authority
        };
        assert!(matches!(
            issuer.write_to(identity, &context, &envelope, &stale, &mut allowed, emit),
            Err(ToolWriteError::Confidentiality(
                ConfidentialityError::PolicyChanged
            ))
        ));
        assert!(allowed.receiver.is_empty());
        invoke(&mut allowed).unwrap();
        assert_eq!(allowed.receiver, ["recorded"]);

        let error = issuer.write_to(
            identity,
            &context,
            &envelope,
            &authority,
            &mut allowed,
            |receiver, _| {
                receiver.push("observed-before-error");
                Err::<(), _>(std::io::Error::other("fixture receiver error"))
            },
        );
        let error = error.unwrap_err();
        let message = "tool reported an error; verify its effect before retry";
        let cause = std::error::Error::source(&error)
            .unwrap()
            .downcast_ref::<io::Error>()
            .unwrap();
        assert_eq!(cause.to_string(), "fixture receiver error");
        assert_eq!(error.to_string(), message);
        assert_eq!(format!("{error:?}"), message);
        assert_eq!(format!("{error:#?}"), message);

        let mut journal = Vec::new();
        let mut console = Vec::new();
        let outputs = error.write_diagnostics(&mut journal, &mut console);
        assert!(outputs.journal.is_none());
        assert!(outputs.console.is_none());
        assert_eq!(
            journal,
            format!("ERROR biba-tool-write: {message}\n").as_bytes()
        );
        assert_eq!(console, format!("{message}\n").as_bytes());
        assert_eq!(allowed.receiver, ["recorded", "observed-before-error"]);
        for denied in [high, down, wrong, old_registry] {
            assert!(denied.receiver.is_empty());
        }
    }

    #[test]
    fn sealed_tool_write_reports_diagnostic_io_failures_independently() {
        struct FailWrite;
        impl io::Write for FailWrite {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }

            fn flush(&mut self) -> io::Result<()> {
                panic!("failed write must not be reported as flushed");
            }
        }

        struct FailFlush;
        impl io::Write for FailFlush {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            }
        }

        let error = ToolWriteError::<io::Error>::DestinationMismatch;
        let outputs = error.write_diagnostics(&mut FailWrite, &mut FailFlush);
        assert_eq!(outputs.journal.unwrap().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(
            outputs.console.unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );

        let mut journal = Vec::new();
        let outputs = error.write_diagnostics(&mut journal, &mut FailWrite);
        assert!(outputs.journal.is_none());
        assert_eq!(outputs.console.unwrap().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(
            journal,
            b"ERROR biba-tool-write: tool destination or registry differs\n"
        );

        let mut console = Vec::new();
        let outputs = error.write_diagnostics(&mut FailFlush, &mut console);
        assert_eq!(
            outputs.journal.unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(outputs.console.is_none());
        assert_eq!(console, b"tool destination or registry differs\n");
    }
}
