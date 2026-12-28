//! Linux-only, fixed RED02 fixture. Run with MODE and a new private evidence directory.
//! The child inherits one end of an anonymous local socket. Both stdout streams are unused.
#[allow(dead_code)]
#[path = "../red02_copy_receipt.rs"]
mod red02;
mod recepteur;

use serde_json::{json, Value};
use std::fs::{DirBuilder, File};
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

const MODES: &[&str] = &["exact", "refused", "refused-ed", "refused-ml", "ack-loss", "incomplete"];

/// Persist a sender event. The sender's log never asserts delivery.
fn record(file: &mut File, event: Value) -> io::Result<()> {
    serde_json::to_writer(&mut *file, &event)?;
    file.write_all(b"\n")?;
    file.sync_data()
}

/// Write exactly the admitted slice. A second admission uses the same volatile intent fence.
fn attempt(gate: &mut red02::FixtureGate, mode: &str, replay: bool,
           stream: &mut UnixStream, log: &mut File) -> io::Result<bool> {
    match gate.admit(mode) {
        Ok(bytes) => {
            stream.write_all(bytes)?;
            record(log, json!({"event": "sent", "bytes": bytes.len()}))?;
            Ok(true)
        }
        Err(reason) => {
            let event = if replay { "replay-refused" } else { "refused" };
            record(log, json!({"event": event, "reason": reason}))?;
            Ok(false)
        }
    }
}

/// Observe the acknowledgement channel. Only EOF triggers the deliberate retry in ack-loss.
fn produce(mode: &str, stream: &mut UnixStream, log: &mut File) -> io::Result<()> {
    let mut gate = red02::FixtureGate::new();
    if attempt(&mut gate, mode, false, stream, log)? {
        let mut ack = [0];
        match stream.read(&mut ack) {
            Ok(1) if ack[0] == b'K' => record(log, json!({"event": "ack"}))?,
            Ok(0) => {
                record(log, json!({"event": "ack-missing"}))?;
                if mode == "ack-loss" {
                    attempt(&mut gate, mode, true, stream, log)?;
                }
            }
            Err(e) if mode == "incomplete" && e.kind() == io::ErrorKind::ConnectionReset =>
                record(log, json!({"event": "ack-missing", "cause": "reset"}))?,
            Err(e) => return Err(e),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected acknowledgement")),
        }
    }
    Ok(())
}

/// Create a fresh run and wait for B even after producer failure. Closing A's fd ends B's read.
fn run(mode: &str, dir: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(dir)?;
    let mut log = File::create_new(dir.join("a.jsonl"))?;
    let (mut stream, peer) = UnixStream::pair()?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--receiver", mode]).arg(dir)
        .stdin(Stdio::from(OwnedFd::from(peer)))
        .stdout(File::create_new(dir.join("b.stdout"))?)
        .stderr(File::create_new(dir.join("b.stderr"))?)
        .spawn()?;
    let sent = record(&mut log, json!({"event": "start", "mode": mode, "pid": std::process::id(),
                                       "receiver_pid": child.id()}))
        .and_then(|()| produce(mode, &mut stream, &mut log));
    drop(stream);
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!("receiver {status}; see b.stderr")));
    }
    sent?;
    record(&mut log, json!({"event": "finish"}))
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (receiver, rest) = match args.split_first() {
        Some((arg, rest)) if arg == "--receiver" => (true, rest),
        _ => (false, args.as_slice()),
    };
    if let [mode, dir] = rest {
        if let Some(mode) = mode.to_str().filter(|mode| MODES.contains(mode)) {
            return if receiver { recepteur::receive(dir.as_ref(), mode) } else { run(mode, dir.as_ref()) };
        }
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "expected MODE NEW_RUN_DIRECTORY"))
}
