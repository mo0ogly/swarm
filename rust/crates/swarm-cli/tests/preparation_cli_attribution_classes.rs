//! Lot 58 (BT02 follow-up): the attribution refusals compared on one base,
//! one binary and one helper entry, with a shared positive witness.
//! `_prepare_cli_exec` is run as a real process with a socket as stdin; the
//! fixture Root lives under the repository fixture area, never `/tmp`.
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
const TOKEN: &[u8; 64] = b"lot58-synthetic-token-lot58-synthetic-token-lot58-synthetic-0000";
const MISSING: &str = "agent-execution-workspace-witness-required";
const INVALID: &str = "preparation-cli-workspace-witness-invalid";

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
            Command::new(path)
        }
    }
}

/// What one helper run produced for the operator and for its parent.
struct Run {
    exit: Option<i32>,
    frame_code: String,
    stderr: String,
}

/// Run the helper once in the given language and format. The parent side
/// writes the token and `attribution`, closes its write half and reads the
/// helper's frame until the helper closes the channel; the waits end on the
/// helper's own close and exit, not on a delay.
fn helper(root: &Path, workspace: &Path, attribution: &[u8], language: &str, json: bool) -> Run {
    let (mut parent, child) = UnixStream::pair().unwrap();
    let mut command = binary();
    command.args(["_prepare_cli_exec", "lot58-unregistered-turn"]).arg(workspace).arg("--root").arg(root);
    if json {
        command.arg("--json");
    }
    command
        .env("SWARM_LANG", language)
        .env_remove("SWARM_TRUST_TOKEN")
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let process = command.spawn().unwrap();
    // Release this process's copy of the helper's socket end, so the helper's
    // close is the end of the stream read below.
    drop(command);
    parent.write_all(TOKEN).unwrap();
    parent.write_all(attribution).unwrap();
    parent.shutdown(std::net::Shutdown::Write).unwrap();
    let mut raw = Vec::new();
    parent.read_to_end(&mut raw).unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.stdout.is_empty(), "helper wrote on stdout");
    let frame: Value = serde_json::from_slice(&raw).expect("helper diagnostic frame");
    Run {
        exit: output.status.code(),
        frame_code: frame["code"].as_str().unwrap().to_owned(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

/// Operator message of a run: the text line, or the JSON failure message.
fn message(run: &Run, json: bool, code: &str) -> String {
    if json {
        let document: Value = serde_json::from_str(&run.stderr).expect("JSON diagnostic");
        assert_eq!(document["failure"]["code"], code);
        assert_eq!(document["failure"]["retryable"], false);
        document["failure"]["message"].as_str().unwrap().to_owned()
    } else {
        assert!(run.stderr.contains(code), "{}", run.stderr);
        run.stderr.trim_end().to_owned()
    }
}

/// On one Root, one workspace and one binary: a well-formed attribution is
/// the shared positive witness and reaches the next control. A missing
/// attribution and a malformed one are then refused with distinct codes on
/// the parent channel and distinct operator guidance, in French and English,
/// in text and JSON, with the same exit status. The guidance of one class
/// never appears for the other, no run repeats the token, and the database
/// bytes are identical before and after.
///
/// Classes not reachable on this entry with an unregistered turn, and
/// therefore not compared here: the changed workspace instance (checked after
/// registration, see the boundary test of the Biba crate) and an OS read error
/// on the channel (see the codec test). Not a qualification of an installed
/// instance.
#[test]
fn attribution_classes_are_distinct_for_parent_and_operator_on_one_base() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!(
        "lot58-attribution-classes-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    RootStore::initialize(&root, &mut SystemEnvironment).unwrap().close().unwrap();
    let workspace = root.join("workspace");
    fs::DirBuilder::new().mode(0o700).create(&workspace).unwrap();
    let database = root.join(".swarm/state.db");
    let before = fs::read(&database).unwrap();
    let observed = fs::metadata(&workspace).unwrap();
    let mut valid = vec![1];
    valid.extend_from_slice(&observed.dev().to_be_bytes());
    valid.extend_from_slice(&observed.ino().to_be_bytes());
    let mut wrong_version = valid.clone();
    wrong_version[0] = 2;
    let truncated = valid[..5].to_vec();
    let token = std::str::from_utf8(TOKEN).unwrap();

    let guidance = |language: &str, class: &str| match (language, class) {
        ("fr", MISSING) => "Vérifiez l’attribution de l’espace de travail avant de reprendre.",
        ("en", MISSING) => "Check the workspace attribution before retrying.",
        ("fr", INVALID) => "Faites émettre une nouvelle attribution par le moteur avant de refaire la préparation.",
        ("en", INVALID) => "Have the engine issue a new attribution before preparing again.",
        _ => unreachable!("fixture vocabulary"),
    };
    for language in ["fr", "en"] {
        for json in [false, true] {
            // Shared positive witness under the same preconditions.
            let next = helper(&root, &workspace, &valid, language, json);
            assert_eq!(next.exit, Some(2));
            assert!(next.frame_code != MISSING && next.frame_code != INVALID, "valid attribution stopped at the format gate: {}", next.frame_code);
            for other in [MISSING, INVALID] {
                assert!(!next.stderr.contains(guidance(language, other)));
            }
            for (class, payload) in [(MISSING, &[][..]), (INVALID, &truncated[..]), (INVALID, &wrong_version[..])] {
                let run = helper(&root, &workspace, payload, language, json);
                assert_eq!(run.exit, Some(2), "{class} {language} json={json}");
                assert_eq!(run.frame_code, class);
                let text = message(&run, json, class);
                assert!(text.ends_with(guidance(language, class)), "{class} {language} json={json}: {text}");
                let other = if class == MISSING { INVALID } else { MISSING };
                assert!(!run.stderr.contains(guidance(language, other)), "{class} rendered the guidance of {other}");
                assert!(!run.stderr.contains(token), "stderr repeated the token");
            }
        }
    }
    assert_eq!(fs::read(&database).unwrap(), before, "a helper run changed the database");
    fs::remove_dir_all(&root).ok();
}
