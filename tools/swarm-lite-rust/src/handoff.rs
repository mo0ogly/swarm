//! Strict source projection and immutable handoff data. No Swarm writes.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
};
use swarm_identity_contract::{digest, name, text};

/// Current coordinator projection of ManagedTaskReview and its authorized route.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub schema: u8,
    pub task: String,
    pub attempt: String,
    pub producer: String,
    pub report_sha256: String,
    pub revision: i32,
    pub thread: String,
    pub project: String,
    pub reviewer: String,
    pub coordinator: String,
    pub objective: String,
    pub expected_delivery: String,
    pub ready: bool,
    pub read_only: bool,
    pub authorized: bool,
}
/// Domain-separated opaque Lite identifier. A change to any authorized input invalidates the event.
pub fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
impl Source {
    /// Validate the Swarm projection before any Lite IO. Labels alone do not authenticate callers.
    pub fn key(&self) -> Result<String> {
        ensure!(
            self.schema == 1
                && self.revision > 0
                && self.ready
                && self.read_only
                && self.authorized,
            "source not ready for read-only review"
        );
        ensure!(
            [
                &self.task,
                &self.attempt,
                &self.thread,
                &self.producer,
                &self.reviewer,
                &self.coordinator
            ]
            .iter()
            .all(|s| name(s.as_bytes()))
                && digest(self.report_sha256.as_bytes())
                && self.reviewer != self.coordinator
                && self.reviewer != self.producer,
            "invalid or non-independent assignment"
        );
        ensure!(
            Path::new(&self.project).is_absolute()
                && text(self.project.as_bytes())
                && text(self.objective.as_bytes())
                && text(self.expected_delivery.as_bytes()),
            "missing review contract"
        );
        Ok(hash(&serde_json::to_vec(&("swarm-lite/review/v1", self))?))
    }
    /// Generate a plan entry only; init and approval stay with the operator.
    pub fn plan(&self, key: &str) -> Value {
        json!({"schema":1,"tasks":[{"id":key,"revision":self.revision,"objective":self.objective,"expected_delivery":self.expected_delivery,"depends_on":[]}]})
    }
}
/// Only read regular files under the trusted private root. No path from a worker is opened.
pub fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(path.symlink_metadata()?.is_file(), "expected regular input");
    Ok(fs::read(path)?)
}
/// Publish once with private permissions; an interrupted write leaves a refusal, never an overwrite.
pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    File::open(path.parent().context("missing parent")?)?.sync_all()?;
    Ok(())
}
/// Invoke the installed Lite controller in isolation. Keep tokens out of process arguments and logs.
pub fn lite(repo: &Path, db: &Path, args: Vec<&str>) -> Result<Value> {
    let mut child = Command::new("python3")
        .args([
            "-IB",
            "-c",
            r#"import sys,json
sys.path.insert(0,sys.argv[1])
from swarm_lite.controller import main
sys.argv=['controller','--db',sys.argv[2]]+json.load(sys.stdin)
sys.exit(main())"#,
        ])
        .arg(repo)
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = serde_json::to_writer(child.stdin.take().context("controller pipe")?, &args);
    let out = child.wait_with_output()?;
    sent?;
    ensure!(
        out.status.success(),
        "Lite {} failed ({}): {}",
        args[0],
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}
/// A structured worker reply is data only. The coordinator independently opens the artifact.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ResultRef {
    pub schema: u8,
    pub task: String,
    pub revision: i32,
    pub deliverable: String,
}
/// Bind exact nonempty review bytes to this source, including the thread and attempt.
pub fn result(key: &str, rev: i32, artifact: &[u8]) -> Result<ResultRef> {
    ensure!(
        !std::str::from_utf8(artifact)?.trim().is_empty(),
        "empty artifact"
    );
    Ok(ResultRef {
        schema: 1,
        task: key.into(),
        revision: rev,
        deliverable: hash(&serde_json::to_vec(&(
            "review/v1",
            key,
            rev,
            hash(artifact),
        ))?),
    })
}
