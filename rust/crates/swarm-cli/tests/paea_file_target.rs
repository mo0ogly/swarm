#![cfg(target_os = "linux")]
//! Recipient observation through the public CLI; no enrollment or file effect.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::Path,
    process::{Command, Output},
};

/// Use the actual target identity check without a Root, with stdout and stderr
/// held apart so a refusal cannot be mistaken for an observation.
fn check(parent: &Path, name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .args([
            "paea",
            "file-target-check",
            parent.to_str().unwrap(),
            name,
            "--json",
        ])
        .output()
        .unwrap()
}

/// Parse a complete observation and verify it never claims an effect.
fn observation(parent: &Path) -> Value {
    let output = check(parent, "document.txt");
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["scope"], "recipient-target-observation-only");
    assert_eq!(report["effect"], "not-established");
    report
}

#[test]
fn recipient_observation_binds_generation_without_mutating_the_file() {
    let root = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let target = root.path().join("document.txt");
    let bytes = b"private synthetic document\n";
    fs::write(&target, bytes).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    let before = fs::metadata(&target).unwrap();
    let first = observation(root.path());
    assert_eq!(first, observation(root.path()));
    assert_eq!(
        first["expected_sha256"],
        format!("{:x}", Sha256::digest(bytes))
    );
    let after = fs::metadata(&target).unwrap();
    assert_eq!(
        (
            before.atime(),
            before.atime_nsec(),
            before.mtime(),
            before.ctime()
        ),
        (
            after.atime(),
            after.atime_nsec(),
            after.mtime(),
            after.ctime()
        ),
    );
    let replacement = root.path().join("prepared");
    fs::write(&replacement, bytes).unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600)).unwrap();
    fs::rename(replacement, &target).unwrap();
    let second = observation(root.path());
    assert_eq!(first["expected_sha256"], second["expected_sha256"]);
    assert_ne!(first["expected_version"], second["expected_version"]);
}

#[test]
fn recipient_observation_refuses_aliases_and_unsafe_names_then_recovers() {
    let parent = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let root = parent.path().join("recipient");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let target = root.join("document.txt");
    fs::write(&target, b"private control").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    let first = observation(&root);
    symlink("document.txt", root.join("alias")).unwrap();
    let linked = root.join("other");
    fs::hard_link(&target, &linked).unwrap();
    let fifo = root.join("fifo");
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )
    .unwrap();
    let linked_parent = parent.path().join("parent-alias");
    symlink("recipient", &linked_parent).unwrap();

    for (path, name) in [
        (root.as_path(), "alias"),
        (root.as_path(), "document.txt"),
        (root.as_path(), "fifo"),
        (root.as_path(), "../recipient/document.txt"),
        (linked_parent.as_path(), "document.txt"),
    ] {
        let refused = check(path, name);
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&refused.stderr).contains("private control"));
    }
    fs::remove_file(linked).unwrap();
    let second = observation(&root);
    assert_eq!(first["expected_sha256"], second["expected_sha256"]);
    assert_ne!(first["expected_version"], second["expected_version"]);
}

/// A normal terminal invocation has neither a supervised request socket nor
/// an inherited pidfd. Refuse before any stat of the supplied private path.
#[test]
fn recipient_packet_command_requires_inherited_process_anchor() {
    let output = Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .args([
            "paea",
            "file-target-check-packet",
            "/PRIVATE_TARGET_CANARY",
            "document.txt",
            "980",
            "980",
            "--json",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("paea-file-recipient-channel"));
    assert!(!diagnostic.contains("PRIVATE_TARGET_CANARY"));
}
