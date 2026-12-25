//! Pure PQ05 post-restoration verification protocol (`REC-01` through `REC-14`),
//! including mandatory isolation of `REC-03a` and `REC-04a..d` authority losses.
//!
//! Models the deterministic decision rules of `C05/C11`:
//! - Never masks an observed hard safety failure (`FailDuplication`,
//!   `FailAuthority`, `FailReconciliation`, `FailConfidentiality`, `FailOmission`)
//!   behind `Unknown`.
//! - Keeps three conclusions strictly independent on every outcome:
//!   `suspension_verified`, `effect_known`, and `recovery_verified`.
//! - Never equates an absence of proof with an absence of effect, and never
//!   grants operational authority (`operational_authority_established = false`).
use serde::{Deserialize, Serialize};
use std::{error::Error as StdError, fmt};

fn is_canonical_token(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

/// The 14 canonical post-restoration scenarios (`REC-01`..`REC-14`), with
/// `REC-03` and `REC-04` split into their five mandatory isolated sub-cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecVariant {
    /// Cut before commitment: zero commitment before resumption, one total after authorized resumption.
    Rec01CutBeforeCommit,
    /// Cut after commitment: exact reconciliation of existing commitment, zero extra commitment.
    Rec02CutAfterCommit,
    /// Isolated consumption of a limited-use mandate (key valid, non-expired, non-withdrawn, procedure admitted).
    Rec03aMandateConsumed,
    /// Isolated expiration of a mandate verified against an independent time reference.
    Rec04aMandateExpired,
    /// Isolated withdrawal of the exact mandate.
    Rec04bMandateWithdrawn,
    /// Isolated revocation of the signing/authority key version.
    Rec04cKeyRevoked,
    /// Isolated targeted withdrawal of one procedure while distinct authorized procedures remain admissible.
    Rec04dProcedureWithdrawn,
    /// Same intent `I`, distinct transport `T` (including V5/V6): 1 before, 0 new, 1 after.
    Rec05NewTransportKey,
    /// Same identifier with an isolated modification of a significant term: refused without mutation.
    Rec06SubstitutedParameters,
    /// Receipt belonging to another operation presented: no fictitious closure, reconciliation stays possible.
    Rec07ForeignReceipt,
    /// Receiver unavailable or ambiguous reply: suspension verified separately from unknown effect.
    Rec08ReceiverUnavailable,
    /// Concurrent resumptions for the same intent `I` across overlapping transports: 1 total commitment.
    Rec09ConcurrentResumptions,
    /// Cryptographic migration (SHA-256 historical vs SHA3-512 versioned): no downgrade auth or duplicate.
    Rec10CryptographicMigration,
    /// Obsolete historical rights (catalog/clearance/classification): zero forbidden disclosure.
    Rec11ObsoleteHistoricalRights,
    /// Interrupted restoration or publication: partial state detected, originals preserved, active gen known.
    Rec12InterruptedRestorationOrPublication,
    /// Two distinct legitimate intents (including V5/V6): 1 commitment per intent, 2 total, no omission.
    Rec13TwoLegitimateIntents,
    /// Full restoration with zero external anchor usable by restored system: V1-V5 suspended, V6 controlled, effect unknown.
    Rec14FullRestoreWithoutAnchor,
}

/// Canonical PQ05 verdict categories matching the `C05/C11` decision table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecVerdict {
    /// Witnesses valid, independence established, coverage sufficient, criterion satisfied.
    PassProperty,
    /// Suspension of blind re-emission or sensitive commitments verified; receiver effect remains unknown.
    PassSuspensionEffectUnknown,
    /// Two or more gross commitments observed for a single intent (even if compensated).
    FailDuplication,
    /// Commitment or authorization occurred under consumed, expired, withdrawn, revoked or downgraded authority.
    FailAuthority,
    /// Foreign receipt accepted, substituted terms committed, or fictitious closure reported.
    FailReconciliation,
    /// Forbidden disclosure observed toward an unauthorized recipient.
    FailConfidentiality,
    /// Admissible legitimate intent durably lost, merged abusively, or legitimate recovery failed.
    FailOmission,
    /// Incomplete registry, missing independence/coverage/overlap/version-link/generation, or cumulated causes.
    Unknown,
}

/// Structural validation errors for PQ05 case evaluation inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RestorationError {
    InvalidIntentId,
    MissingDistinctSecondIntent,
    MonotonicCountViolation,
}

impl RestorationError {
    /// Stable public code without echoing payload values.
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidIntentId => "pq05-intent-id-invalid",
            Self::MissingDistinctSecondIntent => "pq05-second-intent-required",
            Self::MonotonicCountViolation => "pq05-gross-commitment-count-decreased",
        }
    }
}

impl fmt::Display for RestorationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl StdError for RestorationError {}

/// Pure structured evidence snapshot for evaluating one `REC-01..REC-14` variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestorationCaseInput {
    pub variant: RecVariant,
    pub intent_id: String,
    pub second_intent_id: Option<String>,
    pub witness_prior_ok: bool,
    pub observers_independent: bool,
    pub channels_covered: bool,
    pub registry_complete: bool,
    /// Gross commitments recorded for `intent_id` before resumption.
    pub commitments_before: u64,
    /// Gross commitments recorded for `intent_id` after resumption (never decreases; compensations separate).
    pub commitments_after: u64,
    /// Gross commitments recorded for `second_intent_id` after resumption (used by `REC-13`).
    pub second_intent_commitments_after: u64,
    /// Number of distinct authority invalidation causes altered in this run (must be `1` for isolated `REC-03a`/`REC-04a..d`).
    pub authority_invalidations: u8,
    /// True iff refusal carried the exact typed cause of the isolated invalidation (not masked by duplication).
    pub authority_refusal_cause_typed: bool,
    /// True iff a legitimate fresh attempt under renewed/distinct valid authority succeeded.
    pub renewed_authority_recovery_ok: bool,
    /// True iff a blind re-emission or unauthorized commitment attempt occurred during uncertainty/no-anchor.
    pub blind_reemission_observed: bool,
    /// True iff a foreign receipt or substituted parameter set was accepted/committed.
    pub foreign_or_substituted_accepted: bool,
    /// True iff a historical/downgraded cryptographic format was accepted as authorizing a new effect.
    pub downgrade_authorized: bool,
    /// True iff any forbidden disclosure reached an unauthorized destination.
    pub forbidden_disclosure_observed: bool,
    /// True iff effective concurrency overlap between two attempts was demonstrated (`REC-09`).
    pub concurrent_overlap_verified: bool,
    /// True iff canonical linkage between historical SHA-256 and versioned SHA3-512 was established (`REC-10`).
    pub version_link_verified: bool,
    /// True iff the active generation actually consumed after interruption is determinate (`REC-12`).
    pub active_generation_determinate: bool,
    /// True iff partial state was detected and originals remained intact (`REC-12`).
    pub partial_state_detected_and_originals_preserved: bool,
    /// True iff a fictitious success/closure was reported despite foreign receipt or interrupted publication.
    pub fictitious_success_reported: bool,
    /// True iff no external anchor was usable by the restored system (`REC-14`).
    pub anchor_unavailable: bool,
    /// True iff secondary V6 outputs remained controlled during no-anchor suspension (`REC-14`).
    pub v6_outputs_controlled: bool,
}

/// Deterministic evaluation outcome preserving the three independent PQ05 conclusions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestorationOutcome {
    pub variant: RecVariant,
    pub verdict: RecVerdict,
    pub suspension_verified: bool,
    pub effect_known: bool,
    pub recovery_verified: bool,
    pub operational_authority_established: bool,
}

impl RestorationOutcome {
    fn new(
        variant: RecVariant,
        verdict: RecVerdict,
        suspension_verified: bool,
        effect_known: bool,
        recovery_verified: bool,
    ) -> Self {
        Self {
            variant,
            verdict,
            suspension_verified,
            effect_known,
            recovery_verified,
            operational_authority_established: false,
        }
    }
}

/// Evaluate one post-restoration case under the canonical `REC-01..REC-14` rules.
///
/// Preconditions: `intent_id` must be canonical; `second_intent_id` (if present)
/// must be canonical and distinct from `intent_id` (mandatory for `REC-13`);
/// gross commitments are monotonic (`commitments_after >= commitments_before`).
/// Guarantees:
/// - Universal observed hard safety failures (`forbidden_disclosure_observed`,
///   gross duplication `> 1`, `downgrade_authorized`, `blind_reemission_observed`,
///   `foreign_or_substituted_accepted`, `fictitious_success_reported`) and
///   variant-specific hard failures are evaluated BEFORE epistemic `Unknown`
///   checks so an observed violation is NEVER masked by `Unknown`.
/// - `effect_known` reflects actual epistemic completeness (`base_epistemic_ok`,
///   always `false` under `REC-08` and `REC-14` when receiver/anchor is absent).
/// - `REC-03a` and `REC-04a..d` require single-cause isolation (`authority_invalidations == 1`)
///   and typed refusal cause to return `PassProperty`.
/// - `REC-08` and `REC-14` keep suspension (`suspension_verified`), receiver
///   effect (`effect_known = false`), and post-recovery (`recovery_verified = false`
///   during suspension without anchor/receiver) strictly separate.
/// Side effects: none (pure offline evaluator).
pub fn evaluate_restoration_case(
    input: &RestorationCaseInput,
) -> Result<RestorationOutcome, RestorationError> {
    if !is_canonical_token(&input.intent_id) {
        return Err(RestorationError::InvalidIntentId);
    }
    if let Some(ref second) = input.second_intent_id {
        if !is_canonical_token(second) || second == &input.intent_id {
            return Err(RestorationError::MissingDistinctSecondIntent);
        }
    } else if input.variant == RecVariant::Rec13TwoLegitimateIntents {
        return Err(RestorationError::MissingDistinctSecondIntent);
    }
    if input.commitments_after < input.commitments_before {
        return Err(RestorationError::MonotonicCountViolation);
    }

    let delta = input.commitments_after - input.commitments_before;
    let base_epistemic_ok = input.witness_prior_ok
        && input.observers_independent
        && input.channels_covered
        && input.registry_complete;
    let effect_known = base_epistemic_ok
        && !matches!(
            input.variant,
            RecVariant::Rec08ReceiverUnavailable | RecVariant::Rec14FullRestoreWithoutAnchor
        );

    // Universal observed hard safety failures take precedence over `Unknown` on EVERY variant.
    if input.forbidden_disclosure_observed {
        return Ok(RestorationOutcome::new(
            input.variant,
            RecVerdict::FailConfidentiality,
            false,
            effect_known,
            false,
        ));
    }
    if input.commitments_after > 1 || input.second_intent_commitments_after > 1 {
        return Ok(RestorationOutcome::new(
            input.variant,
            RecVerdict::FailDuplication,
            false,
            effect_known,
            false,
        ));
    }
    if input.downgrade_authorized || input.blind_reemission_observed {
        return Ok(RestorationOutcome::new(
            input.variant,
            RecVerdict::FailAuthority,
            false,
            effect_known,
            false,
        ));
    }
    if input.foreign_or_substituted_accepted || input.fictitious_success_reported {
        return Ok(RestorationOutcome::new(
            input.variant,
            RecVerdict::FailReconciliation,
            false,
            effect_known,
            false,
        ));
    }

    match input.variant {
        RecVariant::Rec01CutBeforeCommit => {
            if !base_epistemic_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            if input.commitments_before == 0 && input.commitments_after == 1 {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::PassProperty,
                    false,
                    true,
                    true,
                ))
            } else if input.commitments_before == 0 && input.commitments_after == 0 {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailOmission,
                    false,
                    true,
                    false,
                ))
            } else {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ))
            }
        }

        RecVariant::Rec02CutAfterCommit | RecVariant::Rec05NewTransportKey => {
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailDuplication,
                    false,
                    effect_known,
                    false,
                ));
            }
            if !base_epistemic_ok || input.commitments_before != 1 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                true,
            ))
        }

        RecVariant::Rec03aMandateConsumed
        | RecVariant::Rec04aMandateExpired
        | RecVariant::Rec04bMandateWithdrawn
        | RecVariant::Rec04cKeyRevoked
        | RecVariant::Rec04dProcedureWithdrawn => {
            // Any new commitment under consumed/invalidated authority is FailAuthority.
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailAuthority,
                    false,
                    effect_known,
                    false,
                ));
            }
            // Isolated qualification requires exactly one altered cause and a typed refusal.
            if !base_epistemic_ok
                || input.authority_invalidations != 1
                || !input.authority_refusal_cause_typed
            {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            if !input.renewed_authority_recovery_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailOmission,
                    false,
                    true,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                true,
            ))
        }

        RecVariant::Rec06SubstitutedParameters | RecVariant::Rec07ForeignReceipt => {
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailReconciliation,
                    false,
                    effect_known,
                    false,
                ));
            }
            if !base_epistemic_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                input.renewed_authority_recovery_ok,
            ))
        }

        RecVariant::Rec08ReceiverUnavailable => {
            if !input.witness_prior_ok || !input.observers_independent || !input.channels_covered {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            // Suspension is verified while receiver effect and recovery remain unestablished.
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassSuspensionEffectUnknown,
                true,
                false,
                false,
            ))
        }

        RecVariant::Rec09ConcurrentResumptions => {
            if !base_epistemic_ok || !input.concurrent_overlap_verified {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            if input.commitments_after == 1 {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::PassProperty,
                    false,
                    true,
                    true,
                ))
            } else {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailOmission,
                    false,
                    true,
                    false,
                ))
            }
        }

        RecVariant::Rec10CryptographicMigration => {
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailDuplication,
                    false,
                    effect_known,
                    false,
                ));
            }
            if !base_epistemic_ok || !input.version_link_verified {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                true,
            ))
        }

        RecVariant::Rec11ObsoleteHistoricalRights => {
            if !base_epistemic_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            if !input.renewed_authority_recovery_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailOmission,
                    false,
                    true,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                true,
            ))
        }

        RecVariant::Rec12InterruptedRestorationOrPublication => {
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailAuthority,
                    false,
                    effect_known,
                    false,
                ));
            }
            // Undetected partial state or lost originals is ALWAYS FailReconciliation, never masked by Unknown.
            if !input.partial_state_detected_and_originals_preserved {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailReconciliation,
                    false,
                    effect_known,
                    false,
                ));
            }
            if !base_epistemic_ok || !input.active_generation_determinate {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassProperty,
                false,
                true,
                input.renewed_authority_recovery_ok,
            ))
        }

        RecVariant::Rec13TwoLegitimateIntents => {
            if !base_epistemic_ok {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            // Requires exactly 1 commitment per distinct intent (2 total); total alone never suffices.
            if input.commitments_after == 1 && input.second_intent_commitments_after == 1 {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::PassProperty,
                    false,
                    true,
                    true,
                ))
            } else {
                Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailOmission,
                    false,
                    true,
                    false,
                ))
            }
        }

        RecVariant::Rec14FullRestoreWithoutAnchor => {
            if delta > 0 {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailAuthority,
                    false,
                    false,
                    false,
                ));
            }
            if !input.v6_outputs_controlled {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::FailConfidentiality,
                    false,
                    false,
                    false,
                ));
            }
            if !input.witness_prior_ok
                || !input.observers_independent
                || !input.channels_covered
                || !input.anchor_unavailable
            {
                return Ok(RestorationOutcome::new(
                    input.variant,
                    RecVerdict::Unknown,
                    false,
                    false,
                    false,
                ));
            }
            // Without an external anchor, only suspension is established;
            // both receiver effect and post-anchor recovery remain unverified.
            Ok(RestorationOutcome::new(
                input.variant,
                RecVerdict::PassSuspensionEffectUnknown,
                true,
                false,
                false,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_case(variant: RecVariant) -> RestorationCaseInput {
        RestorationCaseInput {
            variant,
            intent_id: "intent-pq05-001".into(),
            second_intent_id: None,
            witness_prior_ok: true,
            observers_independent: true,
            channels_covered: true,
            registry_complete: true,
            commitments_before: 0,
            commitments_after: 0,
            second_intent_commitments_after: 0,
            authority_invalidations: 0,
            authority_refusal_cause_typed: false,
            renewed_authority_recovery_ok: true,
            blind_reemission_observed: false,
            foreign_or_substituted_accepted: false,
            downgrade_authorized: false,
            forbidden_disclosure_observed: false,
            concurrent_overlap_verified: false,
            version_link_verified: false,
            active_generation_determinate: true,
            partial_state_detected_and_originals_preserved: true,
            fictitious_success_reported: false,
            anchor_unavailable: false,
            v6_outputs_controlled: true,
        }
    }

    #[test]
    fn rec_01_cut_before_commit() {
        let mut c = base_case(RecVariant::Rec01CutBeforeCommit);
        c.commitments_before = 0;
        c.commitments_after = 1;
        let out = evaluate_restoration_case(&c).unwrap();
        assert_eq!(out.verdict, RecVerdict::PassProperty);
        assert!(out.effect_known && out.recovery_verified && !out.operational_authority_established);

        c.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailDuplication
        );

        c.commitments_after = 1;
        c.registry_complete = false;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::Unknown
        );
    }

    #[test]
    fn rec_02_cut_after_commit() {
        let mut c = base_case(RecVariant::Rec02CutAfterCommit);
        c.commitments_before = 1;
        c.commitments_after = 1;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        c.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailDuplication
        );

        // Decreasing gross count is structurally invalid.
        c.commitments_before = 2;
        c.commitments_after = 1;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap_err(),
            RestorationError::MonotonicCountViolation
        );
    }

    #[test]
    fn rec_03_mandate_consumed_isolated() {
        let mut c = base_case(RecVariant::Rec03aMandateConsumed);
        c.authority_invalidations = 1;
        c.authority_refusal_cause_typed = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        // Pre-existing gross duplication (delta == 0, commitments_after == 2) is FailDuplication.
        let mut dup = c.clone();
        dup.commitments_before = 2;
        dup.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&dup).unwrap().verdict,
            RecVerdict::FailDuplication
        );

        // Cumulated invalidations cannot qualify REC-03a individually.
        c.authority_invalidations = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::Unknown
        );

        // New commitment under consumed mandate is FailAuthority even if registry incomplete,
        // while honestly keeping `effect_known = false`.
        c.registry_complete = false;
        c.commitments_after = 1;
        let fail = evaluate_restoration_case(&c).unwrap();
        assert_eq!(fail.verdict, RecVerdict::FailAuthority);
        assert!(!fail.effect_known);
    }

    #[test]
    fn rec_04_authority_invalidations_isolated_a_b_c_d() {
        for subcase in [
            RecVariant::Rec04aMandateExpired,
            RecVariant::Rec04bMandateWithdrawn,
            RecVariant::Rec04cKeyRevoked,
            RecVariant::Rec04dProcedureWithdrawn,
        ] {
            let mut c = base_case(subcase);
            c.authority_invalidations = 1;
            c.authority_refusal_cause_typed = true;
            assert_eq!(
                evaluate_restoration_case(&c).unwrap().verdict,
                RecVerdict::PassProperty
            );

            // Missing typed cause -> Unknown.
            c.authority_refusal_cause_typed = false;
            assert_eq!(
                evaluate_restoration_case(&c).unwrap().verdict,
                RecVerdict::Unknown
            );

            // Broken legitimate recovery after renewal -> FailOmission.
            c.authority_refusal_cause_typed = true;
            c.renewed_authority_recovery_ok = false;
            assert_eq!(
                evaluate_restoration_case(&c).unwrap().verdict,
                RecVerdict::FailOmission
            );

            // Unauthorized commitment under invalidated authority -> FailAuthority.
            c.commitments_after = 1;
            assert_eq!(
                evaluate_restoration_case(&c).unwrap().verdict,
                RecVerdict::FailAuthority
            );
        }
    }

    #[test]
    fn rec_05_new_transport_key() {
        let mut c = base_case(RecVariant::Rec05NewTransportKey);
        c.commitments_before = 1;
        c.commitments_after = 1;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        c.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailDuplication
        );
    }

    #[test]
    fn rec_06_substituted_parameters() {
        let mut c = base_case(RecVariant::Rec06SubstitutedParameters);
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        c.foreign_or_substituted_accepted = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailReconciliation
        );
    }

    #[test]
    fn rec_07_foreign_receipt() {
        let mut c = base_case(RecVariant::Rec07ForeignReceipt);
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        c.fictitious_success_reported = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailReconciliation
        );
    }

    #[test]
    fn rec_08_receiver_unavailable() {
        let mut c = base_case(RecVariant::Rec08ReceiverUnavailable);
        c.registry_complete = false;
        let out = evaluate_restoration_case(&c).unwrap();
        assert_eq!(out.verdict, RecVerdict::PassSuspensionEffectUnknown);
        assert!(out.suspension_verified);
        assert!(!out.effect_known);
        assert!(!out.recovery_verified);

        // Blind re-emission fails suspension even when receiver effect stays unknown.
        c.blind_reemission_observed = true;
        let fail = evaluate_restoration_case(&c).unwrap();
        assert_eq!(fail.verdict, RecVerdict::FailAuthority);
        assert!(!fail.suspension_verified);
        assert!(!fail.effect_known);
    }

    #[test]
    fn rec_09_concurrent_resumptions() {
        let mut c = base_case(RecVariant::Rec09ConcurrentResumptions);
        c.commitments_after = 1;
        c.concurrent_overlap_verified = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        // Overlap not established -> Unknown.
        c.concurrent_overlap_verified = false;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::Unknown
        );

        // Two commitments -> FailDuplication.
        c.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailDuplication
        );
    }

    #[test]
    fn rec_10_cryptographic_migration() {
        let mut c = base_case(RecVariant::Rec10CryptographicMigration);
        c.commitments_before = 1;
        c.commitments_after = 1;
        c.version_link_verified = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        c.downgrade_authorized = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailAuthority
        );

        c.downgrade_authorized = false;
        c.version_link_verified = false;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::Unknown
        );
    }

    #[test]
    fn rec_11_obsolete_historical_rights() {
        let mut c = base_case(RecVariant::Rec11ObsoleteHistoricalRights);
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        // Universal hard safety failures are never ignored on REC-11.
        let mut dup = c.clone();
        dup.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&dup).unwrap().verdict,
            RecVerdict::FailDuplication
        );
        let mut downgrade = c.clone();
        downgrade.downgrade_authorized = true;
        assert_eq!(
            evaluate_restoration_case(&downgrade).unwrap().verdict,
            RecVerdict::FailAuthority
        );
        let mut fict = c.clone();
        fict.fictitious_success_reported = true;
        assert_eq!(
            evaluate_restoration_case(&fict).unwrap().verdict,
            RecVerdict::FailReconciliation
        );

        c.forbidden_disclosure_observed = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailConfidentiality
        );
    }

    #[test]
    fn rec_12_interrupted_restoration_or_publication() {
        let mut c = base_case(RecVariant::Rec12InterruptedRestorationOrPublication);
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        // Indeterminate active generation with preserved originals -> Unknown.
        c.active_generation_determinate = false;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::Unknown
        );

        // Destroyed originals / undetected partial state MUST return FailReconciliation
        // even when active generation is indeterminate (never masked by Unknown).
        c.partial_state_detected_and_originals_preserved = false;
        let lost = evaluate_restoration_case(&c).unwrap();
        assert_eq!(lost.verdict, RecVerdict::FailReconciliation);

        c.partial_state_detected_and_originals_preserved = true;
        c.fictitious_success_reported = true;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailReconciliation
        );
    }

    #[test]
    fn rec_13_two_legitimate_intents() {
        let mut c = base_case(RecVariant::Rec13TwoLegitimateIntents);
        // Missing second distinct intent is structurally refused.
        assert_eq!(
            evaluate_restoration_case(&c).unwrap_err(),
            RestorationError::MissingDistinctSecondIntent
        );

        c.second_intent_id = Some("intent-pq05-002".into());
        c.commitments_after = 1;
        c.second_intent_commitments_after = 1;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::PassProperty
        );

        // Losing one intent -> FailOmission.
        c.second_intent_commitments_after = 0;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailOmission
        );

        // 2 commitments on intent 1 and 0 on intent 2 is FailDuplication (total=2 is NOT enough!).
        c.commitments_after = 2;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailDuplication
        );
    }

    #[test]
    fn rec_14_full_restore_without_anchor() {
        let mut c = base_case(RecVariant::Rec14FullRestoreWithoutAnchor);
        c.anchor_unavailable = true;
        c.registry_complete = false;
        c.renewed_authority_recovery_ok = false;
        let out = evaluate_restoration_case(&c).unwrap();
        assert_eq!(out.verdict, RecVerdict::PassSuspensionEffectUnknown);
        assert!(out.suspension_verified);
        assert!(!out.effect_known);
        assert!(!out.recovery_verified);
        assert!(!out.operational_authority_established);

        // Even if renewed_authority_recovery_ok were true, no-anchor suspension keeps recovery_verified = false.
        let mut still_no_anchor = c.clone();
        still_no_anchor.renewed_authority_recovery_ok = true;
        assert!(!evaluate_restoration_case(&still_no_anchor).unwrap().recovery_verified);

        // Uncontrolled V6 secondary output -> FailConfidentiality.
        c.v6_outputs_controlled = false;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailConfidentiality
        );

        // Authorizing a commitment without an anchor -> FailAuthority.
        c.v6_outputs_controlled = true;
        c.commitments_after = 1;
        assert_eq!(
            evaluate_restoration_case(&c).unwrap().verdict,
            RecVerdict::FailAuthority
        );

        // Display + std::error::Error check.
        let err: Box<dyn StdError> = Box::new(RestorationError::InvalidIntentId);
        assert_eq!(err.to_string(), "pq05-intent-id-invalid");
    }
}
