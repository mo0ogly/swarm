//! Native task-control preview, protected execution and original-receipt recovery.
//! A preview is no process permit; successful controls and explicit retirement
//! establish neither authenticated human/provider identity nor task acceptance.
mod gate;
mod journal;
mod process;
mod publication;
mod managed_receipt;
mod managed_execution;
mod input_inventory;
mod review_refresh;
pub use review_refresh::ReviewRefreshOutcome;
mod observation;
use observation::{observe_submission, Observation, RepositoryPurpose};
mod candidate_preparation;
pub use candidate_preparation::TaskValidationCandidate;
mod retirement;
mod reconstruction;
mod review_candidate;
pub(super) use review_candidate::{acquire as acquire_review_candidate, acquire_inspection as acquire_review_inspection, acquire_using as acquire_claimed_review_candidate, acquire_final as acquire_publication_candidate, ReviewCandidate};
mod review_evidence;
pub(super) use review_evidence::{published_managed_candidate, recorded_managed_candidate, recorded_evidence, recorded_evidence_for_review_result, recorded_evidence_for_prior_review, ReceiptTiming};
pub use review_evidence::NativeValidationEvidence;
mod runtime;
mod mission_authority;
mod source_authority;
mod source_policy;
mod source_origin;
mod store;
use super::{finished, RootStore, RootStoreError};
use crate::{
    agent_launch::query,
    model_wire::{Fields, Kind},
    AgentLaunchError as E,
};
pub use runtime::TaskValidationOutcome;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, os::unix::fs::MetadataExt, path::Path};

/// Native request names an existing task and optimistic revision. Version 2
/// selects a read-only control over declared candidate inputs. It cannot
/// supply commands, a producer, an actor or an automatic mission origin.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Request {
    pub(super) schema_version: i64,
    pub(super) event_id: String,
    pub(super) expected_revision: i64,
    pub(super) task_id: String,
}
/// Decode the strict v1 envelope used by review, retirement and other consumers.
/// A version for focused controls does not apply to these operations.
pub(super) fn decode(raw: &[u8]) -> Result<Request, E> {
    decode_versions(raw, &[1])
}

/// Decode ordinary (v1) and focused managed (v2) control requests. Only control
/// preview, execution and reconciliation use this format. Decoding grants no
/// authority or permit. The consumer verifies managed custody, or replay
/// against the recorded request fingerprint, before applying any effect.
fn decode_validation(raw: &[u8]) -> Result<Request, E> {
    decode_versions(raw, &[1, 2])
}

/// Enforce the caller's protocol versions and strict request shape before IO.
fn decode_versions(raw: &[u8], versions: &[i64]) -> Result<Request, E> {
    const FIELDS: Fields = &[
        ("schema_version", Kind::Int64),
        ("event_id", Kind::String),
        ("expected_revision", Kind::Int64),
        ("task_id", Kind::String),
    ];
    let r: Request = crate::work::decode_mode(raw, FIELDS, true)
        .map_err(|e| E::caused("task-validation-request-invalid", e))?;
    if !versions.contains(&r.schema_version)
        || r.expected_revision < 1
        || [&r.event_id, &r.task_id]
            .iter()
            .any(|v| !swarm_identity_contract::name(v.as_bytes()))
    {
        return Err(E::Refused("task-validation-request-invalid"));
    }
    Ok(r)
}
/// Current local observations under one SQL snapshot and saved settings lock.
/// Hashes bind data, not authenticated identity, confinement or future authority.
/// Commands and private producer context are deliberately absent from this DTO.
#[derive(Serialize)]
pub struct TaskValidationPreview {
    pub schema_version: i64,
    pub work_id: String,
    pub work_revision: i64,
    pub task_id: String,
    pub producer_agent_id: String,
    pub attempt_id: String,
    pub settings_revision: crate::SettingCount,
    /// Stored authority source, not proof of a human identity or consent.
    pub authority_mode: &'static str,
    /// Absent for an ordinary task; no planning epoch is fabricated.
    pub scope_generation: Option<crate::SettingCount>,
    pub execution_policy_generation: crate::SettingCount,
    pub authority_event: Option<String>,
    pub authority_revision: Option<crate::SettingCount>,
    pub policy_mode: String,
    pub control_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_candidate_inputs: Option<usize>,
    pub source_sha256: String,
    pub artifacts: BTreeMap<String, String>,
    pub execution_authorized: bool,
    pub task_accepted: bool,
}
/// Private current preparation; saved settings and normalized commands remain
/// coupled to the source observation. No public DTO can supply this executor
/// input or turn its preview into permission. The private gate must recheck it.
struct Prepared {
    preview: TaskValidationPreview,
    policy: crate::ValidationPolicy,
    settings: crate::EngineSettingsDocument,
    original_policy: crate::ValidationPolicy,
    producer_delivery_version: i64,
    managed: Option<managed_execution::Captured>,
}
impl Prepared {
    /// Ordered transport IDs and original normalized control contracts. Managed
    /// cohorts preserve per-task names; no aggregate policy is constructed.
    fn controls(&self) -> Result<Vec<(&str, &crate::ValidationControl)>, E> {
        let controls: Vec<_> = match &self.managed {
            Some(data) => data.candidate.control_plan.as_ref()
                .ok_or(E::Refused("task-validation-managed-plan-required"))?.slots.iter()
                .map(|s| (s.transport_id.as_str(), &s.control)).collect(),
            None => self.policy.controls.as_ref().ok_or(E::Refused("task-validation-controls-required"))?
                .iter().map(|c| (c.id.as_str(), c)).collect(),
        };
        if controls.is_empty() { return Err(E::Refused("task-validation-controls-required")); }
        Ok(controls)
    }
    /// Resolve one checked global ordinal and transport ID without renaming the
    /// original control/result. Negative, missing or changed coordinates refuse.
    fn control(&self, ordinal: i64, transport: &str) -> Result<&crate::ValidationControl, E> {
        let i = usize::try_from(ordinal).map_err(|e| E::caused("task-validation-slot-index", e))?;
        let values = self.controls()?;
        values.get(i).filter(|(id, _)| *id == transport).map(|(_, c)| *c)
            .ok_or(E::Refused("task-validation-control-source-changed"))
    }
    /// Bind the actual complete managed candidate/plan or ordinary policy into
    /// the existing origin domain; no permission or row is created here.
    fn origin(&self, id: &str) -> Result<source_origin::Origin, E> {
        match &self.managed {
            Some(data) => source_origin::Origin::new(id, &self.preview.source_sha256,
                data.candidate.control_plan.as_ref().ok_or(E::Refused("task-validation-managed-plan-required"))?,
                Some(&data.candidate.binding_digest()?)),
            None => source_origin::Origin::new(id, &self.preview.source_sha256, &self.policy, None),
        }
    }
}
/// Reuse authoritative source preparation inside the caller's settings/SQL
/// snapshot. The decoded opaque request cannot supply commands or identity.
/// Reads current files/policies/producer; creates no row, grant or future lease.
pub(super) fn prepare_preview(db: &rusqlite::Connection, root: &Path, settings: &crate::EngineSettingsDocument, work: &str, request: &Request) -> Result<TaskValidationPreview, E> {
    prepare(db, root, settings, work, request).map(|p| p.preview)
}
/// Private helper dispatch; requires the actual Unix channel, registered child
/// and committed permission. It cannot execute from a JSON identity assertion.
/// Typed errors and close failures remain nonzero; no task is accepted.
pub fn execute_validation_gate(
    root: &Path,
    id: &str,
) -> Result<std::convert::Infallible, RootStoreError> {
    process::execute_gate(root, id)
}
/// Exclude a live or unresolved validator from conflicting acceptance, gate or
/// new worker admission. Caller owns the same authoritative mutation transaction;
/// no owner expiry/absence is interpreted as release and SQL causes survive.
pub(crate) fn require_validation_idle(
    db: &rusqlite::Connection,
    work: &str,
    task: &str,
) -> Result<(), E> {
    if store::active(db, work, task)?.is_some() {
        return Err(E::Refused("task-validation-controller-active"));
    }
    Ok(())
}
/// Hash canonical complete data with fallible encoding. The digest carries no
/// secret bytes, permission, actor authenticity or filesystem lease.
fn digest(v: &impl Serialize) -> Result<String, E> {
    let raw = crate::encode_model(v).map_err(|e| E::caused("task-validation-source-encode", e))?;
    Ok(crate::provider_configuration::configuration_digest(&raw))
}
/// Require the latest canonical submission; historical absence remains the
/// original refusal. Optional discovery shares all validation and typed causes.
pub(super) fn submission(db:&rusqlite::Connection,work:&crate::Work,task:&str)->Result<crate::TaskReportRequest,E>{
    latest_submission(db,work,task)?.ok_or(E::Refused("task-validation-submission-required"))
}
/// Add first declared controls to an idle managed human-mode submission.
/// Caller holds the Work writer and checks job/worker ownership. Verify the
/// current producer and saved report before replacing only validation_policy.
/// Receipt/Git provenance is checked again at candidate preparation. Refusals
/// leave the task intact; this creates neither a review nor an acceptance.
pub(crate) fn attach_managed_submission_controls(
    db: &rusqlite::Connection,
    root: &Path,
    work: &mut crate::Work,
    request: &crate::Request,
    settings: &crate::EngineSettingsDocument,
    authorized_at: String,
    actor: String,
) -> Result<(), E> {
    let planning = work.planning.as_ref()
        .filter(|planning| planning.repository.is_some())
        .ok_or(E::Refused("managed-submission-controls-repository-required"))?;
    super::require_planning_mission_active(db, &work.id)
        .map_err(|error| E::caused("task-validation-mission-inactive", error))?;
    if planning.paused || !planning.failure.is_empty() {
        return Err(E::Refused("managed-submission-controls-planning-inactive"));
    }
    if crate::text::trim_space(&actor).is_empty() || crate::text::trim_space(&authorized_at).is_empty() {
        return Err(E::Refused("task-validation-policy-unauthorized"));
    }
    let mut matches = work.tasks.iter().flatten().enumerate().filter(|(_, task)| task.id == request.id);
    let (index, task) = matches.next().ok_or(E::Refused("managed-submission-controls-task-missing"))?;
    if matches.next().is_some() || task.status != "submitted" || task.plan_role != "worker"
        || task.planning_retry || task.independent_review.is_some()
        || task.automatic_validation.is_some() || task.gate.is_some()
        || task.manual_override.is_some() || task.revalidation.is_some()
        || task.corrective_recovery.is_some() || task.recovered_result.is_some()
        || task.review_coordination.is_some() || task.batch_review_resume.is_some()
    {
        return Err(E::Refused("managed-submission-controls-state-invalid"));
    }
    if !planning.scopes.iter().flatten().any(|scope|
        scope.id == task.scope_id && scope.state != "closed" && scope.holder.is_empty())
    {
        return Err(E::Refused("managed-submission-controls-scope-unavailable"));
    }
    task.validation_policy.as_ref()
        .filter(|policy| policy.mode == "human" && policy.controls.as_ref().is_none_or(Vec::is_empty)
            && !policy.actor.is_empty() && !policy.authorized_at.is_empty())
        .ok_or(E::Refused("managed-submission-controls-first-human-policy-required"))?;
    if request.expected_contract != crate::task_review_contract(task)
        .map_err(|error| E::caused("managed-submission-controls-contract", error))?
    {
        return Err(E::Refused("contract-digest-stale"));
    }
    if crate::text::trim_space(&request.contract_revision_reason).len() < 16
        || request.contract_revision_reason.len() > 2000 {
        return Err(E::Refused("contract-reason-invalid"));
    }
    let supplied = request.validation_policy.as_ref()
        .filter(|policy| policy.mode == "human" && policy.controls.as_ref().is_some_and(|v| !v.is_empty()))
        .ok_or(E::Refused("managed-submission-controls-first-human-policy-required"))?;
    let limits = settings.values.mutation_limits().map_err(|e| E::caused(e.reason(), e))?;
    let mut policy = crate::normalize_validation_policy(supplied.clone(), &limits.policy)
        .map_err(|e| E::caused(e.reason(), e))?;
    crate::validation_policy_covers_task(&policy, task).map_err(|e| E::caused(e.reason(), e))?;
    let submitted = submission(db, work, &task.id)?;
    crate::task_report::completed_producer(db, &work.id, task, &submitted.agent_id)?;
    let context = settings.values.context_policy_limits().map_err(|e| E::caused(e.reason(), e))?;
    let report = crate::read_review_delivery(root, &submitted.report_path, &context)
        .map_err(|e| E::caused("task-validation-report", e))?;
    if report.trim().is_empty() || crate::provider_configuration::configuration_digest(report.as_bytes()) != submitted.report_sha256 {
        return Err(E::Refused("task-validation-report-changed"));
    }
    policy.authorized_at = authorized_at;
    policy.actor = actor;
    work.tasks.as_mut().ok_or(E::Refused("managed-submission-controls-task-missing"))?[index].validation_policy = Some(Box::new(policy));
    Ok(())
}

/// Reopen the controls of a managed submission whose recorded controls failed.
///
/// Purpose: a managed worker task can be blocked with
/// `controls-failed-or-incomplete` while its attempt completed and its report
/// stands. No other operation clears that recorded validation: a planner
/// `retry` requires a failed attempt and would redo the whole production. The
/// operator decides instead that the same submission is controlled again.
///
/// Inputs: the caller's Work writer transaction and candidate Work, the
/// project root, the `task.update` request (`status: "submitted"`, confirmed,
/// with a fresh contract digest and a 16 to 2,000 byte reason), saved
/// settings, and the engine-observed time and operator.
///
/// Preconditions: managed repository, active mission, planning neither paused
/// nor stopped; the task is a `blocked` worker with exactly that blocker, no
/// retry signal, review, gate, override, revalidation or recovery state, in an
/// open scope no planner holds; its policy is `human` (an `automatic` policy
/// also records a gate, which this does not retract); its last attempt is
/// `completed`; its recorded validation is the published
/// receipt of one recorded validation job of this task; no validator is live;
/// the latest canonical submission, its completed producer and the report
/// bytes are unchanged. The caller has already refused an active worker.
///
/// Effects on the candidate only: the task returns to `submitted`, its blocker,
/// stale-evidence reason and recorded validation are cleared, so
/// `validation-candidate` and `validate` can run again. A `restarts` entry
/// keeps the event id, the reason, the engine-observed operator and time, the
/// completed attempt, the failed candidate and the previous blocker; it is
/// shown in the task's adjustments. The failed job, its receipts and the event
/// that recorded it stay in history. Policy, report, attempts, `next` and
/// contract are untouched.
///
/// Errors: `managed-controls-reopen-*` state, scope and policy codes, `contract-digest-stale`,
/// `contract-reason-invalid`, `task-validation-mission-inactive`,
/// `task-validation-policy-unauthorized`, `task-validation-controller-active`,
/// submission and report codes. Every refusal leaves the Work unchanged.
/// Limits: nothing is executed, reviewed or accepted here; the next controls
/// run under the saved settings of their own run.
pub(crate) fn reopen_managed_failed_controls(
    db: &rusqlite::Connection,
    root: &Path,
    work: &mut crate::Work,
    request: &crate::Request,
    settings: &crate::EngineSettingsDocument,
    at: String,
    actor: String,
) -> Result<(), E> {
    let planning = work.planning.as_ref()
        .filter(|planning| planning.repository.is_some())
        .ok_or(E::Refused("managed-controls-reopen-repository-required"))?;
    super::require_planning_mission_active(db, &work.id)
        .map_err(|error| E::caused("task-validation-mission-inactive", error))?;
    if planning.paused || !planning.failure.is_empty() {
        return Err(E::Refused("managed-controls-reopen-planning-inactive"));
    }
    if crate::text::trim_space(&actor).is_empty() || crate::text::trim_space(&at).is_empty() {
        return Err(E::Refused("task-validation-policy-unauthorized"));
    }
    let mut matches = work.tasks.iter().flatten().enumerate().filter(|(_, task)| task.id == request.id);
    let (index, task) = matches.next().ok_or(E::Refused("managed-controls-reopen-task-missing"))?;
    if matches.next().is_some() || task.status != "blocked" || task.plan_role != "worker"
        || task.blocker != "controls-failed-or-incomplete"
        || task.planning_retry || task.independent_review.is_some()
        || task.gate.is_some() || task.manual_override.is_some() || task.revalidation.is_some()
        || task.corrective_recovery.is_some() || task.recovered_result.is_some()
        || task.review_coordination.is_some() || task.batch_review_resume.is_some()
    {
        return Err(E::Refused("managed-controls-reopen-state-invalid"));
    }
    if !planning.scopes.iter().flatten().any(|scope|
        scope.id == task.scope_id && scope.state != "closed" && scope.holder.is_empty())
    {
        return Err(E::Refused("managed-controls-reopen-scope-unavailable"));
    }
    // An automatic policy records a deterministic gate with the failed run;
    // reopening it would also have to retract that gate. Not supported here.
    if !task.validation_policy.as_deref().is_some_and(|policy| policy.mode == "human") {
        return Err(E::Refused("managed-controls-reopen-human-policy-required"));
    }
    let previous_attempt = task.attempts.as_deref().and_then(<[crate::Attempt]>::last)
        .filter(|attempt| attempt.status == "completed" && !attempt.ended.is_empty())
        .ok_or(E::Refused("managed-controls-reopen-completed-attempt-required"))?
        .id.clone();
    if request.expected_contract != crate::task_review_contract(task)
        .map_err(|error| E::caused("managed-controls-reopen-contract", error))?
    {
        return Err(E::Refused("contract-digest-stale"));
    }
    if crate::text::trim_space(&request.contract_revision_reason).len() < 16
        || request.contract_revision_reason.len() > 2000 {
        return Err(E::Refused("contract-reason-invalid"));
    }
    let recorded = task.automatic_validation.as_deref()
        .ok_or(E::Refused("managed-controls-reopen-validation-required"))?;
    store::recorded_id_for_receipt(db, &work.id, &task.id, &recorded.receipt)?
        .ok_or(E::Refused("managed-controls-reopen-recorded-job-required"))?;
    require_validation_idle(db, &work.id, &task.id)?;
    let submitted = submission(db, work, &task.id)?;
    crate::task_report::completed_producer(db, &work.id, task, &submitted.agent_id)?;
    let context = settings.values.context_policy_limits().map_err(|e| E::caused(e.reason(), e))?;
    let report = crate::read_review_delivery(root, &submitted.report_path, &context)
        .map_err(|e| E::caused("task-validation-report", e))?;
    if report.trim().is_empty() || crate::provider_configuration::configuration_digest(report.as_bytes()) != submitted.report_sha256 {
        return Err(E::Refused("task-validation-report-changed"));
    }
    let base_candidate = recorded.candidate_sha.clone();
    let task = &mut work.tasks.as_mut().ok_or(E::Refused("managed-controls-reopen-task-missing"))?[index];
    // The operator decision is kept on the task, as an adjustment: who, when,
    // why, which attempt and which failed candidate. The worker's `next`
    // hand-off is left as submitted.
    task.restarts.get_or_insert_default().push(crate::TaskRestart {
        event_id: request.event_id.clone(),
        previous_attempt,
        base_candidate,
        reason: request.contract_revision_reason.clone(),
        actor,
        at,
        previous_blocker: std::mem::take(&mut task.blocker),
        previous_recovered_result: None,
    });
    task.status = "submitted".into();
    task.automatic_validation = None;
    task.evidence_stale_reason.clear();
    Ok(())
}

/// Set the first controlled policy of an unstarted managed worker task.
///
/// The caller holds the Work writer and has already checked worker, control
/// and review ownership. The task must be `todo`, never attempted, outside
/// every review, recovery and gate state, in an open unheld scope and without
/// an unreleased launch lock. Its contract digest must be fresh and the
/// operator reason bounded. Its current policy must declare no control.
/// The supplied policy may be `human` or `automatic`; it must declare at least
/// one control, pass normalization and cover the task criteria. Only
/// `validation_policy` changes, stamped with the operator and time.
///
/// State refusals use stable `managed-unstarted-policy-*` codes; shared checks
/// keep their own codes (`contract-digest-stale`, `contract-reason-invalid`,
/// `task-validation-mission-inactive`, `task-validation-policy-unauthorized`,
/// normalization and `policy-*` coverage codes). Every refusal leaves the task
/// intact. This starts no control, review or acceptance. Submitted tasks keep
/// [`attach_managed_submission_controls`].
pub(crate) fn attach_managed_unstarted_policy(
    db: &rusqlite::Connection,
    work: &mut crate::Work,
    request: &crate::Request,
    settings: &crate::EngineSettingsDocument,
    authorized_at: String,
    actor: String,
) -> Result<(), E> {
    let planning = work.planning.as_ref()
        .filter(|planning| planning.repository.is_some())
        .ok_or(E::Refused("managed-unstarted-policy-repository-required"))?;
    super::require_planning_mission_active(db, &work.id)
        .map_err(|error| E::caused("task-validation-mission-inactive", error))?;
    if planning.paused || !planning.failure.is_empty() {
        return Err(E::Refused("managed-unstarted-policy-planning-inactive"));
    }
    if crate::text::trim_space(&actor).is_empty() || crate::text::trim_space(&authorized_at).is_empty() {
        return Err(E::Refused("task-validation-policy-unauthorized"));
    }
    let mut matches = work.tasks.iter().flatten().enumerate().filter(|(_, task)| task.id == request.id);
    let (index, task) = matches.next().ok_or(E::Refused("managed-unstarted-policy-task-missing"))?;
    if matches.next().is_some() || task.status != "todo" || task.plan_role != "worker"
        || task.attempts.as_ref().is_some_and(|attempts| !attempts.is_empty())
        || task.previous_reviews.as_ref().is_some_and(|reviews| !reviews.is_empty())
        || task.planning_retry || task.independent_review.is_some()
        || task.automatic_validation.is_some() || task.gate.is_some()
        || task.manual_override.is_some() || task.revalidation.is_some()
        || task.corrective_recovery.is_some() || task.recovered_result.is_some()
        || task.review_coordination.is_some() || task.batch_review_resume.is_some()
    {
        return Err(E::Refused("managed-unstarted-policy-state-invalid"));
    }
    if !planning.scopes.iter().flatten().any(|scope|
        scope.id == task.scope_id && scope.state != "closed" && scope.holder.is_empty())
    {
        return Err(E::Refused("managed-unstarted-policy-scope-unavailable"));
    }
    let locked: i64 = db.query_row(
        "SELECT count(*) FROM main.preparation_launch_locks WHERE work_id=? AND task_id=? AND released=0",
        (&work.id, &task.id), |row| row.get(0),
    ).map_err(|error| E::caused("managed-unstarted-policy-launch-lock", error))?;
    if locked != 0 {
        return Err(E::Refused("managed-unstarted-policy-launch-locked"));
    }
    if task.validation_policy.as_ref()
        .is_some_and(|policy| policy.controls.as_ref().is_some_and(|controls| !controls.is_empty()))
    {
        return Err(E::Refused("managed-unstarted-policy-first-policy-required"));
    }
    if request.expected_contract != crate::task_review_contract(task)
        .map_err(|error| E::caused("managed-unstarted-policy-contract", error))?
    {
        return Err(E::Refused("contract-digest-stale"));
    }
    if crate::text::trim_space(&request.contract_revision_reason).len() < 16
        || request.contract_revision_reason.len() > 2000 {
        return Err(E::Refused("contract-reason-invalid"));
    }
    let supplied = request.validation_policy.as_ref()
        .filter(|policy| matches!(policy.mode.as_str(), "human" | "automatic")
            && policy.controls.as_ref().is_some_and(|controls| !controls.is_empty()))
        .ok_or(E::Refused("managed-unstarted-policy-controls-required"))?;
    let limits = settings.values.mutation_limits().map_err(|e| E::caused(e.reason(), e))?;
    let mut policy = crate::normalize_validation_policy(supplied.clone(), &limits.policy)
        .map_err(|e| E::caused(e.reason(), e))?;
    crate::validation_policy_covers_task(&policy, task).map_err(|e| E::caused(e.reason(), e))?;
    policy.authorized_at = authorized_at;
    policy.actor = actor;
    work.tasks.as_mut().ok_or(E::Refused("managed-unstarted-policy-task-missing"))?[index].validation_policy = Some(Box::new(policy));
    Ok(())
}

/// Read the latest canonical submission without inventing a missing event.
/// Event/request/revision coherence and explicit statement finalization are
/// shared by validation and report relay. None means genuine absence only;
/// malformed newest history refuses rather than selecting older authority.
pub(super) fn latest_submission(
    db: &rusqlite::Connection,
    work: &crate::Work,
    task: &str,
) -> Result<Option<crate::TaskReportRequest>, E> {
    query(db, "SELECT id,revision,request FROM main.events WHERE work_id=? AND kind='task.submit' ORDER BY revision DESC", [&work.id], |rows| {
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let revision: i64 = row.get(1)?;
            let raw: Vec<u8> = row.get(2)?;
            let r = crate::decode_task_report_request(&raw)?;
            if id != r.event_id || r.expected_revision.checked_add(1) != Some(revision) || revision > work.revision {
                return Err(E::Refused("task-validation-submission-inconsistent"));
            }
            if r.id == task { return Ok(Some(r)); }
        }
        Ok(None)
    })
}
/// Prepare current source observations only. Re-read the actual producer's latest
/// completed native attempt, original report and declared control inputs; require
/// current covering authorization and saved command/path/deadline policy. Hash
/// original policy including attribution and relevant saved execution generation.
/// Hierarchical tasks also bind their canonical planning-control epoch; ordinary
/// tasks require no scope metadata and expose absent planning coordinates as null.
/// Unrelated Admin history does not alter authority. Some planning provenance
/// serializes exactly as before, preserving the existing scoped source/2 binding.
/// No model, command, reservation, receipt or Work mutation occurs. SQL/settings
/// ownership belongs to the caller; these sequential file observations are not a
/// filesystem snapshot and are rechecked by the protected execution gate.
fn prepare(
    db: &rusqlite::Connection,
    root: &Path,
    settings: &crate::EngineSettingsDocument,
    work: &str,
    r: &Request,
) -> Result<Prepared, E> {
    prepare_source(db, root, settings, work, r, ReviewSource::Fresh)
}
/// Reobserve source for one exact already-claimed review. The caller must first
/// validate its normalized job and current review record; this internal snapshot
/// allowance grants no process, permission or acceptance. Other review/recovery
/// states still refuse, preserving the public validation admission contract.
pub(super) fn prepare_claimed_review_preview(
    db: &rusqlite::Connection,
    root: &Path,
    settings: &crate::EngineSettingsDocument,
    work: &str,
    request: &Request,
    review: &crate::IndependentReview,
) -> Result<TaskValidationPreview, E> {
    prepare_source(db, root, settings, work, request, ReviewSource::Claimed(review)).map(|p| p.preview)
}
/// Observe a fresh reviewer admission source after Root has verified the exact
/// current qualified failed original and canonical correction. This explicit internal
/// purpose admits only that same error record, not a public boolean or fake Task.
/// The returned source is fresh; original control evidence is checked separately.
/// No claim, provider, reservation, refund or acceptance occurs.
pub(super) fn prepare_reviewer_retry_preview(db: &rusqlite::Connection, root: &Path, settings: &crate::EngineSettingsDocument, work: &str, request: &Request, recovery: &super::review_recovery::Recovery) -> Result<TaskValidationPreview, E> {
    prepare_source(db, root, settings, work, request, ReviewSource::ReviewerRetry(&recovery.previous)).map(|p| p.preview)
}
/// Internal source purpose only. RecordedOpinion permits source observation of
/// an exact completed opinion, never a new job or acceptance. Actual original
/// provenance is separately checked by the publication preview.
/// Actual Root provenance is checked by callers;
/// none of these data coordinates can be deserialized into a process permit.
enum ReviewSource<'a> { Fresh, Claimed(&'a crate::IndependentReview), ReviewerRetry(&'a crate::IndependentReview), RecordedOpinion(&'a crate::IndependentReview) }
impl<'a> ReviewSource<'a> {
    /// Exact record that must already occupy the actual task, without substitution.
    fn record(&self) -> Option<&'a crate::IndependentReview> {
        match self { Self::Fresh => None, Self::Claimed(r) | Self::ReviewerRetry(r) | Self::RecordedOpinion(r) => Some(r) }
    }
    /// Purpose-specific structural state, never proof or permission by itself.
    fn applicable(&self) -> bool {
        match self { Self::Fresh => true, Self::Claimed(r) => r.state == "running", Self::ReviewerRetry(r) => r.state == "error", Self::RecordedOpinion(r) => matches!(r.state.as_str(), "passed" | "changes_requested") }
    }
}
/// Shared source observation with an exact optional internal review allowance.
/// Fresh retains public refusal. Claimed/ReviewerRetry must equal the actual
/// complete running/error record respectively, under independently verified Root
/// job/recovery provenance. Caller owns transaction/settings. No mutation/grant.
fn prepare_source(
    db: &rusqlite::Connection,
    root: &Path,
    settings: &crate::EngineSettingsDocument,
    work: &str,
    r: &Request,
    review_source: ReviewSource<'_>,
) -> Result<Prepared, E> {
    let Observation { work: w, task, producer, submitted, policy, normalized,
        scope_generation, authority } = observe_submission(
            db, root, settings, work, r, review_source, RepositoryPurpose::Ordinary)?;
    let controls = normalized.controls.as_deref()
        .filter(|c| !c.is_empty()).ok_or(E::Refused("task-validation-controls-required"))?;
    let mut artifacts = BTreeMap::from([(
        submitted.report_path.clone(),
        submitted.report_sha256.clone(),
    )]);
    let mut directories = BTreeMap::new();
    for control in controls {
        let dir = crate::local_directory(root, &control.dir)
            .map_err(|e| E::caused("task-validation-directory", e))?;
        let stat =
            std::fs::metadata(&dir).map_err(|e| E::caused("task-validation-directory-stat", e))?;
        directories.insert(
            control.id.clone(),
            (dir, stat.dev().to_string(), stat.ino().to_string()),
        );
        for input in control.inputs.iter().flatten() {
            let (_, hash) = crate::gate_evaluation::artifact_hash(root, input)
                .map_err(|e| E::caused("task-validation-input", e))?;
            if artifacts.get(input).is_some_and(|old| old != &hash) {
                return Err(E::Refused("task-validation-input-changed"));
            }
            artifacts.insert(input.clone(), hash);
        }
    }
    let contract =
        crate::task_review_contract(&task).map_err(|e| E::caused("task-validation-contract", e))?;
    let execution_policy = source_policy::binding(settings)?;
    let source = digest(&(
        "native-task-validation-source/2",
        &w.id,
        &task.id,
        &task.scope_id,
        &authority,
        &task.requirements,
        contract,
        &policy,
        &normalized,
        &submitted,
        digest(&producer)?,
        &artifacts,
        directories,
        &execution_policy,
    ))?;
    let preview = TaskValidationPreview {
        schema_version: 1,
        work_id: w.id,
        work_revision: w.revision,
        task_id: task.id.clone(),
        producer_agent_id: producer.id,
        attempt_id: producer.attempt_id,
        settings_revision: settings.revision,
        authority_mode: if authority.is_some() {
            "planning-task-policy"
        } else {
            "operator-task-policy"
        },
        scope_generation,
        execution_policy_generation: crate::SettingCount(execution_policy.0),
        authority_event: authority.as_ref().map(|v| v.event_id.clone()),
        authority_revision: authority.as_ref().map(|v| crate::SettingCount(v.revision)),
        policy_mode: policy.mode.clone(),
        control_count: controls.len(),
        declared_candidate_inputs: None,
        source_sha256: source,
        artifacts,
        execution_authorized: false,
        task_accepted: false,
    };
    Ok(Prepared {
        preview,
        policy: normalized,
        settings: settings.clone(),
        original_policy: policy.clone(),
        producer_delivery_version: producer.delivery_version,
        managed: None,
    })
}
impl RootStore {
    /// Execute an ordinary or scoped task's currently authorized controls in a foreground CLI host
    /// implementing the private helper. Managed tasks execute the current and
    /// accepted-task cohort against one pinned single-parent candidate, with
    /// Git inspection outside Root locks and private schema3 originals. Reads
    /// actual native producer/report and saved per-task policies; starts local
    /// commands behind recorded identity/permission, without aggregate policy.
    /// Journals precede publication, exact replay never executes again. Original
    /// errors/unknown ownership stay nonzero and retain known Work metadata.
    /// This operator route grants no automatic mission consent, authenticated
    /// human identity, OS confinement, independent review or task acceptance.
    pub fn run_task_validation(
        &mut self,
        work: &str,
        raw: &[u8],
    ) -> Result<TaskValidationOutcome, RootStoreError> {
        runtime::run(self, work, raw)
    }
    /// Apply original control observations after the original owner has departed.
    /// Starts no command. Missing/tampered/unknown receipts, live owner, stale
    /// source, settings or publication errors refuse without an implicit retry.
    pub fn reconcile_task_validation(
        &mut self,
        work: &str,
        raw: &[u8],
    ) -> Result<TaskValidationOutcome, RootStoreError> {
        runtime::reconcile(self, work, raw)
    }
    /// Explicitly retire original control observations after owner departure and
    /// known process completion. Does not apply stale results or start commands.
    /// A durable retirement receipt and atomic Work/job/slot transition preserve
    /// history; exact replay is harmless. Unknown waits, missing/tampered receipts
    /// and live owners refuse. This grants no task acceptance or automatic retry.
    pub fn retire_task_validation(
        &mut self,
        work: &str,
        raw: &[u8],
    ) -> Result<TaskValidationOutcome, RootStoreError> {
        retirement::run(self, work, raw)
    }
    /// Preview task controls against current saved authority, producer and files
    /// under short saved-settings/SQL snapshots. Managed preview pins only an
    /// existing candidate outside Root locks; it never prepares a new stage.
    /// Starts no control and writes no task/event/controller/receipt; managed
    /// inspection can run read-only Git subprocesses outside the snapshots. The returned
    /// digest grants no execution permit and may become stale immediately. Invalid
    /// requests, mission/planning pause or stop, closed scope, archived work,
    /// missing/stale native producer, policy/input
    /// and explicit transaction/reservation cleanup failures retain their causes.
    pub fn preview_task_validation(
        &self,
        work: &str,
        raw: &[u8],
    ) -> Result<TaskValidationPreview, RootStoreError> {
        let launch = |e| RootStoreError::Launch(Box::new(e));
        let r = decode_validation(raw).map_err(launch)?;
        let managed = managed_execution::acquire_fresh(self, work, &r, false)?;
        if let Some(session) = managed {
            let reservation = self.directory.reserve(false, false).map_err(RootStoreError::Storage);
            let result = match reservation {
                Ok(reservation) => {
                    let result = (|| {
                        let settings = self.read_settings()?;
                        let tx = self.db.unchecked_transaction().map_err(RootStoreError::Sql)?;
                        let result = managed_execution::prepare(&tx, &self.directory, &self.root, &settings, work, &r, &session.data)
                            .map(|p| p.preview).map_err(launch);
                        finished(result, tx.rollback().map_err(RootStoreError::Sql))
                    })();
                    finished(result, reservation.close().map_err(RootStoreError::Storage))
                }
                Err(error) => Err(error),
            };
            return finished(result, session.close());
        }
        if r.schema_version == 2 {
            return Err(RootStoreError::Refused("task-validation-focused-managed-required"));
        }

        let reservation = self
            .directory
            .reserve(false, false)
            .map_err(RootStoreError::Storage)?;
        let result = (|| {
            let settings = self.read_settings()?;
            let tx = self
                .db
                .unchecked_transaction()
                .map_err(RootStoreError::Sql)?;
            let result = prepare(&tx, &self.root, &settings, work, &r)
                .map(|p| p.preview)
                .map_err(launch);
            finished(result, tx.rollback().map_err(RootStoreError::Sql))
        })();
        finished(result, reservation.close().map_err(RootStoreError::Storage))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Malformed or authority-bearing requests must refuse before any Root IO;
    /// native schema/revision/name invariants are distinct from operator policy.
    #[test]
    fn validation_request_cannot_supply_execution_authority() {
        for schema_version in [1, 2] {
            let valid = serde_json::json!({
                "schema_version": schema_version,
                "event_id": "check",
                "expected_revision": 4,
                "task_id": "task",
            });
            let encoded = serde_json::to_vec(&valid).unwrap();
            assert_eq!(decode(&encoded).is_ok(), schema_version == 1);
            let request = decode_validation(&encoded).unwrap();
            assert_eq!(request.schema_version, schema_version);
            for patch in [
                serde_json::json!({"actor":"operator"}),
                serde_json::json!({"origin":"automatic"}),
                serde_json::json!({"command":["python3"]}),
                serde_json::json!({"agent_id":"another"}),
                serde_json::json!({"expected_revision":0}),
                serde_json::json!({"schema_version":0}),
                serde_json::json!({"schema_version":3}),
                serde_json::json!({"task_id":"../outside"}),
            ] {
                let mut invalid = valid.clone();
                invalid.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
                let invalid = serde_json::to_vec(&invalid).unwrap();
                assert!(decode_validation(&invalid).is_err());
                assert!(decode(&invalid).is_err());
            }
        }
    }
}

impl RootStore {
    /// Recompute the current source of a submitted task whose native controls
    /// are already recorded, to verify that record and nothing else.
    ///
    /// A managed job recorded its source over the candidate files observed
    /// before its controls ran; the files those controls generated in the same
    /// workspace are outputs, not source. The current source is therefore
    /// recomputed over the job's retained initial selection, exactly as the
    /// publication and the reviewer reobserve it, never over a fresh inventory
    /// of the workspace (which would count generated outputs and refuse an
    /// unchanged candidate with `native-validation-source-changed`).
    ///
    /// Inputs: the Work as read by the caller, a request bound to its current
    /// revision and the same request encoded. The job is located through the
    /// task's public receipt and its private original is verified before its
    /// candidate is pinned outside Root locks. An ordinary Work, a task without
    /// a recorded job, or a recorded job without a managed candidate keeps the
    /// unchanged public preview.
    ///
    /// Errors keep their causes: a missing, altered or substituted original, a
    /// retained input that is missing or changed, a changed candidate,
    /// repository, producer or Root instance, a paused or stopped mission, and
    /// settings, SQL, reservation or close failures. Reads only: no control is
    /// started, no task, event or receipt is written, and the returned preview
    /// is neither an execution permit nor a freshness lease; the caller still
    /// owes `recorded_evidence` on it, against the Work returned with it.
    ///
    /// Revision: `work` is the caller's earlier snapshot and another role may
    /// have recorded a newer revision since. The managed recheck therefore
    /// re-reads the Work inside its own short transaction and binds the source
    /// to that revision, instead of refusing its own stale request with
    /// `task-validation-revision-conflict` (finding P-09). It returns that
    /// Work, or `None` when the task there no longer awaits this recheck (not
    /// `submitted`, a review now exists, or its recorded controls changed):
    /// nothing is verified then and the next cycle decides afresh. The
    /// unchanged public preview used for ordinary Works keeps the caller's
    /// revision and can still refuse on a moved Work.
    fn recorded_validation_source(&self,work:&crate::Work,request:&Request,raw:&[u8])->Result<Option<(crate::Work,TaskValidationPreview)>,RootStoreError>{
        let launch=|e|RootStoreError::Launch(Box::new(e));
        let public=|store:&Self|store.preview_task_validation(&work.id,raw).map(|preview|Some((work.clone(),preview)));
        let validation=work.tasks.iter().flatten().find(|t|t.id==request.task_id)
            .and_then(|t|t.automatic_validation.as_deref());
        let recorded=validation
            .map(|v|store::recorded_id_for_receipt(&self.db,&work.id,&request.task_id,&v.receipt))
            .transpose().map_err(launch)?.flatten();
        let (Some(id),Some(validation))=(recorded,validation) else { return public(self); };
        let (receipt,hash):(runtime::Receipt,String)=journal::read(self,&journal::name("job",&id))?;
        let Some(candidate)=receipt.managed_candidate.as_ref() else { return public(self); };
        let job=publication::recorded_original(self,&receipt,&hash)?;
        let session=managed_execution::acquire_job(self,&job,candidate)?;
        let result=match self.directory.reserve(false,false).map_err(RootStoreError::Storage) {
            Ok(reservation)=>{
                let result=(||{
                    let settings=self.read_settings()?;
                    let tx=self.db.unchecked_transaction().map_err(RootStoreError::Sql)?;
                    let result=(||{
                        let current=crate::read_recorded_work(&tx,&work.id)
                            .map_err(|e|launch(E::caused("mission-validation-work",e)))?;
                        let awaiting=current.tasks.iter().flatten().find(|t|t.id==request.task_id).is_some_and(|t|
                            t.status=="submitted" && t.independent_review.is_none()
                            && t.automatic_validation.as_deref().is_some_and(|v|v.receipt==validation.receipt));
                        if !awaiting { return Ok(None); }
                        let bound=Request{expected_revision:current.revision,..request.clone()};
                        managed_execution::prepare(&tx,&self.directory,&self.root,&settings,&work.id,&bound,&session.data)
                            .map(|p|p.preview).map_err(launch).map(|preview|Some((current,preview)))
                    })();
                    finished(result,tx.rollback().map_err(RootStoreError::Sql))
                })();
                finished(result,reservation.close().map_err(RootStoreError::Storage))
            }
            Err(error)=>Err(error),
        };
        finished(result,session.close())
    }
    /// Execute the next submitted automatic worker's saved covering controls.
    /// Requires an actual owning lease for this opened Root/process; canonical
    /// current producer/consent/lease/source are rechecked by the claim and gate.
    /// Returns None when planning is explicitly paused or no submitted task with a saved control policy needs
    /// a first batch. Existing controls before first review are verified against
    /// the source their job recorded (managed: its retained initial selection,
    /// see `recorded_validation_source`), never automatically retried;
    /// reviewer-owned tasks use review reconciliation.
    /// Caller must maintain the owning mission cycle heartbeat while this runs;
    /// mission watch uses run_mission_cycle's independent heartbeat thread.
    /// Controls execute foreground under existing persisted execution policies;
    /// this does not run a reviewer, accept a task or prove whole-mission completion.
    /// Typed errors and known claimed/published Work survive cleanup and stdout.
    pub fn run_next_mission_validation(&mut self,lease:&crate::MissionLease)->Result<Option<TaskValidationOutcome>,RootStoreError>{
        let id=super::mission_supervision_store::bound_mission_work(self,lease)
            .map_err(|e|RootStoreError::Launch(Box::new(E::caused("mission-validation-lease",e))))?.to_owned();
        let work=self.read_work(&id)?;
        if work.planning.as_ref().is_some_and(|p|p.paused) { return Ok(None); }
        for task in work.tasks.iter().flatten().filter(|t|t.status=="submitted" && t.validation_policy.is_some()) {
            let request=Request{schema_version:1,event_id:crate::generate_identifier("mission-validation-").map_err(RootStoreError::Runtime)?,expected_revision:work.revision,task_id:task.id.clone()};
            let raw=serde_json::to_vec(&request).map_err(|e|RootStoreError::Launch(Box::new(E::caused("mission-validation-request",e))))?;
            // An existing review owns the next lifecycle edge, including
            // explicit reconciliation. Never rerun controls or claim their
            // freshness by trying the fresh-review admission projection.
            if task.independent_review.is_some(){continue;}
            if task.automatic_validation.is_some() {
                // Verify actual current private/native receipt; no stale success
                // or implicit rerun when a reviewer is merely still pending.
                if let Some((current,preview))=self.recorded_validation_source(&work,&request,&raw)? {
                    review_evidence::recorded_evidence(self,&current,&preview)?;
                }
                continue;
            }
            return runtime::run_using(self,&id,&raw,Some(lease)).map(Some);
        }
        Ok(None)
    }
}

#[cfg(test)]
mod submission_tests {
    use super::*;
    /// SQL event double, never an acquired lease or authenticated producer.
    /// A valid original precedes incoherent-newest refusal and restoration.
    #[test]
    fn mission_submission_optional_absence_and_required_refusal_preserve_history(){
        let db=rusqlite::Connection::open_in_memory().unwrap();db.execute_batch("CREATE TABLE events(id TEXT,work_id TEXT,revision INTEGER,kind TEXT,request BLOB)").unwrap();
        let mut work=crate::Work{id:"work".into(),revision:2,..Default::default()};
        assert!(latest_submission(&db,&work,"task").unwrap().is_none());assert!(submission(&db,&work,"task").is_err());
        let good=serde_json::json!({"schema_version":1,"event_id":"submit","expected_revision":1,"id":"task","agent_id":"worker","report_path":"docs/task.md","report_sha256":"a".repeat(64)});
        db.execute("INSERT INTO events VALUES('submit','work',2,'task.submit',?)",[serde_json::to_vec(&good).unwrap()]).unwrap();
        assert_eq!(submission(&db,&work,"task").unwrap().agent_id,"worker");assert!(latest_submission(&db,&work,"other").unwrap().is_none());
        work.revision=3;let mut bad=good;bad["event_id"]="wrong".into();bad["expected_revision"]=2.into();
        db.execute("INSERT INTO events VALUES('bad','work',3,'task.submit',?)",[serde_json::to_vec(&bad).unwrap()]).unwrap();
        assert!(matches!(latest_submission(&db,&work,"task"),Err(E::Refused("task-validation-submission-inconsistent"))));
        db.execute("DELETE FROM events WHERE id='bad'",[]).unwrap();assert_eq!(latest_submission(&db,&work,"task").unwrap().unwrap().agent_id,"worker");db.close().unwrap();
    }
}
