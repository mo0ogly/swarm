//! Fresh checks for native manual or proven automatic intentions; no child starts here.
#![cfg(target_os = "linux")]
use crate::{
    agent_launch as launch,
    agent_launch_preflight::{self, HostPreparation},
    local_storage::LocalDirectory,
};
use crate::{Agent, AgentLaunchError, EngineSettingsDocument, Launch};
use rusqlite::{types::ValueRef, Transaction};
use std::path::Path;
/// Internal startup boundary, never supplied as user authority or a JSON flag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExecutionStage {
    Queued,
    Supervisor,
    Registered,
    Child,
}
/// Fresh observations only, not an execution grant. The caller owns its SQL/
/// settings snapshot and must recheck at registration/permission boundaries.
pub(crate) struct ExecutionPreparation {
    pub agent: Agent,
    pub body: Vec<u8>,
    pub work: crate::Work,
    pub request: Launch,
    pub model: crate::provider_model_route::ModelRoutePreparation,
    /// Values observed in this checked settings snapshot, excluding its history.
    /// The final helper rereads model files/env against these rules before exec;
    /// this is not an enduring settings lease or execution authority.
    pub model_values: crate::EngineSettingsValues,
    pub host: HostPreparation,
    pub effective_preflight: crate::PreflightResult,
    pub launch_policy: crate::AgentLaunchPolicy,
    pub reserved: crate::agent_execution_store::ReservationReceipt,
}
/// Require native body/request and SQL headers to agree in this transaction.
/// Unknown original request content cannot disappear through Go projection and
/// become an executable request. Missing/type/codec/finalization causes survive.
pub(crate) fn retained(
    tx: &rusqlite::Connection,
    id: &str,
) -> Result<(Agent, Launch, Vec<u8>), AgentLaunchError> {
    launch::query(
        tx,
        "SELECT body,status,desired,work_id,task_id,cwd,request FROM main.agents WHERE id=?",
        [id],
        |rows| {
            let row = rows
                .next()?
                .ok_or(AgentLaunchError::Refused("agent-execution-missing"))?;
            let bytes = |column| -> Result<Vec<u8>, AgentLaunchError> {
                match row.get_ref(column)? {
                    ValueRef::Blob(v) | ValueRef::Text(v) => Ok(v.to_vec()),
                    _ => Err(AgentLaunchError::Refused("agent-execution-row-type")),
                }
            };
            let body = bytes(0)?;
            let agent = crate::decode_agent(&body)
                .map_err(|e| AgentLaunchError::caused("agent-execution-body-invalid", e))?;
            for (column, expected) in [
                (1, agent.status.as_str()),
                (2, agent.desired.as_str()),
                (3, agent.work_id.as_str()),
                (4, agent.task_id.as_str()),
                (5, agent.workspace.as_str()),
            ] {
                if bytes(column)? != expected.as_bytes() {
                    return Err(AgentLaunchError::Refused("agent-execution-row-conflict"));
                }
            }
            let raw = bytes(6)?;
            let request = crate::decode_launch(&raw)
                .map_err(|e| AgentLaunchError::caused("agent-execution-request-invalid", e))?;
            if crate::encode_model(&request)
                .map_err(|e| AgentLaunchError::caused("agent-execution-request-encoding", e))?
                != raw
                || agent.id != id
                || request.event_id != id
                || request.task_id != agent.task_id
                || request.provider != agent.provider
            {
                return Err(AgentLaunchError::Refused(
                    "agent-execution-request-conflict",
                ));
            }
            Ok((agent, request, body))
        },
    )
}
/// Verify the current kernel relationship appropriate to the internal boundary.
/// Queued/supervisor startup refuses output declarations before permission;
/// a released helper can see a parent-owned heartbeat without inheriting grants.
/// No PID integer alone or retained stamp is accepted as a signal capability.
fn process_boundary(agent: &Agent, stage: ExecutionStage) -> Result<(), AgentLaunchError> {
    let current = crate::SupervisorIdentity::current()
        .map_err(|e| AgentLaunchError::caused("agent-execution-process-identity", e))?;
    if agent.host != current.host() {
        return Err(AgentLaunchError::Refused("agent-execution-other-host"));
    }
    match stage {
        ExecutionStage::Queued => {
            if agent.status != "queued"
                || agent.supervisor_pid != 0
                || agent.child_pid != 0
                || !agent.supervisor_identity.is_empty()
                || !agent.child_identity.is_empty()
                || agent.native_execution.is_some()
                || agent.native_execution_result.is_some()
                || agent.native_provider_facts.is_some()
                || agent.usage.is_some()
                || agent.reported_model.is_some()
            {
                return Err(AgentLaunchError::Refused("agent-execution-already-owned"));
            }
        }
        ExecutionStage::Supervisor => {
            if agent.status != "starting"
                || agent.supervisor_pid != current.pid()
                || agent.supervisor_identity != current.process_stamp()
                || agent.child_pid != 0
                || !agent.child_identity.is_empty()
                || agent.native_execution.is_some()
                || agent.native_execution_result.is_some()
                || agent.native_provider_facts.is_some()
                || agent.usage.is_some()
                || agent.reported_model.is_some()
            {
                return Err(AgentLaunchError::Refused(
                    "agent-execution-supervisor-conflict",
                ));
            }
        }
        ExecutionStage::Registered => {
            if agent.status != "starting"
                || agent.supervisor_pid != current.pid()
                || agent.supervisor_identity != current.process_stamp()
            {
                return Err(AgentLaunchError::Refused(
                    "agent-execution-supervisor-conflict",
                ));
            }
            let child = u32::try_from(agent.child_pid)
                .map_err(|e| AgentLaunchError::caused("agent-execution-child-representation", e))?;
            let child = crate::observe_linux_process(child)
                .map_err(|e| AgentLaunchError::caused("agent-execution-child-identity", e))?;
            if child.parent_pid() != std::process::id()
                || child.process_group_id() != child.pid()
                || child.process_stamp() != agent.child_identity
            {
                return Err(AgentLaunchError::Refused("agent-execution-child-conflict"));
            }
            let raw = agent
                .native_execution
                .as_ref()
                .ok_or(AgentLaunchError::Refused(
                    "agent-execution-snapshot-missing",
                ))?;
            let snapshot = crate::decode_agent_execution_snapshot(raw.0.get().as_bytes())
                .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
            if snapshot.phase != crate::AgentExecutionPhase::AwaitingPermission
                || agent.native_execution_result.is_some()
            {
                return Err(AgentLaunchError::Refused(
                    "agent-execution-permission-conflict",
                ));
            }
        }
        ExecutionStage::Child => {
            let actual = crate::observe_linux_process(std::process::id())
                .map_err(|e| AgentLaunchError::caused("agent-execution-process-identity", e))?;
            let parent = u32::try_from(agent.supervisor_pid).map_err(|e| {
                AgentLaunchError::caused("agent-execution-parent-representation", e)
            })?;
            let parent = crate::observe_linux_process(parent)
                .map_err(|e| AgentLaunchError::caused("agent-execution-parent-identity", e))?;
            if !matches!(agent.status.as_str(), "starting" | "running")
                || agent.child_pid != current.pid()
                || agent.child_identity != current.process_stamp()
                || actual.process_group_id() != actual.pid()
                || actual.parent_pid() != parent.pid()
                || parent.process_stamp() != agent.supervisor_identity
            {
                return Err(AgentLaunchError::Refused("agent-execution-child-conflict"));
            }
            let raw = agent
                .native_execution
                .as_ref()
                .ok_or(AgentLaunchError::Refused(
                    "agent-execution-snapshot-missing",
                ))?;
            let snapshot = crate::decode_agent_execution_snapshot(raw.0.get().as_bytes())
                .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
            if snapshot.phase != crate::AgentExecutionPhase::PermissionRecorded
                || agent.native_execution_result.is_some()
                || !agent.ended.is_empty()
                || agent.exit_code.is_some()
                || !agent.stop_kind.is_empty()
            {
                return Err(AgentLaunchError::Refused(
                    "agent-execution-permission-not-recorded",
                ));
            }
        }
    }
    Ok(())
}
/// Revalidate one native manual or canonically proven automatic intention.
/// Automatic origins require historical command/claim linkage and CURRENT mission
/// consent/lease/profile/capacity before grant; a supplied label cannot select it.
/// Checks run under the caller's current SQL/settings
/// snapshot. Checks current work/attempt, headers, policy, guards, reserved budget,
/// context/workflow, provider/environment/workspace/model-source bytes and the
/// applicable preflight TTL. For a manual managed startup, a compatible fresh
/// host observation can replace an expired TTL for this boundary only. The
/// original admission and its scope remain intact. No attempt, reservation or
/// authority is created by choosing the new observation.
/// Task choices are rebound from current Work at every process boundary; their
/// selected route, stored requested route and unique source receipt must match fresh resolution;
/// this proves neither the applied model nor account availability or pricing.
/// Automatic authority requires Binding4 matching this actual directory and
/// connected database, with canonical provenance checked in the same snapshot.
/// Every newly permitted native child also requires its immutable permission-time
/// storage provenance; missing legacy metadata cannot authorize a fresh exec.
/// Frozen run/guard limits are consumed as frozen, never reset or normalized from
/// current defaults. Host observations are compatibility only, not provider or
/// actor authentication. May make/remove a temporary write probe, starts no child.
/// Every supplied-data/kernel/IO/SQL/codec failure keeps its typed safe cause.
/// A first manual managed worker reobserves original copy attribution, SQL row,
/// private Git/workspace identity and base at every boundary; the original launch
/// bytes remain unchanged while host checks use the effective copy workspace.
pub(crate) fn inspect(
    tx: &Transaction<'_>,
    root: &Path,
    dir: &LocalDirectory,
    settings: &EngineSettingsDocument,
    id: &str,
    stage: ExecutionStage,
) -> Result<ExecutionPreparation, AgentLaunchError> {
    let (agent, mut request, body) = retained(tx, id)?;
    let mission=crate::root_store::mission_agent::inspect(tx,&agent,settings,crate::root_store::mission_agent::Check::BeforeGrant(dir))?;
    launch::supported_branch(&request,mission.as_ref().map(|m|m.conductor.as_str()))?;
    if (agent.origin != "operateur" && mission.is_none())
        || agent.role != "worker"
        || !agent.mode.is_empty()
        || !agent.parent.is_empty()
        || !agent.previous.is_empty()
        || agent.brainstorm
        || agent.prepared_context.is_some()
        || agent.dialogue_restore.is_some()
    {
        return Err(AgentLaunchError::Refused("agent-execution-branch-unported"));
    }
    if !agent.desired.is_empty() {
        return Err(AgentLaunchError::Refused(
            "agent-execution-stop-or-unknown-desired",
        ));
    }
    process_boundary(&agent, stage)?;
    if stage==ExecutionStage::Child { crate::root_store::agent_execution_origin::require(tx,dir,id)?; }
    launch::execution_guards(tx, &agent.work_id, &request, &agent)?;
    let work = crate::read_recorded_work(tx, &agent.work_id)
        .map_err(|e| AgentLaunchError::caused("agent-execution-work-invalid", e))?;
    let expected = request
        .expected_revision
        .checked_add(1)
        .ok_or(AgentLaunchError::Refused(
            "agent-execution-revision-overflow",
        ))?;
    if work.revision != expected {
        return Err(AgentLaunchError::Refused("agent-execution-context-stale"));
    }
    let index = work
        .tasks
        .as_deref()
        .unwrap_or_default()
        .iter()
        .position(|t| t.id == agent.task_id)
        .ok_or(AgentLaunchError::Refused("agent-execution-task-missing"))?;
    crate::task_model::bind_launch(&work, &mut request)?;
    launch::supported_work(&work, index)?;
    crate::memory_files::check(root, tx, &work)?;
    if work.planning.as_deref().is_some_and(|p|p.repository.is_some()) {
        request.workspace=crate::managed_repository::verify_worker(root,tx,&work,&agent,settings,crate::managed_repository::WorkerCheck::BeforeExecution)?;
    }
    let task = &work
        .tasks
        .as_ref()
        .ok_or(AgentLaunchError::Refused("agent-execution-task-missing"))?[index];
    if task.status != "running"
        || task.owner != agent.provider
        || !task
            .attempts
            .as_ref()
            .and_then(|a| a.last())
            .is_some_and(|a| {
                a.id == agent.attempt_id && a.status == "recorded" && a.ended.is_empty()
            })
    {
        return Err(AgentLaunchError::Refused("agent-execution-attempt-stale"));
    }
    crate::RootStore::verify_native_retry_execution(root, &work, &agent.task_id, settings)
        .map_err(|e| AgentLaunchError::caused("native-retry-execution-evidence", e))?;
    crate::check_reserved_agent_budget(tx, &agent.work_id, &agent.id)
        .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    let snapshot = agent
        .native_tool_guard_policy
        .as_ref()
        .ok_or(AgentLaunchError::Refused("agent-guard-snapshot-missing"))?;
    crate::AgentToolGuard::new(agent.limits.clone(), snapshot)
        .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    let policy = settings
        .values
        .agent_launch_policy()
        .map_err(|e| AgentLaunchError::caused(e.reason(), e))?;
    crate::agent_reviewer_preflight::check(root, dir, work.planning.as_deref(), &policy)?;
    if policy
        .context_bytes
        .is_some_and(|cap| agent.prompt.len() > cap)
        || agent.timeout_seconds < 1
        || policy
            .timeout_cap
            .is_some_and(|cap| agent.timeout_seconds > cap)
    {
        return Err(AgentLaunchError::Refused(
            "agent-execution-context-outside-policy",
        ));
    }
    let context = agent
        .context
        .as_ref()
        .ok_or(AgentLaunchError::Refused("agent-execution-context-missing"))?;
    if context.sha256 != agent_launch_preflight::hash(agent.prompt.as_bytes())
        || i64::try_from(agent.prompt.len()).ok() != Some(context.bytes)
    {
        return Err(AgentLaunchError::Refused(
            "agent-execution-context-mismatch",
        ));
    }
    if context.paths.as_deref().unwrap_or_default() != work.memory.as_deref().unwrap_or_default() {
        return Err(AgentLaunchError::Refused("agent-execution-memory-paths-changed"));
    }
    launch::field_guide(root)?;
    let (model, host, provider_raw) = observe_retained_host(root, dir, settings, &work, &agent, &request, &policy)?;
    let original = agent.preflight.as_deref()
        .ok_or(AgentLaunchError::Refused("agent-execution-preflight-missing"))?;
    let effective_preflight = match mission.as_ref() {
        Some(binding) => crate::root_store::adoption_preflight(tx, &agent, binding, settings)
            .map_err(|e| AgentLaunchError::caused("agent-execution-adoption-preflight", e))?
            .unwrap_or_else(|| original.clone()),
        None if work.planning.as_deref().is_some_and(|p| p.repository.is_some())
            && preflight_expired(original)? => host.preflight.clone(),
        None => original.clone(),
    };
    check_expiry(&effective_preflight)?;
    let workflow = crate::read_agent_workflow(
        root,
        "worker",
        settings
            .values
            .agent_workflow_body_limit()
            .map_err(|e| AgentLaunchError::caused(e.reason(), e))?,
        &settings
            .values
            .context_policy_limits()
            .map_err(|e| AgentLaunchError::caused(e.reason(), e))?,
    )
    .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    if agent.workflow.as_deref() != Some(&workflow.workflow)
        || !agent.prompt.starts_with(&workflow.prompt)
    {
        return Err(AgentLaunchError::Refused(
            "agent-execution-workflow-changed",
        ));
    }
    if let Some(raw) = &agent.native_execution {
        let snapshot = crate::decode_agent_execution_snapshot(raw.0.get().as_bytes())
            .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
        if snapshot.work_revision != work.revision || snapshot.context_sha256 != context.sha256 {
            return Err(AgentLaunchError::Refused(
                "agent-execution-snapshot-context-conflict",
            ));
        }
    }
    let (_, current_provider_raw) = launch::provider(dir, &request, &policy)?;
    if current_provider_raw != provider_raw {
        return Err(AgentLaunchError::Refused(
            "agent-provider-catalogue-changed",
        ));
    }
    model.recheck(&request, &settings.values, &policy)?;
    agent_launch_preflight::recheck(root, &model, &request, &policy, &host)?;
    Ok(ExecutionPreparation {
        agent,
        body,
        work,
        request,
        model,
        model_values: settings.values.clone(),
        host,
        effective_preflight,
        launch_policy: policy,
        reserved: crate::agent_execution_store::reservation(tx, id)?,
    })
}

/// Check the selected execution receipt at the current process boundary.
/// The caller selects it from admission, verified adoption or a freshly
/// observed manual managed startup with the unchanged original scope.
pub(crate) fn check_expiry(receipt: &crate::PreflightResult) -> Result<(), AgentLaunchError> {
    if preflight_expired(receipt)? {
        return Err(AgentLaunchError::Refused("agent-execution-preflight-expired"));
    }
    Ok(())
}

/// Compare the receipt deadline with the local clock. Clock and timestamp
/// errors remain refusals, including for callers that can reobserve expiry.
fn preflight_expired(receipt: &crate::PreflightResult) -> Result<bool, AgentLaunchError> {
    let now = crate::system_timestamp()
        .map_err(|e| AgentLaunchError::caused("agent-execution-clock", e))?;
    let parse = |raw: &str| {
        swarm_wire_json::go_rfc3339::parse(raw)
            .map_err(|e| AgentLaunchError::caused("agent-execution-clock", e))
    };
    Ok(parse(&now)? >= parse(&receipt.valid_until)?)
}

/// Observe host and route under saved policy, matching the immutable original.
/// This may perform the existing workspace write probe. No launch or grant
/// follows. Read, model and scope failures retain their original causes.
fn observe_retained_host(
    root: &Path,
    dir: &LocalDirectory,
    settings: &EngineSettingsDocument,
    work: &crate::Work,
    agent: &Agent,
    request: &Launch,
    policy: &crate::AgentLaunchPolicy,
) -> Result<(crate::provider_model_route::ModelRoutePreparation, HostPreparation, Vec<u8>), AgentLaunchError> {
    let (source_provider, provider_raw) = launch::provider(dir, request, policy)?;
    launch::cooldown(root, &agent.provider)?;
    let model = crate::provider_model_route::resolve(
        &source_provider, request, &settings.values, policy,
    )?;
    crate::task_model::check_resolved(work, &agent.task_id, model.route())?;
    if agent.model_route.as_deref() != model.route() {
        return Err(AgentLaunchError::Refused("agent-execution-model-route-changed"));
    }
    let provider = model.provider();
    let host = agent_launch_preflight::observe(root, &agent.provider, &model, request, policy)?;
    let original = agent.preflight.as_ref()
        .ok_or(AgentLaunchError::Refused("agent-execution-preflight-missing"))?;
    model.check_recorded_scope(original)?;
    if host.preflight.scope != original.scope
        || host.workspace.to_str() != Some(agent.workspace.as_str())
        || provider.command != agent.command
        || provider.args != agent.args
        || agent.env_allow.as_deref() != Some(host.environment_names.as_slice())
    {
        return Err(AgentLaunchError::Refused("agent-execution-preflight-changed"));
    }
    Ok((model, host, provider_raw))
}

/// Produce a fresh observation for an expired, still-queued automatic Agent.
/// The adoption writer checks the current lease, consent and canonical Agent,
/// and verifies that the reservation remains unchanged. This helper uses its
/// Root and Work under the writer's transaction and reads the saved request.
/// Provider, model or host drift refuses. The proposed receipt grants no
/// process permission and this helper writes no journal.
pub(crate) fn observe_adoption_preflight(
    db: &rusqlite::Connection,
    root: &Path,
    dir: &LocalDirectory,
    settings: &EngineSettingsDocument,
    work: &crate::Work,
    agent: &Agent,
) -> Result<crate::PreflightResult, AgentLaunchError> {
    if db.is_autocommit() {
        return Err(AgentLaunchError::Refused("agent-adoption-preflight-transaction-required"));
    }
    let (actual, mut request, _) = retained(db, &agent.id)?;
    if actual != *agent || work.id != agent.work_id
        || request.expected_revision.checked_add(1) != Some(work.revision)
    {
        return Err(AgentLaunchError::Refused("agent-execution-context-stale"));
    }
    process_boundary(agent, ExecutionStage::Queued)?;
    launch::execution_guards(db, &agent.work_id, &request, agent)?;
    crate::task_model::bind_launch(work, &mut request)?;
    crate::memory_files::check(root, db, work)?;
    if work.planning.as_deref().is_some_and(|p| p.repository.is_some()) {
        request.workspace = crate::managed_repository::verify_worker(
            root, db, work, agent, settings, crate::managed_repository::WorkerCheck::BeforeExecution,
        )?;
    }
    let policy = settings.values.agent_launch_policy()
        .map_err(|e| AgentLaunchError::caused(e.reason(), e))?;
    let (model, host, provider_raw) = observe_retained_host(root, dir, settings, work, agent, &request, &policy)?;
    let (_, current_raw) = launch::provider(dir, &request, &policy)?;
    if current_raw != provider_raw {
        return Err(AgentLaunchError::Refused("agent-provider-catalogue-changed"));
    }
    model.recheck(&request, &settings.values, &policy)?;
    agent_launch_preflight::recheck(root, &model, &request, &policy, &host)?;
    Ok(host.preflight)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::types::Value;
    /// Configure the fixture's reviewer and child scope using the same public
    /// commands as operator attachment. An optional second task permits an
    /// independent departure after cancellation of the first task.
    fn attach_fixture_team(root: &Path, store: &mut crate::RootStore, work: &str, second: bool) -> i64 {
        use std::os::unix::fs::PermissionsExt;
        // The reviewer needs a recognized tool-free adapter and a saved route.
        // Keep its catalogue entry separate from the worker artifact under test.
        let planner = root.join("skynet_harness");
        std::fs::write(&planner, b"#!/bin/cat\nfixture planner is never executed\n").unwrap();
        std::fs::set_permissions(&planner, std::fs::Permissions::from_mode(0o700)).unwrap();
        let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
        let mut catalogue: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join(".swarm/providers.json")).unwrap()
        ).unwrap();
        let model = serde_json::json!({"model":"fixture-model", "effort":""});
        catalogue["providers"]["team-fixture"] = serde_json::json!({
            "command":planner, "args":["--model", "fixture-model"],
            "model_policy":{
                "version":1, "billing":"external", "work_level":"standard", "page_level":"simple",
                "levels":{"simple":model, "standard":model, "exigeant":model}
            }
        });
        directory.publish("providers.json", &serde_json::to_vec(&catalogue).unwrap()).unwrap();
        directory.close().unwrap();
        let mut revision = store.read_work(work).unwrap().revision;
        if second {
            let input = serde_json::json!({
                "schema_version":1, "event_id":"add-second-task", "expected_revision":revision,
                "id":"second", "title":"Second witness", "deliverable":"Report", "criteria":["Proof"]
            });
            revision = store.execute_external(work, "task.add", &serde_json::to_vec(&input).unwrap(),
                &mut crate::SystemEnvironment).unwrap().result.work.revision;
        }
        let mut assignments = std::collections::BTreeMap::new();
        for id in ["task", "second"].into_iter().take(if second { 2 } else { 1 }) {
            let input = serde_json::json!({
                "schema_version":1, "event_id":format!("authorize-{id}"), "expected_revision":revision,
                "id":id, "validation_policy":{"mode":"human"}
            });
            revision = store.execute_external(work, "task.update", &serde_json::to_vec(&input).unwrap(),
                &mut crate::SystemEnvironment).unwrap().result.work.revision;
            assignments.insert(id, "proof");
        }
        let input = serde_json::json!({
            "schema_version":1, "event_id":"team", "expected_revision":revision,
            "provider":"team-fixture", "level":"standard", "max_activations":2, "max_decisions":3,
            "max_review_calls":2, "max_tasks":assignments.len(), "task_scopes":assignments,
            "checks":{"req-1":[{
                "id":"fixture-planner-ready",
                "command":["python3", "-c", "import os; assert os.access('skynet_harness', os.X_OK)"],
                "inputs":["skynet_harness"],
                "justification":"Check executable setup of the owned fixture planner"
            }]}
        });
        store.execute_external(work, "planning.attach", &serde_json::to_vec(&input).unwrap(),
            &mut crate::SystemEnvironment).unwrap().result.work.revision
    }

    /// Build the fixture's exact manual launch request at the observed revision.
    fn fixture_launch(event: &str, task: &str, revision: i64) -> crate::Launch {
        crate::decode_launch(&serde_json::to_vec(&serde_json::json!({
            "schema_version":1, "event_id":event, "expected_revision":revision,
            "task_id":task, "provider":"fixture"
        })).unwrap()).unwrap()
    }

    /// Snapshot the admission-touching rows: agents, reservations, events, logs,
    /// work attempts. Not a full-schema dump; the refusal must change none of it.
    fn admission_snapshot(db: &rusqlite::Connection) -> Vec<(String, Vec<Vec<Value>>)> {
        let mut snapshot = Vec::new();
        for (table, columns, order) in [
            ("agents", "id,work_id,task_id,cwd,status,body", "id"),
            ("reservations", "agent_id,work_id,amount,state", "agent_id"),
            ("events", "id,kind,payload,request", "id"),
            ("agent_logs", "agent_id,kind,message", "seq"),
            ("works", "id,revision,body", "id"),
        ] {
            let mut statement = db
                .prepare(&format!(
                    "SELECT {columns} FROM {table} ORDER BY {order}"
                ))
                .unwrap();
            let width = statement.column_count();
            let rows: Vec<Vec<Value>> = statement
                .query_map([], |row| {
                    (0..width).map(|column| row.get(column)).collect()
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            snapshot.push((table.to_string(), rows));
        }
        snapshot
    }

    /// Advance only the saved Work revision after admission. The queued order
    /// must fail before provider execution, then a fresh admission must pass.
    #[test]
    fn swl_h01_revision_advanced() {
        check_superseded_order("agent-execution-context-stale", |work| work.revision += 1);
    }

    /// Replace only the latest attempt ID, leaving the revision guard satisfied.
    #[test]
    fn swl_h01_attempt_replaced() {
        check_superseded_order("agent-execution-attempt-stale", |work| {
            let task = work
                .tasks
                .as_mut()
                .unwrap()
                .iter_mut()
                .find(|t| t.id == "task")
                .unwrap();
            let attempt = task.attempts.as_mut().unwrap().last_mut().unwrap();
            assert_ne!(attempt.id, "replacement");
            attempt.id = "replacement".into();
        });
    }

    /// Exercise one fault in a private, already admitted fixture. Fail on any
    /// unexpected diagnostic, committed database change or provider marker.
    /// Recovery uses a second authorized task on the same Work, never a retry
    /// of the cancelled task without a decision. No model or live Root is used.
    fn check_superseded_order(expected: &str, inject: impl FnOnce(&mut crate::Work)) {
        use std::os::unix::fs::PermissionsExt;
        let root = crate::fixture_root("swl-h01-");
        let mut env = crate::SystemEnvironment;
        let mut store = crate::RootStore::initialize(&root, &mut env).unwrap();
        let work = store.execute_external("", "work.create", br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Title","objective":"Goal","scope":"Fixture","criteria":["Proof"]}"#, &mut env).unwrap().result.work.id;
        store.execute_external(&work, "task.add", br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Task","deliverable":"Report","criteria":["Proof"]}"#, &mut env).unwrap();

        let provider = root.join("fixture-provider");
        let marker = root.join("fixture-provider.started");
        std::fs::write(&provider, b"#!/bin/sh\necho started >> \"$0.started\"\n").unwrap();
        std::fs::set_permissions(&provider, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Prove the marker works with this executable before testing its absence.
        assert!(std::process::Command::new(&provider)
            .env_clear()
            .status()
            .unwrap()
            .success());
        assert_eq!(std::fs::read(&marker).unwrap(), b"started\n");
        std::fs::remove_file(&marker).unwrap();
        let dir = LocalDirectory::open(&root.join(".swarm")).unwrap();
        let catalogue = serde_json::json!({
            "schema_version": 1, "providers": {"fixture": {"command": provider, "args": []}}
        });
        dir.publish("providers.json", &serde_json::to_vec(&catalogue).unwrap())
            .unwrap();
        let revision = attach_fixture_team(&root, &mut store, &work, true);
        let db = rusqlite::Connection::open(root.join(".swarm/state.db")).unwrap();
        // The works update trigger calls this function; a raw connection lacks it.
        crate::register_identity_plan_projection(&db).unwrap();
        let admit = |store: &mut crate::RootStore, id: &str, task: &str, rev: i64| {
            let request = fixture_launch(id, task, rev);
            let result = store
                .prepare_agent_launch(&work, &request, false, &mut crate::SystemEnvironment)
                .unwrap();
            assert!(result.created);
            assert_eq!(result.agent.status, "queued");
            let tx = db.unchecked_transaction().unwrap();
            let prepared = inspect(
                &tx,
                &root,
                &dir,
                &store.settings().unwrap(),
                id,
                ExecutionStage::Queued,
            )
            .unwrap();
            assert_eq!(prepared.work.revision, rev + 1);
            assert_eq!(prepared.agent.task_id, task);
            tx.rollback().unwrap();
        };
        admit(&mut store, "session", "task", revision);
        let mut changed = store.read_work(&work).unwrap();
        inject(&mut changed);
        // Keep the SQL header and wire body consistent so decoding cannot mask the guard.
        assert_eq!(
            db.execute(
                "UPDATE works SET revision=?1,body=?2 WHERE id=?3 AND revision=?4",
                rusqlite::params![
                    changed.revision,
                    crate::encode_model(&changed).unwrap(),
                    &work,
                    revision + 1
                ],
            )
            .unwrap(),
            1
        );
        let before = admission_snapshot(&db);
        // Same observer connection detects commits by run_agent even outside
        // the five tables and selected columns of admission_snapshot.
        let version = || {
            db.query_row("PRAGMA main.data_version", [], |row| row.get::<_, i64>(0))
                .unwrap()
        };
        let prior = version();
        assert!(!marker.try_exists().unwrap());
        let error = store
            .run_agent("session")
            .err()
            .expect("obsolete order accepted");
        assert_eq!(error.code(), expected, "{error}");
        assert!(!marker.try_exists().unwrap());
        assert_eq!(version(), prior);
        assert_eq!(admission_snapshot(&db), before);

        let cancelled = store.cancel_queued_agent("session", &mut env).unwrap();
        assert_eq!(cancelled.status, "interrupted");
        let current = store.read_work(&work).unwrap().revision;
        assert!(current >= changed.revision);
        admit(&mut store, "readmit", "second", current);
        assert!(!marker.try_exists().unwrap());
        db.close().unwrap();
        dir.close().unwrap();
        store.close().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The actual full queued preflight passes before each injection. Supplying
    /// output observations before permission refuses without mutation; restoring
    /// only the isolated fixture bytes permits the same intention to recover.
    /// No child, extra attempt, budget reset or live database is involved.
    /// A valid admitted provider copy is the witness, then that actual admitted
    /// artifact is mutated in place before consumption: the retained recheck at
    /// the queued boundary must refuse with its exact typed code and no SQL
    /// mutation, and restoration must permit the same intention again. The
    /// provider is a test-owned copy, never an installed or shared binary; this
    /// is not an OS confinement, identity or acceptance proof.
    #[test]
    fn preflight_admitted_provider_artifact_mutation_refuses_before_consumption_and_recovers() {
        let root = crate::fixture_root("toolsubst81-");
        eprintln!("owned provider-substitution fixture: {}", root.display());
        let mut store =
            crate::RootStore::initialize(root.as_path(), &mut crate::SystemEnvironment).unwrap();
        let work=store.execute_external("","work.create",br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Title","objective":"Goal","scope":"Fixture","criteria":["Proof"]}"#,&mut crate::SystemEnvironment).unwrap().result.work.id;
        store.execute_external(&work,"task.add",br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Task","deliverable":"Report","criteria":["Proof"]}"#,&mut crate::SystemEnvironment).unwrap();
        // Test-owned provider copy under the fixture root; never /bin/cat.
        let provider_path = root.join("fixture-provider");
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider witness\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&provider_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let setup = LocalDirectory::open(&root.join(".swarm")).unwrap();
        let catalogue = format!(
            "{{\"schema_version\":1,\"providers\":{{\"fixture\":{{\"command\":\"{}\",\"args\":[]}}}}}}",
            provider_path.display()
        );
        setup
            .publish("providers.json", catalogue.as_bytes())
            .unwrap();
        setup.close().unwrap();
        let revision = attach_fixture_team(root.as_path(), &mut store, &work, false);
        let request = fixture_launch("session", "task", revision);
        // Valid admission precedes any mutation: the queued row exists and the
        // digest of the actual admitted artifact is frozen in its preflight scope.
        let launched = store.prepare_agent_launch(&work, &request, false, &mut crate::SystemEnvironment).unwrap();
        assert!(launched.created);
        assert_eq!(launched.agent.status, "queued");
        let admitted = launched
            .agent
            .preflight
            .expect("admission must retain its preflight receipt");
        assert_eq!(admitted.verdict, "compatible");
        assert!(!admitted.scope.is_empty());
        let settings = store.settings().unwrap();
        store.close().unwrap();
        let before = {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let before = admission_snapshot(&db);
            db.close().unwrap();
            before
        };
        let digest = crate::agent_launch_preflight::hash;
        let original_digest = digest(&std::fs::read(&provider_path).unwrap());
        // Observation before mutation: the queued recheck must accept the witness.
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            assert!(inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued
            )
            .is_ok());
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
        }
        // Mutate the admitted artifact in place, before any consumption attempt.
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider WITNESS MUTATED\n").unwrap();
        let mutated_digest = digest(&std::fs::read(&provider_path).unwrap());
        assert_ne!(original_digest, mutated_digest, "mutation must change bytes");
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            let result = inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued
            );
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("mutated admitted artifact consumed"),
            };
            let mut code: Option<String> = None;
            let mut current: Option<&(dyn std::error::Error + 'static)> = Some(&error);
            while let Some(error) = current {
                if let Some(error) = error.downcast_ref::<AgentLaunchError>() {
                    code = Some(error.code().to_string());
                }
                current = error.source();
            }
            // The queued-boundary inspector re-hashes the observed scope first; the
            // executable digest is part of it, so the consumer reports the changed
            // scope (agent-execution-preflight-changed). The retained-input recheck
            // beneath it reports agent-preflight-input-changed for the same mutation.
            assert_eq!(
                code.as_deref(),
                Some("agent-execution-preflight-changed"),
                "wrong refusal family for artifact mutation: {error}"
            );
        }
        // No SQL mutation from the refused consumption; the admission stays intact.
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let after = admission_snapshot(&db);
            db.close().unwrap();
            assert_eq!(after, before);
        }
        // Restore the exact original bytes: the same admitted intention revalidates.
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider witness\n").unwrap();
        assert_eq!(digest(&std::fs::read(&provider_path).unwrap()), original_digest);
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            assert!(inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued
            )
            .is_ok());
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
        }
        let _ = admitted.scope;
        std::fs::remove_dir_all(root).unwrap();
    }

    /// After the admitted artifact is mutated in place, the retained admission
    /// must be a dead end and the only legitimate continuations must be cancel
    /// (settling the stale intention) or a fresh admission binding the mutated
    /// bytes. Concretely: the queued-boundary inspector refuses the mutated
    /// consumption with its typed code and no SQL mutation; replaying the same
    /// event id returns the stale queued row unchanged (replay never
    /// re-observes, so it cannot heal the retained scope); a parallel fresh
    /// admission on the same workspace is refused (agent-launch-workspace-busy)
    /// while the stale row is still queued; cancelling settles the stale
    /// intention (agent interrupted/desired stop, task blocked with the
    /// interrupted outcome, attempt ended, work revision advanced, reservation
    /// released); a fresh task can then re-observe the current bytes. The
    /// original task requires a scoped retry decision. The new task commits with a different preflight scope; restoring the original bytes
    /// must then refuse the new agent's consumption (agent-execution-preflight-
    /// changed), proving the new admission bound the mutated digest, not the
    /// original one; the cancelled row itself can never be consumed (desired
    /// stop / terminal status). The provider is a test-owned copy under the
    /// fixture root, never an installed or shared binary; no child process,
    /// live database, identity or OS-confinement claim is involved, and this
    /// grants no execution permission.
    #[test]
    fn preflight_admitted_artifact_mutation_forces_fresh_admission_binding_mutated_digest() {
        use std::os::unix::fs::DirBuilderExt;
        use std::os::unix::fs::PermissionsExt;
        let root = crate::fixture_root("readmit82-");
        eprintln!("owned readmission fixture: {}", root.display());
        let mut store =
            crate::RootStore::initialize(root.as_path(), &mut crate::SystemEnvironment).unwrap();
        let work = store
            .execute_external(
                "",
                "work.create",
                br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Title","objective":"Goal","scope":"Fixture","criteria":["Proof"]}"#,
                &mut crate::SystemEnvironment,
            )
            .unwrap()
            .result
            .work
            .id;
        store
            .execute_external(
                &work,
                "task.add",
                br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Task","deliverable":"Report","criteria":["Proof"]}"#,
                &mut crate::SystemEnvironment,
            )
            .unwrap();
        // Test-owned provider copy under the fixture root; never /bin/cat.
        let provider_path = root.join("fixture-provider");
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider witness\n").unwrap();
        std::fs::set_permissions(
            &provider_path,
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let setup = LocalDirectory::open(&root.join(".swarm")).unwrap();
        let catalogue = format!(
            "{{\"schema_version\":1,\"providers\":{{\"fixture\":{{\"command\":\"{}\",\"args\":[]}}}}}}",
            provider_path.display()
        );
        setup.publish("providers.json", catalogue.as_bytes()).unwrap();
        setup.close().unwrap();
        let revision = attach_fixture_team(root.as_path(), &mut store, &work, true);
        let request = fixture_launch("session", "task", revision);
        let launched = store
            .prepare_agent_launch(&work, &request, false, &mut crate::SystemEnvironment)
            .unwrap();
        assert!(launched.created);
        assert_eq!(launched.agent.status, "queued");
        let original_scope = launched
            .agent
            .preflight
            .expect("admission must retain its preflight receipt")
            .scope;
        assert!(!original_scope.is_empty());
        let settings = store.settings().unwrap();
        let digest = crate::agent_launch_preflight::hash;
        let original_digest = digest(&std::fs::read(&provider_path).unwrap());
        // Mutate the admitted artifact in place before any consumption attempt.
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider WITNESS MUTATED\n")
            .unwrap();
        let mutated_digest = digest(&std::fs::read(&provider_path).unwrap());
        assert_ne!(original_digest, mutated_digest, "mutation must change bytes");
        // 1. The retained admission can no longer pass the queued boundary.
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            let result = inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued,
            );
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("mutated admitted artifact consumed by retained admission"),
            };
            let mut code: Option<String> = None;
            let mut current: Option<&(dyn std::error::Error + 'static)> = Some(&error);
            while let Some(error) = current {
                if let Some(error) = error.downcast_ref::<AgentLaunchError>() {
                    code = Some(error.code().to_string());
                }
                current = error.source();
            }
            assert_eq!(
                code.as_deref(),
                Some("agent-execution-preflight-changed"),
                "wrong refusal family for mutated retained admission: {error}"
            );
        }
        let before = {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let before = admission_snapshot(&db);
            db.close().unwrap();
            before
        };
        // 2. Replaying the same event id never re-observes: the stale queued row
        //    comes back unchanged, so the retained admission cannot heal itself.
        let replay = store
            .prepare_agent_launch(&work, &request, false, &mut crate::SystemEnvironment)
            .unwrap();
        assert!(!replay.created, "replay must not create a new admission");
        assert_eq!(replay.agent.id, "session");
        assert_eq!(replay.agent.status, "queued");
        assert_eq!(
            replay.agent.preflight.as_ref().map(|p| p.scope.as_str()),
            Some(original_scope.as_str()),
            "replay must return the retained scope unchanged"
        );
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let after = admission_snapshot(&db);
            db.close().unwrap();
            assert_eq!(after, before, "replay must mutate no recorded row");
        }
        // 3. A fresh admission on the same workspace is refused while the stale
        //    row is still queued: the lane is occupied, no parallel bypass.
        let bypass = fixture_launch("bypass", "second", revision + 1);
        {
            let mut db =
                rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let mut env = crate::SystemEnvironment;
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let result = crate::agent_launch::prepare(
                &mut db,
                crate::agent_launch::PreparationRoot {
                    root: root.as_path(),
                    dir: &directory,
                    settings: &settings,
                    fence: None,
                },
                &work,
                &bypass,
                false,
                &mut env,
            );
            directory.close().unwrap();
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("parallel admission bypassed the stale queued lane"),
            };
            assert_eq!(
                error.code(),
                "agent-launch-workspace-busy",
                "wrong refusal for parallel admission: {error}"
            );
        }
        // 4. Cancelling settles the stale intention; no bytes change anywhere.
        let mut store = crate::RootStore::open(root.as_path(), true).unwrap();
        let cancelled = store
            .cancel_queued_agent("session", &mut crate::SystemEnvironment)
            .unwrap();
        assert_eq!(cancelled.status, "interrupted");
        assert_eq!(cancelled.stop_kind, "operateur");
        assert_eq!(cancelled.desired, "stop");
        assert!(!cancelled.ended.is_empty());
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let after = admission_snapshot(&db);
            db.close().unwrap();
            // Same tables, but the settlement legitimately rewrote agents/works.
            let agents = &after[0].1;
            let rows = &before[0].1;
            assert_eq!(agents.len(), rows.len(), "no extra agent row may appear");
            let reservations = &after[1].1;
            assert!(
                reservations
                    .iter()
                    .all(|row| row[3] == Value::Text("released".into())),
                "cancellation must release every reservation: {reservations:?}"
            );
            let work_revision: i64 = match &after[4].1[0][1] {
                Value::Integer(v) => *v,
                other => panic!("unexpected work revision cell: {other:?}"),
            };
            assert_eq!(work_revision, revision + 2, "settlement must advance the work revision");
            let body = match &after[0].1[0][5] {
                Value::Text(t) => t.clone(),
                Value::Blob(t) => String::from_utf8(t.clone()).unwrap(),
                other => panic!("unexpected agent body cell: {other:?}"),
            };
            assert!(
                body.contains("Démarrage annulé avant prise en charge"),
                "cancelled agent must carry the settlement activity: {body}"
            );
        }
        // 5. The cancelled task needs a new orchestrator decision. The
        // independent task can acquire the released workspace and freeze the
        // mutated provider bytes at its own fresh admission.
        let retry = fixture_launch("retry-cancelled", "task", revision + 2);
        let mut retry_store = crate::RootStore::open(root.as_path(), true).unwrap();
        let error = retry_store.prepare_agent_launch(&work, &retry, false, &mut crate::SystemEnvironment)
            .err().expect("cancelled task cannot restart without authorization");
        assert!(error.to_string().contains("scoped-worker-retry-decision-required"), "{error}");
        retry_store.close().unwrap();
        let readmission_request = fixture_launch("readmit", "second", revision + 2);
        let readmitted = {
            let mut store = crate::RootStore::open(root.as_path(), true).unwrap();
            let outcome = store
                .prepare_agent_launch(
                    &work,
                    &readmission_request,
                    false,
                    &mut crate::SystemEnvironment,
                )
                .unwrap();
            store.close().unwrap();
            outcome
        };
        assert!(readmitted.created, "fresh admission must be created");
        assert_eq!(readmitted.agent.status, "queued");
        assert_ne!(readmitted.agent.id, cancelled.id);
        let new_scope = readmitted
            .agent
            .preflight
            .expect("fresh admission must retain its preflight receipt")
            .scope;
        assert_ne!(
            original_scope, new_scope,
            "fresh admission must bind the mutated bytes, not the original scope"
        );
        // The task moved blocked → running with a fresh recorded attempt owned
        // by the new admission's identity.
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let body: Vec<u8> = db
                .prepare("SELECT CAST(body AS BLOB) FROM works WHERE id=?")
                .unwrap()
                .query_row([&work], |row| row.get(0))
                .unwrap();
            db.close().unwrap();
            let body = String::from_utf8(body).unwrap();
            assert!(
                body.contains("\"status\":\"running\""),
                "fresh admission must move the task to running: {body}"
            );
        }
        // 6. Symmetry closure: restore the original bytes; the NEW admission's
        //    consumption must refuse, proving it bound the mutated digest.
        std::fs::write(&provider_path, b"#!/bin/cat\nfixture provider witness\n").unwrap();
        assert_eq!(digest(&std::fs::read(&provider_path).unwrap()), original_digest);
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            let result = inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "readmit",
                ExecutionStage::Queued,
            );
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("restored bytes must not satisfy the mutated binding"),
            };
            let mut code: Option<String> = None;
            let mut current: Option<&(dyn std::error::Error + 'static)> = Some(&error);
            while let Some(error) = current {
                if let Some(error) = error.downcast_ref::<AgentLaunchError>() {
                    code = Some(error.code().to_string());
                }
                current = error.source();
            }
            assert_eq!(
                code.as_deref(),
                Some("agent-execution-preflight-changed"),
                "wrong refusal family for restored bytes on new admission: {error}"
            );
        }
        // 7. The cancelled row can never be consumed again.
        {
            let db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
            let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            let result = inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued,
            );
            tx.rollback().unwrap();
            db.close().unwrap();
            directory.close().unwrap();
            assert!(result.is_err(), "cancelled admission must never be consumable");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preflight_output_claims_before_permission_refuse_and_recover() {
        use std::os::unix::fs::DirBuilderExt;
        let root = crate::fixture_root("facts79-");
        eprintln!("owned prestart metadata fixture: {}", root.display());
        let mut store =
            crate::RootStore::initialize(root.as_path(), &mut crate::SystemEnvironment).unwrap();
        let work=store.execute_external("","work.create",br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Title","objective":"Goal","scope":"Fixture","criteria":["Proof"]}"#,&mut crate::SystemEnvironment).unwrap().result.work.id;
        store.execute_external(&work,"task.add",br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Task","deliverable":"Report","criteria":["Proof"]}"#,&mut crate::SystemEnvironment).unwrap();
        let setup = LocalDirectory::open(&root.join(".swarm")).unwrap();
        setup
            .publish(
                "providers.json",
                br#"{"schema_version":1,"providers":{"fixture":{"command":"/bin/cat","args":[]}}}"#,
            )
            .unwrap();
        setup.close().unwrap();
        let revision = attach_fixture_team(root.as_path(), &mut store, &work, false);
        let request = fixture_launch("session", "task", revision);
        store
            .prepare_agent_launch(&work, &request, false, &mut crate::SystemEnvironment)
            .unwrap();
        let settings = store.settings().unwrap();
        store.close().unwrap();
        let directory = LocalDirectory::open(&root.as_path().join(".swarm")).unwrap();
        let mut db = rusqlite::Connection::open(root.as_path().join(".swarm/state.db")).unwrap();
        let original: Vec<u8> = db
            .query_row(
                "SELECT CAST(body AS BLOB) FROM agents WHERE id='session'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let work_before: Vec<u8> = db
            .query_row(
                "SELECT CAST(body AS BLOB) FROM works WHERE id=?",
                [&work],
                |r| r.get(0),
            )
            .unwrap();
        let logs_before: i64 = db
            .query_row("SELECT count(*) FROM agent_logs", [], |r| r.get(0))
            .unwrap();
        for (key, value) in [
            (
                "usage",
                serde_json::json!({"input_tokens":0,"output_tokens":0,"source":"claimed","scope":"claimed","at":"2026-10-19T00:00:00Z"}),
            ),
            (
                "reported_model",
                serde_json::json!({"model":"claimed","source":"claimed","at":"2026-10-19T00:00:00Z"}),
            ),
            (
                "native_provider_facts",
                serde_json::json!({"schema_version":1,"source":"claimed","usage_state":"observed"}),
            ),
        ] {
            let tx = db.transaction().unwrap();
            assert!(inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued
            )
            .is_ok());
            tx.rollback().unwrap();
            let mut body: serde_json::Value = serde_json::from_slice(&original).unwrap();
            body[key] = value;
            let injected = serde_json::to_vec(&body).unwrap();
            db.execute("UPDATE agents SET body=? WHERE id='session'", [&injected])
                .unwrap();
            let tx = db.transaction().unwrap();
            let result = inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued,
            );
            assert!(
                matches!(
                    result,
                    Err(AgentLaunchError::Refused("agent-execution-already-owned"))
                ),
                "{key}"
            );
            tx.rollback().unwrap();
            let retained: Vec<u8> = db
                .query_row(
                    "SELECT CAST(body AS BLOB) FROM agents WHERE id='session'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(retained, injected);
            let work_after: Vec<u8> = db
                .query_row(
                    "SELECT CAST(body AS BLOB) FROM works WHERE id=?",
                    [&work],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(work_after, work_before);
            let logs_after: i64 = db
                .query_row("SELECT count(*) FROM agent_logs", [], |r| r.get(0))
                .unwrap();
            assert_eq!(logs_after, logs_before);
            db.execute("UPDATE agents SET body=? WHERE id='session'", [&original])
                .unwrap();
            let tx = db.transaction().unwrap();
            assert!(inspect(
                &tx,
                root.as_path(),
                &directory,
                &settings,
                "session",
                ExecutionStage::Queued
            )
            .is_ok());
            tx.rollback().unwrap();
        }
        db.close().unwrap();
        directory.close().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
