//! Stored-agent observation, durable stop and unregistered-launch cancellation.
use super::{json_bytes, write_output, Arguments, CliError};
use std::{io::Write, path::Path};

/// Execute list/show/stop/reconcile/logs/history and declared guard replay through native RootStore.
/// List currently supports ordinary Works without tasks/planning/agents only.
/// Strict argument checks precede opening; show never infers a live process from
/// stored PID/heartbeat. Dialogue boundaries remain unsupported; manual preview/prepare dispatch below.
/// Stop records intent only; reconcile cancels an unregistered manual attempt or,
/// on Linux, replays a durable completion after its original supervisor departs.
/// Missing/stale/incomplete proof refuses; no provider is rerun or task accepted. Close/write/flush failures retain causes
/// and distinguish already-recorded lifecycle changes from failed output.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| v == "native-scope") {
        return native_scope(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| v == "run") {
        return run(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos
        .get(1)
        .is_some_and(|v| matches!(v.as_str(), "preview" | "prepare"))
    {
        return prepare(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| matches!(v.as_str(), "custody-preview" | "custody-plan" | "custody-retire")) {
        return custody_preview(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| matches!(v.as_str(), "custody-submitted-preview" | "custody-submitted-plan" | "custody-submitted-retire")) {
        return submitted_custody(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| v == "history") {
        return super::agent_history::execute(a, out);
    }
    #[cfg(target_os = "linux")]
    if a.pos.get(1).is_some_and(|v| matches!(v.as_str(), "closure-candidates" | "closure-preview" | "closure-rehearse" | "close-abandoned")) {
        return closure(a, out);
    }
    if a.pos.get(1).is_some_and(|v| v == "list") {
        return list(a, out);
    }
    if a.pos.get(1).is_some_and(|v| v == "logs") {
        return super::agent_logs::execute(a, out);
    }
    if a.pos.get(1).is_some_and(|v| v == "guard") {
        return guard(a, out);
    }
    if a.pos.get(1).is_some_and(|v| v == "limits") {
        return limits(a, out);
    }
    if a.pos.len() != 3
        || !a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let operation = a.pos[1].as_str();
    if !matches!(operation, "show" | "stop" | "reconcile") {
        return Err(CliError::Unsupported);
    }
    let stop = operation == "stop";
    let cancel = operation == "reconcile";
    let root_error = |e| CliError::Root(Box::new(e));
    let mut store =
        swarm_engine::RootStore::open(Path::new(&a.root), stop || cancel).map_err(root_error)?;
    let mut recorded = false;
    let result = (|| {
        let agent = if stop {
            let agent = store
                .stop_agent(&a.pos[2], &mut swarm_engine::SystemEnvironment)
                .map_err(root_error)?;
            recorded = true;
            agent
        } else if cancel {
            #[cfg(target_os = "linux")]
            let agent = store
                .reconcile_agent(&a.pos[2], &mut swarm_engine::SystemEnvironment)
                .map_err(root_error)?;
            #[cfg(not(target_os = "linux"))]
            let agent = store
                .cancel_queued_agent(&a.pos[2], &mut swarm_engine::SystemEnvironment)
                .map_err(root_error)?;
            recorded = true;
            agent
        } else {
            let agent = store.read_agent(&a.pos[2]).map_err(root_error)?;
            if agent.mode == "dialogue" {
                return Err(CliError::Unsupported);
            }
            agent
        };
        if stop {
            if a.json {
                json_bytes(
                    &serde_json::json!({"desired":agent.desired,"termination_confirmed":false}),
                )
                .map_err(CliError::Output)
            } else {
                Ok(if a.language == "en" {
                    b"Stop requested; termination has not been confirmed.\n".to_vec()
                } else {
                    "Arrêt demandé ; fin du processus non confirmée.\n"
                        .as_bytes()
                        .to_vec()
                })
            }
        } else if cancel {
            if a.json {
                json_bytes(&serde_json::json!({"agent":agent,"cancelled_before_start":agent.supervisor_pid==0,"completion_recovered":agent.supervisor_pid!=0,"accepted_by_cancellation":false})).map_err(CliError::Output)
            } else if agent.supervisor_pid != 0 {
                Ok(if a.language == "en" {
                    b"Native completion reconciled; the task still requires validation.\n".to_vec()
                } else {
                    "Fin native réconciliée ; la tâche exige encore une validation.\n"
                        .as_bytes()
                        .to_vec()
                })
            } else {
                Ok(if a.language == "en" {
                    b"Unregistered launch cancelled; cancellation does not accept the task.\n"
                        .to_vec()
                } else {
                    "Lancement non pris en charge annulé ; l’annulation ne valide pas la tâche.\n"
                        .as_bytes()
                        .to_vec()
                })
            }
        } else {
            let now = swarm_engine::system_timestamp()
                .map_err(|e| root_error(swarm_engine::RootStoreError::Runtime(e)))?;
            let heartbeat = swarm_engine::observe_agent_heartbeat(&agent, &now)
                .map_err(|e| root_error(swarm_engine::RootStoreError::Launch(Box::new(e))))?;
            let observed = if !agent.is_active() {
                agent.status.as_str()
            } else if heartbeat.is_some() {
                "native-heartbeat/process-liveness-unverified"
            } else {
                "unknown/native-supervision-unported"
            };
            json_bytes(&serde_json::json!({"agent":agent,"desired":agent.desired,"observed_status":observed,"supervision_heartbeat":heartbeat}))
                .map_err(CliError::Output)
        }
    })();
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    };
    result.map(|()| 0).map_err(|primary| {
        if recorded && cancel {
            CliError::AgentCancellationPreserved {
                primary: Box::new(primary),
                english: a.language == "en",
            }
        } else if recorded {
            CliError::AgentStopPreserved {
                primary: Box::new(primary),
                english: a.language == "en",
            }
        } else {
            primary
        }
    })
}

/// `agent closure-candidates`: list every Agent recorded active in the Root
/// with the result of its closure preview. Opens the Root read-only, takes no
/// ID, input or output file. JSON prints `{schema_version, candidates}`; text
/// prints one line per Agent in the selected language, or a single line when
/// none is recorded active. A refused entry carries the engine's stable code
/// and is expected for an Agent whose supervisor is alive. Root open, listing,
/// close and output failures are returned with their cause; nothing is written.
#[cfg(target_os = "linux")]
fn closure_candidates(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 2 || !a.input.is_empty() || !a.output.is_empty()
        || a.server || !a.task.is_empty() || a.phase != "delivery" {
        return Err(CliError::Usage);
    }
    let english = a.language == "en";
    let root_error = |e| CliError::Root(Box::new(e));
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), false).map_err(root_error)?;
    let result = store.list_closure_candidates().map_err(root_error).and_then(|candidates| {
        if a.json {
            return json_bytes(&serde_json::json!({"schema_version":1,"candidates":candidates})).map_err(CliError::Output);
        }
        if candidates.is_empty() {
            return Ok(if english { "No agent is recorded active.\n" } else { "Aucun agent n’est noté actif.\n" }.as_bytes().to_vec());
        }
        let mut text = String::new();
        for c in &candidates {
            text.push_str(&match (c.refusal, english) {
                (None, true) => format!("{} ({}, task {}): closable by the operator; receipt {}\n", c.agent_id, c.status, c.task_id, c.receipt_sha256.as_deref().unwrap_or("")),
                (None, false) => format!("{} ({}, tâche {}) : clôture opérateur possible ; empreinte {}\n", c.agent_id, c.status, c.task_id, c.receipt_sha256.as_deref().unwrap_or("")),
                (Some(code), true) => format!("{} ({}, task {}): not closable, {}\n", c.agent_id, c.status, c.task_id, code),
                (Some(code), false) => format!("{} ({}, tâche {}) : clôture impossible, {}\n", c.agent_id, c.status, c.task_id, code),
            });
        }
        text.push_str(if english { "Listing only. Nothing was changed.\n" } else { "Liste uniquement. Rien n’a été modifié.\n" });
        Ok(text.into_bytes())
    });
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup { primary: Box::new(primary), cleanup: Box::new(cleanup) }),
    }
}
/// Preview or apply the explicit operator closure of a failed Agent whose
/// supervisor belonged to an earlier boot of this host.
/// `agent closure-preview ID` opens the Root read-only and prints what a
/// closure would bind to, including the receipt digest to copy. It checks the
/// journal, the owner and, for a managed repository, the after-execution
/// worker check the closure will repeat; a refusal of that check is returned
/// with its code. A successful preview is an observation: it does not
/// authorize or guarantee closure. The task transition is computed and
/// discarded; the reservation comparison is not previewed.
/// `agent closure-rehearse ID --input FILE` runs the whole closure for the same
/// request under the write lock and rolls it back: it reports the status the
/// closure would record, or the closure's own refusal, and persists nothing.
/// `agent close-abandoned ID --input FILE` applies the strict version 1 request
/// `{schema_version, agent_id, receipt_sha256}`. Both need an exact ID; the
/// closure needs an input and the preview refuses one. Engine refusals keep
/// their stable code and change nothing. The output never carries the prompt,
/// capture, host or process stamps. When the closure is recorded but output or
/// close fails, the error says so and asks to re-read the Agent before any
/// replay; a replay of the same request writes nothing. The task is never
/// accepted by this command.
#[cfg(target_os = "linux")]
fn closure(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos[1] == "closure-candidates" {
        return closure_candidates(a, out);
    }
    let rehearse = a.pos[1] == "closure-rehearse";
    let apply = rehearse || a.pos[1] == "close-abandoned";
    if a.pos.len() != 3 || apply == a.input.is_empty() || !a.output.is_empty()
        || a.server || !a.task.is_empty() || a.phase != "delivery" {
        return Err(CliError::Usage);
    }
    let english = a.language == "en";
    let root_error = |e| CliError::Root(Box::new(e));
    let raw = if !apply {
        None
    } else if a.input == "-" {
        Some(swarm_engine::read_command_document(&mut std::io::stdin().lock()).map_err(CliError::CommandInput)?)
    } else {
        Some(swarm_engine::read_command_file(Path::new(&a.input)).map_err(CliError::CommandInput)?)
    };
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), apply).map_err(root_error)?;
    let mut recorded = false;
    let result = (|| {
        let Some(raw) = raw.as_deref() else {
            let preview = store.preview_agent_closure(&a.pos[2]).map_err(root_error)?;
            return if a.json {
                json_bytes(&preview).map_err(CliError::Output)
            } else if english {
                Ok(format!("Agent {} ({}) has a closure journal and owner proof: outcome {}, proof {}.\nReceipt digest to copy into the request: {}\nManaged-repository check: {}.\nPreview only: closure repeats every check and may still refuse. Nothing was changed.\n",
                    preview.agent_id, preview.status, preview.outcome, preview.owner_proof, preview.receipt_sha256,
                    if preview.repository_check == "verified" { "passed" } else { "not applicable (no managed repository)" }).into_bytes())
            } else {
                Ok(format!("L’agent {} ({}) dispose d’un journal de clôture et d’une preuve de propriétaire : issue {}, preuve {}.\nEmpreinte du journal à recopier dans la demande : {}\nContrôle du dépôt géré : {}.\nAperçu uniquement : la clôture refait chaque contrôle et peut encore refuser. Rien n’a été modifié.\n",
                    preview.agent_id, preview.status, preview.outcome, preview.owner_proof, preview.receipt_sha256,
                    if preview.repository_check == "verified" { "réussi" } else { "sans objet (pas de dépôt géré)" }).into_bytes())
            };
        };
        if rehearse {
            let outcome = store
                .rehearse_abandoned_agent_closure(&a.pos[2], raw, &mut swarm_engine::SystemEnvironment)
                .map_err(root_error)?;
            return if a.json {
                json_bytes(&serde_json::json!({"schema_version":1,"agent_id":outcome.agent.id,"work_id":outcome.agent.work_id,
                    "task_id":outcome.agent.task_id,"status":outcome.agent.status,"replayed":outcome.replayed,
                    "receipt_sha256":outcome.receipt_sha256,"owner_proof":outcome.owner_proof,"rehearsal":true,"applied":false}))
                    .map_err(CliError::Output)
            } else {
                Ok(match (outcome.replayed, english) {
                    (false, true) => format!("Rehearsal: closing agent {} would record {}. Every closure step ran and was rolled back; nothing was changed.\n", outcome.agent.id, outcome.agent.status),
                    (true, true) => format!("Rehearsal: agent {} is already closed as {}; no closure step ran and nothing was changed.\n", outcome.agent.id, outcome.agent.status),
                    (false, false) => format!("Répétition : la clôture de l’agent {} enregistrerait {}. Toutes les étapes de la clôture ont été exécutées puis annulées ; rien n’a été modifié.\n", outcome.agent.id, outcome.agent.status),
                    (true, false) => format!("Répétition : l’agent {} est déjà clos en {} ; aucune étape de clôture n’a été exécutée et rien n’a été modifié.\n", outcome.agent.id, outcome.agent.status),
                }.into_bytes())
            };
        }
        let outcome = store
            .close_abandoned_agent(&a.pos[2], raw, &mut swarm_engine::SystemEnvironment)
            .map_err(root_error)?;
        recorded = !outcome.replayed;
        if a.json {
            json_bytes(&serde_json::json!({"schema_version":1,"agent_id":outcome.agent.id,"work_id":outcome.agent.work_id,
                "task_id":outcome.agent.task_id,"status":outcome.agent.status,"replayed":outcome.replayed,
                "receipt_sha256":outcome.receipt_sha256,"owner_proof":outcome.owner_proof,"accepted_by_closure":false}))
                .map_err(CliError::Output)
        } else {
            Ok(match (outcome.replayed, english) {
                (false, true) => format!("Agent {} closed as {}; the original failure is kept and the task still requires review.\n", outcome.agent.id, outcome.agent.status),
                (true, true) => format!("Agent {} was already closed as {}; nothing was changed.\n", outcome.agent.id, outcome.agent.status),
                (false, false) => format!("Agent {} clos en {} ; l’échec d’origine est conservé et la tâche exige encore une revue.\n", outcome.agent.id, outcome.agent.status),
                (true, false) => format!("L’agent {} était déjà clos en {} ; rien n’a été modifié.\n", outcome.agent.id, outcome.agent.status),
            }.into_bytes())
        }
    })();
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary), cleanup: Box::new(cleanup),
        }),
    };
    result.map(|()| 0).map_err(|primary| if recorded {
        CliError::AgentExecutionPreserved { primary: Box::new(primary), english }
    } else { primary })
}

/// Project a prepared agent's retained scope for explicit operator mapping.
/// Requires an exact ID and JSON output; never launches, authenticates or grants
/// rights. Source/close/output causes survive; callers must not use this staleable
/// observation as a runtime identity capability.
#[cfg(target_os = "linux")]
fn native_scope(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3 || !a.json || !a.input.is_empty() || !a.output.is_empty()
        || a.server || !a.task.is_empty() || a.phase != "delivery" {
        return Err(CliError::Usage);
    }
    let root_error = |e| CliError::Root(Box::new(e));
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), false)
        .map_err(root_error)?;
    let result = store.native_agent_scope(&a.pos[2]).map_err(root_error)
        .and_then(|scope| json_bytes(&scope).map_err(CliError::Output));
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => { write_output(out, &bytes)?; Ok(0) },
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary), cleanup: Box::new(cleanup),
        }),
    }
}

/// Read a strict fixture/diagnostic preview and current saved Admin values.
/// Actual RootStore resolves scope overlays; output errors stay errors and every
/// path closes the store. This grants no launch or previous-attempt authenticity.
fn limits(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 5
        || a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let raw = if a.input == "-" {
        swarm_engine::read_command_document(&mut std::io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    }
    .map_err(CliError::CommandInput)?;
    let input = swarm_engine::decode_runtime_limit_preview(&raw)
        .map_err(|e| CliError::Root(Box::new(swarm_engine::RootStoreError::RunLimitsBody(e))))?;
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), false)
        .map_err(|e| CliError::Root(Box::new(e)))?;
    let result = store
        .preview_agent_limits(&a.pos[2], &a.pos[3], &a.pos[4], &input)
        .map_err(|e| CliError::Root(Box::new(e)))
        .and_then(|value| {
            json_bytes(
                &serde_json::json!({"limits":value,"preview_only":true,"launch_authorized":false}),
            )
            .map_err(CliError::Output)
        });
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(CliError::Root(Box::new(e))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Prepare a strict manual launch through the native factory, without starting
/// a child. Preview rolls SQL back; durable admission survives output/flush/close
/// failure and returns a specific diagnostic for reread/replay. Invalid input
/// fails before opening the root; original typed causes and cleanup are retained.
#[cfg(target_os = "linux")]
fn prepare(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let raw = if a.input == "-" {
        swarm_engine::read_command_document(&mut std::io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    }
    .map_err(CliError::CommandInput)?;
    let r = swarm_engine::decode_launch(&raw).map_err(|e| {
        CliError::Root(Box::new(swarm_engine::RootStoreError::Agent(
            swarm_engine::AgentStoreError::Body(e),
        )))
    })?;
    let preview = a.pos[1] == "preview";
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), true)
        .map_err(|e| CliError::Root(Box::new(e)))?;
    let mut recorded = false;
    let result=store.prepare_agent_launch(&a.pos[2],&r,preview,&mut swarm_engine::SystemEnvironment).map_err(|e|CliError::Root(Box::new(e))).and_then(|value| {
        recorded = !preview;
        if a.json {json_bytes(&serde_json::json!({"agent":value.agent,"created":value.created,"preview_only":value.preview_only,"process_started":false})).map_err(CliError::Output)}
        else {Ok(if a.language=="en" {if preview {b"Launch preview; no intention recorded or process started.\n".to_vec()}else{b"Launch intention recorded; no process started.\n".to_vec()}}else if preview {"Préparation simulée ; aucune intention enregistrée ni processus démarré.\n".as_bytes().to_vec()}else{"Intention enregistrée ; aucun processus démarré.\n".as_bytes().to_vec()})}
    });
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(CliError::Root(Box::new(e))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    };
    result.map(|()| 0).map_err(|primary| {
        if recorded {
            CliError::AgentLaunchPreserved {
                primary: Box::new(primary),
                english: a.language == "en",
            }
        } else {
            primary
        }
    })
}

/// Read-only declared-event diagnostic for a stored agent. Strict transport/JSON
/// checks precede opening; RootStore checks row consistency and frozen policy.
/// No caller trace is authority, execution proof or stop command. Every outcome
/// explicitly closes the store; primary/cleanup and output/flush failures remain
/// failures, with no new lifecycle state or consumed budget to undo.
fn guard(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let raw = if a.input == "-" {
        swarm_engine::read_command_document(&mut std::io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    }
    .map_err(CliError::CommandInput)?;
    let root_error = |e| CliError::Root(Box::new(e));
    let trace = swarm_engine::decode_agent_guard_trace(&raw)
        .map_err(|e| root_error(swarm_engine::RootStoreError::Guard(e)))?;
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), false).map_err(root_error)?;
    let result = store
        .replay_agent_guard(&a.pos[2], &trace)
        .map_err(root_error)
        .and_then(|v| json_bytes(&v).map_err(CliError::Output));
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(root_error(e)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Execute foreground native manual supervision and report its settled Agent.
/// Exit is never task acceptance. Output/close failures preserve the fact that
/// lifecycle effects may already be durable; caller must reread before replay.
#[cfg(target_os = "linux")]
fn run(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || !a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), true)
        .map_err(|e| CliError::Root(Box::new(e)))?;
    let result = store.run_agent(&a.pos[2]);
    let settled = result.is_ok();
    let result = result
        .map_err(|e| CliError::Root(Box::new(e)))
        .and_then(|v| json_bytes(&v).map_err(CliError::Output));
    let result = match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(CliError::Root(Box::new(e))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    };
    // The original CLI error chain remains intact. A settled process must never
    // be mistaken for a failed preparation which can be blindly relaunched.
    result.map(|()| 0).map_err(|primary| {
        if settled {
            CliError::AgentExecutionPreserved {
                primary: Box::new(primary),
                english: a.language == "en",
            }
        } else {
            primary
        }
    })
}

/// `agent list <work>`: emit the native cockpit snapshot document for one Work.
///
/// Dedicated helper, handled before show/stop/reconcile. Strict argument
/// checks precede opening, exactly like the adjacent read paths. The Root is
/// opened read-only; Linux projects the 14-key legacy JSON document with or
/// without --json, matching the Go list behavior. Every path closes the
/// store, and close and write/flush failures retain their causes. This first
/// public slice is not the full agent list: works with nonempty tasks,
/// planning or retained agents are refused by the Root projection with
/// explicit unported codes; no launch, consent or mutation follows.
fn list(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 3
        || !a.input.is_empty()
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    list_snapshot(a, out)
}

/// Linux body: read-only Root open, `inspect_cockpit` projection and JSON
/// output regardless of --json. Store close and output errors stay errors.
#[cfg(target_os = "linux")]
fn list_snapshot(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let root_error = |e| CliError::Root(Box::new(e));
    let mut store = swarm_engine::RootStore::open(Path::new(&a.root), false).map_err(root_error)?;
    let result = store
        .inspect_cockpit(&a.pos[2])
        .map_err(root_error)
        .and_then(|value| json_bytes(&value).map_err(CliError::Output));
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(e)) => Err(root_error(e)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Non-Linux: the cockpit snapshot slice needs the Linux material identity
/// readers, so the capability is refused instead of guessed.
#[cfg(not(target_os = "linux"))]
fn list_snapshot(_a: &Arguments, _out: &mut dyn Write) -> Result<u8, CliError> {
    Err(CliError::Unsupported)
}

/// Observe or plan with a read-only Root. Retirement requires its exact plan
/// and an existing writable Root. Close/output failures remain errors: an
/// interrupted retirement must be reconciled with the same plan. It grants
/// neither an Agent reservation nor authority to execute the task.
#[cfg(target_os = "linux")]
fn custody_preview(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let retire = a.pos[1] == "custody-retire";
    if a.pos.len() != 5 || retire == a.input.is_empty() || !a.output.is_empty()
        || a.server || !a.task.is_empty() || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let plan = if retire {
        let bytes = if a.input == "-" {
            swarm_engine::read_command_document(&mut std::io::stdin().lock())
        } else {
            swarm_engine::read_command_file(Path::new(&a.input))
        }.map_err(CliError::CommandInput)?;
        let plan: swarm_engine::ManagedWorkerCustodyObservation =
            serde_json::from_slice(&bytes).map_err(|_| CliError::Usage)?;
        if plan.work != a.pos[2] || plan.task != a.pos[3] || plan.original_event != a.pos[4] {
            return Err(CliError::Usage);
        }
        Some(plan)
    } else {
        None
    };
    let root_error = |e| CliError::Root(Box::new(e));
    let store = swarm_engine::RootStore::open(Path::new(&a.root), retire).map_err(root_error)?;
    let observation = match plan {
        Some(plan) => store.retire_managed_worker_copy(&plan),
        None if a.pos[1] == "custody-plan" =>
            store.plan_managed_worker_custody(&a.pos[2], &a.pos[3], &a.pos[4]),
        None => store.observe_managed_worker_custody(&a.pos[2], &a.pos[3], &a.pos[4]),
    };
    let result = observation.map_err(root_error)
        .and_then(|value| json_bytes(&value).map_err(CliError::Output));
    match (result, store.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Observe, plan or replay a submitted copy's custody without changing Work.
/// The writer requires the exact plan and emits only after the owned Root closes.
#[cfg(target_os = "linux")]
fn submitted_custody(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let retire = a.pos[1] == "custody-submitted-retire";
    if a.pos.len() != 5 || retire == a.input.is_empty() || !a.output.is_empty()
        || a.server || !a.task.is_empty() || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let (work, task, agent) = (&a.pos[2], &a.pos[3], &a.pos[4]);
    let plan = if retire {
        let bytes = if a.input == "-" {
            swarm_engine::read_command_document(&mut std::io::stdin().lock())
        } else {
            swarm_engine::read_command_file(Path::new(&a.input))
        }.map_err(CliError::CommandInput)?;
        let expected: swarm_engine::SubmittedWorkerRetirementPlan =
            serde_json::from_slice(&bytes).map_err(|_| CliError::Usage)?;
        let subject = &expected.observation;
        if (&subject.work, &subject.task, &subject.agent) != (work, task, agent) {
            return Err(CliError::Usage);
        }
        Some(expected)
    } else {
        None
    };
    let root_error = |error| CliError::Root(Box::new(error));
    let root = swarm_engine::RootStore::open(Path::new(&a.root), retire).map_err(root_error)?;
    let result = match plan {
        Some(plan) => root.retire_submitted_worker_copy(&plan).map_err(root_error)
            .and_then(|value| json_bytes(&value).map_err(CliError::Output)),
        None if a.pos[1] == "custody-submitted-plan" => root.plan_submitted_worker_retirement(work, task, agent)
            .map_err(root_error).and_then(|value| json_bytes(&value).map_err(CliError::Output)),
        None => root.observe_submitted_worker_custody(work, task, agent)
            .map_err(root_error).and_then(|value| json_bytes(&value).map_err(CliError::Output)),
    };
    match (result, root.close()) {
        (Ok(bytes), Ok(())) => write_output(out, &bytes).map(|()| 0),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(root_error(error)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}
