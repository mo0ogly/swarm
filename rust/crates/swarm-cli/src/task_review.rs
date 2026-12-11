//! Configured normal reviewer run and explicit no-exec original recovery.
use crate::{json_bytes, write_output, Arguments, CliError};
use std::io::{self, Write};
/// Operator wording of one recovery code, with the command to run. Codes come
/// from the engine (`REVIEW_WAIT_RECOVERIES`); an unknown code is shown as is.
fn recovery_text(code: &str, review: &str, work: &str, english: bool) -> String {
    let (fr, en, command) = match code {
        "publish-reviewed-task" => ("publier la tâche revue (contenu de REQUEST.json : voir swarm-rust --help)",
            "publish the reviewed task (REQUEST.json content: see swarm-rust --help)",
            format!("swarm-rust task publish {work} --root ROOT --input REQUEST.json")),
        "reconcile-current-review" => ("réconcilier la revue à partir de son original enregistré",
            "reconcile the review from its recorded original",
            format!("swarm-rust task review-reconcile {review} --root ROOT")),
        "retire-stale-review" => ("retirer la revue comme périmée", "retire the review as stale",
            format!("swarm-rust task review-retire-stale {review} --root ROOT")),
        "retire-unstarted-review" => ("retirer la revue jamais démarrée (contenu de REQUEST.json : voir swarm-rust --help)",
            "retire the review that never started (REQUEST.json content: see swarm-rust --help)",
            format!("swarm-rust task review-retire-unstarted {review} --root ROOT --input REQUEST.json")),
        "wait-for-review-owner" => ("attendre : le propriétaire de la revue n’est pas confirmé parti",
            "wait: the review’s owner is not confirmed gone", String::new()),
        "no-public-recovery" => ("aucune reprise publique connue : original illisible ou inapplicable, examen requis",
            "no known public recovery: original unreadable or not applicable, examination required", String::new()),
        other => return other.to_owned(),
    };
    let text = if english { en } else { fr };
    if command.is_empty() { text.to_owned() } else { format!("{text} — {command}") }
}
/// Print what the review role of one Work is waiting for.
///
/// `task review-status WORK --root ROOT [--json]`. Opens the Root read-only
/// and prints the engine's `review_waits`: with `--json` the entries as
/// returned, otherwise one line per wait in the selected language with the
/// command of its recovery. An empty list is a normal answer. Starts nothing,
/// writes nothing; the recovery is advice and its command repeats every guard.
/// Read, close, encode and output errors are returned without a partial line.
pub(super) fn status(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3 || !a.output.is_empty() || !a.input.is_empty() || a.server || !a.task.is_empty() || a.phase != "delivery" {
        return Err(CliError::Usage);
    }
    let root_error = |e| CliError::Root(Box::new(e));
    let store = swarm_engine::RootStore::open(std::path::Path::new(&a.root), false).map_err(root_error)?;
    let waits = match (store.review_waits(&a.pos[2]), store.close()) {
        (Ok(waits), Ok(())) => waits,
        (Err(e), Ok(())) | (Ok(_), Err(e)) => return Err(root_error(e)),
        (Err(primary), Err(cleanup)) => {
            return Err(CliError::RootCleanup { primary: Box::new(root_error(primary)), cleanup: Box::new(root_error(cleanup)) })
        }
    };
    let bytes = if a.json {
        json_bytes(&serde_json::json!({"schema_version": 1, "work": a.pos[2], "waits": waits})).map_err(CliError::Output)?
    } else {
        let english = a.language == "en";
        let mut text = String::new();
        if waits.is_empty() {
            text.push_str(if english { "The review role waits for nothing.\n" } else { "Le rôle de revue n’attend rien.\n" });
        }
        for wait in &waits {
            // `unknown` also covers a failed observation whose cause is not kept.
            let owner = |owner: &str| match (owner, english) {
                ("unknown", false) => "propriétaire inconnu (observation impossible)".to_owned(),
                ("unknown", true) => "owner unknown (observation failed)".to_owned(),
                (other, _) => other.to_owned(),
            };
            let state = match (wait.register, wait.owner, wait.original) {
                (Some(register), Some(o), Some(original)) => format!(" [{register}, {}, {original}]", owner(o)),
                _ => String::new(),
            };
            text.push_str(&format!("{} {}{} : {} → {}\n", wait.task_id, wait.review_id, state, wait.cause,
                recovery_text(wait.recovery, &wait.review_id, &a.pos[2], english)));
        }
        text.into_bytes()
    };
    write_output(out, &bytes).map(|()| 0)
}
/// Route bounded review input to Root's one authoritative controller. Review
/// takes Work/input; prelaunch retirement takes REVIEW_ID/input; original
/// recovery takes REVIEW_ID without input. No action accepts provider argv.
/// Close/encode/flush errors preserve already recorded Work and original causes;
/// no failed command implies rollback or permission to rerun a paid process.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let action = a.pos[1].as_str();
    let run = action == "review";
    let retire = action == "review-retire-unstarted";
    let takes_input = run || retire;
    if !matches!(
        action,
        "review" | "review-reconcile" | "review-retire-stale" | "review-retire-unstarted" | "review-archive-failure"
    ) || takes_input == a.input.is_empty()
    {
        return Err(CliError::Usage);
    }
    let raw = if takes_input {
        Some(
            if a.input == "-" {
                swarm_engine::read_command_document(&mut io::stdin().lock())
            } else {
                swarm_engine::read_command_file(std::path::Path::new(&a.input))
            }
            .map_err(CliError::CommandInput)?,
        )
    } else {
        None
    };
    let root_error = |e| CliError::Root(Box::new(e));
    let store =
        swarm_engine::RootStore::open(std::path::Path::new(&a.root), true).map_err(root_error)?;
    let mut known = None;
    let result = (|| {
        let outcome = if let Some(raw) = raw {
            if retire {
                #[cfg(target_os = "linux")]
                { store.retire_unstarted_task_review(&a.pos[2], &raw) }
                #[cfg(not(target_os = "linux"))]
                { Err(swarm_engine::RootStoreError::Refused("review-unstarted-platform-unported")) }
            } else {
                store.run_task_review(&a.pos[2], &raw)
            }
        } else if action == "review-retire-stale" {
            store.retire_stale_task_review(&a.pos[2])
        } else if action == "review-archive-failure" {
            store.archive_failed_task_review(&a.pos[2])
        } else {
            store.reconcile_task_review(&a.pos[2])
        }
        .map_err(root_error)?;
        known = Some((outcome.work.id.clone(), outcome.work.revision));
        json_bytes(&outcome).map_err(CliError::Output)
    })();
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(root_error(e)),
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
