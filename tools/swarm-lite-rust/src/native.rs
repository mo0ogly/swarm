//! Single-use Codex resume path for an operator-observed idle thread.
//! The observer owns freshness and authorization. A CLI exit never closes a task.
use crate::{
    diagnostic::{self, Failure},
    handoff::*,
    run,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    env,
    fs::File,
    io::BufRead,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Trusted coordinator input, separate from both the worker reply and Lite's database.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    schema: u8,
    thread: String,
    turn: String,
    status: String,
    task: String,
    revision: i32,
    coordinator: String,
    client: PathBuf,
    client_sha256: String,
    client_origin: Option<ClientOrigin>,
    reconciled_turn: Option<String>,
}
/// Explicit opt-in. Previously pinned CLI observations remain readable.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ClientOrigin {
    Desktop,
}

/// Resolve the Desktop-provided executable only. Never select another client through PATH.
fn desktop_path() -> Result<PathBuf> {
    let raw = PathBuf::from(
        env::var_os("CODEX_APP_RUNTIME_CLI_PATH").context("Desktop client unavailable")?,
    );
    ensure!(raw.is_absolute(), "absolute Desktop path required");
    let path = raw.canonicalize()?;
    ensure!(
        path.file_name().is_some_and(|x| x == "codex") && path.is_file(),
        "invalid Desktop client"
    );
    Ok(path)
}
/// Read the installed Desktop image, without launching it or touching a ledger.
pub fn desktop_identity() -> Result<Value> {
    let path = desktop_path()?;
    Ok(json!({"client_origin":"desktop","client":path,"client_sha256":hash(&read(&path)?)}))
}
/// Refuse installation drift before reserving or starting. The coordinator pins
/// the trusted digest independently. This is not a guarantee against hostile replacement.
fn check_image(stop: &Stop) -> Result<()> {
    if stop.client_origin.is_some() {
        ensure!(
            desktop_path()? == stop.client,
            "selected client differs from Desktop"
        );
    }
    ensure!(
        hash(&read(&stop.client)?) == stop.client_sha256,
        "Codex executable changed"
    );
    Ok(())
}
/// Codex expects a UUID here. Never fall back to a named or most-recent chat.
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
/// Ask the installed read-only mandate CLI for this exact project and session.
/// Return reminder availability separately from assignment validity. Missing or duplicate decisions fail closed.
pub fn mandate(s: &Source) -> Result<bool> {
    let script = PathBuf::from(env::var_os("HOME").context("missing user home")?)
        .join(".codex/skills/reprise-mandat/scripts/reprise.py");
    let out = Command::new("python3")
        .arg("-IB")
        .arg(script)
        .arg("pending")
        .args([
            "--expect-project",
            &s.project,
            "--session",
            &s.thread,
            "--next",
        ])
        .current_dir(&s.project)
        .output()?;
    ensure!(
        out.status.success(),
        "mandatory assignment lookup failed ({})",
        out.status
    );
    let view: Value = serde_json::from_slice(&out.stdout)?;
    decision(&view, &s.task, s.revision)
}
/// Require one ready revision and its linked review check. Only Stop consumes the reminder.
fn decision(view: &Value, task: &str, rev: i32) -> Result<bool> {
    let matches = |v: &Value| v["task"] == task && v["revision"] == rev;
    let mut rows = view["ready"]
        .as_array()
        .context("missing readiness")?
        .iter()
        .filter(|v| v["task"] == task);
    let row = rows.next().context("assignment absent")?;
    ensure!(
        view["register"] == "present"
            && matches(row)
            && rows.next().is_none()
            && view["plan_check"]["checks"]
                .as_array()
                .context("missing linked plan")?
                .iter()
                .any(|v| matches(v) && v["check"] == "review_ready"),
        "review not currently assigned"
    );
    row["available"].as_bool().context("missing reminder state")
}
/// A consumed or invalidated reminder requires reconciliation by the external
/// coordinator for the last observed turn, never a reset of reminder state.
fn reconcile(available: bool, turn: &str, confirmed: Option<&str>) -> Result<()> {
    ensure!(
        available || confirmed == Some(turn),
        "coordinator reconciliation required after reminder change"
    );
    Ok(())
}
/// Refuse active, unrelated or changed observations before either reservation.
fn observation(root: &Path, s: &Source, key: &str) -> Result<(Stop, String)> {
    let data = read(&root.join("stop.json"))?;
    let stop: Stop = serde_json::from_slice(&data)?;
    ensure!(
        stop.schema == 1
            && stop.status == "idle"
            && stop.coordinator == s.coordinator
            && stop.thread == s.thread
            && uuid(&stop.thread)
            && uuid(&stop.turn)
            && stop.task == key
            && stop.revision == s.revision,
        "missing matching idle observation"
    );
    ensure!(
        stop.client.canonicalize()? == stop.client
            && stop.client.file_name().is_some_and(|x| x == "codex")
            && swarm_identity_contract::digest(stop.client_sha256.as_bytes()),
        "invalid pinned Codex client"
    );
    Ok((stop, hash(&data)))
}
/// Only the trusted bridge can be selected here. The lab adds its neutral event message.
pub fn config(root: &Path, repo: &Path, s: &Source, key: &str) -> Result<Value> {
    let (stop, stamp) = observation(root, s, key)?;
    reconcile(mandate(s)?, &stop.turn, stop.reconciled_turn.as_deref())?;
    check_image(&stop)?;
    Ok(
        json!({"session":s.thread,"project":s.project,"argv":[env::current_exe()?,"codex-client",root,repo,key,s.revision.to_string(),stamp,"{session}"]}),
    )
}
/// Check JSONL lifecycle in order. Retain neither private tool output nor raw client data.
pub(crate) fn lifecycle(stream: impl BufRead, thread: &str) -> Result<()> {
    let mut state = 0;
    for line in stream.lines() {
        let v: Value = serde_json::from_str(&line?)?;
        match v["type"].as_str() {
            Some("thread.started") if state == 0 && v["thread_id"] == thread => state = 1,
            Some("turn.started") if state == 1 => state = 2,
            Some("turn.completed") if state == 2 => state = 3,
            Some("item.started" | "item.updated" | "item.completed") if state == 2 => {}
            Some("turn.failed" | "error") => return Err(diagnostic::event(&v)),
            _ => anyhow::bail!("unexpected native event or thread; reconcile"),
        }
    }
    ensure!(state == 3, "incomplete native turn");
    Ok(())
}
/// Called by fire after its atomic launch decision. Claim exactly once, recheck the
/// source under lock, and send only the token-free assignment on stdin.
pub fn client(args: &[String]) -> Result<Value> {
    let [_, dir, repo, key, rev, stamp, thread, _message] = args else {
        anyhow::bail!("missing trigger arguments")
    };
    let root = Path::new(dir);
    ensure!(
        env::var_os("SWARM_LITE_LAB_DIR").as_deref() == Some(root.as_os_str()),
        "missing lab context"
    );
    let s: Source = serde_json::from_slice(&read(&root.join("source.json"))?)?;
    let (stop, id) = observation(root, &s, key)?;
    ensure!(
        &id == stamp
            && &s.thread == thread
            && s.key()? == *key
            && s.revision.to_string() == *rev
            && env::current_dir()? == Path::new(&s.project),
        "stale native launch"
    );
    check_image(&stop)?;
    reconcile(mandate(&s)?, &stop.turn, stop.reconciled_turn.as_deref())?;
    let envelope = run(&[
        "claim".into(),
        dir.clone(),
        repo.clone(),
        key.clone(),
        rev.clone(),
    ])?;
    let lock = File::open(root)?;
    lock.try_lock()?;
    let current: Source = serde_json::from_slice(&read(&root.join("source.json"))?)?;
    ensure!(
        current.key()? == *key
            && observation(root, &current, key)?.1 == id
            && crate::status(Path::new(repo), &root.join("lite.sqlite3"), &current, key)?["state"]
                == "claimed",
        "assignment changed before native call"
    );

    let prompt=format!("Reprise autorisée en lecture seule après le tour {}. Vérifie le mandat courant et le fil avant toute action. Tâche {} tentative {} révision {}. Empreinte du rapport {}. Enveloppe Lite {}. Rends le livrable dans ce fil avec la référence du premier acte vérifiable. Aucun droit nouveau, aucune auto-acceptation.",stop.turn,s.task,s.attempt,rev,s.report_sha256,envelope);
    check_image(&stop)?;
    reconcile(
        mandate(&current)?,
        &stop.turn,
        stop.reconciled_turn.as_deref(),
    )?;
    let child = Command::new(&stop.client)
        .args(["exec", "resume", "--json", thread, "-"])
        .env_remove("SWARM_LITE_LAB_DIR")
        .env_remove("CODEX_THREAD_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Failure::spawn)?;
    drop(lock);
    diagnostic::observe(child, &prompt, thread)?;
    let witness = json!({"client_sha256":stop.client_sha256,"desktop":stop.client_origin.is_some(),"attempt":s.attempt,"report_sha256":s.report_sha256,"thread":thread,"previous_turn":stop.turn,"task":key,"revision":s.revision,"client_turn":"completed","effect":"requires_independent_review"});
    save(&root.join("native.json"), &serde_json::to_vec(&witness)?).map_err(Failure::witness)?;
    Ok(witness)
}
/// Bind the redacted callback to the observed launch. A missing record blocks recovery.
pub fn record_exit(
    root: &Path,
    s: &Source,
    key: &str,
    stamp: &str,
    failure: &Failure,
) -> Result<()> {
    ensure!(
        failure.exited() && observation(root, s, key)?.1 == stamp,
        "launch observation changed"
    );
    let data =
        json!({"schema":1,"task":key,"revision":s.revision,"stop_sha256":stamp,"failure":failure});
    save(&root.join("client-exit.json"), &serde_json::to_vec(&data)?)
}

/// Under the publisher lock, validate the independent public reconciliation and
/// consume one dispatch permission. No message is sent. Lost output must be reconciled.
pub fn reserve_public(root: &Path, s: &Source, key: &str) -> Result<()> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Exit {
        schema: u8,
        task: String,
        revision: i32,
        stop_sha256: String,
        failure: Failure,
    }
    let (stop, stamp) = observation(root, s, key)?;
    let exit: Exit = serde_json::from_slice(&read(&root.join("client-exit.json"))?)?;
    ensure!(
        exit.schema == 1
            && exit.task == key
            && exit.revision == s.revision
            && exit.stop_sha256 == stamp
            && exit.failure.exited(),
        "unconfirmed client exit"
    );
    let approval = read(&root.join("recovery.json"))?;
    let decision: Value = serde_json::from_slice(&approval)?;
    ensure!(
        decision
            == json!({"schema":1,"task":key,"revision":s.revision,"thread":s.thread,"turn":stop.turn,"coordinator":s.coordinator,"attempt":s.attempt,"no_effect":true,"authorized":true}),
        "public reconciliation mismatch"
    );
    let marker = root.join("public-reserved.json");
    ensure!(!marker.try_exists()?, "public handoff already reserved");
    for name in ["native.json", "review.txt", "result.json", "decision.json"] {
        ensure!(!root.join(name).try_exists()?, "possible effect; reconcile");
    }
    mandate(s)?;
    save(&marker, &approval)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_current_assignment() {
        let mut v = json!({"register":"present","ready":[{"task":"t","revision":4,"available":true}],"plan_check":{"checks":[{"task":"t","revision":4,"check":"review_ready"}]}});
        decision(&v, "t", 4).unwrap();
        assert!(decision(&v, "t", 3).is_err());
        assert!(decision(&v, "other", 4).is_err());
        v["ready"][0]["available"] = json!(false);
        assert!(!decision(&v, "t", 4).unwrap());
        v["ready"][0]["available"] = Value::Null;
        assert!(decision(&v, "t", 4).is_err());
        v["ready"][0]["available"] = json!(true);
        v["plan_check"]["checks"] = json!([]);
        assert!(decision(&v, "t", 4).is_err());
    }
    #[test]
    fn consumed_reminder_requires_current_reconciliation() {
        reconcile(true, "a", None).unwrap();
        assert!(reconcile(false, "a", None).is_err());
        assert!(reconcile(false, "a", Some("b")).is_err());
        reconcile(false, "a", Some("a")).unwrap();
    }
    #[test]
    fn lifecycle_refuses_wrong_incomplete_and_duplicate() {
        let data=b"{\"type\":\"thread.started\",\"thread_id\":\"a\"}\n{\"type\":\"turn.started\"}\n{\"type\":\"turn.completed\"}\n";
        assert!(lifecycle(&data[..], "a").is_ok());
        assert!(lifecycle(&data[..], "b").is_err());
        assert!(lifecycle(&data[..data.len() - 10], "a").is_err());
        assert!(lifecycle([&data[..], &data[..]].concat().as_slice(), "a").is_err());
    }
}
