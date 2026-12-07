//! Lot 55 (BT02, invalid attribution): the private helper entry
//! `_prepare_cli_exec` reads the workspace attribution sent by its parent on
//! an owned socket and refuses a malformed one before any later step.
//! The helper is run as a real process with a socket as stdin; the fixture
//! Root lives under the repository fixture area, never `/tmp`.
#![cfg(target_os = "linux")]
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::{
        fd::OwnedFd,
        unix::{fs::DirBuilderExt, fs::MetadataExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use swarm_engine::{RootStore, SystemEnvironment};

/// Synthetic registration token: 64 ASCII bytes, never a real credential.
const TOKEN: &[u8; 64] = b"lot55-synthetic-token-lot55-synthetic-token-lot55-synthetic-0000";
const MISSING: &str = "agent-execution-workspace-witness-required";
const INVALID: &str = "preparation-cli-workspace-witness-invalid";
const CHANGED: &str = "preparation-cli-workspace-identity-changed";

/// Select the binary under test: the Cargo-built one, or a designated
/// delivered binary (`SWARM_PAEA_DELIVERED_BIN`) whose SHA-256 must equal the
/// mandatory `SWARM_PAEA_DELIVERED_BIN_SHA256` at every spawn. Test-environment
/// selection only; it does not establish how that file was built or installed.
fn binary() -> Command {
    match std::env::var_os("SWARM_PAEA_DELIVERED_BIN") {
        None => Command::new(env!("CARGO_BIN_EXE_swarm-rust")),
        Some(path) => {
            let expected = std::env::var("SWARM_PAEA_DELIVERED_BIN_SHA256")
                .expect("SWARM_PAEA_DELIVERED_BIN_SHA256 must accompany SWARM_PAEA_DELIVERED_BIN");
            let actual = format!("{:x}", Sha256::digest(fs::read(&path).expect("designated delivered binary readable")));
            assert_eq!(actual, expected, "designated delivered binary hash mismatch: {path:?}");
            println!("delivered-binary-witness path={} sha256={actual}", path.to_string_lossy());
            Command::new(path)
        }
    }
}

/// Outcome of one helper run: exit status, the diagnostic frame it returned
/// on the owned channel, and its stderr.
struct Run {
    success: bool,
    frame: Value,
    stderr: String,
}

/// Run the helper once. The parent side writes the token and `attribution`
/// on the socket, closes its write half (end of the parent's message) and
/// reads the helper's frame until the helper closes the channel. The waits
/// end on the helper's own close and exit, not on a delay.
fn helper(root: &Path, workspace: &Path, attribution: &[u8]) -> Run {
    let (mut parent, child) = UnixStream::pair().unwrap();
    let mut command = binary();
    command
        .args(["_prepare_cli_exec", "lot55-unregistered-turn"])
        .arg(workspace)
        .arg("--root")
        .arg(root)
        .env("LANG", "en_US.UTF-8")
        .env_remove("SWARM_TRUST_TOKEN")
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let process = command.spawn().unwrap();
    // The command still owns this process's copy of the helper's socket end;
    // release it so the helper's close is the end of the stream read below.
    drop(command);
    parent.write_all(TOKEN).unwrap();
    parent.write_all(attribution).unwrap();
    parent.shutdown(std::net::Shutdown::Write).unwrap();
    let mut raw = Vec::new();
    parent.read_to_end(&mut raw).unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.stdout.is_empty(), "helper wrote on stdout");
    Run {
        success: output.status.success(),
        frame: serde_json::from_slice(&raw).unwrap_or_else(|error| panic!("helper frame {error}: {:?}", String::from_utf8_lossy(&raw))),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Engine attribution format: version 1, then device and inode, big endian.
fn attribution(directory: &Path) -> Vec<u8> {
    let observed = fs::metadata(directory).unwrap();
    let mut bytes = vec![1];
    bytes.extend_from_slice(&observed.dev().to_be_bytes());
    bytes.extend_from_slice(&observed.ino().to_be_bytes());
    bytes
}

fn listing(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// A well-formed attribution passes the format gate and reaches the next
/// control (the helper opens the Root and refuses the unregistered turn with
/// another code). Every malformed attribution is refused with the fixed
/// invalid-format code, distinct from the missing-attribution and
/// changed-instance codes, and that refusal comes before the Root is opened:
/// the same malformed input gives the same code when the Root path does not
/// exist. Since preparation and provider execution only follow a successful
/// Root open, none of the three later steps happens. The database bytes and
/// the workspace content are identical before and after all runs.
///
/// Scope: the helper process and its format gate, with a synthetic token and
/// an unregistered turn. The registered nominal journey up to provider
/// execution is covered by the existing inert-provider recipe, not here. Not
/// a qualification of an installed instance.
#[test]
fn malformed_workspace_attribution_is_refused_before_the_root_is_opened() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!(
        "lot55-cli-gate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    RootStore::initialize(&root, &mut SystemEnvironment).unwrap().close().unwrap();
    let workspace = root.join("workspace");
    fs::DirBuilder::new().mode(0o700).create(&workspace).unwrap();
    fs::write(workspace.join("kept.txt"), b"lot55 workspace content").unwrap();
    let absent_root = root.join("no-such-root");
    let database = root.join(".swarm/state.db");
    let (before, content) = (fs::read(&database).unwrap(), listing(&workspace));
    let valid = attribution(&workspace);
    assert_eq!(valid.len(), 17);

    // Valid witness under the same preconditions: the format gate is passed.
    let next = helper(&root, &workspace, &valid);
    let reached = next.frame["code"].as_str().unwrap().to_owned();
    assert!(!next.success);
    assert!(![MISSING, INVALID, CHANGED].contains(&reached.as_str()), "valid attribution stopped at the format gate: {reached}");
    let unreachable = helper(&absent_root, &workspace, &valid);
    let root_refusal = unreachable.frame["code"].as_str().unwrap().to_owned();
    assert!(![MISSING, INVALID, CHANGED].contains(&root_refusal.as_str()), "{root_refusal}");

    let mut wrong_version = valid.clone();
    wrong_version[0] = 2;
    let mut excess = valid.clone();
    excess.push(0);
    let mut malformed: Vec<(String, Vec<u8>)> = (1..valid.len()).map(|kept| (format!("truncated to {kept} bytes"), valid[..kept].to_vec())).collect();
    malformed.push(("unknown version".into(), wrong_version));
    malformed.push(("trailing byte".into(), excess));
    for (case, bytes) in &malformed {
        for target in [&root, &absent_root] {
            let run = helper(target, &workspace, bytes);
            assert!(!run.success, "{case}: helper exit 0");
            assert_eq!(run.frame["code"], INVALID, "{case} on {}", target.display());
            assert_eq!(run.frame["kind"], "pre_exec_failure", "{case}");
            assert!(!run.stderr.contains(std::str::from_utf8(TOKEN).unwrap()), "{case}: stderr repeated the token");
        }
    }
    // Distinct neighbour: nothing after the token is a missing attribution.
    for target in [&root, &absent_root] {
        assert_eq!(helper(target, &workspace, &[]).frame["code"], MISSING);
    }
    assert_ne!(root_refusal, INVALID);
    assert_eq!(fs::read(&database).unwrap(), before, "a helper run changed the database");
    assert_eq!(listing(&workspace), content, "a helper run changed the workspace");
    assert_eq!(fs::read(workspace.join("kept.txt")).unwrap(), b"lot55 workspace content");
    println!("lot55-gate-witness next_control={reached} absent_root={root_refusal} malformed_cases={}", malformed.len());

    fs::remove_dir_all(&root).ok();
}
