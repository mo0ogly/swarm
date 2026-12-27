//! Immutable observed refusal/failure feedback, including durable superseded-owner
//! refusal conservation (`SWARM-APEX-HAMADA-R1` Lot 2, A2/A3). A checksum is not authorship.
use super::Receipt;
use crate::{AgentLaunchError as A, ExchangeArtifact, Work};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

// Internal normalized representation for superseded-owner refusal records,
// keeping SQLite schema 37 (`recorded_command.rs`) and `EngineSettings` v57 untouched.
const SUPERSEDED_TABLE: &str = "CREATE TABLE native_planning_superseded_refusals(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),schema_version INTEGER NOT NULL CHECK(schema_version=1),work_id TEXT NOT NULL,scope_id TEXT NOT NULL,superseded_holder TEXT NOT NULL,superseded_generation INTEGER NOT NULL CHECK(superseded_generation>0),superseded_scope_revision INTEGER NOT NULL CHECK(superseded_scope_revision>0),observed_current_holder TEXT NOT NULL,observed_current_generation INTEGER NOT NULL CHECK(observed_current_generation>0),reason_code TEXT NOT NULL,original_receipt_sha256 TEXT NOT NULL,artifact_name TEXT NOT NULL,artifact_sha256 TEXT NOT NULL,evidence_sha3_512 TEXT NOT NULL,diagnostic_json BLOB NOT NULL,recorded_at TEXT NOT NULL)";

/// An observed rejection for the still-current owner and its complete `Work`
/// candidate, before any SQL publication.
/// Files can outlive a failed transaction as harmless, unreferenced evidence.
pub(super) struct Prepared {
    pub work: Work,
    pub event: String,
    pub name: String,
    pub body: Vec<u8>,
}

/// An observed late/superseded-owner refusal prepared WITHOUT mutating `Work`.
/// Persisted separately in `native_planning_superseded_refusals` and an immutable
/// `.swarm/planning-superseded-refusal-{sha256}.json` artifact bounded by
/// `planning_report_limit`.
pub(super) struct SupersededPrepared {
    pub record: SupersededPlanningRefusalRecord,
    pub body: Vec<u8>,
}

/// Typed preparation outcome separating current-owner feedback (`planning.rejected`
/// on `Work`), superseded-owner durable refusal (no `Work` mutation), and missing scope.
pub(super) enum PreparedFeedback {
    CurrentOwner(Prepared),
    SupersededOwner(SupersededPrepared),
    ScopeMissing,
}

/// Persisted metadata for a native planning refusal recorded after the scope's
/// holder or generation had already moved on (`SWARM-APEX-HAMADA-R1` A2/A3).
///
/// Stored outside `Work` / `events` so late proposals never mutate or close a
/// relayed scope while preserving one logical evidence artifact for authorized
/// deputy inspection and reconciliation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupersededPlanningRefusalRecord {
    /// Claim identifier of the refused late native planning run.
    pub claim_id: String,
    /// Work identifier owning the scope.
    pub work_id: String,
    /// Scope identifier whose mandate moved on before this run settled.
    pub scope_id: String,
    /// Superseded holder label recorded on the refused claim.
    pub superseded_holder: String,
    /// Superseded mandate generation recorded on the refused claim.
    pub superseded_generation: i64,
    /// Superseded scope revision recorded on the refused claim.
    pub superseded_scope_revision: i64,
    /// Current scope holder observed when the late refusal was recorded.
    pub observed_current_holder: String,
    /// Current scope generation observed when the late refusal was recorded.
    pub observed_current_generation: i64,
    /// Typed refusal code (e.g. `"stale_lease"` or `"revision_conflict"`).
    pub reason_code: String,
    /// SHA-256 hex digest of the original native planning receipt JSON body.
    pub original_receipt_sha256: String,
    /// Immutable private filename under `.swarm/` containing the refusal diagnostic.
    pub artifact_name: String,
    /// SHA-256 hex digest of the immutable artifact bytes.
    pub artifact_sha256: String,
    /// SHA3-512 hex digest of the immutable artifact bytes (`late_decision_relay::sha3_512_hex`).
    pub evidence_sha3_512: String,
    /// RFC 3339 timestamp when the superseded refusal was recorded.
    pub recorded_at: String,
}

/// Access-controlled read result returned by
/// [`super::RootStore::read_superseded_planning_refusal`] to the verified active
/// holder of the scope.
#[derive(Clone, Debug, PartialEq)]
pub struct SupersededPlanningRefusalRead {
    /// Persisted superseded-refusal metadata.
    pub record: SupersededPlanningRefusalRecord,
    /// Relative `.swarm/...` artifact reference with verified SHA-256 digest.
    pub artifact: ExchangeArtifact,
    /// Complete verified diagnostic JSON bytes read from disk under `planning_report_limit`.
    pub evidence_bytes: Vec<u8>,
}

/// Internal stored row pairing metadata with the immutable diagnostic JSON copy
/// used for tamper detection on reconciliation and deputy readback.
pub(super) struct StoredSupersededRefusal {
    pub record: SupersededPlanningRefusalRecord,
    pub diagnostic_json: Vec<u8>,
}

/// Declared operation inventory is untrusted; no failed-operation index is inferred.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Diagnostic {
    schema_version: i64,
    work_id: String,
    scope_id: String,
    claim_id: String,
    generation: i64,
    observed_revision: i64,
    reason_code: String,
    state_sha256: String,
    original_receipt_sha256: String,
    proposal: Option<String>,
    #[serde(default)]
    grant_attempted: Option<bool>,
    #[serde(default)]
    failure_causes: Option<Vec<crate::native_diagnostics::NativeGateCause>>,
    operation_inventory: Vec<(String, String)>,
    effect: String,
}

/// Immutable JSON artifact written for a superseded-owner native refusal.
/// Proposal text and operation inventory remain untrusted data.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SupersededDiagnostic {
    schema_version: i64,
    work_id: String,
    scope_id: String,
    claim_id: String,
    superseded_holder: String,
    superseded_generation: i64,
    superseded_scope_revision: i64,
    observed_current_holder: String,
    observed_current_generation: i64,
    observed_current_scope_revision: i64,
    observed_current_scope_state: String,
    observed_work_revision: i64,
    reason_code: String,
    original_receipt_sha256: String,
    proposal: Option<String>,
    #[serde(default)]
    grant_attempted: Option<bool>,
    #[serde(default)]
    failure_causes: Option<Vec<crate::native_diagnostics::NativeGateCause>>,
    operation_inventory: Vec<(String, String)>,
    effect: String,
    recorded_at: String,
}
/// Stable claim correlation, not an execution identity or an operator policy.
pub(super) fn event_id(claim: &str) -> String {
    format!(
        "planning-rejected-{}",
        crate::agent_launch_preflight::hash(claim.as_bytes())
    )
}
/// Copy the inventory from the already decoded proposal, preserving the codec's
/// optional/zero ID semantics. This describes supplied operations, never infers
/// which one failed. Allocation failure is typed; standard String cloning still
/// has Rust's process allocation behavior, not an aggregate memory guarantee.
pub(super) fn inventory(proposal: &crate::PlanningProposal) -> Result<Vec<(String, String)>, A> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(proposal.operations.len())
        .map_err(|e| A::caused("planning-rejection-allocation", e))?;
    for op in &proposal.operations {
        result.push((op.kind.clone(), op.id.clone()))
    }
    Ok(result)
}
/// Build feedback after a validated terminal disposition:
/// - Still-owned scope (`scope.generation == row.generation && scope.holder == row.holder`):
///   returns [`PreparedFeedback::CurrentOwner`] staging `planning.rejected` on `Work`.
/// - Superseded scope (`scope.generation != row.generation || scope.holder != row.holder`):
///   returns [`PreparedFeedback::SupersededOwner`] preserving the refused proposal
///   and diagnostic in a separate immutable artifact and auxiliary table WITHOUT
///   mutating or closing `Work` (`SWARM-APEX-HAMADA-R1` A2/A3).
/// - Absent scope: returns [`PreparedFeedback::ScopeMissing`].
///
/// State/schema/codec/overflow errors refuse without mutating Work. No task,
/// input acknowledgement, financial refund, automatic inference or acceptance
/// is performed. Diagnostic facts are native observations plus the complete
/// parsed proposal when available.
pub(super) fn prepare(
    work: &Work,
    receipt: &Receipt,
    inventory: Vec<(String, String)>,
    reason: &str,
    receipt_hash: &str,
    at: &str,
) -> Result<PreparedFeedback, A> {
    let row = &receipt.run;
    let proposal = receipt.proposal.as_deref();
    crate::validate_planning_state(work)
        .map_err(|e| A::caused("planning-rejection-state-invalid", e))?;
    let planning = work
        .planning
        .as_deref()
        .ok_or(A::Refused("planning-not-enabled"))?;
    let Some(scope) = planning
        .scopes
        .iter()
        .flatten()
        .find(|s| s.id == row.scope_id)
    else {
        return Ok(PreparedFeedback::ScopeMissing);
    };
    if scope.generation != row.generation || scope.holder != row.holder {
        let effect = if proposal.is_some() {
            "Entire late proposal refused after mandate transfer. No closure, task operation, input acknowledgement, or Work mutation applied. Evidence preserved separately for authorized current-scope inspection without replaying the decision."
        } else if receipt.exit_code.is_some() || receipt.signal.is_some() {
            "Late native call failed after actual reap following mandate transfer. No complete proposal is available and no Work mutation applied. Evidence preserved separately for authorized current-scope inspection."
        } else {
            "Late native call failed without a grant attempt following mandate transfer. No Work mutation applied. Evidence preserved separately for authorized current-scope inspection."
        };
        let diagnostic = SupersededDiagnostic {
            schema_version: 1,
            work_id: work.id.clone(),
            scope_id: row.scope_id.clone(),
            claim_id: row.claim_id.clone(),
            superseded_holder: row.holder.clone(),
            superseded_generation: row.generation,
            superseded_scope_revision: row.scope_revision,
            observed_current_holder: scope.holder.clone(),
            observed_current_generation: scope.generation,
            observed_current_scope_revision: scope.revision,
            observed_current_scope_state: scope.state.clone(),
            observed_work_revision: work.revision,
            reason_code: reason.into(),
            original_receipt_sha256: receipt_hash.into(),
            proposal: proposal.map(str::to_owned),
            grant_attempted: receipt.grant_attempted,
            failure_causes: receipt.failure_causes.clone(),
            operation_inventory: inventory,
            effect: effect.into(),
            recorded_at: at.into(),
        };
        let body = serde_json::to_vec(&diagnostic)
            .map_err(|e| A::caused("planning-rejection-encoding", e))?;
        let artifact_sha256 = crate::agent_launch_preflight::hash(&body);
        let evidence_sha3_512 = crate::late_decision_relay::sha3_512_hex(&body);
        let artifact_name = format!("planning-superseded-refusal-{artifact_sha256}.json");
        return Ok(PreparedFeedback::SupersededOwner(SupersededPrepared {
            record: SupersededPlanningRefusalRecord {
                claim_id: row.claim_id.clone(),
                work_id: work.id.clone(),
                scope_id: row.scope_id.clone(),
                superseded_holder: row.holder.clone(),
                superseded_generation: row.generation,
                superseded_scope_revision: row.scope_revision,
                observed_current_holder: scope.holder.clone(),
                observed_current_generation: scope.generation,
                reason_code: reason.into(),
                original_receipt_sha256: receipt_hash.into(),
                artifact_name,
                artifact_sha256,
                evidence_sha3_512,
                recorded_at: at.into(),
            },
            body,
        }));
    }
    let state = crate::planning_rejection_state(work, &row.scope_id)
        .map_err(|e| A::caused("planning-rejection-fingerprint", e))?;
    let key = serde_json::to_vec(&(&row.scope_id, reason, &inventory, &state))
        .map_err(|e| A::caused("planning-rejection-key-encoding", e))?;
    let key = crate::agent_launch_preflight::hash(&key);
    let escalation_key = if proposal.is_some() && !scope.parent.is_empty()
        && crate::planning_rejection::scope_authority_refusal(reason)
    {
        let key = serde_json::to_vec(&(&row.scope_id, reason, &state))
            .map_err(|e| A::caused("planning-escalation-key-encoding", e))?;
        Some(crate::agent_launch_preflight::hash(&key))
    } else {
        None
    };
    let escalation_key = escalation_key.filter(|key| !planning.inbox.iter().flatten().any(|event| {
        event.scope == crate::ROOT_ORCHESTRATOR_SCOPE
            && event.kind == crate::planning_rejection::SCOPE_ESCALATION_KIND
            && event.rejection_key == *key
    }));
    let effect = if proposal.is_some() {
        "Entire proposal refused. No task operation or input acknowledgement applied. Reassess the complete untrusted proposal; the actual failed operation index is not established by this receipt."
    } else if receipt.exit_code.is_some() || receipt.signal.is_some() {
        "Native call failed after actual reap. No complete proposal is available and no task operation or input acknowledgement applied. Raw provider stream is not captured by this diagnostic. Reassess within authority; no retry is granted."
    } else {
        "Native call failed without a grant attempt; provider execution was not admitted. No child termination status is established. No task operation or input acknowledgement applied. Raw stream is not captured and no retry is granted."
    };
    let diagnostic = Diagnostic {
        schema_version: 1,
        work_id: work.id.clone(),
        scope_id: row.scope_id.clone(),
        claim_id: row.claim_id.clone(),
        generation: row.generation,
        observed_revision: work.revision,
        reason_code: reason.into(),
        state_sha256: state.clone(),
        original_receipt_sha256: receipt_hash.into(),
        proposal: proposal.map(str::to_owned),
        grant_attempted: receipt.grant_attempted,
        failure_causes: receipt.failure_causes.clone(),
        operation_inventory: inventory,
        effect: effect.into(),
    };
    let body =
        serde_json::to_vec(&diagnostic).map_err(|e| A::caused("planning-rejection-encoding", e))?;
    let digest = crate::agent_launch_preflight::hash(&body);
    let name = format!("planning-rejection-{digest}.json");
    let event = event_id(&row.claim_id);
    let reference = crate::ExchangeArtifact {
        path: format!(".swarm/{name}"),
        sha256: digest,
    };
    let repeated = planning.inbox.iter().flatten().any(|e| {
        e.scope == row.scope_id && e.kind == "planning_rejected" && e.rejection_key == key
    });
    let mut candidate = work.clone();
    let p = candidate
        .planning
        .as_deref_mut()
        .ok_or(A::Refused("planning-not-enabled"))?;
    let scope = p
        .scopes
        .iter_mut()
        .flatten()
        .find(|s| s.id == row.scope_id)
        .ok_or(A::Refused("planning-scope-not-found"))?;
    scope.generation = scope
        .generation
        .checked_add(1)
        .ok_or(A::Refused("planning-rejection-generation-overflow"))?;
    scope.revision = scope
        .revision
        .checked_add(1)
        .ok_or(A::Refused("planning-rejection-revision-overflow"))?;
    scope.holder.clear();
    scope.lease_until.clear();
    scope.state = "ready".into();
    scope.rejection_wait = if repeated {
        Some(Box::new(crate::PlanningRejectionWait {
            event_id: event.clone(),
            state_sha256: state,
        }))
    } else {
        None
    };
    let inbox = p.inbox.get_or_insert_with(Vec::new);
    inbox
        .try_reserve(1 + usize::from(escalation_key.is_some()))
        .map_err(|e| A::caused("planning-rejection-allocation", e))?;
    let message = if proposal.is_some() {
        format!("Native proposal refused ({reason}). Complete untrusted proposal and observed diagnostic attached; reassess within authority.")
    } else {
        format!("Native call failed ({reason}). No complete proposal is available in this receipt. Observed diagnostic attached; reassess within authority.")
    };
    inbox.push(crate::PlanningEvent {
        id: event.clone(),
        scope: row.scope_id.clone(),
        kind: "planning_rejected".into(),
        rejection_key: key,
        message,
        handoff: Some(Box::new(reference.clone())),
        artifacts: Some(vec![reference]),
        at: at.into(),
        ..Default::default()
    });
    if let Some(rejection_key) = escalation_key {
        let root = p.scopes.iter_mut().flatten()
            .find(|s| s.id == crate::ROOT_ORCHESTRATOR_SCOPE && s.state != "closed")
            .ok_or(A::Refused("planning-escalation-root-unavailable"))?;
        root.state = "ready".into();
        inbox.push(crate::PlanningEvent {
            id: format!("{}{event}", crate::planning_rejection::SCOPE_ESCALATION_PREFIX),
            scope: root.id.clone(),
            kind: crate::planning_rejection::SCOPE_ESCALATION_KIND.into(),
            rejection_key,
            message: format!("Scope {} requires root arbitration ({reason}). Review the scope boundary and acknowledge this input so the child can reassess under its existing mandate.", row.scope_id),
            at: at.into(),
            ..Default::default()
        });
    }
    candidate.revision = work
        .revision
        .checked_add(1)
        .ok_or(A::Refused("planning-rejection-work-overflow"))?;
    candidate.updated = at.into();
    crate::validate_planning_state(&candidate)
        .map_err(|e| A::caused("planning-rejection-result-invalid", e))?;
    Ok(PreparedFeedback::CurrentOwner(Prepared {
        work: candidate,
        event,
        name,
        body,
    }))
}

/// Publish exact private bytes without replacement, under the saved report cap.
/// Existing identical bytes are re-synchronized; differences and publication,
/// read/close/fsync failures refuse. A racing new name is not silently retried.
/// The length equality guard is representation integrity, not a second policy.
fn publish_bytes(
    directory: &crate::local_storage::LocalDirectory,
    name: &str,
    body: &[u8],
    cap: Option<usize>,
) -> Result<(), A> {
    if cap.is_some_and(|n| body.len() > n) {
        return Err(A::Refused("planning-rejection-report-limit"));
    }
    if directory
        .names()
        .map_err(|e| A::caused("planning-rejection-storage", e))?
        .iter()
        .any(|n| n.as_slice() == name.as_bytes())
    {
        let old = directory
            .read_capped(name, Some(body.len()))
            .map_err(|e| A::caused("planning-rejection-read", e))?;
        if old != body {
            return Err(A::Refused("planning-rejection-artifact-conflict"));
        }
        directory
            .synchronize_existing(name)
            .map_err(|e| A::caused("planning-rejection-sync", e))
    } else {
        directory
            .publish_new_with_fault(
                name,
                body,
                crate::local_storage::AtomicStorageFault::None,
            )
            .map_err(|e| A::caused("planning-rejection-publish", e))
    }
}

/// Publish a current-owner rejection diagnostic artifact under the saved report cap.
pub(super) fn publish(
    directory: &crate::local_storage::LocalDirectory,
    value: &Prepared,
    cap: Option<usize>,
) -> Result<(), A> {
    publish_bytes(directory, &value.name, &value.body, cap)
}

/// Publish a superseded-owner refusal diagnostic artifact under the saved report cap.
pub(super) fn publish_superseded(
    directory: &crate::local_storage::LocalDirectory,
    value: &SupersededPrepared,
    cap: Option<usize>,
) -> Result<(), A> {
    publish_bytes(directory, &value.record.artifact_name, &value.body, cap)
}

/// Validate the exact optional auxiliary schema without writes. Reserved-name
/// collisions, unexpected DDL/index/trigger and query/finalize failures propagate.
fn superseded_schema(db: &Connection) -> Result<bool, A> {
    super::super::mission_supervision_store::auxiliary_schema(
        db,
        "native_planning_superseded_refusals",
        SUPERSEDED_TABLE,
        "planning-superseded-schema-invalid",
    )
    .map_err(|e| A::caused("planning-superseded-schema", e))
}

/// Stage one durable superseded-owner refusal record inside the caller's active
/// SQLite transaction alongside `Phase::Refused` and usage recording.
///
/// Preconditions: caller holds an active SQLite transaction (`!db.is_autocommit()`)
/// and has already published the immutable artifact under `planning_report_limit`.
/// Side effects: creates `native_planning_superseded_refusals` if absent and
/// inserts one row keyed by `claim_id`, verifying exact readback. Never mutates `Work`.
pub(super) fn stage_superseded(db: &Connection, value: &SupersededPrepared) -> Result<(), A> {
    if db.is_autocommit() {
        return Err(A::Refused("planning-superseded-transaction-required"));
    }
    if !superseded_schema(db)? {
        db.execute_batch(SUPERSEDED_TABLE)?;
    }
    let rec = &value.record;
    let changed = super::super::mission_supervision_store::execute(
        db,
        "INSERT INTO native_planning_superseded_refusals VALUES(?,1,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            rec.claim_id,
            rec.work_id,
            rec.scope_id,
            rec.superseded_holder,
            rec.superseded_generation,
            rec.superseded_scope_revision,
            rec.observed_current_holder,
            rec.observed_current_generation,
            rec.reason_code,
            rec.original_receipt_sha256,
            rec.artifact_name,
            rec.artifact_sha256,
            rec.evidence_sha3_512,
            value.body,
            rec.recorded_at,
        ],
    )
    .map_err(|e| A::caused("planning-superseded-insert", e))?;
    if changed != 1 {
        return Err(A::Refused("planning-superseded-not-recorded"));
    }
    let loaded = load_superseded(db, &rec.claim_id)?
        .ok_or(A::Refused("planning-superseded-not-recorded"))?;
    if loaded.record != *rec || loaded.diagnostic_json != value.body {
        return Err(A::Refused("planning-superseded-not-recorded"));
    }
    Ok(())
}

/// List persisted superseded-owner refusal metadata rows (read-only), optionally
/// filtered by `work_id`.
///
/// Never selects `diagnostic_json` or reads disk evidence artifacts, so metadata
/// listing never discloses evidence content prior to `observe_work_planning_fence`.
/// Returns an empty vector only when `native_planning_superseded_refusals` does
/// not exist yet or contains no matching rows; schema/version/SQL errors refuse.
pub(super) fn list_superseded(
    db: &Connection,
    work_id: Option<&str>,
) -> Result<Vec<SupersededPlanningRefusalRecord>, A> {
    if !superseded_schema(db)? {
        return Ok(Vec::new());
    }
    let map_row = |r: &rusqlite::Row<'_>| -> Result<SupersededPlanningRefusalRecord, rusqlite::Error> {
        let schema_version: i64 = r.get(0)?;
        if schema_version != 1 {
            return Err(rusqlite::Error::InvalidColumnType(
                0,
                "schema_version".into(),
                rusqlite::types::Type::Integer,
            ));
        }
        Ok(SupersededPlanningRefusalRecord {
            claim_id: r.get(1)?,
            work_id: r.get(2)?,
            scope_id: r.get(3)?,
            superseded_holder: r.get(4)?,
            superseded_generation: r.get(5)?,
            superseded_scope_revision: r.get(6)?,
            observed_current_holder: r.get(7)?,
            observed_current_generation: r.get(8)?,
            reason_code: r.get(9)?,
            original_receipt_sha256: r.get(10)?,
            artifact_name: r.get(11)?,
            artifact_sha256: r.get(12)?,
            evidence_sha3_512: r.get(13)?,
            recorded_at: r.get(14)?,
        })
    };
    let collect = |rows: &mut rusqlite::Rows<'_>| -> Result<Vec<SupersededPlanningRefusalRecord>, A> {
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let schema_version: i64 = r.get(0)?;
            if schema_version != 1 {
                return Err(A::Refused("planning-superseded-schema-version"));
            }
            out.push(map_row(r)?);
        }
        Ok(out)
    };
    match work_id {
        Some(work) => crate::agent_launch::query(
            db,
            "SELECT schema_version,claim_id,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,reason_code,original_receipt_sha256,artifact_name,artifact_sha256,evidence_sha3_512,recorded_at FROM native_planning_superseded_refusals WHERE work_id=? ORDER BY recorded_at DESC, claim_id ASC",
            [work],
            collect,
        ),
        None => crate::agent_launch::query(
            db,
            "SELECT schema_version,claim_id,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,reason_code,original_receipt_sha256,artifact_name,artifact_sha256,evidence_sha3_512,recorded_at FROM native_planning_superseded_refusals ORDER BY recorded_at DESC, claim_id ASC",
            [],
            collect,
        ),
    }
}

/// Load a persisted superseded-owner refusal record by `claim_id` (read-only).
///
/// Returns `Ok(None)` when the auxiliary table does not yet exist or `claim_id`
/// is absent; corrupted schemas or invalid stored versions refuse explicitly.
pub(super) fn load_superseded(
    db: &Connection,
    claim_id: &str,
) -> Result<Option<StoredSupersededRefusal>, A> {
    if !superseded_schema(db)? {
        return Ok(None);
    }
    let row: Option<(
        i64,
        String,
        String,
        String,
        i64,
        i64,
        String,
        i64,
        String,
        String,
        String,
        String,
        String,
        Vec<u8>,
        String,
    )> = crate::agent_launch::query(
        db,
        "SELECT schema_version,work_id,scope_id,superseded_holder,superseded_generation,superseded_scope_revision,observed_current_holder,observed_current_generation,reason_code,original_receipt_sha256,artifact_name,artifact_sha256,evidence_sha3_512,diagnostic_json,recorded_at FROM native_planning_superseded_refusals WHERE claim_id=?",
        [claim_id],
        |rows| {
            rows.next()?
                .map(|r| {
                    Ok::<_, rusqlite::Error>((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                        r.get(11)?,
                        r.get(12)?,
                        r.get(13)?,
                        r.get(14)?,
                    ))
                })
                .transpose()
                .map_err(A::from)
        },
    )?;
    row.map(
        |(
            schema_version,
            work_id,
            scope_id,
            superseded_holder,
            superseded_generation,
            superseded_scope_revision,
            observed_current_holder,
            observed_current_generation,
            reason_code,
            original_receipt_sha256,
            artifact_name,
            artifact_sha256,
            evidence_sha3_512,
            diagnostic_json,
            recorded_at,
        )| {
            if schema_version != 1 {
                return Err(A::Refused("planning-superseded-schema-version"));
            }
            Ok(StoredSupersededRefusal {
                record: SupersededPlanningRefusalRecord {
                    claim_id: claim_id.into(),
                    work_id,
                    scope_id,
                    superseded_holder,
                    superseded_generation,
                    superseded_scope_revision,
                    observed_current_holder,
                    observed_current_generation,
                    reason_code,
                    original_receipt_sha256,
                    artifact_name,
                    artifact_sha256,
                    evidence_sha3_512,
                    recorded_at,
                },
                diagnostic_json,
            })
        },
    )
    .transpose()
}

/// Validate the persisted `SupersededDiagnostic` JSON payload against all
/// structured columns of `stored.record` (`schema_version == 1`, non-empty
/// without NUL bytes, `deny_unknown_fields`, and full metadata cross-check).
///
/// Errors: `planning-rejection-record-invalid` on empty/NUL/malformed JSON;
/// `planning-rejection-record-conflict` on any schema or field divergence.
fn validate_superseded_diagnostic(stored: &StoredSupersededRefusal) -> Result<SupersededDiagnostic, A> {
    if stored.diagnostic_json.is_empty() || stored.diagnostic_json.contains(&0) {
        return Err(A::Refused("planning-rejection-record-invalid"));
    }
    let value: SupersededDiagnostic = serde_json::from_slice(&stored.diagnostic_json)
        .map_err(|e| A::caused("planning-rejection-record-invalid", e))?;
    let rec = &stored.record;
    if value.schema_version != 1
        || value.work_id != rec.work_id
        || value.scope_id != rec.scope_id
        || value.claim_id != rec.claim_id
        || value.superseded_holder != rec.superseded_holder
        || value.superseded_generation != rec.superseded_generation
        || value.superseded_scope_revision != rec.superseded_scope_revision
        || value.observed_current_holder != rec.observed_current_holder
        || value.observed_current_generation != rec.observed_current_generation
        || value.original_receipt_sha256 != rec.original_receipt_sha256
        || value.reason_code != rec.reason_code
        || value.recorded_at != rec.recorded_at
    {
        return Err(A::Refused("planning-rejection-record-conflict"));
    }
    Ok(value)
}

/// Read and verify the immutable superseded-refusal artifact on disk against its
/// persisted SQLite record.
///
/// Checks:
/// - `SupersededDiagnostic` schema (`schema_version == 1`, `deny_unknown_fields`,
///   non-empty, no NUL bytes) and equality of all 11 structured metadata fields
///   against `stored.record`;
/// - `artifact_name`, `artifact_sha256`, and `evidence_sha3_512` derived from
///   `stored.diagnostic_json`;
/// - capped disk read under `cap` (`planning_report_limit`) via `LocalDirectory`
///   and exact byte equality with `stored.diagnostic_json`.
///
/// Errors: `planning-rejection-record-invalid`,
/// `planning-rejection-record-conflict`, `planning-rejection-read`,
/// `planning-rejection-artifact-conflict`.
pub(super) fn read_verified_superseded_artifact(
    directory: &crate::local_storage::LocalDirectory,
    stored: &StoredSupersededRefusal,
    cap: Option<usize>,
) -> Result<Vec<u8>, A> {
    let _ = validate_superseded_diagnostic(stored)?;
    let rec = &stored.record;
    let expected_sha256 = crate::agent_launch_preflight::hash(&stored.diagnostic_json);
    let expected_name = format!("planning-superseded-refusal-{expected_sha256}.json");
    let expected_sha3 = crate::late_decision_relay::sha3_512_hex(&stored.diagnostic_json);
    if rec.artifact_name != expected_name
        || rec.artifact_sha256 != expected_sha256
        || rec.evidence_sha3_512 != expected_sha3
    {
        return Err(A::Refused("planning-rejection-record-conflict"));
    }
    let file = directory
        .read_capped(&rec.artifact_name, cap)
        .map_err(|e| A::caused("planning-rejection-read", e))?;
    if file != stored.diagnostic_json {
        return Err(A::Refused("planning-rejection-artifact-conflict"));
    }
    Ok(file)
}

/// Verify a terminal refusal/failure handoff against its original receipt.
/// Supports both:
/// - current-owner refusals staged as `events(kind='planning.rejected')`, and
/// - superseded-owner refusals staged in `native_planning_superseded_refusals`
///   without mutating `Work` (`SWARM-APEX-HAMADA-R1` A2/A3).
///
/// Legacy terminal-only receipts present in neither store still refuse explicitly
/// with `planning-rejection-feedback-missing`. Simultaneous presence in both
/// stores or any byte/digest/field divergence refuses with conflict.
pub(super) fn verify(
    db: &rusqlite::Connection,
    directory: &crate::local_storage::LocalDirectory,
    receipt: &Receipt,
    hash: &str,
    reason: &str,
    cap: Option<usize>,
) -> Result<(), A> {
    let event_raw = crate::agent_launch::query(
        db,
        "SELECT request FROM events WHERE id=? AND work_id=? AND kind='planning.rejected'",
        rusqlite::params![event_id(&receipt.run.claim_id), receipt.run.work_id],
        |rows| Ok(rows.next()?.map(|r| r.get::<_, Vec<u8>>(0)).transpose()?),
    )?;
    let superseded = load_superseded(db, &receipt.run.claim_id)?;

    match (event_raw, superseded) {
        (Some(_), Some(_)) => Err(A::Refused("planning-rejection-record-conflict")),
        (Some(raw), None) => {
            let value: Diagnostic = serde_json::from_slice(&raw)
                .map_err(|e| A::caused("planning-rejection-record-invalid", e))?;
            if value.schema_version != 1
                || value.work_id != receipt.run.work_id
                || value.scope_id != receipt.run.scope_id
                || value.claim_id != receipt.run.claim_id
                || value.generation != receipt.run.generation
                || value.original_receipt_sha256 != hash
                || value.reason_code != reason
                || value.proposal.as_deref() != receipt.proposal.as_deref()
                || value.grant_attempted != receipt.grant_attempted
                || value.failure_causes != receipt.failure_causes
            {
                return Err(A::Refused("planning-rejection-record-conflict"));
            }
            let name = format!(
                "planning-rejection-{}.json",
                crate::agent_launch_preflight::hash(&raw)
            );
            let file = directory
                .read_capped(&name, cap)
                .map_err(|e| A::caused("planning-rejection-read", e))?;
            if file != raw {
                return Err(A::Refused("planning-rejection-artifact-conflict"));
            }
            Ok(())
        }
        (None, Some(stored)) => {
            let value = validate_superseded_diagnostic(&stored)?;
            let rec = &stored.record;
            if rec.work_id != receipt.run.work_id
                || rec.scope_id != receipt.run.scope_id
                || rec.claim_id != receipt.run.claim_id
                || rec.superseded_holder != receipt.run.holder
                || rec.superseded_generation != receipt.run.generation
                || rec.superseded_scope_revision != receipt.run.scope_revision
                || rec.original_receipt_sha256 != hash
                || rec.reason_code != reason
                || value.proposal.as_deref() != receipt.proposal.as_deref()
                || value.grant_attempted != receipt.grant_attempted
                || value.failure_causes != receipt.failure_causes
            {
                return Err(A::Refused("planning-rejection-record-conflict"));
            }
            let _ = read_verified_superseded_artifact(directory, &stored, cap)?;
            Ok(())
        }
        (None, None) => Err(A::Refused("planning-rejection-feedback-missing")),
    }
}
