//! Pure PQ06 independent trace conservation, SHA3-512 hash-chain gap and
//! substitution detection, missing/late receipt reconciliation, and `PRE-07`
//! role-separation validation.
//!
//! Enforces three distinct proof levels (`ActorIntent`, `TransportEvent`,
//! `ReceiverEffect`) without conflating an actor intent or transport dispatch
//! with a durable receiver effect. Performs pure deterministic checks with no
//! IO, no clock reads, and no operational deployment authority
//! (`operational_authority_established = false`).
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_512};
use std::{collections::BTreeSet, error::Error as StdError, fmt};

const TRACE_CHAIN_DOMAIN: &[u8] = b"SWARM-PQ06-TRACE-V1\0";

/// 128-hex lowercase zero digest anchoring `seq == 1`.
pub const GENESIS_TRACE_DIGEST: &str = "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";

fn is_canonical_token(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn is_hex_len(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_valid_payload_digest(s: &str) -> bool {
    is_hex_len(s, 64) || is_hex_len(s, 128)
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn write_framed(hasher: &mut Sha3_512, field: &[u8]) {
    hasher.update((field.len() as u64).to_be_bytes());
    hasher.update(field);
}

/// Three strictly separated PQ06 proof levels.
/// An `ActorIntent` or `TransportEvent` never establishes a `ReceiverEffect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofLevel {
    ActorIntent,
    TransportEvent,
    ReceiverEffect,
}

impl ProofLevel {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::ActorIntent => b"actor_intent",
            Self::TransportEvent => b"transport_event",
            Self::ReceiverEffect => b"receiver_effect",
        }
    }
}

/// One immutable record in an independently conserved PQ06 trace chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceEntry {
    pub seq: u64,
    pub prev_digest: String,
    pub level: ProofLevel,
    pub intent_id: String,
    pub attempt_id: String,
    pub payload_digest: String,
    pub collector_id: String,
    pub entry_digest: String,
}

/// Structural errors for PQ06 trace, receipt and role-separation inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TraceError {
    InvalidEntry,
    InvalidExpectedTailDigest,
    InvalidReconciliationInput,
    InvalidRoleAssignment,
}

impl TraceError {
    /// Stable public error code without echoing untrusted payload data.
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidEntry => "pq06-trace-entry-invalid",
            Self::InvalidExpectedTailDigest => "pq06-expected-tail-digest-invalid",
            Self::InvalidReconciliationInput => "pq06-receipt-reconciliation-invalid",
            Self::InvalidRoleAssignment => "pq06-role-assignment-invalid",
        }
    }
}

impl fmt::Display for TraceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl StdError for TraceError {}

/// Compute the deterministic domain-separated SHA3-512 digest for one trace entry.
///
/// Preconditions: `seq >= 1`, `prev_digest` is 128 lowercase hex chars,
/// `intent_id`/`attempt_id`/`collector_id` are canonical tokens, and
/// `payload_digest` is 64 or 128 lowercase hex chars.
/// Side effects: none.
pub fn compute_trace_entry_digest(
    seq: u64,
    prev_digest: &str,
    level: ProofLevel,
    intent_id: &str,
    attempt_id: &str,
    payload_digest: &str,
    collector_id: &str,
) -> Result<String, TraceError> {
    if seq == 0
        || !is_hex_len(prev_digest, 128)
        || !is_canonical_token(intent_id)
        || !is_canonical_token(attempt_id)
        || !is_valid_payload_digest(payload_digest)
        || !is_canonical_token(collector_id)
    {
        return Err(TraceError::InvalidEntry);
    }
    let mut hasher = Sha3_512::new();
    hasher.update(TRACE_CHAIN_DOMAIN);
    hasher.update(seq.to_be_bytes());
    write_framed(&mut hasher, prev_digest.as_bytes());
    write_framed(&mut hasher, level.tag());
    write_framed(&mut hasher, intent_id.as_bytes());
    write_framed(&mut hasher, attempt_id.as_bytes());
    write_framed(&mut hasher, payload_digest.as_bytes());
    write_framed(&mut hasher, collector_id.as_bytes());
    Ok(encode_hex(&hasher.finalize()))
}

/// Outcome of verifying an independently conserved SHA3-512 trace chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TraceChainVerdict {
    /// Chain is complete from `seq == 1` through `expected_tail_seq` with intact SHA3-512 links.
    VerifiedComplete,
    /// Chain is empty and `expected_tail_seq == 0` with no tail digest expected.
    VerifiedEmpty,
    /// Missing genesis, sequence gap, reordering, or tail truncation/extra entries detected.
    GapOrTruncationDetected,
    /// Previous-digest mismatch, entry-digest tampering, or tail-digest substitution detected.
    TamperOrSubstitutionDetected,
}

/// Report produced by [`verify_trace_chain`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceChainReport {
    pub verdict: TraceChainVerdict,
    pub verified_count: u64,
    pub actor_intent_count: u64,
    pub transport_event_count: u64,
    pub receiver_effect_count: u64,
    pub last_seq: u64,
    pub last_digest: Option<String>,
    pub operational_authority_established: bool,
}

/// Verify an independently conserved SHA3-512 trace chain against an external
/// `(expected_tail_seq, expected_tail_digest)` anchor.
///
/// Rejects a contradictory anchor (`expected_tail_seq == 0 && expected_tail_digest.is_some()`)
/// or malformed digest with [`TraceError::InvalidExpectedTailDigest`].
/// Detects deletion, insertion, extra appended entries, reordering, tail
/// truncation, and entry or link substitution. Separates counts across the
/// three proof levels so actor/transport records are never mistaken for
/// receiver effects. Pure function: no IO.
pub fn verify_trace_chain(
    entries: &[TraceEntry],
    expected_tail_seq: u64,
    expected_tail_digest: Option<&str>,
) -> Result<TraceChainReport, TraceError> {
    if let Some(d) = expected_tail_digest {
        if expected_tail_seq == 0 || !is_hex_len(d, 128) {
            return Err(TraceError::InvalidExpectedTailDigest);
        }
    }
    if entries.is_empty() {
        let verdict = if expected_tail_seq == 0 {
            TraceChainVerdict::VerifiedEmpty
        } else {
            TraceChainVerdict::GapOrTruncationDetected
        };
        return Ok(TraceChainReport {
            verdict,
            verified_count: 0,
            actor_intent_count: 0,
            transport_event_count: 0,
            receiver_effect_count: 0,
            last_seq: 0,
            last_digest: None,
            operational_authority_established: false,
        });
    }

    // Validate structural shape of all entries first.
    for entry in entries {
        if entry.seq == 0
            || !is_hex_len(&entry.prev_digest, 128)
            || !is_hex_len(&entry.entry_digest, 128)
            || !is_canonical_token(&entry.intent_id)
            || !is_canonical_token(&entry.attempt_id)
            || !is_valid_payload_digest(&entry.payload_digest)
            || !is_canonical_token(&entry.collector_id)
        {
            return Err(TraceError::InvalidEntry);
        }
    }

    let mut expected_seq = 1u64;
    let mut expected_prev = GENESIS_TRACE_DIGEST.to_owned();
    let mut actor_count = 0u64;
    let mut transport_count = 0u64;
    let mut receiver_count = 0u64;
    let mut verified_count = 0u64;

    for entry in entries {
        if entry.seq != expected_seq {
            return Ok(TraceChainReport {
                verdict: TraceChainVerdict::GapOrTruncationDetected,
                verified_count,
                actor_intent_count: actor_count,
                transport_event_count: transport_count,
                receiver_effect_count: receiver_count,
                last_seq: expected_seq - 1,
                last_digest: if verified_count > 0 {
                    Some(expected_prev)
                } else {
                    None
                },
                operational_authority_established: false,
            });
        }
        if entry.prev_digest != expected_prev {
            return Ok(TraceChainReport {
                verdict: TraceChainVerdict::TamperOrSubstitutionDetected,
                verified_count,
                actor_intent_count: actor_count,
                transport_event_count: transport_count,
                receiver_effect_count: receiver_count,
                last_seq: expected_seq - 1,
                last_digest: if verified_count > 0 {
                    Some(expected_prev)
                } else {
                    None
                },
                operational_authority_established: false,
            });
        }
        let recomputed = compute_trace_entry_digest(
            entry.seq,
            &entry.prev_digest,
            entry.level,
            &entry.intent_id,
            &entry.attempt_id,
            &entry.payload_digest,
            &entry.collector_id,
        )?;
        if entry.entry_digest != recomputed {
            return Ok(TraceChainReport {
                verdict: TraceChainVerdict::TamperOrSubstitutionDetected,
                verified_count,
                actor_intent_count: actor_count,
                transport_event_count: transport_count,
                receiver_effect_count: receiver_count,
                last_seq: expected_seq - 1,
                last_digest: if verified_count > 0 {
                    Some(expected_prev)
                } else {
                    None
                },
                operational_authority_established: false,
            });
        }
        match entry.level {
            ProofLevel::ActorIntent => actor_count += 1,
            ProofLevel::TransportEvent => transport_count += 1,
            ProofLevel::ReceiverEffect => receiver_count += 1,
        }
        verified_count += 1;
        expected_prev = recomputed;
        expected_seq += 1;
    }

    let last_seq = expected_seq - 1;
    if last_seq != expected_tail_seq {
        return Ok(TraceChainReport {
            verdict: TraceChainVerdict::GapOrTruncationDetected,
            verified_count,
            actor_intent_count: actor_count,
            transport_event_count: transport_count,
            receiver_effect_count: receiver_count,
            last_seq,
            last_digest: Some(expected_prev),
            operational_authority_established: false,
        });
    }
    if let Some(tail) = expected_tail_digest {
        if expected_prev != tail {
            return Ok(TraceChainReport {
                verdict: TraceChainVerdict::TamperOrSubstitutionDetected,
                verified_count,
                actor_intent_count: actor_count,
                transport_event_count: transport_count,
                receiver_effect_count: receiver_count,
                last_seq,
                last_digest: Some(expected_prev),
                operational_authority_established: false,
            });
        }
    }

    Ok(TraceChainReport {
        verdict: TraceChainVerdict::VerifiedComplete,
        verified_count,
        actor_intent_count: actor_count,
        transport_event_count: transport_count,
        receiver_effect_count: receiver_count,
        last_seq,
        last_digest: Some(expected_prev),
        operational_authority_established: false,
    })
}

/// Receipt arrival observation for PQ06 missing/late receipt reconciliation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    from = "ReceiptArrivalWire"
)]
pub enum ReceiptArrival {
    /// No receipt observed; effect remains unknown and blind replay is forbidden.
    Missing,
    /// Receipt arrived before refusal/timeout.
    Timely {
        intent_id: String,
        receipt_digest: String,
        receiver_confirmed: bool,
    },
    /// Receipt arrived after a prior refusal/suspension was durably recorded.
    LateAfterRefusal {
        intent_id: String,
        receipt_digest: String,
        receiver_confirmed: bool,
        prior_refusal_recorded: bool,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ReceiptArrivalWire {
    Missing {},
    Timely {
        intent_id: String,
        receipt_digest: String,
        receiver_confirmed: bool,
    },
    LateAfterRefusal {
        intent_id: String,
        receipt_digest: String,
        receiver_confirmed: bool,
        prior_refusal_recorded: bool,
    },
}

impl From<ReceiptArrivalWire> for ReceiptArrival {
    fn from(wire: ReceiptArrivalWire) -> Self {
        match wire {
            ReceiptArrivalWire::Missing {} => Self::Missing,
            ReceiptArrivalWire::Timely {
                intent_id,
                receipt_digest,
                receiver_confirmed,
            } => Self::Timely {
                intent_id,
                receipt_digest,
                receiver_confirmed,
            },
            ReceiptArrivalWire::LateAfterRefusal {
                intent_id,
                receipt_digest,
                receiver_confirmed,
                prior_refusal_recorded,
            } => Self::LateAfterRefusal {
                intent_id,
                receipt_digest,
                receiver_confirmed,
                prior_refusal_recorded,
            },
        }
    }
}

/// Outcome of reconciling a missing, timely, or late receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReceiptReconcileVerdict {
    /// Missing receipt: effect unknown, blind replay forbidden.
    UnknownMissingReceipt,
    /// Receipt arrived without durable receiver confirmation: effect unknown.
    UnknownUnconfirmedReceipt,
    /// Timely receipt confirmed by independent receiver.
    ReconciledTimelyEffect,
    /// Late receipt reconciled while preserving the prior refusal immutably and forbidding replay.
    LateReceiptReconciledPreservingPriorRefusal,
    /// Receipt targets a different intent and is rejected without closure.
    RefusedForeignReceipt,
}

/// Report returned by [`reconcile_trace_receipt`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiptReconcileReport {
    pub verdict: ReceiptReconcileVerdict,
    pub prior_refusal_preserved: bool,
    pub replay_permitted: bool,
    pub operational_authority_established: bool,
}

/// Reconcile a missing, timely, or late receipt for `expected_intent_id`.
///
/// Guarantees:
/// - A missing receipt ALWAYS remains `UnknownMissingReceipt` (`replay_permitted = false`).
/// - A late receipt after refusal NEVER erases the recorded refusal and NEVER
///   authorizes replay (`prior_refusal_preserved = true`, `replay_permitted = false`).
/// - A receipt for a different `intent_id` is rejected as `RefusedForeignReceipt`.
/// Pure function: no IO.
pub fn reconcile_trace_receipt(
    expected_intent_id: &str,
    arrival: &ReceiptArrival,
) -> Result<ReceiptReconcileReport, TraceError> {
    if !is_canonical_token(expected_intent_id) {
        return Err(TraceError::InvalidReconciliationInput);
    }
    match arrival {
        ReceiptArrival::Missing => Ok(ReceiptReconcileReport {
            verdict: ReceiptReconcileVerdict::UnknownMissingReceipt,
            prior_refusal_preserved: false,
            replay_permitted: false,
            operational_authority_established: false,
        }),
        ReceiptArrival::Timely {
            intent_id,
            receipt_digest,
            receiver_confirmed,
        } => {
            if !is_canonical_token(intent_id) || !is_valid_payload_digest(receipt_digest) {
                return Err(TraceError::InvalidReconciliationInput);
            }
            if intent_id != expected_intent_id {
                return Ok(ReceiptReconcileReport {
                    verdict: ReceiptReconcileVerdict::RefusedForeignReceipt,
                    prior_refusal_preserved: false,
                    replay_permitted: false,
                    operational_authority_established: false,
                });
            }
            let verdict = if *receiver_confirmed {
                ReceiptReconcileVerdict::ReconciledTimelyEffect
            } else {
                ReceiptReconcileVerdict::UnknownUnconfirmedReceipt
            };
            Ok(ReceiptReconcileReport {
                verdict,
                prior_refusal_preserved: false,
                replay_permitted: false,
                operational_authority_established: false,
            })
        }
        ReceiptArrival::LateAfterRefusal {
            intent_id,
            receipt_digest,
            receiver_confirmed,
            prior_refusal_recorded,
        } => {
            if !is_canonical_token(intent_id)
                || !is_valid_payload_digest(receipt_digest)
                || !*prior_refusal_recorded
            {
                return Err(TraceError::InvalidReconciliationInput);
            }
            if intent_id != expected_intent_id {
                return Ok(ReceiptReconcileReport {
                    verdict: ReceiptReconcileVerdict::RefusedForeignReceipt,
                    prior_refusal_preserved: true,
                    replay_permitted: false,
                    operational_authority_established: false,
                });
            }
            let verdict = if *receiver_confirmed {
                ReceiptReconcileVerdict::LateReceiptReconciledPreservingPriorRefusal
            } else {
                ReceiptReconcileVerdict::UnknownUnconfirmedReceipt
            };
            Ok(ReceiptReconcileReport {
                verdict,
                prior_refusal_preserved: true,
                replay_permitted: false,
                operational_authority_established: false,
            })
        }
    }
}

/// Candidate `PRE-07` role separation assignment across operator, collector
/// (`O-P`), independent witness (`O-E`/`O-A`), and restoration owner (`O-R`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleAssignment {
    pub operator_id: String,
    pub collector_id: String,
    pub witness_id: String,
    pub restoration_owner_id: String,
    pub collector_cannot_mutate_source: bool,
    pub conservation_outside_restoration: bool,
    pub shared_account_or_delegation_overlap: bool,
}

/// Verdict of validating `PRE-07` role separation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RoleSeparationVerdict {
    /// Pairwise distinct principals across all four roles with read-only conservation outside restoration and zero indirect overlap.
    Separated,
    /// Two or more incompatible roles are held by the same principal.
    RefusedRoleCollision,
    /// Collector can alter the source or conservation lies inside the restoration perimeter.
    RefusedConservationNotIndependent,
    /// Shared account, delegation, backup, or admin overlap compromises separation.
    RefusedIndirectOverlap,
}

/// Report returned by [`verify_role_separation`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleSeparationReport {
    pub verdict: RoleSeparationVerdict,
    pub operational_authority_established: bool,
}

/// Validate `PRE-07` role separation between operator, trace collector (`O-P`),
/// independent witness, and restoration owner (`O-R`).
///
/// Enforces pairwise distinctness across all six pairs of the four roles.
/// Rejects invalid/blank principals with [`TraceError::InvalidRoleAssignment`].
/// Pure structural check: does not inspect host IAM or grant mandates.
pub fn verify_role_separation(
    roles: &RoleAssignment,
) -> Result<RoleSeparationReport, TraceError> {
    if !is_canonical_token(&roles.operator_id)
        || !is_canonical_token(&roles.collector_id)
        || !is_canonical_token(&roles.witness_id)
        || !is_canonical_token(&roles.restoration_owner_id)
    {
        return Err(TraceError::InvalidRoleAssignment);
    }
    let unique_principals: BTreeSet<&str> = [
        roles.operator_id.as_str(),
        roles.collector_id.as_str(),
        roles.witness_id.as_str(),
        roles.restoration_owner_id.as_str(),
    ]
    .into_iter()
    .collect();
    let verdict = if unique_principals.len() != 4 {
        RoleSeparationVerdict::RefusedRoleCollision
    } else if !roles.collector_cannot_mutate_source || !roles.conservation_outside_restoration {
        RoleSeparationVerdict::RefusedConservationNotIndependent
    } else if roles.shared_account_or_delegation_overlap {
        RoleSeparationVerdict::RefusedIndirectOverlap
    } else {
        RoleSeparationVerdict::Separated
    };
    Ok(RoleSeparationReport {
        verdict,
        operational_authority_established: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(
        seq: u64,
        prev_digest: &str,
        level: ProofLevel,
        intent_id: &str,
        attempt_id: &str,
        payload_hex_char: char,
    ) -> TraceEntry {
        let payload_digest: String = std::iter::repeat_n(payload_hex_char, 128).collect();
        let entry_digest = compute_trace_entry_digest(
            seq,
            prev_digest,
            level,
            intent_id,
            attempt_id,
            &payload_digest,
            "collector-op-1",
        )
        .unwrap();
        TraceEntry {
            seq,
            prev_digest: prev_digest.into(),
            level,
            intent_id: intent_id.into(),
            attempt_id: attempt_id.into(),
            payload_digest,
            collector_id: "collector-op-1".into(),
            entry_digest,
        }
    }

    #[test]
    fn pq06_trace_chain_verifies_three_levels_and_detects_gaps_reordering_and_tampering() {
        let e1 = make_entry(
            1,
            GENESIS_TRACE_DIGEST,
            ProofLevel::ActorIntent,
            "intent-pq06-1",
            "attempt-1",
            'a',
        );
        let e2 = make_entry(
            2,
            &e1.entry_digest,
            ProofLevel::TransportEvent,
            "intent-pq06-1",
            "attempt-1",
            'b',
        );
        let e3 = make_entry(
            3,
            &e2.entry_digest,
            ProofLevel::ReceiverEffect,
            "intent-pq06-1",
            "attempt-1",
            'c',
        );

        // Complete 3-level chain passes and separates level counts.
        let ok = verify_trace_chain(
            &[e1.clone(), e2.clone(), e3.clone()],
            3,
            Some(&e3.entry_digest),
        )
        .unwrap();
        assert_eq!(ok.verdict, TraceChainVerdict::VerifiedComplete);
        assert_eq!(ok.verified_count, 3);
        assert_eq!(ok.actor_intent_count, 1);
        assert_eq!(ok.transport_event_count, 1);
        assert_eq!(ok.receiver_effect_count, 1);
        assert!(!ok.operational_authority_established);

        // Actor + Transport without ReceiverEffect has receiver_effect_count == 0.
        let partial_levels =
            verify_trace_chain(&[e1.clone(), e2.clone()], 2, Some(&e2.entry_digest)).unwrap();
        assert_eq!(partial_levels.verdict, TraceChainVerdict::VerifiedComplete);
        assert_eq!(partial_levels.receiver_effect_count, 0);

        // Deletion (missing e2) -> GapOrTruncationDetected.
        assert_eq!(
            verify_trace_chain(&[e1.clone(), e3.clone()], 3, Some(&e3.entry_digest))
                .unwrap()
                .verdict,
            TraceChainVerdict::GapOrTruncationDetected
        );

        // Tail truncation (only e1..e2 when anchor says seq 3) -> GapOrTruncationDetected.
        assert_eq!(
            verify_trace_chain(&[e1.clone(), e2.clone()], 3, Some(&e3.entry_digest))
                .unwrap()
                .verdict,
            TraceChainVerdict::GapOrTruncationDetected
        );

        // Extra appended entry beyond expected_tail_seq -> GapOrTruncationDetected.
        assert_eq!(
            verify_trace_chain(&[e1.clone(), e2.clone(), e3.clone()], 2, Some(&e2.entry_digest))
                .unwrap()
                .verdict,
            TraceChainVerdict::GapOrTruncationDetected
        );

        // Reordering (e2 before e1) -> GapOrTruncationDetected.
        assert_eq!(
            verify_trace_chain(&[e2.clone(), e1.clone(), e3.clone()], 3, None)
                .unwrap()
                .verdict,
            TraceChainVerdict::GapOrTruncationDetected
        );

        // Payload substitution on e2 -> TamperOrSubstitutionDetected.
        let mut tampered = e2.clone();
        tampered.payload_digest = "f".repeat(128);
        assert_eq!(
            verify_trace_chain(&[e1.clone(), tampered, e3.clone()], 3, None)
                .unwrap()
                .verdict,
            TraceChainVerdict::TamperOrSubstitutionDetected
        );

        // Tail digest substitution -> TamperOrSubstitutionDetected.
        let wrong_tail = "e".repeat(128);
        assert_eq!(
            verify_trace_chain(&[e1.clone(), e2.clone(), e3], 3, Some(&wrong_tail))
                .unwrap()
                .verdict,
            TraceChainVerdict::TamperOrSubstitutionDetected
        );

        // Empty chain with expected_tail_seq == 0 vs > 0, plus contradictory anchor (seq 0 + digest).
        assert_eq!(
            verify_trace_chain(&[], 0, None).unwrap().verdict,
            TraceChainVerdict::VerifiedEmpty
        );
        assert_eq!(
            verify_trace_chain(&[], 1, None).unwrap().verdict,
            TraceChainVerdict::GapOrTruncationDetected
        );
        assert_eq!(
            verify_trace_chain(&[], 0, Some(&wrong_tail)).unwrap_err(),
            TraceError::InvalidExpectedTailDigest
        );

        // Malformed entry (seq == 0) rejected cleanly.
        let mut bad = e1;
        bad.seq = 0;
        assert_eq!(
            verify_trace_chain(&[bad], 1, None).unwrap_err(),
            TraceError::InvalidEntry
        );
    }

    #[test]
    fn pq06_missing_and_late_receipt_reconciliation_forbids_replay_and_preserves_refusal() {
        // Missing receipt -> UnknownMissingReceipt, replay forbidden.
        let missing = reconcile_trace_receipt("intent-pq06-1", &ReceiptArrival::Missing).unwrap();
        assert_eq!(missing.verdict, ReceiptReconcileVerdict::UnknownMissingReceipt);
        assert!(!missing.replay_permitted);

        // Wire decoding accepts clean missing arrival and rejects unknown fields on unit/struct variants.
        assert_eq!(
            serde_json::from_str::<ReceiptArrival>(r#"{"kind":"missing"}"#).unwrap(),
            ReceiptArrival::Missing
        );
        assert!(
            serde_json::from_str::<ReceiptArrival>(r#"{"kind":"missing","unexpected":true}"#)
                .is_err()
        );

        // Timely confirmed receipt -> ReconciledTimelyEffect.
        let timely = reconcile_trace_receipt(
            "intent-pq06-1",
            &ReceiptArrival::Timely {
                intent_id: "intent-pq06-1".into(),
                receipt_digest: "a".repeat(128),
                receiver_confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(timely.verdict, ReceiptReconcileVerdict::ReconciledTimelyEffect);
        assert!(!timely.replay_permitted);

        // Unconfirmed timely and late receipts -> UnknownUnconfirmedReceipt (no replay).
        let unconf_timely = reconcile_trace_receipt(
            "intent-pq06-1",
            &ReceiptArrival::Timely {
                intent_id: "intent-pq06-1".into(),
                receipt_digest: "a".repeat(128),
                receiver_confirmed: false,
            },
        )
        .unwrap();
        assert_eq!(
            unconf_timely.verdict,
            ReceiptReconcileVerdict::UnknownUnconfirmedReceipt
        );
        assert!(!unconf_timely.replay_permitted);

        let unconf_late = reconcile_trace_receipt(
            "intent-pq06-1",
            &ReceiptArrival::LateAfterRefusal {
                intent_id: "intent-pq06-1".into(),
                receipt_digest: "b".repeat(128),
                receiver_confirmed: false,
                prior_refusal_recorded: true,
            },
        )
        .unwrap();
        assert_eq!(
            unconf_late.verdict,
            ReceiptReconcileVerdict::UnknownUnconfirmedReceipt
        );
        assert!(unconf_late.prior_refusal_preserved);
        assert!(!unconf_late.replay_permitted);

        // Late confirmed receipt after refusal -> preserves prior refusal, forbids replay.
        let late = reconcile_trace_receipt(
            "intent-pq06-1",
            &ReceiptArrival::LateAfterRefusal {
                intent_id: "intent-pq06-1".into(),
                receipt_digest: "b".repeat(128),
                receiver_confirmed: true,
                prior_refusal_recorded: true,
            },
        )
        .unwrap();
        assert_eq!(
            late.verdict,
            ReceiptReconcileVerdict::LateReceiptReconciledPreservingPriorRefusal
        );
        assert!(late.prior_refusal_preserved);
        assert!(!late.replay_permitted);

        // Foreign late receipt rejected while preserving prior refusal.
        let foreign = reconcile_trace_receipt(
            "intent-pq06-1",
            &ReceiptArrival::LateAfterRefusal {
                intent_id: "intent-other".into(),
                receipt_digest: "b".repeat(128),
                receiver_confirmed: true,
                prior_refusal_recorded: true,
            },
        )
        .unwrap();
        assert_eq!(foreign.verdict, ReceiptReconcileVerdict::RefusedForeignReceipt);
        assert!(foreign.prior_refusal_preserved);

        // LateAfterRefusal without prior_refusal_recorded rejected.
        assert_eq!(
            reconcile_trace_receipt(
                "intent-pq06-1",
                &ReceiptArrival::LateAfterRefusal {
                    intent_id: "intent-pq06-1".into(),
                    receipt_digest: "b".repeat(128),
                    receiver_confirmed: true,
                    prior_refusal_recorded: false,
                },
            )
            .unwrap_err(),
            TraceError::InvalidReconciliationInput
        );
    }

    #[test]
    fn pq06_role_separation_enforces_distinct_principals_and_independence() {
        let valid = RoleAssignment {
            operator_id: "op-alice".into(),
            collector_id: "collector-bob".into(),
            witness_id: "witness-carol".into(),
            restoration_owner_id: "restore-dave".into(),
            collector_cannot_mutate_source: true,
            conservation_outside_restoration: true,
            shared_account_or_delegation_overlap: false,
        };
        let ok = verify_role_separation(&valid).unwrap();
        assert_eq!(ok.verdict, RoleSeparationVerdict::Separated);
        assert!(!ok.operational_authority_established);

        // All six pairwise role collisions MUST return RefusedRoleCollision.
        let pairs: [(&str, &str, &str, &str); 6] = [
            ("same", "same", "c", "d"), // operator == collector
            ("same", "b", "same", "d"), // operator == witness
            ("same", "b", "c", "same"), // operator == restoration_owner
            ("a", "same", "same", "d"), // collector == witness
            ("a", "same", "c", "same"), // collector == restoration_owner
            ("a", "b", "same", "same"), // witness == restoration_owner
        ];
        for (op, col, wit, rest) in pairs {
            let mut coll = valid.clone();
            coll.operator_id = op.into();
            coll.collector_id = col.into();
            coll.witness_id = wit.into();
            coll.restoration_owner_id = rest.into();
            assert_eq!(
                verify_role_separation(&coll).unwrap().verdict,
                RoleSeparationVerdict::RefusedRoleCollision
            );
        }

        // Collector inside restoration perimeter refused.
        let mut inside = valid.clone();
        inside.conservation_outside_restoration = false;
        assert_eq!(
            verify_role_separation(&inside).unwrap().verdict,
            RoleSeparationVerdict::RefusedConservationNotIndependent
        );

        // Shared account / delegation overlap refused.
        let mut overlap = valid.clone();
        overlap.shared_account_or_delegation_overlap = true;
        assert_eq!(
            verify_role_separation(&overlap).unwrap().verdict,
            RoleSeparationVerdict::RefusedIndirectOverlap
        );

        // Padded principal rejected structurally.
        let mut padded = valid;
        padded.witness_id = " witness-carol ".into();
        assert_eq!(
            verify_role_separation(&padded).unwrap_err(),
            TraceError::InvalidRoleAssignment
        );

        let err: Box<dyn StdError> = Box::new(TraceError::InvalidRoleAssignment);
        assert_eq!(err.to_string(), "pq06-role-assignment-invalid");
    }
}
