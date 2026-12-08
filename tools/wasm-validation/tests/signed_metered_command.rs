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
    let sign_bytes = |payload: &[u8]| {
        let mut preimage = b"swarm-wasm-module-signed-metered-v1\0".to_vec();
        preimage.extend_from_slice(&Sha256::digest(payload));
        hex::encode(key.sign(&preimage).to_bytes())
    };
    let sign = sign_bytes(&approved);
    let run = |profile: &str, payload: &[u8], key: &SigningKey, signature: &str| {
        std::fs::write(&module_path, payload).unwrap();
        Command::new(env!("CARGO_BIN_EXE_swarm-wasm-validation"))
            .arg(profile)
            .arg(&module_path)
            .arg(hex::encode(key.verifying_key().to_bytes()))
            .args([
                signature,
                "private-fixture-attempt",
                "private-fixture-label",
            ])
            .arg(&input)
            .args(["128", "65536", "0"])
            .arg(hex::encode(Sha256::digest([])))
            .output()
            .unwrap()
    };
    let profile = "candidate-signed-metered-v1";
    let witness = run(profile, &approved, &key, &sign);
    assert!(witness.status.success());
    assert_eq!(witness.stdout, b"WASM_CONTROL_PASS\n");
    assert!(witness.stderr.is_empty());
    assert_ne!(approved, changed);

    for refused in [
        run(profile, &changed, &key, &sign),
        run(profile, &approved, &other_key, &sign),
        run(profile, &approved, &key, "invalid"),
    ] {
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert_eq!(refused.stderr, b"wasm-control-module-signature\n");
    }

    let diagnostics = "candidate-signed-metered-v1-diagnostics";
    let capability_cases = [
        (
            r#"(module (memory (export "memory") 1) (func (export "run") (param i32)))"#,
            "wasm-control-profile-imports",
        ),
        (
            r#"(module
                (import "swarm" "submit" (func (param i32 i32)))
                (import "swarm" "fuel_used" (func (result i64)))
                (func (export "run") (param i32)))"#,
            "wasm-control-profile-memory",
        ),
    ];
    for (module, reason) in capability_cases {
        let payload = wat::parse_str(module).unwrap();
        let signature = sign_bytes(&payload);
        let legacy = run(profile, &payload, &key, &signature);
        assert_eq!(legacy.status.code(), Some(2));
        assert!(legacy.stdout.is_empty());
        assert_eq!(legacy.stderr, b"wasm-control-unsupported-profile\n");

        let output = run(diagnostics, &payload, &key, &signature);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        let rows: Vec<serde_json::Value> = stderr.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1]["result"], "verified");
        assert_eq!(rows[2]["phase"], "capabilities");
        assert_eq!(rows[2]["result"], "refused");
        assert_eq!(rows[2]["code"], reason);
        assert_eq!(rows[3]["phase"], "outcome");
        assert_eq!(rows[3]["code"], "wasm-control-unsupported-profile");
        for private in ["private-fixture-attempt", "private-fixture-label", &signature] {
            assert!(!stderr.contains(private));
        }
    }

    let success = run(diagnostics, &approved, &key, &sign);
    let refused = run(diagnostics, &approved, &key, "invalid");
    assert_eq!(success.status.code(), Some(0));
    assert_eq!(success.stdout, b"WASM_CONTROL_PASS\n");
    assert_eq!(refused.status.code(), Some(2));
    assert!(refused.stdout.is_empty());
    for (output, decision, outcome, last_code) in [
        (success, "verified", "passed", serde_json::Value::Null),
        (
            refused,
            "refused",
            "refused",
            serde_json::json!("wasm-control-module-signature"),
        ),
    ] {
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        let rows: Vec<serde_json::Value> = stderr
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        for row in &rows {
            assert_eq!(row["schema_version"], 1);
            assert!(row["at_unix_ms"].is_u64());
            assert_eq!(row["component"], "swarm-wasm-validation");
            assert_eq!(row["family"], "module-identity");
            assert_eq!(row["operation"], profile);
        }
        assert_eq!(rows[0]["phase"], "start");
        assert_eq!(rows[0]["result"], "started");
        assert_eq!(rows[1]["phase"], "signature");
        assert_eq!(rows[1]["result"], decision);
        assert_eq!(rows[2]["phase"], "outcome");
        assert_eq!(rows[2]["result"], outcome);
        assert_eq!(rows[1]["code"], last_code);
        assert_eq!(rows[2]["code"], last_code);
        let level = if outcome == "passed" { "info" } else { "warn" };
        assert_eq!(rows[1]["level"], level);
        assert_eq!(rows[2]["level"], level);
        for private in [
            "private-fixture-attempt",
            "private-fixture-label",
            module_path.to_str().unwrap(),
            sign.as_str(),
            hex::encode(key.verifying_key().to_bytes()).as_str(),
        ] {
            assert!(!stderr.contains(private));
        }
    }
}
