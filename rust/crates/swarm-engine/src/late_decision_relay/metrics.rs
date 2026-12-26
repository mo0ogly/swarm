//! Observable A4 metrics over a caller-supplied common half-open time window
//! `[window_start, window_end)` for `SWARM-APEX-HAMADA-R1`.
//!
//! # Metric definitions (Swarm 00 arbitrage, 23 December 2026)
//! 1. **Stale proposal ratio**: `distinct_stale / distinct_evaluated` over
//!    distinct `proposal_id`s evaluated within `[window_start, window_end)`.
//!    - When `distinct_evaluated == 0`, `stale_ratio` is `None` (never `0.0`).
//!    - Proposals recorded as received in `[window_start, window_end)` that have
//!      no recorded verdict in the store at query time are counted separately in
//!      `received_without_verdict` (a proposal received in the window and
//!      evaluated at or after `window_end` is excluded from both
//!      `distinct_evaluated` and `received_without_verdict` for that window).
//!    - Duplicate replays (`replay_accepted`, `replay_refused`), conflicts, and
//!      non-stale refusals are reported separately and never conflated into the
//!      denominator or numerator.
//! 2. **Relay-to-first-verified-receipt delay**: duration between effective
//!    scope transfer (`transferred_at`, cohorting pieces whose `transferred_at`
//!    falls in `[window_start, window_end)`) and the deputy's current first
//!    cryptographically verified receipt (`receipt_verified_at`).
//!    - Handovers without a verified receipt (including those with an internal
//!      engine acknowledgement only, or stuck in `unknown` after interruption)
//!      are listed separately in `unreceipted_handovers` and are NEVER assigned
//!      a zero delay.
//!    - Clock anomalies (`receipt_verified_at < transferred_at`, checked at
//!      exact nanosecond precision) are isolated in `clock_anomalies` and never
//!      clamped to zero or admitted into `verified_handovers`.

use serde::{Deserialize, Serialize};

/// Stale-proposal ratio and distinct event counts over a common half-open
/// window `[window_start, window_end)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaleProposalMetrics {
    /// Inclusive lower bound of the observation window (RFC 3339).
    pub window_start: String,
    /// Exclusive upper bound of the observation window (RFC 3339).
    pub window_end: String,
    /// Distinct `proposal_id`s that received an authoritative verdict (`accepted`
    /// or `refused`) with `evaluated_at` in `[window_start, window_end)`.
    /// Denominator of `stale_ratio`.
    pub distinct_evaluated: u64,
    /// Distinct `proposal_id`s refused for staleness (`stale_generation`,
    /// `holder_superseded`, `stale_revision`, `proposal_expired`,
    /// `scope_already_closed`) in the window. Numerator of `stale_ratio`.
    pub distinct_stale: u64,
    /// `Some(distinct_stale as f64 / distinct_evaluated as f64)` when
    /// `distinct_evaluated > 0`; `None` (undefined) when `distinct_evaluated == 0`.
    pub stale_ratio: Option<f64>,
    /// Distinct `proposal_id`s accepted in the window.
    pub distinct_accepted: u64,
    /// Distinct `proposal_id`s refused for non-stale reasons (digest mismatch,
    /// unknown principal, invalid signature, unauthorized holder, missing scope).
    pub distinct_non_stale_refusals: u64,
    /// Distinct `proposal_id`s recorded as received in `[window_start, window_end)`
    /// that currently have no verdict recorded anywhere in `evaluated_proposals`.
    pub received_without_verdict: u64,
    /// Total replay events observed in `[window_start, window_end)`
    /// (`replay_accepted_count + replay_refused_count`).
    pub duplicate_replays: u64,
    /// Replay events matching a previously accepted proposal.
    pub replay_accepted_count: u64,
    /// Replay events matching a previously refused proposal.
    pub replay_refused_count: u64,
    /// Conflict events observed in the window (same `proposal_id` with modified
    /// canonical request bytes).
    pub conflicts: u64,
}

/// Verified handover delay sample for a single logical evidence piece.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedHandoverDelay {
    /// Logical identifier of the evidence piece.
    pub piece_id: String,
    /// Originating refused proposal identifier.
    pub proposal_id: String,
    /// Effective scope relay timestamp (RFC 3339).
    pub transferred_at: String,
    /// Timestamp of the deputy's first verified cryptographic receipt (RFC 3339).
    pub receipt_verified_at: String,
    /// Non-negative elapsed milliseconds from `transferred_at` to `receipt_verified_at`.
    pub delay_ms: i64,
}

/// Evidence handover that has NOT reached `receipt_verified` yet.
///
/// Listed separately so callers never confuse an unreceipted handover (or an
/// internal engine acknowledgement alone) with a zero-millisecond delay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreceiptedHandover {
    /// Logical identifier of the evidence piece.
    pub piece_id: String,
    /// Originating refused proposal identifier.
    pub proposal_id: String,
    /// Effective scope relay timestamp (RFC 3339).
    pub transferred_at: String,
    /// Current durable delivery state (`preserved`, `in_flight`, or `unknown`).
    pub delivery_state: String,
    /// Whether an internal engine acknowledgement was recorded (never a receipt).
    pub has_internal_ack: bool,
}

/// Handover whose verified receipt timestamp strictly precedes `transferred_at`.
///
/// Isolated explicitly at nanosecond precision instead of clamping negative
/// durations to zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockAnomalyHandover {
    /// Logical identifier of the evidence piece.
    pub piece_id: String,
    /// Originating refused proposal identifier.
    pub proposal_id: String,
    /// Effective scope relay timestamp (RFC 3339).
    pub transferred_at: String,
    /// Deputy receipt timestamp observed strictly earlier than `transferred_at`.
    pub receipt_verified_at: String,
    /// Strict negative delta in milliseconds (at most `-1` even for sub-ms skew
    /// so negative anomalies never render as `0`).
    pub raw_delta_ms: i64,
    /// Exact negative delta in nanoseconds (`receipt_verified_at - transferred_at < 0`).
    pub raw_delta_ns: i128,
}

/// Relay-to-first-verified-receipt delay metrics cohorted by `transferred_at`
/// within `[window_start, window_end)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelayReceiptMetrics {
    /// Inclusive lower bound of the observation window (RFC 3339).
    pub window_start: String,
    /// Exclusive upper bound of the observation window (RFC 3339).
    pub window_end: String,
    /// Handovers with a valid non-negative delay from relay to verified receipt.
    pub verified_handovers: Vec<VerifiedHandoverDelay>,
    /// Handovers lacking a verified deputy receipt; excluded from delay stats.
    pub unreceipted_handovers: Vec<UnreceiptedHandover>,
    /// Handovers with `receipt_verified_at < transferred_at`; excluded from valid stats.
    pub clock_anomalies: Vec<ClockAnomalyHandover>,
    /// Minimum verified delay in milliseconds; `None` when `verified_handovers` is empty.
    pub min_delay_ms: Option<i64>,
    /// Maximum verified delay in milliseconds; `None` when `verified_handovers` is empty.
    pub max_delay_ms: Option<i64>,
    /// Arithmetic mean of verified delays in milliseconds; `None` when empty.
    pub mean_delay_ms: Option<f64>,
}

/// Combined A4 metrics report over a common half-open window
/// `[window_start, window_end)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HamadaWindowMetrics {
    /// Stale-proposal ratio and separated event counters.
    pub stale_proposals: StaleProposalMetrics,
    /// Relay-to-first-verified-receipt delay distribution and unreceipted list.
    pub relay_receipts: RelayReceiptMetrics,
}
