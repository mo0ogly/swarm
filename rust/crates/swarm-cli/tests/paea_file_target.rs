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
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["scope"], "recipient-target-observation-only");
    assert_eq!(report["effect"], "not-established");
    report
}

#[test]
fn recipient_observation_binds_generation_without_mutating_the_file() {
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(swarm_engine::fixture_area())
        .unwrap();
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

/// Exchange one private seqpacket between the test process and the actual
/// recipient CLI. The test owns the startup anchor and both socket ends. Socket
/// attribution is configured before sending, so startup scheduling cannot turn
/// the valid witness into a packet lacking credentials.
fn check_attributed_packet(parent: &Path, expected_uid: u32) -> Output {
    use nix::libc;
    use rustix::{
        io::fcntl_dupfd_cloexec,
        process::{getgid, pidfd_open, Pid, PidfdFlags},
    };
    use std::{
        io::{self, Write},
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::process::CommandExt,
        },
        process::Stdio,
    };

    let pid = Pid::from_raw(i32::try_from(std::process::id()).unwrap()).unwrap();
    let anchor = pidfd_open(pid, PidfdFlags::empty()).unwrap();
    let anchor = fcntl_dupfd_cloexec(anchor, 4).unwrap();
    let mut sockets = [-1; 2];
    // SAFETY: two initialized int slots at the exact output extent.
    let created = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            sockets.as_mut_ptr(),
        )
    };
    assert_eq!(created, 0, "{}", io::Error::last_os_error());
    // SAFETY: successful socketpair transfers distinct owned descriptors.
    let [sender, recipient] = sockets.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
    let enabled: libc::c_int = 1;
    for option in [libc::SO_PASSCRED, libc::SO_PASSPIDFD] {
        // SAFETY: borrowed live socket and one initialized int argument.
        let result = unsafe {
            libc::setsockopt(
                recipient.as_raw_fd(),
                libc::SOL_SOCKET,
                option,
                std::ptr::from_ref(&enabled).cast(),
                std::mem::size_of_val(&enabled) as libc::socklen_t,
            )
        };
        assert_eq!(result, 0, "{}", io::Error::last_os_error());
    }

    let mut command = Command::new(env!("CARGO_BIN_EXE_swarm-rust"));
    command
        .args([
            "paea",
            "file-target-check-packet",
            parent.to_str().unwrap(),
            "document.txt",
            &expected_uid.to_string(),
            &getgid().as_raw().to_string(),
            "--json",
        ])
        .stdin(Stdio::from(recipient))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let inherited = anchor.as_raw_fd();
    // SAFETY: the parent retains the CLOEXEC anchor through spawn. In the
    // child, dup2 sets only its documented startup slot before exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(inherited, 3) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn().unwrap();
    let request = b"swarm-paea-file-target-observe-v1";
    let mut sender = fs::File::from(sender);
    let sent = sender.write(request);
    drop(sender);
    let output = child.wait_with_output().unwrap();
    assert_eq!(sent.unwrap(), request.len());
    output
}

/// A live attributed packet permits only an observation. A UID mismatch
/// refuses with empty stdout. A fresh valid call then sees the same generation
/// and digest. The file is a controlled fixture and no write is requested.
#[test]
fn recipient_packet_observation_checks_identity_and_recovers() {
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(swarm_engine::fixture_area())
        .unwrap();
    let expected = observation_for_packet_fixture(root.path());
    let uid = rustix::process::getuid().as_raw();
    for configured_uid in [uid, uid ^ 1, uid] {
        let output = check_attributed_packet(root.path(), configured_uid);
        if configured_uid == uid {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.stderr.is_empty());
            let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(actual, expected);
        } else {
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr)
                .contains("paea-file-recipient-peer-identity"));
        }
    }
}

/// Create one private target, then obtain the local read-only reference.
fn observation_for_packet_fixture(parent: &Path) -> Value {
    let file = parent.join("document.txt");
    fs::write(&file, b"private attributed fixture").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    observation(parent)
}
