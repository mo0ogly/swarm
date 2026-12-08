//! Observation of a retained first copy under the actual native Root.

use super::{finished, material_path, RootStore, RootStoreError};
use crate::AgentLaunchError;

/// Relative purpose and exact evidence for a dormant first copy. A successful
/// observation establishes attribution and checks the listed native references
/// in its snapshot. It grants no write permission or launch eligibility.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedWorkerCustodyObservation {
    pub work: String,
    pub revision: i64,
    pub task: String,
    pub original_event: String,
    pub manifest_sha256: String,
    pub copy_identity: (u64, u64),
    pub git_identity: (u64, u64),
    pub original_base: String,
    pub current_candidate: String,
    pub settings_revision: i64,
    pub waiting_turn: Option<i64>,
}

/// Read-only binding for the current submitted attempt and its retained result.
/// This observation grants no filesystem mutation or future retirement authority.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmittedWorkerCustodyObservation {
    pub work: String,
    pub revision: i64,
    pub task: String,
    pub agent: String,
    pub attempt: String,
    pub submission_event: String,
    pub completion_sha256: String,
    pub result_commit: String,
    pub report_path: String,
    pub report_sha256: String,
}

/// An exact proposed move of one attributed submitted worker's copy. It binds
/// the immutable result and a same-filesystem inventory to the current Work.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmittedWorkerRetirementPlan {
    pub schema_version: u32,
    pub observation: SubmittedWorkerCustodyObservation,
    pub copy_identity: (u64, u64),
    pub inventory_sha256: String,
    pub archive_name: String,
}

impl RootStore {
    /// Observe the exact native submission and original terminal receipt under
    /// a bound read snapshot. Verifies the attributed worker and retained Git
    /// result without opening the mutable copy. No reader exclusion or storage
    /// disposition is acquired. Malformed, stale or incomplete evidence refuses.
    pub fn observe_submitted_worker_custody(
        &self,
        work_id: &str,
        task_id: &str,
        agent_id: &str,
    ) -> Result<SubmittedWorkerCustodyObservation, RootStoreError> {
        self.with_submitted_worker(work_id, task_id, agent_id, false, |_, _, _, _, observed| Ok(observed))
    }

    /// Plan a displacement under the native reader lane. The returned plan
    /// binds the exact worker, copy and its inventory. No intent is written.
    pub fn plan_submitted_worker_retirement(
        &self, work: &str, task: &str, agent: &str,
    ) -> Result<SubmittedWorkerRetirementPlan, RootStoreError> {
        self.with_submitted_worker(work, task, agent, false, |db, work, agent, settings, observation| {
            crate::managed_repository::submitted_custody(
                &self.directory, db, work, agent, settings, observation, None,
            ).map_err(|cause| RootStoreError::Launch(Box::new(cause)))
        })
    }

    /// Revalidate and move only the plan's original copy under the native SQL
    /// writer and managed lane. Intent and receipt are durable; repeat the same
    /// plan to reconcile an interrupted move. No graph or budget row is changed.
    pub fn retire_submitted_worker_copy(
        &self, expected: &SubmittedWorkerRetirementPlan,
    ) -> Result<SubmittedWorkerRetirementPlan, RootStoreError> {
        let subject = &expected.observation;
        self.with_submitted_worker(&subject.work, &subject.task, &subject.agent, true, |db, work, agent, settings, observation| {
            crate::managed_repository::submitted_custody(
                &self.directory, db, work, agent, settings, observation, Some(expected),
            ).map_err(|cause| RootStoreError::Launch(Box::new(cause)))
        })
    }

    /// Keep the opened Root, settings reservation and one SQL snapshot through
    /// the attribution check and subsequent custody action. Writer mode reserves
    /// SQLite before inspection and still rolls back without changing any row.
    fn with_submitted_worker<T>(
        &self,
        work_id: &str,
        task_id: &str,
        agent_id: &str,
        writer: bool,
        apply: impl FnOnce(&rusqlite::Connection, &crate::Work, &crate::Agent, &crate::EngineSettingsDocument, SubmittedWorkerCustodyObservation) -> Result<T, RootStoreError>,
    ) -> Result<T, RootStoreError> {
        use RootStoreError as E;
        if writer && !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        if [work_id, task_id, agent_id]
            .iter()
            .any(|id| !swarm_identity_contract::name(id.as_bytes()))
        {
            return Err(E::Refused("managed-worker-custody-invalid-id"));
        }
        let launch = |cause: AgentLaunchError| E::Launch(Box::new(cause));
        material_path::with_material_read(self, || {
            let settings = Self::read_settings_from(&self.directory)?;
            let behavior = if writer { rusqlite::TransactionBehavior::Immediate } else { rusqlite::TransactionBehavior::Deferred };
            let mut snapshot = rusqlite::Transaction::new_unchecked(&self.db, behavior).map_err(E::Sql)?;
            snapshot.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            let observation = (|| {
                let work = crate::read_recorded_work(&snapshot, work_id).map_err(E::Work)?;
                let mut matches = work.tasks.iter().flatten().filter(|task| task.id == task_id);
                let task = matches
                    .next()
                    .ok_or(E::Refused("managed-submitted-custody-task-missing"))?;
                if matches.next().is_some() || task.status != "submitted" || task.plan_role != "worker" {
                    return Err(E::Refused("managed-submitted-custody-status-required"));
                }
                let submission = super::task_validation::latest_submission(&snapshot, &work, task_id)
                    .map_err(launch)?
                    .filter(|submission| submission.agent_id == agent_id)
                    .ok_or(E::Refused("managed-submitted-custody-submission-mismatch"))?;
                let agent = crate::task_report::completed_producer(&snapshot, work_id, task, agent_id)
                    .map_err(launch)?;
                super::agent_execution_origin::require(&snapshot, &self.directory, agent_id)
                    .map_err(launch)?;
                let completion =
                    crate::agent_completion_journal::observe_terminal(&snapshot, &self.directory, agent_id)?;
                if completion.agent != agent || !completion.output_complete {
                    return Err(E::Refused("managed-submitted-custody-completion-mismatch"));
                }
                crate::managed_repository::verify_worker(
                    &self.root, &snapshot, &work, &agent, &settings,
                    crate::managed_repository::WorkerCheck::Observe,
                ).map_err(launch)?;
                let retained = crate::managed_repository::verify_result(&self.root, &work, &agent, &settings)
                    .map_err(launch)?;
                if retained.report_path != submission.report_path || retained.report_sha256 != submission.report_sha256 {
                    return Err(E::Refused("managed-submitted-custody-result-mismatch"));
                }
                let observed = SubmittedWorkerCustodyObservation {
                    work: work.id.clone(),
                    revision: work.revision,
                    task: task_id.to_owned(),
                    agent: agent.id.clone(),
                    attempt: agent.attempt_id.clone(),
                    submission_event: submission.event_id,
                    completion_sha256: completion.receipt_sha256,
                    result_commit: retained.commit,
                    report_path: retained.report_path,
                    report_sha256: retained.report_sha256,
                };
                apply(&snapshot, &work, &agent, &settings, observed)
            })();
            finished(observation, snapshot.rollback().map_err(E::Sql))
        })
    }

    /// Observe an original event's attributed first copy in the opened Root.
    /// Requires an existing unattempted worker task, canonical original proof,
    /// stable managed storage and an unclaimed event/workspace in this snapshot.
    /// Uses shared settings and managed reservations. It does not relocate the
    /// copy, reconstruct request bytes, keep reservations after return, or
    /// establish authority for subsequent custody changes or provider execution.
    /// Refusals retain typed causes, including snapshot and close failures.
    pub fn observe_managed_worker_custody(
        &self,
        work: &str,
        task: &str,
        event: &str,
    ) -> Result<ManagedWorkerCustodyObservation, RootStoreError> {
        self.read_managed_worker_custody(work, task, event, false)
    }

    /// Plan retirement without writing. A single unowned waiting turn for
    /// the exact task workspace may be preserved at the same sequence.
    pub fn plan_managed_worker_custody(
        &self,
        work: &str,
        task: &str,
        event: &str,
    ) -> Result<ManagedWorkerCustodyObservation, RootStoreError> {
        self.read_managed_worker_custody(work, task, event, true)
    }

    /// Use one physically bound Root and one SQL read snapshot for both
    /// custody observations. The bypass is limited to the matching FIFO row,
    /// never to an admitted Agent or overlapping workspace.
    fn read_managed_worker_custody(
        &self,
        work: &str,
        task: &str,
        event: &str,
        keep_waiting: bool,
    ) -> Result<ManagedWorkerCustodyObservation, RootStoreError> {
        if [work, task, event]
            .iter()
            .any(|id| !swarm_identity_contract::name(id.as_bytes()))
        {
            return Err(RootStoreError::Refused("managed-worker-custody-invalid-id"));
        }
        material_path::with_material_read(self, || {
            let settings = Self::read_settings_from(&self.directory)?;
            let mut snapshot = self
                .db
                .unchecked_transaction()
                .map_err(RootStoreError::Sql)?;
            snapshot.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            let result = (|| {
                let work =
                    crate::read_recorded_work(&snapshot, work).map_err(RootStoreError::Work)?;
                crate::managed_repository::plan_custody(
                    &self.directory,
                    &snapshot,
                    &work,
                    task,
                    event,
                    &settings,
                    keep_waiting,
                )
                .map_err(|cause| RootStoreError::Launch(Box::new(cause)))
            })();
            finished(result, snapshot.rollback().map_err(RootStoreError::Sql))
        })
    }

    /// Apply an exact retirement plan while settings, the native SQL writer
    /// and the exclusive managed lane are held. SQLite is used only for
    /// exclusion and fresh checks. This writes private filesystem custody
    /// records and can return an error after a visible change. Explicitly
    /// replay the same plan to reconcile. No Agent or queue row is written.
    pub fn retire_managed_worker_copy(
        &self,
        expected: &ManagedWorkerCustodyObservation,
    ) -> Result<ManagedWorkerCustodyObservation, RootStoreError> {
        if !self.writable {
            return Err(RootStoreError::Refused("root-read-only"));
        }
        if [&expected.work, &expected.task, &expected.original_event]
            .iter()
            .any(|id| !swarm_identity_contract::name(id.as_bytes()))
        {
            return Err(RootStoreError::Refused("managed-worker-custody-invalid-id"));
        }
        material_path::with_material_operation(self, || {
            let settings = Self::read_settings_from(&self.directory)?;
            let mut tx = rusqlite::Transaction::new_unchecked(
                &self.db,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(RootStoreError::Sql)?;
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            let result = (|| {
                let work =
                    crate::read_recorded_work(&tx, &expected.work).map_err(RootStoreError::Work)?;
                crate::managed_repository::retire_custody(
                    &self.directory,
                    &tx,
                    &work,
                    expected,
                    &settings,
                )
                .map_err(|cause| RootStoreError::Launch(Box::new(cause)))
            })();
            finished(result, tx.rollback().map_err(RootStoreError::Sql))
        })
    }
}
