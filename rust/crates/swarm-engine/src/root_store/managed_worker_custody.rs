//! Observation of a retained first copy under the actual native Root.

use super::{finished, material_path, RootStore, RootStoreError};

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

impl RootStore {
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
