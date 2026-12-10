//! Durable native terminal observations. Private local storage is a trust boundary,
//! not a cryptographic identity: a same-UID writer can alter files and the database.
#![cfg(target_os = "linux")]
use crate::{
    agent_execution_store as store, local_storage::LocalDirectory, Agent, AgentLaunchError, GoRaw,
    RootStoreError,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{error::Error, path::Path};

/// Serializable observation projection built from the owned provider stream.
/// Replay preserves canonical absence and opaque history; no requested route,
/// authenticated model, invoice or new authorization is inferred.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompletionFacts {
    usage: Option<Box<crate::Usage>>,
    reported_model: Option<Box<crate::ReportedModel>>,
    raw: GoRaw,
}
impl CompletionFacts {
    /// Freeze actual stream facts before final persistence. Encoding failures
    /// retain their cause; opaque data uses its persisted wire spelling before exact
    /// Agent/journal replay comparison. This does not deserialize public Agent assertions.
    pub(crate) fn observe(
        facts: &crate::agent_provider_facts::ProviderFactsSnapshot,
    ) -> Result<Self, AgentLaunchError> {
        Ok(Self {
            usage: facts.usage.clone().map(Box::new),
            reported_model: facts.reported_model.clone().map(Box::new),
            raw: crate::model_wire::persisted_raw(facts)
                .map_err(|e| AgentLaunchError::caused("agent-provider-facts-encoding", e))?,
        })
    }
    /// Restore the frozen provider projection, including absent canonical facts.
    /// Caller already owns or validates the durable receipt, never a public body.
    pub(crate) fn apply(&self, agent: &mut Agent) {
        agent.usage = self.usage.clone();
        agent.reported_model = self.reported_model.clone();
        agent.native_provider_facts = Some(self.raw.clone());
    }
}
/// Version1 is a file-format invariant, not retention or execution policy.
/// Receipts are create-only and retained after success for idempotent inspection.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema_version: i64,
    directory: (u64, u64),
    expected: Agent,
    incomplete_output: bool,
    exit_code: Option<i64>,
    failed: bool,
    interrupted: bool,
    stop_kind: Option<String>,
    reserved: store::ReservationReceipt,
    may_have_started: bool,
    progress: crate::AgentProgress,
    details: GoRaw,
    public_reply: String,
    facts: CompletionFacts,
}
/// Hash only the identifier for a fixed safe filename. This binds naming, not
/// authenticity; root inode and full Agent snapshot are independently checked.
fn name(id: &str) -> String {
    format!("native-completion-{:x}.json", Sha256::digest(id.as_bytes()))
}
/// Publish reaped-process observations before any final SQL write. Atomic private
/// create-only publication synchronizes bytes and directory; existing receipts
/// never get overwritten. IO/codec/durability uncertainty stays explicit. If both
/// this storage and SQL fail, terminal durability cannot be guaranteed.
pub(crate) fn persist(
    directory: &LocalDirectory,
    expected: &Agent,
    receipt: &store::Completion<'_>,
    incomplete_output: bool,
) -> Result<(), RootStoreError> {
    let journal = Journal {
        schema_version: 1,
        directory: directory.identity().map_err(RootStoreError::Storage)?,
        expected: expected.clone(),
        incomplete_output,
        exit_code: receipt.exit_code,
        failed: receipt.failed,
        interrupted: receipt.interrupted,
        stop_kind: receipt.stop_kind.map(str::to_owned),
        reserved: receipt.reserved.clone(),
        may_have_started: receipt.may_have_started,
        progress: receipt.progress.clone(),
        details: receipt.details.clone(),
        public_reply: receipt.public_reply.into(),
        facts: CompletionFacts {
            usage: receipt.facts.usage.clone(),
            reported_model: receipt.facts.reported_model.clone(),
            raw: receipt.facts.raw.clone(),
        },
    };
    let bytes = serde_json::to_vec(&journal).map_err(|e| {
        RootStoreError::Launch(Box::new(AgentLaunchError::caused(
            "agent-completion-journal-encoding",
            e,
        )))
    })?;
    directory
        .publish_new_with_fault(
            &name(&expected.id),
            &bytes,
            crate::local_storage::AtomicStorageFault::None,
        )
        .map_err(RootStoreError::Storage)
}
/// Establish original supervisor absence on the same host/boot/PID namespace.
/// PID reuse is checked by start stamp. Missing/zombie is absence; permission,
/// malformed procfs or unknown host refuses. Observation grants no signal rights.
fn departed(expected: &Agent) -> Result<(), AgentLaunchError> {
    let current = crate::SupervisorIdentity::current()
        .map_err(|e| AgentLaunchError::caused("agent-completion-supervisor-observation", e))?;
    if expected.host != current.host() || expected.supervisor_identity.is_empty() {
        return Err(AgentLaunchError::Refused(
            "agent-completion-supervisor-host-mismatch",
        ));
    }
    let pid = u32::try_from(expected.supervisor_pid)
        .map_err(|e| AgentLaunchError::caused("agent-completion-supervisor-pid-invalid", e))?;
    match crate::observe_linux_process(pid) {
        Ok(live) if live.process_stamp() != expected.supervisor_identity => Ok(()),
        Ok(_) => Err(AgentLaunchError::Refused(
            "agent-completion-supervisor-still-live",
        )),
        Err(error) if error.confirms_absence() => Ok(()),
        Err(error) => Err(AgentLaunchError::caused(
            "agent-completion-supervisor-observation",
            error,
        )),
    }
}
/// Transaction-local ownership proof for journal replay. Compare every persisted
/// Agent field except an allowed stop intention; newer attempts/state refuse.
/// This permits settlement only after original owner departure, never by dead PID
/// alone. Called exclusively after receipt/root binding in recover().
pub(crate) fn recovery_owner(
    tx: &rusqlite::Transaction<'_>,
    expected: &Agent,
) -> Result<(Agent, Vec<u8>), AgentLaunchError> {
    let epoch: i64 = tx.query_row("PRAGMA main.user_version", [], |row| row.get(0))?;
    if epoch != crate::RECORDED_COMMAND_SCHEMA_VERSION {
        return Err(AgentLaunchError::Refused("storage_version_conflict"));
    }
    departed(expected)?;
    let current =
        crate::read_agent(tx, &expected.id).map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    crate::agent_store::verify_agent_ownership(tx, &current)
        .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    let mut comparable = current.clone();
    comparable.desired = expected.desired.clone();
    if comparable != *expected
        || !matches!(current.status.as_str(), "starting" | "running")
        || !matches!(current.desired.as_str(), "" | "stop")
        || current.native_execution_result.is_some()
    {
        return Err(AgentLaunchError::Refused(
            "agent-completion-current-state-changed",
        ));
    }
    let raw = crate::agent_launch::query(
        tx,
        "SELECT CAST(body AS BLOB) FROM main.agents WHERE id=?",
        [&expected.id],
        |rows| {
            Ok(rows
                .next()?
                .ok_or(AgentLaunchError::Refused("agent-execution-missing"))?
                .get(0)?)
        },
    )?;
    Ok((current, raw))
}
/// Read the exact retained v1 original and Root binding, preserving missing,
/// codec/IO/identity causes. No recovery, signal, budget or state change occurs.
fn read_journal(directory: &LocalDirectory, id: &str) -> Result<(Journal, Vec<u8>), RootStoreError> {
    let bytes = directory.read(&name(id)).map_err(|error| {
        let missing = error.cleanup.is_none()
            && error
                .source()
                .and_then(|e| e.downcast_ref::<rustix::io::Errno>())
                .is_some_and(|e| *e == rustix::io::Errno::NOENT);
        RootStoreError::Launch(Box::new(AgentLaunchError::caused(
            if missing {
                "agent-completion-journal-missing"
            } else {
                "agent-completion-journal-read"
            },
            error,
        )))
    })?;
    let journal: Journal = swarm_wire_json::decode(&bytes).map_err(|e| {
        RootStoreError::Launch(Box::new(AgentLaunchError::caused(
            "agent-completion-journal-invalid",
            e,
        )))
    })?;
    if journal.schema_version != 1
        || journal.expected.id != id
        || journal.directory != directory.identity().map_err(RootStoreError::Storage)?
    {
        return Err(RootStoreError::Refused(
            "agent-completion-journal-binding-invalid",
        ));
    }
    Ok((journal, bytes))
}
/// Shared exact terminal Agent/reservation/FIFO projection used by recovery and
/// readonly worker evidence. Caller checked the original ID/Root and owns its SQL
/// snapshot. After matching the original process receipt and reservation, v3 also
/// requires the exact released turn history; missing proof never becomes successful
/// terminal replay or planner evidence. Legacy/manual semantics remain unchanged.
/// All causes survive, no current consent is required and no write, new ownership,
/// expiry, process start or task acceptance follows from this observation.
fn verify_terminal(db: &rusqlite::Connection, journal: &Journal, current: &Agent) -> Result<(), RootStoreError> {
    verify_terminal_shape(db, journal, current, false)
}
/// [`verify_terminal`] for either settlement shape. With `operator_closure`
/// the expected row is the one an operator closure records: never `completed`
/// (an incomplete original is a failure even when the leader exit was lost)
/// and the fixed closure activity. Every other field, the ownership, the
/// reservation projection and the workspace release are checked identically.
fn verify_terminal_shape(db: &rusqlite::Connection, journal: &Journal, current: &Agent, operator_closure: bool) -> Result<(), RootStoreError> {
    if !matches!(current.status.as_str(), "completed" | "failed" | "interrupted") {
        return Err(RootStoreError::Refused("agent-completion-terminal-state-required"));
    }
    let mut expected = journal.expected.clone();
    expected.desired = current.desired.clone();
    expected.status = if journal.interrupted || current.desired == "stop" {
        "interrupted"
    } else if journal.failed || operator_closure {
        "failed"
    } else {
        "completed"
    }
    .into();
    expected.exit_code = journal.exit_code.map(Box::new);
    expected.ended = current.ended.clone();
    expected.heartbeat = current.ended.clone();
    expected.progress = journal.progress.clone();
    expected.reply = journal.public_reply.clone();
    expected.native_execution_result = Some(journal.details.clone());
    // Settlement clears the live heartbeat projection. Its frozen snapshot
    // remains in the original and is not valid on a terminal Agent.
    expected.native_task_actions = None;
    journal.facts.apply(&mut expected);
    expected.activity = if operator_closure {
        store::OPERATOR_CLOSURE_ACTIVITY
    } else {
        "Processus récolté ; tâche non acceptée, validation requise"
    }
    .into();
    if expected.status == "interrupted" {
        expected.stop_kind = if current.desired == "stop" {
            "operateur".into()
        } else {
            journal.stop_kind.clone().ok_or(RootStoreError::Refused(
                "agent-execution-stop-cause-missing",
            ))?
        };
    }
    if current != &expected || current.ended.is_empty() {
        return Err(RootStoreError::Refused(
            "agent-completion-current-state-changed",
        ));
    }
    crate::agent_store::verify_agent_ownership(db, current)
        .map_err(RootStoreError::Agent)?;
    let mut reservation = journal.reserved.clone();
    if let Some((_, _, state)) = reservation.as_mut() {
        if state == "reserved" {
            *state = if journal.may_have_started {
                "estimated"
            } else {
                "released"
            }
            .into();
        }
    }
    if store::reservation(db, &current.id).map_err(|e| RootStoreError::Launch(Box::new(e)))?
        != reservation
    {
        return Err(RootStoreError::Refused(
            "agent-completion-reservation-changed",
        ));
    }
    crate::root_store::mission_agent::verify_terminal_workspace(db, current)
        .map_err(|cause| RootStoreError::Launch(Box::new(cause)))?;
    Ok(())
}
/// Private controller facts; missing legacy observations stay unknown. Additional
/// diagnostic fields are ignored by this projection, never promoted to a grant.
#[derive(Deserialize)]
struct WaitFacts {
    schema_version: i64,
    kernel_reaped: Option<bool>,
    workspace_release_confirmed: Option<bool>,
    recovery_required: Option<bool>,
    output_complete: Option<bool>,
    gate_release_attempted: Option<bool>,
    provider_may_have_started: Option<bool>,
    private_gate_eof: Option<bool>,
    private_gate_invalid: Option<bool>,
    pre_exec_failure: Option<GoRaw>,
}
/// Readonly original coordinates. Full Agent remains internal; safe projections
/// may expose IDs/outcome/hash, never raw prompt, capture, host or PID stamps.
pub(crate) struct TerminalObservation {
    pub agent: Agent,
    pub receipt_sha256: String,
    pub output_complete: bool,
    pub provider_may_have_started: bool,
}
/// Validate original kernel reap, workspace release, private gate and native
/// provenance independently of the current SQL terminal projection. Recovery uses
/// the same proof BEFORE any settlement; observation additionally checks terminal
/// rows. Malformed/unknown facts refuse, even if the original owner is still live.
fn verify_original_facts(journal: &Journal) -> Result<WaitFacts, RootStoreError> {
    let facts: WaitFacts = swarm_wire_json::decode(journal.details.0.get().as_bytes()).map_err(|e|
        RootStoreError::Launch(Box::new(AgentLaunchError::caused("agent-completion-wait-format", e))))?;
    if facts.schema_version != 1 || facts.kernel_reaped != Some(true) || facts.workspace_release_confirmed != Some(true)
        || facts.recovery_required != Some(false) || journal.incomplete_output || facts.output_complete.is_none() {
        return Err(RootStoreError::Refused("agent-completion-wait-not-confirmed"));
    }
    if facts.private_gate_eof != Some(true) || facts.private_gate_invalid != Some(false)
        || facts.provider_may_have_started != Some(journal.may_have_started)
        || if journal.may_have_started { facts.gate_release_attempted != Some(true) || facts.pre_exec_failure.is_some() }
           else { facts.pre_exec_failure.is_none() } {
        return Err(RootStoreError::Refused("agent-completion-gate-not-confirmed"));
    }
    let original = &journal.expected;
    if original.role != "worker" || original.child_pid < 1 || original.supervisor_pid < 1
        || original.child_identity.is_empty() || original.supervisor_identity.is_empty() || original.host.is_empty() {
        return Err(RootStoreError::Refused("agent-completion-physical-origin-required"));
    }
    let snapshot = original.native_execution.as_ref().ok_or(RootStoreError::Refused("agent-completion-native-origin-required"))?;
    let snapshot = crate::decode_agent_execution_snapshot(snapshot.0.get().as_bytes()).map_err(|e|
        RootStoreError::Launch(Box::new(AgentLaunchError::caused("agent-completion-native-origin", e))))?;
    if snapshot.context_sha256 != crate::provider_configuration::configuration_digest(original.prompt.as_bytes())
        || journal.may_have_started && snapshot.phase != crate::AgentExecutionPhase::PermissionRecorded {
        return Err(RootStoreError::Refused("agent-completion-native-origin-changed"));
    }
    Ok(facts)
}
/// Verify actual terminal native observations in the caller transaction without
/// invoking recovery or mutating history. Requires known reap/release and gate
/// disposition, matching full Agent/ownership/reservation and native snapshot.
/// Explicit logical output failure can be observed for correction, never quality
/// acceptance; unknown wait/drain/owner remains refusal regardless of PID/lease.
/// A terminal Agent carrying the operator-closure activity is verified by
/// [`verify_operator_closed`] instead: a failed attempt closed by the operator,
/// whose original need not have complete output, gate disposition or snapshot.
/// Reads the complete original under the existing store contract; no aggregate
/// memory bound or hostile same-UID writer protection is established.
pub(crate) fn observe_terminal(db: &rusqlite::Connection, directory: &LocalDirectory, id: &str) -> Result<TerminalObservation, RootStoreError> {
    if db.is_autocommit() { return Err(RootStoreError::Refused("agent-completion-observation-transaction-required")); }
    let (journal, bytes) = read_journal(directory, id)?;
    let current = crate::read_agent(db, id);
    // An operator closure is its own terminal shape: its original may lack
    // complete output, gate disposition or an execution snapshot.
    if let Ok(closed) = current.as_ref().map(|agent| agent.activity == store::OPERATOR_CLOSURE_ACTIVITY) {
        if closed {
            let current = current.map_err(RootStoreError::Agent)?;
            let receipt_sha256 = format!("{:x}", Sha256::digest(&bytes));
            let output_complete = verify_operator_closed(db, &journal, &current, &receipt_sha256)?;
            return Ok(TerminalObservation { agent: current, receipt_sha256, output_complete,
                provider_may_have_started: journal.may_have_started });
        }
    }
    let facts = verify_original_facts(&journal)?;
    let current = current.map_err(RootStoreError::Agent)?;
    verify_terminal(db, &journal, &current)?;
    Ok(TerminalObservation { agent: current, receipt_sha256: format!("{:x}", Sha256::digest(&bytes)),
        output_complete: facts.output_complete.ok_or(RootStoreError::Refused("agent-completion-output-observation-required"))?,
        provider_may_have_started: journal.may_have_started })
}
/// Postcondition of an operator closure, run inside its transaction: the
/// terminal Agent just written must be readable by [`observe_terminal`], the
/// reader behind planner context, retry input and planning attachment, and
/// that reader must return exactly this Agent. Purpose: a closure that later
/// flows cannot read would leave its task with no supported way forward, so
/// it is refused instead of recorded; the rehearsal exercises the same check
/// on the real rows. Inputs: the closure transaction, the project root, the
/// settled Agent. Errors: `agent-closure-observation-directory`,
/// `agent-closure-observation` with the reader's cause, and
/// `agent-closure-observation-changed`. Effects: reads only. Limits: it does
/// not build a planner context; task, attempt and end-event consistency are
/// the settlement's own shared producers.
pub(crate) fn verify_closure_observable(tx: &rusqlite::Connection, root: &Path, agent: &Agent) -> Result<(), AgentLaunchError> {
    let directory = LocalDirectory::open(&root.join(".swarm"))
        .map_err(|e| AgentLaunchError::caused("agent-closure-observation-directory", e))?;
    let observed = match observe_terminal(tx, &directory, &agent.id) {
        Ok(observation) if observation.agent == *agent => Ok(()),
        Ok(_) => Err(AgentLaunchError::Refused("agent-closure-observation-changed")),
        Err(cause) => Err(AgentLaunchError::caused("agent-closure-observation", cause)),
    };
    crate::agent_launch_error::finish(
        observed,
        directory.close().map_err(|e| AgentLaunchError::caused("agent-closure-observation-directory", e)),
    )
}
/// Replay an owned durable complete-output receipt under current saved SQLite
/// settings. Missing/foreign/stale/incomplete receipts refuse, with no relaunch,
/// refund or task acceptance. Original causes remain available. Already recorded
/// matching terminal facts return from an explicit coherent read transaction, so
/// output failure can be retried. Read/finalize/rollback and settings-release
/// errors remain distinct; the storage reservation alone is not a SQL snapshot.
pub(crate) fn recover(
    db: &mut rusqlite::Connection,
    root: &Path,
    directory: &LocalDirectory,
    id: &str,
) -> Result<Agent, RootStoreError> {
    let (journal, _) = read_journal(directory, id)?;
    recover_original(db, root, directory, id, journal, None)
}

/// Observe an original completion for a registered automatic worker, then recover
/// only after actual owner departure and a current transaction-local mission fence.
/// Missing original or a still-live owner is explicit waiting with its typed cause,
/// never a terminal/permission claim. Invalid originals and all other errors refuse.
/// No queued cancellation, provider invocation, process signal or new attempt occurs.
pub(crate) fn recover_under_mission(
    db: &mut rusqlite::Connection, root: &Path, directory: &LocalDirectory,
    id: &str, fence: &dyn crate::work_engine::MutationFence,
) -> Result<crate::MissionWorkerRecovery, RootStoreError> {
    let journal=match read_journal(directory,id) {
        Ok((journal,_))=>journal,
        Err(error) if matches!(&error,RootStoreError::Launch(cause)
            if matches!(cause.as_ref(),AgentLaunchError::Cause{code:"agent-completion-journal-missing",..})) => {
                return Ok(crate::MissionWorkerRecovery::Waiting { reason:"completion-original-pending",cause:error });
            }
        Err(error)=>return Err(error),
    };
    verify_original_facts(&journal)?;
    match departed(&journal.expected) {
        Ok(())=>{},
        Err(error @ AgentLaunchError::Refused("agent-completion-supervisor-still-live"))=>{
            return Ok(crate::MissionWorkerRecovery::Waiting { reason:"completion-owner-still-live",cause:RootStoreError::Launch(Box::new(error)) });
        }
        Err(error)=>return Err(RootStoreError::Launch(Box::new(error))),
    }
    recover_original(db,root,directory,id,journal,Some(fence))
        .map(|agent|crate::MissionWorkerRecovery::Finalized { agent: Box::new(agent) })
}

/// Share journal decoding/settlement across explicit manual and mission recovery.
/// The optional live fence applies inside each SQL snapshot/settlement, not merely
/// before callback admission. Original terminal replay stays idempotent; every
/// failure retains its cause and any uncertain/recorded effect through retry/close.
fn recover_original(
    db: &mut rusqlite::Connection, root: &Path, directory: &LocalDirectory,
    id: &str, journal: Journal, fence: Option<&dyn crate::work_engine::MutationFence>,
) -> Result<Agent, RootStoreError> {
    if journal.incomplete_output {
        return Err(RootStoreError::Refused(
            "agent-completion-output-recovery-required",
        ));
    }
    let receipt = store::Completion {
        exit_code: journal.exit_code,
        failed: journal.failed,
        interrupted: journal.interrupted,
        stop_kind: journal.stop_kind.as_deref(),
        reserved: &journal.reserved,
        may_have_started: journal.may_have_started,
        progress: &journal.progress,
        details: &journal.details,
        public_reply: &journal.public_reply,
        facts: &journal.facts,
    };
    crate::agent_storage_retry::execute(db, directory, true, |db, settings| {
        let current = crate::read_agent(db, id).map_err(RootStoreError::Agent)?;
        if matches!(
            current.status.as_str(),
            "completed" | "failed" | "interrupted"
        ) {
            // The settings reservation does not open a SQL transaction. Reread
            // Agent and all terminal/FIFO proof in one explicit read snapshot.
            let behavior=if fence.is_some(){rusqlite::TransactionBehavior::Immediate}else{rusqlite::TransactionBehavior::Deferred};
            let mut tx = db.transaction_with_behavior(behavior).map_err(RootStoreError::Sql)?;
            let observed = (|| {
                if let Some(fence)=fence {
                    let now=crate::system_timestamp().map_err(|e|RootStoreError::Runtime(crate::RuntimeError::new(crate::RuntimeOperation::Platform,e)))?;
                    fence.check(&tx,&journal.expected.work_id,&now).map_err(RootStoreError::Mutation)?;
                }
                let current = crate::read_agent(&tx, id).map_err(RootStoreError::Agent)?;
                verify_terminal(&tx, &journal, &current)?;
                Ok(current)
            })();
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            return crate::root_store::finished(observed, tx.rollback().map_err(RootStoreError::Sql));
        }
        match fence {
            Some(fence)=>store::complete_recovered_fenced(db,root,settings,&journal.expected,&receipt,fence),
            None=>store::complete_recovered(db, root, settings, &journal.expected, &receipt),
        }.map_err(|e| RootStoreError::Launch(Box::new(e)))
    })
}

/// Name of the only absence proof an operator closure admits.
pub(crate) const PREVIOUS_BOOT: &str = "previous-boot";
/// The operator decision carried into the settlement: the digest of the exact
/// original journal it was bound to, and the engine-observed operator.
pub(crate) struct OperatorClosure {
    pub receipt_sha256: String,
    pub operator: String,
    /// True runs the whole settlement and rolls it back: nothing persists.
    pub rehearsal: bool,
}
impl OperatorClosure {
    /// Incident log detail. Stable fields only: proof kind, receipt digest and
    /// observed operator; no path, prompt, capture or original error text.
    pub(crate) fn log_message(&self) -> String {
        format!(
            "closure=operator proof={PREVIOUS_BOOT} receipt_sha256={} operator={}",
            self.receipt_sha256, self.operator
        )
    }
}
/// Split the recorded `hostname:boot:namespace` tuple. The namespace link text
/// itself contains a colon, so only the first two separators are structural.
fn host_parts(host: &str) -> Option<(&str, &str, &str)> {
    let (name, rest) = host.split_once(':')?;
    let (boot, namespace) = rest.split_once(':')?;
    (!name.is_empty() && !boot.is_empty() && !namespace.is_empty()).then_some((name, boot, namespace))
}
/// Decide whether a recorded host tuple belongs to an earlier boot of the
/// current host. Same hostname and PID namespace with a different boot id is
/// the proof; the same boot refuses (`agent-closure-owner-same-boot`: the
/// supervisor or a descendant may still run, `agent reconcile` owns that case);
/// any other difference or a malformed tuple refuses
/// (`agent-closure-owner-host-foreign`). Pure comparison, no IO. Limit: two
/// machines sharing a hostname and a Root are indistinguishable here, which is
/// why the closure also needs the explicit operator request.
fn previous_boot_between(recorded: &str, current: &str) -> Result<(), AgentLaunchError> {
    let (Some(old), Some(now)) = (host_parts(recorded), host_parts(current)) else {
        return Err(AgentLaunchError::Refused("agent-closure-owner-host-foreign"));
    };
    if old.0 != now.0 || old.2 != now.2 {
        return Err(AgentLaunchError::Refused("agent-closure-owner-host-foreign"));
    }
    if old.1 == now.1 {
        return Err(AgentLaunchError::Refused("agent-closure-owner-same-boot"));
    }
    Ok(())
}
/// Establish that the original supervisor belonged to an earlier boot of this
/// host. Observation failure keeps its cause; nothing is signalled or written.
fn previous_boot(expected: &Agent) -> Result<(), AgentLaunchError> {
    let current = crate::SupervisorIdentity::current()
        .map_err(|e| AgentLaunchError::caused("agent-closure-host-observation", e))?;
    if expected.supervisor_identity.is_empty() || expected.supervisor_pid < 1 {
        return Err(AgentLaunchError::Refused("agent-closure-owner-host-foreign"));
    }
    previous_boot_between(&expected.host, current.host())
}
/// Transaction-local owner proof for an operator closure. Purpose: bind the
/// current Agent row to the original journal before the settlement writes.
/// Inputs: the journal's expected Agent and its receipt. Output: the current
/// Agent and its exact stored bytes. Refusals: schema epoch, owner not from an
/// earlier boot, a mission-bound or non-worker Agent
/// (`agent-closure-manual-worker-required`), and any current row that is
/// neither the journal's original (`starting`/`running`, no result yet) nor
/// the exact quarantine projection of that original (`stopping`)
/// (`agent-completion-current-state-changed`); a terminal Agent refuses with
/// `agent-closure-active-agent-required`. Effects: reads only. Limits: no
/// process observation beyond the boot comparison, no authority check on the
/// caller.
pub(crate) fn closure_owner(
    tx: &rusqlite::Transaction<'_>,
    expected: &Agent,
    receipt: &store::Completion<'_>,
) -> Result<(Agent, Vec<u8>), AgentLaunchError> {
    let epoch: i64 = tx.query_row("PRAGMA main.user_version", [], |row| row.get(0))?;
    if epoch != crate::RECORDED_COMMAND_SCHEMA_VERSION {
        return Err(AgentLaunchError::Refused("storage_version_conflict"));
    }
    previous_boot(expected)?;
    let current =
        crate::read_agent(tx, &expected.id).map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    crate::agent_store::verify_agent_ownership(tx, &current)
        .map_err(|e| AgentLaunchError::caused(e.code(), e))?;
    if matches!(current.status.as_str(), "completed" | "failed" | "interrupted") {
        return Err(AgentLaunchError::Refused("agent-closure-active-agent-required"));
    }
    if current.role != "worker"
        || current.native_mission.is_some()
        || !matches!(current.origin.as_str(), "" | "operateur")
    {
        return Err(AgentLaunchError::Refused("agent-closure-manual-worker-required"));
    }
    let mut original = expected.clone();
    original.desired = current.desired.clone();
    let bound = match current.status.as_str() {
        "starting" | "running" => {
            current == original && current.native_execution_result.is_none()
        }
        "stopping" => {
            // Exact projection written by store::quarantine on this original.
            let mut quarantined = original.clone();
            quarantined.status = "stopping".into();
            quarantined.heartbeat = current.heartbeat.clone();
            quarantined.activity = store::QUARANTINE_ACTIVITY.into();
            quarantined.progress = receipt.progress.clone();
            quarantined.native_execution_result = Some(receipt.details.clone());
            quarantined.native_task_actions = None;
            receipt.facts.apply(&mut quarantined);
            current == quarantined
        }
        _ => false,
    };
    if !bound || !matches!(current.desired.as_str(), "" | "stop") {
        return Err(AgentLaunchError::Refused(
            "agent-completion-current-state-changed",
        ));
    }
    let raw = crate::agent_launch::query(
        tx,
        "SELECT CAST(body AS BLOB) FROM main.agents WHERE id=?",
        [&expected.id],
        |rows| {
            Ok(rows
                .next()?
                .ok_or(AgentLaunchError::Refused("agent-execution-missing"))?
                .get(0)?)
        },
    )?;
    Ok((current, raw))
}
/// Read the original a closure may bind to and check what the journal alone
/// establishes: a recorded failure (failed process or incomplete output) and a
/// confirmed kernel reap of the owned leader. A successful original refuses
/// (`agent-closure-failed-original-required`); an unconfirmed reap refuses
/// (`agent-closure-reap-not-confirmed`). Returns the journal and its digest.
fn closure_original(directory: &LocalDirectory, id: &str) -> Result<(Journal, String), RootStoreError> {
    let (journal, bytes) = read_journal(directory, id)?;
    closure_facts(&journal)?;
    Ok((journal, format!("{:x}", Sha256::digest(&bytes))))
}
/// What the journal alone must establish for an operator closure, before the
/// closure and again when its terminal Agent is observed: a recorded failure
/// and a confirmed kernel reap. Unlike [`verify_original_facts`] it does not
/// require released workspace, complete output, gate disposition, a child or
/// an execution snapshot: their absence is exactly what the closure settles.
fn closure_facts(journal: &Journal) -> Result<WaitFacts, RootStoreError> {
    if !journal.failed && !journal.incomplete_output {
        return Err(RootStoreError::Refused("agent-closure-failed-original-required"));
    }
    let facts: WaitFacts = swarm_wire_json::decode(journal.details.0.get().as_bytes()).map_err(|e|
        RootStoreError::Launch(Box::new(AgentLaunchError::caused("agent-completion-wait-format", e))))?;
    if facts.schema_version != 1 || facts.kernel_reaped != Some(true) {
        return Err(RootStoreError::Refused("agent-closure-reap-not-confirmed"));
    }
    Ok(facts)
}
/// Verify a terminal Agent recorded by an operator closure and return whether
/// its original output was complete. Purpose: let planner context, retry and
/// attachment read an operator-closed attempt as the failed attempt it is,
/// instead of refusing it for lacking an ordinary completion. Requires: the
/// closure facts of the original, a manual worker without mission binding,
/// the exact closure terminal projection with ownership, reservation and
/// workspace release, and exactly one untruncated `incident` log row binding
/// this closure to the digest of the journal read now. Errors: closure fact
/// refusals, `agent-closure-manual-worker-required`,
/// `agent-completion-current-state-changed`, reservation and workspace codes,
/// and `agent-closure-record-required` when the bound log row is absent,
/// duplicated or for another journal. Effects: reads only. Limits: the output
/// is reported complete only when the original said so and was not flagged
/// incomplete; nothing here accepts the task or authorizes a retry.
fn verify_operator_closed(db: &rusqlite::Connection, journal: &Journal, current: &Agent, receipt_sha256: &str) -> Result<bool, RootStoreError> {
    let facts = closure_facts(journal)?;
    if current.role != "worker" || current.native_mission.is_some() || !matches!(current.origin.as_str(), "" | "operateur") {
        return Err(RootStoreError::Refused("agent-closure-manual-worker-required"));
    }
    verify_terminal_shape(db, journal, current, true)?;
    let bound = format!("closure=operator proof={PREVIOUS_BOOT} receipt_sha256={receipt_sha256} operator=");
    let records: i64 = db
        .query_row(
            "SELECT count(*) FROM main.agent_logs WHERE agent_id=? AND kind='incident' AND substr(message,1,?)=?",
            rusqlite::params![current.id, bound.chars().count() as i64, bound],
            |row| row.get(0),
        )
        .map_err(RootStoreError::Sql)?;
    if records != 1 {
        return Err(RootStoreError::Refused("agent-closure-record-required"));
    }
    Ok(facts.output_complete == Some(true) && !journal.incomplete_output)
}
/// Borrow the journal as the settlement receipt of a closure. `failed` is
/// forced: incomplete output is a failure even when the leader exit was lost.
fn closure_receipt(journal: &Journal) -> store::Completion<'_> {
    store::Completion {
        exit_code: journal.exit_code,
        failed: true,
        interrupted: journal.interrupted,
        stop_kind: journal.stop_kind.as_deref(),
        reserved: &journal.reserved,
        may_have_started: journal.may_have_started,
        progress: &journal.progress,
        details: &journal.details,
        public_reply: &journal.public_reply,
        facts: &journal.facts,
    }
}
/// Show what an operator closure of `id` would bind to. Purpose: give the
/// operator the receipt digest to copy and the outcome to expect, after the
/// same journal and owner checks as the closure itself. Inputs: the Root
/// connection and private directory, the Agent id. Output: identifiers, digest,
/// proof and outcome. Errors: every journal and owner refusal, unchanged.
/// The preview also runs the settlement inputs of the closure
/// ([`store::settlement_inputs`]): mission provenance, recorded Work and, for a
/// managed repository, the after-execution worker check, under the saved
/// settings read as one atomic snapshot. `repository_check` reports `verified`
/// for a managed Work and `not-managed` otherwise; a refusal of that check is
/// returned with its producer code instead of a preview.
/// Effects: one explicit read transaction, rolled back, and for a managed Work
/// one shared nonblocking lane lock; nothing is written.
/// Limits: an observation only; the state may change before the closure runs,
/// which repeats every check in its own transaction. The task transition to
/// `blocked` is computed with the closure's own producer
/// ([`store::settlement_transition`]) and discarded, so its refusals surface
/// here; the reservation comparison of the settlement is not previewed.
pub(crate) fn preview_operator_closure(
    db: &mut rusqlite::Connection,
    root: &Path,
    directory: &LocalDirectory,
    id: &str,
) -> Result<crate::AgentClosurePreview, RootStoreError> {
    let settings = crate::RootStore::read_settings_from(directory)?;
    let (journal, receipt_sha256) = closure_original(directory, id)?;
    let receipt = closure_receipt(&journal);
    let mut tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)
        .map_err(RootStoreError::Sql)?;
    tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
    let observed = closure_owner(&tx, &journal.expected, &receipt)
        .and_then(|(current, _)| {
            let (provenance, work) = store::settlement_inputs(root, &tx, &current, &settings)?;
            let outcome = if journal.interrupted || current.desired == "stop" { "interrupted" } else { "failed" };
            // Computed and discarded: the preview records no event.
            store::settlement_transition(root, &work, &current, outcome, provenance.is_some(), &settings)?;
            let managed = work.planning.as_deref().is_some_and(|p| p.repository.is_some());
            Ok((current, managed))
        })
        .map_err(|e| RootStoreError::Launch(Box::new(e)));
    let (current, managed) = crate::root_store::finished(observed, tx.rollback().map_err(RootStoreError::Sql))?;
    Ok(crate::AgentClosurePreview {
        schema_version: 1,
        outcome: if journal.interrupted || current.desired == "stop" { "interrupted" } else { "failed" },
        agent_id: current.id,
        work_id: current.work_id,
        task_id: current.task_id,
        attempt_id: current.attempt_id,
        status: current.status,
        receipt_sha256,
        incomplete_output: journal.incomplete_output,
        owner_proof: PREVIOUS_BOOT,
        repository_check: if managed { "verified" } else { "not-managed" },
    })
}
/// Close a failed Agent by explicit operator decision. Purpose: settle an Agent
/// left active after its supervisor vanished with a reboot, keeping the
/// original failure. Inputs: Root connection, project root and private
/// directory; the Agent id; the receipt digest the operator bound the request
/// to; the engine-observed operator. Output: the terminal Agent, with
/// `replayed` true when this exact closure was already recorded. Errors: a
/// digest that is not the current original (`agent-closure-receipt-mismatch`),
/// every journal and owner refusal, and every settlement error with its cause.
/// Effects: one atomic settlement under the saved storage policy: Agent
/// `failed` (or `interrupted` for a pending stop), task blocked for review,
/// Work event, reservation per the original, lifecycle and incident log rows.
/// A replay writes nothing. Limits: nothing is relaunched, refunded, signalled
/// or accepted; the original journal file is never modified.
/// With `rehearsal` true the same settlement, including every write and its
/// in-transaction verification, runs under the write lock and is rolled back:
/// the returned Agent is what the closure would record and nothing persists.
/// It is the exhaustive form of the preview; it needs a writable Root and
/// rewrites then restores pages, so SQLite free pages may differ afterwards.
pub(crate) fn close_by_operator(
    db: &mut rusqlite::Connection,
    root: &Path,
    directory: &LocalDirectory,
    id: &str,
    receipt_sha256: &str,
    operator: String,
    rehearsal: bool,
) -> Result<crate::AgentClosureOutcome, RootStoreError> {
    let (journal, actual) = closure_original(directory, id)?;
    if actual != receipt_sha256 {
        return Err(RootStoreError::Refused("agent-closure-receipt-mismatch"));
    }
    let receipt = closure_receipt(&journal);
    let closure = OperatorClosure { receipt_sha256: actual.clone(), operator, rehearsal };
    let (agent, replayed) = crate::agent_storage_retry::execute(db, directory, !rehearsal, |db, settings| {
        let current = crate::read_agent(db, id).map_err(RootStoreError::Agent)?;
        if matches!(current.status.as_str(), "completed" | "failed" | "interrupted") {
            // Idempotent replay: one explicit read snapshot, no write.
            let mut tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)
                .map_err(RootStoreError::Sql)?;
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            let observed = (|| {
                let current = crate::read_agent(&tx, id).map_err(RootStoreError::Agent)?;
                crate::agent_store::verify_agent_ownership(&tx, &current)
                    .map_err(RootStoreError::Agent)?;
                let original = &journal.expected;
                // Ended by another path: not a closure subject, as the preview says.
                if current.activity != store::OPERATOR_CLOSURE_ACTIVITY {
                    return Err(RootStoreError::Refused("agent-closure-active-agent-required"));
                }
                if !matches!(current.status.as_str(), "failed" | "interrupted")
                    || current.native_execution_result.as_ref() != Some(&journal.details)
                    || current.ended.is_empty()
                    || current.attempt_id != original.attempt_id
                    || current.supervisor_pid != original.supervisor_pid
                    || current.supervisor_identity != original.supervisor_identity
                    || current.host != original.host
                {
                    return Err(RootStoreError::Refused(
                        "agent-completion-current-state-changed",
                    ));
                }
                Ok((current, true))
            })();
            return crate::root_store::finished(observed, tx.rollback().map_err(RootStoreError::Sql));
        }
        store::complete_operator_closure(db, root, settings, &journal.expected, &receipt, &closure)
            .map(|agent| (agent, false))
            .map_err(|e| RootStoreError::Launch(Box::new(e)))
    })?;
    Ok(crate::AgentClosureOutcome { agent, replayed, receipt_sha256: actual, owner_proof: PREVIOUS_BOOT })
}

#[cfg(test)]
#[path = "agent_completion_journal_closure_tests.rs"]
mod closure_tests;

#[cfg(test)]
mod tests {
    use super::*;
    /// A genuine current Linux supervisor is not a recoverable dead owner.
    /// Host mismatch fails closed; no process is spawned, signalled or stored.
    #[test]
    fn durable_recovery_refuses_live_or_foreign_supervisor() {
        let identity = crate::SupervisorIdentity::current().unwrap();
        let mut agent = Agent {
            supervisor_pid: identity.pid(),
            supervisor_identity: identity.process_stamp().into(),
            host: identity.host().into(),
            ..Default::default()
        };
        assert_eq!(
            departed(&agent).unwrap_err().code(),
            "agent-completion-supervisor-still-live"
        );
        agent.host = "foreign".into();
        assert_eq!(
            departed(&agent).unwrap_err().code(),
            "agent-completion-supervisor-host-mismatch"
        );
        // Operator closure admits only an earlier boot of this same host.
        let now = "box:boot-b:pid:[4026531836]";
        assert!(previous_boot_between("box:boot-a:pid:[4026531836]", now).is_ok());
        for (recorded, code) in [
            (now, "agent-closure-owner-same-boot"),
            ("other:boot-a:pid:[4026531836]", "agent-closure-owner-host-foreign"),
            ("box:boot-a:pid:[1]", "agent-closure-owner-host-foreign"),
            ("box", "agent-closure-owner-host-foreign"),
            ("", "agent-closure-owner-host-foreign"),
        ] {
            assert_eq!(previous_boot_between(recorded, now).unwrap_err().code(), code, "{recorded}");
        }
        assert_ne!(name("a/b"), name("a-b"));
        assert!(!name("a/b").contains('/'));
    }
}
