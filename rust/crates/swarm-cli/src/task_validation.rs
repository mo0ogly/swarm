//! Native task controls, reviewer evidence preview and protected receipt recovery.
use crate::{json_bytes, write_output, Arguments, CliError};
use std::io::{self, Write};

/// Route bounded explicit requests to Root's authoritative validation contract.
/// baseline-preview verifies every currently accepted native publication/original
/// and saved-policy freshness without mutation or future publication authority.
/// publication-preview checks an original managed opinion and current candidate,
/// and reports first-publication support plus remaining write-admission/baseline
/// blockers; it grants no acceptance. publish performs the protected initial
/// publication and acceptance atomically; cumulative accepted baselines refuse.
/// Control/reviewer previews have no mutation or reviewer invocation grant;
/// review-refresh archives an original stale managed opinion and clears current
/// controls for explicit requalification, preserving history and consumption.
/// review-check validates supplied managed JSONL against fresh held sources and
/// saved limits, without authenticating its sender, recording a review or exec;
/// validation-candidate retains a managed Git candidate outside Root locks and
/// grants no control job, review or acceptance; validate runs only the task's saved authorized controls;
/// retain-handoff retains one completed manual managed worker's report and
/// returns the producer, path and digest for a separate task submit;
/// validation-reconcile applies fresh original receipts; validation-retire explicitly
/// abandons original observations after known process completion, without a command.
/// No caller-supplied command, default timeout, retry or acceptance is introduced.
/// Encode and close Root before checked output/flush. Every known recorded Work
/// survives preparation/runtime/encoding/close/output failures with original typed
/// causes. A nonzero result never proves rollback or authorizes another process.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let action = a.pos[1].as_str();
    if !matches!(
        action,
        "review-refresh" | "review-preview" | "review-inputs" | "review-supplement" | "review-check" | "baseline-preview" | "publication-preview" | "publish" | "retain-handoff"
            | "validation-preview"
            | "validation-candidate"
            | "validate"
            | "validation-reconcile"
            | "validation-retire"
    ) {
        return Err(CliError::Usage);
    }
    let raw = if a.input == "-" {
        swarm_engine::read_command_document(&mut io::stdin().lock())
    } else {
        swarm_engine::read_command_file(std::path::Path::new(&a.input))
    }
    .map_err(CliError::CommandInput)?;
    let root_error = |error| CliError::Root(Box::new(error));
    let mut store = swarm_engine::RootStore::open(
        std::path::Path::new(&a.root),
        !matches!(action, "validation-preview" | "review-preview" | "review-inputs" | "review-check" | "baseline-preview" | "publication-preview"),
    )
    .map_err(root_error)?;
    let mut known = None;
    let result = (|| {
        if action == "review-refresh" {
            let value=store.refresh_task_review(&a.pos[2],&raw).map_err(root_error)?;
            known=Some((value.work.id.clone(),value.work.revision));
            return json_bytes(&value).map_err(CliError::Output);
        }
        if action == "publish" {
            let value = store.publish_managed_candidate(&a.pos[2], &raw).map_err(root_error)?;
            known = Some((value.work.id.clone(),value.work.revision));
            return json_bytes(&value).map_err(CliError::Output);
        }
        if action == "baseline-preview" {
            return json_bytes(&store.preview_managed_baseline(&a.pos[2], &raw).map_err(root_error)?)
                .map_err(CliError::Output);
        }
        if action == "publication-preview" {
            return json_bytes(&store.preview_managed_publication(&a.pos[2], &raw).map_err(root_error)?)
                .map_err(CliError::Output);
        }
        if action == "retain-handoff" {
            return json_bytes(&store.retain_manual_managed_handoff(&a.pos[2], &raw).map_err(root_error)?)
                .map_err(CliError::Output);
        }
        if action == "review-check" {
            return json_bytes(&store.check_task_review_output(&a.pos[2], &raw).map_err(root_error)?)
                .map_err(CliError::Output);
        }
        if action == "review-inputs" {
            return json_bytes(&store.materialize_task_review(&a.pos[2], &raw).map_err(root_error)?)
                .map_err(CliError::Output);
        }
        if action == "review-supplement" {
            let value = store.bind_review_supplement(&a.pos[2], &raw).map_err(root_error)?;
            known=Some((value.work.id.clone(),value.work.revision));
            return json_bytes(&value).map_err(CliError::Output);
        }
        if action == "review-preview" {
            return json_bytes(
                &store
                    .preview_task_review(&a.pos[2], &raw)
                    .map_err(root_error)?,
            )
            .map_err(CliError::Output);
        }
        if action == "validation-candidate" {
            return json_bytes(&store.prepare_task_validation_candidate(&a.pos[2], &raw)
                .map_err(root_error)?).map_err(CliError::Output);
        }
        if action == "validation-preview" {
            return json_bytes(
                &store
                    .preview_task_validation(&a.pos[2], &raw)
                    .map_err(root_error)?,
            )
            .map_err(CliError::Output);
        }
        let outcome = if action == "validate" {
            store.run_task_validation(&a.pos[2], &raw)
        } else if action == "validation-retire" {
            store.retire_task_validation(&a.pos[2], &raw)
        } else {
            store.reconcile_task_validation(&a.pos[2], &raw)
        }
        .map_err(root_error)?;
        known = Some((outcome.work.id.clone(), outcome.work.revision));
        json_bytes(&outcome).map_err(CliError::Output)
    })();
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(primary), Ok(())) => Err(primary),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    };
    result.map(|()| 0).map_err(|primary| {
        if let Some((work, revision)) = known.or_else(|| primary.recorded_work()) {
            CliError::TaskValidationStatePreserved {
                primary: Box::new(primary),
                work,
                revision,
                english: a.language == "en",
            }
        } else {
            primary
        }
    })
}


/// Render only counts from the current Work row's saved control results.
/// No command, output, ID, exact exit code or raw diagnostic is copied.
fn render_validation_diagnostics(
    controls: impl Iterator<Item = swarm_engine::ValidationControlResult>,
    json: bool,
    english: bool,
) -> io::Result<Vec<u8>> {
    let (mut passed, mut failed, mut environment, mut not_executed, mut unknown) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for control in controls {
        match (
            control.executed,
            control.passed,
            control.environment_failure,
        ) {
            (true, true, false) => passed += 1,
            (_, true, _) => unknown += 1,
            (_, false, true) => environment += 1,
            (true, false, false) => failed += 1,
            (false, false, false) if !control.started_at.is_empty() => not_executed += 1,
            (false, false, false) => unknown += 1,
        }
    }
    if json {
        return json_bytes(&serde_json::json!({
            "schema_version": 1,
            "passed": passed,
            "failed": failed,
            "environment_failure": environment,
            "not_executed": not_executed,
            "unknown": unknown,
        }));
    }
    let text = if english {
        format!("Recorded controls: passed {passed}, failed {failed}, environment failure {environment}, not executed {not_executed}, unknown {unknown}.\n")
    } else {
        format!("Contrôles enregistrés : réussites {passed}, échecs {failed}, échecs d’environnement {environment}, non exécutés {not_executed}, inconnus {unknown}.\n")
    };
    Ok(text.into_bytes())
}

/// Read a single Work with the ordinary Root reader. Inspect stored results
/// only; exclude controls configured without a result and all historical
/// receipts. Close the store before output and preserve read/close errors.
/// This summary grants no authority, freshness, retry or acceptance.
pub(super) fn diagnostics(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || !a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let store = swarm_engine::RootStore::open(std::path::Path::new(&a.root), false)
        .map_err(|error| CliError::Root(Box::new(error)))?;
    let result = store
        .read_work(&a.pos[2])
        .map_err(|error| CliError::Root(Box::new(error)))
        .and_then(|work| {
            let controls = work
                .tasks
                .into_iter()
                .flatten()
                .filter_map(|task| task.automatic_validation.and_then(|record| record.controls))
                .flatten();
            render_validation_diagnostics(controls, a.json, a.language == "en")
                .map_err(CliError::Output)
        });
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(primary), Ok(())) => Err(primary),
        (Ok(_), Err(error)) => Err(CliError::Root(Box::new(error))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

#[cfg(test)]
mod validation_diagnostics_tests {
    use super::*;
    use swarm_engine::ValidationControlResult;

    #[test]
    fn diagnostic_counts_use_execution_evidence_without_private_fields() {
        let controls = [
            (true, true, false, ""),
            (true, false, false, ""),
            (false, false, true, ""),
            (false, false, false, "observed"),
            (false, false, false, ""),
            (false, true, false, "contradictory"),
            (true, true, true, "contradictory"),
        ]
        .map(|(executed, passed, environment_failure, started_at)| {
            ValidationControlResult {
                executed,
                passed,
                environment_failure,
                started_at: started_at.into(),
                id: "private identifier".into(),
                command: Some(vec!["private command".into()]),
                review_output: "private diagnostic".into(),
                ..ValidationControlResult::default()
            }
        });
        let journal =
            render_validation_diagnostics(controls.clone().into_iter(), true, false).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&journal).unwrap(),
            serde_json::json!({"schema_version":1,"passed":1,"failed":1,"environment_failure":1,"not_executed":1,"unknown":3})
        );
        assert_eq!(
            render_validation_diagnostics(controls.into_iter(), false, true).unwrap(),
            b"Recorded controls: passed 1, failed 1, environment failure 1, not executed 1, unknown 3.\n"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn validation_diagnostics_cli_reads_without_running_controls() {
        let area = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(swarm_engine::fallback_area);
        let fixture = tempfile::tempdir_in(area).unwrap();
        let mut env = swarm_engine::SystemEnvironment;
        let mut store = swarm_engine::RootStore::initialize(fixture.path(), &mut env).unwrap();
        let work = store.execute_external(
            "",
            "work.create",
            br#"{"schema_version":1,"event_id":"p03-work","expected_revision":0,"title":"P03 fixture","objective":"Observe stored results","scope":"Owned data only","criteria":["Read only"]}"#,
            &mut env,
        ).unwrap().result.work;
        store.close().unwrap();
        let db_path = fixture.path().join(".swarm/state.db");
        let before = std::fs::read(&db_path).unwrap();
        let mut args = vec![
            "task".into(),
            "validation-diagnostics".into(),
            work.id,
            "--root".into(),
            fixture.path().to_str().unwrap().into(),
            "--json".into(),
        ];
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(crate::run(&args, "en", &mut out, &mut err), 0);
        assert!(err.is_empty());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&out).unwrap(),
            serde_json::json!({"schema_version":1,"passed":0,"failed":0,"environment_failure":0,"not_executed":0,"unknown":0})
        );
        args[2] = "p03-missing".into();
        out.clear();
        assert_ne!(crate::run(&args, "en", &mut out, &mut err), 0);
        assert!(out.is_empty() && !err.is_empty());
        assert_eq!(std::fs::read(&db_path).unwrap(), before);
    }
}
