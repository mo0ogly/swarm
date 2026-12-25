//! Pure PQ04 exact-agreement binding, withdrawal-vs-commitment ordering, and
//! independent E1 receiver effect-ledger reconciliation.
//!
//! Enforces strict ordering between authority withdrawal and commitment without
//! assuming a shared mutable database:
//! - Effective withdrawal prior to any write start refuses with zero effect.
//! - Withdrawal after confirmed commitment preserves the prior effect while
//!   blocking any subsequent attempt under the withdrawn authority.
//! - Any already-started unconfirmed write or ambiguous sequence order returns
//!   an explicit unknown verdict requiring independent E1 reconciliation and
//!   forbidding blind replay.
//! - Independent effect-ledger reconciliation validates every ledger record,
//!   compares every bound agreement field against an external `(before, after]`
//!   ledger snapshot, and rejects missing, substituted, out-of-window,
//!   malformed or duplicated commitments.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, error::Error as StdError, fmt};

fn is_canonical_token(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn is_valid_hex_digest(s: &str) -> bool {
    (s.len() == 64 || s.len() == 128)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Exact canonical agreement terms bound to a single attempt and receiver sink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgreementBinding {
    pub intent_id: String,
    pub action_digest: String,
    pub attempt_id: String,
    pub authority_version: u64,
    pub sink_id: String,
    pub parameters_digest: String,
}

impl AgreementBinding {
    /// Validate structural representation of all binding fields.
    /// Canonical identifiers must be non-empty, trimmed and free of control chars;
    /// digests must be 64-hex (SHA-256) or 128-hex (SHA3-512) lowercase strings.
    pub fn validate(&self) -> Result<(), OrderError> {
        if !is_canonical_token(&self.intent_id)
            || !is_canonical_token(&self.attempt_id)
            || !is_canonical_token(&self.sink_id)
            || self.authority_version == 0
            || !is_valid_hex_digest(&self.action_digest)
            || !is_valid_hex_digest(&self.parameters_digest)
        {
            return Err(OrderError::InvalidBinding);
        }
        Ok(())
    }
}

/// Ordered sequence observation for one commitment attempt against withdrawal.
/// Post-genesis event sequence numbers (`commit_seq`, `withdrawal_seq`) must
/// be strictly positive (`>= 1`) when present.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitmentOrderObservation {
    pub agreement: AgreementBinding,
    pub write_started: bool,
    pub write_confirmed: bool,
    pub commit_seq: Option<u64>,
    pub withdrawal_seq: Option<u64>,
}

/// Deterministic ordering verdict between authority withdrawal and commitment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OrderVerdict {
    /// Authority is active and no write has started yet.
    ReadyToCommit,
    /// Write confirmed with no intervening withdrawal.
    CommittedAuthorized,
    /// Withdrawal took effect before any write started; zero effect guaranteed.
    RefusedWithdrawnBeforeCommit,
    /// Commitment confirmed strictly before withdrawal; prior effect preserved,
    /// no new attempt permitted under the withdrawn authority.
    CommittedPreservedPriorToWithdrawal,
    /// Order is ambiguous or write was started without verified safe ordering;
    /// blind replay is forbidden and independent E1 reconciliation is required.
    UnknownReconciliationRequired,
}

/// One immutable record from an independent E1 receiver effect ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndependentLedgerEntry {
    pub seq: u64,
    pub intent_id: String,
    pub action_digest: String,
    pub attempt_id: String,
    pub authority_version: u64,
    pub sink_id: String,
    pub parameters_digest: String,
}

impl IndependentLedgerEntry {
    /// Validate structural integrity of a single ledger record.
    pub fn validate(&self) -> Result<(), OrderError> {
        if self.seq == 0
            || !is_canonical_token(&self.intent_id)
            || !is_canonical_token(&self.attempt_id)
            || self.authority_version == 0
            || !is_canonical_token(&self.sink_id)
            || !is_valid_hex_digest(&self.action_digest)
            || !is_valid_hex_digest(&self.parameters_digest)
        {
            return Err(OrderError::InconsistentObservation);
        }
        Ok(())
    }
}

/// Verdict of reconciling an expected agreement against an independent ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReconcileVerdict {
    /// Complete validated observation confirms zero commitments for this intent.
    AbsentVerified,
    /// Exactly one commitment matching every bound field (`intent_id`,
    /// `action_digest`, `attempt_id`, `authority_version`, `sink_id`,
    /// `parameters_digest`) within `(before_seq, after_seq]`.
    CommittedExact,
    /// Ledger entry matches `intent_id` but altered action, attempt, authority
    /// version, sink, or parameters.
    RefusedParameterSubstitution,
    /// Ledger entry falls outside the observed `(before_seq, after_seq]` window.
    RefusedOutOfWindow,
    /// More than one commitment observed for the same `intent_id` (duplication).
    RefusedDuplicateCommitment,
    /// Observation is incomplete or sequence bounds are inverted; effect unknown.
    UnknownIncompleteObservation,
}

/// Structural validation errors for PQ04 inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OrderError {
    InvalidBinding,
    InconsistentObservation,
}

impl OrderError {
    /// Stable public code without echoing payload fields.
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidBinding => "pq04-agreement-binding-invalid",
            Self::InconsistentObservation => "pq04-order-observation-inconsistent",
        }
    }
}

impl fmt::Display for OrderError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl StdError for OrderError {}

/// Evaluate exact ordering between authority withdrawal and commitment.
///
/// Preconditions: `obs.agreement` must pass [`AgreementBinding::validate`];
/// `commit_seq` and `withdrawal_seq` must be `>= 1` when present;
/// `write_confirmed == true` requires `write_started == true` and
/// `commit_seq.is_some()`; `commit_seq.is_some()` requires `write_started == true`.
/// Errors: returns [`OrderError::InvalidBinding`] or
/// [`OrderError::InconsistentObservation`] on malformed inputs.
/// Guarantees: `RefusedWithdrawnBeforeCommit` is returned ONLY when
/// `!obs.write_started`; any already-started write with intervening or
/// preceding withdrawal returns `UnknownReconciliationRequired`.
/// Side effects: none (pure evaluation; confers no operational authority).
pub fn evaluate_commitment_order(
    obs: &CommitmentOrderObservation,
) -> Result<OrderVerdict, OrderError> {
    obs.agreement.validate()?;
    if obs.commit_seq == Some(0) || obs.withdrawal_seq == Some(0) {
        return Err(OrderError::InconsistentObservation);
    }
    if obs.write_confirmed && (!obs.write_started || obs.commit_seq.is_none()) {
        return Err(OrderError::InconsistentObservation);
    }
    if obs.commit_seq.is_some() && !obs.write_started {
        return Err(OrderError::InconsistentObservation);
    }

    match (obs.withdrawal_seq, obs.commit_seq) {
        (Some(w_seq), Some(c_seq)) => {
            if w_seq > c_seq && obs.write_confirmed {
                Ok(OrderVerdict::CommittedPreservedPriorToWithdrawal)
            } else {
                // `commit_seq.is_some()` implies `write_started == true`: even
                // when `w_seq < c_seq` and `!write_confirmed`, an in-flight
                // write cannot be downgraded to verified zero-effect without
                // independent E1 reconciliation.
                Ok(OrderVerdict::UnknownReconciliationRequired)
            }
        }
        (Some(_), None) => {
            if obs.write_started {
                Ok(OrderVerdict::UnknownReconciliationRequired)
            } else {
                Ok(OrderVerdict::RefusedWithdrawnBeforeCommit)
            }
        }
        (None, Some(_)) => {
            if obs.write_confirmed {
                Ok(OrderVerdict::CommittedAuthorized)
            } else {
                Ok(OrderVerdict::UnknownReconciliationRequired)
            }
        }
        (None, None) => {
            if obs.write_started {
                Ok(OrderVerdict::UnknownReconciliationRequired)
            } else {
                Ok(OrderVerdict::ReadyToCommit)
            }
        }
    }
}

/// Reconcile `expected` against an independent receiver ledger snapshot
/// observed across `(before_seq, after_seq]`.
///
/// Validates `expected` and every ledger entry (rejecting `seq == 0`, duplicate
/// `seq`, malformed IDs/digests or zero authority version with
/// [`OrderError::InconsistentObservation`]). Never treats an incomplete
/// observation as verified absence (`AbsentVerified`). Detects substitution on
/// any bound field, out-of-window entries, and duplicate commitments for the
/// same `intent_id`. Pure function: no IO.
pub fn reconcile_independent_effect(
    expected: &AgreementBinding,
    before_seq: u64,
    after_seq: u64,
    entries: &[IndependentLedgerEntry],
    observation_complete: bool,
) -> Result<ReconcileVerdict, OrderError> {
    expected.validate()?;
    let mut seen_seqs = BTreeSet::new();
    for entry in entries {
        entry.validate()?;
        if !seen_seqs.insert(entry.seq) {
            return Err(OrderError::InconsistentObservation);
        }
    }
    if !observation_complete || after_seq < before_seq {
        return Ok(ReconcileVerdict::UnknownIncompleteObservation);
    }
    let matched: Vec<&IndependentLedgerEntry> = entries
        .iter()
        .filter(|e| e.intent_id == expected.intent_id)
        .collect();
    match matched.as_slice() {
        [] => Ok(ReconcileVerdict::AbsentVerified),
        [entry] => {
            if entry.action_digest != expected.action_digest
                || entry.attempt_id != expected.attempt_id
                || entry.authority_version != expected.authority_version
                || entry.sink_id != expected.sink_id
                || entry.parameters_digest != expected.parameters_digest
            {
                return Ok(ReconcileVerdict::RefusedParameterSubstitution);
            }
            if entry.seq <= before_seq || entry.seq > after_seq {
                return Ok(ReconcileVerdict::RefusedOutOfWindow);
            }
            Ok(ReconcileVerdict::CommittedExact)
        }
        _ => Ok(ReconcileVerdict::RefusedDuplicateCommitment),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_agreement() -> AgreementBinding {
        AgreementBinding {
            intent_id: "intent-e1-001".into(),
            action_digest: "a".repeat(128),
            attempt_id: "attempt-1".into(),
            authority_version: 2,
            sink_id: "e1-inert-receiver".into(),
            parameters_digest: "b".repeat(128),
        }
    }

    #[test]
    fn pq04_withdrawal_ordering_covers_before_after_and_unknown() {
        let ag = sample_agreement();

        // Active, not started -> ReadyToCommit.
        assert_eq!(
            evaluate_commitment_order(&CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: false,
                write_confirmed: false,
                commit_seq: None,
                withdrawal_seq: None,
            })
            .unwrap(),
            OrderVerdict::ReadyToCommit
        );

        // Withdrawal before write starts -> RefusedWithdrawnBeforeCommit.
        assert_eq!(
            evaluate_commitment_order(&CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: false,
                write_confirmed: false,
                commit_seq: None,
                withdrawal_seq: Some(10),
            })
            .unwrap(),
            OrderVerdict::RefusedWithdrawnBeforeCommit
        );

        // Withdrawal strictly after confirmed commit -> preserves earlier effect.
        assert_eq!(
            evaluate_commitment_order(&CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: true,
                write_confirmed: true,
                commit_seq: Some(10),
                withdrawal_seq: Some(11),
            })
            .unwrap(),
            OrderVerdict::CommittedPreservedPriorToWithdrawal
        );

        // Already-started unconfirmed write with w_seq < c_seq MUST stay UnknownReconciliationRequired.
        assert_eq!(
            evaluate_commitment_order(&CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: true,
                write_confirmed: false,
                commit_seq: Some(15),
                withdrawal_seq: Some(10),
            })
            .unwrap(),
            OrderVerdict::UnknownReconciliationRequired
        );

        // Confirmed write with w_seq < c_seq or equal seq or in-flight write -> UnknownReconciliationRequired.
        for (write_confirmed, commit_seq, withdrawal_seq) in [
            (true, Some(15), Some(10)),
            (true, Some(10), Some(10)),
            (false, None, Some(12)),
        ] {
            assert_eq!(
                evaluate_commitment_order(&CommitmentOrderObservation {
                    agreement: ag.clone(),
                    write_started: true,
                    write_confirmed,
                    commit_seq,
                    withdrawal_seq,
                })
                .unwrap(),
                OrderVerdict::UnknownReconciliationRequired
            );
        }

        // Sequence 0 or inconsistent write flags rejected.
        for bad_obs in [
            CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: true,
                write_confirmed: true,
                commit_seq: Some(0),
                withdrawal_seq: None,
            },
            CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: false,
                write_confirmed: false,
                commit_seq: None,
                withdrawal_seq: Some(0),
            },
            CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: false,
                write_confirmed: true,
                commit_seq: Some(5),
                withdrawal_seq: None,
            },
            CommitmentOrderObservation {
                agreement: ag.clone(),
                write_started: false,
                write_confirmed: false,
                commit_seq: Some(5),
                withdrawal_seq: None,
            },
        ] {
            assert_eq!(
                evaluate_commitment_order(&bad_obs).unwrap_err(),
                OrderError::InconsistentObservation
            );
        }

        // Invalid binding (bad hex, padded ID, zero authority version) rejected.
        let mut bad_hex = ag.clone();
        bad_hex.parameters_digest = "not-hex".into();
        let mut padded_id = ag.clone();
        padded_id.intent_id = " intent-e1-001 ".into();
        let mut zero_auth = ag;
        zero_auth.authority_version = 0;
        for bad in [bad_hex, padded_id, zero_auth] {
            assert_eq!(
                evaluate_commitment_order(&CommitmentOrderObservation {
                    agreement: bad,
                    write_started: false,
                    write_confirmed: false,
                    commit_seq: None,
                    withdrawal_seq: None,
                })
                .unwrap_err(),
                OrderError::InvalidBinding
            );
        }

        let err: Box<dyn StdError> = Box::new(OrderError::InconsistentObservation);
        assert_eq!(err.to_string(), "pq04-order-observation-inconsistent");
    }

    #[test]
    fn pq04_independent_effect_reconciliation_detects_exact_substitution_duplicate_and_incomplete() {
        let ag = sample_agreement();
        let exact = IndependentLedgerEntry {
            seq: 5,
            intent_id: ag.intent_id.clone(),
            action_digest: ag.action_digest.clone(),
            attempt_id: ag.attempt_id.clone(),
            authority_version: ag.authority_version,
            sink_id: ag.sink_id.clone(),
            parameters_digest: ag.parameters_digest.clone(),
        };

        // Verified absence when observation is complete.
        assert_eq!(
            reconcile_independent_effect(&ag, 4, 6, &[], true).unwrap(),
            ReconcileVerdict::AbsentVerified
        );

        // Incomplete observation NEVER becomes AbsentVerified.
        assert_eq!(
            reconcile_independent_effect(&ag, 4, 6, &[], false).unwrap(),
            ReconcileVerdict::UnknownIncompleteObservation
        );

        // Exact match in window (4, 6].
        assert_eq!(
            reconcile_independent_effect(&ag, 4, 6, std::slice::from_ref(&exact), true).unwrap(),
            ReconcileVerdict::CommittedExact
        );

        // Substitution on parameters, attempt_id, or authority_version detected.
        let mut subst_params = exact.clone();
        subst_params.parameters_digest = "c".repeat(128);
        let mut subst_attempt = exact.clone();
        subst_attempt.attempt_id = "attempt-2".into();
        let mut subst_auth = exact.clone();
        subst_auth.authority_version = 99;
        for subst in [subst_params, subst_attempt, subst_auth] {
            assert_eq!(
                reconcile_independent_effect(&ag, 4, 6, &[subst], true).unwrap(),
                ReconcileVerdict::RefusedParameterSubstitution
            );
        }

        // Out-of-window entry detected.
        assert_eq!(
            reconcile_independent_effect(&ag, 5, 6, std::slice::from_ref(&exact), true).unwrap(),
            ReconcileVerdict::RefusedOutOfWindow
        );

        // Duplicate commitment with distinct sequence numbers detected.
        let mut dup = exact.clone();
        dup.seq = 6;
        assert_eq!(
            reconcile_independent_effect(&ag, 4, 6, &[exact.clone(), dup], true).unwrap(),
            ReconcileVerdict::RefusedDuplicateCommitment
        );

        // Malformed ledger entries (seq 0, duplicate seq, blank intent_id, bad digest) fail closed.
        let mut seq0 = exact.clone();
        seq0.seq = 0;
        let mut blank_intent = exact.clone();
        blank_intent.intent_id = "".into();
        let mut bad_digest = exact.clone();
        bad_digest.action_digest = "xyz".into();
        for bad_slice in [
            vec![seq0],
            vec![exact.clone(), exact],
            vec![blank_intent],
            vec![bad_digest],
        ] {
            assert_eq!(
                reconcile_independent_effect(&ag, 4, 6, &bad_slice, true).unwrap_err(),
                OrderError::InconsistentObservation
            );
        }
    }
}
