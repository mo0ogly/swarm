//! Preview-only attribution of a dormant first copy.

use super::{git, hash, inside, proof, repository, text, with_open_storage, workspace};
use super::{EngineSettingsDocument, LocalDirectory, Work, E};
use crate::{agent_launch, workspace_turn, ManagedWorkerCustodyObservation};
use rusqlite::{params, Connection};
use std::path::Path;

/// Bind the occupied ordinal to the canonical historical manifest and the
/// recorded base, then check references in the caller's SQL snapshot.
/// Requires the owned Root and validated IDs. A shared lane excludes cooperative
/// repository changes during the observation. Same-UID external writers and
/// subsequent snapshot changes are outside this read-only result.
pub(crate) fn observe_custody(
    state: &LocalDirectory,
    db: &Connection,
    work: &Work,
    task: &str,
    event: &str,
    settings: &EngineSettingsDocument,
) -> Result<ManagedWorkerCustodyObservation, E> {
    let selected = work
        .tasks
        .iter()
        .flatten()
        .find(|row| row.id == task)
        .ok_or(E::Refused("managed-worker-custody-task-missing"))?;
    if selected.status != "todo"
        || selected.plan_role != "worker"
        || selected.attempts.iter().flatten().next().is_some()
    {
        return Err(E::Refused("managed-worker-first-attempt-only"));
    }
    let repo = work
        .planning
        .as_deref()
        .and_then(|plan| plan.repository.as_deref())
        .ok_or(E::Refused("managed-repository-required"))?;
    with_open_storage(state, work, false, |storage| {
        repository(storage, work, settings)?;
        let name = format!("native-worker-{event}.json");
        let manifest = proof(storage, &name)?;
        let relative = format!("{task}-1");
        let expected = Path::new(&repo.storage).join("copies").join(&relative);
        if manifest.work != work.id
            || manifest.task != task
            || manifest.agent != event
            || Path::new(&manifest.path) != expected
        {
            return Err(E::Refused("managed-worker-custody-binding-mismatch"));
        }
        workspace(&manifest, work, settings, false)?;
        let copy_identity = inside(
            storage
                .child("copies", false)
                .map_err(|cause| E::caused("managed-worker-copies-open", cause))?,
            |copies| {
                inside(
                    copies
                        .child(&relative, false)
                        .map_err(|cause| E::caused("managed-worker-copy-open", cause))?,
                    |copy| {
                        let base =
                            text(git(&copy.process_path(), &["rev-parse", "HEAD"], settings)?)?;
                        if base != manifest.base {
                            return Err(E::Refused("managed-worker-custody-head-changed"));
                        }
                        copy.identity()
                            .map_err(|cause| E::caused("managed-worker-copy-identity", cause))
                    },
                )
            },
        )?;
        require_unclaimed(db, &work.id, task, event, &manifest.path)?;
        let manifest_bytes = crate::encode_model(&manifest)
            .map_err(|cause| E::caused("managed-worker-proof-encode", cause))?;
        Ok(ManagedWorkerCustodyObservation {
            work: work.id.clone(),
            revision: work.revision,
            task: task.to_owned(),
            original_event: event.to_owned(),
            manifest_sha256: hash(&manifest_bytes),
            copy_identity,
            git_identity: manifest.git_identity,
            original_base: manifest.base,
            current_candidate: repo.candidate_commit.clone(),
        })
    })
}

/// Require no original or same-task Agent, recorded original event/reservation,
/// overlapping managed attempt, active Agent/integration or standing FIFO turn.
/// Runs in the caller's snapshot and returns a conservative refusal on any
/// record or read failure. Observation supplies neither a reservation nor
/// proof about unmanaged consumers or unexamined durable protocols.
fn require_unclaimed(
    db: &Connection,
    work: &str,
    task: &str,
    event: &str,
    copy: &str,
) -> Result<(), E> {
    agent_launch::guards_owned(db, work, task, copy, None)?;
    if agent_launch::recorded_dispatch_launch(db, work, event, &mut Default::default())?.is_some() {
        return Err(E::Refused("managed-worker-custody-event-recorded"));
    }
    let referenced = agent_launch::query(
        db,
        "SELECT id FROM main.agents WHERE id=?1 OR (work_id=?2 AND task_id=?3)
         UNION ALL
         SELECT agent_id FROM main.managed_attempts WHERE agent_id=?1
          OR (work_id=?2 AND task_id=?3)
          OR path=?4 OR instr(path,rtrim(?4,'/')||'/')=1
          OR instr(?4,rtrim(path,'/')||'/')=1
         LIMIT 1",
        params![event, work, task, copy],
        |rows| Ok(rows.next()?.is_some()),
    )?;
    if referenced {
        return Err(E::Refused("managed-worker-custody-referenced"));
    }
    let turns = workspace_turn::read(db)
        .map_err(|cause| E::caused("managed-worker-custody-queue-read", cause))?;
    if turns.iter().any(|turn| {
        turn.state != workspace_turn::TurnState::Released
            && (turn.agent_id == event
                || (turn.work_id == work && turn.task_id == task)
                || workspace_turn::overlaps(&turn.workspace, copy))
    }) {
        return Err(E::Refused("managed-worker-custody-queued"));
    }
    Ok(())
}
