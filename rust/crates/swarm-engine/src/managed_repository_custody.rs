//! Preview-only attribution of a dormant first copy.

use super::{git, hash, inside, proof, repository, text, with_open_storage, workspace};
use super::{EngineSettingsDocument, LocalDirectory, Work, E};
use crate::local_storage::AtomicStorageFault;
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
    plan_custody(state, db, work, task, event, settings, false)
}

/// Read the historical provenance and durable references under the managed
/// lane. A retirement plan can retain exactly the same unowned FIFO turn.
pub(crate) fn plan_custody(
    state: &LocalDirectory,
    db: &Connection,
    work: &Work,
    task: &str,
    event: &str,
    settings: &EngineSettingsDocument,
    keep_waiting: bool,
) -> Result<ManagedWorkerCustodyObservation, E> {
    require_first_worker(work, task)?;
    with_open_storage(state, work, false, |storage| {
        observe_locked(storage, db, work, task, event, settings, keep_waiting, None)
    })
}

/// Require an existing unattempted worker. Duplicate task rows cannot
/// serve as a custody subject, even when the first one looks eligible.
fn require_first_worker(work: &Work, task: &str) -> Result<(), E> {
    let mut matching = work.tasks.iter().flatten().filter(|row| row.id == task);
    let selected = matching
        .next()
        .ok_or(E::Refused("managed-worker-custody-task-missing"))?;
    if matching.next().is_some()
        || selected.status != "todo"
        || selected.plan_role != "worker"
        || selected.attempts.iter().flatten().next().is_some()
    {
        return Err(E::Refused("managed-worker-first-attempt-only"));
    }
    Ok(())
}

/// Inspect the current active copy under the caller's Root, SQL snapshot and
/// managed lane. Rechecking under the writer uses the same attribution rules.
fn observe_locked(
    storage: &LocalDirectory,
    db: &Connection,
    work: &Work,
    task: &str,
    event: &str,
    settings: &EngineSettingsDocument,
    keep_waiting: bool,
    archived: Option<&str>,
) -> Result<ManagedWorkerCustodyObservation, E> {
    let repo = work
        .planning
        .as_deref()
        .and_then(|plan| plan.repository.as_deref())
        .ok_or(E::Refused("managed-repository-required"))?;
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
    let mut physical = manifest.clone();
    let copy_name = archived.unwrap_or(&relative);
    if let Some(archive_name) = archived {
        physical.path = expected
            .with_file_name(archive_name)
            .to_str()
            .ok_or(E::Refused("managed-worker-path-encoding"))?
            .into();
    }
    workspace(&physical, work, settings, false)?;
    let active_workspace = Path::new(&manifest.path).join(&repo.project_subdir);
    let active_workspace = if repo.project_subdir.is_empty() {
        manifest.path.as_str()
    } else {
        active_workspace
            .to_str()
            .ok_or(E::Refused("managed-worker-path-encoding"))?
    };
    let copy_identity = inside(
        storage
            .child("copies", false)
            .map_err(|cause| E::caused("managed-worker-copies-open", cause))?,
        |copies| {
            inside(
                copies
                    .child(copy_name, false)
                    .map_err(|cause| E::caused("managed-worker-copy-open", cause))?,
                |copy| {
                    let base = text(git(&copy.process_path(), &["rev-parse", "HEAD"], settings)?)?;
                    if base != manifest.base {
                        return Err(E::Refused("managed-worker-custody-head-changed"));
                    }
                    copy.identity()
                        .map_err(|cause| E::caused("managed-worker-copy-identity", cause))
                },
            )
        },
    )?;
    let waiting_turn = require_unclaimed(
        db,
        &work.id,
        task,
        event,
        &manifest.path,
        keep_waiting.then_some(active_workspace),
    )?;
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
        settings_revision: settings.revision.0,
        waiting_turn,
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
    keep_waiting_for: Option<&str>,
) -> Result<Option<i64>, E> {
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
    let mut waiting = None;
    for turn in turns {
        let same_task = turn.work_id == work && turn.task_id == task;
        if turn.state == workspace_turn::TurnState::Released
            || !(turn.agent_id == event
                || same_task
                || workspace_turn::overlaps(&turn.workspace, copy))
        {
            continue;
        }
        if same_task
            && turn.state == workspace_turn::TurnState::Waiting
            && turn.agent_id.is_empty()
            && keep_waiting_for == Some(turn.workspace.as_str())
            && waiting.is_none()
        {
            waiting = Some(turn.seq);
            continue;
        }
        return Err(E::Refused("managed-worker-custody-queued"));
    }
    Ok(waiting)
}

/// Derive private filenames from validated identifiers using fixed-size digests.
/// The intent and completion marker share a directory with the archive so a
/// directory sync can also reconcile a previously visible rename.
pub(super) fn retirement_stem(task: &str, event: &str) -> String {
    format!(
        ".retire-{}-{}",
        hash(task.as_bytes()),
        hash(event.as_bytes())
    )
}

/// Reject old-event replay and preparation during any unfinished retirement of
/// this task. Other tasks remain independent. The managed lane must be held;
/// lookup or mismatching receipt errors propagate rather than clearing a fence.
pub(crate) fn check_retirement_fence(
    storage: &LocalDirectory,
    task: &str,
    event: &str,
    prepare: bool,
) -> Result<(), E> {
    let names = storage
        .names()
        .map_err(|e| E::caused("managed-worker-copies-list", e))?;
    if !names.iter().any(|name| name == b"copies") {
        return Ok(());
    }
    inside(
        storage
            .child("copies", false)
            .map_err(|e| E::caused("managed-worker-copies-open", e))?,
        |copies| {
            let names = copies
                .names()
                .map_err(|e| E::caused("managed-worker-copies-list", e))?;
            let task_prefix = format!(".retire-{}-", hash(task.as_bytes()));
            let event_suffix = format!("-{}.intent", hash(event.as_bytes()));
            for name in &names {
                if name.starts_with(b".retire-") && name.ends_with(event_suffix.as_bytes()) {
                    return Err(E::Refused("managed-worker-event-retired"));
                }
                if !name.starts_with(task_prefix.as_bytes()) || !name.ends_with(b".intent") {
                    continue;
                }
                let intent = std::str::from_utf8(name)
                    .map_err(|e| E::caused("managed-worker-custody-marker-encoding", e))?;
                let receipt = format!("{}.receipt", intent.trim_end_matches(".intent"));
                if !names.iter().any(|name| name == receipt.as_bytes()) {
                    return Err(E::Refused("managed-worker-custody-incomplete"));
                }
                let read = |name| {
                    copies
                        .read(name)
                        .map_err(|e| E::caused("managed-worker-custody-marker-read", e))
                };
                if read(intent)? != read(&receipt)? {
                    return Err(E::Refused("managed-worker-custody-marker-mismatch"));
                }
                if prepare {
                    copies
                        .synchronize_existing(&receipt)
                        .map_err(|e| E::caused("managed-worker-custody-marker-sync", e))?;
                }
            }
            Ok(())
        },
    )
}

/// Match the historical bytes and the exact waiting turn retained by a
/// successful move. Only a move already recorded with its exact durable intent
/// can tolerate unrelated Work, settings or published-candidate changes while
/// reconciling its receipt. Active and acquired references still refuse.
fn same_archived_binding(
    current: &ManagedWorkerCustodyObservation,
    expected: &ManagedWorkerCustodyObservation,
) -> bool {
    current.work == expected.work
        && current.task == expected.task
        && current.original_event == expected.original_event
        && current.manifest_sha256 == expected.manifest_sha256
        && current.copy_identity == expected.copy_identity
        && current.git_identity == expected.git_identity
        && current.original_base == expected.original_base
        && current.waiting_turn == expected.waiting_turn
}

/// Retire the exact inactive copy named by a fresh plan. The caller holds the
/// opened Root under an IMMEDIATE SQLite transaction. This adds only private
/// filesystem markers and relocates one directory without replacement. The
/// captured waiting row and existing manifest remain unchanged. An interrupted
/// run reconciles only its exact plan, copy and namespace on explicit replay.
pub(crate) fn retire_custody(
    state: &LocalDirectory,
    db: &Connection,
    work: &Work,
    expected: &ManagedWorkerCustodyObservation,
    settings: &EngineSettingsDocument,
) -> Result<ManagedWorkerCustodyObservation, E> {
    if db.is_autocommit() {
        return Err(E::Refused("managed-worker-custody-transaction-required"));
    }
    require_first_worker(work, &expected.task)?;
    with_open_storage(state, work, true, |storage| {
        inside(
            storage
                .child("copies", false)
                .map_err(|e| E::caused("managed-worker-copies-open", e))?,
            |copies| {
                let stem = retirement_stem(&expected.task, &expected.original_event);
                let intent = format!("{stem}.intent");
                let receipt = format!("{stem}.receipt");
                let archive = format!("{stem}.copy");
                let active = format!("{}-1", expected.task);
                let names = copies
                    .names()
                    .map_err(|e| E::caused("managed-worker-copies-list", e))?;
                let exists = |name: &str| names.iter().any(|item| item == name.as_bytes());
                let task_prefix = format!(".retire-{}-", hash(expected.task.as_bytes()));
                for name in &names {
                    if name == intent.as_bytes()
                        || !name.starts_with(task_prefix.as_bytes())
                        || !name.ends_with(b".intent")
                    {
                        continue;
                    }
                    let other = std::str::from_utf8(name)
                        .map_err(|e| E::caused("managed-worker-custody-marker-encoding", e))?;
                    let completed = format!("{}.receipt", other.trim_end_matches(".intent"));
                    if !exists(&completed)
                        || copies
                            .read(other)
                            .map_err(|e| E::caused("managed-worker-custody-marker-read", e))?
                            != copies
                                .read(&completed)
                                .map_err(|e| E::caused("managed-worker-custody-marker-read", e))?
                    {
                        return Err(E::Refused("managed-worker-custody-incomplete"));
                    }
                }
                let has_intent = exists(&intent);
                let has_receipt = exists(&receipt);
                let has_archive = exists(&archive);
                if has_archive == exists(&active)
                    || (has_archive && !has_intent)
                    || (has_receipt && !has_archive)
                {
                    return Err(E::Refused("managed-worker-custody-inconsistent"));
                }
                let actual = observe_locked(
                    storage,
                    db,
                    work,
                    &expected.task,
                    &expected.original_event,
                    settings,
                    true,
                    has_archive.then_some(&archive),
                )?;
                let matches = if has_archive {
                    same_archived_binding(&actual, expected)
                } else {
                    &actual == expected
                };
                if !matches {
                    return Err(E::Refused("managed-worker-custody-plan-stale"));
                }
                let bytes = crate::encode_model(expected)
                    .map_err(|e| E::caused("managed-worker-custody-marker-encode", e))?;
                let publish = |name| {
                    copies
                        .publish_new_with_fault(name, &bytes, AtomicStorageFault::None)
                        .map_err(|e| E::caused("managed-worker-custody-marker-publish", e))
                };
                let verify = |name| {
                    if copies
                        .read(name)
                        .map_err(|e| E::caused("managed-worker-custody-marker-read", e))?
                        != bytes
                    {
                        return Err(E::Refused("managed-worker-custody-marker-mismatch"));
                    }
                    copies
                        .synchronize_existing(name)
                        .map_err(|e| E::caused("managed-worker-custody-marker-sync", e))
                };
                if has_intent {
                    verify(&intent)?;
                } else {
                    publish(&intent)?;
                }
                if !has_archive {
                    copies
                        .rename_from(copies, &active, &archive)
                        .map_err(|e| E::caused("managed-worker-custody-rename", e))?;
                }
                let archived = observe_locked(
                    storage,
                    db,
                    work,
                    &expected.task,
                    &expected.original_event,
                    settings,
                    true,
                    Some(&archive),
                )?;
                if archived != actual {
                    return Err(E::Refused("managed-worker-custody-archive-changed"));
                }
                if has_receipt {
                    verify(&receipt)?;
                } else {
                    publish(&receipt)?;
                }
                Ok(expected.clone())
            },
        )
    })
}
