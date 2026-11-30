//! Public CLI checks for the one-shot candidate submission profile.
use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn submission_copies_input_and_refuses_incomplete_or_invalid_attempts() {
    let area = tempfile::tempdir().unwrap();
    let module = area.path().join("candidate.wasm");
    #[cfg(unix)]
    let input = {
        use std::os::unix::ffi::OsStrExt;
        area.path().join(std::ffi::OsStr::from_bytes(b"input-\xff"))
    };
    #[cfg(not(unix))]
    let input = area.path().join("input");
    std::fs::write(&input, b"abc").unwrap();

    let run = |imports: &str, body: &str, memory: &str, limit: &str, expected: &[u8]| {
        let wat = format!(
            r#"(module {imports} {memory}
            (func (export "run") (param i32) {body}))"#
        );
        std::fs::write(&module, wat::parse_str(wat).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"))
            .arg("candidate-submit-v1")
            .arg(&module)
            .args(["attempt", "label"])
            .arg(&input)
            .args(["1000", "65536", limit])
            .arg(hex::encode(Sha256::digest(expected)))
            .output()
            .unwrap()
    };
    let allowed = r#"(import "swarm" "submit" (func $submit (param i32 i32)))"#;
    let memory = r#"(memory (export "memory") 1)"#;
    let publish = "i32.const 0 local.get 0 call $submit";
    let success = run(
        allowed,
        &format!("{publish} i32.const 0 i32.const 42 i32.store8"),
        memory,
        "3",
        b"abc",
    );
    assert!(success.status.success());
    assert_eq!(success.stdout, b"WASM_CONTROL_PASS\n");
    assert!(success.stderr.is_empty());

    let mismatch = run(allowed, publish, memory, "3", b"different");
    assert_eq!(mismatch.status.code(), Some(1));
    assert!(mismatch.stdout.is_empty());
    assert_eq!(mismatch.stderr, b"wasm-control-refused\n");

    for (imports, body, mem, limit, reason) in [
        (allowed, "", memory, "3", "wasm-control-invalid-candidate"),
        (
            allowed,
            "loop $again br $again end",
            memory,
            "3",
            "wasm-control-fuel-exhausted",
        ),
        (
            allowed,
            "i32.const 65535 i32.const 2 call $submit",
            memory,
            "3",
            "wasm-control-invalid-candidate",
        ),
        (
            allowed,
            "i32.const -1 local.get 0 call $submit",
            memory,
            "3",
            "wasm-control-invalid-candidate",
        ),
        (
            allowed,
            "i32.const 0 i32.const -1 call $submit",
            memory,
            "3",
            "wasm-control-invalid-candidate",
        ),
        (
            allowed,
            publish,
            memory,
            "2",
            "wasm-control-invalid-candidate",
        ),
        (
            allowed,
            "i32.const 0 i32.const 0 call $submit i32.const 0 local.get 0 call $submit",
            memory,
            "3",
            "wasm-control-invalid-candidate",
        ),
        (
            allowed,
            "i32.const 0 local.get 0 call $submit unreachable",
            memory,
            "3",
            "wasm-control-execution",
        ),
        (
            r#"(import "wasi_snapshot_preview1" "submit" (func $submit (param i32 i32)))"#,
            publish,
            memory,
            "3",
            "wasm-control-unsupported-profile",
        ),
        (
            r#"(import "swarm" "submit" (func $submit (param i32)))"#,
            "",
            memory,
            "3",
            "wasm-control-unsupported-profile",
        ),
        (
            allowed,
            publish,
            "",
            "3",
            "wasm-control-unsupported-profile",
        ),
    ] {
        let output = run(imports, body, mem, limit, b"abc");
        assert_eq!(output.status.code(), Some(2), "{body}");
        assert!(output.stdout.is_empty(), "{body}");
        assert_eq!(output.stderr, format!("{reason}\n").as_bytes(), "{body}");
    }

    std::fs::write(&input, []).unwrap();
    let empty = run(allowed, publish, memory, "0", b"");
    assert!(empty.status.success());
    assert_eq!(empty.stdout, b"WASM_CONTROL_PASS\n");
    assert!(empty.stderr.is_empty());

    let exact = vec![5; 65536];
    std::fs::write(&input, &exact).unwrap();
    let full = run(allowed, publish, memory, "65536", &exact);
    assert!(full.status.success());
    assert_eq!(full.stdout, b"WASM_CONTROL_PASS\n");
    assert!(full.stderr.is_empty());

    std::fs::write(&input, [0; 65537]).unwrap();
    let oversized = run(allowed, publish, memory, "3", b"abc");
    assert_eq!(oversized.status.code(), Some(2));
    assert!(oversized.stdout.is_empty());
    assert_eq!(oversized.stderr, b"wasm-control-input-file\n");

    std::fs::write(&input, b"abc").unwrap();
    assert!(run(allowed, publish, memory, "3", b"abc").status.success());
}
