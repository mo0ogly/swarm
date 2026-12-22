//! End-to-end synthetic human approval and native Biba effects on isolated Roots.
//! No external account, live mission, provider, or production consent is involved.
#![cfg(target_os = "linux")]
#[path = "../../swarm-enrollment-authority/tests/common/authenticated_fixture.rs"]
mod fixture;
#[path = "common/trust_scope.rs"]
mod trust_scope;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
};

/// Own only a test child. On an assertion failure, close its input and reap it.
/// The fixture never launches an agent while waiting for an approval response.
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        if let Err(error) = self.0.wait() {
            eprintln!("fixture child cleanup failed: {error}");
        }
    }
}

/// Approve one exact document using the CLI's fresh permission and the work's
/// actual plan. The test owns the fixture and checks publication before resuming
/// its native worker. A malformed response, wrong Root or late error fails.
fn approve(binary: &Path, request: Value) {
    let root = Path::new(request["root"].as_str().unwrap());
    assert_eq!(root.parent().unwrap(), swarm_engine::fixture_area());
    assert_eq!(root.canonicalize().unwrap(), root);
    assert!(root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("swarm-model83-"));
    let work = request["work"].as_str().unwrap();
    let revision = request["revision"].as_i64().unwrap();
    let scope = trust_scope::scope(root, work);
    let source = tempfile::tempdir_in(root).unwrap();
    std::fs::set_permissions(source.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let input = source.path().join("request.json");
    std::fs::write(&input, serde_json::to_vec(&request["document"]).unwrap()).unwrap();
    let declaration = source.path().join("declaration.json");
    let mut cli = Owned(
        Command::new(binary)
            .arg("--root")
            .arg(root)
            .args(["--json", "trust", "enrollment-call", "approve"])
            .arg(&declaration)
            .arg("--input")
            .arg(&input)
            .env_remove("SWARM_TRUST_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut lines = BufReader::new(cli.0.stdout.take().unwrap()).lines();
    let first: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(first["event"], "trust-enrollment-prepared");
    assert_eq!(first["operation"], "approve");
    assert_eq!(first["authority"], false);
    assert_eq!(first["restart_reusable"], false);
    let permission = serde_json::from_value(first["permission"].clone()).unwrap();
    let source_fixture = fixture::Fixture::build_for_trust(permission, scope, revision);
    std::fs::copy(&source_fixture.path, &declaration).unwrap();
    std::fs::set_permissions(&declaration, std::fs::Permissions::from_mode(0o600)).unwrap();
    let packet = format!(
        "swarm-trust-source-v1\n{}\nSTARTUP_FIXTURE_PASSWORD",
        source_fixture.pin
    );
    cli.0
        .stdin
        .take()
        .unwrap()
        .write_all(packet.as_bytes())
        .unwrap();
    let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert!(lines.next().is_none());
    assert!(cli.0.wait().unwrap().success());
    source_fixture.close();
    assert_eq!(reply["event"], "trust-enrollment-result");
    assert_eq!(reply["publication"], "recorded");
    let action: Value = serde_json::from_str(reply["result_json"].as_str().unwrap()).unwrap();
    assert_eq!(action["state"], "approved");
}

/// Exercise A and B in one Root and repeat with a low-integrity effect actor
/// in another. Retain the fixture observations on failure, without retries.
#[test]
fn enrolled_approval_cannot_transfer_native_scope_or_raise_integrity() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap();
    let binary = Path::new(env!("CARGO_BIN_EXE_swarm-rust"));
    let out = swarm_engine::fixture_root("native-enrolled-");
    println!("native-enrolled-evidence {}", out.display());
    let mut worker = Owned(
        Command::new("python3")
            .current_dir(repo)
            .args(["-B", "tests/native_enrolled_mandate.py"])
            .arg(binary)
            .arg(&out)
            .env_remove("SWARM_TRUST_TOKEN")
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut lines = BufReader::new(worker.0.stdout.take().unwrap()).lines();
    for _ in ["task A", "task B", "unused A", "low integrity"] {
        let request = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        approve(binary, request);
        worker
            .0
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"approved\n")
            .unwrap();
    }
    assert_eq!(lines.next().unwrap().unwrap(), "complete");
    assert!(lines.next().is_none());
    assert!(worker.0.wait().unwrap().success());
}
