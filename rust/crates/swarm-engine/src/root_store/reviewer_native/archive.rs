//! Explicit archival of a verified failed managed review without another call.
use super::{guard::ORIGINAL_PREFLIGHT_EXPIRED, journal, publication, store, transaction};
use crate::{root_store::{RootStore, RootStoreError as E}, IndependentReview, Work};
use rusqlite::{OptionalExtension, Transaction};

const EVENT_KIND: &str = "review.archive-failure";

/// Identify a reaped private helper that refused the original preflight
/// before provider exec. The caller still verifies the managed failure,
/// immutable receipt and ledger binding. Other gate failures remain ineligible.
fn expired_preflight(receipt: &journal::Receipt) -> bool {
    let parse = swarm_wire_json::go_rfc3339::parse;
    let (Ok(finished_at), Ok(until)) = (parse(&receipt.finished_at), parse(&receipt.job.preflight_until)) else {
        return false;
    };
    receipt.schema_version == 2
        && receipt.job.phase == store::Phase::Permitted
        && receipt.job.permission == 1
        && receipt.job.child_pid.is_some()
        && receipt.process_attempted
        && receipt.grant_attempted
        && receipt.channel_closed
        && receipt.waited
        && receipt.exit_code == Some(2)
        && receipt.signal.is_none()
        && receipt.unresolved_pid.is_none()
        && receipt.ownership_lost_pid.is_none()
        && receipt.original_reply.is_none()
        && finished_at >= until
        && receipt.raw_capture.as_ref().is_some_and(|capture| {
            !capture.failed && capture.stdout.observed_bytes == 0 && !capture.stdout.truncated
        })
        && receipt.gate.as_ref().is_some_and(|gate| {
            gate.schema_version == 1
                && gate.kind == "pre_exec_failure"
                && gate.code == ORIGINAL_PREFLIGHT_EXPIRED
                && gate.io_errno.is_none()
                && gate.sqlite_code.is_none()
                && gate.causes_scope.as_deref() == Some("known-native-compound-v1")
                && matches!(gate.causes.as_slice(), [cause] if cause.path == ["root"]
                    && cause.labels == [ORIGINAL_PREFLIGHT_EXPIRED]
                    && cause.io_errno.is_none() && cause.sqlite_code.is_none())
        })
}

/// Return the exact terminal managed non-verdict and its receipt binding.
/// An unambiguous failed process or a known protocol failure may be archived.
/// Never discard a recorded opinion or a favorable reply recognized by the
/// current parser. Revoked source, uncertain wait/capture and any gate failure
/// outside the proven original-preflight expiry refuse.
fn original(
    root: &RootStore, tx: &Transaction<'_>, job: &store::Job,
) -> Result<(IndependentReview, String), E> {
    if job.phase != store::Phase::Refused {
        return Err(E::Refused("review-archive-terminal-failure-required"));
    }
    let (receipt, hash) = journal::read(root, &job.id)?;
    if receipt.output_complete || receipt.managed_review.is_none() || !receipt.failed
        || (receipt.gate.is_some() && !expired_preflight(&receipt)) || receipt.source_interrupted
        || receipt.duration_expired || receipt.drain_expired
        || receipt.raw_capture.as_ref().is_none_or(|capture| capture.failed)
    {
        return Err(E::Refused("review-archive-managed-process-failure-required"));
    }
    let checked = root.recorded_native_review(tx, &job.work_id, &job.id)?;
    if checked.task != job.task_id || checked.verdict_applicable
        || checked.review.state != "error" || checked.original_receipt_sha256 != hash {
        return Err(E::Refused("review-archive-original-changed"));
    }
    match (receipt.exit_code, receipt.original_reply.as_deref()) {
        (Some(code), None) if code != 0 => {}
        (Some(0), Some(raw)) if matches!(checked.retry_failure, Some(crate::review_evidence::NativeReviewFailure::Protocol)) => {
            let snapshot = receipt.managed_review.as_ref().ok_or(E::Refused("review-archive-managed-original-required"))?;
            if snapshot.decode(raw).is_ok_and(|opinion| opinion.state == crate::ReviewReplyState::Passed) {
                return Err(E::Refused("review-archive-favorable-original"));
            }
        }
        _ => return Err(E::Refused("review-archive-managed-process-failure-required")),
    }
    Ok((checked.review, hash))
}

/// Verify the existing archive event against the exact failure and current
/// history. Absence means this operation never released that review. The
/// marker does not confer a new budget reservation or source custody.
pub(super) fn verified(
    root: &RootStore, tx: &Transaction<'_>, work: &Work, task: &str, review: &IndependentReview,
) -> Result<bool, E> {
    let event_id = format!("{}-archive-failed", review.id);
    let marker: Option<(String, String, i64, Vec<u8>)> = tx.query_row(
        "SELECT work_id,kind,revision,request FROM events WHERE id=?",
        [&event_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))
    ).optional().map_err(E::Sql)?;
    let Some((marker_work, kind, revision, request)) = marker else { return Ok(false); };
    let job = store::job(tx, &review.id).map_err(|e| E::Launch(Box::new(e)))?
        .ok_or(E::Refused("review-archive-job-required"))?;
    let (saved, hash) = original(root, tx, &job)?;
    if marker_work != work.id || job.work_id != work.id || job.task_id != task
        || kind != EVENT_KIND || revision > work.revision
        || job.published_revision.is_none_or(|published| published >= revision)
        || request != crate::encode_model(&hash).map_err(E::Encode)? || &saved != review {
        return Err(E::Refused("review-archive-marker-changed"));
    }
    Ok(true)
}

/// Archive the exact current terminal failure and preserve the original,
/// inbox, financial ledger and candidate. Exact replay checks the historical
/// marker. The transaction creates no verdict, new call or approval.
pub(super) fn record(root: &RootStore, id: &str) -> Result<publication::Outcome, E> {
    if !root.writable { return Err(E::Refused("root-read-only")); }
    if !swarm_identity_contract::name(id.as_bytes()) {
        return Err(E::Refused("review-recovery-id-invalid"));
    }
    crate::agent_storage_retry::execute_borrowed(&root.db, &root.directory, false, |_, _| {
        transaction::apply(root, |tx| {
            let job = store::job(tx, id).map_err(|e| E::Launch(Box::new(e)))?
                .ok_or(E::Refused("review-archive-job-required"))?;
            let (saved, hash) = original(root, tx, &job)?;
            let mut work = crate::read_recorded_work(tx, &job.work_id).map_err(E::Work)?;
            let task = work.tasks.iter_mut().flatten().find(|task| task.id == job.task_id)
                .ok_or(E::Refused("review-archive-task-required"))?;
            let replayed = task.previous_reviews.iter().flatten().any(|r| r == &saved);
            if replayed {
                if !verified(root, tx, &work, &job.task_id, &saved)? {
                    return Err(E::Refused("review-archive-marker-required"));
                }
            } else {
                if task.status != "submitted" || task.independent_review.as_deref() != Some(&saved)
                    || task.attempts.iter().flatten().last().is_none_or(|attempt| {
                        attempt.id != saved.attempt || attempt.status != "completed"
                    })
                    || store::active(tx, &job.work_id, &job.task_id)
                        .map_err(|e| E::Launch(Box::new(e)))?.is_some()
                {
                    return Err(E::Refused("review-archive-current-failure-required"));
                }
                task.previous_reviews.get_or_insert_default().push(saved);
                task.independent_review = None;
                let previous_revision = work.revision;
                work.revision = previous_revision.checked_add(1)
                    .ok_or(E::Refused("review-archive-revision-overflow"))?;
                work.updated = crate::system_timestamp().map_err(E::Runtime)?;
                crate::validate_planning_state(&work)
                    .map_err(|e| E::Launch(Box::new(crate::AgentLaunchError::caused("review-archive-planning", e))))?;
                let event = format!("{id}-archive-failed");
                let request = crate::encode_model(&hash).map_err(E::Encode)?;
                let staged = crate::stage_recorded_change(tx, crate::RecordedChange {
                    work: &work, expected_revision: previous_revision, event: &event,
                    kind: EVENT_KIND, request: &request,
                }).map_err(|e| E::Launch(Box::new(crate::AgentLaunchError::caused("review-archive-stage", e))))?;
                if !matches!(staged, crate::RecordedChangeOutcome::Staged) {
                    return Err(E::Refused("review-archive-unexpected-replay"));
                }
            }
            let output = publication::Outcome {
                schema_version: 1, review_id: id.into(), review_recorded: true,
                verdict_applicable: false, task_accepted: false, replayed, work,
            };
            Ok(if replayed { transaction::Change::Observe(output) } else { transaction::Change::Mutate(output) })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Exercise the classification with synthetic receipt fields and a known
    /// terminal witness before changing each discriminating condition.
    #[test]
    fn expiry_archive_requires_the_exact_reaped_pre_exec_failure() {
        let (_, mut job) = store::tests::fixture();
        job.phase = store::Phase::Permitted;
        job.permission = 1;
        job.child_pid = Some(11);
        let policy = crate::EngineSettingsValues::installation_defaults()
            .unwrap().agent_execution_policy().unwrap();
        let empty_stream = json!({
            "retained": [], "observed_bytes": 0, "logical_lines": 0,
            "sha256": crate::provider_configuration::configuration_digest(b""),
            "truncated": false
        });
        let exact = json!({
            "schema_version": 2, "job": job, "finished_at": "2026-10-21T00:00:00Z",
            "process_attempted": true, "grant_attempted": true, "channel_closed": true,
            "waited": true, "exit_code": 2, "signal": null, "unresolved_pid": null,
            "ownership_lost_pid": null, "failed": true, "output_complete": false,
            "duration_expired": false, "drain_expired": false, "source_interrupted": false,
            "original_reply": null, "provider_facts": {}, "causes": [],
            "raw_capture": {
                "policy": policy, "retained_bytes": 0, "observed_lines": 0,
                "failed": false, "stdout": empty_stream, "stderr": empty_stream
            },
            "gate": {
                "schema_version": 1, "kind": "pre_exec_failure",
                "code": ORIGINAL_PREFLIGHT_EXPIRED, "io_errno": null, "sqlite_code": null,
                "causes_scope": "known-native-compound-v1",
                "causes": [{
                    "path": ["root"], "labels": [ORIGINAL_PREFLIGHT_EXPIRED],
                    "io_errno": null, "sqlite_code": null
                }]
            }
        });
        let classify = |value| expired_preflight(&serde_json::from_value(value).unwrap());
        assert!(classify(exact.clone()));
        for (path, value) in [
            ("/schema_version", json!(1)),
            ("/gate/kind", json!("unknown")),
            ("/gate/code", json!("review-gate-channel-flags")),
            ("/gate/causes", json!([])),
            ("/gate/io_errno", json!(5)),
            ("/gate/causes/0/path", json!(["root", "cleanup"])),
            ("/finished_at", json!("2026-10-20T23:59:59Z")),
            ("/job/preflight_until", json!("invalid")),
            ("/job/permission", json!(0)),
            ("/channel_closed", json!(false)),
            ("/waited", json!(false)),
            ("/exit_code", json!(0)),
            ("/signal", json!(15)),
            ("/unresolved_pid", json!(11)),
            ("/ownership_lost_pid", json!(11)),
            ("/original_reply", json!([123, 125])),
            ("/raw_capture", json!(null)),
            ("/raw_capture/failed", json!(true)),
            ("/raw_capture/stdout/observed_bytes", json!(1)),
            ("/raw_capture/stdout/truncated", json!(true)),
        ] {
            let mut changed = exact.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(!classify(changed), "{path}");
        }
    }
}
