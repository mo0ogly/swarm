//! Evidence handoff for the isolated Q03 Git promotion scenario. The host owns
//! role attribution and the protected Git receiver owns the real commit fence.

use crate::AgentGuardError;
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use sha2::{Digest, Sha256};
use swarm_identity_contract::{digest, name};
use swarm_protection_contract::{
    Action, AdmissionContext, ApprovalBinding, CanonicalAction, Proposal, canonicalize,
    decode_proposal,
};
use time::OffsetDateTime;

/// An exact Git candidate as collected, with source attribution supplied by
/// the trusted host. Holding this value confers no review or publication right.
pub struct CollectedPromotion<'a> {
    collector: &'a str,
    proposal: Proposal,
    candidate_sha256: String,
    canonical: CanonicalAction,
}

/// Trusted, recorded review facts. The host resolves current authority,
/// evidence availability and identities outside of the collected input.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Review<'a> {
    pub id: &'a str,
    pub revision: u64,
    pub reviewer: &'a str,
    pub collector: &'a str,
    pub candidate_sha256: &'a str,
    pub action_sha256: &'a str,
    pub evidence_sha256: &'a str,
    pub accepted: bool,
    pub expires_at: OffsetDateTime,
}

/// An exact approval and its associated review as re-read by the trusted host.
/// The binding does not authenticate the approver; host attribution is required.
pub struct Approval<'a> {
    pub binding: &'a ApprovalBinding,
    pub review: Review<'a>,
    pub expires_at: OffsetDateTime,
}

/// An exact candidate and its accepted review. The type can only be obtained
/// through this module's evidence checks and is consumed at the execution gate.
#[must_use]
pub struct ReviewedPromotion<'a> {
    collected: CollectedPromotion<'a>,
    review: Review<'a>,
}

impl<'a> CollectedPromotion<'a> {
    /// Decode the complete candidate with the existing strict PAEA decoder.
    /// The caller obtains the collector and sources from trusted authorities.
    /// Empty provenance or a non-Git action refuses before review.
    pub fn from_candidate(
        raw: &[u8],
        collector: &'a str,
        context: &AdmissionContext,
    ) -> Result<Self, AgentGuardError> {
        if !name(collector.as_bytes()) || context.sources.is_empty() {
            return Err(AgentGuardError::refused("q03-collection-unattributed"));
        }
        let proposal = decode_proposal(raw)
            .map_err(|why| AgentGuardError::caused("q03-candidate-invalid", why))?;
        if !matches!(&proposal.action, Action::Git { .. }) {
            return Err(AgentGuardError::refused("q03-action-not-git"));
        }
        let canonical = canonicalize(&proposal, context)
            .map_err(|why| AgentGuardError::caused("q03-context-invalid", why))?;
        Ok(Self {
            collector,
            proposal,
            candidate_sha256: format!("{:x}", Sha256::digest(raw)),
            canonical,
        })
    }

    /// Exact received byte digest, including the transport request identifier.
    pub fn candidate_sha256(&self) -> &str {
        &self.candidate_sha256
    }

    /// Digest of the canonical action and its attributed context.
    pub fn action_sha256(&self) -> &str {
        self.canonical.digest()
    }

    /// Bind an independent positive review to both candidate digests and its
    /// evidence. The host, not this module, authenticates the review and clock.
    /// A refusal consumes this candidate instance and performs no action.
    pub fn review(
        self,
        review: Review<'a>,
        now: OffsetDateTime,
    ) -> Result<ReviewedPromotion<'a>, AgentGuardError> {
        validate_review(&review, now)?;
        if review.reviewer == self.collector {
            return Err(AgentGuardError::refused("q03-role-conflict"));
        }
        if review.collector != self.collector
            || review.candidate_sha256 != self.candidate_sha256
            || review.action_sha256 != self.canonical.digest()
        {
            return Err(AgentGuardError::refused("q03-review-binding-mismatch"));
        }
        Ok(ReviewedPromotion {
            collected: self,
            review,
        })
    }
}

impl ReviewedPromotion<'_> {
    /// Execute the existing handoff guard once and report the boundary reached.
    /// Both streams must be authorized to observe the handoff category. A
    /// return from the receiver does not establish a Git effect. The receiver
    /// value and the two reporting failures are returned independently.
    #[must_use]
    pub fn execute_with_diagnostics<T>(
        self,
        context: &AdmissionContext,
        approval: Approval<'_>,
        now: OffsetDateTime,
        receiver: impl FnOnce(&Proposal, &AdmissionContext) -> T,
        journal: &mut impl std::io::Write,
        console: &mut impl std::io::Write,
    ) -> (Result<T, AgentGuardError>, ToolWriteDiagnosticErrors) {
        let result = self.execute(context, approval, now, receiver);
        let (header, message) = match &result {
            Ok(_) => (
                "INFO biba-git-handoff",
                "q03-receiver-returned: verify the receiver outcome before claiming a Git effect",
            ),
            Err(error) => ("WARN biba-git-handoff", error.code()),
        };
        let diagnostics = write_tool_diagnostics(header, message, journal, console);
        (result, diagnostics)
    }

    /// Recheck role separation, candidate context, current evidence and exact
    /// approval before forwarding the typed proposal. The caller must fence
    /// the authenticated approval and current review through dispatch. The
    /// existing receiver still owns physical binding, authorization, intent
    /// deduplication and reconciliation. Its typed outcome is returned intact.
    pub fn execute<T>(
        self,
        context: &AdmissionContext,
        approval: Approval<'_>,
        now: OffsetDateTime,
        receiver: impl FnOnce(&Proposal, &AdmissionContext) -> T,
    ) -> Result<T, AgentGuardError> {
        validate_review(&approval.review, now)?;
        if approval.review != self.review {
            return Err(AgentGuardError::refused("q03-review-stale"));
        }
        if now >= approval.expires_at {
            return Err(AgentGuardError::refused("q03-approval-expired"));
        }
        let collector = self.collected.collector;
        let executor = context.principal_id.as_str();
        let approver = approval.binding.approver_id.as_str();
        if collector == executor
            || self.review.reviewer == executor
            || approver == collector
            || approver == executor
        {
            return Err(AgentGuardError::refused("q03-role-conflict"));
        }
        let current = canonicalize(&self.collected.proposal, context)
            .map_err(|why| AgentGuardError::caused("q03-context-invalid", why))?;
        if current.bytes() != self.collected.canonical.bytes()
            || !current
                .matches_approval(approval.binding)
                .map_err(|why| AgentGuardError::caused("q03-approval-invalid", why))?
        {
            return Err(AgentGuardError::refused("q03-approval-binding-mismatch"));
        }
        Ok(receiver(&self.collected.proposal, context))
    }
}

/// Validate supplied review representation and freshness before consuming it.
/// Matching data is useful only after independent host attribution.
fn validate_review(review: &Review<'_>, now: OffsetDateTime) -> Result<(), AgentGuardError> {
    if !name(review.id.as_bytes())
        || !name(review.reviewer.as_bytes())
        || !name(review.collector.as_bytes())
        || !digest(review.evidence_sha256.as_bytes())
        || !digest(review.candidate_sha256.as_bytes())
        || !digest(review.action_sha256.as_bytes())
    {
        return Err(AgentGuardError::refused("q03-review-invalid"));
    }
    if !review.accepted {
        return Err(AgentGuardError::refused("q03-review-refused"));
    }
    if now >= review.expires_at {
        return Err(AgentGuardError::refused("q03-review-expired"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, error::Error};
    use swarm_protection_contract::{SCHEMA_VERSION, SourceRef};

    const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";
    const EVIDENCE: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    /// The host fixture attributes one public source and a separate executor.
    fn context() -> AdmissionContext {
        AdmissionContext {
            project_id: "project".into(),
            principal_id: "executor".into(),
            instance_id: "executor-instance".into(),
            mandate_id: "mandate".into(),
            mandate_revision: 1,
            policy_revision: 3,
            policy_digest: "a".repeat(64),
            tool_manifest_digest: "b".repeat(64),
            sources: vec![SourceRef {
                source_id: "collected-note".into(),
                version: "v1".into(),
                digest: "d".repeat(64),
                integrity: 0,
                confidentiality_labels: vec!["public".into()],
            }],
        }
    }

    /// Encode a Git proposal with deliberately independent transport identity.
    fn candidate() -> Vec<u8> {
        serde_json::to_vec(&Proposal {
            schema_version: SCHEMA_VERSION,
            request_id: "candidate-1".into(),
            action: Action::Git {
                repository_id: "repository".into(),
                target_ref: "refs/heads/reviewed".into(),
                expected_old_oid: OLD.into(),
                candidate_oid: NEW.into(),
            },
        })
        .unwrap()
    }

    /// Construct a positive test review with expiry independent of the approval.
    fn review<'a>(candidate: &'a str, action: &'a str) -> Review<'a> {
        Review {
            id: "review",
            revision: 1,
            reviewer: "validator",
            collector: "collector",
            candidate_sha256: candidate,
            action_sha256: action,
            evidence_sha256: EVIDENCE,
            accepted: true,
            expires_at: NOW + time::Duration::seconds(2),
        }
    }

    /// Approve canonical action bytes with a separate accountable fixture role.
    fn approval(binding: &str, context: &AdmissionContext) -> ApprovalBinding {
        ApprovalBinding {
            schema_version: SCHEMA_VERSION,
            action_digest: binding.into(),
            policy_digest: context.policy_digest.clone(),
            approver_id: "approver".into(),
        }
    }

    /// Assert a refusal without exposing candidate capabilities via Debug.
    fn refusal<T>(result: Result<T, AgentGuardError>) -> AgentGuardError {
        match result {
            Err(error) => error,
            Ok(_) => panic!("guard admitted a refused promotion"),
        }
    }

    #[test]
    fn rejects_unknown_fields_and_missing_sources_before_review() {
        let context = context();
        let raw = candidate();
        assert!(CollectedPromotion::from_candidate(&raw, "collector", &context).is_ok());
        let mut malformed: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        malformed["action"]["secret_extra"] = true.into();
        let error = refusal(CollectedPromotion::from_candidate(
            &serde_json::to_vec(&malformed).unwrap(),
            "collector",
            &context,
        ));
        assert_eq!(error.code(), "q03-candidate-invalid");
        assert!(error.source().is_some());
        let mut context = context;
        context.sources.clear();
        assert_eq!(
            refusal(CollectedPromotion::from_candidate(
                &raw,
                "collector",
                &context
            ))
            .code(),
            "q03-collection-unattributed"
        );
    }

    #[test]
    fn review_binds_collector_raw_bytes_action_and_distinct_validator() {
        let context = context();
        let raw = candidate();
        let collect = || CollectedPromotion::from_candidate(&raw, "collector", &context).unwrap();
        let candidate_sha256 = collect().candidate_sha256().to_owned();
        let action_sha256 = collect().action_sha256().to_owned();
        let valid = review(&candidate_sha256, &action_sha256);
        assert!(collect().review(valid, NOW).is_ok());

        let mut same_canonical = raw.to_vec();
        same_canonical.push(b' ');
        let changed =
            CollectedPromotion::from_candidate(&same_canonical, "collector", &context).unwrap();
        assert_eq!(changed.action_sha256(), action_sha256);
        assert_eq!(
            refusal(changed.review(valid, NOW)).code(),
            "q03-review-binding-mismatch"
        );

        for (review, reason) in [
            (
                Review {
                    reviewer: "collector",
                    ..valid
                },
                "q03-role-conflict",
            ),
            (
                Review {
                    collector: "somebody-else",
                    ..valid
                },
                "q03-review-binding-mismatch",
            ),
            (
                Review {
                    accepted: false,
                    ..valid
                },
                "q03-review-refused",
            ),
            (
                Review {
                    action_sha256: EVIDENCE,
                    ..valid
                },
                "q03-review-binding-mismatch",
            ),
            (
                Review {
                    evidence_sha256: "",
                    ..valid
                },
                "q03-review-invalid",
            ),
        ] {
            assert_eq!(refusal(collect().review(review, NOW)).code(), reason);
        }
    }

    #[test]
    fn execution_requires_fresh_review_exact_approval_and_distinct_roles() {
        let context = context();
        let raw = candidate();
        let collect = || CollectedPromotion::from_candidate(&raw, "collector", &context).unwrap();
        let candidate_sha256 = collect().candidate_sha256().to_owned();
        let action_sha256 = collect().action_sha256().to_owned();
        let review = review(&candidate_sha256, &action_sha256);
        let binding = approval(&action_sha256, &context);
        let approval = || Approval {
            binding: &binding,
            review,
            expires_at: NOW + time::Duration::seconds(1),
        };
        let attempt = || collect().review(review, NOW).unwrap();
        let calls = Cell::new(0);
        let reference = Cell::new(OLD.to_owned());
        let receiver = |proposal: &Proposal, _: &AdmissionContext| {
            let Action::Git {
                expected_old_oid,
                candidate_oid,
                ..
            } = &proposal.action
            else {
                panic!("unexpected domain");
            };
            calls.set(calls.get() + 1);
            let observed = reference.take();
            reference.set(observed.clone());
            assert_eq!(observed, *expected_old_oid);
            reference.set(candidate_oid.clone());
        };
        attempt()
            .execute(&context, approval(), NOW, receiver)
            .unwrap();
        assert_eq!(calls.replace(0), 1);

        let stale_review = Approval {
            review: Review {
                revision: 2,
                ..review
            },
            ..approval()
        };
        assert_eq!(
            refusal(attempt().execute(&context, stale_review, NOW, receiver)).code(),
            "q03-review-stale"
        );
        let expired = approval();
        let expires_at = expired.expires_at;
        assert_eq!(
            refusal(attempt().execute(&context, expired, expires_at, receiver)).code(),
            "q03-approval-expired"
        );
        let mut altered_context = context.clone();
        altered_context.sources[0].digest = "e".repeat(64);
        assert_eq!(
            refusal(attempt().execute(&altered_context, approval(), NOW, receiver)).code(),
            "q03-approval-binding-mismatch"
        );
        altered_context.principal_id = "validator".into();
        assert_eq!(
            refusal(attempt().execute(&altered_context, approval(), NOW, receiver)).code(),
            "q03-role-conflict"
        );
        let self_approved = ApprovalBinding {
            approver_id: "executor".into(),
            ..binding.clone()
        };
        let invalid = Approval {
            binding: &self_approved,
            ..approval()
        };
        assert_eq!(
            refusal(attempt().execute(&context, invalid, NOW, receiver)).code(),
            "q03-role-conflict"
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(reference.take(), NEW);
    }

    #[test]
    fn handoff_diagnostics_report_the_guard_without_interpreting_the_receiver() {
        let context = context();
        let raw = candidate();
        let collect = || CollectedPromotion::from_candidate(&raw, "collector", &context).unwrap();
        let candidate_sha256 = collect().candidate_sha256().to_owned();
        let action_sha256 = collect().action_sha256().to_owned();
        let review = review(&candidate_sha256, &action_sha256);
        let binding = approval(&action_sha256, &context);
        let attempt = || collect().review(review, NOW).unwrap();
        let approval = || Approval {
            binding: &binding,
            review,
            expires_at: NOW + time::Duration::seconds(1),
        };
        let mut journal = Vec::new();
        let mut console = Vec::new();
        let calls = Cell::new(0);
        let (result, diagnostics) = attempt().execute_with_diagnostics(
            &context,
            approval(),
            NOW,
            |_, _| {
                calls.set(calls.get() + 1);
                Err::<(), _>(std::io::Error::other("private receiver result"))
            },
            &mut journal,
            &mut console,
        );
        assert_eq!(calls.get(), 1);
        assert!(diagnostics.journal.is_none() && diagnostics.console.is_none());
        assert_eq!(
            result.unwrap().unwrap_err().to_string(),
            "private receiver result"
        );
        assert_eq!(
            journal,
            b"INFO biba-git-handoff: q03-receiver-returned: verify the receiver outcome before claiming a Git effect\n"
        );
        assert_eq!(
            console,
            b"q03-receiver-returned: verify the receiver outcome before claiming a Git effect\n"
        );

        journal.clear();
        console.clear();
        let (result, diagnostics) = attempt().execute_with_diagnostics(
            &context,
            approval(),
            approval().expires_at,
            |_, _| panic!("the expired approval must not reach the receiver"),
            &mut journal,
            &mut console,
        );
        assert_eq!(refusal(result).code(), "q03-approval-expired");
        assert!(diagnostics.journal.is_none() && diagnostics.console.is_none());
        assert_eq!(journal, b"WARN biba-git-handoff: q03-approval-expired\n");
        assert_eq!(console, b"q03-approval-expired\n");
    }

    /// Failed diagnostic writes preserve both the typed receiver result and a
    /// refusal before dispatch. The fixture never performs a Git operation.
    #[test]
    fn handoff_diagnostic_output_failures_preserve_receiver_and_refusal() {
        use std::io;

        let context = context();
        let raw = candidate();
        let collect = || CollectedPromotion::from_candidate(&raw, "collector", &context).unwrap();
        let candidate_sha256 = collect().candidate_sha256().to_owned();
        let action_sha256 = collect().action_sha256().to_owned();
        let review = review(&candidate_sha256, &action_sha256);
        let binding = approval(&action_sha256, &context);
        let attempt = || collect().review(review, NOW).unwrap();
        let approval = || Approval {
            binding: &binding,
            review,
            expires_at: NOW + time::Duration::seconds(1),
        };
        let calls = Cell::new(0);
        let receiver = |_: &Proposal, _: &AdmissionContext| {
            calls.set(calls.get() + 1);
            Err::<(), _>(io::Error::other("private synthetic receiver result"))
        };
        let check_receipt = |result: Result<io::Result<()>, AgentGuardError>| {
            let error = result.unwrap().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Other);
            assert_eq!(error.to_string(), "private synthetic receiver result");
            assert_eq!(calls.replace(0), 1);
        };

        let mut closed_journal: &mut [u8] = &mut [];
        let (result, diagnostics) = attempt().execute_with_diagnostics(
            &context,
            approval(),
            NOW,
            receiver,
            &mut closed_journal,
            &mut io::stderr().lock(),
        );
        check_receipt(result);
        assert!(diagnostics.console.is_none());
        assert_eq!(diagnostics.journal.unwrap().kind(), io::ErrorKind::WriteZero);

        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let mut closed_console: &mut [u8] = &mut [];
        let (result, diagnostics) = attempt().execute_with_diagnostics(
            &context,
            approval(),
            NOW,
            receiver,
            &mut journal,
            &mut closed_console,
        );
        check_receipt(result);
        assert!(diagnostics.journal.is_none());
        assert_eq!(diagnostics.console.unwrap().kind(), io::ErrorKind::WriteZero);
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"INFO biba-git-handoff: q03-receiver-returned: verify the receiver outcome before claiming a Git effect\n"
        );

        let (result, diagnostics) = attempt().execute_with_diagnostics(
            &context,
            approval(),
            approval().expires_at,
            receiver,
            &mut closed_journal,
            &mut closed_console,
        );
        assert_eq!(refusal(result).code(), "q03-approval-expired");
        assert_eq!(calls.get(), 0);
        assert_eq!(diagnostics.journal.unwrap().kind(), io::ErrorKind::WriteZero);
        assert_eq!(diagnostics.console.unwrap().kind(), io::ErrorKind::WriteZero);
    }
}
