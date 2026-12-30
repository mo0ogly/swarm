//! Durable post-relay refusal conservation for the direct `planning.decide`
//! path (`_LD 12` / `SWARM-APEX-HAMADA-R1` Lot D1, SQLite schema 38, `SHA3-512`
//! + mandatory hybrid `Ed25519 + ML-DSA-65` relay bridge).
//!
//! # Security and isolation boundaries
//! - Persists post-relay `stale_lease` / `revision_conflict` refusals on direct
//!   `planning.decide` (`fence.is_none()`) **outside** the rolled-back `Work`
//!   transaction, in schema-38 core tables `direct_planning_superseded_refusals`
//!   and `direct_planning_superseded_refusal_events`, plus one immutable
//!   `.swarm/planning-direct-refusal-{sha3_512}.json` artifact bounded by the
//!   persisted `planning_report_limit` setting (zero hidden policy).
//! - **Post-relay strict eligibility**: only records when the scope exists,
//!   `scope.generation > 0`, and `scope.generation != req.generation ||
//!   scope.holder != req.holder`. Never-claimed scopes, same-holder expirations,
//!   same-holder revision conflicts, paused/archived/stopped missions, and
//!   native planner calls (`fence.is_some()`, owned by Lot 2) are excluded.
//! - **Idempotency & conflict preservation**: reusing a refused `event_id` with
//!   identical canonical `PlanningRequest` bytes increments `replay_count` and
//!   appends a `replay_refused` event without overwriting the first piece;
//!   reusing the same `event_id` with modified bytes or a different `work_id`
//!   increments `conflict_count` and appends a `payload_conflict` event while
//!   preserving the first piece untouched. The primary `stale_lease` /
//!   `revision_conflict` refusal and zero `Work` mutation are always preserved.
//! - **Declared vs cryptographic authority**: `PlanningRequest` carries only a
//!   declared `holder` (`native-planning-fence`). Cryptographic authorship and
//!   signed deputy receipts remain mandatory hybrid `Ed25519 + ML-DSA-65` via
//!   [`RootStore::bridge_direct_superseded_planning_refusal_to_relay`].
//! - **Accepted crash window**: because `WorkEngine::execute_external` rolls
//!   back the refused mutation transaction before this post-rollback write runs,
//!   a process crash between `tx.rollback()` and this commit loses the refusal
//!   record while preserving `Work` consistency. Any non-crash persistence
//!   failure is surfaced as a chained `RootStoreError::Cleanup` cause, never
//!   silently swallowed.

#![forbid(unsafe_code)]

use super::{finished, RootStore, RootStoreError as E};
use crate::{AgentLaunchError as A, ExchangeArtifact, Work, WorkEngineError};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::error::Error;

const DIRECT_REFUSAL_TABLE: &str = "direct_planning_superseded_refusals";

/// Disposition recorded for each observation of a post-relay direct
/// `planning.decide` refusal under an `event_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectSupersededPlanningRefusalDisposition {
    /// First durable conservation of this post-relay refused `event_id`.
    Recorded,
    /// Identical repeat of the same `(event_id, work_id, canonical request)`.
    ReplayRefused,
    /// Conflicting reuse of an already-refused `event_id` with modified bytes
    /// or a different `work_id`; the original piece is preserved untouched.
    PayloadConflict,
}

impl DirectSupersededPlanningRefusalDisposition {
    fn as_str(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::ReplayRefused => "replay_refused",
            Self::PayloadConflict => "payload_conflict",
        }
    }

    fn parse(raw: &str) -> Result<Self, A> {
        match raw {
            "recorded" => Ok(Self::Recorded),
            "replay_refused" => Ok(Self::ReplayRefused),
            "payload_conflict" => Ok(Self::PayloadConflict),
            _ => Err(A::Refused("planning-direct-refusal-disposition-invalid")),
        }
    }
}

/// Persisted metadata for a direct `planning.decide` post-relay superseded
/// refusal (`_LD 12`, schema 38).
///
/// Stored outside `Work` / `events` so late direct proposals never mutate or
/// close a relayed scope while preserving one immutable logical evidence
/// artifact for authorized deputy inspection, handoff, or mandatory hybrid
/// `Ed25519 + ML-DSA-65` relay bridging.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectSupersededPlanningRefusalRecord {
    /// Refused `PlanningRequest.event_id` (unique primary key).
    pub event_id: String,
    /// Work identifier owning the scope.
    pub work_id: String,
    /// Scope identifier whose mandate moved on before this direct decision.
    pub scope_id: String,
    /// Superseded holder label declared on the refused `PlanningRequest`.
    pub superseded_holder: String,
    /// Superseded mandate generation declared on the refused `PlanningRequest`.
    pub superseded_generation: i64,
    /// Superseded scope revision declared on the refused `PlanningRequest`.
    pub superseded_scope_revision: i64,
    /// Current scope holder observed when the refusal was first recorded.
    pub observed_current_holder: String,
    /// Current scope generation observed when the refusal was first recorded.
    pub observed_current_generation: i64,
    /// Current scope revision observed when the refusal was first recorded.
    pub observed_current_scope_revision: i64,
    /// Current scope state observed when the refusal was first recorded.
    pub observed_current_scope_state: String,
    /// Current `Work` revision observed when the refusal was first recorded.
    pub observed_work_revision: i64,
    /// Typed refusal code (`"stale_lease"` or `"revision_conflict"`).
    pub reason_code: String,
    /// Canonical `SHA3-512` hex digest of the Go-canonical `PlanningRequest` bytes.
    pub request_sha3_512: String,
    /// Immutable private filename under `.swarm/` containing the diagnostic JSON.
    pub artifact_name: String,
    /// SHA-256 hex digest of the immutable artifact bytes (for `ExchangeArtifact` handoff).
    pub artifact_sha256: String,
    /// Canonical post-quantum `SHA3-512` hex digest of the immutable artifact bytes.
    pub artifact_sha3_512: String,
    /// RFC 3339 timestamp when this refusal was first recorded.
    pub recorded_at: String,
    /// Count of identical post-relay repeats observed under this `event_id`.
    pub replay_count: i64,
    /// Count of conflicting payload/work reuses observed under this `event_id`.
    pub conflict_count: i64,
    /// RFC 3339 timestamp of the latest observation (initial, replay, or conflict).
    pub last_observed_at: String,
}

/// Append-only audit entry for each observation of a direct post-relay refusal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectSupersededPlanningRefusalEvent {
    /// Monotonic SQLite row sequence (insertion order).
    pub seq: i64,
    /// Refused `PlanningRequest.event_id`.
    pub event_id: String,
    /// Work identifier targeted by this observation.
    pub work_id: String,
    /// Classification (`recorded`, `replay_refused`, or `payload_conflict`).
    pub disposition: DirectSupersededPlanningRefusalDisposition,
    /// Typed refusal code (`"stale_lease"` or `"revision_conflict"`).
    pub reason_code: String,
    /// Canonical `SHA3-512` hex digest of the request observed in this call.
    pub request_sha3_512: String,
    /// Scope holder observed at this call.
    pub observed_current_holder: String,
    /// Scope generation observed at this call.
    pub observed_current_generation: i64,
    /// Scope revision observed at this call.
    pub observed_current_scope_revision: i64,
    /// RFC 3339 timestamp of this observation.
    pub observed_at: String,
}

/// Access-controlled read result returned by
/// [`RootStore::read_direct_superseded_planning_refusal`] to the verified active
/// scope holder only.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectSupersededPlanningRefusalRead {
    /// Persisted direct superseded-refusal metadata.
    pub record: DirectSupersededPlanningRefusalRecord,
    /// Relative `.swarm/...` artifact reference with verified digest.
    pub artifact: ExchangeArtifact,
    /// Complete verified diagnostic JSON bytes read from disk under `planning_report_limit`.
    pub evidence_bytes: Vec<u8>,
}

struct StoredDirectRefusal {
    record: DirectSupersededPlanningRefusalRecord,
    diagnostic_json: Vec<u8>,
}

/// Immutable JSON artifact written for a post-relay direct `planning.decide`
/// superseded refusal. Supplied inputs, operations, and reason remain untrusted data.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectSupersededDiagnostic {
    schema_version: i64,
    work_id: String,
    scope_id: String,
    event_id: String,
    superseded_holder: String,
    superseded_generation: i64,
    superseded_scope_revision: i64,
    observed_current_holder: String,
    observed_current_generation: i64,
    observed_current_scope_revision: i64,
    observed_current_scope_state: String,
    observed_work_revision: i64,
    reason_code: String,
    request_sha3_512: String,
    input_events: Vec<String>,
    operation_inventory: Vec<(String, String)>,
    reason: String,
    effect: String,
    recorded_at: String,
}

fn launch(error: A) -> E {
    E::Mutation(WorkEngineError::PlanningActivation(Box::new(error)))
}

fn caused(
    reason: &'static str,
    cause: impl Error + Send + Sync + 'static,
) -> E {
    launch(A::caused(reason, cause))
}

/// Classify whether a rolled-back `WorkEngineError` from a direct
/// `planning.decide` call is an eligible post-relay refusal code
/// (`"stale_lease"` or `"revision_conflict"`).
///
/// Only bare rolled-back `PlanningActivation(AgentLaunchError::Refused(...))`
/// values qualify; rollback/commit/transaction-lost/storage/pause/archive/stopped
/// errors return `None`.
pub(super) fn eligible_refusal_code(error: &WorkEngineError) -> Option<&'static str> {
    match error {
        WorkEngineError::PlanningActivation(cause) => match cause.as_ref() {
            A::Refused(code @ ("stale_lease" | "revision_conflict")) => Some(*code),
            _ => None,
        },
        _ => None,
    }
}

fn has_direct_refusal_table(db: &Connection) -> Result<bool, A> {
    let present: Option<i64> = db
        .query_row(
            "SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name=?",
            [DIRECT_REFUSAL_TABLE],
            |r| r.get(0),
        )
        .optional()?;
    Ok(present.is_some())
}

fn publish_immutable_artifact(
    directory: &crate::local_storage::LocalDirectory,
    name: &str,
    body: &[u8],
    cap: Option<usize>,
) -> Result<(), A> {
    if body.is_empty() || body.contains(&0) {
        return Err(A::Refused("planning-direct-refusal-artifact-invalid"));
    }
    if cap.is_some_and(|n| body.len() > n) {
        return Err(A::Refused("planning-direct-refusal-report-limit"));
    }
    let exists = directory
        .names()
        .map_err(|e| A::caused("planning-direct-refusal-list", e))?
        .iter()
        .any(|n| n.as_slice() == name.as_bytes());
    if exists {
        let old = directory
            .read_capped(name, cap)
            .map_err(|e| A::caused("planning-direct-refusal-read", e))?;
        if old != body {
            return Err(A::Refused("planning-direct-refusal-artifact-conflict"));
        }
        directory
            .synchronize_existing(name)
            .map_err(|e| A::caused("planning-direct-refusal-sync", e))
    } else {
        directory
            .publish_new_with_fault(
                name,
                body,
                crate::local_storage::AtomicStorageFault::None,
            )
            .map_err(|e| A::caused("planning-direct-refusal-publish", e))
    }
}

fn load_direct_refusal(db: &Connection, event_id: &str) -> Result<Option<StoredDirectRefusal>, A> {
    if !has_direct_refusal_table(db)? {
        return Ok(None);
    }
    let row = db
        .query_row(
            "SELECT schema_version,event_id,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_current_scope_state,observed_work_revision,reason_code,request_sha3_512,artifact_name,artifact_sha256,artifact_sha3_512,diagnostic_json,recorded_at,replay_count,conflict_count,last_observed_at FROM main.direct_planning_superseded_refusals WHERE event_id=?",
            [event_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, String>(12)?,
                    r.get::<_, String>(13)?,
                    r.get::<_, String>(14)?,
                    r.get::<_, String>(15)?,
                    r.get::<_, String>(16)?,
                    r.get::<_, Vec<u8>>(17)?,
                    r.get::<_, String>(18)?,
                    r.get::<_, i64>(19)?,
                    r.get::<_, i64>(20)?,
                    r.get::<_, String>(21)?,
                ))
            },
        )
        .optional()?;
    let Some((
        schema_version,
        ev_id,
        work_id,
        scope_id,
        superseded_holder,
        superseded_generation,
        superseded_scope_revision,
        observed_current_holder,
        observed_current_generation,
        observed_current_scope_revision,
        observed_current_scope_state,
        observed_work_revision,
        reason_code,
        request_sha3_512,
        artifact_name,
        artifact_sha256,
        artifact_sha3_512,
        diagnostic_json,
        recorded_at,
        replay_count,
        conflict_count,
        last_observed_at,
    )) = row
    else {
        return Ok(None);
    };
    if schema_version != 1 {
        return Err(A::Refused("planning-direct-refusal-schema-version"));
    }
    Ok(Some(StoredDirectRefusal {
        record: DirectSupersededPlanningRefusalRecord {
            event_id: ev_id,
            work_id,
            scope_id,
            superseded_holder,
            superseded_generation,
            superseded_scope_revision,
            observed_current_holder,
            observed_current_generation,
            observed_current_scope_revision,
            observed_current_scope_state,
            observed_work_revision,
            reason_code,
            request_sha3_512,
            artifact_name,
            artifact_sha256,
            artifact_sha3_512,
            recorded_at,
            replay_count,
            conflict_count,
            last_observed_at,
        },
        diagnostic_json,
    }))
}

fn validate_direct_diagnostic(
    stored: &StoredDirectRefusal,
) -> Result<DirectSupersededDiagnostic, A> {
    if stored.diagnostic_json.is_empty() || stored.diagnostic_json.contains(&0) {
        return Err(A::Refused("planning-direct-refusal-record-invalid"));
    }
    let diag: DirectSupersededDiagnostic = serde_json::from_slice(&stored.diagnostic_json)
        .map_err(|e| A::caused("planning-direct-refusal-record-invalid", e))?;
    let rec = &stored.record;
    if diag.schema_version != 1
        || diag.event_id != rec.event_id
        || diag.work_id != rec.work_id
        || diag.scope_id != rec.scope_id
        || diag.superseded_holder != rec.superseded_holder
        || diag.superseded_generation != rec.superseded_generation
        || diag.superseded_scope_revision != rec.superseded_scope_revision
        || diag.observed_current_holder != rec.observed_current_holder
        || diag.observed_current_generation != rec.observed_current_generation
        || diag.observed_current_scope_revision != rec.observed_current_scope_revision
        || diag.observed_current_scope_state != rec.observed_current_scope_state
        || diag.observed_work_revision != rec.observed_work_revision
        || diag.reason_code != rec.reason_code
        || diag.request_sha3_512 != rec.request_sha3_512
        || diag.recorded_at != rec.recorded_at
    {
        return Err(A::Refused("planning-direct-refusal-record-conflict"));
    }
    Ok(diag)
}

fn read_verified_direct_artifact(
    directory: &crate::local_storage::LocalDirectory,
    stored: &StoredDirectRefusal,
    cap: Option<usize>,
) -> Result<Vec<u8>, A> {
    let _ = validate_direct_diagnostic(stored)?;
    let rec = &stored.record;
    let expected_sha3 = crate::late_decision_relay::sha3_512_hex(&stored.diagnostic_json);
    let expected_sha256 = crate::agent_launch_preflight::hash(&stored.diagnostic_json);
    let expected_name = format!("planning-direct-refusal-{expected_sha3}.json");
    if rec.artifact_name != expected_name
        || rec.artifact_sha3_512 != expected_sha3
        || rec.artifact_sha256 != expected_sha256
    {
        return Err(A::Refused("planning-direct-refusal-record-conflict"));
    }
    let file = directory
        .read_capped(&rec.artifact_name, cap)
        .map_err(|e| A::caused("planning-direct-refusal-read", e))?;
    if file != stored.diagnostic_json {
        return Err(A::Refused("planning-direct-refusal-artifact-conflict"));
    }
    Ok(file)
}

/// Persist a post-relay direct `planning.decide` superseded refusal after
/// `WorkEngine::execute_external` has rolled back the refused transaction.
///
/// Preconditions: writable `RootStore`, `reason_code` is `"stale_lease"` or
/// `"revision_conflict"`, `at` is valid RFC 3339, and `raw_request` is the
/// exact bytes submitted to `execute_external`.
/// Outputs: `Ok(true)` when a post-relay refusal (initial, replay, or payload
/// conflict) was durably recorded; `Ok(false)` when the refusal is not a
/// strict post-relay transfer (e.g. same holder expiry, never-claimed scope,
/// or missing scope).
/// Errors: never swallows storage, schema, binding, or `planning_report_limit`
/// failures; the caller chains them alongside the primary refusal error.
pub(super) fn record_post_rollback_if_eligible(
    store: &mut RootStore,
    work_id: &str,
    raw_request: &[u8],
    reason_code: &'static str,
    at: &str,
) -> Result<bool, E> {
    if !matches!(reason_code, "stale_lease" | "revision_conflict") {
        return Ok(false);
    }
    let req = crate::decode_planning_request(raw_request)
        .map_err(|e| caused("planning-direct-refusal-decode", e))?;
    if !swarm_identity_contract::name(req.event_id.as_bytes())
        || !swarm_identity_contract::name(req.scope.as_bytes())
        || !swarm_identity_contract::name(req.holder.as_bytes())
        || req.generation <= 0
        || req.scope_revision <= 0
    {
        return Ok(false);
    }
    swarm_wire_json::go_rfc3339::parse(at)
        .map_err(|e| caused("planning-direct-refusal-clock-invalid", e))?;
    let canonical = crate::encode_planning_request(&req)
        .map_err(|e| caused("planning-direct-refusal-encode", e))?;
    let request_sha3_512 = crate::late_decision_relay::sha3_512_hex(&canonical);

    #[cfg(target_os = "linux")]
    let binding = store.bind_root()?;
    let inner = (|| -> Result<bool, E> {
        let reservation = store.directory.reserve(false, false).map_err(E::Storage)?;
        let res = (|| -> Result<bool, E> {
            let settings = store.read_settings()?;
            let cap = settings
                .values
                .planning_report_limit()
                .map_err(E::Settings)?;

            // Single serialized IMMEDIATE transaction on schema 38: eliminates TOCTOU
            // races and prevents orphan disk artifacts on concurrent replays/conflicts
            // or concurrent Work advances.
            let directory = &store.directory;
            let tx = store
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(E::Sql)?;
            let tx_result: Result<bool, A> = (|| {
                let epoch: i64 = tx.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
                if epoch != crate::RECORDED_COMMAND_SCHEMA_VERSION {
                    return Err(A::Refused("storage_version_conflict"));
                }
                let live_work = crate::read_recorded_work(&tx, work_id)
                    .map_err(|e| A::caused("planning-direct-refusal-work", e))?;
                let Some(live_scope) = live_work
                    .planning
                    .as_deref()
                    .and_then(|p| p.scopes.iter().flatten().find(|s| s.id == req.scope))
                else {
                    return Ok(false);
                };
                // Post-relay strict eligibility (Arbitrage A2): scope must have been
                // claimed (generation > 0) and either generation or holder must have changed.
                if live_scope.generation <= 0
                    || (live_scope.generation == req.generation && live_scope.holder == req.holder)
                {
                    return Ok(false);
                }
                if let Some(existing) = load_direct_refusal(&tx, &req.event_id)? {
                    let is_exact_replay = existing.record.work_id == work_id
                        && existing.record.request_sha3_512 == request_sha3_512;
                    let disposition = if is_exact_replay {
                        let next_replay = existing
                            .record
                            .replay_count
                            .checked_add(1)
                            .ok_or(A::Refused("planning-direct-refusal-count-overflow"))?;
                        let changed = tx.execute(
                            "UPDATE main.direct_planning_superseded_refusals SET replay_count=?, last_observed_at=? WHERE event_id=?",
                            params![next_replay, at, req.event_id],
                        )?;
                        if changed != 1 {
                            return Err(A::Refused("planning-direct-refusal-not-recorded"));
                        }
                        DirectSupersededPlanningRefusalDisposition::ReplayRefused
                    } else {
                        let next_conflict = existing
                            .record
                            .conflict_count
                            .checked_add(1)
                            .ok_or(A::Refused("planning-direct-refusal-count-overflow"))?;
                        let changed = tx.execute(
                            "UPDATE main.direct_planning_superseded_refusals SET conflict_count=?, last_observed_at=? WHERE event_id=?",
                            params![next_conflict, at, req.event_id],
                        )?;
                        if changed != 1 {
                            return Err(A::Refused("planning-direct-refusal-not-recorded"));
                        }
                        DirectSupersededPlanningRefusalDisposition::PayloadConflict
                    };
                    let ev_changed = tx.execute(
                        "INSERT INTO main.direct_planning_superseded_refusal_events(event_id,work_id,disposition,reason_code,request_sha3_512,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_at) VALUES(?,?,?,?,?,?,?,?,?)",
                        params![
                            req.event_id,
                            work_id,
                            disposition.as_str(),
                            reason_code,
                            request_sha3_512,
                            live_scope.holder,
                            live_scope.generation,
                            live_scope.revision,
                            at,
                        ],
                    )?;
                    if ev_changed != 1 {
                        return Err(A::Refused("planning-direct-refusal-not-recorded"));
                    }
                    return Ok(true);
                }

                let operation_inventory: Vec<(String, String)> = req
                    .operations
                    .iter()
                    .flatten()
                    .map(|op| (op.kind.clone(), op.id.clone()))
                    .collect();
                let input_events = req.input_events.clone().unwrap_or_default();
                let diagnostic = DirectSupersededDiagnostic {
                    schema_version: 1,
                    work_id: work_id.into(),
                    scope_id: req.scope.clone(),
                    event_id: req.event_id.clone(),
                    superseded_holder: req.holder.clone(),
                    superseded_generation: req.generation,
                    superseded_scope_revision: req.scope_revision,
                    observed_current_holder: live_scope.holder.clone(),
                    observed_current_generation: live_scope.generation,
                    observed_current_scope_revision: live_scope.revision,
                    observed_current_scope_state: live_scope.state.clone(),
                    observed_work_revision: live_work.revision,
                    reason_code: reason_code.into(),
                    request_sha3_512: request_sha3_512.clone(),
                    input_events,
                    operation_inventory,
                    reason: req.reason.clone(),
                    effect: "Entire direct planning.decide proposal refused after mandate transfer. No closure, task operation, input acknowledgement, or Work mutation applied. Evidence preserved separately under schema 38 for authorized current-scope inspection without replaying the decision.".into(),
                    recorded_at: at.into(),
                };
                let body = serde_json::to_vec(&diagnostic)
                    .map_err(|e| A::caused("planning-direct-refusal-encode", e))?;
                let artifact_sha3_512 = crate::late_decision_relay::sha3_512_hex(&body);
                let artifact_sha256 = crate::agent_launch_preflight::hash(&body);
                let artifact_name = format!("planning-direct-refusal-{artifact_sha3_512}.json");
                publish_immutable_artifact(directory, &artifact_name, &body, cap)?;
                let rec = DirectSupersededPlanningRefusalRecord {
                    event_id: req.event_id.clone(),
                    work_id: work_id.into(),
                    scope_id: req.scope.clone(),
                    superseded_holder: req.holder.clone(),
                    superseded_generation: req.generation,
                    superseded_scope_revision: req.scope_revision,
                    observed_current_holder: live_scope.holder.clone(),
                    observed_current_generation: live_scope.generation,
                    observed_current_scope_revision: live_scope.revision,
                    observed_current_scope_state: live_scope.state.clone(),
                    observed_work_revision: live_work.revision,
                    reason_code: reason_code.into(),
                    request_sha3_512: request_sha3_512.clone(),
                    artifact_name,
                    artifact_sha256,
                    artifact_sha3_512,
                    recorded_at: at.into(),
                    replay_count: 0,
                    conflict_count: 0,
                    last_observed_at: at.into(),
                };
                let changed = tx.execute(
                    "INSERT INTO main.direct_planning_superseded_refusals(event_id,schema_version,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_current_scope_state,observed_work_revision,reason_code,request_sha3_512,artifact_name,artifact_sha256,artifact_sha3_512,diagnostic_json,recorded_at,replay_count,conflict_count,last_observed_at) VALUES(?,1,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0,0,?)",
                    params![
                        rec.event_id,
                        rec.work_id,
                        rec.scope_id,
                        rec.superseded_holder,
                        rec.superseded_generation,
                        rec.superseded_scope_revision,
                        rec.observed_current_holder,
                        rec.observed_current_generation,
                        rec.observed_current_scope_revision,
                        rec.observed_current_scope_state,
                        rec.observed_work_revision,
                        rec.reason_code,
                        rec.request_sha3_512,
                        rec.artifact_name,
                        rec.artifact_sha256,
                        rec.artifact_sha3_512,
                        body,
                        rec.recorded_at,
                        rec.last_observed_at,
                    ],
                )?;
                if changed != 1 {
                    return Err(A::Refused("planning-direct-refusal-not-recorded"));
                }
                let ev_changed = tx.execute(
                    "INSERT INTO main.direct_planning_superseded_refusal_events(event_id,work_id,disposition,reason_code,request_sha3_512,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_at) VALUES(?,?,?,?,?,?,?,?,?)",
                    params![
                        rec.event_id,
                        rec.work_id,
                        DirectSupersededPlanningRefusalDisposition::Recorded.as_str(),
                        rec.reason_code,
                        rec.request_sha3_512,
                        rec.observed_current_holder,
                        rec.observed_current_generation,
                        rec.observed_current_scope_revision,
                        rec.recorded_at,
                    ],
                )?;
                if ev_changed != 1 {
                    return Err(A::Refused("planning-direct-refusal-not-recorded"));
                }
                let loaded = load_direct_refusal(&tx, &rec.event_id)?
                    .ok_or(A::Refused("planning-direct-refusal-not-recorded"))?;
                if loaded.record != rec || loaded.diagnostic_json != body {
                    return Err(A::Refused("planning-direct-refusal-not-recorded"));
                }
                Ok(true)
            })();
            match tx_result {
                Ok(recorded) => {
                    tx.commit().map_err(E::Sql)?;
                    Ok(recorded)
                }
                Err(primary) => finished(Err(launch(primary)), tx.rollback().map_err(E::Sql)),
            }
        })();
        finished(res, reservation.close().map_err(E::Storage))
    })();
    #[cfg(target_os = "linux")]
    {
        finished(inner, binding.close())
    }
    #[cfg(not(target_os = "linux"))]
    {
        inner
    }
}

impl RootStore {
    /// List persisted direct `planning.decide` superseded-refusal metadata rows
    /// (`_LD 12`, schema 38), optionally filtered by `work_id`.
    ///
    /// Preconditions: if `work_id` is `Some`, it must satisfy
    /// `swarm_identity_contract::name`.
    /// Security & limits: read-only; returns structured metadata only (never
    /// selects `diagnostic_json` or reads `.swarm/planning-direct-refusal-*.json`).
    /// On untouched read-only legacy v37 roots where the table does not exist,
    /// returns an empty vector cleanly.
    pub fn list_direct_planning_superseded_refusals(
        &self,
        work_id: Option<&str>,
    ) -> Result<Vec<DirectSupersededPlanningRefusalRecord>, E> {
        if let Some(work) = work_id {
            if !swarm_identity_contract::name(work.as_bytes()) {
                return Err(E::Refused("planning-work-invalid"));
            }
        }
        #[cfg(target_os = "linux")]
        let binding = self.bind_root()?;
        let result = (|| -> Result<Vec<DirectSupersededPlanningRefusalRecord>, E> {
            if !has_direct_refusal_table(&self.db).map_err(launch)? {
                return Ok(Vec::new());
            }
            let sql = if work_id.is_some() {
                "SELECT schema_version,event_id,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_current_scope_state,observed_work_revision,reason_code,request_sha3_512,artifact_name,artifact_sha256,artifact_sha3_512,recorded_at,replay_count,conflict_count,last_observed_at FROM main.direct_planning_superseded_refusals WHERE work_id=? ORDER BY recorded_at DESC, event_id ASC"
            } else {
                "SELECT schema_version,event_id,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_current_scope_state,observed_work_revision,reason_code,request_sha3_512,artifact_name,artifact_sha256,artifact_sha3_512,recorded_at,replay_count,conflict_count,last_observed_at FROM main.direct_planning_superseded_refusals ORDER BY recorded_at DESC, event_id ASC"
            };
            let collect = |rows: &mut rusqlite::Rows<'_>| -> Result<Vec<DirectSupersededPlanningRefusalRecord>, A> {
                let mut out = Vec::new();
                while let Some(r) = rows.next()? {
                    let schema_version: i64 = r.get(0)?;
                    if schema_version != 1 {
                        return Err(A::Refused("planning-direct-refusal-schema-version"));
                    }
                    out.push(DirectSupersededPlanningRefusalRecord {
                        event_id: r.get(1)?,
                        work_id: r.get(2)?,
                        scope_id: r.get(3)?,
                        superseded_holder: r.get(4)?,
                        superseded_generation: r.get(5)?,
                        superseded_scope_revision: r.get(6)?,
                        observed_current_holder: r.get(7)?,
                        observed_current_generation: r.get(8)?,
                        observed_current_scope_revision: r.get(9)?,
                        observed_current_scope_state: r.get(10)?,
                        observed_work_revision: r.get(11)?,
                        reason_code: r.get(12)?,
                        request_sha3_512: r.get(13)?,
                        artifact_name: r.get(14)?,
                        artifact_sha256: r.get(15)?,
                        artifact_sha3_512: r.get(16)?,
                        recorded_at: r.get(17)?,
                        replay_count: r.get(18)?,
                        conflict_count: r.get(19)?,
                        last_observed_at: r.get(20)?,
                    });
                }
                Ok(out)
            };
            let rows = match work_id {
                Some(work) => crate::agent_launch::query(&self.db, sql, [work], collect),
                None => crate::agent_launch::query(&self.db, sql, [], collect),
            }
            .map_err(launch)?;
            Ok(rows)
        })();
        #[cfg(target_os = "linux")]
        {
            finished(result, binding.close())
        }
        #[cfg(not(target_os = "linux"))]
        {
            result
        }
    }

    /// List the append-only audit trail (`recorded`, `replay_refused`,
    /// `payload_conflict`) for one refused direct `planning.decide` `event_id`.
    ///
    /// Preconditions: `event_id` must satisfy `swarm_identity_contract::name`.
    /// Security & limits: read-only; returns structured audit metadata only.
    pub fn list_direct_planning_superseded_refusal_events(
        &self,
        event_id: &str,
    ) -> Result<Vec<DirectSupersededPlanningRefusalEvent>, E> {
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(E::Refused("planning-direct-refusal-event-invalid"));
        }
        #[cfg(target_os = "linux")]
        let binding = self.bind_root()?;
        let result = (|| -> Result<Vec<DirectSupersededPlanningRefusalEvent>, E> {
            if !has_direct_refusal_table(&self.db).map_err(launch)? {
                return Ok(Vec::new());
            }
            let rows = crate::agent_launch::query(
                &self.db,
                "SELECT seq,event_id,work_id,disposition,reason_code,request_sha3_512,observed_current_holder,observed_current_generation,observed_current_scope_revision,observed_at FROM main.direct_planning_superseded_refusal_events WHERE event_id=? ORDER BY seq ASC",
                [event_id],
                |rows| {
                    let mut out = Vec::new();
                    while let Some(r) = rows.next()? {
                        let disp_raw: String = r.get(3)?;
                        out.push(DirectSupersededPlanningRefusalEvent {
                            seq: r.get(0)?,
                            event_id: r.get(1)?,
                            work_id: r.get(2)?,
                            disposition: DirectSupersededPlanningRefusalDisposition::parse(
                                &disp_raw,
                            )?,
                            reason_code: r.get(4)?,
                            request_sha3_512: r.get(5)?,
                            observed_current_holder: r.get(6)?,
                            observed_current_generation: r.get(7)?,
                            observed_current_scope_revision: r.get(8)?,
                            observed_at: r.get(9)?,
                        });
                    }
                    Ok(out)
                },
            )
            .map_err(launch)?;
            Ok(rows)
        })();
        #[cfg(target_os = "linux")]
        {
            finished(result, binding.close())
        }
        #[cfg(not(target_os = "linux"))]
        {
            result
        }
    }

    /// Read a preserved direct `planning.decide` superseded-refusal artifact
    /// for the verified active scope holder only (`_LD 12`, A2/A3).
    ///
    /// Security boundary: enforces `(reader_holder, reader_generation) !=
    /// (superseded_holder, superseded_generation)` and live
    /// [`crate::late_decision_relay::observe_work_planning_fence`] BEFORE any
    /// disk read. Superseded holders, outsiders, expired leases, wrong
    /// revisions, paused/closed scopes, and tampered artifacts refuse with zero
    /// evidence bytes disclosed.
    pub fn read_direct_superseded_planning_refusal(
        &mut self,
        event_id: &str,
        reader_holder: &str,
        reader_generation: i64,
        reader_scope_revision: i64,
        at: &str,
    ) -> Result<DirectSupersededPlanningRefusalRead, E> {
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(E::Refused("planning-direct-refusal-event-invalid"));
        }
        if !crate::text::nonempty(reader_holder)
            || reader_generation <= 0
            || reader_scope_revision <= 0
        {
            return Err(E::Refused("planning-superseded-reader-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(at)
            .map_err(|e| caused("planning-superseded-clock-invalid", e))?;
        #[cfg(target_os = "linux")]
        let binding = self.bind_root()?;
        let result = (|| -> Result<DirectSupersededPlanningRefusalRead, E> {
            let stored = load_direct_refusal(&self.db, event_id)
                .map_err(launch)?
                .ok_or(E::Refused("planning-direct-refusal-not-found"))?;
            let rec = &stored.record;
            if reader_holder == rec.superseded_holder
                && reader_generation == rec.superseded_generation
            {
                return Err(E::Refused("stale_lease"));
            }
            let work = self.read_work(&rec.work_id)?;
            let fence_req = crate::PlanningRequest {
                schema_version: 1,
                scope: rec.scope_id.clone(),
                scope_revision: reader_scope_revision,
                holder: reader_holder.into(),
                generation: reader_generation,
                ..Default::default()
            };
            crate::late_decision_relay::observe_work_planning_fence(&work, &fence_req, at)
                .map_err(|e| match e {
                    crate::LateDecisionError::PlanningFenceRefused(inner) => launch(*inner),
                    other => caused(other.code(), other),
                })?;
            let cap = self
                .settings()?
                .values
                .planning_report_limit()
                .map_err(E::Settings)?;
            let evidence_bytes =
                read_verified_direct_artifact(&self.directory, &stored, cap).map_err(launch)?;
            let artifact = ExchangeArtifact {
                path: format!(".swarm/{}", rec.artifact_name),
                sha256: rec.artifact_sha256.clone(),
            };
            Ok(DirectSupersededPlanningRefusalRead {
                record: stored.record,
                artifact,
                evidence_bytes,
            })
        })();
        #[cfg(target_os = "linux")]
        {
            finished(result, binding.close())
        }
        #[cfg(not(target_os = "linux"))]
        {
            result
        }
    }

    /// Hand over a verified direct `planning.decide` superseded-refusal artifact
    /// into the owning scope's inbox as a single idempotent read-only `handoff`
    /// event for the active deputy WITHOUT closing the scope (`_LD 12`, A3).
    ///
    /// Security boundary: enforces live `observe_work_planning_fence` and
    /// active mission check inside the SQLite `IMMEDIATE` transaction BEFORE
    /// reading disk bytes; exact replay of `(handoff_event_id, same refusal)`
    /// returns the existing recorded `Work` without duplicating the inbox event;
    /// conflicting reuse refuses with `event_conflict`.
    #[cfg(target_os = "linux")]
    #[allow(clippy::too_many_arguments)]
    pub fn deliver_direct_superseded_refusal_handoff(
        &mut self,
        refusal_event_id: &str,
        handoff_event_id: &str,
        expected_revision: i64,
        holder: &str,
        generation: i64,
        scope_revision: i64,
        at: &str,
    ) -> Result<Work, E> {
        if !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        if !swarm_identity_contract::name(refusal_event_id.as_bytes()) {
            return Err(E::Refused("planning-direct-refusal-event-invalid"));
        }
        if !swarm_identity_contract::name(handoff_event_id.as_bytes()) {
            return Err(E::Refused("planning-superseded-handoff-event-invalid"));
        }
        if expected_revision <= 0
            || !crate::text::nonempty(holder)
            || generation <= 0
            || scope_revision <= 0
        {
            return Err(E::Refused("planning-superseded-handoff-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(at)
            .map_err(|e| caused("planning-superseded-clock-invalid", e))?;
        let binding = self.bind_root()?;
        let result = (|| {
            let reservation = self.directory.reserve(false, false).map_err(E::Storage)?;
            let inner = (|| {
                let directory = &self.directory;
                crate::agent_storage_retry::execute(
                    &mut self.db,
                    directory,
                    false,
                    |db, settings| {
                        crate::agent_execution_store::transaction(db, |tx| {
                            let stored_tx = load_direct_refusal(tx, refusal_event_id)?
                                .ok_or(A::Refused("planning-direct-refusal-not-found"))?;
                            let rec = &stored_tx.record;
                            if holder == rec.superseded_holder
                                && generation == rec.superseded_generation
                            {
                                return Err(A::Refused("stale_lease"));
                            }
                            let current = crate::read_recorded_work(tx, &rec.work_id)
                                .map_err(|e| A::caused("planning-direct-refusal-work", e))?;
                            let fence_req = crate::PlanningRequest {
                                schema_version: 1,
                                scope: rec.scope_id.clone(),
                                scope_revision,
                                holder: holder.into(),
                                generation,
                                ..Default::default()
                            };
                            crate::late_decision_relay::observe_work_planning_fence(
                                &current, &fence_req, at,
                            )
                            .map_err(|e| match e {
                                crate::LateDecisionError::PlanningFenceRefused(inner) => *inner,
                                other => A::caused(other.code(), other),
                            })?;
                            super::require_planning_mission_active(tx, &rec.work_id)
                                .map_err(|e| A::caused("planning-superseded-mission", e))?;
                            let cap = settings
                                .values
                                .planning_report_limit()
                                .map_err(|e| A::caused("planning-direct-refusal-policy", e))?;
                            let _ = read_verified_direct_artifact(directory, &stored_tx, cap)?;
                            let artifact_path = format!(".swarm/{}", rec.artifact_name);
                            let request_payload = serde_json::to_vec(&serde_json::json!({
                                "schema_version": 1,
                                "refusal_event_id": refusal_event_id,
                                "work_id": rec.work_id,
                                "scope_id": rec.scope_id,
                                "artifact_path": artifact_path,
                                "artifact_sha256": rec.artifact_sha256,
                                "artifact_sha3_512": rec.artifact_sha3_512,
                            }))
                            .map_err(|e| A::caused("planning-superseded-handoff-encoding", e))?;
                            if let Some(replayed) =
                                crate::recorded_command::reserve_recorded_command_on(
                                    tx,
                                    &rec.work_id,
                                    "planning.direct_superseded_handoff",
                                    handoff_event_id,
                                    &request_payload,
                                )
                                .map_err(|e| A::caused(e.code(), e))?
                            {
                                return Ok(replayed);
                            }
                            let mut candidate = current.clone();
                            let p = candidate
                                .planning
                                .as_deref_mut()
                                .ok_or(A::Refused("planning-not-enabled"))?;
                            let reference = ExchangeArtifact {
                                path: artifact_path,
                                sha256: rec.artifact_sha256.clone(),
                            };
                            let inbox = p.inbox.get_or_insert_with(Vec::new);
                            inbox
                                .try_reserve(1)
                                .map_err(|_| A::Refused("planning-direct-refusal-memory"))?;
                            inbox.push(crate::PlanningEvent {
                                id: handoff_event_id.into(),
                                scope: rec.scope_id.clone(),
                                kind: "handoff".into(),
                                message: format!(
                                    "Superseded direct planning.decide refusal evidence ({refusal_event_id}, reason {}) handed over for authorized deputy review; no closure applied.",
                                    rec.reason_code
                                ),
                                handoff: Some(Box::new(reference.clone())),
                                artifacts: Some(vec![reference]),
                                at: at.into(),
                                ..Default::default()
                            });
                            candidate.revision = current
                                .revision
                                .checked_add(1)
                                .ok_or(A::Refused("planning-direct-refusal-work-overflow"))?;
                            candidate.updated = at.into();
                            crate::validate_planning_state(&candidate)
                                .map_err(|e| A::caused("planning-direct-refusal-result-invalid", e))?;
                            let outcome = crate::stage_recorded_change(
                                tx,
                                crate::RecordedChange {
                                    work: &candidate,
                                    expected_revision,
                                    event: handoff_event_id,
                                    kind: "planning.direct_superseded_handoff",
                                    request: &request_payload,
                                },
                            )
                            .map_err(|e| A::caused(e.code(), e))?;
                            match outcome {
                                crate::RecordedChangeOutcome::Staged => Ok(candidate),
                                crate::RecordedChangeOutcome::Replayed(work) => Ok(*work),
                            }
                        })
                        .map_err(launch)
                    },
                )
            })();
            finished(inner, reservation.close().map_err(E::Storage))
        })();
        finished(result, binding.close())
    }

    /// Bridge a verified direct `planning.decide` superseded-refusal artifact
    /// into a [`crate::LateDecisionRelayStore`] using mandatory hybrid
    /// `Ed25519 + ML-DSA-65` signatures (`_LD 12`, A1/A2/A3/A4).
    ///
    /// Preconditions: `event_id` exists in `direct_planning_superseded_refusals`,
    /// its disk artifact passes full `SHA3-512` and schema verification under
    /// `planning_report_limit`, the superseded holder's fence is still refused on
    /// live `Work`, `relay_store.scope_mandate(work_id, scope_id)` has moved past
    /// `(superseded_holder, superseded_generation)`, and `proposal.envelope`
    /// matches `(work_id, scope_id, superseded_generation,
    /// superseded_scope_revision, artifact_sha3_512)`.
    /// Side effects: submits through a non-closing recipient guard (guaranteeing
    /// zero `BusinessRecipient::apply_scope_closure` invocation); never mutates
    /// `Work` in this `RootStore`.
    pub fn bridge_direct_superseded_planning_refusal_to_relay(
        &mut self,
        event_id: &str,
        relay_store: &mut crate::LateDecisionRelayStore,
        proposal: &crate::SignedDecisionProposal,
        evaluated_at: &str,
        registry: &crate::LocalIdentityRegistry,
        recipient: &mut dyn crate::BusinessRecipient,
    ) -> Result<crate::ProposalOutcome, E> {
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(E::Refused("planning-direct-refusal-event-invalid"));
        }
        swarm_wire_json::go_rfc3339::parse(evaluated_at)
            .map_err(|e| caused("planning-superseded-clock-invalid", e))?;
        #[cfg(target_os = "linux")]
        let binding = self.bind_root()?;
        let result = (|| -> Result<crate::ProposalOutcome, E> {
            let stored = load_direct_refusal(&self.db, event_id)
                .map_err(launch)?
                .ok_or(E::Refused("planning-direct-refusal-not-found"))?;
            let rec = &stored.record;
            let work = self.read_work(&rec.work_id)?;
            let superseded_fence_req = crate::PlanningRequest {
                schema_version: 1,
                scope: rec.scope_id.clone(),
                scope_revision: rec.superseded_scope_revision,
                holder: rec.superseded_holder.clone(),
                generation: rec.superseded_generation,
                ..Default::default()
            };
            if crate::late_decision_relay::observe_work_planning_fence(
                &work,
                &superseded_fence_req,
                evaluated_at,
            )
            .is_ok()
            {
                return Err(E::Refused("planning-superseded-fence-unexpectedly-valid"));
            }
            let env = &proposal.envelope;
            if env.work_id != rec.work_id
                || env.scope_id != rec.scope_id
                || env.generation != rec.superseded_generation
                || env.scope_revision != rec.superseded_scope_revision
                || env.evidence_digest != rec.artifact_sha3_512
            {
                return Err(E::Refused("planning-superseded-relay-proposal-mismatch"));
            }
            let relay_mandate = relay_store
                .scope_mandate(&rec.work_id, &rec.scope_id)
                .map_err(|e| caused(e.code(), e))?
                .ok_or(E::Refused("planning-superseded-relay-mandate-not-superseded"))?;
            if relay_mandate.state == crate::ScopeState::Open
                && relay_mandate.holder_principal_id == rec.superseded_holder
                && relay_mandate.generation == rec.superseded_generation
            {
                return Err(E::Refused("planning-superseded-relay-mandate-not-superseded"));
            }
            let cap = self
                .settings()?
                .values
                .planning_report_limit()
                .map_err(E::Settings)?;
            let evidence_bytes =
                read_verified_direct_artifact(&self.directory, &stored, cap).map_err(launch)?;
            struct NonClosingBridgeRecipient;
            impl crate::BusinessRecipient for NonClosingBridgeRecipient {
                fn apply_scope_closure(
                    &mut self,
                    _work_id: &str,
                    _scope_id: &str,
                    _proposal_id: &str,
                    _generation: i64,
                ) -> Result<(), String> {
                    Err("superseded-refusal-bridge-forbids-closure".into())
                }
            }
            let _ = recipient;
            let mut guard_recipient = NonClosingBridgeRecipient;
            let outcome = relay_store
                .submit_proposal(
                    proposal,
                    &evidence_bytes,
                    evaluated_at,
                    registry,
                    &mut guard_recipient,
                )
                .map_err(|e| caused(e.code(), e))?;
            if matches!(
                outcome,
                crate::ProposalOutcome::Accepted { .. }
                    | crate::ProposalOutcome::ReplayAccepted { .. }
            ) {
                return Err(E::Refused("planning-superseded-relay-unexpected-acceptance"));
            }
            Ok(outcome)
        })();
        #[cfg(target_os = "linux")]
        {
            finished(result, binding.close())
        }
        #[cfg(not(target_os = "linux"))]
        {
            result
        }
    }
}
