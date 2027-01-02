//! Late decision refusal, cryptographic local identity binding, signed mandate
//! revocation orders, deputy evidence handover, and observable relay metrics
//! (`SWARM-APEX-HAMADA-R1` lots A1–A4 and `P1-08-Hamada-R4`).
//!
//! # Scope and explicit limits
//! - **A1 (Local identity & mandate — mandatory hybrid `Ed25519 + ML-DSA-65`)**:
//!   uses pinned local `Ed25519 + ML-DSA-65` (FIPS 204) hybrid signatures and
//!   `swarm-identity-contract` local principals (zero single-algorithm
//!   negotiation or fallback). Single-algorithm classical (`Ed25519`-only) and
//!   post-quantum (`ML-DSA-65`-only) keys/signatures, as well as any missing,
//!   invalid, or cross-payload spliced half, are refused with zero effect. A
//!   valid content digest (`SHA3-512`) never proves authorship; a valid
//!   signature never grants closure, revocation, or read authority without an
//!   active grant.
//! - **A2 (Durable refusal, replay & conflict)**: persists refused proposals
//!   outside any rolled-back closure transaction, distinguishing valid acceptance,
//!   accepted replay, refused replay, and payload conflict under a recorded ID.
//!   Business closure is routed through an explicit [`BusinessRecipient`] trait.
//! - **R4 (`P1-08-Hamada-R4` signed revocation orders)**: separates revocation
//!   authority grants from mandate holders, enforces a single generation
//!   transition across identical duplicate deliveries (recording distinct
//!   acknowledgements sharing the same `decision_id`), and persists explicit
//!   non-mutating conflicts on `order_id` reuse with a different `policy_version`
//!   or modified envelope.
//! - **A3 (Deputy handover)**: separates refusal persistence, internal engine
//!   acknowledgement, authorized deputy read, interruption (`Unknown`), and
//!   cryptographically verified deputy receipt.
//! - **A4 (Metrics)**: computes stale-proposal ratio (`None` when 0 evaluated)
//!   and relay-to-first-verified-receipt delay (listing unreceipted handovers
//!   separately without assigning zero delay, and isolating clock anomalies at
//!   nanosecond precision).
//! - **No operator policy hidden**: callers supply all timestamps, keys,
//!   mandates, and metric window bounds explicitly; no implicit clock, timeout,
//!   retry, or retention policy exists in this module.

#![forbid(unsafe_code)]

use std::{error::Error, fmt};

pub mod identity;
pub mod metrics;
pub mod spiffe;
pub mod spiffe_workload_api;
pub mod store;

/// Fixed filename of the dedicated per-Root late-decision relay SQLite database
/// stored inside `<root>/.swarm/` (completely separate from `state.db` schema 37).
pub const LATE_DECISION_RELAY_DB_NAME: &str = "late-decision-relay.sqlite3";

pub use identity::{
    build_registry_from_wire, is_valid_sha3_512_hex, sha3_512_hex, DecisionProposalEnvelope,
    DeputyReceiptEnvelope, EvidenceReadEnvelope, HybridSigningKey, HybridVerifyingKey,
    LocalIdentityRegistry, LocalPrincipalIdentity, PinnedPrincipalKeyWire, ProposalAction,
    ProposalAuthFailure, RevocationOrderEnvelope, SignedDecisionProposal, SignedDeputyReceipt,
    SignedReadRequest, SignedRevocationOrder, SignedRevocationOrderWire, VerifiedAuthorship,
    AUTH_SCHEME_LOCAL_HYBRID, HYBRID_PUBLIC_KEY_BYTES, HYBRID_SIGNATURE_BYTES,
    LOCAL_PRINCIPAL_ISSUER, PROPOSAL_ENVELOPE_SCHEMA_VERSION, PROPOSAL_SIGNATURE_DOMAIN,
    READ_REQUEST_SIGNATURE_DOMAIN, RECEIPT_SIGNATURE_DOMAIN, REVOCATION_ORDER_SCHEMA_VERSION,
    REVOCATION_ORDER_SIGNATURE_DOMAIN, SHA3_512_HEX_LEN,
};
pub use metrics::{
    ClockAnomalyHandover, HamadaWindowMetrics, RelayReceiptMetrics, StaleProposalMetrics,
    UnreceiptedHandover, VerifiedHandoverDelay,
};
pub use spiffe::{
    verify_federated_proposal, verify_federated_read, verify_federated_receipt,
    verify_federated_revocation, verify_presented_svid, FederatedIdentityRegistry,
    HybridSignedDecisionProposal, HybridSignedDeputyReceipt, HybridSignedReadRequest,
    HybridSignedRevocationOrder, JwtSvidAlgorithm, PresentedSvid, SpiffeJwkKey,
    SpiffePrincipalBinding, SpiffePrincipalBindingWire, SpiffeTrustBundle, SvidKind,
    VerifiedFederatedAuthorship, VerifiedSvidClaims, AUTH_SCHEME_SPIFFE_HYBRID,
    OID_HYBRID_ED25519_ML_DSA_65, SPIFFE_JWT_SVID_SIGNATURE_DOMAIN,
    SPIFFE_X509_SVID_SIGNATURE_DOMAIN,
};
pub use spiffe_workload_api::{
    SpiffeWorkloadApiClient, WorkloadApiConfig, WorkloadJwtBundlesResponse, WorkloadJwtSvid,
    WorkloadX509BundlesResponse, WorkloadX509Svid, WorkloadX509SvidResponse,
    RPC_FETCH_JWT_BUNDLES, RPC_FETCH_JWT_SVID, RPC_FETCH_X509_BUNDLES, RPC_FETCH_X509_SVID,
};
pub use store::{
    BusinessRecipient, DeputyInboxWitness, EvidencePieceDelivery, EvidencePieceRecord,
    EvidenceReadAuditEntry, FederatedAuthProvenanceRecord, HandoverDeliveryState,
    HandoverReconcileResult, LateDecisionRelayStore, ProposalOutcome, RecordedVerdict,
    RefusalReason, RevocationAcknowledgement, RevocationConflictKind, RevocationConflictRecord,
    RevocationOrderRecord, RevocationOutcome, ScopeMandate, ScopeState,
    SpiffePrincipalBindingRecord, SpiffeTrustBundleRecord, VerifiedEvidenceRead,
    LATE_DECISION_STORE_SCHEMA_VERSION,
};

/// Typed error preserving underlying causes, uncertain post-effect commit
/// failures, and secondary cleanup failures for all `SWARM-APEX-HAMADA-R1`
/// operations.
///
/// Safe display never renders secret keys, raw signatures, or evidence bytes.
pub enum LateDecisionError {
    /// Caller supplied structurally invalid input or conflicting registration.
    InvalidInput(&'static str),
    /// Invalid RFC 3339 timestamp preserving the parser error.
    Timestamp(&'static str, swarm_wire_json::go_rfc3339::GoTimestampError),
    /// Deterministic JSON encoding failure preserving `serde_json::Error`.
    Encode(&'static str, serde_json::Error),
    /// Mandatory hybrid `Ed25519 + ML-DSA-65` signature or key refusal
    /// (including explicit rejection of single-algorithm `Ed25519`-only or
    /// `ML-DSA-65`-only keys and signatures).
    Signature(&'static str),
    /// Federated SPIFFE / SVID or Workload API validation/transport refusal.
    Spiffe(&'static str),
    /// Target scope or evidence piece does not exist.
    NotFound(&'static str),
    /// Disallowed state transition (e.g. relaying a closed scope).
    InvalidTransition(&'static str),
    /// Unauthorized read or handover deputy claim.
    UnauthorizedReader(&'static str),
    /// Unauthorized or unpinned revocation authority (`P1-08-Hamada-R4`).
    UnauthorizedRevocation(&'static str),
    /// Invalid or conflicting deputy handover receipt.
    InvalidReceipt(&'static str),
    /// Stored SQLite state failed an integrity invariant or foreign-DB check.
    CorruptedState(&'static str),
    /// Existing SQLite store has an unexpected `PRAGMA user_version`.
    SchemaVersion {
        /// Observed `PRAGMA user_version` in the database.
        observed: i64,
        /// Expected schema version.
        expected: i64,
    },
    /// Existing engine planning fence (`planning_decision::fence`) refused the
    /// declared lease, holder, generation, revision, or deadline.
    PlanningFenceRefused(Box<crate::AgentLaunchError>),
    /// Independent business recipient rejected or failed to apply closure
    /// before local SQLite commit; local transaction was rolled back.
    RecipientFailed(String),
    /// Local SQLite commit failed AFTER the independent business recipient
    /// already accepted the closure. The external business effect is known to
    /// have occurred while local persistence is uncertain; callers must
    /// reconcile rather than blindly retrying closure.
    CommitAfterRecipientEffect {
        /// Proposal identifier whose closure was accepted by the recipient.
        proposal_id: String,
        /// SQLite commit error.
        cause: rusqlite::Error,
    },
    /// Independent deputy inbox witness failed or interrupted handover.
    HandoverWitnessFailed(String),
    /// Underlying SQLite error.
    Sql(rusqlite::Error),
    /// Primary error accompanied by a secondary cleanup/persistence error
    /// (statement finalize, rollback, or `Unknown` marker persistence failure).
    Cleanup {
        /// Original error that triggered cleanup.
        primary: Box<Self>,
        /// Secondary cleanup error.
        cleanup: Box<Self>,
    },
}

impl LateDecisionError {
    /// Stable, secret-free diagnostic code for logs and callers.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidInput(code)
            | Self::Timestamp(code, _)
            | Self::Encode(code, _)
            | Self::Signature(code)
            | Self::Spiffe(code)
            | Self::NotFound(code)
            | Self::InvalidTransition(code)
            | Self::UnauthorizedReader(code)
            | Self::UnauthorizedRevocation(code)
            | Self::InvalidReceipt(code)
            | Self::CorruptedState(code) => code,
            Self::SchemaVersion { .. } => "late-decision-schema-version-mismatch",
            Self::PlanningFenceRefused(err) => err.code(),
            Self::RecipientFailed(_) => "late-decision-recipient-failed",
            Self::CommitAfterRecipientEffect { .. } => {
                "late-decision-commit-uncertain-after-recipient-effect"
            }
            Self::HandoverWitnessFailed(_) => "late-decision-handover-witness-failed",
            Self::Sql(_) => "late-decision-storage-error",
            Self::Cleanup { .. } => "late-decision-storage-cleanup-error",
        }
    }

    /// Return the secondary cleanup error when present.
    pub fn cleanup_error(&self) -> Option<&Self> {
        match self {
            Self::Cleanup { cleanup, .. } => Some(cleanup.as_ref()),
            _ => None,
        }
    }
}

impl fmt::Display for LateDecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaVersion { observed, expected } => write!(
                f,
                "{}: observed={}, expected={}",
                self.code(),
                observed,
                expected
            ),
            Self::CommitAfterRecipientEffect { proposal_id, .. } => {
                write!(f, "{}: proposal_id={proposal_id}", self.code())
            }
            Self::RecipientFailed(msg) | Self::HandoverWitnessFailed(msg) => {
                write!(f, "{}: {}", self.code(), msg)
            }
            _ => f.write_str(self.code()),
        }
    }
}

impl fmt::Debug for LateDecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Error for LateDecisionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Timestamp(_, e) => Some(e),
            Self::Encode(_, e) => Some(e),
            Self::Sql(e) => Some(e),
            Self::CommitAfterRecipientEffect { cause, .. } => Some(cause),
            Self::PlanningFenceRefused(e) => Some(e.as_ref()),
            Self::Cleanup { primary, .. } => Some(primary.as_ref()),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for LateDecisionError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

/// Validate a single RFC 3339 timestamp string using the shared Go-compatible
/// parser without mutating any state.
pub fn validate_rfc3339(raw: &str, code: &'static str) -> Result<(), LateDecisionError> {
    swarm_wire_json::go_rfc3339::parse(raw)
        .map(|_| ())
        .map_err(|e| LateDecisionError::Timestamp(code, e))
}

/// Validate a half-open A4 metrics window `[window_start, window_end)` where
/// both bounds are strict RFC 3339 timestamps and `window_start < window_end`.
pub fn validate_metrics_window(
    window_start: &str,
    window_end: &str,
) -> Result<(), LateDecisionError> {
    let start = swarm_wire_json::go_rfc3339::parse(window_start)
        .map_err(|e| LateDecisionError::Timestamp("metrics-window-start-invalid", e))?;
    let end = swarm_wire_json::go_rfc3339::parse(window_end)
        .map_err(|e| LateDecisionError::Timestamp("metrics-window-end-invalid", e))?;
    if start >= end {
        return Err(LateDecisionError::InvalidInput("metrics-window-inverted"));
    }
    Ok(())
}

/// Observe the existing engine planning lease fence (`planning_decision::fence`)
/// for a `Work` and `PlanningRequest` at `at` without mutating `work`.
///
/// Purpose: bridges classical `Work` planning scopes with
/// [`LateDecisionRelayStore`] so callers can verify that the real engine fence
/// rejects a superseded holder (`stale_lease`) or outdated revision
/// (`revision_conflict`) while recording the durable refusal and deputy handover
/// in the dedicated store outside any rolled-back closure transaction.
///
/// Preconditions: `work` must contain a valid planning state and `at` must be
/// valid RFC 3339.
/// Errors: returns [`LateDecisionError::PlanningFenceRefused`] preserving the
/// exact underlying [`crate::AgentLaunchError`] as `Error::source()`.
/// Limits: `planning_decision::fence` checks declared holder/generation/revision/
/// deadline only and authenticates no cryptographic identity; mandatory hybrid
/// `Ed25519 + ML-DSA-65` signature and current mandate authority are enforced
/// separately by [`LateDecisionRelayStore::submit_proposal`].
pub fn observe_work_planning_fence(
    work: &crate::Work,
    request: &crate::PlanningRequest,
    at: &str,
) -> Result<(), LateDecisionError> {
    crate::planning_decision::fence(work, request, at)
        .map_err(|err| LateDecisionError::PlanningFenceRefused(Box::new(err)))
}
