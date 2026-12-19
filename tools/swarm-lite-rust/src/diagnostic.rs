//! The lab transports callback stdout even on failure. Only typed fields cross
//! this boundary. Raw client output can include review material or credentials.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::process::ExitStatusExt,
    process::{Child, ExitStatus},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Silent,
    Authentication,
    Connectivity,
    Session,
    Permissions,
    Usage,
    Other,
}

/// A classification hint, never a diagnosis inferred from exit code alone.
fn classify(bytes: &[u8]) -> Kind {
    let s = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    if s.trim().is_empty() {
        Kind::Silent
    } else if [
        "unauthorized",
        "not logged in",
        "authentication",
        "401 unauthorized",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        Kind::Authentication
    } else if [
        "thread not found",
        "no rollout",
        "session not found",
        "no session",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        Kind::Session
    } else if [
        "connection refused",
        "failed to connect",
        "stream disconnected",
        "timed out",
        "dns error",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        Kind::Connectivity
    } else if s.contains("permission denied") {
        Kind::Permissions
    } else if s.contains("usage:") || s.contains("unexpected argument") {
        Kind::Usage
    } else {
        Kind::Other
    }
}
/// Classify a structured failure without forwarding JSONL contents.
pub fn event(v: &Value) -> anyhow::Error {
    let msg = v
        .pointer("/error/message")
        .or_else(|| v.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Failure::new(Stage::Lifecycle, None, classify(msg.as_bytes()), None).into()
}
/// Drain diagnostics concurrently with JSONL to avoid blocking either pipe.
fn drain(reader: impl Read) -> std::io::Result<Kind> {
    let mut hint = Kind::Silent;
    for line in BufReader::new(reader).split(b'\n') {
        let next = classify(&line?);
        if matches!(hint, Kind::Silent | Kind::Other) && next != Kind::Silent {
            hint = next;
        }
    }
    Ok(hint)
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Setup,
    Spawn,
    Stdin,
    Output,
    Wait,
    ClientExit,
    Lifecycle,
    Witness,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    stage: Stage,
    code: Option<i32>,
    signal: Option<i32>,
    hint: Kind,
    os_error: Option<i32>,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "native callback {self:?}; reconcile before any action")
    }
}
impl std::error::Error for Failure {}
impl Failure {
    /// A reaped nonzero exit is evidence for reconciliation only, never proof of no effect.
    pub fn exited(&self) -> bool {
        matches!(self.stage, Stage::ClientExit)
            && self.code.is_some_and(|c| c > 0)
            && self.signal.is_none()
            && self.os_error.is_none()
    }

    fn new(
        stage: Stage,
        exit: Option<ExitStatus>,
        hint: Kind,
        io: Option<&std::io::Error>,
    ) -> Self {
        Self {
            stage,
            code: exit.and_then(|x| x.code()),
            signal: exit.and_then(|x| x.signal()),
            hint,
            os_error: io.and_then(|e| e.raw_os_error()),
        }
    }
    /// Map local setup failures to a safe closed schema. Never relay arbitrary error text.
    pub fn safe(e: &anyhow::Error) -> Self {
        Self::new(
            Stage::Setup,
            None,
            Kind::Silent,
            e.downcast_ref::<std::io::Error>(),
        )
    }
    /// Preserve a spawn errno without reproducing paths or command arguments.
    pub fn spawn(e: std::io::Error) -> Self {
        Self::new(Stage::Spawn, None, Kind::Silent, Some(&e))
    }
    /// A failed witness write can follow a completed client turn.
    pub fn witness(e: anyhow::Error) -> Self {
        Self::new(
            Stage::Witness,
            None,
            Kind::Silent,
            e.downcast_ref::<std::io::Error>(),
        )
    }
}
/// Decode only our closed callback protocol. Foreign output is discarded.
pub fn from_trigger(observation: &Value) -> Result<Failure> {
    let wire = observation["stdout"]
        .as_str()
        .context("missing callback output")?;
    Ok(serde_json::from_str(wire).context("unrecognised callback failure")?)
}
/// Always reap the child and drain both pipes, including after malformed events.
pub fn observe(mut child: Child, prompt: &str, thread: &str) -> Result<()> {
    let err = child.stderr.take().context("missing stderr pipe")?;
    let mut stream = BufReader::new(child.stdout.take().context("missing stdout pipe")?);
    let diagnostics = std::thread::spawn(move || drain(err));
    let sent = child
        .stdin
        .take()
        .context("missing stdin pipe")?
        .write_all(prompt.as_bytes());
    let events = crate::native::lifecycle(&mut stream, thread);
    let drained = std::io::copy(&mut stream, &mut std::io::sink());
    let exit = child
        .wait()
        .map_err(|e| Failure::new(Stage::Wait, None, Kind::Silent, Some(&e)))?;
    let hint = diagnostics
        .join()
        .map_err(|_| Failure::new(Stage::Output, Some(exit), Kind::Silent, None))?
        .map_err(|e| Failure::new(Stage::Output, Some(exit), Kind::Silent, Some(&e)))?;
    let hint = if matches!(hint, Kind::Silent | Kind::Other) {
        events
            .as_ref()
            .err()
            .and_then(|e| e.downcast_ref::<Failure>())
            .map(|f| f.hint)
            .filter(|k| *k != Kind::Silent)
            .unwrap_or(hint)
    } else {
        hint
    };
    if !exit.success() {
        return Err(Failure::new(Stage::ClientExit, Some(exit), hint, None).into());
    }
    sent.map_err(|e| Failure::new(Stage::Stdin, Some(exit), hint, Some(&e)))?;
    drained.map_err(|e| Failure::new(Stage::Output, Some(exit), hint, Some(&e)))?;
    events.map_err(|_| Failure::new(Stage::Lifecycle, Some(exit), hint, None))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    #[test]
    fn structured_error_is_redacted() {
        let raw =
            b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"stream disconnected: secret\"}}";
        let e = crate::native::lifecycle(&raw[..], "thread").unwrap_err();
        assert_eq!(
            e.downcast_ref::<Failure>().unwrap().hint,
            Kind::Connectivity
        );
        assert!(!format!("{e:?}").contains("secret"));
    }
    #[test]
    fn failed_client_survives_callback_without_text() {
        let child=Command::new("python3").args(["-IB","-c","import sys;sys.stdin.read();print('private data');print('session not found: secret',file=sys.stderr);sys.exit(23)"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let err = observe(child, "private input", "thread").unwrap_err();
        let wire = serde_json::to_string(err.downcast_ref::<Failure>().unwrap()).unwrap();
        let v = serde_json::json!({"stdout":wire});
        let report = from_trigger(&v).unwrap();
        assert_eq!(report.code, Some(23));
        assert_eq!(report.hint, Kind::Session);
        assert!(!v.to_string().contains("secret"));
        assert!(!v.to_string().contains("private"));
        assert!(from_trigger(&serde_json::json!({"stdout":"secret"})).is_err());
    }
}
