//! Exercise the opt-in fuel import through the ordinary candidate CLI.
use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn metered_profile_exposes_only_its_fuel_import_and_keeps_verdict_shape() {
    let area = tempfile::tempdir().unwrap();
    let module = area.path().join("candidate.wasm");
    let input = area.path().join("input");
    std::fs::write(&input, []).unwrap();
    let allowed = r#"(import "swarm" "fuel_used" (func $counter (result i64)))"#;
    let clock = r#"(import "wasi_snapshot_preview1" "clock_time_get"
        (func $counter (result i64)))"#;
    let run = |profile: &str, counter: &str| {
        let wat = format!(
            r#"(module
            (import "swarm" "submit" (func $submit (param i32 i32)))
            {counter}
            (memory (export "memory") 1)
            (func (export "run") (param i32)
                call $counter drop i32.const 0 i32.const 0 call $submit))"#
        );
        std::fs::write(&module, wat::parse_str(wat).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"))
            .arg(profile)
            .arg(&module)
            .args(["attempt", "label"])
            .arg(&input)
            .args(["128", "65536", "0"])
            .arg(hex::encode(Sha256::digest([])))
            .output()
            .unwrap()
    };

    let valid = run("candidate-metered-v1", allowed);
    assert!(valid.status.success());
    assert_eq!(valid.stdout, b"WASM_CONTROL_PASS\n");
    assert!(valid.stderr.is_empty());
    for (profile, import) in [
        ("candidate-metered-v1", clock),
        ("candidate-submit-v1", allowed),
    ] {
        let refused = run(profile, import);
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert_eq!(refused.stderr, b"wasm-control-unsupported-profile\n");
    }
}
