//! Exercise the loaded module identity under a test-only signer.
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn signed_profile_compiles_only_the_module_identified_by_its_trusted_signature() {
    let area = tempfile::tempdir().unwrap();
    let module_path = area.path().join("candidate.wasm");
    let input = area.path().join("input");
    std::fs::write(&input, []).unwrap();
    let module = |extra| {
        wat::parse_str(format!(
            r#"(module
                (import "swarm" "submit" (func $submit (param i32 i32)))
                (import "swarm" "fuel_used" (func $fuel (result i64)))
                (memory (export "memory") 1)
                (func (export "run") (param i32)
                    call $fuel drop {extra} i32.const 0 i32.const 0 call $submit))"#
        ))
        .unwrap()
    };
    let approved = module("");
    let changed = module("nop");
    let key = SigningKey::from_bytes(&[7; 32]);
    let other_key = SigningKey::from_bytes(&[8; 32]);
    let mut preimage = b"swarm-wasm-module-signed-metered-v1\0".to_vec();
    preimage.extend_from_slice(&Sha256::digest(&approved));
    let sign = hex::encode(key.sign(&preimage).to_bytes());
    let run = |payload: &[u8], key: &SigningKey, signature: &str| {
        std::fs::write(&module_path, payload).unwrap();
        Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"))
            .arg("candidate-signed-metered-v1")
            .arg(&module_path)
            .arg(hex::encode(key.verifying_key().to_bytes()))
            .args([signature, "attempt", "label"])
            .arg(&input)
            .args(["128", "65536", "0"])
            .arg(hex::encode(Sha256::digest([])))
            .output()
            .unwrap()
    };
    let witness = run(&approved, &key, &sign);
    assert!(witness.status.success());
    assert_eq!(witness.stdout, b"WASM_CONTROL_PASS\n");
    assert!(witness.stderr.is_empty());
    assert_ne!(approved, changed);

    for refused in [
        run(&changed, &key, &sign),
        run(&approved, &other_key, &sign),
        run(&approved, &key, "invalid"),
    ] {
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert_eq!(refused.stderr, b"wasm-control-module-signature\n");
    }
}
