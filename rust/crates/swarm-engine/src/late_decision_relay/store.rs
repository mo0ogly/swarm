//! Durable SQLite store for late decisions, persistent refusals, signed
//! idempotent revocation orders, conflict detection, access-controlled deputy
//! evidence handovers, and A4 window metrics (`SWARM-APEX-HAMADA-R1` lots A2–A4
//! and `P1-08-Hamada-R4`).
//!
//! # Isolation boundary
//! This store uses its own SQLite database file, completely separate from any
//! rolled-back `Work` closure transaction (`recorded_command.rs`, schema 37) and
//! `EngineSettings` (v57). Refusals and conflict events therefore survive failed
//! closure attempts without mutating the closed/open scope state or invoking
//! the external business recipient.

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Statement, TransactionBehavior};
use serde::Serialize;
use std::{collections::BTreeSet, path::Path};
use time::OffsetDateTime;

use super::{
    identity::{
        sha3_512_hex, LocalIdentityRegistry, ProposalAction, ProposalAuthFailure,
        SignedDecisionProposal, SignedDeputyReceipt, SignedReadRequest, SignedRevocationOrder,
    },
    metrics::{
        ClockAnomalyHandover, HamadaWindowMetrics, RelayReceiptMetrics, StaleProposalMetrics,
        UnreceiptedHandover, VerifiedHandoverDelay,
    },
    spiffe::{
        verify_federated_proposal, verify_federated_read, verify_federated_receipt,
        verify_federated_revocation, FederatedIdentityRegistry, PqSignedDecisionProposal,
        PqSignedDeputyReceipt, PqSignedReadRequest, PqSignedRevocationOrder, PresentedSvid,
        SpiffePrincipalBinding, SpiffeTrustBundle, VerifiedSvidClaims, AUTH_SCHEME_SPIFFE_PQ,
    },
    LateDecisionError,
};

/// Technical SQLite `PRAGMA user_version` for the dedicated late-decision store.
/// Protocol schema epoch only; unrelated to `RECORDED_COMMAND_SCHEMA_VERSION`.
///
/// Epoch 2 adds durable revocation authority grants, idempotent revocation
/// orders, separate delivery acknowledgements, and explicit conflict records
/// (`P1-08-Hamada-R4`).
/// Epoch 3 adds federated SPIFFE trust bundles, injective SPIFFE-to-principal
/// bindings, and cryptographic provenance records (`_LD 11`). Existing verified
/// epoch-1 and epoch-2 stores upgrade additively.
pub const LATE_DECISION_STORE_SCHEMA_VERSION: i64 = 3;

const V1_REQUIRED_TABLES: [&str; 8] = [
    "scope_mandates",
    "scope_holder_history",
    "scope_evidence_readers",
    "received_proposals",
    "evaluated_proposals",
    "proposal_events",
    "evidence_pieces",
    "evidence_read_audit",
];

const V2_REQUIRED_TABLES: [&str; 12] = [
    "scope_mandates",
    "scope_holder_history",
    "scope_evidence_readers",
    "received_proposals",
    "evaluated_proposals",
    "proposal_events",
    "evidence_pieces",
    "evidence_read_audit",
    "scope_revocation_authorities",
    "revocation_orders",
    "revocation_acknowledgements",
    "revocation_conflicts",
];

const V3_REQUIRED_TABLES: [&str; 15] = [
    "scope_mandates",
    "scope_holder_history",
    "scope_evidence_readers",
    "received_proposals",
    "evaluated_proposals",
    "proposal_events",
    "evidence_pieces",
    "evidence_read_audit",
    "scope_revocation_authorities",
    "revocation_orders",
    "revocation_acknowledgements",
    "revocation_conflicts",
    "spiffe_trust_bundles",
    "spiffe_principal_bindings",
    "federated_auth_provenance",
];

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS scope_mandates (
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    holder_principal_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    scope_revision INTEGER NOT NULL,
    can_close INTEGER NOT NULL,
    state TEXT NOT NULL,
    transferred_at TEXT,
    closed_by_proposal_id TEXT,
    closed_at TEXT,
    PRIMARY KEY (work_id, scope_id)
);

CREATE TABLE IF NOT EXISTS scope_holder_history (
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    holder_principal_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    relayed_at TEXT NOT NULL,
    PRIMARY KEY (work_id, scope_id, generation)
);

CREATE TABLE IF NOT EXISTS scope_evidence_readers (
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    principal_id TEXT NOT NULL,
    PRIMARY KEY (work_id, scope_id, generation, principal_id)
);

CREATE TABLE IF NOT EXISTS received_proposals (
    proposal_id TEXT PRIMARY KEY,
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    received_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evaluated_proposals (
    proposal_id TEXT PRIMARY KEY,
    canonical_request_digest TEXT NOT NULL,
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    author_principal_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    scope_revision INTEGER NOT NULL,
    action TEXT NOT NULL,
    evidence_digest TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    evaluated_at TEXT NOT NULL,
    verdict TEXT NOT NULL,
    refusal_reason TEXT,
    observed_current_generation INTEGER NOT NULL,
    observed_current_holder TEXT NOT NULL,
    evidence_piece_id TEXT
);

CREATE TABLE IF NOT EXISTS proposal_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    proposal_id TEXT NOT NULL,
    event_kind TEXT NOT NULL,
    refusal_reason TEXT,
    recorded_at TEXT NOT NULL,
    canonical_request_digest TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evidence_pieces (
    piece_id TEXT PRIMARY KEY,
    proposal_id TEXT NOT NULL UNIQUE,
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    source_author_id TEXT NOT NULL,
    observed_generation INTEGER NOT NULL,
    relay_generation INTEGER NOT NULL,
    transferred_at TEXT NOT NULL,
    refusal_reason TEXT NOT NULL,
    refused_at TEXT NOT NULL,
    evidence_digest TEXT NOT NULL,
    evidence_bytes BLOB NOT NULL,
    internal_ack_at TEXT,
    delivery_state TEXT NOT NULL,
    last_transition_at TEXT NOT NULL,
    receipt_id TEXT,
    receipt_deputy_id TEXT,
    receipt_verified_at TEXT,
    receipt_signature BLOB
);

CREATE TABLE IF NOT EXISTS evidence_read_audit (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    piece_id TEXT NOT NULL,
    reader_principal_id TEXT NOT NULL,
    authorized INTEGER NOT NULL,
    refusal_reason TEXT,
    observed_at TEXT NOT NULL
);
"#;

const SCHEMA_V2_ADDITIVE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS scope_revocation_authorities (
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    principal_id TEXT NOT NULL,
    granted_at TEXT NOT NULL,
    PRIMARY KEY (work_id, scope_id, principal_id)
);

CREATE TABLE IF NOT EXISTS revocation_orders (
    order_id TEXT PRIMARY KEY,
    decision_id TEXT NOT NULL UNIQUE,
    work_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    authority_principal_id TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    canonical_envelope_digest TEXT NOT NULL,
    previous_holder_id TEXT NOT NULL,
    previous_generation INTEGER NOT NULL,
    deputy_principal_id TEXT NOT NULL,
    deputy_can_close INTEGER NOT NULL,
    resulting_generation INTEGER NOT NULL,
    resulting_scope_revision INTEGER NOT NULL,
    issued_at TEXT NOT NULL,
    applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS revocation_acknowledgements (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    ack_id TEXT NOT NULL UNIQUE,
    order_id TEXT NOT NULL,
    decision_id TEXT NOT NULL,
    delivery_seq INTEGER NOT NULL,
    is_duplicate INTEGER NOT NULL,
    policy_version TEXT NOT NULL,
    resulting_generation INTEGER NOT NULL,
    acknowledged_at TEXT NOT NULL,
    UNIQUE(order_id, delivery_seq)
);

CREATE TABLE IF NOT EXISTS revocation_conflicts (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id TEXT NOT NULL,
    decision_id TEXT NOT NULL,
    conflict_kind TEXT NOT NULL,
    recorded_policy_version TEXT NOT NULL,
    incoming_policy_version TEXT NOT NULL,
    recorded_digest TEXT NOT NULL,
    incoming_digest TEXT NOT NULL,
    authority_principal_id TEXT NOT NULL,
    observed_at TEXT NOT NULL
);
"#;

const SCHEMA_V3_ADDITIVE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS spiffe_trust_bundles (
    trust_domain TEXT NOT NULL,
    bundle_version TEXT NOT NULL,
    bundle_sha3_512 TEXT NOT NULL,
    issued_at TEXT NOT NULL,
    refresh_hint_seconds INTEGER,
    recorded_at TEXT NOT NULL,
    PRIMARY KEY (trust_domain, bundle_version)
);

CREATE TABLE IF NOT EXISTS spiffe_principal_bindings (
    principal_id TEXT PRIMARY KEY,
    spiffe_id TEXT NOT NULL UNIQUE,
    trust_domain TEXT NOT NULL,
    pq_key_sha3_512 TEXT NOT NULL,
    bound_at TEXT NOT NULL,
    revoked_at TEXT
);

CREATE TABLE IF NOT EXISTS federated_auth_provenance (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_kind TEXT NOT NULL,
    record_id TEXT NOT NULL,
    principal_id TEXT NOT NULL,
    auth_scheme TEXT NOT NULL,
    spiffe_id TEXT NOT NULL,
    trust_domain TEXT NOT NULL,
    svid_kind TEXT NOT NULL,
    svid_fingerprint_sha3_512 TEXT NOT NULL,
    svid_expires_at TEXT NOT NULL,
    bundle_version TEXT NOT NULL,
    verified_at TEXT NOT NULL
);
"#;

/// Persisted metadata of a recorded SPIFFE trust bundle snapshot (`_LD 11`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpiffeTrustBundleRecord {
    /// Validated lowercase SPIFFE trust domain.
    pub trust_domain: String,
    /// Monotonic bundle version identifier.
    pub bundle_version: String,
    /// Domain-separated SHA3-512 digest of the canonical bundle.
    pub bundle_sha3_512: String,
    /// RFC 3339 issuance timestamp of the bundle.
    pub issued_at: String,
    /// Optional informational refresh hint in seconds.
    pub refresh_hint_seconds: Option<u64>,
    /// RFC 3339 timestamp when the bundle was recorded in the store.
    pub recorded_at: String,
}

/// Persisted injective binding between a Swarm `principal_id`, a workload
/// `spiffe_id`, and its strict `ML-DSA-65` key digest (`_LD 11`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpiffePrincipalBindingRecord {
    /// Swarm principal identifier.
    pub principal_id: String,
    /// Validated workload SPIFFE ID URI.
    pub spiffe_id: String,
    /// Lowercase trust domain.
    pub trust_domain: String,
    /// SHA3-512 hex digest of the pinned 1952-byte `ML-DSA-65` verifying key.
    pub pq_key_sha3_512: String,
    /// RFC 3339 timestamp when the binding was recorded.
    pub bound_at: String,
    /// Optional RFC 3339 timestamp when the binding was revoked.
    pub revoked_at: Option<String>,
}

/// Persisted Option B1 double-proof provenance row for a federated operation
/// (`proposal`, `read`, `receipt`, or `revocation`), preserving SVID auditability
/// even after the short-lived SVID later expires (`_LD 11`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FederatedAuthProvenanceRecord {
    /// Operation category (`proposal`, `read`, `receipt`, or `revocation`).
    pub operation_kind: String,
    /// Associated record identifier (`proposal_id`, `piece_id`, or `order_id`).
    pub record_id: String,
    /// Verified Swarm `principal_id`.
    pub principal_id: String,
    /// Authentication scheme identifier (`spiffe-svid+ml-dsa-65-strict`).
    pub auth_scheme: String,
    /// Verified workload SPIFFE ID URI.
    pub spiffe_id: String,
    /// Verified lowercase trust domain.
    pub trust_domain: String,
    /// Verified SVID kind (`x509_svid` or `jwt_svid`).
    pub svid_kind: String,
    /// SHA3-512 hex fingerprint of the presented SVID bytes.
    pub svid_fingerprint_sha3_512: String,
    /// RFC 3339 expiration instant of the verified SVID.
    pub svid_expires_at: String,
    /// Trust bundle version used during verification.
    pub bundle_version: String,
    /// RFC 3339 instant at which verification succeeded.
    pub verified_at: String,
}

/// Persisted acknowledgement returned for each identical delivery of an applied
/// revocation order (`P1-08-Hamada-R4`).
///
/// The first delivery sets `delivery_seq = 1` and `is_duplicate = false`; any
/// subsequent identical delivery records a new acknowledgement (`delivery_seq >= 2`,
/// `is_duplicate = true`) carrying the exact same `decision_id` and
/// `resulting_generation` without triggering a second generation transition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevocationAcknowledgement {
    /// Stable unique identifier of this delivery acknowledgement.
    pub ack_id: String,
    /// Originating revocation order identifier.
    pub order_id: String,
    /// Stable identifier of the single applied revocation decision.
    pub decision_id: String,
    /// 1-based monotonic delivery sequence for `order_id`.
    pub delivery_seq: i64,
    /// `false` on initial application, `true` on every identical duplicate delivery.
    pub is_duplicate: bool,
    /// Policy version bound to the recorded decision.
    pub policy_version: String,
    /// Single generation reached by applying this revocation decision.
    pub resulting_generation: i64,
    /// RFC 3339 timestamp when this delivery was acknowledged.
    pub acknowledged_at: String,
}

/// Persisted authority record of an applied revocation order (`P1-08-Hamada-R4`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevocationOrderRecord {
    /// Revocation order identifier.
    pub order_id: String,
    /// Stable decision identifier shared across all acknowledgements of `order_id`.
    pub decision_id: String,
    /// Target work identifier.
    pub work_id: String,
    /// Target scope identifier.
    pub scope_id: String,
    /// Authenticated authority principal ID that issued the revocation order.
    pub authority_principal_id: String,
    /// Explicit policy version bound to the order.
    pub policy_version: String,
    /// Domain-separated SHA3-512 digest of the canonical order envelope.
    pub canonical_envelope_digest: String,
    /// Superseded holder principal ID prior to revocation.
    pub previous_holder_id: String,
    /// Superseded mandate generation prior to revocation.
    pub previous_generation: i64,
    /// Designated deputy principal ID after revocation.
    pub deputy_principal_id: String,
    /// Whether the deputy was granted scope closure authority.
    pub deputy_can_close: bool,
    /// Single resulting mandate generation after revocation.
    pub resulting_generation: i64,
    /// Single resulting scope revision after revocation.
    pub resulting_scope_revision: i64,
    /// Issuance timestamp carried by the signed envelope.
    pub issued_at: String,
    /// Timestamp when the store applied the revocation transition.
    pub applied_at: String,
}

/// Classification of a conflicting revocation order reusing an existing `order_id`
/// (`P1-08-Hamada-R4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevocationConflictKind {
    /// Same `order_id` presented with a different `policy_version`.
    PolicyVersionConflict,
    /// Same `order_id` and same `policy_version`, but modified envelope fields.
    PayloadConflict,
}

impl RevocationConflictKind {
    /// Stable snake_case identifier stored in SQLite.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PolicyVersionConflict => "policy_version_conflict",
            Self::PayloadConflict => "payload_conflict",
        }
    }

    fn parse(raw: &str) -> Result<Self, LateDecisionError> {
        match raw {
            "policy_version_conflict" => Ok(Self::PolicyVersionConflict),
            "payload_conflict" => Ok(Self::PayloadConflict),
            _ => Err(LateDecisionError::CorruptedState(
                "revocation-conflict-kind-unknown",
            )),
        }
    }
}

/// Durable audit record of a rejected conflicting revocation order (`P1-08-Hamada-R4`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevocationConflictRecord {
    /// Conflicting revocation order identifier.
    pub order_id: String,
    /// Decision identifier of the original applied order preserved unchanged.
    pub decision_id: String,
    /// Specific conflict class (policy version mismatch vs other payload mutation).
    pub conflict_kind: RevocationConflictKind,
    /// Policy version stored on the original applied order.
    pub recorded_policy_version: String,
    /// Policy version carried by the rejected incoming order.
    pub incoming_policy_version: String,
    /// Canonical envelope digest of the original applied order.
    pub recorded_digest: String,
    /// Canonical envelope digest of the rejected incoming order.
    pub incoming_digest: String,
    /// Authenticated authority principal ID that presented the conflicting order.
    pub authority_principal_id: String,
    /// RFC 3339 timestamp when the conflict was observed.
    pub observed_at: String,
}

/// Outcome returned by [`LateDecisionRelayStore::apply_revocation_order`]
/// (`P1-08-Hamada-R4`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RevocationOutcome {
    /// First delivery of a valid authorized revocation order: executed exactly
    /// one generation transition and recorded acknowledgement #1 (`is_duplicate = false`).
    Applied {
        /// Updated scope mandate after the single generation transition.
        mandate: ScopeMandate,
        /// Initial delivery acknowledgement (`delivery_seq = 1`, `is_duplicate = false`).
        ack: RevocationAcknowledgement,
    },
    /// Identical subsequent delivery of an already-applied revocation order:
    /// executed zero new transitions and recorded a distinct acknowledgement
    /// carrying the exact same `decision_id` with `is_duplicate = true`.
    Duplicate {
        /// Current persisted scope mandate (unmodified by this duplicate delivery).
        mandate: ScopeMandate,
        /// Duplicate delivery acknowledgement (`delivery_seq >= 2`, `is_duplicate = true`).
        ack: RevocationAcknowledgement,
    },
    /// Explicit conflict: incoming order reused an applied `order_id` with a
    /// different `policy_version`. Zero state mutation to scope mandate or
    /// original order; durable conflict audit entry persisted.
    PolicyVersionConflict {
        /// Colliding revocation order identifier.
        order_id: String,
        /// Original applied decision identifier preserved unchanged.
        decision_id: String,
        /// Policy version recorded on the original applied order.
        recorded_policy_version: String,
        /// Conflicting policy version carried by the incoming order.
        incoming_policy_version: String,
        /// Generation produced by the original applied decision.
        recorded_generation: i64,
        /// Current live generation of the scope (unmodified).
        current_generation: i64,
    },
    /// Explicit conflict: incoming order reused an applied `order_id` and the
    /// same `policy_version`, but modified other signed envelope fields. Zero
    /// state mutation to scope mandate or original order; durable conflict audit
    /// entry persisted.
    PayloadConflict {
        /// Colliding revocation order identifier.
        order_id: String,
        /// Original applied decision identifier preserved unchanged.
        decision_id: String,
        /// Policy version shared by both orders.
        policy_version: String,
        /// Generation produced by the original applied decision.
        recorded_generation: i64,
        /// Current live generation of the scope (unmodified).
        current_generation: i64,
    },
}

/// Lifecycle state of a tracked scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeState {
    /// Scope is open and may be relayed or closed by its current authorized holder.
    Open,
    /// Scope has been closed by a verified proposal; no further closure is permitted.
    Closed,
}

impl ScopeState {
    /// Stable wire/storage string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }

    fn parse(raw: &str) -> Result<Self, LateDecisionError> {
        match raw {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            _ => Err(LateDecisionError::CorruptedState("scope-state-unknown")),
        }
    }
}

/// Durable mandate state for a `(work_id, scope_id)` pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScopeMandate {
    /// Work identifier.
    pub work_id: String,
    /// Scope identifier.
    pub scope_id: String,
    /// Current authorized holder principal ID.
    pub holder_principal_id: String,
    /// Strictly increasing mandate generation fence.
    pub generation: i64,
    /// Strictly increasing scope revision fence.
    pub scope_revision: i64,
    /// Explicit close permission for the current holder on this scope.
    pub can_close: bool,
    /// Whether the scope is open or closed.
    pub state: ScopeState,
    /// Effective relay timestamp once transferred to a deputy (`None` before relay).
    pub transferred_at: Option<String>,
    /// Proposal ID that closed this scope, if closed.
    pub closed_by_proposal_id: Option<String>,
    /// Timestamp of closure, if closed.
    pub closed_at: Option<String>,
}

/// Typed refusal reasons preserving the distinction between stale proposals
/// (counted in A4 `distinct_stale`) and authentication/authorization/integrity
/// refusals (counted in `distinct_non_stale_refusals`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// Proposal carries an outdated mandate generation.
    StaleGeneration,
    /// Proposal author is a superseded former holder of this relayed scope.
    HolderSuperseded,
    /// Proposal carries an outdated scope revision.
    StaleRevision,
    /// Proposal expired (`evaluated_at >= expires_at`).
    ProposalExpired,
    /// Scope was already closed prior to this proposal's evaluation.
    ScopeAlreadyClosed,
    /// Attached evidence bytes do not match `envelope.evidence_digest`.
    EvidenceDigestMismatch,
    /// Classical (`Ed25519`) or hybrid (`ed25519+ml-dsa-65`) signature refused
    /// under the strict post-quantum (`ML-DSA-65`) mandate.
    PreQuantumOrHybridRefused,
    /// Author principal is not pinned in the local identity registry.
    UnknownPrincipal,
    /// Strict `ML-DSA-65` signature verification failed.
    SignatureInvalid,
    /// Presented SPIFFE SVID failed structural or cryptographic validation.
    SvidInvalid,
    /// Presented SPIFFE SVID is expired or not yet valid at `evaluated_at`.
    SvidExpired,
    /// Presented SPIFFE SVID or signing key is explicitly revoked.
    SvidRevoked,
    /// Trust domain of the bound SPIFFE ID has no registered trust bundle.
    SvidTrustDomainUnknown,
    /// Verified SPIFFE ID in the SVID does not match the bound principal's SPIFFE ID.
    SvidIdentityMismatch,
    /// Known local principal is not authorized to close this scope (or supplied
    /// a non-existent future generation).
    UnauthorizedHolder,
    /// Target `(work_id, scope_id)` does not exist in the store.
    ScopeNotFound,
}

impl RefusalReason {
    /// Stable snake_case identifier stored in SQLite and emitted in metrics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StaleGeneration => "stale_generation",
            Self::HolderSuperseded => "holder_superseded",
            Self::StaleRevision => "stale_revision",
            Self::ProposalExpired => "proposal_expired",
            Self::ScopeAlreadyClosed => "scope_already_closed",
            Self::EvidenceDigestMismatch => "evidence_digest_mismatch",
            Self::PreQuantumOrHybridRefused => "pre_quantum_or_hybrid_refused",
            Self::UnknownPrincipal => "unknown_principal",
            Self::SignatureInvalid => "signature_invalid",
            Self::SvidInvalid => "svid_invalid",
            Self::SvidExpired => "svid_expired",
            Self::SvidRevoked => "svid_revoked",
            Self::SvidTrustDomainUnknown => "svid_trust_domain_unknown",
            Self::SvidIdentityMismatch => "svid_identity_mismatch",
            Self::UnauthorizedHolder => "unauthorized_holder",
            Self::ScopeNotFound => "scope_not_found",
        }
    }

    /// Whether this refusal belongs to the stale-proposal family for A4 metrics.
    pub fn is_stale_family(self) -> bool {
        matches!(
            self,
            Self::StaleGeneration
                | Self::HolderSuperseded
                | Self::StaleRevision
                | Self::ProposalExpired
                | Self::ScopeAlreadyClosed
        )
    }

    fn parse(raw: &str) -> Result<Self, LateDecisionError> {
        match raw {
            "stale_generation" => Ok(Self::StaleGeneration),
            "holder_superseded" => Ok(Self::HolderSuperseded),
            "stale_revision" => Ok(Self::StaleRevision),
            "proposal_expired" => Ok(Self::ProposalExpired),
            "scope_already_closed" => Ok(Self::ScopeAlreadyClosed),
            "evidence_digest_mismatch" => Ok(Self::EvidenceDigestMismatch),
            "pre_quantum_or_hybrid_refused" => Ok(Self::PreQuantumOrHybridRefused),
            "unknown_principal" => Ok(Self::UnknownPrincipal),
            "signature_invalid" => Ok(Self::SignatureInvalid),
            "svid_invalid" => Ok(Self::SvidInvalid),
            "svid_expired" => Ok(Self::SvidExpired),
            "svid_revoked" => Ok(Self::SvidRevoked),
            "svid_trust_domain_unknown" => Ok(Self::SvidTrustDomainUnknown),
            "svid_identity_mismatch" => Ok(Self::SvidIdentityMismatch),
            "unauthorized_holder" => Ok(Self::UnauthorizedHolder),
            "scope_not_found" => Ok(Self::ScopeNotFound),
            _ => Err(LateDecisionError::CorruptedState("refusal-reason-unknown")),
        }
    }
}

/// Previously recorded verdict of a `proposal_id`, returned on conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedVerdict {
    /// Proposal was previously accepted.
    Accepted,
    /// Proposal was previously refused with the stored reason.
    Refused(RefusalReason),
}

/// Outcome returned by [`LateDecisionRelayStore::submit_proposal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalOutcome {
    /// First-time evaluation succeeded; closure (if requested) was applied once.
    Accepted {
        /// Accepted proposal identifier.
        proposal_id: String,
        /// Resulting scope state (`Closed` for `CloseScope`, `Open` for `Observe`).
        scope_state: ScopeState,
        /// Active mandate generation at evaluation.
        generation: i64,
    },
    /// Identical replay of a previously accepted proposal; zero new business effect.
    ReplayAccepted {
        /// Replayed proposal identifier.
        proposal_id: String,
        /// Current persisted scope state.
        scope_state: ScopeState,
        /// Generation recorded on initial acceptance.
        generation: i64,
    },
    /// First-time evaluation refused; refusal durably recorded, zero closure applied.
    Refused {
        /// Refused proposal identifier.
        proposal_id: String,
        /// Typed refusal cause.
        reason: RefusalReason,
        /// Generation declared by the proposal.
        observed_generation: i64,
        /// Current scope generation at refusal (0 if scope did not exist).
        current_generation: i64,
        /// Logical evidence piece ID preserved for the authorized deputy, if any.
        evidence_piece_id: Option<String>,
    },
    /// Identical replay of a previously refused proposal; zero closure and zero
    /// duplicate evidence piece created.
    ReplayRefused {
        /// Replayed refused proposal identifier.
        proposal_id: String,
        /// Original refusal cause preserved from first evaluation.
        reason: RefusalReason,
        /// Generation declared by the proposal.
        observed_generation: i64,
        /// Current scope generation observed at first refusal.
        current_generation: i64,
        /// Existing single logical evidence piece ID, if one was preserved.
        evidence_piece_id: Option<String>,
    },
    /// Same `proposal_id` submitted with modified canonical bytes (payload,
    /// signature, or attached evidence). Existing verdict is preserved untouched
    /// and zero business mutation occurs.
    Conflict {
        /// Conflicting proposal identifier.
        proposal_id: String,
        /// Original immutable verdict that remains in force.
        existing_verdict: RecordedVerdict,
    },
}

/// Durable handover delivery state for a preserved evidence piece (`HAMADA-A3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverDeliveryState {
    /// Durably preserved in the refusal trace; not yet dispatched to the deputy.
    Preserved,
    /// Dispatched to the deputy; awaiting signed receipt confirmation.
    InFlight,
    /// Interruption occurred during delivery; reception outcome is unknown until
    /// reconciled with the deputy's independent witness.
    Unknown,
    /// Cryptographically verified deputy receipt recorded; handover complete.
    ReceiptVerified,
}

impl HandoverDeliveryState {
    /// Stable storage/metric string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preserved => "preserved",
            Self::InFlight => "in_flight",
            Self::Unknown => "unknown",
            Self::ReceiptVerified => "receipt_verified",
        }
    }

    fn parse(raw: &str) -> Result<Self, LateDecisionError> {
        match raw {
            "preserved" => Ok(Self::Preserved),
            "in_flight" => Ok(Self::InFlight),
            "unknown" => Ok(Self::Unknown),
            "receipt_verified" => Ok(Self::ReceiptVerified),
            _ => Err(LateDecisionError::CorruptedState("delivery-state-unknown")),
        }
    }
}

/// Persisted metadata for a preserved post-relay evidence piece (`HAMADA-A3`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EvidencePieceRecord {
    /// Deterministic logical piece identifier bound to `(proposal_id, evidence_digest)`.
    pub piece_id: String,
    /// Originating refused proposal identifier.
    pub proposal_id: String,
    /// Work identifier.
    pub work_id: String,
    /// Scope identifier.
    pub scope_id: String,
    /// Authenticated author principal ID of the refused proposal.
    pub source_author_id: String,
    /// Outdated generation declared by the refused proposal.
    pub observed_generation: i64,
    /// Active post-relay generation of the deputy at refusal time.
    pub relay_generation: i64,
    /// Effective relay timestamp of the scope.
    pub transferred_at: String,
    /// Refusal reason that triggered preservation.
    pub refusal_reason: RefusalReason,
    /// Timestamp at which the proposal was refused and the piece preserved.
    pub refused_at: String,
    /// SHA3-512 hex digest of the preserved bytes.
    pub evidence_digest: String,
    /// Optional internal engine acknowledgement timestamp (never a deputy receipt).
    pub internal_ack_at: Option<String>,
    /// Current durable delivery state.
    pub delivery_state: HandoverDeliveryState,
    /// Timestamp of the latest persisted delivery state transition.
    pub last_transition_at: String,
    /// Verified deputy receipt ID once `ReceiptVerified`.
    pub receipt_id: Option<String>,
    /// Verified deputy principal ID once `ReceiptVerified`.
    pub receipt_deputy_id: Option<String>,
    /// Timestamp of verified deputy reception once `ReceiptVerified`.
    pub receipt_verified_at: Option<String>,
}

/// Payload handed to a [`DeputyInboxWitness`] during evidence handover delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidencePieceDelivery {
    /// Logical piece identifier.
    pub piece_id: String,
    /// Originating refused proposal identifier.
    pub proposal_id: String,
    /// Work identifier.
    pub work_id: String,
    /// Scope identifier.
    pub scope_id: String,
    /// Active post-relay generation.
    pub relay_generation: i64,
    /// SHA3-512 hex digest of `evidence_bytes`.
    pub evidence_digest: String,
    /// Complete immutable evidence bytes.
    pub evidence_bytes: Vec<u8>,
}

/// Result of an authorized evidence piece read (`HAMADA-A3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedEvidenceRead {
    /// Preserved piece metadata.
    pub record: EvidencePieceRecord,
    /// Exact evidence bytes re-verified against `record.evidence_digest` on read.
    pub evidence_bytes: Vec<u8>,
}

/// Result of [`LateDecisionRelayStore::reconcile_or_resume_handover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoverReconcileResult {
    /// Piece was already `ReceiptVerified`; zero duplicate delivery performed.
    AlreadyVerified(EvidencePieceRecord),
    /// Piece was delivered and verified on the initial attempt.
    DeliveredAndVerified(EvidencePieceRecord),
    /// Piece was `Unknown` after interruption; reconciled against an existing
    /// verified receipt at the deputy with zero duplicate delivery.
    ReconciledExistingReceipt(EvidencePieceRecord),
    /// Piece was `Unknown` after interruption; absent at the deputy, so resumed
    /// once and verified upon signed deputy receipt with zero loss.
    ResumedAndVerified(EvidencePieceRecord),
}

/// Audit entry recorded for every read attempt targeting an existing evidence
/// piece (`HAMADA-A3`), including both authenticated refusals and
/// unauthenticated/bad-signature attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceReadAuditEntry {
    /// Logical piece identifier.
    pub piece_id: String,
    /// Declared or verified caller principal ID.
    pub reader_principal_id: String,
    /// `true` when bytes were disclosed after authorization; `false` when refused.
    pub authorized: bool,
    /// Stable refusal reason when `authorized == false`.
    pub refusal_reason: Option<String>,
    /// Request timestamp.
    pub observed_at: String,
}

/// Independent business recipient boundary called ONLY on freshly accepted
/// `CloseScope` proposals (`HAMADA-A2`).
///
/// Implementing this trait outside the SQLite store enables separate verification
/// of internal engine state and real business effect counts.
pub trait BusinessRecipient {
    /// Apply a single authorized scope closure on the business recipient.
    ///
    /// Returning `Err` aborts the acceptance transaction so the store never
    /// records a closure that the recipient rejected.
    fn apply_scope_closure(
        &mut self,
        work_id: &str,
        scope_id: &str,
        proposal_id: &str,
        generation: i64,
    ) -> Result<(), String>;
}

/// Independent deputy inbox boundary for handover delivery and reconciliation
/// after interruption (`HAMADA-A3`).
pub trait DeputyInboxWitness {
    /// Query whether the deputy already possesses a signed receipt for `piece_id`.
    ///
    /// Used when recovering from [`HandoverDeliveryState::Unknown`] or
    /// [`HandoverDeliveryState::InFlight`] to avoid duplicate delivery if the
    /// deputy already received the piece before interruption.
    fn find_verified_receipt(
        &self,
        piece_id: &str,
    ) -> Result<Option<SignedDeputyReceipt>, String>;

    /// Deliver `piece` to the deputy and return the deputy's signed receipt.
    ///
    /// Returning `Err` signals an interrupted or failed delivery; the store
    /// persists [`HandoverDeliveryState::Unknown`] so no handover is silently lost.
    fn deliver_evidence_piece(
        &mut self,
        piece: &EvidencePieceDelivery,
    ) -> Result<SignedDeputyReceipt, String>;
}

fn statement<T>(
    conn: &Connection,
    sql: &str,
    run: impl FnOnce(&mut Statement<'_>) -> Result<T, LateDecisionError>,
) -> Result<T, LateDecisionError> {
    let mut stmt = conn.prepare(sql)?;
    let result = run(&mut stmt);
    match (result, stmt.finalize()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(err), Ok(())) => Err(err),
        (Ok(_), Err(err)) => Err(LateDecisionError::Sql(err)),
        (Err(primary), Err(cleanup)) => Err(LateDecisionError::Cleanup {
            primary: Box::new(primary),
            cleanup: Box::new(LateDecisionError::Sql(cleanup)),
        }),
    }
}

fn parse_rfc3339(raw: &str, code: &'static str) -> Result<OffsetDateTime, LateDecisionError> {
    swarm_wire_json::go_rfc3339::parse(raw).map_err(|e| LateDecisionError::Timestamp(code, e))
}

fn finish_tx<T>(
    tx: rusqlite::Transaction<'_>,
    result: Result<T, LateDecisionError>,
) -> Result<T, LateDecisionError> {
    match result {
        Ok(value) => {
            tx.commit()?;
            Ok(value)
        }
        Err(primary) => match tx.rollback() {
            Ok(()) => Err(primary),
            Err(cleanup) => Err(LateDecisionError::Cleanup {
                primary: Box::new(primary),
                cleanup: Box::new(LateDecisionError::Sql(cleanup)),
            }),
        },
    }
}

fn deterministic_piece_id(proposal_id: &str, evidence_digest: &str) -> String {
    let mut input = Vec::with_capacity(proposal_id.len() + evidence_digest.len() + 32);
    input.extend_from_slice(b"swarm-hamada-piece-v1\0");
    input.extend_from_slice(proposal_id.as_bytes());
    input.push(0);
    input.extend_from_slice(evidence_digest.as_bytes());
    let digest = sha3_512_hex(&input);
    format!("piece-{}", &digest[..24])
}

/// Dedicated durable SQLite store implementing `SWARM-APEX-HAMADA-R1` lots A2–A4
/// and `P1-08-Hamada-R4` signed revocation orders.
pub struct LateDecisionRelayStore {
    conn: Connection,
}

impl LateDecisionRelayStore {
    /// Open or initialize the dedicated SQLite store at `path`.
    ///
    /// Preconditions: parent directory must exist and be writable; never point
    /// this at a live Swarm mission database.
    /// Side effects: checks `PRAGMA main.user_version` and exact expected table
    /// sets (`user_version == 0` must be empty; `user_version == 1` must match
    /// the exact 8 epoch-1 tables; `user_version == 2` must match the exact 12
    /// epoch-2 tables) **before** executing any write pragma such as
    /// `PRAGMA journal_mode = WAL`, so any foreign, extra-table, or wrong-version
    /// database is refused without mutating its header or creating WAL sidecar
    /// files. Verified epoch-1 stores upgrade additively to epoch 2 inside an
    /// `IMMEDIATE` transaction while preserving all epoch-1 rows.
    /// Errors: returns [`LateDecisionError::SchemaVersion`] on unexpected
    /// `user_version`, or [`LateDecisionError::CorruptedState`]
    /// (`"late-decision-foreign-database"`) when `sqlite_master` does not match
    /// the exact expected schema for the observed `user_version`.
    pub fn open(path: &Path) -> Result<Self, LateDecisionError> {
        let mut conn = Connection::open(path)?;
        // Read-only pre-check BEFORE setting WAL so wrong-version or foreign DBs
        // are never mutated (including DB header bytes 18-19 and -wal/-shm files).
        let observed: i64 = statement(&conn, "PRAGMA main.user_version", |stmt| {
            Ok(stmt.query_row([], |row| row.get(0))?)
        })?;
        if observed == 0 {
            let table_count: i64 = statement(
                &conn,
                "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
                |stmt| Ok(stmt.query_row([], |row| row.get(0))?),
            )?;
            if table_count > 0 {
                return Err(LateDecisionError::CorruptedState(
                    "late-decision-foreign-database",
                ));
            }
        } else if observed == 1 {
            verify_exact_tables_on(&conn, &V1_REQUIRED_TABLES)?;
        } else if observed == 2 {
            verify_exact_tables_on(&conn, &V2_REQUIRED_TABLES)?;
        } else if observed == LATE_DECISION_STORE_SCHEMA_VERSION {
            verify_exact_tables_on(&conn, &V3_REQUIRED_TABLES)?;
        } else {
            return Err(LateDecisionError::SchemaVersion {
                observed,
                expected: LATE_DECISION_STORE_SCHEMA_VERSION,
            });
        }

        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;",
        )?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let init_result = (|| -> Result<(), LateDecisionError> {
            let recheck: i64 = statement(&tx, "PRAGMA main.user_version", |stmt| {
                Ok(stmt.query_row([], |row| row.get(0))?)
            })?;
            if recheck == 0 {
                let table_count: i64 = statement(
                    &tx,
                    "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
                    |stmt| Ok(stmt.query_row([], |row| row.get(0))?),
                )?;
                if table_count > 0 {
                    return Err(LateDecisionError::CorruptedState(
                        "late-decision-foreign-database",
                    ));
                }
                tx.execute_batch(SCHEMA_SQL)?;
                tx.execute_batch(SCHEMA_V2_ADDITIVE_SQL)?;
                tx.execute_batch(SCHEMA_V3_ADDITIVE_SQL)?;
                tx.execute_batch(&format!(
                    "PRAGMA main.user_version = {LATE_DECISION_STORE_SCHEMA_VERSION};"
                ))?;
            } else if recheck == 1 {
                verify_exact_tables_on(&tx, &V1_REQUIRED_TABLES)?;
                tx.execute_batch(SCHEMA_V2_ADDITIVE_SQL)?;
                tx.execute_batch(SCHEMA_V3_ADDITIVE_SQL)?;
                tx.execute_batch(&format!(
                    "PRAGMA main.user_version = {LATE_DECISION_STORE_SCHEMA_VERSION};"
                ))?;
            } else if recheck == 2 {
                verify_exact_tables_on(&tx, &V2_REQUIRED_TABLES)?;
                tx.execute_batch(SCHEMA_V3_ADDITIVE_SQL)?;
                tx.execute_batch(&format!(
                    "PRAGMA main.user_version = {LATE_DECISION_STORE_SCHEMA_VERSION};"
                ))?;
            } else if recheck == LATE_DECISION_STORE_SCHEMA_VERSION {
                verify_exact_tables_on(&tx, &V3_REQUIRED_TABLES)?;
            } else {
                return Err(LateDecisionError::SchemaVersion {
                    observed: recheck,
                    expected: LATE_DECISION_STORE_SCHEMA_VERSION,
                });
            }
            Ok(())
        })();
        finish_tx(tx, init_result)?;
        Ok(Self { conn })
    }

    /// Open an existing late-decision relay SQLite store strictly read-only
    /// (`SQLITE_OPEN_READ_ONLY`, `PRAGMA query_only = ON`) without creating
    /// files, setting WAL, or running schema migrations.
    ///
    /// Preconditions: `path` must point to an existing v2 (12 tables) or v3
    /// (15 tables) store matching the exact expected table set.
    /// Errors: returns [`LateDecisionError::SchemaVersion`] on other schema
    /// versions, [`LateDecisionError::CorruptedState`] on foreign/incomplete
    /// schemas, or [`LateDecisionError::Sql`] on open/IO failures.
    pub fn open_readonly(path: &Path) -> Result<Self, LateDecisionError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let validated = (|| -> Result<(), LateDecisionError> {
            conn.execute_batch("PRAGMA query_only = ON;")?;
            let observed: i64 = statement(&conn, "PRAGMA main.user_version", |stmt| {
                Ok(stmt.query_row([], |row| row.get(0))?)
            })?;
            if observed == 2 {
                verify_exact_tables_on(&conn, &V2_REQUIRED_TABLES)?;
            } else if observed == LATE_DECISION_STORE_SCHEMA_VERSION {
                verify_exact_tables_on(&conn, &V3_REQUIRED_TABLES)?;
            } else {
                return Err(LateDecisionError::SchemaVersion {
                    observed,
                    expected: LATE_DECISION_STORE_SCHEMA_VERSION,
                });
            }
            Ok(())
        })();
        match validated {
            Ok(()) => Ok(Self { conn }),
            Err(primary) => match conn.close() {
                Ok(()) => Err(primary),
                Err((_, cleanup)) => Err(LateDecisionError::Cleanup {
                    primary: Box::new(primary),
                    cleanup: Box::new(LateDecisionError::Sql(cleanup)),
                }),
            },
        }
    }

    /// Explicitly close the underlying SQLite connection, surfacing any close
    /// failure instead of discarding it on `Drop`.
    pub fn close(self) -> Result<(), LateDecisionError> {
        self.conn
            .close()
            .map_err(|(_, err)| LateDecisionError::Sql(err))
    }

    /// Register a new open scope mandate at `generation` and `scope_revision`.
    ///
    /// Preconditions: all identifiers must satisfy `swarm_identity_contract::name`,
    /// `generation > 0`, `scope_revision > 0`, and `(work_id, scope_id)` must not
    /// already exist.
    /// Side effects: inserts the initial `scope_mandates` row and grants the
    /// initial holder read permission for its generation.
    pub fn register_scope(
        &mut self,
        work_id: &str,
        scope_id: &str,
        holder_principal_id: &str,
        generation: i64,
        scope_revision: i64,
        can_close: bool,
    ) -> Result<ScopeMandate, LateDecisionError> {
        if !swarm_identity_contract::name(work_id.as_bytes())
            || !swarm_identity_contract::name(scope_id.as_bytes())
            || !swarm_identity_contract::name(holder_principal_id.as_bytes())
            || generation <= 0
            || scope_revision <= 0
        {
            return Err(LateDecisionError::InvalidInput("scope-registration-invalid"));
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<ScopeMandate, LateDecisionError> {
            let existing = load_mandate_on(&tx, work_id, scope_id)?;
            if existing.is_some() {
                return Err(LateDecisionError::InvalidInput("scope-already-registered"));
            }
            statement(
                &tx,
                "INSERT INTO scope_mandates (
                    work_id, scope_id, holder_principal_id, generation, scope_revision,
                    can_close, state, transferred_at, closed_by_proposal_id, closed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', NULL, NULL, NULL)",
                |stmt| {
                    stmt.execute(params![
                        work_id,
                        scope_id,
                        holder_principal_id,
                        generation,
                        scope_revision,
                        i64::from(can_close),
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "INSERT INTO scope_evidence_readers (work_id, scope_id, generation, principal_id)
                 VALUES (?1, ?2, ?3, ?4)",
                |stmt| {
                    stmt.execute(params![work_id, scope_id, generation, holder_principal_id])?;
                    Ok(())
                },
            )?;
            load_mandate_on(&tx, work_id, scope_id)?
                .ok_or(LateDecisionError::CorruptedState("registered-scope-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Relay an open scope mandate from its current holder to `deputy_principal_id`.
    ///
    /// Preconditions: scope must exist and be [`ScopeState::Open`];
    /// `deputy_principal_id` must differ from the current holder; `transferred_at`
    /// must be valid RFC 3339; any `extra_authorized_readers` must be valid names.
    /// Side effects: records the superseded holder in `scope_holder_history`,
    /// advances `generation` and `scope_revision` by 1, sets `transferred_at`,
    /// revokes the former holder's close and handover-read authority, grants
    /// `deputy_principal_id` deputy receipt/close authority, and grants
    /// `extra_authorized_readers` **read-only** access to handover evidence
    /// (never deputy receipt signing authority).
    pub fn relay_scope_mandate(
        &mut self,
        work_id: &str,
        scope_id: &str,
        deputy_principal_id: &str,
        deputy_can_close: bool,
        transferred_at: &str,
        extra_authorized_readers: &[&str],
    ) -> Result<ScopeMandate, LateDecisionError> {
        if !swarm_identity_contract::name(work_id.as_bytes())
            || !swarm_identity_contract::name(scope_id.as_bytes())
            || !swarm_identity_contract::name(deputy_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("relay-identity-invalid"));
        }
        parse_rfc3339(transferred_at, "relay-transferred-at-invalid")?;
        let mut readers = BTreeSet::new();
        readers.insert(deputy_principal_id.to_string());
        for reader in extra_authorized_readers {
            if !swarm_identity_contract::name(reader.as_bytes()) {
                return Err(LateDecisionError::InvalidInput("relay-reader-invalid"));
            }
            readers.insert((*reader).to_string());
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<ScopeMandate, LateDecisionError> {
            let current = load_mandate_on(&tx, work_id, scope_id)?
                .ok_or(LateDecisionError::NotFound("relay-scope-not-found"))?;
            if current.state != ScopeState::Open {
                return Err(LateDecisionError::InvalidTransition(
                    "relay-scope-already-closed",
                ));
            }
            if current.holder_principal_id == deputy_principal_id {
                return Err(LateDecisionError::InvalidInput(
                    "relay-deputy-same-as-holder",
                ));
            }
            let next_generation = current
                .generation
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("relay-generation-overflow"))?;
            let next_revision = current
                .scope_revision
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("relay-revision-overflow"))?;

            statement(
                &tx,
                "INSERT INTO scope_holder_history (
                    work_id, scope_id, holder_principal_id, generation, relayed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
                |stmt| {
                    stmt.execute(params![
                        work_id,
                        scope_id,
                        current.holder_principal_id,
                        current.generation,
                        transferred_at,
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "UPDATE scope_mandates
                 SET holder_principal_id = ?3,
                     generation = ?4,
                     scope_revision = ?5,
                     can_close = ?6,
                     transferred_at = ?7
                 WHERE work_id = ?1 AND scope_id = ?2",
                |stmt| {
                    stmt.execute(params![
                        work_id,
                        scope_id,
                        deputy_principal_id,
                        next_generation,
                        next_revision,
                        i64::from(deputy_can_close),
                        transferred_at,
                    ])?;
                    Ok(())
                },
            )?;
            for reader in &readers {
                statement(
                    &tx,
                    "INSERT INTO scope_evidence_readers (work_id, scope_id, generation, principal_id)
                     VALUES (?1, ?2, ?3, ?4)",
                    |stmt| {
                        stmt.execute(params![work_id, scope_id, next_generation, reader])?;
                        Ok(())
                    },
                )?;
            }
            load_mandate_on(&tx, work_id, scope_id)?
                .ok_or(LateDecisionError::CorruptedState("relayed-scope-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Record arrival of a proposal before evaluation (`received_without_verdict`
    /// tracking for A4).
    ///
    /// Idempotent for the exact same `(proposal_id, work_id, scope_id)`.
    pub fn record_proposal_received(
        &mut self,
        proposal_id: &str,
        work_id: &str,
        scope_id: &str,
        received_at: &str,
    ) -> Result<(), LateDecisionError> {
        if !swarm_identity_contract::name(proposal_id.as_bytes())
            || !swarm_identity_contract::name(work_id.as_bytes())
            || !swarm_identity_contract::name(scope_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("received-proposal-invalid"));
        }
        parse_rfc3339(received_at, "received-at-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<(), LateDecisionError> {
            let existing: Option<(String, String)> = statement(
                &tx,
                "SELECT work_id, scope_id FROM received_proposals WHERE proposal_id = ?1",
                |stmt| {
                    Ok(stmt
                        .query_row([proposal_id], |row| Ok((row.get(0)?, row.get(1)?)))
                        .optional()?)
                },
            )?;
            if let Some((old_work, old_scope)) = existing {
                if old_work != work_id || old_scope != scope_id {
                    return Err(LateDecisionError::InvalidInput(
                        "received-proposal-scope-conflict",
                    ));
                }
                return Ok(());
            }
            statement(
                &tx,
                "INSERT INTO received_proposals (proposal_id, work_id, scope_id, received_at)
                 VALUES (?1, ?2, ?3, ?4)",
                |stmt| {
                    stmt.execute(params![proposal_id, work_id, scope_id, received_at])?;
                    Ok(())
                },
            )?;
            Ok(())
        })();
        finish_tx(tx, result)
    }

    /// Evaluate and durably record a signed decision proposal (`HAMADA-A1`, `A2`, `A3`).
    ///
    /// # Guarantees
    /// - Replaying an identical previously accepted proposal returns
    ///   [`ProposalOutcome::ReplayAccepted`] without invoking `recipient`.
    /// - Replaying an identical previously refused proposal returns
    ///   [`ProposalOutcome::ReplayRefused`] with the same single `evidence_piece_id`
    ///   and without invoking `recipient` or creating a duplicate piece.
    /// - Submitting modified bytes under an already recorded `proposal_id`
    ///   (accepted or refused) returns [`ProposalOutcome::Conflict`], logs the
    ///   conflict event, and leaves existing state and `recipient` untouched.
    /// - Unauthorized principals who are neither the current holder nor a
    ///   superseded former holder are always refused with
    ///   [`RefusalReason::UnauthorizedHolder`] (non-stale family) before
    ///   staleness checks so outsiders cannot inflate A4 `distinct_stale`.
    /// - Authenticated stale post-relay proposals from a superseded former holder
    ///   carrying non-empty `evidence_bytes` preserve exactly one logical
    ///   evidence piece for the current authorized deputy in
    ///   [`HandoverDeliveryState::Preserved`].
    /// - All local SQL writes (`scope_mandates`, `evaluated_proposals`,
    ///   `proposal_events`) execute inside the transaction **before** calling
    ///   `recipient.apply_scope_closure`; if the recipient fails, the transaction
    ///   rolls back cleanly; if the recipient succeeds and `tx.commit()` fails,
    ///   [`LateDecisionError::CommitAfterRecipientEffect`] is returned so the
    ///   applied external effect is never hidden as a plain storage failure.
    pub fn submit_proposal(
        &mut self,
        proposal: &SignedDecisionProposal,
        evidence_bytes: &[u8],
        evaluated_at: &str,
        registry: &LocalIdentityRegistry,
        recipient: &mut dyn BusinessRecipient,
    ) -> Result<ProposalOutcome, LateDecisionError> {
        proposal.envelope.validate_structure()?;
        let evaluated_instant = parse_rfc3339(evaluated_at, "evaluated-at-invalid")?;
        let expires_instant =
            parse_rfc3339(&proposal.envelope.expires_at, "proposal-expires-at-invalid")?;
        let canonical_digest = proposal.canonical_request_digest(evidence_bytes)?;
        let env = &proposal.envelope;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut recipient_applied = false;
        let outcome_result = (|| -> Result<ProposalOutcome, LateDecisionError> {
            // Step 1: Durable replay & conflict detection for BOTH accepted and refused proposals.
            if let Some(existing) = load_evaluated_proposal_on(&tx, &env.proposal_id)? {
                if existing.canonical_request_digest != canonical_digest {
                    insert_proposal_event_on(
                        &tx,
                        &env.proposal_id,
                        "conflict",
                        None,
                        evaluated_at,
                        &canonical_digest,
                    )?;
                    return Ok(ProposalOutcome::Conflict {
                        proposal_id: env.proposal_id.clone(),
                        existing_verdict: existing.verdict,
                    });
                }
                return match existing.verdict {
                    RecordedVerdict::Accepted => {
                        let current_state = load_mandate_on(&tx, &existing.work_id, &existing.scope_id)?
                            .ok_or(LateDecisionError::CorruptedState(
                                "accepted-proposal-scope-missing",
                            ))?
                            .state;
                        insert_proposal_event_on(
                            &tx,
                            &env.proposal_id,
                            "replay_accepted",
                            None,
                            evaluated_at,
                            &canonical_digest,
                        )?;
                        Ok(ProposalOutcome::ReplayAccepted {
                            proposal_id: env.proposal_id.clone(),
                            scope_state: current_state,
                            generation: existing.generation,
                        })
                    }
                    RecordedVerdict::Refused(reason) => {
                        insert_proposal_event_on(
                            &tx,
                            &env.proposal_id,
                            "replay_refused",
                            Some(reason.as_str()),
                            evaluated_at,
                            &canonical_digest,
                        )?;
                        Ok(ProposalOutcome::ReplayRefused {
                            proposal_id: env.proposal_id.clone(),
                            reason,
                            observed_generation: existing.generation,
                            current_generation: existing.observed_current_generation,
                            evidence_piece_id: existing.evidence_piece_id,
                        })
                    }
                };
            }

            // Step 2 (A1): Verify evidence content digest and pinned local strict ML-DSA-65 signature.
            // Content integrity and authorship NEVER establish closure authority.
            let mandate_opt = load_mandate_on(&tx, &env.work_id, &env.scope_id)?;
            let current_generation = mandate_opt.as_ref().map_or(0, |m| m.generation);
            let current_holder = mandate_opt
                .as_ref()
                .map_or_else(String::new, |m| m.holder_principal_id.clone());

            let auth = match proposal.verify_content_and_signature(evidence_bytes, registry) {
                Ok(auth) => auth,
                Err(failure) => {
                    let reason = match failure {
                        ProposalAuthFailure::EvidenceDigestMismatch => {
                            RefusalReason::EvidenceDigestMismatch
                        }
                        ProposalAuthFailure::PreQuantumOrHybridRefused => {
                            RefusalReason::PreQuantumOrHybridRefused
                        }
                        ProposalAuthFailure::UnknownPrincipal => RefusalReason::UnknownPrincipal,
                        ProposalAuthFailure::SignatureInvalid => RefusalReason::SignatureInvalid,
                        ProposalAuthFailure::SvidInvalid => RefusalReason::SvidInvalid,
                        ProposalAuthFailure::SvidExpired => RefusalReason::SvidExpired,
                        ProposalAuthFailure::SvidRevoked => RefusalReason::SvidRevoked,
                        ProposalAuthFailure::SvidTrustDomainUnknown => {
                            RefusalReason::SvidTrustDomainUnknown
                        }
                        ProposalAuthFailure::SvidIdentityMismatch => {
                            RefusalReason::SvidIdentityMismatch
                        }
                    };
                    return persist_refusal_on(
                        &tx,
                        env,
                        &canonical_digest,
                        evaluated_at,
                        reason,
                        current_generation,
                        &current_holder,
                        None,
                    );
                }
            };

            let Some(mandate) = mandate_opt else {
                return persist_refusal_on(
                    &tx,
                    env,
                    &canonical_digest,
                    evaluated_at,
                    RefusalReason::ScopeNotFound,
                    0,
                    "",
                    None,
                );
            };

            // Step 3 (A1 + A2): Establish principal relationship FIRST so unrelated
            // outsiders are ALWAYS classified as UnauthorizedHolder (non-stale family)
            // and never inflate A4 distinct_stale.
            let is_current_holder = auth.principal_id == mandate.holder_principal_id;
            let was_former_holder =
                is_former_holder_on(&tx, &env.work_id, &env.scope_id, &auth.principal_id)?;

            let refusal_reason = if !is_current_holder && !was_former_holder {
                Some(RefusalReason::UnauthorizedHolder)
            } else if evaluated_instant >= expires_instant {
                Some(RefusalReason::ProposalExpired)
            } else if mandate.state == ScopeState::Closed {
                Some(RefusalReason::ScopeAlreadyClosed)
            } else if env.generation > mandate.generation {
                Some(RefusalReason::UnauthorizedHolder)
            } else if env.generation < mandate.generation {
                Some(RefusalReason::StaleGeneration)
            } else if !is_current_holder {
                // `was_former_holder` submitting under current generation after relay.
                if mandate.transferred_at.is_some() {
                    Some(RefusalReason::HolderSuperseded)
                } else {
                    Some(RefusalReason::UnauthorizedHolder)
                }
            } else if env.scope_revision != mandate.scope_revision {
                Some(RefusalReason::StaleRevision)
            } else if env.action == ProposalAction::CloseScope && !mandate.can_close {
                Some(RefusalReason::UnauthorizedHolder)
            } else {
                None
            };

            if let Some(reason) = refusal_reason {
                // Step 4 (A3): Preserve ONE logical evidence piece ONLY when an
                // authenticated superseded former holder's stale proposal arrives
                // after relay with non-empty evidence bytes.
                let preserve_for_deputy = !evidence_bytes.is_empty()
                    && mandate.transferred_at.is_some()
                    && reason.is_stale_family()
                    && was_former_holder
                    && !is_current_holder;

                let piece_id = if preserve_for_deputy {
                    let transferred_at = mandate
                        .transferred_at
                        .as_deref()
                        .ok_or(LateDecisionError::CorruptedState("relay-timestamp-missing"))?;
                    let pid = deterministic_piece_id(&env.proposal_id, &auth.evidence_digest);
                    statement(
                        &tx,
                        "INSERT INTO evidence_pieces (
                            piece_id, proposal_id, work_id, scope_id, source_author_id,
                            observed_generation, relay_generation, transferred_at,
                            refusal_reason, refused_at, evidence_digest, evidence_bytes,
                            internal_ack_at, delivery_state, last_transition_at,
                            receipt_id, receipt_deputy_id, receipt_verified_at, receipt_signature
                         ) VALUES (
                            ?1, ?2, ?3, ?4, ?5,
                            ?6, ?7, ?8,
                            ?9, ?10, ?11, ?12,
                            NULL, 'preserved', ?10,
                            NULL, NULL, NULL, NULL
                         )",
                        |stmt| {
                            stmt.execute(params![
                                &pid,
                                &env.proposal_id,
                                &env.work_id,
                                &env.scope_id,
                                &auth.principal_id,
                                env.generation,
                                mandate.generation,
                                transferred_at,
                                reason.as_str(),
                                evaluated_at,
                                &auth.evidence_digest,
                                evidence_bytes,
                            ])?;
                            Ok(())
                        },
                    )?;
                    Some(pid)
                } else {
                    None
                };

                return persist_refusal_on(
                    &tx,
                    env,
                    &canonical_digest,
                    evaluated_at,
                    reason,
                    mandate.generation,
                    &mandate.holder_principal_id,
                    piece_id,
                );
            }

            // Step 5 (A2): Perform all local SQL writes BEFORE invoking the external
            // business recipient so SQL constraint/storage errors never leak a closure.
            let next_state = match env.action {
                ProposalAction::CloseScope => {
                    statement(
                        &tx,
                        "UPDATE scope_mandates
                         SET state = 'closed',
                             closed_by_proposal_id = ?3,
                             closed_at = ?4
                         WHERE work_id = ?1 AND scope_id = ?2",
                        |stmt| {
                            stmt.execute(params![
                                &env.work_id,
                                &env.scope_id,
                                &env.proposal_id,
                                evaluated_at,
                            ])?;
                            Ok(())
                        },
                    )?;
                    ScopeState::Closed
                }
                ProposalAction::Observe => ScopeState::Open,
            };

            statement(
                &tx,
                "INSERT INTO evaluated_proposals (
                    proposal_id, canonical_request_digest, work_id, scope_id,
                    author_principal_id, generation, scope_revision, action,
                    evidence_digest, expires_at, evaluated_at, verdict,
                    refusal_reason, observed_current_generation, observed_current_holder,
                    evidence_piece_id
                 ) VALUES (
                    ?1, ?2, ?3, ?4,
                    ?5, ?6, ?7, ?8,
                    ?9, ?10, ?11, 'accepted',
                    NULL, ?12, ?13,
                    NULL
                 )",
                |stmt| {
                    stmt.execute(params![
                        &env.proposal_id,
                        &canonical_digest,
                        &env.work_id,
                        &env.scope_id,
                        &auth.principal_id,
                        env.generation,
                        env.scope_revision,
                        env.action.as_str(),
                        &auth.evidence_digest,
                        &env.expires_at,
                        evaluated_at,
                        mandate.generation,
                        &mandate.holder_principal_id,
                    ])?;
                    Ok(())
                },
            )?;
            insert_proposal_event_on(
                &tx,
                &env.proposal_id,
                "accepted",
                None,
                evaluated_at,
                &canonical_digest,
            )?;

            if env.action == ProposalAction::CloseScope {
                recipient
                    .apply_scope_closure(
                        &env.work_id,
                        &env.scope_id,
                        &env.proposal_id,
                        mandate.generation,
                    )
                    .map_err(LateDecisionError::RecipientFailed)?;
                recipient_applied = true;
            }

            Ok(ProposalOutcome::Accepted {
                proposal_id: env.proposal_id.clone(),
                scope_state: next_state,
                generation: mandate.generation,
            })
        })();

        match outcome_result {
            Ok(outcome) => match tx.commit() {
                Ok(()) => Ok(outcome),
                Err(cause) if recipient_applied => Err(LateDecisionError::CommitAfterRecipientEffect {
                    proposal_id: env.proposal_id.clone(),
                    cause,
                }),
                Err(cause) => Err(LateDecisionError::Sql(cause)),
            },
            Err(primary) => match tx.rollback() {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(LateDecisionError::Cleanup {
                    primary: Box::new(primary),
                    cleanup: Box::new(LateDecisionError::Sql(cleanup)),
                }),
            },
        }
    }

    /// Record an internal engine acknowledgement on a preserved piece (`HAMADA-A3`).
    ///
    /// Explicitly keeps `delivery_state` unchanged (never promotes to
    /// [`HandoverDeliveryState::ReceiptVerified`] and never counts as deputy read
    /// or verified receipt).
    pub fn record_internal_ack(
        &mut self,
        piece_id: &str,
        acked_at: &str,
    ) -> Result<EvidencePieceRecord, LateDecisionError> {
        if !swarm_identity_contract::name(piece_id.as_bytes()) {
            return Err(LateDecisionError::InvalidInput("piece-id-invalid"));
        }
        parse_rfc3339(acked_at, "internal-ack-timestamp-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<EvidencePieceRecord, LateDecisionError> {
            let existing = load_piece_on(&tx, piece_id)?
                .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
            if existing.0.internal_ack_at.is_none() {
                statement(
                    &tx,
                    "UPDATE evidence_pieces SET internal_ack_at = ?2 WHERE piece_id = ?1",
                    |stmt| {
                        stmt.execute(params![piece_id, acked_at])?;
                        Ok(())
                    },
                )?;
            }
            load_piece_on(&tx, piece_id)?
                .map(|(r, _)| r)
                .ok_or(LateDecisionError::CorruptedState("evidence-piece-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Authorize and perform a verified read of a preserved evidence piece (`HAMADA-A3`).
    ///
    /// # Access control
    /// 1. Validates `request` structure and verifies its strict `ML-DSA-65`
    ///    signature against `registry`. Unauthenticated, classical/hybrid, or
    ///    bad-signature attempts targeting an existing piece are durably audited
    ///    as unauthorized before returning the error.
    /// 2. Checks that the verified reader is currently authorized on the piece's
    ///    scope at its **current** generation (current deputy or explicit read-only
    ///    reader). Superseded former holders and unauthorized third parties are
    ///    refused without disclosing any evidence bytes, and the refusal is
    ///    recorded in `evidence_read_audit`.
    /// 3. Recomputes `SHA3-512` over the stored bytes and refuses on corruption.
    ///
    /// Side effects: appends a durable row to `evidence_read_audit` for every
    /// read attempt targeting an existing piece. Reading does NOT change
    /// `delivery_state` or substitute for a signed deputy receipt.
    pub fn read_evidence_piece(
        &mut self,
        request: &SignedReadRequest,
        registry: &LocalIdentityRegistry,
    ) -> Result<VerifiedEvidenceRead, LateDecisionError> {
        request.envelope.validate_structure()?;
        let env = &request.envelope;
        let auth_result = request.verify_identity(registry);

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<Result<VerifiedEvidenceRead, LateDecisionError>, LateDecisionError> {
            let Some((record, bytes)) = load_piece_on(&tx, &env.piece_id)? else {
                return Ok(match auth_result {
                    Ok(_) => Err(LateDecisionError::NotFound("evidence-piece-not-found")),
                    Err(err) => Err(err),
                });
            };
            let verified_reader = match auth_result {
                Ok(reader) => reader,
                Err(err) => {
                    insert_read_audit_on(
                        &tx,
                        &env.piece_id,
                        &env.reader_principal_id,
                        false,
                        Some(err.code()),
                        &env.requested_at,
                    )?;
                    return Ok(Err(err));
                }
            };
            if record.work_id != env.work_id || record.scope_id != env.scope_id {
                insert_read_audit_on(
                    &tx,
                    &env.piece_id,
                    &verified_reader,
                    false,
                    Some("read-scope-mismatch"),
                    &env.requested_at,
                )?;
                return Ok(Err(LateDecisionError::UnauthorizedReader(
                    "read-scope-mismatch",
                )));
            }
            let Some(mandate) = load_mandate_on(&tx, &record.work_id, &record.scope_id)? else {
                return Ok(Err(LateDecisionError::CorruptedState("piece-scope-missing")));
            };
            let allowed = is_authorized_reader_on(
                &tx,
                &record.work_id,
                &record.scope_id,
                mandate.generation,
                &verified_reader,
            )?;
            if !allowed {
                insert_read_audit_on(
                    &tx,
                    &env.piece_id,
                    &verified_reader,
                    false,
                    Some("reader-not-authorized-for-current-generation"),
                    &env.requested_at,
                )?;
                return Ok(Err(LateDecisionError::UnauthorizedReader(
                    "reader-not-authorized-for-current-generation",
                )));
            }
            if sha3_512_hex(&bytes) != record.evidence_digest {
                return Ok(Err(LateDecisionError::CorruptedState(
                    "stored-evidence-digest-mismatch",
                )));
            }
            insert_read_audit_on(
                &tx,
                &env.piece_id,
                &verified_reader,
                true,
                None,
                &env.requested_at,
            )?;
            Ok(Ok(VerifiedEvidenceRead {
                record,
                evidence_bytes: bytes,
            }))
        })();
        // Commit audit row even on authorization/signature refusal; rollback only on SQL errors.
        match finish_tx(tx, result) {
            Ok(inner) => inner,
            Err(err) => Err(err),
        }
    }

    /// Transition a preserved piece from `Preserved` to `InFlight` for delivery
    /// to the current active deputy (`mandate.holder_principal_id` only; read-only
    /// readers are refused) (`HAMADA-A3`).
    ///
    /// Persists `at` in `last_transition_at`.
    pub fn begin_handover_delivery(
        &mut self,
        piece_id: &str,
        deputy_principal_id: &str,
        at: &str,
    ) -> Result<EvidencePieceRecord, LateDecisionError> {
        if !swarm_identity_contract::name(piece_id.as_bytes())
            || !swarm_identity_contract::name(deputy_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("handover-begin-invalid"));
        }
        parse_rfc3339(at, "handover-begin-timestamp-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<EvidencePieceRecord, LateDecisionError> {
            let (record, _) = load_piece_on(&tx, piece_id)?
                .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
            verify_current_deputy_on(&tx, &record, deputy_principal_id)?;
            if record.delivery_state != HandoverDeliveryState::Preserved {
                return Err(LateDecisionError::InvalidTransition(
                    "handover-must-be-preserved-to-begin",
                ));
            }
            statement(
                &tx,
                "UPDATE evidence_pieces
                 SET delivery_state = 'in_flight', last_transition_at = ?2
                 WHERE piece_id = ?1",
                |stmt| {
                    stmt.execute(params![piece_id, at])?;
                    Ok(())
                },
            )?;
            load_piece_on(&tx, piece_id)?
                .map(|(r, _)| r)
                .ok_or(LateDecisionError::CorruptedState("evidence-piece-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Record an interrupted handover delivery, persisting [`HandoverDeliveryState::Unknown`]
    /// and `last_transition_at = at` durably until reconciled (`HAMADA-A3`).
    pub fn mark_handover_interrupted(
        &mut self,
        piece_id: &str,
        at: &str,
    ) -> Result<EvidencePieceRecord, LateDecisionError> {
        if !swarm_identity_contract::name(piece_id.as_bytes()) {
            return Err(LateDecisionError::InvalidInput("piece-id-invalid"));
        }
        parse_rfc3339(at, "handover-interrupted-timestamp-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<EvidencePieceRecord, LateDecisionError> {
            let (record, _) = load_piece_on(&tx, piece_id)?
                .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
            if !matches!(
                record.delivery_state,
                HandoverDeliveryState::InFlight | HandoverDeliveryState::Unknown
            ) {
                return Err(LateDecisionError::InvalidTransition(
                    "handover-must-be-in-flight-to-mark-unknown",
                ));
            }
            statement(
                &tx,
                "UPDATE evidence_pieces
                 SET delivery_state = 'unknown', last_transition_at = ?2
                 WHERE piece_id = ?1",
                |stmt| {
                    stmt.execute(params![piece_id, at])?;
                    Ok(())
                },
            )?;
            load_piece_on(&tx, piece_id)?
                .map(|(r, _)| r)
                .ok_or(LateDecisionError::CorruptedState("evidence-piece-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Verify and record a signed deputy handover receipt (`HAMADA-A3`).
    ///
    /// Preconditions: receipt signature must verify under `registry`; receipt
    /// must bind exact `(piece_id, work_id, scope_id, relay_generation, evidence_digest)`;
    /// `deputy_principal_id` must be the current active scope holder
    /// (`mandate.holder_principal_id`, never a read-only reader); piece must be
    /// `InFlight`, `Unknown`, or already `ReceiptVerified` with identical receipt.
    pub fn confirm_deputy_receipt(
        &mut self,
        receipt: &SignedDeputyReceipt,
        registry: &LocalIdentityRegistry,
    ) -> Result<EvidencePieceRecord, LateDecisionError> {
        let verified_deputy = receipt.verify_identity(registry)?;
        let env = &receipt.envelope;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<EvidencePieceRecord, LateDecisionError> {
            let (record, _) = load_piece_on(&tx, &env.piece_id)?
                .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
            verify_receipt_binding_on(&tx, &record, receipt, &verified_deputy)?;
            if record.delivery_state == HandoverDeliveryState::ReceiptVerified {
                if record.receipt_id.as_deref() == Some(env.receipt_id.as_str())
                    && record.receipt_deputy_id.as_deref() == Some(verified_deputy.as_str())
                    && record.receipt_verified_at.as_deref() == Some(env.received_at.as_str())
                {
                    return Ok(record);
                }
                return Err(LateDecisionError::InvalidReceipt(
                    "receipt-conflict-with-existing-verified",
                ));
            }
            if !matches!(
                record.delivery_state,
                HandoverDeliveryState::InFlight | HandoverDeliveryState::Unknown
            ) {
                return Err(LateDecisionError::InvalidTransition(
                    "handover-must-be-dispatched-before-receipt",
                ));
            }
            persist_verified_receipt_on(&tx, receipt)?;
            load_piece_on(&tx, &env.piece_id)?
                .map(|(r, _)| r)
                .ok_or(LateDecisionError::CorruptedState("evidence-piece-missing"))
        })();
        finish_tx(tx, result)
    }

    /// Deliver, reconcile, or resume handover of a preserved piece via an
    /// independent [`DeputyInboxWitness`] (`HAMADA-A3`).
    ///
    /// # Authorization & Recovery semantics
    /// - Caller's `deputy_principal_id` is ALWAYS verified against the current
    ///   active deputy (`mandate.holder_principal_id`), including before
    ///   returning `AlreadyVerified`.
    /// - `ReceiptVerified`: idempotent no-op (`AlreadyVerified`), 0 duplicate deliveries.
    /// - `Preserved`: marks `InFlight` durably (`last_transition_at = at`), then
    ///   dispatches once. If dispatch fails OR the returned receipt fails
    ///   signature/deputy/binding verification, transitions durably to `Unknown`
    ///   before returning the error (preserving both primary and cleanup errors
    ///   via [`LateDecisionError::Cleanup`] if persistence fails).
    /// - `InFlight` or `Unknown`: queries `witness.find_verified_receipt(piece_id)`
    ///   FIRST. If the deputy already received the piece before interruption,
    ///   verifies that the receipt matches `deputy_principal_id` and commits
    ///   (`ReconciledExistingReceipt`, 0 duplicate deliveries); if probing or
    ///   verification fails, persists `Unknown` and returns the error. Otherwise
    ///   resumes delivery once, verifies the signed receipt, and commits
    ///   (`ResumedAndVerified`, 0 loss).
    pub fn reconcile_or_resume_handover(
        &mut self,
        piece_id: &str,
        deputy_principal_id: &str,
        witness: &mut dyn DeputyInboxWitness,
        registry: &LocalIdentityRegistry,
        at: &str,
    ) -> Result<HandoverReconcileResult, LateDecisionError> {
        if !swarm_identity_contract::name(piece_id.as_bytes())
            || !swarm_identity_contract::name(deputy_principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput("handover-reconcile-invalid"));
        }
        parse_rfc3339(at, "handover-reconcile-timestamp-invalid")?;

        // Phase 1: Always verify current deputy authorization BEFORE inspecting/returning state.
        let (record, bytes) = {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let res = (|| -> Result<(EvidencePieceRecord, Vec<u8>), LateDecisionError> {
                let (record, bytes) = load_piece_on(&tx, piece_id)?
                    .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
                verify_current_deputy_on(&tx, &record, deputy_principal_id)?;
                if record.delivery_state == HandoverDeliveryState::ReceiptVerified {
                    return Ok((record, bytes));
                }
                if sha3_512_hex(&bytes) != record.evidence_digest {
                    return Err(LateDecisionError::CorruptedState(
                        "stored-evidence-digest-mismatch",
                    ));
                }
                if record.delivery_state == HandoverDeliveryState::Preserved {
                    statement(
                        &tx,
                        "UPDATE evidence_pieces
                         SET delivery_state = 'in_flight', last_transition_at = ?2
                         WHERE piece_id = ?1",
                        |stmt| {
                            stmt.execute(params![piece_id, at])?;
                            Ok(())
                        },
                    )?;
                }
                Ok((record, bytes))
            })();
            finish_tx(tx, res)?
        };

        if record.delivery_state == HandoverDeliveryState::ReceiptVerified {
            return Ok(HandoverReconcileResult::AlreadyVerified(record));
        }

        let was_recovery = matches!(
            record.delivery_state,
            HandoverDeliveryState::InFlight | HandoverDeliveryState::Unknown
        );

        let mark_unknown_preserving =
            |store: &mut Self, primary: LateDecisionError| -> LateDecisionError {
                match store.mark_handover_interrupted(piece_id, at) {
                    Ok(_) => primary,
                    Err(cleanup) => LateDecisionError::Cleanup {
                        primary: Box::new(primary),
                        cleanup: Box::new(cleanup),
                    },
                }
            };

        // Phase 2: On recovery from InFlight/Unknown, probe deputy inbox FIRST to prevent duplicates.
        if was_recovery {
            let existing = match witness.find_verified_receipt(piece_id) {
                Ok(opt) => opt,
                Err(cause) => {
                    return Err(mark_unknown_preserving(
                        self,
                        LateDecisionError::HandoverWitnessFailed(cause),
                    ));
                }
            };
            if let Some(receipt) = existing {
                if receipt.envelope.deputy_principal_id != deputy_principal_id {
                    return Err(mark_unknown_preserving(
                        self,
                        LateDecisionError::InvalidReceipt("receipt-deputy-mismatch"),
                    ));
                }
                return match self.confirm_deputy_receipt(&receipt, registry) {
                    Ok(verified) => Ok(HandoverReconcileResult::ReconciledExistingReceipt(verified)),
                    Err(err) => Err(mark_unknown_preserving(self, err)),
                };
            }
        }

        // Phase 3: Dispatch once to the deputy witness; on ANY failure (witness error OR
        // invalid/mismatched receipt after dispatch) persist `Unknown` and preserve both causes.
        let payload = EvidencePieceDelivery {
            piece_id: record.piece_id.clone(),
            proposal_id: record.proposal_id.clone(),
            work_id: record.work_id.clone(),
            scope_id: record.scope_id.clone(),
            relay_generation: record.relay_generation,
            evidence_digest: record.evidence_digest.clone(),
            evidence_bytes: bytes,
        };
        match witness.deliver_evidence_piece(&payload) {
            Ok(receipt) => {
                if receipt.envelope.deputy_principal_id != deputy_principal_id {
                    return Err(mark_unknown_preserving(
                        self,
                        LateDecisionError::InvalidReceipt("receipt-deputy-mismatch"),
                    ));
                }
                match self.confirm_deputy_receipt(&receipt, registry) {
                    Ok(verified) => {
                        if was_recovery {
                            Ok(HandoverReconcileResult::ResumedAndVerified(verified))
                        } else {
                            Ok(HandoverReconcileResult::DeliveredAndVerified(verified))
                        }
                    }
                    Err(err) => Err(mark_unknown_preserving(self, err)),
                }
            }
            Err(cause) => Err(mark_unknown_preserving(
                self,
                LateDecisionError::HandoverWitnessFailed(cause),
            )),
        }
    }

    /// Read the current persisted mandate for `(work_id, scope_id)`.
    pub fn scope_mandate(
        &self,
        work_id: &str,
        scope_id: &str,
    ) -> Result<Option<ScopeMandate>, LateDecisionError> {
        load_mandate_on(&self.conn, work_id, scope_id)
    }

    /// Grant explicit scope-level revocation authority to `principal_id`
    /// (`P1-08-Hamada-R4`).
    ///
    /// Preconditions: `work_id`, `scope_id`, and `principal_id` must satisfy
    /// `swarm_identity_contract::name`, `granted_at` must be valid RFC 3339,
    /// and `(work_id, scope_id)` must already be registered.
    /// Side effects: idempotently inserts into `scope_revocation_authorities`
    /// (preserving the original `granted_at` if already present). Returns `true`
    /// if a new grant was inserted, `false` if the principal already held the
    /// grant. Does not grant scope closure or evidence read rights.
    pub fn grant_revocation_authority(
        &mut self,
        work_id: &str,
        scope_id: &str,
        principal_id: &str,
        granted_at: &str,
    ) -> Result<bool, LateDecisionError> {
        if !swarm_identity_contract::name(work_id.as_bytes())
            || !swarm_identity_contract::name(scope_id.as_bytes())
            || !swarm_identity_contract::name(principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput(
                "revocation-grant-identity-invalid",
            ));
        }
        parse_rfc3339(granted_at, "revocation-grant-at-invalid")?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<bool, LateDecisionError> {
            if load_mandate_on(&tx, work_id, scope_id)?.is_none() {
                return Err(LateDecisionError::NotFound("revocation-scope-not-found"));
            }
            let inserted = statement(
                &tx,
                "INSERT OR IGNORE INTO scope_revocation_authorities (
                    work_id, scope_id, principal_id, granted_at
                 ) VALUES (?1, ?2, ?3, ?4)",
                |stmt| Ok(stmt.execute(params![work_id, scope_id, principal_id, granted_at])? > 0),
            )?;
            Ok(inserted)
        })();
        finish_tx(tx, result)
    }

    /// Revoke scope-level revocation authority from `principal_id`
    /// (`P1-08-Hamada-R4`).
    ///
    /// Returns `true` if a grant existed and was removed, `false` if none existed.
    /// Preserves all previously recorded revocation orders and acknowledgements.
    pub fn revoke_revocation_authority(
        &mut self,
        work_id: &str,
        scope_id: &str,
        principal_id: &str,
    ) -> Result<bool, LateDecisionError> {
        if !swarm_identity_contract::name(work_id.as_bytes())
            || !swarm_identity_contract::name(scope_id.as_bytes())
            || !swarm_identity_contract::name(principal_id.as_bytes())
        {
            return Err(LateDecisionError::InvalidInput(
                "revocation-revoke-identity-invalid",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = statement(
            &tx,
            "DELETE FROM scope_revocation_authorities
             WHERE work_id = ?1 AND scope_id = ?2 AND principal_id = ?3",
            |stmt| Ok(stmt.execute(params![work_id, scope_id, principal_id])? > 0),
        );
        finish_tx(tx, result)
    }

    /// List all principals currently holding revocation authority for
    /// `(work_id, scope_id)`, ordered deterministically by principal ID.
    pub fn list_revocation_authorities(
        &self,
        work_id: &str,
        scope_id: &str,
    ) -> Result<Vec<String>, LateDecisionError> {
        statement(
            &self.conn,
            "SELECT principal_id FROM scope_revocation_authorities
             WHERE work_id = ?1 AND scope_id = ?2
             ORDER BY principal_id ASC",
            |stmt| {
                let mut rows = stmt.query(params![work_id, scope_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    out.push(row.get(0)?);
                }
                Ok(out)
            },
        )
    }

    /// Apply a signed mandate revocation and relay order (`P1-08-Hamada-R4`).
    ///
    /// Enforces cryptographic authority separation, single generation transition
    /// across duplicate deliveries, and explicit conflict detection when the same
    /// `order_id` is reused with a different `policy_version` or modified payload:
    /// - Verifies the issuer's strict `ML-DSA-65` signature against `registry`
    ///   (refusing classical/hybrid keys and signatures with zero effect) before
    ///   touching durable state; unpinned or invalidly signed orders fail with
    ///   zero state mutation and never reserve `order_id`.
    /// - If `order_id` was already applied:
    ///   - Exact same canonical envelope → zero new generation transition; records
    ///     a second acknowledgement (`is_duplicate = true`) carrying the exact same
    ///     `decision_id` and `resulting_generation`, returning [`RevocationOutcome::Duplicate`].
    ///   - Different `policy_version` (presented by a principal currently holding
    ///     an active `scope_revocation_authorities` grant for the target scope) →
    ///     zero mandate mutation; persists a durable conflict entry and returns
    ///     [`RevocationOutcome::PolicyVersionConflict`].
    ///   - Same `policy_version` with modified envelope fields (presented by a
    ///     currently authorized revocation authority) → zero mandate mutation;
    ///     persists a durable conflict entry and returns
    ///     [`RevocationOutcome::PayloadConflict`].
    ///   - Unauthorized or revoked principal colliding with an existing `order_id`
    ///     via a mutated envelope → refused with
    ///     [`LateDecisionError::UnauthorizedRevocation`] and zero mutation to
    ///     `revocation_conflicts`.
    /// - If `order_id` is new: requires an active `scope_revocation_authorities`
    ///   grant for `(work_id, scope_id)`, open scope state, matching
    ///   `expected_current_generation`, and `deputy_principal_id != current_holder`.
    ///   Atomically increments `generation` and `scope_revision` once, records
    ///   holder history and deputy reader grants, persists `revocation_orders`,
    ///   and records acknowledgement #1 (`is_duplicate = false`).
    ///
    /// Limits: local pinned identity and local SQLite atomicity only; external
    /// transport delivery and SPIFFE federation remain out of scope.
    pub fn apply_revocation_order(
        &mut self,
        order: &SignedRevocationOrder,
        received_at: &str,
        registry: &LocalIdentityRegistry,
    ) -> Result<RevocationOutcome, LateDecisionError> {
        let verified_authority = order.verify_identity(registry)?;
        parse_rfc3339(received_at, "revocation-received-at-invalid")?;
        let env = &order.envelope;
        let incoming_digest = env.canonical_envelope_digest()?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<RevocationOutcome, LateDecisionError> {
            if let Some(existing) = load_revocation_order_on(&tx, &env.order_id)? {
                let current = load_mandate_on(&tx, &existing.work_id, &existing.scope_id)?
                    .ok_or(LateDecisionError::CorruptedState(
                        "revocation-order-scope-missing",
                    ))?;
                if existing.canonical_envelope_digest == incoming_digest {
                    let prev_seq: i64 = statement(
                        &tx,
                        "SELECT COALESCE(MAX(delivery_seq), 0)
                         FROM revocation_acknowledgements
                         WHERE order_id = ?1",
                        |stmt| Ok(stmt.query_row([&existing.order_id], |row| row.get(0))?),
                    )?;
                    if prev_seq <= 0 {
                        return Err(LateDecisionError::CorruptedState(
                            "revocation-initial-ack-missing",
                        ));
                    }
                    let next_seq = prev_seq.checked_add(1).ok_or(
                        LateDecisionError::InvalidInput("revocation-ack-seq-overflow"),
                    )?;
                    let ack_id = make_revocation_ack_id(&existing.order_id, next_seq);
                    statement(
                        &tx,
                        "INSERT INTO revocation_acknowledgements (
                            ack_id, order_id, decision_id, delivery_seq, is_duplicate,
                            policy_version, resulting_generation, acknowledged_at
                         ) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7)",
                        |stmt| {
                            stmt.execute(params![
                                &ack_id,
                                &existing.order_id,
                                &existing.decision_id,
                                next_seq,
                                &existing.policy_version,
                                existing.resulting_generation,
                                received_at,
                            ])?;
                            Ok(())
                        },
                    )?;
                    return Ok(RevocationOutcome::Duplicate {
                        mandate: current,
                        ack: RevocationAcknowledgement {
                            ack_id,
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            delivery_seq: next_seq,
                            is_duplicate: true,
                            policy_version: existing.policy_version,
                            resulting_generation: existing.resulting_generation,
                            acknowledged_at: received_at.to_string(),
                        },
                    });
                }

                let is_authorized_for_conflict = has_revocation_authority_on(
                    &tx,
                    &existing.work_id,
                    &existing.scope_id,
                    &verified_authority,
                )?;
                if !is_authorized_for_conflict {
                    return Err(LateDecisionError::UnauthorizedRevocation(
                        "revocation-authority-not-granted",
                    ));
                }

                let conflict_kind = if existing.policy_version != env.policy_version {
                    RevocationConflictKind::PolicyVersionConflict
                } else {
                    RevocationConflictKind::PayloadConflict
                };
                statement(
                    &tx,
                    "INSERT INTO revocation_conflicts (
                        order_id, decision_id, conflict_kind, recorded_policy_version,
                        incoming_policy_version, recorded_digest, incoming_digest,
                        authority_principal_id, observed_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    |stmt| {
                        stmt.execute(params![
                            &existing.order_id,
                            &existing.decision_id,
                            conflict_kind.as_str(),
                            &existing.policy_version,
                            &env.policy_version,
                            &existing.canonical_envelope_digest,
                            &incoming_digest,
                            &verified_authority,
                            received_at,
                        ])?;
                        Ok(())
                    },
                )?;
                return match conflict_kind {
                    RevocationConflictKind::PolicyVersionConflict => {
                        Ok(RevocationOutcome::PolicyVersionConflict {
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            recorded_policy_version: existing.policy_version,
                            incoming_policy_version: env.policy_version.clone(),
                            recorded_generation: existing.resulting_generation,
                            current_generation: current.generation,
                        })
                    }
                    RevocationConflictKind::PayloadConflict => {
                        Ok(RevocationOutcome::PayloadConflict {
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            policy_version: existing.policy_version,
                            recorded_generation: existing.resulting_generation,
                            current_generation: current.generation,
                        })
                    }
                };
            }

            let current = load_mandate_on(&tx, &env.work_id, &env.scope_id)?
                .ok_or(LateDecisionError::NotFound("revocation-scope-not-found"))?;
            if !has_revocation_authority_on(&tx, &env.work_id, &env.scope_id, &verified_authority)? {
                return Err(LateDecisionError::UnauthorizedRevocation(
                    "revocation-authority-not-granted",
                ));
            }
            if current.state != ScopeState::Open {
                return Err(LateDecisionError::InvalidTransition(
                    "revocation-scope-already-closed",
                ));
            }
            if current.generation != env.expected_current_generation {
                return Err(LateDecisionError::InvalidTransition(
                    "revocation-expected-generation-mismatch",
                ));
            }
            if current.holder_principal_id == env.deputy_principal_id {
                return Err(LateDecisionError::InvalidInput(
                    "relay-deputy-same-as-holder",
                ));
            }

            let next_generation = current
                .generation
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("relay-generation-overflow"))?;
            let next_revision = current
                .scope_revision
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("relay-revision-overflow"))?;

            let mut readers = BTreeSet::new();
            readers.insert(env.deputy_principal_id.clone());
            for reader in &env.extra_authorized_readers {
                readers.insert(reader.clone());
            }

            statement(
                &tx,
                "INSERT INTO scope_holder_history (
                    work_id, scope_id, holder_principal_id, generation, relayed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
                |stmt| {
                    stmt.execute(params![
                        &env.work_id,
                        &env.scope_id,
                        &current.holder_principal_id,
                        current.generation,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "UPDATE scope_mandates
                 SET holder_principal_id = ?3,
                     generation = ?4,
                     scope_revision = ?5,
                     can_close = ?6,
                     transferred_at = ?7
                 WHERE work_id = ?1 AND scope_id = ?2",
                |stmt| {
                    stmt.execute(params![
                        &env.work_id,
                        &env.scope_id,
                        &env.deputy_principal_id,
                        next_generation,
                        next_revision,
                        i64::from(env.deputy_can_close),
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            for reader in &readers {
                statement(
                    &tx,
                    "INSERT INTO scope_evidence_readers (work_id, scope_id, generation, principal_id)
                     VALUES (?1, ?2, ?3, ?4)",
                    |stmt| {
                        stmt.execute(params![&env.work_id, &env.scope_id, next_generation, reader])?;
                        Ok(())
                    },
                )?;
            }

            let decision_id = make_revocation_decision_id(&env.order_id, &incoming_digest);
            let ack_id = make_revocation_ack_id(&env.order_id, 1);
            statement(
                &tx,
                "INSERT INTO revocation_orders (
                    order_id, decision_id, work_id, scope_id, authority_principal_id,
                    policy_version, canonical_envelope_digest, previous_holder_id,
                    previous_generation, deputy_principal_id, deputy_can_close,
                    resulting_generation, resulting_scope_revision, issued_at, applied_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                |stmt| {
                    stmt.execute(params![
                        &env.order_id,
                        &decision_id,
                        &env.work_id,
                        &env.scope_id,
                        &verified_authority,
                        &env.policy_version,
                        &incoming_digest,
                        &current.holder_principal_id,
                        current.generation,
                        &env.deputy_principal_id,
                        i64::from(env.deputy_can_close),
                        next_generation,
                        next_revision,
                        &env.issued_at,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "INSERT INTO revocation_acknowledgements (
                    ack_id, order_id, decision_id, delivery_seq, is_duplicate,
                    policy_version, resulting_generation, acknowledged_at
                 ) VALUES (?1, ?2, ?3, 1, 0, ?4, ?5, ?6)",
                |stmt| {
                    stmt.execute(params![
                        &ack_id,
                        &env.order_id,
                        &decision_id,
                        &env.policy_version,
                        next_generation,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;

            let updated_mandate = load_mandate_on(&tx, &env.work_id, &env.scope_id)?
                .ok_or(LateDecisionError::CorruptedState("relayed-scope-missing"))?;
            Ok(RevocationOutcome::Applied {
                mandate: updated_mandate,
                ack: RevocationAcknowledgement {
                    ack_id,
                    order_id: env.order_id.clone(),
                    decision_id,
                    delivery_seq: 1,
                    is_duplicate: false,
                    policy_version: env.policy_version.clone(),
                    resulting_generation: next_generation,
                    acknowledged_at: received_at.to_string(),
                },
            })
        })();
        finish_tx(tx, result)
    }

    /// Read the durable authority record for an applied revocation order.
    pub fn revocation_order(
        &self,
        order_id: &str,
    ) -> Result<Option<RevocationOrderRecord>, LateDecisionError> {
        load_revocation_order_on(&self.conn, order_id)
    }

    /// List all persisted delivery acknowledgements for `order_id` in monotonic
    /// `delivery_seq` order (`P1-08-Hamada-R4`).
    pub fn revocation_acknowledgements(
        &self,
        order_id: &str,
    ) -> Result<Vec<RevocationAcknowledgement>, LateDecisionError> {
        statement(
            &self.conn,
            "SELECT ack_id, order_id, decision_id, delivery_seq, is_duplicate,
                    policy_version, resulting_generation, acknowledged_at
             FROM revocation_acknowledgements
             WHERE order_id = ?1
             ORDER BY delivery_seq ASC, seq ASC",
            |stmt| {
                let mut rows = stmt.query([order_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    let is_dup: i64 = row.get(4)?;
                    out.push(RevocationAcknowledgement {
                        ack_id: row.get(0)?,
                        order_id: row.get(1)?,
                        decision_id: row.get(2)?,
                        delivery_seq: row.get(3)?,
                        is_duplicate: is_dup != 0,
                        policy_version: row.get(5)?,
                        resulting_generation: row.get(6)?,
                        acknowledged_at: row.get(7)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// List all persisted conflict audit entries observed for `order_id` in
    /// chronological insertion order (`P1-08-Hamada-R4`).
    pub fn revocation_conflicts(
        &self,
        order_id: &str,
    ) -> Result<Vec<RevocationConflictRecord>, LateDecisionError> {
        statement(
            &self.conn,
            "SELECT order_id, decision_id, conflict_kind, recorded_policy_version,
                    incoming_policy_version, recorded_digest, incoming_digest,
                    authority_principal_id, observed_at
             FROM revocation_conflicts
             WHERE order_id = ?1
             ORDER BY seq ASC",
            |stmt| {
                let mut rows = stmt.query([order_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    let kind_raw: String = row.get(2)?;
                    out.push(RevocationConflictRecord {
                        order_id: row.get(0)?,
                        decision_id: row.get(1)?,
                        conflict_kind: RevocationConflictKind::parse(&kind_raw)?,
                        recorded_policy_version: row.get(3)?,
                        incoming_policy_version: row.get(4)?,
                        recorded_digest: row.get(5)?,
                        incoming_digest: row.get(6)?,
                        authority_principal_id: row.get(7)?,
                        observed_at: row.get(8)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// Read metadata for a preserved evidence piece by `piece_id`.
    pub fn evidence_piece(
        &self,
        piece_id: &str,
    ) -> Result<Option<EvidencePieceRecord>, LateDecisionError> {
        Ok(load_piece_on(&self.conn, piece_id)?.map(|(r, _)| r))
    }

    /// List all preserved evidence pieces for a `(work_id, scope_id)` ordered by
    /// `refused_at`, then `piece_id`.
    pub fn list_evidence_pieces_for_scope(
        &self,
        work_id: &str,
        scope_id: &str,
    ) -> Result<Vec<EvidencePieceRecord>, LateDecisionError> {
        statement(
            &self.conn,
            "SELECT piece_id, proposal_id, work_id, scope_id, source_author_id,
                    observed_generation, relay_generation, transferred_at,
                    refusal_reason, refused_at, evidence_digest, internal_ack_at,
                    delivery_state, last_transition_at, receipt_id, receipt_deputy_id,
                    receipt_verified_at
             FROM evidence_pieces
             WHERE work_id = ?1 AND scope_id = ?2
             ORDER BY refused_at ASC, piece_id ASC",
            |stmt| {
                let mut rows = stmt.query(params![work_id, scope_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    out.push(piece_record_from_row(row)?);
                }
                Ok(out)
            },
        )
    }

    /// Read the durable read-access audit trail for `piece_id`.
    pub fn evidence_read_audit(
        &self,
        piece_id: &str,
    ) -> Result<Vec<EvidenceReadAuditEntry>, LateDecisionError> {
        statement(
            &self.conn,
            "SELECT piece_id, reader_principal_id, authorized, refusal_reason, observed_at
             FROM evidence_read_audit
             WHERE piece_id = ?1
             ORDER BY seq ASC",
            |stmt| {
                let mut rows = stmt.query([piece_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    let authorized: i64 = row.get(2)?;
                    out.push(EvidenceReadAuditEntry {
                        piece_id: row.get(0)?,
                        reader_principal_id: row.get(1)?,
                        authorized: authorized != 0,
                        refusal_reason: row.get(3)?,
                        observed_at: row.get(4)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// Compute the two A4 observable metrics over the explicit half-open common
    /// time window `[window_start, window_end)` (`HAMADA-A4`) inside a single
    /// consistent SQLite read snapshot transaction.
    ///
    /// Preconditions: `window_start` and `window_end` must be valid RFC 3339
    /// timestamps with `window_start < window_end`.
    /// Errors: refuses malformed or inverted windows, or corrupted persisted
    /// state (e.g. a non-verified handover carrying a `receipt_verified_at`
    /// timestamp), rather than returning silent empty/zeroed metrics.
    pub fn compute_window_metrics(
        &self,
        window_start: &str,
        window_end: &str,
    ) -> Result<HamadaWindowMetrics, LateDecisionError> {
        let start = parse_rfc3339(window_start, "metrics-window-start-invalid")?;
        let end = parse_rfc3339(window_end, "metrics-window-end-invalid")?;
        if start >= end {
            return Err(LateDecisionError::InvalidInput("metrics-window-inverted"));
        }

        // Single deferred read transaction provides cross-table snapshot isolation.
        let tx = self.conn.unchecked_transaction()?;
        let result = (|| -> Result<HamadaWindowMetrics, LateDecisionError> {
            // 1. Distinct evaluated proposals in [start, end).
            let mut distinct_evaluated: u64 = 0;
            let mut distinct_stale: u64 = 0;
            let mut distinct_accepted: u64 = 0;
            let mut distinct_non_stale_refusals: u64 = 0;
            let mut all_evaluated_ids = BTreeSet::new();

            statement(
                &tx,
                "SELECT proposal_id, evaluated_at, verdict, refusal_reason FROM evaluated_proposals",
                |stmt| {
                    let mut rows = stmt.query([])?;
                    while let Some(row) = rows.next()? {
                        let proposal_id: String = row.get(0)?;
                        let evaluated_at: String = row.get(1)?;
                        let verdict: String = row.get(2)?;
                        let refusal_reason: Option<String> = row.get(3)?;
                        all_evaluated_ids.insert(proposal_id);

                        let at = parse_rfc3339(&evaluated_at, "stored-evaluated-at-invalid")?;
                        if at < start || at >= end {
                            continue;
                        }
                        distinct_evaluated += 1;
                        match verdict.as_str() {
                            "accepted" => distinct_accepted += 1,
                            "refused" => {
                                let reason_str = refusal_reason.as_deref().ok_or(
                                    LateDecisionError::CorruptedState("refusal-reason-missing"),
                                )?;
                                let reason = RefusalReason::parse(reason_str)?;
                                if reason.is_stale_family() {
                                    distinct_stale += 1;
                                } else {
                                    distinct_non_stale_refusals += 1;
                                }
                            }
                            _ => {
                                return Err(LateDecisionError::CorruptedState("verdict-unknown"));
                            }
                        }
                    }
                    Ok(())
                },
            )?;

            // 2. Proposals received in [start, end) without any recorded verdict in the store.
            let mut received_without_verdict: u64 = 0;
            statement(
                &tx,
                "SELECT proposal_id, received_at FROM received_proposals",
                |stmt| {
                    let mut rows = stmt.query([])?;
                    while let Some(row) = rows.next()? {
                        let proposal_id: String = row.get(0)?;
                        let received_at: String = row.get(1)?;
                        let at = parse_rfc3339(&received_at, "stored-received-at-invalid")?;
                        if at >= start && at < end && !all_evaluated_ids.contains(&proposal_id) {
                            received_without_verdict += 1;
                        }
                    }
                    Ok(())
                },
            )?;

            // 3. Replays and conflicts in [start, end).
            let mut replay_accepted_count: u64 = 0;
            let mut replay_refused_count: u64 = 0;
            let mut conflicts: u64 = 0;
            statement(
                &tx,
                "SELECT event_kind, recorded_at FROM proposal_events",
                |stmt| {
                    let mut rows = stmt.query([])?;
                    while let Some(row) = rows.next()? {
                        let event_kind: String = row.get(0)?;
                        let recorded_at: String = row.get(1)?;
                        let at = parse_rfc3339(&recorded_at, "stored-event-at-invalid")?;
                        if at < start || at >= end {
                            continue;
                        }
                        match event_kind.as_str() {
                            "replay_accepted" => replay_accepted_count += 1,
                            "replay_refused" => replay_refused_count += 1,
                            "conflict" => conflicts += 1,
                            "accepted" | "refused" => {}
                            _ => {
                                return Err(LateDecisionError::CorruptedState("event-kind-unknown"));
                            }
                        }
                    }
                    Ok(())
                },
            )?;

            let stale_ratio = if distinct_evaluated == 0 {
                None
            } else {
                Some(distinct_stale as f64 / distinct_evaluated as f64)
            };

            // 4. Relay-to-first-verified-receipt delays cohorted by transferred_at in [start, end).
            let mut verified_handovers = Vec::new();
            let mut unreceipted_handovers = Vec::new();
            let mut clock_anomalies = Vec::new();

            statement(
                &tx,
                "SELECT piece_id, proposal_id, transferred_at, internal_ack_at,
                        delivery_state, receipt_verified_at
                 FROM evidence_pieces
                 ORDER BY transferred_at ASC, piece_id ASC",
                |stmt| {
                    let mut rows = stmt.query([])?;
                    while let Some(row) = rows.next()? {
                        let piece_id: String = row.get(0)?;
                        let proposal_id: String = row.get(1)?;
                        let transferred_at: String = row.get(2)?;
                        let internal_ack_at: Option<String> = row.get(3)?;
                        let delivery_state_raw: String = row.get(4)?;
                        let receipt_verified_at: Option<String> = row.get(5)?;

                        let transfer_instant =
                            parse_rfc3339(&transferred_at, "stored-transferred-at-invalid")?;
                        if transfer_instant < start || transfer_instant >= end {
                            continue;
                        }
                        let state = HandoverDeliveryState::parse(&delivery_state_raw)?;
                        match (state, receipt_verified_at) {
                            (HandoverDeliveryState::ReceiptVerified, Some(receipt_at)) => {
                                let receipt_instant =
                                    parse_rfc3339(&receipt_at, "stored-receipt-at-invalid")?;
                                let duration = receipt_instant - transfer_instant;
                                let delta_ms = i64::try_from(duration.whole_milliseconds())
                                    .map_err(|_| {
                                        LateDecisionError::CorruptedState("delay-ms-overflow")
                                    })?;
                                // Strict nanosecond comparison: sub-millisecond negative skew
                                // MUST land in clock_anomalies, never verified_handovers as 0 ms!
                                if receipt_instant < transfer_instant {
                                    clock_anomalies.push(ClockAnomalyHandover {
                                        piece_id,
                                        proposal_id,
                                        transferred_at,
                                        receipt_verified_at: receipt_at,
                                        raw_delta_ms: delta_ms.min(-1),
                                        raw_delta_ns: duration.whole_nanoseconds(),
                                    });
                                } else {
                                    verified_handovers.push(VerifiedHandoverDelay {
                                        piece_id,
                                        proposal_id,
                                        transferred_at,
                                        receipt_verified_at: receipt_at,
                                        delay_ms: delta_ms,
                                    });
                                }
                            }
                            (HandoverDeliveryState::ReceiptVerified, None) => {
                                return Err(LateDecisionError::CorruptedState(
                                    "verified-handover-missing-timestamp",
                                ));
                            }
                            (_, Some(_)) => {
                                return Err(LateDecisionError::CorruptedState(
                                    "unreceipted-handover-has-timestamp",
                                ));
                            }
                            (_, None) => {
                                unreceipted_handovers.push(UnreceiptedHandover {
                                    piece_id,
                                    proposal_id,
                                    transferred_at,
                                    delivery_state: state.as_str().into(),
                                    has_internal_ack: internal_ack_at.is_some(),
                                });
                            }
                        }
                    }
                    Ok(())
                },
            )?;

            let (min_delay_ms, max_delay_ms, mean_delay_ms) = if verified_handovers.is_empty() {
                (None, None, None)
            } else {
                let mut min_v = i64::MAX;
                let mut max_v = i64::MIN;
                let mut sum: i128 = 0;
                for item in &verified_handovers {
                    min_v = min_v.min(item.delay_ms);
                    max_v = max_v.max(item.delay_ms);
                    sum += i128::from(item.delay_ms);
                }
                let mean = sum as f64 / verified_handovers.len() as f64;
                (Some(min_v), Some(max_v), Some(mean))
            };

            Ok(HamadaWindowMetrics {
                stale_proposals: StaleProposalMetrics {
                    window_start: window_start.into(),
                    window_end: window_end.into(),
                    distinct_evaluated,
                    distinct_stale,
                    stale_ratio,
                    distinct_accepted,
                    distinct_non_stale_refusals,
                    received_without_verdict,
                    duplicate_replays: replay_accepted_count + replay_refused_count,
                    replay_accepted_count,
                    replay_refused_count,
                    conflicts,
                },
                relay_receipts: RelayReceiptMetrics {
                    window_start: window_start.into(),
                    window_end: window_end.into(),
                    verified_handovers,
                    unreceipted_handovers,
                    clock_anomalies,
                    min_delay_ms,
                    max_delay_ms,
                    mean_delay_ms,
                },
            })
        })();
        // End read-only snapshot transaction explicitly, preserving any cleanup failure.
        match (result, tx.rollback()) {
            (Ok(metrics), Ok(())) => Ok(metrics),
            (Err(primary), Ok(())) => Err(primary),
            (Ok(_), Err(cleanup)) => Err(LateDecisionError::Sql(cleanup)),
            (Err(primary), Err(cleanup)) => Err(LateDecisionError::Cleanup {
                primary: Box::new(primary),
                cleanup: Box::new(LateDecisionError::Sql(cleanup)),
            }),
        }
    }

    /// Persist a validated [`SpiffeTrustBundle`] snapshot in the v3 store (`_LD 11`).
    ///
    /// Idempotent when the exact `(trust_domain, bundle_version, bundle_sha3_512)`
    /// already exists; refuses conflicting digests for the same version.
    pub fn record_spiffe_trust_bundle(
        &mut self,
        bundle: &SpiffeTrustBundle,
        recorded_at: &str,
    ) -> Result<SpiffeTrustBundleRecord, LateDecisionError> {
        let digest = bundle.canonical_digest()?;
        parse_rfc3339(recorded_at, "spiffe-bundle-recorded-at-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let res = (|| -> Result<SpiffeTrustBundleRecord, LateDecisionError> {
            let existing: Option<(String, String, Option<i64>, String)> = statement(
                &tx,
                "SELECT bundle_sha3_512, issued_at, refresh_hint_seconds, recorded_at
                 FROM spiffe_trust_bundles
                 WHERE trust_domain = ?1 AND bundle_version = ?2",
                |stmt| {
                    Ok(stmt
                        .query_row(params![&bundle.trust_domain, &bundle.bundle_version], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                        })
                        .optional()?)
                },
            )?;
            if let Some((old_digest, old_issued, old_hint, old_recorded)) = existing {
                if old_digest != digest {
                    return Err(LateDecisionError::Spiffe("spiffe-bundle-version-conflict"));
                }
                return Ok(SpiffeTrustBundleRecord {
                    trust_domain: bundle.trust_domain.clone(),
                    bundle_version: bundle.bundle_version.clone(),
                    bundle_sha3_512: old_digest,
                    issued_at: old_issued,
                    refresh_hint_seconds: old_hint.and_then(|v| u64::try_from(v).ok()),
                    recorded_at: old_recorded,
                });
            }
            let hint_sql = bundle
                .refresh_hint_seconds
                .map(|v| i64::try_from(v).map_err(|_| LateDecisionError::Spiffe("spiffe-bundle-hint-overflow")))
                .transpose()?;
            statement(
                &tx,
                "INSERT INTO spiffe_trust_bundles (
                    trust_domain, bundle_version, bundle_sha3_512, issued_at,
                    refresh_hint_seconds, recorded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                |stmt| {
                    stmt.execute(params![
                        &bundle.trust_domain,
                        &bundle.bundle_version,
                        &digest,
                        &bundle.issued_at,
                        hint_sql,
                        recorded_at,
                    ])?;
                    Ok(())
                },
            )?;
            Ok(SpiffeTrustBundleRecord {
                trust_domain: bundle.trust_domain.clone(),
                bundle_version: bundle.bundle_version.clone(),
                bundle_sha3_512: digest,
                issued_at: bundle.issued_at.clone(),
                refresh_hint_seconds: bundle.refresh_hint_seconds,
                recorded_at: recorded_at.to_owned(),
            })
        })();
        finish_tx(tx, res)
    }

    /// List all recorded SPIFFE trust bundle snapshots ordered by `(trust_domain, bundle_version)`.
    ///
    /// Returns an empty list on read-only v2 stores without failing `no such table`.
    pub fn list_spiffe_trust_bundles(
        &self,
    ) -> Result<Vec<SpiffeTrustBundleRecord>, LateDecisionError> {
        if store_user_version_on(&self.conn)? < 3 {
            return Ok(Vec::new());
        }
        statement(
            &self.conn,
            "SELECT trust_domain, bundle_version, bundle_sha3_512, issued_at,
                    refresh_hint_seconds, recorded_at
             FROM spiffe_trust_bundles
             ORDER BY trust_domain ASC, bundle_version ASC",
            |stmt| {
                let mut rows = stmt.query([])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    let hint: Option<i64> = row.get(4)?;
                    out.push(SpiffeTrustBundleRecord {
                        trust_domain: row.get(0)?,
                        bundle_version: row.get(1)?,
                        bundle_sha3_512: row.get(2)?,
                        issued_at: row.get(3)?,
                        refresh_hint_seconds: hint.and_then(|v| u64::try_from(v).ok()),
                        recorded_at: row.get(5)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// Persist an injective strict-PQ [`SpiffePrincipalBinding`] (`principal_id <-> spiffe_id`
    /// plus `ML-DSA-65` key digest) (`_LD 11`).
    ///
    /// Idempotent when the exact active binding already exists; refuses
    /// conflicting `spiffe_id`, conflicting PQ key digest, or silent
    /// reactivation of a revoked binding.
    pub fn record_spiffe_principal_binding(
        &mut self,
        binding: &SpiffePrincipalBinding,
        bound_at: &str,
    ) -> Result<SpiffePrincipalBindingRecord, LateDecisionError> {
        parse_rfc3339(bound_at, "spiffe-binding-bound-at-invalid")?;
        let key_digest = binding.pq_key_sha3_512();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let res = (|| -> Result<SpiffePrincipalBindingRecord, LateDecisionError> {
            let existing: Option<(String, String, String, String, Option<String>)> = statement(
                &tx,
                "SELECT spiffe_id, trust_domain, pq_key_sha3_512, bound_at, revoked_at
                 FROM spiffe_principal_bindings
                 WHERE principal_id = ?1",
                |stmt| {
                    Ok(stmt
                        .query_row([binding.principal_id()], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
                        })
                        .optional()?)
                },
            )?;
            if let Some((old_sid, old_td, old_key, old_bound, old_revoked)) = existing {
                if old_revoked.is_some() {
                    return Err(LateDecisionError::Spiffe("spiffe-binding-revoked"));
                }
                if old_sid != binding.spiffe_id().as_str()
                    || old_td != binding.trust_domain()
                    || old_key != key_digest
                {
                    return Err(LateDecisionError::Spiffe("spiffe-binding-conflict"));
                }
                return Ok(SpiffePrincipalBindingRecord {
                    principal_id: binding.principal_id().to_owned(),
                    spiffe_id: old_sid,
                    trust_domain: old_td,
                    pq_key_sha3_512: old_key,
                    bound_at: old_bound,
                    revoked_at: None,
                });
            }
            let sid_owner: Option<String> = statement(
                &tx,
                "SELECT principal_id FROM spiffe_principal_bindings WHERE spiffe_id = ?1",
                |stmt| Ok(stmt.query_row([binding.spiffe_id().as_str()], |row| row.get(0)).optional()?),
            )?;
            if sid_owner.is_some() {
                return Err(LateDecisionError::Spiffe("spiffe-id-already-bound"));
            }
            statement(
                &tx,
                "INSERT INTO spiffe_principal_bindings (
                    principal_id, spiffe_id, trust_domain, pq_key_sha3_512,
                    bound_at, revoked_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
                |stmt| {
                    stmt.execute(params![
                        binding.principal_id(),
                        binding.spiffe_id().as_str(),
                        binding.trust_domain(),
                        &key_digest,
                        bound_at,
                    ])?;
                    Ok(())
                },
            )?;
            Ok(SpiffePrincipalBindingRecord {
                principal_id: binding.principal_id().to_owned(),
                spiffe_id: binding.spiffe_id().as_str().to_owned(),
                trust_domain: binding.trust_domain().to_owned(),
                pq_key_sha3_512: key_digest,
                bound_at: bound_at.to_owned(),
                revoked_at: None,
            })
        })();
        finish_tx(tx, res)
    }

    /// Explicitly revoke a persisted SPIFFE principal binding without deleting
    /// its audit trail. Returns `true` if newly revoked, `false` if already
    /// absent or already revoked.
    pub fn revoke_spiffe_principal_binding(
        &mut self,
        principal_id: &str,
        revoked_at: &str,
    ) -> Result<bool, LateDecisionError> {
        if !swarm_identity_contract::name(principal_id.as_bytes()) {
            return Err(LateDecisionError::InvalidInput("spiffe-principal-id-invalid"));
        }
        parse_rfc3339(revoked_at, "spiffe-binding-revoked-at-invalid")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = statement(
            &tx,
            "UPDATE spiffe_principal_bindings
             SET revoked_at = ?2
             WHERE principal_id = ?1 AND revoked_at IS NULL",
            |stmt| Ok(stmt.execute(params![principal_id, revoked_at])? > 0),
        );
        finish_tx(tx, changed)
    }

    /// List all persisted SPIFFE principal bindings ordered by `principal_id`.
    ///
    /// Returns an empty list on read-only v2 stores without failing `no such table`.
    pub fn list_spiffe_principal_bindings(
        &self,
    ) -> Result<Vec<SpiffePrincipalBindingRecord>, LateDecisionError> {
        if store_user_version_on(&self.conn)? < 3 {
            return Ok(Vec::new());
        }
        statement(
            &self.conn,
            "SELECT principal_id, spiffe_id, trust_domain, pq_key_sha3_512,
                    bound_at, revoked_at
             FROM spiffe_principal_bindings
             ORDER BY principal_id ASC",
            |stmt| {
                let mut rows = stmt.query([])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    out.push(SpiffePrincipalBindingRecord {
                        principal_id: row.get(0)?,
                        spiffe_id: row.get(1)?,
                        trust_domain: row.get(2)?,
                        pq_key_sha3_512: row.get(3)?,
                        bound_at: row.get(4)?,
                        revoked_at: row.get(5)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// List persisted strict-PQ federated provenance records for `record_id`
    /// (`proposal_id`, `piece_id`, or `order_id`).
    ///
    /// Returns an empty list on read-only v2 stores without failing `no such table`.
    pub fn list_federated_auth_provenance(
        &self,
        record_id: &str,
    ) -> Result<Vec<FederatedAuthProvenanceRecord>, LateDecisionError> {
        if store_user_version_on(&self.conn)? < 3 {
            return Ok(Vec::new());
        }
        statement(
            &self.conn,
            "SELECT operation_kind, record_id, principal_id, auth_scheme, spiffe_id,
                    trust_domain, svid_kind, svid_fingerprint_sha3_512, svid_expires_at,
                    bundle_version, verified_at
             FROM federated_auth_provenance
             WHERE record_id = ?1
             ORDER BY seq ASC",
            |stmt| {
                let mut rows = stmt.query([record_id])?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    out.push(FederatedAuthProvenanceRecord {
                        operation_kind: row.get(0)?,
                        record_id: row.get(1)?,
                        principal_id: row.get(2)?,
                        auth_scheme: row.get(3)?,
                        spiffe_id: row.get(4)?,
                        trust_domain: row.get(5)?,
                        svid_kind: row.get(6)?,
                        svid_fingerprint_sha3_512: row.get(7)?,
                        svid_expires_at: row.get(8)?,
                        bundle_version: row.get(9)?,
                        verified_at: row.get(10)?,
                    });
                }
                Ok(out)
            },
        )
    }

    /// Submit a strict-PQ (`ML-DSA-65`) federated proposal enforcing the
    /// persisted [`crate::SpiffeFederationPolicy`], verified `ML-DSA-65` SVID,
    /// persisted non-revoked binding, mandate checks, and provenance logging
    /// inside a **single atomic SQLite `IMMEDIATE` transaction** (`_LD 11`).
    #[allow(clippy::too_many_arguments)]
    pub fn submit_federated_proposal(
        &mut self,
        proposal: &PqSignedDecisionProposal,
        evidence_bytes: &[u8],
        presented_svid: &PresentedSvid,
        evaluated_at: &str,
        policy: &crate::SpiffeFederationPolicy,
        registry: &FederatedIdentityRegistry,
        recipient: &mut dyn BusinessRecipient,
    ) -> Result<ProposalOutcome, LateDecisionError> {
        proposal.envelope.validate_structure()?;
        let evaluated_instant = parse_rfc3339(evaluated_at, "evaluated-at-invalid")?;
        let expires_instant =
            parse_rfc3339(&proposal.envelope.expires_at, "proposal-expires-at-invalid")?;
        let canonical_digest = proposal.canonical_request_digest(evidence_bytes)?;
        let env = &proposal.envelope;

        // Enforce persisted policy & strict-PQ SVID + envelope signature before write tx.
        let verified_auth = verify_federated_proposal(
            proposal,
            evidence_bytes,
            presented_svid,
            evaluated_at,
            policy,
            registry,
        );

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut recipient_applied = false;
        let outcome_result = (|| -> Result<ProposalOutcome, LateDecisionError> {
            // Replay/conflict check for already-evaluated proposals (requires valid policy/auth check first
            // when policy is disabled so disabled federation never leaks replay state).
            if !policy.enabled {
                return Err(LateDecisionError::Spiffe("spiffe-policy-federation-disabled"));
            }
            if let Some(existing) = load_evaluated_proposal_on(&tx, &env.proposal_id)? {
                if existing.canonical_request_digest != canonical_digest {
                    insert_proposal_event_on(
                        &tx,
                        &env.proposal_id,
                        "conflict",
                        None,
                        evaluated_at,
                        &canonical_digest,
                    )?;
                    return Ok(ProposalOutcome::Conflict {
                        proposal_id: env.proposal_id.clone(),
                        existing_verdict: existing.verdict,
                    });
                }
                return match existing.verdict {
                    RecordedVerdict::Accepted => {
                        let current_state =
                            load_mandate_on(&tx, &existing.work_id, &existing.scope_id)?
                                .ok_or(LateDecisionError::CorruptedState(
                                    "accepted-proposal-scope-missing",
                                ))?
                                .state;
                        insert_proposal_event_on(
                            &tx,
                            &env.proposal_id,
                            "replay_accepted",
                            None,
                            evaluated_at,
                            &canonical_digest,
                        )?;
                        Ok(ProposalOutcome::ReplayAccepted {
                            proposal_id: env.proposal_id.clone(),
                            scope_state: current_state,
                            generation: existing.generation,
                        })
                    }
                    RecordedVerdict::Refused(reason) => {
                        insert_proposal_event_on(
                            &tx,
                            &env.proposal_id,
                            "replay_refused",
                            Some(reason.as_str()),
                            evaluated_at,
                            &canonical_digest,
                        )?;
                        Ok(ProposalOutcome::ReplayRefused {
                            proposal_id: env.proposal_id.clone(),
                            reason,
                            observed_generation: existing.generation,
                            current_generation: existing.observed_current_generation,
                            evidence_piece_id: existing.evidence_piece_id,
                        })
                    }
                };
            }

            let mandate_opt = load_mandate_on(&tx, &env.work_id, &env.scope_id)?;
            let current_generation = mandate_opt.as_ref().map_or(0, |m| m.generation);
            let current_holder = mandate_opt
                .as_ref()
                .map_or_else(String::new, |m| m.holder_principal_id.clone());

            let auth = match verified_auth {
                Ok(auth) => auth,
                Err(failure) => {
                    let reason = map_proposal_auth_failure(failure);
                    return persist_refusal_on(
                        &tx,
                        env,
                        &canonical_digest,
                        evaluated_at,
                        reason,
                        current_generation,
                        &current_holder,
                        None,
                    );
                }
            };

            // Verify persisted binding inside the SAME IMMEDIATE transaction (zero TOCTOU).
            if let Err(err) = verify_persisted_spiffe_binding_on(
                &tx,
                &auth.principal_id,
                &auth.svid.spiffe_id,
                &auth.svid.trust_domain,
                &auth.pq_key_sha3_512,
            ) {
                let reason = if err.code() == "spiffe-binding-revoked" {
                    RefusalReason::SvidRevoked
                } else {
                    RefusalReason::SvidIdentityMismatch
                };
                return persist_refusal_on(
                    &tx,
                    env,
                    &canonical_digest,
                    evaluated_at,
                    reason,
                    current_generation,
                    &current_holder,
                    None,
                );
            }

            insert_federated_provenance_on(
                &tx,
                "proposal",
                &env.proposal_id,
                &auth.principal_id,
                &auth.svid,
                evaluated_at,
            )?;

            let Some(mandate) = mandate_opt else {
                return persist_refusal_on(
                    &tx,
                    env,
                    &canonical_digest,
                    evaluated_at,
                    RefusalReason::ScopeNotFound,
                    0,
                    "",
                    None,
                );
            };

            let is_current_holder = auth.principal_id == mandate.holder_principal_id;
            let was_former_holder =
                is_former_holder_on(&tx, &env.work_id, &env.scope_id, &auth.principal_id)?;

            let refusal_reason = if !is_current_holder && !was_former_holder {
                Some(RefusalReason::UnauthorizedHolder)
            } else if evaluated_instant >= expires_instant {
                Some(RefusalReason::ProposalExpired)
            } else if mandate.state == ScopeState::Closed {
                Some(RefusalReason::ScopeAlreadyClosed)
            } else if env.generation > mandate.generation {
                Some(RefusalReason::UnauthorizedHolder)
            } else if env.generation < mandate.generation {
                Some(RefusalReason::StaleGeneration)
            } else if !is_current_holder {
                if mandate.transferred_at.is_some() {
                    Some(RefusalReason::HolderSuperseded)
                } else {
                    Some(RefusalReason::UnauthorizedHolder)
                }
            } else if env.scope_revision != mandate.scope_revision {
                Some(RefusalReason::StaleRevision)
            } else if env.action == ProposalAction::CloseScope && !mandate.can_close {
                Some(RefusalReason::UnauthorizedHolder)
            } else {
                None
            };

            if let Some(reason) = refusal_reason {
                let preserve_for_deputy = !evidence_bytes.is_empty()
                    && mandate.transferred_at.is_some()
                    && reason.is_stale_family()
                    && was_former_holder
                    && !is_current_holder;
                let evidence_digest = auth
                    .evidence_digest
                    .as_deref()
                    .unwrap_or(&env.evidence_digest);
                let piece_id = if preserve_for_deputy {
                    let transferred_at = mandate
                        .transferred_at
                        .as_deref()
                        .ok_or(LateDecisionError::CorruptedState("relay-timestamp-missing"))?;
                    let pid = deterministic_piece_id(&env.proposal_id, evidence_digest);
                    statement(
                        &tx,
                        "INSERT INTO evidence_pieces (
                            piece_id, proposal_id, work_id, scope_id, source_author_id,
                            observed_generation, relay_generation, transferred_at,
                            refusal_reason, refused_at, evidence_digest, evidence_bytes,
                            internal_ack_at, delivery_state, last_transition_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, 'preserved', ?10)",
                        |stmt| {
                            stmt.execute(params![
                                &pid,
                                &env.proposal_id,
                                &env.work_id,
                                &env.scope_id,
                                &auth.principal_id,
                                env.generation,
                                mandate.generation,
                                transferred_at,
                                reason.as_str(),
                                evaluated_at,
                                evidence_digest,
                                evidence_bytes,
                            ])?;
                            Ok(())
                        },
                    )?;
                    Some(pid)
                } else {
                    None
                };
                return persist_refusal_on(
                    &tx,
                    env,
                    &canonical_digest,
                    evaluated_at,
                    reason,
                    mandate.generation,
                    &mandate.holder_principal_id,
                    piece_id,
                );
            }

            let resulting_state = match env.action {
                ProposalAction::CloseScope => {
                    recipient
                        .apply_scope_closure(
                            &env.work_id,
                            &env.scope_id,
                            &env.proposal_id,
                            mandate.generation,
                        )
                        .map_err(LateDecisionError::RecipientFailed)?;
                    recipient_applied = true;
                    statement(
                        &tx,
                        "UPDATE scope_mandates
                         SET state = 'closed',
                             closed_by_proposal_id = ?3,
                             closed_at = ?4
                         WHERE work_id = ?1 AND scope_id = ?2",
                        |stmt| {
                            stmt.execute(params![
                                &env.work_id,
                                &env.scope_id,
                                &env.proposal_id,
                                evaluated_at,
                            ])?;
                            Ok(())
                        },
                    )?;
                    ScopeState::Closed
                }
                ProposalAction::Observe => ScopeState::Open,
            };

            statement(
                &tx,
                "INSERT INTO evaluated_proposals (
                    proposal_id, canonical_request_digest, work_id, scope_id,
                    author_principal_id, generation, scope_revision, action,
                    evidence_digest, expires_at, evaluated_at, verdict,
                    refusal_reason, observed_current_generation,
                    observed_current_holder, evidence_piece_id
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'accepted', NULL, ?12, ?13, NULL)",
                |stmt| {
                    stmt.execute(params![
                        &env.proposal_id,
                        &canonical_digest,
                        &env.work_id,
                        &env.scope_id,
                        &auth.principal_id,
                        env.generation,
                        env.scope_revision,
                        env.action.as_str(),
                        &env.evidence_digest,
                        &env.expires_at,
                        evaluated_at,
                        mandate.generation,
                        &mandate.holder_principal_id,
                    ])?;
                    Ok(())
                },
            )?;
            insert_proposal_event_on(
                &tx,
                &env.proposal_id,
                "accepted",
                None,
                evaluated_at,
                &canonical_digest,
            )?;
            Ok(ProposalOutcome::Accepted {
                proposal_id: env.proposal_id.clone(),
                scope_state: resulting_state,
                generation: mandate.generation,
            })
        })();

        match outcome_result {
            Ok(outcome) => match tx.commit() {
                Ok(()) => Ok(outcome),
                Err(cause) if recipient_applied => {
                    Err(LateDecisionError::CommitAfterRecipientEffect {
                        proposal_id: env.proposal_id.clone(),
                        cause,
                    })
                }
                Err(cause) => Err(LateDecisionError::Sql(cause)),
            },
            Err(primary) => match tx.rollback() {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(LateDecisionError::Cleanup {
                    primary: Box::new(primary),
                    cleanup: Box::new(LateDecisionError::Sql(cleanup)),
                }),
            },
        }
    }

    /// Apply a strict-PQ (`ML-DSA-65`) federated revocation order atomically
    /// inside a single `IMMEDIATE` transaction, enforcing `policy` and persisted
    /// binding status (`_LD 11`).
    pub fn apply_federated_revocation_order(
        &mut self,
        order: &PqSignedRevocationOrder,
        presented_svid: &PresentedSvid,
        received_at: &str,
        policy: &crate::SpiffeFederationPolicy,
        registry: &FederatedIdentityRegistry,
    ) -> Result<RevocationOutcome, LateDecisionError> {
        let auth =
            verify_federated_revocation(order, presented_svid, received_at, policy, registry)?;
        parse_rfc3339(received_at, "revocation-received-at-invalid")?;
        let env = &order.envelope;
        let incoming_digest = env.canonical_envelope_digest()?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<RevocationOutcome, LateDecisionError> {
            verify_persisted_spiffe_binding_on(
                &tx,
                &auth.principal_id,
                &auth.svid.spiffe_id,
                &auth.svid.trust_domain,
                &auth.pq_key_sha3_512,
            )?;

            if let Some(existing) = load_revocation_order_on(&tx, &env.order_id)? {
                let current = load_mandate_on(&tx, &existing.work_id, &existing.scope_id)?
                    .ok_or(LateDecisionError::CorruptedState(
                        "revocation-order-scope-missing",
                    ))?;
                if existing.canonical_envelope_digest == incoming_digest {
                    let prev_seq: i64 = statement(
                        &tx,
                        "SELECT COALESCE(MAX(delivery_seq), 0)
                         FROM revocation_acknowledgements
                         WHERE order_id = ?1",
                        |stmt| Ok(stmt.query_row([&existing.order_id], |row| row.get(0))?),
                    )?;
                    if prev_seq <= 0 {
                        return Err(LateDecisionError::CorruptedState(
                            "revocation-initial-ack-missing",
                        ));
                    }
                    let next_seq = prev_seq.checked_add(1).ok_or(
                        LateDecisionError::InvalidInput("revocation-ack-seq-overflow"),
                    )?;
                    let ack_id = make_revocation_ack_id(&existing.order_id, next_seq);
                    statement(
                        &tx,
                        "INSERT INTO revocation_acknowledgements (
                            ack_id, order_id, decision_id, delivery_seq, is_duplicate,
                            policy_version, resulting_generation, acknowledged_at
                         ) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7)",
                        |stmt| {
                            stmt.execute(params![
                                &ack_id,
                                &existing.order_id,
                                &existing.decision_id,
                                next_seq,
                                &existing.policy_version,
                                existing.resulting_generation,
                                received_at,
                            ])?;
                            Ok(())
                        },
                    )?;
                    insert_federated_provenance_on(
                        &tx,
                        "revocation",
                        &env.order_id,
                        &auth.principal_id,
                        &auth.svid,
                        received_at,
                    )?;
                    return Ok(RevocationOutcome::Duplicate {
                        mandate: current,
                        ack: RevocationAcknowledgement {
                            ack_id,
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            delivery_seq: next_seq,
                            is_duplicate: true,
                            policy_version: existing.policy_version,
                            resulting_generation: existing.resulting_generation,
                            acknowledged_at: received_at.to_owned(),
                        },
                    });
                }
                if !has_revocation_authority_on(
                    &tx,
                    &existing.work_id,
                    &existing.scope_id,
                    &auth.principal_id,
                )? {
                    return Err(LateDecisionError::UnauthorizedRevocation(
                        "revocation-authority-not-granted",
                    ));
                }
                let conflict_kind = if existing.policy_version != env.policy_version {
                    RevocationConflictKind::PolicyVersionConflict
                } else {
                    RevocationConflictKind::PayloadConflict
                };
                statement(
                    &tx,
                    "INSERT INTO revocation_conflicts (
                        order_id, decision_id, conflict_kind, recorded_policy_version,
                        incoming_policy_version, recorded_digest, incoming_digest,
                        authority_principal_id, observed_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    |stmt| {
                        stmt.execute(params![
                            &existing.order_id,
                            &existing.decision_id,
                            conflict_kind.as_str(),
                            &existing.policy_version,
                            &env.policy_version,
                            &existing.canonical_envelope_digest,
                            &incoming_digest,
                            &auth.principal_id,
                            received_at,
                        ])?;
                        Ok(())
                    },
                )?;
                insert_federated_provenance_on(
                    &tx,
                    "revocation",
                    &env.order_id,
                    &auth.principal_id,
                    &auth.svid,
                    received_at,
                )?;
                return match conflict_kind {
                    RevocationConflictKind::PolicyVersionConflict => {
                        Ok(RevocationOutcome::PolicyVersionConflict {
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            recorded_policy_version: existing.policy_version,
                            incoming_policy_version: env.policy_version.clone(),
                            recorded_generation: existing.resulting_generation,
                            current_generation: current.generation,
                        })
                    }
                    RevocationConflictKind::PayloadConflict => {
                        Ok(RevocationOutcome::PayloadConflict {
                            order_id: existing.order_id,
                            decision_id: existing.decision_id,
                            policy_version: existing.policy_version,
                            recorded_generation: existing.resulting_generation,
                            current_generation: current.generation,
                        })
                    }
                };
            }

            let current = load_mandate_on(&tx, &env.work_id, &env.scope_id)?
                .ok_or(LateDecisionError::NotFound("revocation-scope-not-found"))?;
            if !has_revocation_authority_on(&tx, &env.work_id, &env.scope_id, &auth.principal_id)? {
                return Err(LateDecisionError::UnauthorizedRevocation(
                    "revocation-authority-not-granted",
                ));
            }
            if current.state != ScopeState::Open {
                return Err(LateDecisionError::InvalidTransition(
                    "revocation-scope-already-closed",
                ));
            }
            if current.generation != env.expected_current_generation {
                return Err(LateDecisionError::InvalidTransition(
                    "revocation-generation-mismatch",
                ));
            }
            if current.holder_principal_id == env.deputy_principal_id {
                return Err(LateDecisionError::InvalidTransition(
                    "revocation-deputy-same-as-holder",
                ));
            }
            let next_generation = current
                .generation
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("generation-overflow"))?;
            let next_revision = current
                .scope_revision
                .checked_add(1)
                .ok_or(LateDecisionError::InvalidInput("scope-revision-overflow"))?;
            let mut readers = BTreeSet::new();
            readers.insert(env.deputy_principal_id.clone());
            for reader in &env.extra_authorized_readers {
                readers.insert(reader.clone());
            }

            statement(
                &tx,
                "INSERT INTO scope_holder_history (
                    work_id, scope_id, holder_principal_id, generation, relayed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
                |stmt| {
                    stmt.execute(params![
                        &env.work_id,
                        &env.scope_id,
                        &current.holder_principal_id,
                        current.generation,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "UPDATE scope_mandates
                 SET holder_principal_id = ?3,
                     generation = ?4,
                     scope_revision = ?5,
                     can_close = ?6,
                     transferred_at = ?7
                 WHERE work_id = ?1 AND scope_id = ?2",
                |stmt| {
                    stmt.execute(params![
                        &env.work_id,
                        &env.scope_id,
                        &env.deputy_principal_id,
                        next_generation,
                        next_revision,
                        i64::from(env.deputy_can_close),
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            for reader in &readers {
                statement(
                    &tx,
                    "INSERT INTO scope_evidence_readers (work_id, scope_id, generation, principal_id)
                     VALUES (?1, ?2, ?3, ?4)",
                    |stmt| {
                        stmt.execute(params![&env.work_id, &env.scope_id, next_generation, reader])?;
                        Ok(())
                    },
                )?;
            }

            let decision_id = make_revocation_decision_id(&env.order_id, &incoming_digest);
            let ack_id = make_revocation_ack_id(&env.order_id, 1);
            statement(
                &tx,
                "INSERT INTO revocation_orders (
                    order_id, decision_id, work_id, scope_id, authority_principal_id,
                    policy_version, canonical_envelope_digest, previous_holder_id,
                    previous_generation, deputy_principal_id, deputy_can_close,
                    resulting_generation, resulting_scope_revision, issued_at, applied_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                |stmt| {
                    stmt.execute(params![
                        &env.order_id,
                        &decision_id,
                        &env.work_id,
                        &env.scope_id,
                        &auth.principal_id,
                        &env.policy_version,
                        &incoming_digest,
                        &current.holder_principal_id,
                        current.generation,
                        &env.deputy_principal_id,
                        i64::from(env.deputy_can_close),
                        next_generation,
                        next_revision,
                        &env.issued_at,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            statement(
                &tx,
                "INSERT INTO revocation_acknowledgements (
                    ack_id, order_id, decision_id, delivery_seq, is_duplicate,
                    policy_version, resulting_generation, acknowledged_at
                 ) VALUES (?1, ?2, ?3, 1, 0, ?4, ?5, ?6)",
                |stmt| {
                    stmt.execute(params![
                        &ack_id,
                        &env.order_id,
                        &decision_id,
                        &env.policy_version,
                        next_generation,
                        received_at,
                    ])?;
                    Ok(())
                },
            )?;
            insert_federated_provenance_on(
                &tx,
                "revocation",
                &env.order_id,
                &auth.principal_id,
                &auth.svid,
                received_at,
            )?;

            let ack = RevocationAcknowledgement {
                ack_id,
                order_id: env.order_id.clone(),
                decision_id,
                delivery_seq: 1,
                is_duplicate: false,
                policy_version: env.policy_version.clone(),
                resulting_generation: next_generation,
                acknowledged_at: received_at.to_owned(),
            };
            let mandate = load_mandate_on(&tx, &env.work_id, &env.scope_id)?
                .ok_or(LateDecisionError::CorruptedState("mandate-missing-after-revocation"))?;
            Ok(RevocationOutcome::Applied { mandate, ack })
        })();
        finish_tx(tx, result)
    }

    /// Read a preserved evidence piece with strict-PQ (`ML-DSA-65`) federated
    /// authentication, recording audit and provenance atomically (`_LD 11`).
    pub fn read_federated_evidence_piece(
        &mut self,
        request: &PqSignedReadRequest,
        presented_svid: &PresentedSvid,
        policy: &crate::SpiffeFederationPolicy,
        registry: &FederatedIdentityRegistry,
    ) -> Result<VerifiedEvidenceRead, LateDecisionError> {
        let auth = verify_federated_read(
            request,
            presented_svid,
            &request.envelope.requested_at,
            policy,
            registry,
        )?;
        let env = &request.envelope;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<Result<VerifiedEvidenceRead, LateDecisionError>, LateDecisionError> {
            verify_persisted_spiffe_binding_on(
                &tx,
                &auth.principal_id,
                &auth.svid.spiffe_id,
                &auth.svid.trust_domain,
                &auth.pq_key_sha3_512,
            )?;
            let Some((record, bytes)) = load_piece_on(&tx, &env.piece_id)? else {
                return Ok(Err(LateDecisionError::NotFound("evidence-piece-not-found")));
            };
            if record.work_id != env.work_id || record.scope_id != env.scope_id {
                insert_read_audit_on(
                    &tx,
                    &env.piece_id,
                    &auth.principal_id,
                    false,
                    Some("read-scope-mismatch"),
                    &env.requested_at,
                )?;
                return Ok(Err(LateDecisionError::UnauthorizedReader(
                    "read-scope-mismatch",
                )));
            }
            let Some(mandate) = load_mandate_on(&tx, &record.work_id, &record.scope_id)? else {
                return Ok(Err(LateDecisionError::CorruptedState("piece-scope-missing")));
            };
            let allowed = is_authorized_reader_on(
                &tx,
                &record.work_id,
                &record.scope_id,
                mandate.generation,
                &auth.principal_id,
            )?;
            if !allowed {
                insert_read_audit_on(
                    &tx,
                    &env.piece_id,
                    &auth.principal_id,
                    false,
                    Some("reader-not-authorized-for-current-generation"),
                    &env.requested_at,
                )?;
                return Ok(Err(LateDecisionError::UnauthorizedReader(
                    "reader-not-authorized-for-current-generation",
                )));
            }
            if sha3_512_hex(&bytes) != record.evidence_digest {
                return Ok(Err(LateDecisionError::CorruptedState(
                    "stored-evidence-digest-mismatch",
                )));
            }
            insert_read_audit_on(
                &tx,
                &env.piece_id,
                &auth.principal_id,
                true,
                None,
                &env.requested_at,
            )?;
            insert_federated_provenance_on(
                &tx,
                "read",
                &env.piece_id,
                &auth.principal_id,
                &auth.svid,
                &env.requested_at,
            )?;
            Ok(Ok(VerifiedEvidenceRead {
                record,
                evidence_bytes: bytes,
            }))
        })();
        match finish_tx(tx, result) {
            Ok(inner) => inner,
            Err(err) => Err(err),
        }
    }

    /// Confirm a deputy handover receipt with strict-PQ (`ML-DSA-65`) federated
    /// authentication, persisting receipt and provenance atomically (`_LD 11`).
    pub fn confirm_federated_deputy_receipt(
        &mut self,
        receipt: &PqSignedDeputyReceipt,
        presented_svid: &PresentedSvid,
        policy: &crate::SpiffeFederationPolicy,
        registry: &FederatedIdentityRegistry,
    ) -> Result<EvidencePieceRecord, LateDecisionError> {
        let auth = verify_federated_receipt(
            receipt,
            presented_svid,
            &receipt.envelope.received_at,
            policy,
            registry,
        )?;
        let env = &receipt.envelope;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<EvidencePieceRecord, LateDecisionError> {
            verify_persisted_spiffe_binding_on(
                &tx,
                &auth.principal_id,
                &auth.svid.spiffe_id,
                &auth.svid.trust_domain,
                &auth.pq_key_sha3_512,
            )?;
            let (record, _) = load_piece_on(&tx, &env.piece_id)?
                .ok_or(LateDecisionError::NotFound("evidence-piece-not-found"))?;
            if env.piece_id != record.piece_id
                || env.work_id != record.work_id
                || env.scope_id != record.scope_id
                || env.relay_generation != record.relay_generation
                || env.evidence_digest != record.evidence_digest
            {
                return Err(LateDecisionError::InvalidReceipt("receipt-binding-mismatch"));
            }
            verify_current_deputy_on(&tx, &record, &auth.principal_id)?;
            if record.delivery_state == HandoverDeliveryState::ReceiptVerified {
                if record.receipt_id.as_deref() == Some(env.receipt_id.as_str())
                    && record.receipt_deputy_id.as_deref() == Some(auth.principal_id.as_str())
                    && record.receipt_verified_at.as_deref() == Some(env.received_at.as_str())
                {
                    return Ok(record);
                }
                return Err(LateDecisionError::InvalidReceipt(
                    "receipt-conflict-with-existing-verified",
                ));
            }
            if !matches!(
                record.delivery_state,
                HandoverDeliveryState::InFlight | HandoverDeliveryState::Unknown
            ) {
                return Err(LateDecisionError::InvalidTransition(
                    "handover-must-be-dispatched-before-receipt",
                ));
            }
            statement(
                &tx,
                "UPDATE evidence_pieces
                 SET delivery_state = 'receipt_verified',
                     last_transition_at = ?4,
                     receipt_id = ?2,
                     receipt_deputy_id = ?3,
                     receipt_verified_at = ?4,
                     receipt_signature = ?5
                 WHERE piece_id = ?1",
                |stmt| {
                    stmt.execute(params![
                        &env.piece_id,
                        &env.receipt_id,
                        &env.deputy_principal_id,
                        &env.received_at,
                        &receipt.signature_bytes,
                    ])?;
                    Ok(())
                },
            )?;
            insert_federated_provenance_on(
                &tx,
                "receipt",
                &env.piece_id,
                &auth.principal_id,
                &auth.svid,
                &env.received_at,
            )?;
            load_piece_on(&tx, &env.piece_id)?
                .map(|(r, _)| r)
                .ok_or(LateDecisionError::CorruptedState("evidence-piece-missing"))
        })();
        finish_tx(tx, result)
    }
}

fn store_user_version_on(conn: &Connection) -> Result<i64, LateDecisionError> {
    statement(conn, "PRAGMA main.user_version", |stmt| {
        Ok(stmt.query_row([], |row| row.get(0))?)
    })
}

fn map_proposal_auth_failure(failure: ProposalAuthFailure) -> RefusalReason {
    match failure {
        ProposalAuthFailure::EvidenceDigestMismatch => RefusalReason::EvidenceDigestMismatch,
        ProposalAuthFailure::PreQuantumOrHybridRefused => RefusalReason::PreQuantumOrHybridRefused,
        ProposalAuthFailure::UnknownPrincipal => RefusalReason::UnknownPrincipal,
        ProposalAuthFailure::SignatureInvalid => RefusalReason::SignatureInvalid,
        ProposalAuthFailure::SvidInvalid => RefusalReason::SvidInvalid,
        ProposalAuthFailure::SvidExpired => RefusalReason::SvidExpired,
        ProposalAuthFailure::SvidRevoked => RefusalReason::SvidRevoked,
        ProposalAuthFailure::SvidTrustDomainUnknown => RefusalReason::SvidTrustDomainUnknown,
        ProposalAuthFailure::SvidIdentityMismatch => RefusalReason::SvidIdentityMismatch,
    }
}

fn verify_persisted_spiffe_binding_on(
    conn: &Connection,
    principal_id: &str,
    spiffe_id: &str,
    trust_domain: &str,
    pq_key_sha3_512: &str,
) -> Result<(), LateDecisionError> {
    let row: Option<(String, String, String, Option<String>)> = statement(
        conn,
        "SELECT spiffe_id, trust_domain, pq_key_sha3_512, revoked_at
         FROM spiffe_principal_bindings
         WHERE principal_id = ?1",
        |stmt| {
            Ok(stmt
                .query_row([principal_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?)
        },
    )?;
    let Some((stored_sid, stored_td, stored_key, revoked_at)) = row else {
        return Err(LateDecisionError::Spiffe("spiffe-binding-not-persisted"));
    };
    if revoked_at.is_some() {
        return Err(LateDecisionError::Spiffe("spiffe-binding-revoked"));
    }
    if stored_sid != spiffe_id || stored_td != trust_domain || stored_key != pq_key_sha3_512 {
        return Err(LateDecisionError::Spiffe("spiffe-binding-mismatch"));
    }
    Ok(())
}

fn insert_federated_provenance_on(
    conn: &Connection,
    operation_kind: &str,
    record_id: &str,
    principal_id: &str,
    svid: &VerifiedSvidClaims,
    verified_at: &str,
) -> Result<(), LateDecisionError> {
    statement(
        conn,
        "INSERT INTO federated_auth_provenance (
            operation_kind, record_id, principal_id, auth_scheme, spiffe_id,
            trust_domain, svid_kind, svid_fingerprint_sha3_512, svid_expires_at,
            bundle_version, verified_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        |stmt| {
            stmt.execute(params![
                operation_kind,
                record_id,
                principal_id,
                AUTH_SCHEME_SPIFFE_PQ,
                &svid.spiffe_id,
                &svid.trust_domain,
                svid.svid_kind.as_str(),
                &svid.svid_fingerprint_sha3_512,
                &svid.expires_at,
                &svid.bundle_version,
                verified_at,
            ])?;
            Ok(())
        },
    )
}

struct EvaluatedProposalRow {
    canonical_request_digest: String,
    work_id: String,
    scope_id: String,
    generation: i64,
    verdict: RecordedVerdict,
    observed_current_generation: i64,
    evidence_piece_id: Option<String>,
}

fn load_evaluated_proposal_on(
    conn: &Connection,
    proposal_id: &str,
) -> Result<Option<EvaluatedProposalRow>, LateDecisionError> {
    statement(
        conn,
        "SELECT canonical_request_digest, work_id, scope_id, generation,
                verdict, refusal_reason, observed_current_generation, evidence_piece_id
         FROM evaluated_proposals WHERE proposal_id = ?1",
        |stmt| {
            let mut rows = stmt.query([proposal_id])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let verdict_raw: String = row.get(4)?;
            let refusal_raw: Option<String> = row.get(5)?;
            let verdict = match verdict_raw.as_str() {
                "accepted" => RecordedVerdict::Accepted,
                "refused" => {
                    let reason = refusal_raw
                        .as_deref()
                        .ok_or(LateDecisionError::CorruptedState("refusal-reason-missing"))?;
                    RecordedVerdict::Refused(RefusalReason::parse(reason)?)
                }
                _ => return Err(LateDecisionError::CorruptedState("verdict-unknown")),
            };
            Ok(Some(EvaluatedProposalRow {
                canonical_request_digest: row.get(0)?,
                work_id: row.get(1)?,
                scope_id: row.get(2)?,
                generation: row.get(3)?,
                verdict,
                observed_current_generation: row.get(6)?,
                evidence_piece_id: row.get(7)?,
            }))
        },
    )
}

fn load_mandate_on(
    conn: &Connection,
    work_id: &str,
    scope_id: &str,
) -> Result<Option<ScopeMandate>, LateDecisionError> {
    statement(
        conn,
        "SELECT work_id, scope_id, holder_principal_id, generation, scope_revision,
                can_close, state, transferred_at, closed_by_proposal_id, closed_at
         FROM scope_mandates
         WHERE work_id = ?1 AND scope_id = ?2",
        |stmt| {
            let mut rows = stmt.query(params![work_id, scope_id])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let can_close: i64 = row.get(5)?;
            let state_raw: String = row.get(6)?;
            Ok(Some(ScopeMandate {
                work_id: row.get(0)?,
                scope_id: row.get(1)?,
                holder_principal_id: row.get(2)?,
                generation: row.get(3)?,
                scope_revision: row.get(4)?,
                can_close: can_close != 0,
                state: ScopeState::parse(&state_raw)?,
                transferred_at: row.get(7)?,
                closed_by_proposal_id: row.get(8)?,
                closed_at: row.get(9)?,
            }))
        },
    )
}

fn is_former_holder_on(
    conn: &Connection,
    work_id: &str,
    scope_id: &str,
    principal_id: &str,
) -> Result<bool, LateDecisionError> {
    statement(
        conn,
        "SELECT 1 FROM scope_holder_history
         WHERE work_id = ?1 AND scope_id = ?2 AND holder_principal_id = ?3
         LIMIT 1",
        |stmt| {
            let found: Option<i64> = stmt
                .query_row(params![work_id, scope_id, principal_id], |row| row.get(0))
                .optional()?;
            Ok(found.is_some())
        },
    )
}

fn is_authorized_reader_on(
    conn: &Connection,
    work_id: &str,
    scope_id: &str,
    generation: i64,
    principal_id: &str,
) -> Result<bool, LateDecisionError> {
    statement(
        conn,
        "SELECT 1 FROM scope_evidence_readers
         WHERE work_id = ?1 AND scope_id = ?2 AND generation = ?3 AND principal_id = ?4
         LIMIT 1",
        |stmt| {
            let found: Option<i64> = stmt
                .query_row(
                    params![work_id, scope_id, generation, principal_id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(found.is_some())
        },
    )
}

/// Strictly verify that `deputy_principal_id` is the current active scope holder
/// (`mandate.holder_principal_id`). Read-only `extra_authorized_readers` are
/// explicitly excluded from deputy handover dispatch and receipt confirmation.
fn verify_current_deputy_on(
    conn: &Connection,
    record: &EvidencePieceRecord,
    deputy_principal_id: &str,
) -> Result<(), LateDecisionError> {
    let mandate = load_mandate_on(conn, &record.work_id, &record.scope_id)?
        .ok_or(LateDecisionError::CorruptedState("piece-scope-missing"))?;
    if mandate.holder_principal_id != deputy_principal_id {
        return Err(LateDecisionError::UnauthorizedReader(
            "deputy-not-current-scope-holder",
        ));
    }
    Ok(())
}

fn verify_receipt_binding_on(
    conn: &Connection,
    record: &EvidencePieceRecord,
    receipt: &SignedDeputyReceipt,
    verified_deputy: &str,
) -> Result<(), LateDecisionError> {
    let env = &receipt.envelope;
    if env.piece_id != record.piece_id
        || env.work_id != record.work_id
        || env.scope_id != record.scope_id
        || env.relay_generation != record.relay_generation
        || env.evidence_digest != record.evidence_digest
    {
        return Err(LateDecisionError::InvalidReceipt("receipt-binding-mismatch"));
    }
    verify_current_deputy_on(conn, record, verified_deputy)
}

fn persist_verified_receipt_on(
    conn: &Connection,
    receipt: &SignedDeputyReceipt,
) -> Result<(), LateDecisionError> {
    let env = &receipt.envelope;
    statement(
        conn,
        "UPDATE evidence_pieces
         SET delivery_state = 'receipt_verified',
             last_transition_at = ?4,
             receipt_id = ?2,
             receipt_deputy_id = ?3,
             receipt_verified_at = ?4,
             receipt_signature = ?5
         WHERE piece_id = ?1",
        |stmt| {
            stmt.execute(params![
                &env.piece_id,
                &env.receipt_id,
                &env.deputy_principal_id,
                &env.received_at,
                &receipt.signature_bytes,
            ])?;
            Ok(())
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn persist_refusal_on(
    conn: &Connection,
    env: &super::identity::DecisionProposalEnvelope,
    canonical_digest: &str,
    evaluated_at: &str,
    reason: RefusalReason,
    current_generation: i64,
    current_holder: &str,
    evidence_piece_id: Option<String>,
) -> Result<ProposalOutcome, LateDecisionError> {
    statement(
        conn,
        "INSERT INTO evaluated_proposals (
            proposal_id, canonical_request_digest, work_id, scope_id,
            author_principal_id, generation, scope_revision, action,
            evidence_digest, expires_at, evaluated_at, verdict,
            refusal_reason, observed_current_generation, observed_current_holder,
            evidence_piece_id
         ) VALUES (
            ?1, ?2, ?3, ?4,
            ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, 'refused',
            ?12, ?13, ?14,
            ?15
         )",
        |stmt| {
            stmt.execute(params![
                &env.proposal_id,
                canonical_digest,
                &env.work_id,
                &env.scope_id,
                &env.author_principal_id,
                env.generation,
                env.scope_revision,
                env.action.as_str(),
                &env.evidence_digest,
                &env.expires_at,
                evaluated_at,
                reason.as_str(),
                current_generation,
                current_holder,
                evidence_piece_id.as_deref(),
            ])?;
            Ok(())
        },
    )?;
    insert_proposal_event_on(
        conn,
        &env.proposal_id,
        "refused",
        Some(reason.as_str()),
        evaluated_at,
        canonical_digest,
    )?;
    Ok(ProposalOutcome::Refused {
        proposal_id: env.proposal_id.clone(),
        reason,
        observed_generation: env.generation,
        current_generation,
        evidence_piece_id,
    })
}

fn insert_proposal_event_on(
    conn: &Connection,
    proposal_id: &str,
    event_kind: &str,
    refusal_reason: Option<&str>,
    recorded_at: &str,
    canonical_request_digest: &str,
) -> Result<(), LateDecisionError> {
    statement(
        conn,
        "INSERT INTO proposal_events (
            proposal_id, event_kind, refusal_reason, recorded_at, canonical_request_digest
         ) VALUES (?1, ?2, ?3, ?4, ?5)",
        |stmt| {
            stmt.execute(params![
                proposal_id,
                event_kind,
                refusal_reason,
                recorded_at,
                canonical_request_digest,
            ])?;
            Ok(())
        },
    )
}

fn insert_read_audit_on(
    conn: &Connection,
    piece_id: &str,
    reader_principal_id: &str,
    authorized: bool,
    refusal_reason: Option<&str>,
    observed_at: &str,
) -> Result<(), LateDecisionError> {
    statement(
        conn,
        "INSERT INTO evidence_read_audit (
            piece_id, reader_principal_id, authorized, refusal_reason, observed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5)",
        |stmt| {
            stmt.execute(params![
                piece_id,
                reader_principal_id,
                i64::from(authorized),
                refusal_reason,
                observed_at,
            ])?;
            Ok(())
        },
    )
}

fn load_piece_on(
    conn: &Connection,
    piece_id: &str,
) -> Result<Option<(EvidencePieceRecord, Vec<u8>)>, LateDecisionError> {
    statement(
        conn,
        "SELECT piece_id, proposal_id, work_id, scope_id, source_author_id,
                observed_generation, relay_generation, transferred_at,
                refusal_reason, refused_at, evidence_digest, internal_ack_at,
                delivery_state, last_transition_at, receipt_id, receipt_deputy_id,
                receipt_verified_at, evidence_bytes
         FROM evidence_pieces WHERE piece_id = ?1",
        |stmt| {
            let mut rows = stmt.query([piece_id])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let record = piece_record_from_row(row)?;
            let bytes: Vec<u8> = row.get(17)?;
            Ok(Some((record, bytes)))
        },
    )
}

fn piece_record_from_row(row: &rusqlite::Row<'_>) -> Result<EvidencePieceRecord, LateDecisionError> {
    let reason_raw: String = row.get(8)?;
    let state_raw: String = row.get(12)?;
    Ok(EvidencePieceRecord {
        piece_id: row.get(0)?,
        proposal_id: row.get(1)?,
        work_id: row.get(2)?,
        scope_id: row.get(3)?,
        source_author_id: row.get(4)?,
        observed_generation: row.get(5)?,
        relay_generation: row.get(6)?,
        transferred_at: row.get(7)?,
        refusal_reason: RefusalReason::parse(&reason_raw)?,
        refused_at: row.get(9)?,
        evidence_digest: row.get(10)?,
        internal_ack_at: row.get(11)?,
        delivery_state: HandoverDeliveryState::parse(&state_raw)?,
        last_transition_at: row.get(13)?,
        receipt_id: row.get(14)?,
        receipt_deputy_id: row.get(15)?,
        receipt_verified_at: row.get(16)?,
    })
}

fn verify_exact_tables_on(
    conn: &Connection,
    expected: &[&str],
) -> Result<(), LateDecisionError> {
    let mut present = BTreeSet::new();
    statement(
        conn,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        |stmt| {
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                present.insert(name);
            }
            Ok(())
        },
    )?;
    if present.len() != expected.len()
        || !expected.iter().all(|required| present.contains(*required))
    {
        return Err(LateDecisionError::CorruptedState(
            "late-decision-foreign-database",
        ));
    }
    Ok(())
}

fn has_revocation_authority_on(
    conn: &Connection,
    work_id: &str,
    scope_id: &str,
    principal_id: &str,
) -> Result<bool, LateDecisionError> {
    statement(
        conn,
        "SELECT 1 FROM scope_revocation_authorities
         WHERE work_id = ?1 AND scope_id = ?2 AND principal_id = ?3",
        |stmt| {
            Ok(stmt
                .query_row(params![work_id, scope_id, principal_id], |row| {
                    row.get::<_, i64>(0)
                })
                .optional()?
                .is_some())
        },
    )
}

fn load_revocation_order_on(
    conn: &Connection,
    order_id: &str,
) -> Result<Option<RevocationOrderRecord>, LateDecisionError> {
    statement(
        conn,
        "SELECT order_id, decision_id, work_id, scope_id, authority_principal_id,
                policy_version, canonical_envelope_digest, previous_holder_id,
                previous_generation, deputy_principal_id, deputy_can_close,
                resulting_generation, resulting_scope_revision, issued_at, applied_at
         FROM revocation_orders
         WHERE order_id = ?1",
        |stmt| {
            let mut rows = stmt.query([order_id])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let deputy_can_close: i64 = row.get(10)?;
            Ok(Some(RevocationOrderRecord {
                order_id: row.get(0)?,
                decision_id: row.get(1)?,
                work_id: row.get(2)?,
                scope_id: row.get(3)?,
                authority_principal_id: row.get(4)?,
                policy_version: row.get(5)?,
                canonical_envelope_digest: row.get(6)?,
                previous_holder_id: row.get(7)?,
                previous_generation: row.get(8)?,
                deputy_principal_id: row.get(9)?,
                deputy_can_close: deputy_can_close != 0,
                resulting_generation: row.get(11)?,
                resulting_scope_revision: row.get(12)?,
                issued_at: row.get(13)?,
                applied_at: row.get(14)?,
            }))
        },
    )
}

fn make_revocation_decision_id(order_id: &str, canonical_envelope_digest: &str) -> String {
    let material = format!("swarm-hamada-revdec-v1\0{order_id}\0{canonical_envelope_digest}");
    let digest = sha3_512_hex(material.as_bytes());
    format!("revdec-{}", &digest[..24])
}

fn make_revocation_ack_id(order_id: &str, delivery_seq: i64) -> String {
    let material = format!("swarm-hamada-revack-v1\0{order_id}\0{delivery_seq}");
    let digest = sha3_512_hex(material.as_bytes());
    format!("revack-{}-{delivery_seq}", &digest[..24])
}
