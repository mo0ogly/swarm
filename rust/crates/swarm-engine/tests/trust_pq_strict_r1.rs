//! Mandatory hybrid post-quantum public evidence regression checks
//! (`Ed25519 + ML-DSA-65`, FIPS 204 — corrected decision of 28 Dec 2026).
//!
//! Covers the end-to-end `RootStore` + `verify_public_trust` /
//! `verify_public_trust_checkpoint` / `PublicCheckpointRetention` contract:
//! - Positive mandatory hybrid `Ed25519 + ML-DSA-65` issuance (`schema_version: 2`,
//!   `swarm-rust-public-evidence-v2`, 1984-byte public key, 3373-byte signature)
//!   and independent checkpoint verification;
//! - Zero-effect refusal of classical (`ed25519`, schema 1), `ML-DSA-65`-only
//!   (schema 3), corrupted Ed25519 half alone, corrupted ML-DSA-65 half alone,
//!   cross-anchor spliced halves, downgraded, and relabelled anchors and checkpoints.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::Signer as _;
use ml_dsa::{signature::Signer as _, Keypair as _, MlDsa65};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use swarm_engine::{
    CheckpointUpdate, PublicCheckpointRetention, RootStore, SystemEnvironment,
};

const HYBRID_PUBLIC_KEY_BYTES: usize = 1984;
const HYBRID_SIGNATURE_BYTES: usize = 3373;
const ED25519_SIGNATURE_BYTES: usize = 64;
const DOMAIN_HYBRID_ACTIVE: &str = "swarm-rust-public-evidence-v2";
const DOMAIN_PQ_ONLY_LEGACY: &str = "swarm-rust-public-evidence-v3";
const DOMAIN_CLASSICAL_LEGACY: &str = "swarm-rust-public-evidence-v1";

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let p = swarm_engine::fixture_root("trust-pq-strict-r1-");
        RootStore::initialize(&p, &mut SystemEnvironment)
            .unwrap()
            .close()
            .unwrap();
        Self(p)
    }

    fn call(&self, op: &str, v: &Value, token: &str) -> Value {
        let s = RootStore::open(&self.0, true).unwrap();
        let r = s.trust(op, &serde_json::to_vec(v).unwrap(), token);
        s.close().unwrap();
        use std::error::Error;
        let reply = r.unwrap_or_else(|e| {
            panic!(
                "{op}: {e}; {}",
                e.source().map(|s| s.to_string()).unwrap_or_default()
            )
        });
        serde_json::from_slice(&reply.bytes).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn signing_config() -> Value {
    json!({
        "schema_version": 1,
        "event_id": "pq-strict-signing-config",
        "expected_revision": 0,
        "reason": "Isolated mandatory hybrid Ed25519+ML-DSA-65 public evidence regression",
        "policy": {
            "mandate_ttl_seconds": 3600,
            "unknown_reconcile_seconds": 0,
            "evidence_retention_days": 365,
            "require_separation": true
        },
        "identities": [
            {"subject": "requester", "token": "fixture-requester-token", "integrity": 1, "roles": ["requester"]},
            {"subject": "approver", "token": "fixture-approver-token", "integrity": 2, "roles": ["approver"]},
            {"subject": "executor", "token": "fixture-executor-token", "integrity": 2, "roles": ["effect"]},
            {"subject": "admin", "token": "fixture-admin-token", "integrity": 3, "roles": ["admin"]},
            {"subject": "second-admin", "token": "fixture-second-admin-token", "integrity": 3, "roles": ["admin"]}
        ],
        "evidence_signing": {"enabled": true, "key_ttl_seconds": 3600}
    })
}

fn key_change(id: &str, revision: u64, key: &str) -> Value {
    json!({
        "schema_version": 1,
        "event_id": id,
        "expected_registry_revision": revision,
        "reason": "Isolated mandatory hybrid Ed25519+ML-DSA-65 key lifecycle",
        "key_id": key
    })
}

#[derive(Clone, Serialize)]
struct ProofFixture {
    export: Box<serde_json::value::RawValue>,
    anchor: Value,
    trusted_key: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    trusted_checkpoint: Option<Value>,
}

fn proof_bundle(v: &Value, key: &Value) -> ProofFixture {
    let export = String::from_utf8(
        URL_SAFE_NO_PAD
            .decode(v["export_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let anchor = serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(v["anchor_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    ProofFixture {
        export: serde_json::value::RawValue::from_string(export).unwrap(),
        anchor,
        trusted_key: key.clone(),
        trusted_checkpoint: None,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn preimage_bytes(anchor: &Value) -> Vec<u8> {
    #[derive(Serialize)]
    struct Signed<'a> {
        domain: &'a str,
        schema_version: u8,
        key_id: &'a str,
        registry_revision: u64,
        configuration_revision: i64,
        sequence: i64,
        hash: &'a str,
        export_digest: &'a str,
        signed_at: &'a str,
    }
    swarm_wire_json::encode(&Signed {
        domain: anchor["domain"].as_str().unwrap(),
        schema_version: anchor["schema_version"].as_u64().unwrap() as u8,
        key_id: anchor["key_id"].as_str().unwrap(),
        registry_revision: anchor["registry_revision"].as_u64().unwrap(),
        configuration_revision: anchor["configuration_revision"].as_i64().unwrap(),
        sequence: anchor["sequence"].as_i64().unwrap(),
        hash: anchor["hash"].as_str().unwrap(),
        export_digest: anchor["export_digest"].as_str().unwrap(),
        signed_at: anchor["signed_at"].as_str().unwrap(),
    })
    .unwrap()
}

fn forge_legacy_classical(base: &ProofFixture) -> ProofFixture {
    let private = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
    let pub_bytes = private.verifying_key().to_bytes();
    let key_id = sha256_hex(&pub_bytes);
    let mut trusted_key = base.trusted_key.clone();
    trusted_key["key_id"] = key_id.clone().into();
    trusted_key["public_key"] = URL_SAFE_NO_PAD.encode(pub_bytes).into();
    let mut anchor = base.anchor.clone();
    anchor["schema_version"] = 1.into();
    anchor["domain"] = DOMAIN_CLASSICAL_LEGACY.into();
    anchor["key_id"] = key_id.into();
    let msg = preimage_bytes(&anchor);
    let sig = private.sign(&msg).to_bytes();
    anchor["signature"] = URL_SAFE_NO_PAD.encode(sig).into();
    ProofFixture {
        export: base.export.clone(),
        anchor,
        trusted_key,
        trusted_checkpoint: None,
    }
}

fn forge_legacy_pq_only(base: &ProofFixture) -> ProofFixture {
    let private = ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from([0x73; 32]));
    let pub_bytes = private.verifying_key().encode();
    let key_id = sha256_hex(&pub_bytes);
    let mut trusted_key = base.trusted_key.clone();
    trusted_key["key_id"] = key_id.clone().into();
    trusted_key["public_key"] = URL_SAFE_NO_PAD.encode(&pub_bytes).into();
    let mut anchor = base.anchor.clone();
    anchor["schema_version"] = 3.into();
    anchor["domain"] = DOMAIN_PQ_ONLY_LEGACY.into();
    anchor["key_id"] = key_id.into();
    let msg = preimage_bytes(&anchor);
    let sig = private.try_sign(&msg).unwrap().encode();
    anchor["signature"] = URL_SAFE_NO_PAD.encode(&sig).into();
    ProofFixture {
        export: base.export.clone(),
        anchor,
        trusted_key,
        trusted_checkpoint: None,
    }
}

#[test]
fn hybrid_r1_01_public_anchor_is_mandatory_ed25519_ml_dsa_65_v2_and_verifies_positive_and_tampered() {
    let f = Fixture::new();
    f.call("config-apply", &signing_config(), "");
    let prepared = f.call(
        "evidence-key-prepare",
        &key_change("hyb-prepare", 0, ""),
        "fixture-admin-token",
    );
    let id = prepared["key_id"].as_str().unwrap();
    let pub_raw = URL_SAFE_NO_PAD
        .decode(prepared["registry"]["keys"][id]["public_key"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        pub_raw.len(),
        HYBRID_PUBLIC_KEY_BYTES,
        "prepared public key must be mandatory hybrid Ed25519+ML-DSA-65 (1984 bytes)"
    );

    let activated = f.call(
        "evidence-key-activate",
        &key_change("hyb-activate", 1, id),
        "fixture-second-admin-token",
    );
    let pin = activated["registry"]["keys"][id].clone();
    let bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let valid = proof_bundle(&bundle, &pin);

    assert_eq!(valid.anchor["schema_version"], 2);
    assert_eq!(valid.anchor["domain"], DOMAIN_HYBRID_ACTIVE);
    let sig_raw = URL_SAFE_NO_PAD
        .decode(valid.anchor["signature"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        sig_raw.len(),
        HYBRID_SIGNATURE_BYTES,
        "public anchor signature must be mandatory hybrid Ed25519+ML-DSA-65 (3373 bytes)"
    );

    let verdict: Value = serde_json::from_slice(
        &swarm_engine::verify_public_trust(&serde_json::to_vec(&valid).unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(verdict["verified"], true);
    assert_eq!(verdict["signature_verified"], true);
    assert_eq!(verdict["signature_algorithm"], "ed25519+ml-dsa-65");
    assert_eq!(verdict["post_quantum"], true);
    assert_eq!(verdict["checkpoint_verified"], false);

    // Append another event and verify mandatory hybrid v2 checkpoint extension.
    f.call(
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "hyb-mandate-1",
            "mandate_id": "m-hyb-1",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/hyb-1",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier"
        }),
        "fixture-admin-token",
    );
    let extended_bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let mut extended = proof_bundle(&extended_bundle, &pin);
    extended.trusted_checkpoint = Some(json!({
        "anchor": valid.anchor,
        "trusted_key": pin
    }));
    let cp_verdict: Value = serde_json::from_slice(
        &swarm_engine::verify_public_trust_checkpoint(&serde_json::to_vec(&extended).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(cp_verdict["verified"], true);
    assert_eq!(cp_verdict["signature_algorithm"], "ed25519+ml-dsa-65");
    assert_eq!(cp_verdict["post_quantum"], true);
    assert_eq!(cp_verdict["checkpoint_verified"], true);

    // Single-bit flip in Ed25519 half alone AND in ML-DSA-65 half alone MUST refuse.
    for flip_pos in [0usize, ED25519_SIGNATURE_BYTES] {
        let mut tampered = valid.clone();
        let mut flipped = sig_raw.clone();
        flipped[flip_pos] ^= 0x01;
        tampered.anchor["signature"] = URL_SAFE_NO_PAD.encode(&flipped).into();
        assert_eq!(
            swarm_engine::verify_public_trust(&serde_json::to_vec(&tampered).unwrap())
                .unwrap_err()
                .reason(),
            "trust-public-signature"
        );
    }

    // Cross-anchor splice (valid Ed25519 from anchor 1 + valid ML-DSA-65 from anchor 2) MUST refuse.
    let sig_ext = URL_SAFE_NO_PAD
        .decode(extended.anchor["signature"].as_str().unwrap())
        .unwrap();
    let mut spliced_sig = Vec::with_capacity(HYBRID_SIGNATURE_BYTES);
    spliced_sig.extend_from_slice(&sig_raw[..ED25519_SIGNATURE_BYTES]);
    spliced_sig.extend_from_slice(&sig_ext[ED25519_SIGNATURE_BYTES..]);
    let mut spliced = valid.clone();
    spliced.anchor["signature"] = URL_SAFE_NO_PAD.encode(&spliced_sig).into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&spliced).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-signature"
    );
}

#[test]
fn hybrid_r1_02_refuses_classical_pq_only_and_downgraded_chains_without_effect() {
    let f = Fixture::new();
    f.call("config-apply", &signing_config(), "");
    let prepared = f.call(
        "evidence-key-prepare",
        &key_change("hyb-prepare-neg", 0, ""),
        "fixture-admin-token",
    );
    let id = prepared["key_id"].as_str().unwrap();
    let activated = f.call(
        "evidence-key-activate",
        &key_change("hyb-activate-neg", 1, id),
        "fixture-second-admin-token",
    );
    let pin = activated["registry"]["keys"][id].clone();
    let bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let hybrid_valid = proof_bundle(&bundle, &pin);

    let classical = forge_legacy_classical(&hybrid_valid);
    let pq_only = forge_legacy_pq_only(&hybrid_valid);

    // 1. Direct verification MUST refuse classical (v1) and ML-DSA-65-only (v3).
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&classical).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&pq_only).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );

    // 2. Retention MUST refuse classical and ML-DSA-65-only with ZERO state mutation (empty and populated).
    let mut retention = PublicCheckpointRetention::default();
    assert_eq!(retention.sequence(), None);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&classical).unwrap(),
                &serde_json::to_vec(&classical.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(retention.sequence(), None);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&pq_only).unwrap(),
                &serde_json::to_vec(&pq_only.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );
    assert_eq!(retention.sequence(), None);

    // Retain a valid mandatory hybrid checkpoint, then verify single-algorithm anchors cannot overwrite it.
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&hybrid_valid).unwrap(),
                &serde_json::to_vec(&pin).unwrap()
            )
            .unwrap(),
        CheckpointUpdate::Advanced
    );
    let retained_seq = hybrid_valid.anchor["sequence"].as_i64();
    assert_eq!(retention.sequence(), retained_seq);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&classical).unwrap(),
                &serde_json::to_vec(&classical.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&pq_only).unwrap(),
                &serde_json::to_vec(&pq_only.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );
    assert_eq!(retention.sequence(), retained_seq);

    // 3. No bridge from classical or ML-DSA-65-only checkpoints to a hybrid anchor.
    let mut hyb_with_classical_cp = hybrid_valid.clone();
    hyb_with_classical_cp.trusted_checkpoint = Some(json!({
        "anchor": classical.anchor,
        "trusted_key": classical.trusted_key
    }));
    assert_eq!(
        swarm_engine::verify_public_trust_checkpoint(
            &serde_json::to_vec(&hyb_with_classical_cp).unwrap()
        )
        .unwrap_err()
        .reason(),
        "trust-public-anchor-prequantum-refused"
    );

    let mut hyb_with_pq_only_cp = hybrid_valid.clone();
    hyb_with_pq_only_cp.trusted_checkpoint = Some(json!({
        "anchor": pq_only.anchor,
        "trusted_key": pq_only.trusted_key
    }));
    assert_eq!(
        swarm_engine::verify_public_trust_checkpoint(
            &serde_json::to_vec(&hyb_with_pq_only_cp).unwrap()
        )
        .unwrap_err()
        .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );

    // 4. Relabelling classical/ML-DSA-only under schema 2 or downgrading a hybrid key to schema 1/3 MUST refuse.
    let mut classical_relabelled = classical.clone();
    classical_relabelled.anchor["schema_version"] = 2.into();
    classical_relabelled.anchor["domain"] = DOMAIN_HYBRID_ACTIVE.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&classical_relabelled).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );

    let mut pq_only_relabelled = pq_only.clone();
    pq_only_relabelled.anchor["schema_version"] = 2.into();
    pq_only_relabelled.anchor["domain"] = DOMAIN_HYBRID_ACTIVE.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&pq_only_relabelled).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );

    let mut hyb_downgraded_v3 = hybrid_valid.clone();
    hyb_downgraded_v3.anchor["schema_version"] = 3.into();
    hyb_downgraded_v3.anchor["domain"] = DOMAIN_PQ_ONLY_LEGACY.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&hyb_downgraded_v3).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-single-algorithm-refused"
    );

    let mut hyb_downgraded_v1 = hybrid_valid.clone();
    hyb_downgraded_v1.anchor["schema_version"] = 1.into();
    hyb_downgraded_v1.anchor["domain"] = DOMAIN_CLASSICAL_LEGACY.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&hyb_downgraded_v1).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
}
