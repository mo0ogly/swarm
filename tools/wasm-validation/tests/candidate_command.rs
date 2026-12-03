//! Exercise the public validation executable with an inert Wasm module.

use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn candidate_command_checks_digest_without_logging_bytes_or_labels() {
    let temporary = tempfile::tempdir().unwrap();
    let binary = env!("CARGO_BIN_EXE_swarm-wasm-validation");
    let module = temporary.path().join("candidate.wasm");
    let bytes = wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (data (i32.const 0) "fixture-candidate")
            (func (export "candidate_len") (param i32) (result i32) i32.const 17))"#,
    )
    .unwrap();
    std::fs::write(&module, bytes).unwrap();

    let run = |expected: &[u8], stderr: std::process::Stdio| {
        Command::new(binary)
            .arg("candidate-v1")
            .arg(&module)
            .args([
                "fixture-attempt",
                "fixture-label",
                "0",
                "100",
                "65536",
                "17",
            ])
            .arg(hex::encode(Sha256::digest(expected)))
            .stderr(stderr)
            .output()
            .unwrap()
    };
    let passed = run(b"fixture-candidate", std::process::Stdio::piped());
    assert_eq!(passed.status.code(), Some(0));
    assert_eq!(passed.stdout, b"WASM_CONTROL_PASS\n");
    assert!(passed.stderr.is_empty());

    let refused = run(b"different", std::process::Stdio::piped());
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(refused.stderr, b"wasm-control-refused\n");

    #[cfg(target_os = "linux")]
    {
        let diagnostic_sink = std::fs::File::options()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let refused = run(b"different", std::process::Stdio::from(diagnostic_sink));
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
}

#[test]
fn candidate_command_distinguishes_fuel_and_epoch_and_recovers() {
    let temporary = tempfile::tempdir().unwrap();
    let module = temporary.path().join("candidate.wasm");
    let looping = wat::parse_str(
        r#"(module
        (memory (export "memory") 1)
        (func (export "candidate_len") (param i32) (result i32)
            (loop $again (br $again))
            i32.const 0))"#,
    )
    .unwrap();
    let nominal = wat::parse_str(
        r#"(module
        (memory (export "memory") 1)
        (func (export "candidate_len") (param i32) (result i32) i32.const 0))"#,
    )
    .unwrap();
    let digest = hex::encode(Sha256::digest([]));
    let run = |fuel: &str, deadline: Option<&str>, stderr: std::process::Stdio| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"));
        command.arg("candidate-v1").arg(&module).args([
            "fixture-attempt",
            "fixture-label",
            "0",
            fuel,
            "65536",
            "1",
            &digest,
        ]);
        if let Some(deadline) = deadline {
            command.arg(deadline);
        }
        command.stderr(stderr).output().unwrap()
    };
    std::fs::write(&module, looping).unwrap();
    let fuel = run("100", None, std::process::Stdio::piped());
    assert_eq!(fuel.status.code(), Some(2));
    assert!(fuel.stdout.is_empty());
    assert_eq!(fuel.stderr, b"wasm-control-fuel-exhausted\n");

    let epoch = run(
        &u64::MAX.to_string(),
        Some("5"),
        std::process::Stdio::piped(),
    );
    assert_eq!(epoch.status.code(), Some(2));
    assert!(epoch.stdout.is_empty());
    assert_eq!(epoch.stderr, b"wasm-control-epoch-deadline\n");

    #[cfg(target_os = "linux")]
    for (fuel, deadline) in [("100".to_owned(), None), (u64::MAX.to_string(), Some("5"))] {
        let diagnostic_sink = std::fs::File::options()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let failed = run(&fuel, deadline, std::process::Stdio::from(diagnostic_sink));
        assert_eq!(failed.status.code(), Some(2));
        assert!(failed.stdout.is_empty());
    }

    std::fs::write(&module, nominal).unwrap();
    let invalid = run("100", Some("0"), std::process::Stdio::piped());
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert_eq!(invalid.stderr, b"wasm-control-arguments\n");

    let recovered = run("100", Some("10000"), std::process::Stdio::piped());
    assert!(recovered.status.success());
    assert_eq!(recovered.stdout, b"WASM_CONTROL_PASS\n");
    assert!(recovered.stderr.is_empty());
}
