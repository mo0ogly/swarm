//! Observation of a retained first copy under the actual native Root.

use super::{finished, material_path, RootStore, RootStoreError};

/// Relative purpose and exact evidence for a dormant first copy. A successful
/// observation establishes attribution and checks the listed native references
/// in its snapshot. It grants no write permission or launch eligibility.
#[derive(Debug, serde::Serialize)]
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
                crate::managed_repository::observe_custody(
                    &self.directory,
                    &snapshot,
                    &work,
                    task,
                    event,
                    &settings,
                )
                .map_err(|cause| RootStoreError::Launch(Box::new(cause)))
            })();
            finished(result, snapshot.rollback().map_err(RootStoreError::Sql))
        })
    }
}
