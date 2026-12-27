//! End-to-end `swarm-rust trust` CLI parity tests for persisted `http_idempotency`
//! and loopback-only `http_egress` operator policies: preview without mutation,
//! strict rejection of malformed/out-of-bounds payloads without secret leakage,
//! durable `config-apply`, and readback through a fresh `swarm-rust trust show`
//! process.
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use swarm_engine::{RootStore, SystemEnvironment};

const REQUESTER: &str = "cli-policy-requester-tok-1";
const APPROVER: &str = "cli-policy-approver-tok-1";
const EFFECT: &str = "cli-policy-effect-token-1";
const ADMIN: &str = "cli-policy-admin-token-01";

fn run_trust_cli(root: &Path, op: &str, input: Option<&Path>, token: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_swarm-rust"));
    cmd.args(["--root", root.to_str().unwrap(), "--json", "trust", op]);
    if let Some(path) = input {
        cmd.args(["--input", path.to_str().unwrap()]);
    }
    if let Some(bearer) = token {
        cmd.env("SWARM_TRUST_TOKEN", bearer);
    } else {
        cmd.env_remove("SWARM_TRUST_TOKEN");
    }
    cmd.output().unwrap()
}

#[test]
fn cli_trust_http_idempotency_and_http_egress_preview_reject_apply_and_reopen() {
    let dir = tempfile::Builder::new()
        .prefix("cli-trust-http-policies-")
        .tempdir_in(swarm_engine::fixture_area())
        .unwrap();
    RootStore::initialize(dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();

    let base_policy = json!({
        "mandate_ttl_seconds": 3600,
        "unknown_reconcile_seconds": 0,
        "evidence_retention_days": 365,
        "require_separation": true
    });
    let base_identities = json!([
        {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
        {"subject": "approver", "token": APPROVER, "integrity": 2, "roles": ["approver"]},
        {"subject": "executor", "token": EFFECT, "integrity": 2, "roles": ["effect"]},
        {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin"]}
    ]);

    let payload_path = dir.path().join("trust-config.json");

    // 1. Bootstrap revision 1 without optional HTTP blocks (historical defaults).
    fs::write(
        &payload_path,
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "cli-cfg-init",
            "expected_revision": 0,
            "reason": "Bootstrap Trust without optional HTTP policy blocks",
            "policy": base_policy,
            "identities": base_identities
        }))
        .unwrap(),
    )
    .unwrap();
    let init_out = run_trust_cli(dir.path(), "config-apply", Some(&payload_path), None);
    assert!(
        init_out.status.success(),
        "bootstrap config-apply failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    let init_show = run_trust_cli(dir.path(), "show", None, None);
    assert!(init_show.status.success());
    let init_doc: Value = serde_json::from_slice(&init_show.stdout).unwrap();
    assert_eq!(init_doc["revision"], 1);
    assert!(init_doc.get("http_idempotency").is_none());
    assert!(init_doc.get("http_egress").is_none());
    assert_eq!(
        init_doc["policy_bounds"]["http_egress"]["loopback_only"],
        true
    );
    assert_eq!(
        init_doc["policy_bounds"]["http_egress"]["max_allowed_ports"],
        64
    );
    assert_eq!(
        init_doc["policy_bounds"]["http_egress"]["io_timeout_ms"]["min"],
        1
    );
    assert_eq!(
        init_doc["policy_bounds"]["http_egress"]["io_timeout_ms"]["max"],
        300_000
    );

    let disk_before_preview = fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();

    // 2. Preview both http_idempotency (422) and http_egress (loopback port 18080)
    //    without mutating on-disk state.
    let valid_update = json!({
        "schema_version": 1,
        "event_id": "cli-cfg-http-policies",
        "expected_revision": 1,
        "reason": "Configure HTTP idempotency 422 and loopback egress via CLI",
        "policy": base_policy,
        "http_idempotency": { "conflict_status": 422 },
        "http_egress": {
            "enabled": true,
            "allowed_loopback_ports": [18080, 18081],
            "io_timeout_ms": 2500,
            "require_idempotency_key_echo": true
        },
        "identities": base_identities
    });
    fs::write(&payload_path, serde_json::to_vec(&valid_update).unwrap()).unwrap();
    let preview_out = run_trust_cli(
        dir.path(),
        "config-preview",
        Some(&payload_path),
        Some(ADMIN),
    );
    assert!(
        preview_out.status.success(),
        "config-preview failed: {}",
        String::from_utf8_lossy(&preview_out.stderr)
    );
    let preview_doc: Value = serde_json::from_slice(&preview_out.stdout).unwrap();
    assert_eq!(preview_doc["applied"], false);
    assert_eq!(preview_doc["current_revision"], 1);
    assert_eq!(preview_doc["proposed_revision"], 2);
    assert_eq!(preview_doc["http_idempotency"]["conflict_status"], 422);
    assert_eq!(preview_doc["http_egress"]["enabled"], true);
    assert_eq!(
        preview_doc["http_egress"]["allowed_loopback_ports"],
        json!([18080, 18081])
    );
    assert_eq!(preview_doc["http_egress"]["io_timeout_ms"], 2500);
    assert_eq!(
        preview_doc["http_egress"]["require_idempotency_key_echo"],
        true
    );
    assert_eq!(
        fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        disk_before_preview,
        "config-preview must never mutate disk"
    );

    // 3. Invalid payloads (enabled with empty ports, port 0, timeout > 300_000,
    //    explicit null, invalid conflict_status 500) must exit non-zero, never
    //    echo bearer tokens on stderr, and leave disk untouched.
    let invalid_cases = [
        (
            "empty-ports-when-enabled",
            json!({
                "http_egress": {
                    "enabled": true,
                    "allowed_loopback_ports": [],
                    "io_timeout_ms": 1000,
                    "require_idempotency_key_echo": false
                }
            }),
        ),
        (
            "port-zero",
            json!({
                "http_egress": {
                    "enabled": true,
                    "allowed_loopback_ports": [0],
                    "io_timeout_ms": 1000,
                    "require_idempotency_key_echo": false
                }
            }),
        ),
        (
            "timeout-above-bound",
            json!({
                "http_egress": {
                    "enabled": true,
                    "allowed_loopback_ports": [18080],
                    "io_timeout_ms": 300_001,
                    "require_idempotency_key_echo": false
                }
            }),
        ),
        ("explicit-null-egress", json!({ "http_egress": null })),
        (
            "invalid-conflict-status",
            json!({ "http_idempotency": { "conflict_status": 500 } }),
        ),
    ];
    for (label, extra) in invalid_cases {
        let mut bad = json!({
            "schema_version": 1,
            "event_id": format!("cli-bad-{label}"),
            "expected_revision": 1,
            "reason": format!("Negative CLI case {label}"),
            "policy": base_policy,
            "identities": base_identities
        });
        for (k, v) in extra.as_object().unwrap() {
            bad[k] = v.clone();
        }
        fs::write(&payload_path, serde_json::to_vec(&bad).unwrap()).unwrap();
        let out = run_trust_cli(dir.path(), "config-apply", Some(&payload_path), Some(ADMIN));
        assert!(!out.status.success(), "case {label} unexpectedly succeeded");
        assert!(out.stdout.is_empty(), "case {label} wrote stdout on error");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.trim().is_empty(),
            "case {label} emitted empty stderr on refusal"
        );
        assert!(
            !stderr.contains(ADMIN)
                && !stderr.contains(EFFECT)
                && !stderr.contains(REQUESTER)
                && !stderr.contains(APPROVER),
            "case {label} leaked credential on stderr"
        );
        assert_eq!(
            fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
            disk_before_preview,
            "case {label} mutated disk on refusal"
        );
    }

    // 4. Apply valid policies durably and verify readback from a fresh CLI show process.
    fs::write(&payload_path, serde_json::to_vec(&valid_update).unwrap()).unwrap();
    let apply_out = run_trust_cli(dir.path(), "config-apply", Some(&payload_path), Some(ADMIN));
    assert!(
        apply_out.status.success(),
        "config-apply failed: {}",
        String::from_utf8_lossy(&apply_out.stderr)
    );
    let fresh_show = run_trust_cli(dir.path(), "show", None, None);
    assert!(fresh_show.status.success());
    let persisted: Value = serde_json::from_slice(&fresh_show.stdout).unwrap();
    assert_eq!(persisted["revision"], 2);
    assert_eq!(persisted["http_idempotency"]["conflict_status"], 422);
    assert_eq!(persisted["http_egress"]["enabled"], true);
    assert_eq!(
        persisted["http_egress"]["allowed_loopback_ports"],
        json!([18080, 18081])
    );
    assert_eq!(persisted["http_egress"]["io_timeout_ms"], 2500);
    assert_eq!(
        persisted["http_egress"]["require_idempotency_key_echo"],
        true
    );
    let on_disk: Value =
        serde_json::from_slice(&fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap())
            .unwrap();
    let last_history = on_disk["history"].as_array().unwrap().last().unwrap();
    assert_eq!(last_history["http_idempotency"]["conflict_status"], 422);
    assert_eq!(last_history["http_egress"]["enabled"], true);
    assert_eq!(
        last_history["http_egress"]["allowed_loopback_ports"],
        json!([18080, 18081])
    );
    let mandate_path = dir.path().join("trust-mandate.json");
    fs::write(
        &mandate_path,
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "cli-mandate-1",
            "mandate_id": "m-cli-http",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/cli-http",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier-cli"
        }))
        .unwrap(),
    )
    .unwrap();
    let mandate_out = run_trust_cli(
        dir.path(),
        "mandate-create",
        Some(&mandate_path),
        Some(ADMIN),
    );
    assert!(
        mandate_out.status.success(),
        "mandate-create failed: {}",
        String::from_utf8_lossy(&mandate_out.stderr)
    );
    let export_out = run_trust_cli(dir.path(), "export", None, Some(ADMIN));
    assert!(
        export_out.status.success(),
        "trust export failed: {}",
        String::from_utf8_lossy(&export_out.stderr)
    );
    let anchor_out = run_trust_cli(dir.path(), "anchor", None, Some(ADMIN));
    assert!(
        anchor_out.status.success(),
        "trust anchor failed: {}",
        String::from_utf8_lossy(&anchor_out.stderr)
    );
    let export_json = std::str::from_utf8(&export_out.stdout).unwrap().trim();
    let anchor_json = std::str::from_utf8(&anchor_out.stdout).unwrap().trim();
    let proof_key = fs::read_to_string(dir.path().join(".swarm/trust-actions-proof.key"))
        .unwrap()
        .trim()
        .to_string();
    let verify_input_path = dir.path().join("trust-verify-input.json");
    let verify_body = format!(
        r#"{{"schema_version":1,"export":{export_json},"anchor":{anchor_json},"verification_key":{}}}"#,
        serde_json::to_string(&proof_key).unwrap()
    );
    fs::write(&verify_input_path, verify_body.as_bytes()).unwrap();
    let verify_out = run_trust_cli(dir.path(), "verify", Some(&verify_input_path), None);
    assert!(
        verify_out.status.success(),
        "trust verify failed: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    let verify_val: Value = serde_json::from_slice(&verify_out.stdout).unwrap();
    assert_eq!(verify_val["verified"], true);
}
