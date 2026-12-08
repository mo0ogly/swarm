//! In-memory T2.02 pilot, compiled only in tests or with `test-fixtures`.
//! The sole output is a closed review decision. The fixture has no sink or
//! authority to release production data.

pub mod scoring;

use super::artifact::{DomainBound, Protected};
use std::marker::PhantomData;
use swarm_confidentiality::{ConfidentialityError, ExecutionDomain, Policy};

/// The only value this pilot can reveal after successful authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewDecision {
    Approve,
    ReviewRequired,
    Refuse,
}

/// Closed output preserving the marker of the input that was projected.
pub struct Projected<I> {
    decision: ReviewDecision,
    _integrity: PhantomData<I>,
}

impl<I> Projected<I> {
    /// Read the fixed-schema projection. No source bytes are carried here.
    pub fn decision(&self) -> ReviewDecision {
        self.decision
    }
}

/// A content-free refusal from the isolated projection policy.
#[derive(Debug, PartialEq, Eq)]
pub enum ProjectionRefusal {
    InvalidScope,
    WrongAuthority,
    WrongSource,
    WrongRecipient,
    ChangedRevision,
    Domain(ConfidentialityError),
}

/// Fixture authority for one borrowed source domain, recipient and revision.
pub struct Authority<'a> {
    domain: &'a ExecutionDomain,
    recipient: &'a str,
    revision: u64,
}

/// A capability that cannot outlive or be detached from its issuing instance.
pub struct Grant<'issuer, 'scope>(&'issuer Authority<'scope>);

impl<'scope> Authority<'scope> {
    /// Build an isolated authority from the fixture's attributed scope.
    /// The model refuses an empty recipient or zero policy revision.
    pub fn for_fixture(
        domain: &'scope ExecutionDomain,
        recipient: &'scope str,
        revision: u64,
    ) -> Result<Self, ProjectionRefusal> {
        if recipient.trim().is_empty() || revision == 0 {
            return Err(ProjectionRefusal::InvalidScope);
        }
        Ok(Self {
            domain,
            recipient,
            revision,
        })
    }

    /// Borrow this instance as an opaque grant for its fixed scope.
    pub fn grant(&self) -> Grant<'_, 'scope> {
        Grant(self)
    }

    /// Project only a review decision once the issuer, source domain, recipient
    /// and current policy revision match. No input bytes are read here. An error
    /// produces no projection. The integrity marker is carried through unchanged.
    pub fn project<I>(
        &self,
        source: &Protected<DomainBound<'_>, I>,
        grant: &Grant<'_, '_>,
        recipient: &str,
        policy: &Policy,
        revision: u64,
    ) -> Result<Projected<I>, ProjectionRefusal> {
        if !std::ptr::eq(self, grant.0) {
            return Err(ProjectionRefusal::WrongAuthority);
        }
        if !std::ptr::eq(self.domain, source.domain()) {
            return Err(ProjectionRefusal::WrongSource);
        }
        if recipient != self.recipient {
            return Err(ProjectionRefusal::WrongRecipient);
        }
        if revision != self.revision {
            return Err(ProjectionRefusal::ChangedRevision);
        }
        self.domain
            .check_output(policy, revision, Some(self.domain.output_classification()))
            .map_err(ProjectionRefusal::Domain)?;
        Ok(Projected {
            decision: ReviewDecision::ReviewRequired,
            _integrity: source.preserve_integrity(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoice_draft_pilot::artifact::{RestitutionChecked, Unchecked};
    use swarm_confidentiality::{Classification, Level};

    const RECIPIENT: &str = "review-fixture";
    const REVISION: u64 = 7;

    /// Prepare a fixture policy and source domain shared by the scope witnesses.
    fn context() -> (Policy, ExecutionDomain) {
        let label = Classification {
            level: "private".into(),
            compartments: Vec::new(),
        };
        let policy = Policy {
            schema_version: 1,
            levels: vec![Level {
                id: "private".into(),
                name_fr: "Privé".into(),
                name_en: "Private".into(),
            }],
            compartments: Vec::new(),
            clearances: [("fixture".into(), label.clone())].into(),
            preparation_quarantine: false,
            provider_internet_denied: false,
        };
        let domain = ExecutionDomain::prepare(&policy, REVISION, "fixture", &[Some(label)])
            .expect("valid fixture");
        (policy, domain)
    }

    /// Attribute synthetic terms without introducing a validator verdict.
    fn source(domain: &ExecutionDomain) -> Protected<DomainBound<'_>, Unchecked> {
        Protected::from_transcription("Invoice: demo\nCurrency: EUR\nAmount-cents: 7000")
            .unwrap()
            .bind(domain)
    }

    #[test]
    fn projection_keeps_the_source_validation_marker_and_only_the_decision() {
        let (policy, domain) = context();
        let authority = Authority::for_fixture(&domain, RECIPIENT, REVISION).unwrap();
        let grant = authority.grant();
        let unchecked: Projected<Unchecked> = authority
            .project(&source(&domain), &grant, RECIPIENT, &policy, REVISION)
            .unwrap();
        let checked = source(&domain).validate(|_| Ok(())).unwrap();
        let verified: Projected<RestitutionChecked> = authority
            .project(&checked, &grant, RECIPIENT, &policy, REVISION)
            .unwrap();
        assert_eq!(unchecked.decision(), ReviewDecision::ReviewRequired);
        assert_eq!(verified.decision(), ReviewDecision::ReviewRequired);
    }

    #[test]
    fn projection_requires_the_issuing_instance_and_same_source_domain() {
        let (policy, domain) = context();
        let authority = Authority::for_fixture(&domain, RECIPIENT, REVISION).unwrap();
        let other = Authority::for_fixture(&domain, RECIPIENT, REVISION).unwrap();
        let clone = domain.clone();
        let input = source(&domain);
        assert!(authority
            .project(&input, &authority.grant(), RECIPIENT, &policy, REVISION)
            .is_ok());
        assert_eq!(
            authority
                .project(&input, &other.grant(), RECIPIENT, &policy, REVISION)
                .err(),
            Some(ProjectionRefusal::WrongAuthority)
        );
        assert_eq!(
            authority
                .project(
                    &source(&clone),
                    &authority.grant(),
                    RECIPIENT,
                    &policy,
                    REVISION
                )
                .err(),
            Some(ProjectionRefusal::WrongSource)
        );
    }

    #[test]
    fn projection_revalidates_exact_recipient_revision_and_current_policy() {
        let (mut policy, domain) = context();
        let authority = Authority::for_fixture(&domain, RECIPIENT, REVISION).unwrap();
        let grant = authority.grant();
        let input = source(&domain);
        assert!(authority
            .project(&input, &grant, RECIPIENT, &policy, REVISION)
            .is_ok());
        assert_eq!(
            authority
                .project(&input, &grant, "different", &policy, REVISION)
                .err(),
            Some(ProjectionRefusal::WrongRecipient)
        );
        assert_eq!(
            authority
                .project(&input, &grant, RECIPIENT, &policy, REVISION + 1)
                .err(),
            Some(ProjectionRefusal::ChangedRevision)
        );
        policy.levels[0].name_en = "Updated".into();
        assert_eq!(
            authority
                .project(&input, &grant, RECIPIENT, &policy, REVISION)
                .err(),
            Some(ProjectionRefusal::Domain(
                ConfidentialityError::PolicyChanged
            ))
        );
    }

    #[test]
    fn scored_projection_has_the_three_documented_boundary_outcomes() {
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let authority = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        let grant = authority.grant();
        for (score, expected) in [
            (0, ReviewDecision::Approve),
            (29, ReviewDecision::Approve),
            (30, ReviewDecision::ReviewRequired),
            (69, ReviewDecision::ReviewRequired),
            (70, ReviewDecision::Refuse),
            (100, ReviewDecision::Refuse),
        ] {
            let scored = ScoredSource::for_fixture(source(&domain), score).unwrap();
            let projected: Projected<Unchecked> = authority
                .project(scored, &grant, RECIPIENT, &policy, REVISION)
                .unwrap();
            assert_eq!(projected.decision(), expected);
        }
    }

    #[test]
    fn scored_projection_refuses_invalid_configuration_and_foreign_grant() {
        use scoring::{ScoreRefusal, ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        for (review, reject) in [(0, 70), (30, 30), (70, 30), (30, 101)] {
            assert_eq!(
                Thresholds::new(review, reject).err(),
                Some(ScoreRefusal::InvalidThresholds)
            );
        }
        assert_eq!(
            ScoredSource::for_fixture(source(&domain), 101).err(),
            Some(ScoreRefusal::InvalidScore)
        );
        let make = |review, reject| {
            ScoringAuthority::for_fixture(
                &domain,
                RECIPIENT,
                REVISION,
                Thresholds::new(review, reject).unwrap(),
            )
            .unwrap()
        };
        let authority = make(30, 70);
        let other_config = make(20, 50);
        let input = ScoredSource::for_fixture(source(&domain), 60).unwrap();
        assert_eq!(
            authority
                .project(input, &other_config.grant(), RECIPIENT, &policy, REVISION)
                .err(),
            Some(ProjectionRefusal::WrongAuthority)
        );
        let input = ScoredSource::for_fixture(source(&domain), 60).unwrap();
        assert_eq!(
            authority
                .project(input, &authority.grant(), RECIPIENT, &policy, REVISION)
                .unwrap()
                .decision(),
            ReviewDecision::ReviewRequired
        );
    }

    #[test]
    fn typed_delivery_records_one_decision_only_at_the_approved_endpoint() {
        use scoring::delivery::{Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let authority = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let mut receiver = Receiver::for_fixture(&authority, &endpoint);
        let source = source(&domain).validate(|_| Ok(())).unwrap();
        let delivery = authority
            .authorize_delivery(
                ScoredSource::for_fixture(source, 29).unwrap(),
                &authority.grant(),
                &endpoint,
                &policy,
                REVISION,
            )
            .unwrap();
        assert!(receiver.decisions().is_empty());
        receiver.receive(delivery, &policy, REVISION).unwrap();
        assert_eq!(receiver.decisions(), &[ReviewDecision::Approve]);
    }

    #[test]
    fn typed_delivery_rejects_mismatched_instances_and_stale_policy_before_effect() {
        use scoring::delivery::{DeliveryRefusal, Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let build = || {
            ScoringAuthority::for_fixture(
                &domain,
                RECIPIENT,
                REVISION,
                Thresholds::new(30, 70).unwrap(),
            )
            .unwrap()
        };
        let authority = build();
        let other_authority = build();
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let other_endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let issue = || {
            let input = source(&domain).validate(|_| Ok(())).unwrap();
            authority
                .authorize_delivery(
                    ScoredSource::for_fixture(input, 70).unwrap(),
                    &authority.grant(),
                    &endpoint,
                    &policy,
                    REVISION,
                )
                .unwrap()
        };
        let mut wrong_authority = Receiver::for_fixture(&other_authority, &endpoint);
        let mut wrong_endpoint = Receiver::for_fixture(&authority, &other_endpoint);
        let mut receiver = Receiver::for_fixture(&authority, &endpoint);
        assert_eq!(
            wrong_authority.receive(issue(), &policy, REVISION),
            Err(DeliveryRefusal::WrongAuthority)
        );
        assert_eq!(
            wrong_endpoint.receive(issue(), &policy, REVISION),
            Err(DeliveryRefusal::WrongEndpoint)
        );
        assert_eq!(
            receiver.receive(issue(), &policy, REVISION + 1),
            Err(DeliveryRefusal::ChangedRevision)
        );
        let mut changed_policy = policy.clone();
        changed_policy.levels[0].name_en = "Updated".into();
        assert_eq!(
            receiver.receive(issue(), &changed_policy, REVISION),
            Err(DeliveryRefusal::Domain(ConfidentialityError::PolicyChanged)),
        );
        assert!(wrong_authority.decisions().is_empty());
        assert!(wrong_endpoint.decisions().is_empty());
        assert!(receiver.decisions().is_empty());
        receiver.receive(issue(), &policy, REVISION).unwrap();
        assert_eq!(
            receiver.receive(issue(), &policy, REVISION),
            Err(DeliveryRefusal::AlreadyReceived)
        );
        assert_eq!(receiver.decisions(), &[ReviewDecision::Refuse]);
    }

    #[test]
    fn public_receipt_has_fixed_size_and_omits_distinct_refusal_causes() {
        use scoring::delivery::observation::PublicReceipt;
        use scoring::delivery::{DeliveryRefusal, Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let authority = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let other_endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let issue = || {
            let input = source(&domain).validate(|_| Ok(())).unwrap();
            authority
                .authorize_delivery(
                    ScoredSource::for_fixture(input, 29).unwrap(),
                    &authority.grant(),
                    &endpoint,
                    &policy,
                    REVISION,
                )
                .unwrap()
        };
        let mut receiver = Receiver::for_fixture(&authority, &endpoint);
        let mut wrong = Receiver::for_fixture(&authority, &other_endpoint);
        let mismatch = wrong.receive_report(issue(), &policy, REVISION);
        let stale = receiver.receive_report(issue(), &policy, REVISION + 1);
        assert!(receiver.decisions().is_empty() && wrong.decisions().is_empty());
        assert_eq!(mismatch.diagnostic, Err(DeliveryRefusal::WrongEndpoint));
        assert_eq!(stale.diagnostic, Err(DeliveryRefusal::ChangedRevision));
        assert_eq!(mismatch.receipt, PublicReceipt::Unavailable);
        assert_eq!(mismatch.receipt.encode(), stale.receipt.encode());
        let admitted = receiver.receive_report(issue(), &policy, REVISION);
        assert_eq!(admitted.diagnostic, Ok(()));
        assert_eq!(admitted.receipt, PublicReceipt::Recorded);
        assert_eq!(
            admitted.receipt.encode().len(),
            stale.receipt.encode().len()
        );
        assert_eq!(receiver.decisions(), &[ReviewDecision::Approve]);
    }

    #[test]
    fn observed_public_receipt_distinguishes_completion_absence_and_missing_sample() {
        use scoring::delivery::observation::{Observation, PublicReceipt};
        use std::time::Duration;
        let elapsed = Duration::from_millis(12);
        assert_eq!(
            Observation::completed(PublicReceipt::Unavailable, elapsed),
            Observation::Completed {
                receipt: PublicReceipt::Unavailable,
                size_bytes: 1,
                elapsed,
            }
        );
        assert_ne!(
            Observation::Incomplete,
            Observation::Missing {
                observed_for: elapsed
            }
        );
    }

    #[test]
    fn history_replays_the_same_receipt_without_a_second_effect() {
        use scoring::delivery::history::AttemptHistory;
        use scoring::delivery::observation::PublicReceipt;
        use scoring::delivery::{Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let authority = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let issue = || {
            let input = source(&domain).validate(|_| Ok(())).unwrap();
            authority
                .authorize_delivery(
                    ScoredSource::for_fixture(input, 29).unwrap(),
                    &authority.grant(),
                    &endpoint,
                    &policy,
                    REVISION,
                )
                .unwrap()
        };
        let mut history = AttemptHistory::for_fixture(Receiver::for_fixture(&authority, &endpoint));
        let lost = history.record(issue(), &policy, REVISION);
        assert_eq!(lost, Some(PublicReceipt::Recorded));
        assert_eq!(history.replay(&endpoint, &policy, REVISION), lost);
        assert_eq!(history.record(issue(), &policy, REVISION), None);
        let mut journal = Vec::new();
        let mut console = Vec::new();
        let errors = history
            .write_operator_diagnostics(
                &authority.grant(),
                &policy,
                REVISION,
                &mut journal,
                &mut console,
            )
            .expect("recorded outcome for the current operator");
        assert!(errors.journal.is_none() && errors.console.is_none());
        assert_eq!(
            journal,
            b"INFO biba-attempt-history: delivery-recorded-in-fixture\n"
        );
        assert_eq!(console, b"delivery-recorded-in-fixture\n");
        assert_eq!(history.decisions(), &[ReviewDecision::Approve]);
    }

    #[test]
    fn history_rechecks_public_endpoint_and_operator_grant_before_readback() {
        use scoring::delivery::history::AttemptHistory;
        use scoring::delivery::observation::PublicReceipt;
        use scoring::delivery::{DeliveryRefusal, Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let make = || {
            ScoringAuthority::for_fixture(
                &domain,
                RECIPIENT,
                REVISION,
                Thresholds::new(30, 70).unwrap(),
            )
            .unwrap()
        };
        let authority = make();
        let foreign = make();
        let approved = Endpoint::for_fixture(RECIPIENT.into());
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let input = source(&domain).validate(|_| Ok(())).unwrap();
        let delivery = authority
            .authorize_delivery(
                ScoredSource::for_fixture(input, 29).unwrap(),
                &authority.grant(),
                &approved,
                &policy,
                REVISION,
            )
            .unwrap();
        let mut history = AttemptHistory::for_fixture(Receiver::for_fixture(&authority, &endpoint));
        let mut journal = Vec::new();
        let mut console = Vec::new();
        assert!(
            history
                .write_operator_diagnostics(
                    &authority.grant(),
                    &policy,
                    REVISION,
                    &mut journal,
                    &mut console
                )
                .is_none()
        );
        assert_eq!(
            history.record(delivery, &policy, REVISION),
            Some(PublicReceipt::Unavailable)
        );
        assert_eq!(
            history.replay(&endpoint, &policy, REVISION),
            Some(PublicReceipt::Unavailable)
        );
        assert_eq!(history.replay(&approved, &policy, REVISION), None);
        assert_eq!(history.replay(&endpoint, &policy, REVISION + 1), None);
        assert_eq!(
            history.operator_diagnostic(&authority.grant(), &policy, REVISION),
            Some(&Err(DeliveryRefusal::WrongEndpoint))
        );
        assert_eq!(
            history.operator_diagnostic(&foreign.grant(), &policy, REVISION),
            None
        );
        assert_eq!(
            history.operator_diagnostic(&authority.grant(), &policy, REVISION + 1),
            None
        );
        for (grant, revision) in [
            (foreign.grant(), REVISION),
            (authority.grant(), REVISION + 1),
        ] {
            assert!(
                history
                    .write_operator_diagnostics(
                        &grant,
                        &policy,
                        revision,
                        &mut journal,
                        &mut console
                    )
                    .is_none()
            );
        }
        assert!(journal.is_empty() && console.is_empty());
        let errors = history
            .write_operator_diagnostics(
                &authority.grant(),
                &policy,
                REVISION,
                &mut journal,
                &mut console,
            )
            .expect("recorded refusal for the current operator");
        assert!(errors.journal.is_none() && errors.console.is_none());
        assert_eq!(
            journal,
            b"WARN biba-attempt-history: delivery-refused-in-fixture\n"
        );
        assert_eq!(console, b"delivery-refused-in-fixture\n");
        assert!(history.decisions().is_empty());
    }

    #[test]
    fn closing_session_discards_pending_output_and_retains_recorded_effect() {
        use scoring::delivery::observation::PublicReceipt;
        use scoring::delivery::session::{ActiveSession, ReceiverAlreadyUsed};
        use scoring::delivery::{Endpoint, Receiver};
        use scoring::{ScoredSource, ScoringAuthority, Thresholds};
        let (policy, domain) = context();
        let authority = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        let endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let issue = || {
            let input = source(&domain).validate(|_| Ok(())).unwrap();
            authority
                .authorize_delivery(
                    ScoredSource::for_fixture(input, 29).unwrap(),
                    &authority.grant(),
                    &endpoint,
                    &policy,
                    REVISION,
                )
                .unwrap()
        };
        let open =
            || ActiveSession::open(Receiver::for_fixture(&authority, &endpoint), issue()).unwrap();
        let aborted = open().abort();
        assert!(aborted.history().decisions().is_empty());
        assert_eq!(aborted.history().replay(&endpoint, &policy, REVISION), None);
        let mut journal = Vec::new();
        let mut console = Vec::new();
        assert!(
            aborted
                .write_operator_diagnostics(
                    &authority.grant(),
                    &policy,
                    REVISION,
                    &mut journal,
                    &mut console
                )
                .is_none()
        );
        assert!(journal.is_empty() && console.is_empty());

        let (closed, lost_receipt) = open().finish(&policy, REVISION);
        assert_eq!(lost_receipt, Some(PublicReceipt::Recorded));
        assert_eq!(closed.history().decisions(), &[ReviewDecision::Approve]);
        assert_eq!(
            closed.history().replay(&endpoint, &policy, REVISION),
            lost_receipt
        );

        assert!(
            closed
                .write_operator_diagnostics(
                    &authority.grant(),
                    &policy,
                    REVISION + 1,
                    &mut journal,
                    &mut console
                )
                .is_none()
        );
        let foreign = ScoringAuthority::for_fixture(
            &domain,
            RECIPIENT,
            REVISION,
            Thresholds::new(30, 70).unwrap(),
        )
        .unwrap();
        assert!(
            closed
                .write_operator_diagnostics(
                    &foreign.grant(),
                    &policy,
                    REVISION,
                    &mut journal,
                    &mut console
                )
                .is_none()
        );
        assert!(journal.is_empty() && console.is_empty());
        let output = closed
            .write_operator_diagnostics(
                &authority.grant(),
                &policy,
                REVISION,
                &mut journal,
                &mut console,
            )
            .unwrap();
        assert!(output.journal.is_none() && output.console.is_none());
        assert_eq!(
            journal,
            b"INFO biba-closed-session: delivery-recorded-in-fixture\n"
        );
        assert_eq!(console, b"delivery-recorded-in-fixture\n");
        assert_eq!(closed.history().decisions(), &[ReviewDecision::Approve]);

        journal.clear();
        console.clear();
        let other_endpoint = Endpoint::for_fixture(RECIPIENT.into());
        let refused =
            ActiveSession::open(Receiver::for_fixture(&authority, &other_endpoint), issue())
                .unwrap()
                .finish(&policy, REVISION);
        assert_eq!(refused.1.unwrap().encode(), *b"0");
        let outputs = refused
            .0
            .write_operator_diagnostics(
                &authority.grant(),
                &policy,
                REVISION,
                &mut journal,
                &mut console,
            )
            .unwrap();
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(
            journal,
            b"WARN biba-closed-session: delivery-refused-in-fixture\n"
        );
        assert_eq!(console, b"delivery-refused-in-fixture\n");
        assert!(refused.0.history().decisions().is_empty());

        let mut used = Receiver::for_fixture(&authority, &endpoint);
        used.receive(issue(), &policy, REVISION).unwrap();
        let refusal = ActiveSession::open(used, issue())
            .err()
            .expect("an already used receiver refuses a new session");
        assert_eq!(refusal, ReceiverAlreadyUsed);
        journal.clear();
        console.clear();
        let outputs = refusal.write_operator_diagnostics(&mut journal, &mut console);
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(
            journal,
            b"WARN biba-session-open: delivery-session-receiver-already-used\n"
        );
        assert_eq!(console, b"delivery-session-receiver-already-used\n");
    }

    #[test]
    fn cadence_observes_one_latest_slot_without_duplicates_or_early_release() {
        use scoring::delivery::cadence::{Cadence, CadenceRefusal, Slot};
        use scoring::delivery::observation::PublicReceipt;
        use std::time::Duration;
        let ms = Duration::from_millis;
        let mut cadence = Cadence::new(ms(100), ms(500)).unwrap();
        cadence.enqueue(ms(120), PublicReceipt::Recorded).unwrap();
        let busy = cadence
            .enqueue(ms(121), PublicReceipt::Unavailable)
            .unwrap_err();
        assert_eq!(busy, CadenceRefusal::Busy);
        assert_eq!(cadence.advance(ms(599)), Ok(None));
        let regressed = cadence.advance(ms(598)).unwrap_err();
        assert_eq!(regressed, CadenceRefusal::RegressedTime);
        assert_eq!(
            cadence.advance(ms(1600)),
            Ok(Some(Slot {
                index: 3,
                skipped: 2,
                receipt: Some(PublicReceipt::Recorded)
            }))
        );
        assert_eq!(cadence.advance(ms(1600)), Ok(None));
        cadence
            .enqueue(ms(1600), PublicReceipt::Unavailable)
            .unwrap();
        assert_eq!(cadence.advance(ms(2099)), Ok(None));
        assert!(cadence.cancel());
        assert_eq!(
            cadence.advance(ms(2100)),
            Ok(Some(Slot {
                index: 4,
                skipped: 0,
                receipt: None
            }))
        );
        let zero = Cadence::new(ms(0), ms(0)).err().unwrap();
        assert_eq!(zero, CadenceRefusal::ZeroPeriod);
        for (refusal, code) in [
            (busy, "delivery-cadence-busy"),
            (regressed, "delivery-cadence-regressed-time"),
            (zero, "delivery-cadence-zero-period"),
        ] {
            let mut journal = Vec::new();
            let mut console = Vec::new();
            let errors = refusal.write_operator_diagnostics(&mut journal, &mut console);
            assert!(errors.journal.is_none() && errors.console.is_none());
            assert_eq!(
                journal,
                format!("WARN biba-delivery-cadence: {code}\n").as_bytes()
            );
            assert_eq!(console, format!("{code}\n").as_bytes());
        }
    }
}
