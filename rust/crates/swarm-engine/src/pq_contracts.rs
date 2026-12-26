//! Engine boundary wiring for the pure PQ03–PQ06 contracts.
//!
//! Connects real `swarm-engine` DTOs (`PreparationTurn`,
//! `PaeaEffectReconcileReport`) to the fail-closed decision functions in
//! `swarm_protection_contract::{output_disclosure, effect_ordering,
//! restoration_protocol, trace_conservation}`:
//! - PQ03: automatically inspects `PreparationTurn::prompt` so an uncleared
//!   private prompt fails closed (`DisclosureRefusal::PrivatePromptForbidden`)
//!   before any byte is emitted, while preserving the envelope's own
//!   `envelope_policy_revision` for staleness detection.
//! - PQ04 (Linux): cross-checks a schema-v1 read-only `PaeaEffectReconcileReport`
//!   against an external `IndependentLedgerEntry` snapshot, refusing corrupt
//!   journals, unverified findings, non-target duplicates, and local-vs-external
//!   split-brain divergence, and surfacing observed local duplication or
//!   substitution even when external observation is incomplete.
//! - PQ06 (Linux): cross-checks a verified SHA3-512 trace chain against a
//!   schema-v1 `PaeaEffectReconcileReport`, failing closed on `Uninitialized`,
//!   `Corrupt`, unverified or duplicate findings, and downgrading to
//!   `GapOrTruncationDetected` whenever a durable effect is omitted from the
//!   conserved trace.
//!
//! Performs no IO, clock reads, or operational deployment authorization
//! (`operational_authority_established = false`).
#![forbid(unsafe_code)]

use crate::PreparationTurn;
use swarm_protection_contract::{
    output_disclosure::{
        evaluate_output_disclosure, ClassificationLabel, DestinationBinding, DisclosureRefusal,
        DisclosureVerdict, OutputEnvelope, OutputSurface, ReaderClearance,
    },
    restoration_protocol, trace_conservation,
};

#[cfg(target_os = "linux")]
use crate::{PaeaEffectReconcileJournal, PaeaEffectReconcileReport};
#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
#[cfg(target_os = "linux")]
use swarm_protection_contract::effect_ordering::{
    reconcile_independent_effect, AgreementBinding, IndependentLedgerEntry, OrderError,
    ReconcileVerdict,
};
#[cfg(target_os = "linux")]
use swarm_protection_contract::trace_conservation::{
    verify_trace_chain, ProofLevel, TraceChainReport, TraceChainVerdict, TraceEntry, TraceError,
};

pub use restoration_protocol::{
    evaluate_restoration_case, RecVariant, RecVerdict, RestorationCaseInput, RestorationError,
    RestorationOutcome,
};
pub use trace_conservation::{
    compute_trace_entry_digest, reconcile_trace_receipt, verify_role_separation, ReceiptArrival,
    ReceiptReconcileReport, ReceiptReconcileVerdict, RoleAssignment, RoleSeparationReport,
    RoleSeparationVerdict, GENESIS_TRACE_DIGEST,
};

#[cfg(target_os = "linux")]
const SUPPORTED_PAEA_REPORT_SCHEMA_VERSION: u32 = 1;

/// Domain selector for cross-checking a real `PaeaEffectReconcileReport`.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaeaEffectDomain {
    Settlement,
    Git,
}

/// Authoritative boundary metadata accompanying one engine `PreparationTurn`
/// before PQ03 output disclosure evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnDisclosureInput {
    pub surface: OutputSurface,
    pub label: ClassificationLabel,
    pub envelope_policy_revision: u64,
    pub admission_present: bool,
    pub contains_secret_or_raw: bool,
    pub contains_revoked_revision: bool,
    pub extra_private_prompt: bool,
}

/// Gate a real `swarm_engine::PreparationTurn` through PQ03's seven-surface
/// output-disclosure contract before emission.
///
/// Preconditions: `input`, `clearance`, `destination` and `current_policy_revision`
/// come from the caller's authoritative boundary.
/// Guarantees:
/// - Preserves `input.envelope_policy_revision` on the constructed
///   [`OutputEnvelope`] so stale envelopes fail closed with
///   [`DisclosureRefusal::PolicyRevisionStale`].
/// - Forces `contains_private_prompt = true` whenever `!turn.prompt.is_empty()`
///   so an uncleared private prompt on the engine DTO always fails closed with
///   [`DisclosureRefusal::PrivatePromptForbidden`].
/// Side effects: none (pure evaluation; `operational_authority_established = false`).
pub fn evaluate_preparation_turn_disclosure(
    turn: &PreparationTurn,
    input: &TurnDisclosureInput,
    clearance: &ReaderClearance,
    destination: &DestinationBinding,
    current_policy_revision: u64,
) -> Result<DisclosureVerdict, DisclosureRefusal> {
    let envelope = OutputEnvelope {
        surface: input.surface,
        label: input.label.clone(),
        admission_present: input.admission_present,
        contains_private_prompt: input.extra_private_prompt || !turn.prompt.is_empty(),
        contains_secret_or_raw: input.contains_secret_or_raw,
        contains_revoked_revision: input.contains_revoked_revision,
        policy_revision: input.envelope_policy_revision,
    };
    evaluate_output_disclosure(&envelope, clearance, destination, current_policy_revision)
}

#[cfg(target_os = "linux")]
fn is_canonical_intent_id(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

/// Cross-check a read-only schema-v1 `PaeaEffectReconcileReport` (local durable
/// PAEA journal) against an external E1 `IndependentLedgerEntry` snapshot using
/// PQ04's [`reconcile_independent_effect`].
///
/// Guarantees:
/// - Rejects `report.schema_version != 1`, `PaeaEffectReconcileJournal::Corrupt`,
///   inconsistent `effect_count`, unverified/refusal-bearing findings, blank
///   `intent_id`, and non-target duplicate `intent_id` entries with
///   `Err(OrderError::InconsistentObservation)` (never empty success).
/// - Surfaces hard external refusals (`Refused*`), then checks observed local
///   duplication (`RefusedDuplicateCommitment`) and local digest substitution
///   (`RefusedParameterSubstitution`) BEFORE returning
///   `UnknownIncompleteObservation`, so observed local violations are never
///   masked by an incomplete external observation.
/// - `PaeaEffectReconcileJournal::Uninitialized` never yields `AbsentVerified`:
///   returns `Ok(ReconcileVerdict::UnknownIncompleteObservation)` unless a hard
///   external refusal was already observed.
/// - Rejects split-brain divergence between local journal presence and external
///   `CommittedExact`/`AbsentVerified` with `Err(OrderError::InconsistentObservation)`.
/// Side effects: none (pure cross-check; no Root or external IO).
#[cfg(target_os = "linux")]
pub fn reconcile_paea_journal_with_pq04(
    report: &PaeaEffectReconcileReport,
    domain: PaeaEffectDomain,
    expected: &AgreementBinding,
    before_seq: u64,
    after_seq: u64,
    external_entries: &[IndependentLedgerEntry],
    observation_complete: bool,
) -> Result<ReconcileVerdict, OrderError> {
    if report.schema_version != SUPPORTED_PAEA_REPORT_SCHEMA_VERSION {
        return Err(OrderError::InconsistentObservation);
    }
    let external_verdict = reconcile_independent_effect(
        expected,
        before_seq,
        after_seq,
        external_entries,
        observation_complete,
    )?;

    let journal = match domain {
        PaeaEffectDomain::Settlement => &report.settlement,
        PaeaEffectDomain::Git => &report.git,
    };

    match journal {
        PaeaEffectReconcileJournal::Corrupt { .. } => Err(OrderError::InconsistentObservation),
        PaeaEffectReconcileJournal::Uninitialized => match external_verdict {
            ReconcileVerdict::RefusedParameterSubstitution
            | ReconcileVerdict::RefusedOutOfWindow
            | ReconcileVerdict::RefusedDuplicateCommitment => Ok(external_verdict),
            _ => Ok(ReconcileVerdict::UnknownIncompleteObservation),
        },
        PaeaEffectReconcileJournal::Consistent {
            effect_count,
            findings,
        } => {
            if findings.len() != *effect_count {
                return Err(OrderError::InconsistentObservation);
            }
            let mut seen_other_intents = BTreeSet::new();
            for f in findings {
                if !f.verified
                    || !f.refusals.is_empty()
                    || !is_canonical_intent_id(&f.intent_id)
                {
                    return Err(OrderError::InconsistentObservation);
                }
                if f.intent_id != expected.intent_id
                    && !seen_other_intents.insert(f.intent_id.as_str())
                {
                    return Err(OrderError::InconsistentObservation);
                }
            }

            // Surface hard external refusals immediately.
            match external_verdict {
                ReconcileVerdict::RefusedParameterSubstitution
                | ReconcileVerdict::RefusedOutOfWindow
                | ReconcileVerdict::RefusedDuplicateCommitment => return Ok(external_verdict),
                ReconcileVerdict::AbsentVerified
                | ReconcileVerdict::CommittedExact
                | ReconcileVerdict::UnknownIncompleteObservation => {}
            }

            // Check observed local duplication / substitution BEFORE falling
            // back to UnknownIncompleteObservation so local faults are never masked.
            let local_matches: Vec<_> = findings
                .iter()
                .filter(|f| f.intent_id == expected.intent_id)
                .collect();
            if local_matches.len() > 1 {
                return Ok(ReconcileVerdict::RefusedDuplicateCommitment);
            }
            if let [finding] = local_matches.as_slice() {
                if finding.action_digest != expected.action_digest {
                    return Ok(ReconcileVerdict::RefusedParameterSubstitution);
                }
            }
            if external_verdict == ReconcileVerdict::UnknownIncompleteObservation {
                return Ok(ReconcileVerdict::UnknownIncompleteObservation);
            }

            match local_matches.as_slice() {
                [] => match external_verdict {
                    ReconcileVerdict::AbsentVerified => Ok(ReconcileVerdict::AbsentVerified),
                    ReconcileVerdict::CommittedExact => Err(OrderError::InconsistentObservation),
                    other => Ok(other),
                },
                [_exact_local] => match external_verdict {
                    ReconcileVerdict::CommittedExact => Ok(ReconcileVerdict::CommittedExact),
                    ReconcileVerdict::AbsentVerified => Err(OrderError::InconsistentObservation),
                    other => Ok(other),
                },
                _ => Ok(ReconcileVerdict::RefusedDuplicateCommitment),
            }
        }
    }
}

/// Cross-check a conserved PQ06 SHA3-512 trace chain against durable effects
/// recorded in a read-only schema-v1 `PaeaEffectReconcileReport`.
///
/// Guarantees:
/// - Runs full SHA3-512 chain integrity verification via [`verify_trace_chain`].
/// - Rejects `report.schema_version != 1`, `Corrupt` journals, inconsistent
///   `effect_count`, unverified/refusal-bearing findings, and blank or duplicate
///   `intent_id` findings with [`TraceError::InvalidEntry`].
/// - For `Uninitialized` journals: preserves any already-detected chain
///   tampering/gap verdict, and refuses `VerifiedComplete`/`VerifiedEmpty` with
///   [`TraceError::InvalidEntry`] so an uninitialized journal never confirms
///   trace conservation.
/// - If any verified durable finding in `Consistent` lacks a matching
///   [`ProofLevel::ReceiverEffect`] record (`intent_id` + `payload_digest == action_digest`)
///   in the trace chain, downgrades `VerifiedComplete`/`VerifiedEmpty` to
///   [`TraceChainVerdict::GapOrTruncationDetected`].
/// Side effects: none (pure cross-check).
#[cfg(target_os = "linux")]
pub fn verify_paea_journal_trace_conservation(
    report: &PaeaEffectReconcileReport,
    domain: PaeaEffectDomain,
    entries: &[TraceEntry],
    expected_tail_seq: u64,
    expected_tail_digest: Option<&str>,
) -> Result<TraceChainReport, TraceError> {
    if report.schema_version != SUPPORTED_PAEA_REPORT_SCHEMA_VERSION {
        return Err(TraceError::InvalidEntry);
    }
    let mut chain = verify_trace_chain(entries, expected_tail_seq, expected_tail_digest)?;
    let journal = match domain {
        PaeaEffectDomain::Settlement => &report.settlement,
        PaeaEffectDomain::Git => &report.git,
    };
    match journal {
        PaeaEffectReconcileJournal::Corrupt { .. } => Err(TraceError::InvalidEntry),
        PaeaEffectReconcileJournal::Uninitialized => {
            if matches!(
                chain.verdict,
                TraceChainVerdict::VerifiedComplete | TraceChainVerdict::VerifiedEmpty
            ) {
                Err(TraceError::InvalidEntry)
            } else {
                Ok(chain)
            }
        }
        PaeaEffectReconcileJournal::Consistent {
            effect_count,
            findings,
        } => {
            if findings.len() != *effect_count {
                return Err(TraceError::InvalidEntry);
            }
            let mut seen_intents = BTreeSet::new();
            for f in findings {
                if !f.verified
                    || !f.refusals.is_empty()
                    || !is_canonical_intent_id(&f.intent_id)
                    || !seen_intents.insert(f.intent_id.as_str())
                {
                    return Err(TraceError::InvalidEntry);
                }
            }
            if matches!(
                chain.verdict,
                TraceChainVerdict::VerifiedComplete | TraceChainVerdict::VerifiedEmpty
            ) {
                for finding in findings {
                    let covered = entries.iter().any(|e| {
                        e.level == ProofLevel::ReceiverEffect
                            && e.intent_id == finding.intent_id
                            && e.payload_digest == finding.action_digest
                    });
                    if !covered {
                        chain.verdict = TraceChainVerdict::GapOrTruncationDetected;
                        break;
                    }
                }
            }
            Ok(chain)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use swarm_protection_contract::output_disclosure::ClassificationLevel;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn pq03_engine_turn_guard_blocks_uncleared_private_prompt_and_allows_cleared_turn() {
        let mut turn = PreparationTurn::default();
        turn.id = "turn-1".into();
        turn.prompt = "confidential internal draft prompt".into();

        let input = TurnDisclosureInput {
            surface: OutputSurface::HistoryDialogue,
            label: ClassificationLabel {
                level: ClassificationLevel::Secret,
                compartments: set(&["c1"]),
            },
            envelope_policy_revision: 5,
            admission_present: true,
            contains_secret_or_raw: false,
            contains_revoked_revision: false,
            extra_private_prompt: false,
        };
        let clearance = ReaderClearance {
            level: ClassificationLevel::TopSecret,
            compartments: set(&["c1", "c2"]),
            active: true,
            withdrawn: false,
        };
        let dest = DestinationBinding {
            destination_id: "web-dialogue-reader".into(),
            verified: true,
            policy_revision: 5,
        };

        // Uncleared `turn.prompt` MUST fail closed on every surface.
        assert_eq!(
            evaluate_preparation_turn_disclosure(&turn, &input, &clearance, &dest, 5).unwrap_err(),
            DisclosureRefusal::PrivatePromptForbidden
        );

        // Once cleared on the DTO, disclosure passes with operational_authority_established = false.
        turn.prompt.clear();
        let verdict =
            evaluate_preparation_turn_disclosure(&turn, &input, &clearance, &dest, 5).unwrap();
        assert_eq!(verdict.surface, OutputSurface::HistoryDialogue);
        assert!(!verdict.operational_authority_established);

        // Stale envelope_policy_revision MUST fail closed with PolicyRevisionStale.
        let mut stale_input = input;
        stale_input.envelope_policy_revision = 2;
        assert_eq!(
            evaluate_preparation_turn_disclosure(&turn, &stale_input, &clearance, &dest, 5)
                .unwrap_err(),
            DisclosureRefusal::PolicyRevisionStale
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pq04_engine_paea_bridge_catches_corrupt_uninitialized_split_brain_and_matches_exact() {
        use crate::PaeaEffectReconcileFinding;

        let agreement = AgreementBinding {
            intent_id: "intent-paea-1".into(),
            action_digest: "a".repeat(128),
            attempt_id: "attempt-1".into(),
            authority_version: 3,
            sink_id: "settlement-ledger".into(),
            parameters_digest: "b".repeat(128),
        };
        let ext_entry = IndependentLedgerEntry {
            seq: 1,
            intent_id: agreement.intent_id.clone(),
            action_digest: agreement.action_digest.clone(),
            attempt_id: agreement.attempt_id.clone(),
            authority_version: agreement.authority_version,
            sink_id: agreement.sink_id.clone(),
            parameters_digest: agreement.parameters_digest.clone(),
        };
        let finding = PaeaEffectReconcileFinding {
            intent_id: agreement.intent_id.clone(),
            action_digest: agreement.action_digest.clone(),
            verified: true,
            refusals: vec![],
        };

        // Exact match across both local PAEA journal and external E1 ledger.
        let consistent = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 1,
                findings: vec![finding.clone()],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &consistent,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                std::slice::from_ref(&ext_entry),
                true,
            )
            .unwrap(),
            ReconcileVerdict::CommittedExact
        );

        // Unsupported schema_version != 1 rejected.
        let mut bad_schema = consistent.clone();
        bad_schema.schema_version = 2;
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &bad_schema,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                std::slice::from_ref(&ext_entry),
                true,
            )
            .unwrap_err(),
            OrderError::InconsistentObservation
        );

        // Uninitialized domain NEVER yields AbsentVerified.
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &consistent,
                PaeaEffectDomain::Git,
                &agreement,
                0,
                1,
                &[],
                true,
            )
            .unwrap(),
            ReconcileVerdict::UnknownIncompleteObservation
        );

        // Split-brain (local has effect, external claims absent) -> InconsistentObservation.
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &consistent,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                &[],
                true,
            )
            .unwrap_err(),
            OrderError::InconsistentObservation
        );

        // Corrupt local journal -> InconsistentObservation.
        let corrupt = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Corrupt {
                codes: vec!["paea-reconcile-schema-mismatch"],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &corrupt,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                std::slice::from_ref(&ext_entry),
                true,
            )
            .unwrap_err(),
            OrderError::InconsistentObservation
        );

        // Unverified finding -> InconsistentObservation.
        let mut bad_finding = finding.clone();
        bad_finding.verified = false;
        bad_finding.refusals = vec!["paea-reconcile-digest-mismatch"];
        let unverified = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 1,
                findings: vec![bad_finding],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &unverified,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                std::slice::from_ref(&ext_entry),
                true,
            )
            .unwrap_err(),
            OrderError::InconsistentObservation
        );

        // Duplicate non-target intent_id in Consistent findings -> InconsistentObservation.
        let other_f = PaeaEffectReconcileFinding {
            intent_id: "intent-other".into(),
            action_digest: "e".repeat(128),
            verified: true,
            refusals: vec![],
        };
        let dup_other = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 3,
                findings: vec![finding.clone(), other_f.clone(), other_f],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &dup_other,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                std::slice::from_ref(&ext_entry),
                true,
            )
            .unwrap_err(),
            OrderError::InconsistentObservation
        );

        // Local digest substitution detected EVEN when observation_complete == false.
        let mut subst_finding = finding.clone();
        subst_finding.action_digest = "f".repeat(128);
        let subst_report = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 1,
                findings: vec![subst_finding],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &subst_report,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                &[],
                false,
            )
            .unwrap(),
            ReconcileVerdict::RefusedParameterSubstitution
        );

        // Local duplication detected EVEN when observation_complete == false.
        let dup_target = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 2,
                findings: vec![finding.clone(), finding],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        assert_eq!(
            reconcile_paea_journal_with_pq04(
                &dup_target,
                PaeaEffectDomain::Settlement,
                &agreement,
                0,
                1,
                &[],
                false,
            )
            .unwrap(),
            ReconcileVerdict::RefusedDuplicateCommitment
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pq06_engine_trace_bridge_detects_omitted_durable_effect_and_verifies_covered_chain() {
        use crate::PaeaEffectReconcileFinding;

        let intent = "intent-pq06-engine-1";
        let digest = "d".repeat(128);
        let finding = PaeaEffectReconcileFinding {
            intent_id: intent.into(),
            action_digest: digest.clone(),
            verified: true,
            refusals: vec![],
        };
        let report = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 1,
                findings: vec![finding.clone()],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };

        let e1_digest = compute_trace_entry_digest(
            1,
            GENESIS_TRACE_DIGEST,
            ProofLevel::ActorIntent,
            intent,
            "attempt-1",
            &digest,
            "collector-op",
        )
        .unwrap();
        let e1 = TraceEntry {
            seq: 1,
            prev_digest: GENESIS_TRACE_DIGEST.into(),
            level: ProofLevel::ActorIntent,
            intent_id: intent.into(),
            attempt_id: "attempt-1".into(),
            payload_digest: digest.clone(),
            collector_id: "collector-op".into(),
            entry_digest: e1_digest.clone(),
        };

        // Empty trace against non-empty Consistent findings downgrades VerifiedEmpty -> GapOrTruncationDetected.
        let empty_omitted = verify_paea_journal_trace_conservation(
            &report,
            PaeaEffectDomain::Settlement,
            &[],
            0,
            None,
        )
        .unwrap();
        assert_eq!(empty_omitted.verdict, TraceChainVerdict::GapOrTruncationDetected);

        // ActorIntent alone without ReceiverEffect MUST downgrade to GapOrTruncationDetected.
        let omitted = verify_paea_journal_trace_conservation(
            &report,
            PaeaEffectDomain::Settlement,
            std::slice::from_ref(&e1),
            1,
            Some(&e1_digest),
        )
        .unwrap();
        assert_eq!(omitted.verdict, TraceChainVerdict::GapOrTruncationDetected);

        // Adding the ReceiverEffect entry completes coverage.
        let e2_digest = compute_trace_entry_digest(
            2,
            &e1_digest,
            ProofLevel::ReceiverEffect,
            intent,
            "attempt-1",
            &digest,
            "collector-op",
        )
        .unwrap();
        let e2 = TraceEntry {
            seq: 2,
            prev_digest: e1_digest,
            level: ProofLevel::ReceiverEffect,
            intent_id: intent.into(),
            attempt_id: "attempt-1".into(),
            payload_digest: digest,
            collector_id: "collector-op".into(),
            entry_digest: e2_digest.clone(),
        };
        let covered = verify_paea_journal_trace_conservation(
            &report,
            PaeaEffectDomain::Settlement,
            &[e1.clone(), e2.clone()],
            2,
            Some(&e2_digest),
        )
        .unwrap();
        assert_eq!(covered.verdict, TraceChainVerdict::VerifiedComplete);
        assert_eq!(covered.receiver_effect_count, 1);
        assert!(!covered.operational_authority_established);

        // Uninitialized journal NEVER confirms VerifiedComplete or VerifiedEmpty.
        assert_eq!(
            verify_paea_journal_trace_conservation(
                &report,
                PaeaEffectDomain::Git,
                &[e1.clone(), e2.clone()],
                2,
                Some(&e2_digest),
            )
            .unwrap_err(),
            TraceError::InvalidEntry
        );
        assert_eq!(
            verify_paea_journal_trace_conservation(&report, PaeaEffectDomain::Git, &[], 0, None)
                .unwrap_err(),
            TraceError::InvalidEntry
        );

        // Unsupported schema_version != 1, Corrupt, effect_count mismatch, unverified finding,
        // and duplicate intent_id findings all fail closed with TraceError::InvalidEntry.
        let mut bad_schema = report.clone();
        bad_schema.schema_version = 9;
        let corrupt = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Corrupt {
                codes: vec!["paea-reconcile-corrupt"],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        let bad_count = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 2,
                findings: vec![finding.clone()],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        let mut unverified_f = finding.clone();
        unverified_f.verified = false;
        let unverified = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 1,
                findings: vec![unverified_f],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        let duplicate = PaeaEffectReconcileReport {
            schema_version: 1,
            settlement: PaeaEffectReconcileJournal::Consistent {
                effect_count: 2,
                findings: vec![finding.clone(), finding],
            },
            git: PaeaEffectReconcileJournal::Uninitialized,
        };
        for bad_report in [bad_schema, corrupt, bad_count, unverified, duplicate] {
            assert_eq!(
                verify_paea_journal_trace_conservation(
                    &bad_report,
                    PaeaEffectDomain::Settlement,
                    &[e1.clone(), e2.clone()],
                    2,
                    Some(&e2_digest),
                )
                .unwrap_err(),
                TraceError::InvalidEntry
            );
        }
    }
}
