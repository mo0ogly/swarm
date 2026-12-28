use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

const COPY_BYTES: usize = 4;

fn record(journal: &mut File, event: Value) -> io::Result<()> {
    serde_json::to_writer(&mut *journal, &event)?;
    journal.write_all(b"\n")?;
    journal.flush()?;
    journal.sync_data()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Observe only bytes read from the inherited local socket. Publish closure only on EOF.
pub(super) fn receive(run: &Path, mode: &str) -> io::Result<()> {
    let mut stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut journal = File::create_new(run.join("b.jsonl"))?;
    record(&mut journal, json!({"event": "start", "mode": mode, "pid": std::process::id()}))?;

    let incomplete = mode == "incomplete";
    let read_size = if incomplete { 2 } else { COPY_BYTES };
    let mut count = 0;
    let mut total_bytes = 0;
    loop {
        let mut bytes = Vec::with_capacity(read_size);
        (&mut stream).take(read_size as u64).read_to_end(&mut bytes)?;
        if bytes.is_empty() && !incomplete {
            return record(&mut journal, json!({
                "event": "complete", "count": count, "bytes": total_bytes
            }));
        }
        if bytes.len() < COPY_BYTES {
            return record(&mut journal, json!({
                "event": "partial", "hex": hex(&bytes), "bytes": bytes.len()
            }));
        }

        record(&mut journal, json!({
            "event": "receipt", "hex": hex(&bytes), "bytes": bytes.len(),
            "sha256": format!("{:x}", Sha256::digest(&bytes))
        }))?;
        count += 1;
        total_bytes += bytes.len();
        if mode == "ack-loss" {
            // A sees EOF on its acknowledgement channel. B can still observe a replay.
            if count == 1 {
                stream.shutdown(Shutdown::Write)?;
            }
        } else {
            stream.write_all(b"K")?;
        }
    }
}
