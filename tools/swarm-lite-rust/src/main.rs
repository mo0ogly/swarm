//! Local coordinator bridge. No product database access, approvals or Swarm closure.
#![forbid(unsafe_code)]
mod diagnostic;
mod handoff;
mod native;
use anyhow::{bail, ensure, Context, Result};
use handoff::*;
use serde_json::{json, Value};
use std::{env, fs::File, os::unix::fs::MetadataExt, path::Path, process::Command};

/// Match one current task, including its contract. Never trust a previous status response.
fn status(repo: &Path, db: &Path, s: &Source, key: &str) -> Result<Value> {
    let all = lite(repo, db, vec!["status"])?;
    let mut rows = all["tasks"]
        .as_array()
        .context("tasks")?
        .iter()
        .filter(|r| r["id"] == key);
    let r = rows.next().context("missing task")?;
    ensure!(
        rows.next().is_none()
            && r["revision"] == s.revision
            && r["objective"] == s.objective
            && r["expected_delivery"] == s.expected_delivery
            && r["blockers"] == json!([])
            && r["approved_by"] == s.coordinator,
        "stale, blocked or unauthorized Lite task"
    );
    Ok(r.clone())
}
/// Reopen the private copy and compare the worker response before showing its contents.
fn inspect(root: &Path, s: &Source, key: &str) -> Result<(ResultRef, Vec<u8>)> {
    let bytes = read(&root.join("review.txt"))?;
    let r = result(key, s.revision, &bytes)?;
    let given: ResultRef = serde_json::from_slice(&read(&root.join("result.json"))?)?;
    ensure!(r == given, "wrong artifact, source or revision");
    Ok((r, bytes))
}
/// Match the protected coordinator decision. No decision is inferred from worker output.
fn reviewed(root: &Path, s: &Source, key: &str) -> Result<(ResultRef, Vec<u8>)> {
    let (r, bytes) = inspect(root, s, key)?;
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Decision {
        coordinator: String,
        reviewer: String,
        thread: String,
        receipt: ResultRef,
    }
    let d: Decision = serde_json::from_slice(&read(&root.join("decision.json"))?)?;
    ensure!(
        d.coordinator == s.coordinator
            && d.reviewer == s.reviewer
            && d.thread == s.thread
            && d.receipt == r,
        "independent decision mismatch"
    );
    Ok((r, bytes))
}

/// Consume an explicit event. The coordinator and the source publisher share a directory lock.
/// A stale event cannot select a newer assignment. A worker only needs the result subcommand.
fn run(a: &[String]) -> Result<Value> {
    if matches!(a,[op] if op=="desktop-identity") {
        return native::desktop_identity();
    }
    if a.first().is_some_and(|op| op == "codex-client") {
        return native::client(a);
    }
    if let [op, key, revision, path] = a {
        ensure!(
            op == "result" && swarm_identity_contract::digest(key.as_bytes()),
            "invalid worker invocation"
        );
        let rev = revision.parse::<i32>()?;
        ensure!(rev > 0, "invalid revision");
        return Ok(serde_json::to_value(result(
            key,
            rev,
            &read(Path::new(path))?,
        )?)?);
    }
    let [op, dir, repo, event, revision] = a else {
        bail!("expected ACTION PRIVATE_DIR LITE_REPO KEY REVISION or result KEY REVISION ARTIFACT")
    };
    let root = Path::new(dir);
    let repo = Path::new(repo);
    ensure!(
        root.canonicalize()? == root
            && root.is_dir()
            && root.metadata()?.mode() & 0o077 == 0
            && repo.canonicalize()? == repo
            && repo.is_dir(),
        "trusted canonical paths required"
    );
    let lock = File::open(root)?;
    lock.try_lock().context("coordinator busy")?;
    let current =
        || -> Result<Source> { Ok(serde_json::from_slice(&read(&root.join("source.json"))?)?) };
    let s = current()?;
    let key = s.key()?;
    if op == "plan" {
        ensure!(
            event == "-" && revision == "-",
            "plan takes two placeholders"
        );
        return Ok(s.plan(&key));
    }
    ensure!(
        *event == key && *revision == s.revision.to_string(),
        "stale event"
    );
    let fresh = || -> Result<()> {
        ensure!(current()?.key()? == key, "source changed");
        Ok(())
    };
    let db = root.join("lite.sqlite3");
    let row = status(repo, &db, &s, &key)?;
    let check = |state: &str| -> Result<()> {
        ensure!(row["state"] == state, "unexpected Lite state for {op}");
        fresh()
    };
    let token_file = root.join("claim");
    let call = |action: &str, tail: Vec<&str>| -> Result<Value> {
        let mut args = vec![action, &key, "--revision", revision];
        args.extend(tail);
        fresh()?;
        let v = lite(repo, &db, args)?;
        ensure!(
            v["revision"] == s.revision
                && (if action == "prepare" {
                    &v["task"]
                } else {
                    &v["id"]
                }) == &key,
            "controller identity mismatch"
        );
        Ok(v)
    };
    match op.as_str() {
        "claim" | "prepare" | "public-handoff" => {
            if op == "claim" {
                check("ready")?;
                ensure!(!token_file.try_exists()?, "existing claim; reconcile");
                let v = call("claim", vec![])?;
                ensure!(v["state"] == "claimed", "claim uncertain");
                save(
                    &token_file,
                    v["token"].as_str().context("missing token")?.as_bytes(),
                )?;
            } else {
                check("claimed")?
            }
            let token = String::from_utf8(read(&token_file)?)?;
            let envelope = call("prepare", vec!["--token", &token])?;
            ensure!(
                envelope["schema"] == 1
                    && envelope["objective"] == s.objective
                    && envelope["expected_delivery"] == s.expected_delivery
                    && envelope["upstream"].is_array()
                    && envelope.as_object().is_some_and(|o| o.len() == 6),
                "unexpected envelope"
            );
            fresh()?;
            if op == "public-handoff" {
                ensure!(
                    envelope["upstream"] == json!([])
                        && status(repo, &db, &s, &key)?["state"] == "claimed",
                    "claim changed"
                );
                fresh()?;
                native::reserve_public(root, &s, &key)?;
                fresh()?;
            }
            Ok(json!({"thread":s.thread,"reviewer":s.reviewer,"envelope":envelope}))
        }
        "inspect" => {
            check("claimed")?;
            let (r, bytes) = inspect(root, &s, &key)?;
            fresh()?;
            Ok(
                json!({"receipt":r,"artifact":String::from_utf8(bytes)?,"thread":s.thread,"reviewer":s.reviewer}),
            )
        }
        "accept" | "verify" => {
            let (r, bytes) = reviewed(root, &s, &key)?;
            let archived = root.join(format!("{}.txt", r.deliverable));
            if op == "accept" {
                check("claimed")?;
                let token = String::from_utf8(read(&token_file)?)?;
                let file = root.join(format!("{}.json", r.deliverable));
                save(&archived, &bytes)?;
                save(&file, &serde_json::to_vec(&r)?)?;
                ensure!(reviewed(root, &s, &key)?.0 == r, "decision changed");
                let v = call(
                    "accept",
                    vec![
                        "--token",
                        &token,
                        "--result",
                        file.to_str().context("path")?,
                    ],
                )?;
                ensure!(v["state"] == "completed", "uncertain receipt");
            } else {
                check("completed")?
            }
            let after = status(repo, &db, &s, &key)?;
            ensure!(
                after["state"] == "completed"
                    && after["receipt"] == r.deliverable
                    && read(&archived)? == bytes
                    && reviewed(root, &s, &key)?.0 == r,
                "receipt or bytes mismatch"
            );
            fresh()?;
            Ok(json!({"verified":r,"swarm_closed":false}))
        }
        "codex-check" => {
            check("ready")?;
            let reminder = native::mandate(&s)?;
            ensure!(
                Path::new(&s.project).canonicalize()? == Path::new(&s.project)
                    && !root.starts_with(&s.project)
                    && !Path::new(&s.project).starts_with(root),
                "lab must be outside project"
            );
            Ok(
                json!({"task":s.task,"revision":s.revision,"key":key,"thread":s.thread,"state":"ready","reminder_available":reminder,"requires_reconciliation":!reminder,"launched":false}),
            )
        }
        "ready" | "codex" => {
            check("ready")?;
            let cfg = if op == "codex" {
                let cfg = root.join("codex.json");
                let bytes = serde_json::to_vec(&native::config(root, repo, &s, &key)?)?;
                if cfg.try_exists()? {
                    ensure!(read(&cfg)? == bytes, "existing launch config differs")
                } else {
                    save(&cfg, &bytes)?
                }
                cfg
            } else {
                root.join("resume.json")
            };
            let config: Value = serde_json::from_slice(&read(&cfg)?)?;
            ensure!(
                config["session"] == s.thread
                    && config["project"] == s.project
                    && Path::new(&s.project).canonicalize()? == Path::new(&s.project)
                    && !root.starts_with(&s.project)
                    && !Path::new(&s.project).starts_with(root)
                    && config["argv"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|a| a == "{session}")),
                "wrong trigger scope"
            );
            ensure!(
                status(repo, &db, &s, &key)?["state"] == "ready",
                "Lite readiness changed"
            );
            let mut cmd = Command::new("python3");
            cmd.arg("-IB")
                .arg(repo.join("integrations/continuity-lab/resume_trigger.py"))
                .arg("fire")
                .arg("--config")
                .arg(cfg)
                .arg("--task")
                .arg(&key)
                .arg("--revision")
                .arg(revision)
                .env("SWARM_LITE_LAB_DIR", root)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped());
            fresh()?;
            let child = cmd.spawn()?;
            drop(lock); // The resumed conversation must be able to claim under its own fresh check.
            let out = child.wait_with_output()?;
            let exit = out.status;
            ensure!(
                exit.success(),
                "trigger refused or uncertain ({exit}); inspect lab ledger"
            );
            let observation: Value = serde_json::from_slice(&out.stdout)?;
            if op == "codex" && observation["launched"] == true && observation["exit_code"] != 0 {
                let code = observation["exit_code"]
                    .as_i64()
                    .context("missing callback exit")?;
                let failure = diagnostic::from_trigger(&observation)
                    .with_context(|| format!("callback exit {code}; reconcile"))?;
                if failure.exited() {
                    let stamp = config["argv"][6].as_str().context("missing launch stamp")?;
                    let lock = File::open(root)?;
                    lock.try_lock()
                        .with_context(|| format!("{failure}; coordinator busy"))?;
                    fresh().with_context(|| format!("{failure}; source changed"))?;
                    native::record_exit(root, &s, &key, stamp, &failure)
                        .with_context(|| format!("{failure}; cannot retain exit"))?;
                }
                return Err(anyhow::Error::new(failure).context(format!("callback exit {code}")));
            }
            ensure!(
                observation["launched"] == true && observation["exit_code"] == 0,
                "client failed or unknown; reconcile without retry"
            );
            if op == "codex" {
                let witness: Value = serde_json::from_slice(&read(&root.join("native.json"))?)?;
                ensure!(
                    witness["thread"] == s.thread
                        && witness["task"] == key
                        && witness["revision"] == s.revision,
                    "wrong native witness"
                );
                return Ok(witness);
            }
            Ok(json!({"trigger_exit":0,"same_thread_effect":"unverified"}))
        }
        _ => bail!("unknown action"),
    }
}
/// Print only public envelopes or observed results. Failures never imply rollback.
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let v = match run(&args) {
        Err(e) if args.first().is_some_and(|op| op == "codex-client") => {
            let fallback = diagnostic::Failure::safe(&e);
            let safe = e.downcast_ref::<diagnostic::Failure>().unwrap_or(&fallback);
            println!("{}", serde_json::to_string(safe)?);
            bail!("native callback failed; see typed diagnostic")
        }
        result => result?,
    };
    println!("{v}");
    Ok(())
}
