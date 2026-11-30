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

    let run = |expected: &[u8]| {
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
            .output()
            .unwrap()
    };
    let passed = run(b"fixture-candidate");
    assert_eq!(passed.status.code(), Some(0));
    assert_eq!(passed.stdout, b"WASM_CONTROL_PASS\n");
    assert!(passed.stderr.is_empty());

    let refused = run(b"different");
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(refused.stderr, b"wasm-control-refused\n");
}
