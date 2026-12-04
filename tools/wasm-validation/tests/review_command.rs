//! The public review-artifact command on a private Linux receiver. This
//! integration test exercises the product protocol independently of the BIBA lot.
#![cfg(target_os = "linux")]

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn hash(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

/// Provision a disposable operator policy and sign the public wire format
/// without calling the implementation's authorization or serialization helpers.
fn provision(root: &Path, instruction: &str, artifact: &[u8]) {
    let auth = SigningKey::from_bytes(&[15; 32]);
    let receiver = SigningKey::from_bytes(&[18; 32]);
    let wasm = wat::parse_str(format!(
        "(module (func (export \"check\") (param i32) (result i32) {instruction}))"
    ))
    .unwrap();
    let key = hex::encode(receiver.verifying_key().to_bytes());
    let candidate = hash(artifact);
    let module = hash(&wasm);
    let policy = json!({"revision":"r7","authority_public_key":hex::encode(auth.verifying_key().to_bytes()),
        "reference_sha256":candidate,"module_sha256":module,"fuel":200,"max_artifact_bytes":4096,"max_grant_bytes":4096,
        "input_integrity":1,"classification":{"level":2,"compartments":["review"]}});
    fs::write(
        root.join("policy.json"),
        serde_json::to_vec(&policy).unwrap(),
    )
    .unwrap();
    fs::write(root.join("validator.wasm"), wasm).unwrap();
    fs::write(root.join("endorser.seed"), receiver.to_bytes()).unwrap();
    fs::write(root.join("artifact"), artifact).unwrap();
    let terms = format!(
        r#"{{"domain":"swarm-review-artifact-mandate-v1","predicate":"approved-artifact-sha256-v1","policy_revision":"r7","operation":"operation-A","attempt":"attempt-A","receiver_key":"{key}","candidate_sha256":"{candidate}","module_sha256":"{module}","input_integrity":1,"endorsed_integrity":2,"classification":{{"level":2,"compartments":["review"]}},"valid_from":0,"valid_until":4102444800}}"#
    );
    let signature = hex::encode(auth.sign(terms.as_bytes()).to_bytes());
    fs::write(
        root.join("grant"),
        format!(r#"{{"mandate":{terms},"signature":"{signature}"}}"#),
    )
    .unwrap();
    fs::write(root.join("terms"), terms).unwrap();
}

/// Prepare the public command with a fixture's exact artifact and grant.
fn receiver_command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"));
    command
        .arg("endorse-review-v1")
        .arg(root)
        .arg(root.join("grant"))
        .arg(root.join("artifact"))
        .args(["operation-A", "attempt-A"]);
    command
}

fn call(root: &Path) -> Output {
    receiver_command(root).output().unwrap()
}

/// Reopen independently after the CLI exits and compare the actual stored pair.
fn pair(root: &Path) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let db = Connection::open_with_flags(
        root.join("objects.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM reviewed_artifacts", [], |row| row
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
    db.query_row(
        "SELECT artifact,object,receipt FROM reviewed_artifacts WHERE operation='operation-A'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn signature(key: VerifyingKey, msg: &[u8], s: &Value) {
    key.verify_strict(
        msg,
        &Signature::from_slice(&hex::decode(s.as_str().unwrap()).unwrap()).unwrap(),
    )
    .unwrap();
}

#[test]
fn public_receiver_authenticates_publishes_replays_and_refuses_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    let artifact = b"reviewed content";
    provision(root, "i32.const 1", artifact);
    let first = call(root);
    assert!(first.status.success(), "{:?}", first.stderr);
    let original = pair(root);
    assert_eq!(original.0, artifact);
    let object: Value = serde_json::from_slice(&original.1).unwrap();
    assert_eq!(
        object["classification"],
        json!({"level":2,"compartments":["review"]})
    );
    assert_eq!(object["integrity"], 2);
    assert_eq!(object["content_sha256"], hash(artifact));
    let receipt: Value = serde_json::from_slice(&original.2).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&first.stdout).unwrap(),
        receipt
    );
    let a = &receipt["attestation"];
    assert_eq!(a["object_sha256"], hash(&original.1));
    let terms = fs::read(root.join("terms")).unwrap();
    assert_eq!(a["mandate_sha256"], hash(&terms));
    assert_eq!(
        a["mandate"],
        serde_json::from_slice::<Value>(&terms).unwrap()
    );
    signature(
        SigningKey::from_bytes(&[15; 32]).verifying_key(),
        &terms,
        &a["authority_signature"],
    );
    signature(
        SigningKey::from_bytes(&[18; 32]).verifying_key(),
        &serde_json::to_vec(a).unwrap(),
        &receipt["signature"],
    );
    let replay = call(root);
    assert!(replay.status.success());
    assert_eq!(first.stdout, replay.stdout);
    assert_eq!(pair(root), original);
    provision(root, "i32.const 1", b"new reviewed content");
    let conflict = call(root);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("receiver-decision-conflict"));
    assert_eq!(pair(root), original);
}

#[test]
fn public_receiver_refuses_without_publishing_and_rejects_fifo() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    for (wasm, reason) in [
        ("i32.const 2", "missing-validator-result"),
        ("i32.const 0", "refused-validator"),
        ("unreachable", "interrupted-validator"),
    ] {
        provision(root, wasm, b"reviewed content");
        let output = call(root);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(reason));
        assert!(!root.join("objects.sqlite3").exists());
    }
    provision(root, "i32.const 1", b"reviewed content");
    let path = root.join("artifact");
    fs::remove_file(&path).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let output = call(root);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("regular-file-required"));
    assert!(!root.join("objects.sqlite3").exists());
}

/// A parse failure reports its stage through stderr before any storage effect.
#[test]
fn public_receiver_reports_invalid_json_with_only_a_stable_code() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    for (input, message) in [
        ("policy.json", "review-artifact: invalid-receiver-policy\n"),
        ("grant", "review-artifact: invalid-review-grant\n"),
    ] {
        provision(root, "i32.const 1", b"reviewed content");
        fs::write(root.join(input), b"{").unwrap();
        let output = call(root);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, message.as_bytes());
        assert!(!root.join("objects.sqlite3").exists());
    }
    provision(root, "i32.const 1", b"reviewed content");
    let restored = call(root);
    assert!(restored.status.success());
    assert!(restored.stderr.is_empty());
    assert_eq!(pair(root).0, b"reviewed content");
}

/// Reopen the committed pair after failed delivery and replay the exact grant.
#[test]
fn public_receiver_keeps_committed_receipt_when_stdout_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    let artifact = b"reviewed content";
    provision(root, "i32.const 1", artifact);

    // /dev/full fails the child's stdout writes with ENOSPC without filling a disk.
    let sink = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let failed = receiver_command(root).stdout(sink).output().unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(
        failed.stderr,
        b"review-artifact: receipt-committed-output-failed\n"
    );

    let original = pair(root);
    assert_eq!(original.0, artifact);
    let replay = call(root);
    assert!(replay.status.success(), "{:?}", replay.stderr);
    assert!(replay.stderr.is_empty());
    let mut expected = original.2.clone();
    expected.push(b'\n');
    assert_eq!(replay.stdout, expected);
    assert_eq!(pair(root), original);
}
