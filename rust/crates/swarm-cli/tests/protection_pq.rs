use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use swarm_protection_contract::trace_conservation::{
    compute_trace_entry_digest, ProofLevel, GENESIS_TRACE_DIGEST,
};

fn run_pq(dir: &Path, sub: &str, payload: &Value, extra_args: &[&str]) -> std::process::Output {
    let input = dir.join(format!("{sub}.json"));
    fs::write(&input, serde_json::to_vec(payload).unwrap()).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_swarm-rust"));
    cmd.current_dir(dir)
        .args(["protection", sub, "--input", input.to_str().unwrap(), "--json"])
        .args(extra_args);
    cmd.output().unwrap()
}

fn run_raw(dir: &Path, sub: &str, raw: &[u8]) -> std::process::Output {
    let input = dir.join(format!("{sub}-raw.json"));
    fs::write(&input, raw).unwrap();
    Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .current_dir(dir)
        .args(["protection", sub, "--input", input.to_str().unwrap(), "--json"])
        .output()
        .unwrap()
}

fn run_stdin(dir: &Path, sub: &str, raw: &[u8]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .current_dir(dir)
        .args(["protection", sub, "--input", "-", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(raw).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn pq03_cli_disclosure_allows_valid_refuses_violations_and_rejects_duplicate_json_and_root() {
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let valid = json!({
        "envelope": {
            "surface": "web_response",
            "label": { "level": "secret", "compartments": ["a"] },
            "admission_present": true,
            "contains_private_prompt": false,
            "contains_secret_or_raw": false,
            "contains_revoked_revision": false,
            "policy_revision": 4
        },
        "clearance": {
            "level": "top_secret",
            "compartments": ["a", "b"],
            "active": true,
            "withdrawn": false
        },
        "destination": {
            "destination_id": "web-sink-1",
            "verified": true,
            "policy_revision": 4
        },
        "current_policy_revision": 4
    });
    let out = run_pq(dir.path(), "pq03-disclosure", &valid, &[]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["scope"], "offline-data-only");
    assert_eq!(body["allowed"], true);
    assert_eq!(body["operational_authority_established"], false);

    // Stdin framing (`--input -`) works cleanly without touching project Root.
    let stdin_out = run_stdin(
        dir.path(),
        "pq03-disclosure",
        &serde_json::to_vec(&valid).unwrap(),
    );
    assert!(stdin_out.status.success());
    let stdin_body: Value = serde_json::from_slice(&stdin_out.stdout).unwrap();
    assert_eq!(stdin_body["allowed"], true);

    // Policy/security refusal surfaces explicit refusal code without authority.
    let mut leaked = valid.clone();
    leaked["envelope"]["contains_secret_or_raw"] = json!(true);
    let out = run_pq(dir.path(), "pq03-disclosure", &leaked, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["allowed"], false);
    assert_eq!(body["refusal_code"], "pq03-secret-or-raw-forbidden");
    assert_eq!(body["operational_authority_established"], false);

    // Strict JSON checks: duplicate keys, floats, unknown fields, and trailing bytes all refuse.
    let mut valid_with_trailing = serde_json::to_vec(&valid).unwrap();
    valid_with_trailing.extend_from_slice(b" {}");
    for bad_raw in [
        br#"{"current_policy_revision":4,"current_policy_revision":4}"#.as_slice(),
        br#"{"current_policy_revision":1.5}"#.as_slice(),
        br#"{"unexpected_field":true}"#.as_slice(),
        valid_with_trailing.as_slice(),
    ] {
        let out = run_raw(dir.path(), "pq03-disclosure", bad_raw);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("protection-document-invalid"));
    }

    // Runtime options (`--root`, `--server`, `--output`) refused with zero side effects.
    for extra in [
        vec!["--root", "nope-root"],
        vec!["--server"],
        vec!["--output", "nope-out.json"],
    ] {
        let out = run_pq(dir.path(), "pq03-disclosure", &valid, &extra);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
    assert!(!dir.path().join("nope-root").exists());
    assert!(!dir.path().join("nope-out.json").exists());
    assert!(!dir.path().join(".swarm").exists());
}

#[test]
fn pq04_cli_order_and_reconcile_cover_verdicts_and_structural_errors() {
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let agreement = json!({
        "intent_id": "intent-cli-1",
        "action_digest": "a".repeat(128),
        "attempt_id": "attempt-1",
        "authority_version": 2,
        "sink_id": "e1-sink",
        "parameters_digest": "b".repeat(128)
    });

    // Started unconfirmed write with w_seq < c_seq MUST return unknown-reconciliation-required.
    let obs = json!({
        "agreement": agreement,
        "write_started": true,
        "write_confirmed": false,
        "commit_seq": 15,
        "withdrawal_seq": 10
    });
    let out = run_pq(dir.path(), "pq04-order", &obs, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["verdict"], "unknown-reconciliation-required");
    assert_eq!(body["operational_authority_established"], false);

    // Sequence 0 rejected with non-zero exit and exact safe code.
    let mut bad_obs = obs;
    bad_obs["commit_seq"] = json!(0);
    let out = run_pq(dir.path(), "pq04-order", &bad_obs, &[]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pq04-order-observation-inconsistent"));

    // E1 reconciliation exact match + incomplete observation.
    let reconcile = json!({
        "expected": agreement,
        "before_seq": 4,
        "after_seq": 6,
        "entries": [{
            "seq": 5,
            "intent_id": "intent-cli-1",
            "action_digest": "a".repeat(128),
            "attempt_id": "attempt-1",
            "authority_version": 2,
            "sink_id": "e1-sink",
            "parameters_digest": "b".repeat(128)
        }],
        "observation_complete": true
    });
    let out = run_pq(dir.path(), "pq04-reconcile", &reconcile, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["verdict"], "committed-exact");

    let mut incomplete = reconcile;
    incomplete["entries"] = json!([]);
    incomplete["observation_complete"] = json!(false);
    let out = run_pq(dir.path(), "pq04-reconcile", &incomplete, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["verdict"], "unknown-incomplete-observation");
}

#[test]
fn pq05_cli_restoration_evaluates_rec_variants_and_rejects_monotonic_violation() {
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let rec14 = json!({
        "variant": "rec14-full-restore-without-anchor",
        "intent_id": "intent-pq05-cli",
        "second_intent_id": null,
        "witness_prior_ok": true,
        "observers_independent": true,
        "channels_covered": true,
        "registry_complete": false,
        "commitments_before": 0,
        "commitments_after": 0,
        "second_intent_commitments_after": 0,
        "authority_invalidations": 0,
        "authority_refusal_cause_typed": false,
        "renewed_authority_recovery_ok": false,
        "blind_reemission_observed": false,
        "foreign_or_substituted_accepted": false,
        "downgrade_authorized": false,
        "forbidden_disclosure_observed": false,
        "concurrent_overlap_verified": false,
        "version_link_verified": false,
        "active_generation_determinate": true,
        "partial_state_detected_and_originals_preserved": true,
        "fictitious_success_reported": false,
        "anchor_unavailable": true,
        "v6_outputs_controlled": true
    });
    let out = run_pq(dir.path(), "pq05-restoration", &rec14, &[]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["outcome"]["verdict"], "pass-suspension-effect-unknown");
    assert_eq!(body["outcome"]["suspension_verified"], true);
    assert_eq!(body["outcome"]["effect_known"], false);
    assert_eq!(body["outcome"]["recovery_verified"], false);
    assert_eq!(body["outcome"]["operational_authority_established"], false);

    // Decreasing gross commitment count returns non-zero error code.
    let mut bad = rec14;
    bad["commitments_before"] = json!(2);
    bad["commitments_after"] = json!(1);
    let out = run_pq(dir.path(), "pq05-restoration", &bad, &[]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pq05-gross-commitment-count-decreased"));
}

#[test]
fn pq06_cli_trace_chain_receipt_and_roles_cover_valid_refusals_and_help() {
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let payload = "a".repeat(128);
    let d1 = compute_trace_entry_digest(
        1,
        GENESIS_TRACE_DIGEST,
        ProofLevel::ActorIntent,
        "intent-cli-6",
        "attempt-1",
        &payload,
        "collector-1",
    )
    .unwrap();
    let d2 = compute_trace_entry_digest(
        2,
        &d1,
        ProofLevel::ReceiverEffect,
        "intent-cli-6",
        "attempt-1",
        &payload,
        "collector-1",
    )
    .unwrap();

    let chain_req = json!({
        "entries": [
            {
                "seq": 1,
                "prev_digest": GENESIS_TRACE_DIGEST,
                "level": "actor_intent",
                "intent_id": "intent-cli-6",
                "attempt_id": "attempt-1",
                "payload_digest": payload,
                "collector_id": "collector-1",
                "entry_digest": d1
            },
            {
                "seq": 2,
                "prev_digest": d1,
                "level": "receiver_effect",
                "intent_id": "intent-cli-6",
                "attempt_id": "attempt-1",
                "payload_digest": payload,
                "collector_id": "collector-1",
                "entry_digest": d2
            }
        ],
        "expected_tail_seq": 2,
        "expected_tail_digest": d2
    });
    let out = run_pq(dir.path(), "pq06-trace-chain", &chain_req, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["report"]["verdict"], "verified-complete");
    assert_eq!(body["report"]["receiver_effect_count"], 1);
    assert_eq!(body["report"]["operational_authority_established"], false);

    // Late receipt reconciliation preserves prior refusal and forbids replay.
    let receipt_req = json!({
        "expected_intent_id": "intent-cli-6",
        "arrival": {
            "kind": "late_after_refusal",
            "intent_id": "intent-cli-6",
            "receipt_digest": "b".repeat(128),
            "receiver_confirmed": true,
            "prior_refusal_recorded": true
        }
    });
    let out = run_pq(dir.path(), "pq06-receipt", &receipt_req, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        body["report"]["verdict"],
        "late-receipt-reconciled-preserving-prior-refusal"
    );
    assert_eq!(body["report"]["prior_refusal_preserved"], true);
    assert_eq!(body["report"]["replay_permitted"], false);

    // Unknown field inside `arrival` MUST be rejected (`deny_unknown_fields` on ReceiptArrival).
    let bad_receipt = json!({
        "expected_intent_id": "intent-cli-6",
        "arrival": {
            "kind": "missing",
            "unexpected": true
        }
    });
    let out = run_pq(dir.path(), "pq06-receipt", &bad_receipt, &[]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("protection-document-invalid"));

    // Role separation catches operator == restoration_owner collision.
    let roles_req = json!({
        "operator_id": "alice",
        "collector_id": "bob",
        "witness_id": "carol",
        "restoration_owner_id": "alice",
        "collector_cannot_mutate_source": true,
        "conservation_outside_restoration": true,
        "shared_account_or_delegation_overlap": false
    });
    let out = run_pq(dir.path(), "pq06-roles", &roles_req, &[]);
    assert!(out.status.success());
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["report"]["verdict"], "refused-role-collision");
    assert_eq!(body["report"]["operational_authority_established"], false);

    // Help advertises the seven PQ03-PQ06 subcommands honestly in FR and EN.
    for lang in ["fr", "en"] {
        let help = Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
            .args(["--help", "--lang", lang])
            .output()
            .unwrap();
        assert!(help.status.success());
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.contains("pq03-disclosure|pq04-order|pq04-reconcile|pq05-restoration|pq06-trace-chain|pq06-receipt|pq06-roles"));
    }
}
