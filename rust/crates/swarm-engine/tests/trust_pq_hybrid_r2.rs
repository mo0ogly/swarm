//! Mandatory hybrid post-quantum public evidence regression checks (`SWARM-TRUST-PQ-HYBRID-R2`).
//!
//! Implements the corrected 28 December 2026 rule (`AGENTS.md`):
//! - Every Trust public evidence signature requires BOTH `Ed25519` AND `ML-DSA-65`
//!   over the exact same canonical preimage bytes with the exact same domain
//!   separation (`schema_version: 2`, `swarm-rust-public-evidence-v2`, 1984-byte
//!   public key, 3373-byte signature, `signature_algorithm: "ed25519+ml-dsa-65"`).
//! - Every degraded variant refuses with zero state mutation:
//!   - classical `Ed25519`-only (`v1`, 32-byte key, 64-byte sig),
//!   - single-algorithm `ML-DSA-65`-only (`v3`, 1952-byte key, 3309-byte sig),
//!   - missing/truncated Ed25519 or ML-DSA-65 component,
//!   - single-bit flip in either Ed25519 half or ML-DSA-65 half,
//!   - different-bytes splice (authentic Ed25519 on anchor A + authentic ML-DSA-65 on anchor B),
//!   - single-half key forgers (only Ed25519 key matches, or only ML-DSA-65 key matches),
//!   - relabelled, downgraded, wrong-domain, or single-algorithm checkpoint chains.
//!
//! Standalone `ed25519_dalek` and standalone `ml_dsa` signers are used ONLY inside
//! this negative-test harness to craft rejected legacy/attacker payloads; production
//! public-evidence code exclusively uses `swarm_hybrid_signature`.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::Signer as _;
use ml_dsa::{Keypair as _, MlDsa65};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use swarm_engine::{
    CheckpointUpdate, PublicCheckpointRetention, RootStore, SystemEnvironment,
};

const ED25519_PUBLIC_KEY_BYTES: usize = 32;
const ML_DSA_65_PUBLIC_KEY_BYTES: usize = 1952;
const HYBRID_PUBLIC_KEY_BYTES: usize = ED25519_PUBLIC_KEY_BYTES + ML_DSA_65_PUBLIC_KEY_BYTES;
const ED25519_SIGNATURE_BYTES: usize = 64;
const ML_DSA_65_SIGNATURE_BYTES: usize = 3309;
const HYBRID_SIGNATURE_BYTES: usize = ED25519_SIGNATURE_BYTES + ML_DSA_65_SIGNATURE_BYTES;

const DOMAIN_CLASSICAL_LEGACY: &str = "swarm-rust-public-evidence-v1";
const DOMAIN_HYBRID: &str = "swarm-rust-public-evidence-v2";
const DOMAIN_ML_DSA_ONLY_LEGACY: &str = "swarm-rust-public-evidence-v3";

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let p = swarm_engine::fixture_root("trust-pq-hybrid-r2-");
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
        "event_id": "pq-hybrid-signing-config",
        "expected_revision": 0,
        "reason": "Isolated mandatory hybrid public evidence regression",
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
        "reason": "Isolated mandatory hybrid key lifecycle",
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

fn forge_classical_v1(base: &ProofFixture) -> ProofFixture {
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

fn forge_mldsa_only_v3(base: &ProofFixture) -> ProofFixture {
    let private = ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from([0x73; 32]));
    let pub_bytes = private.verifying_key().encode();
    let key_id = sha256_hex(&pub_bytes);
    let mut trusted_key = base.trusted_key.clone();
    trusted_key["key_id"] = key_id.clone().into();
    trusted_key["public_key"] = URL_SAFE_NO_PAD.encode(pub_bytes).into();
    let mut anchor = base.anchor.clone();
    anchor["schema_version"] = 3.into();
    anchor["domain"] = DOMAIN_ML_DSA_ONLY_LEGACY.into();
    anchor["key_id"] = key_id.into();
    let msg = preimage_bytes(&anchor);
    let sig = ml_dsa::signature::Signer::try_sign(&private, &msg)
        .unwrap()
        .encode();
    anchor["signature"] = URL_SAFE_NO_PAD.encode(sig).into();
    ProofFixture {
        export: base.export.clone(),
        anchor,
        trusted_key,
        trusted_checkpoint: None,
    }
}

fn forge_hybrid_with_seeds(base: &ProofFixture, ed_seed: [u8; 32], pq_seed: [u8; 32]) -> (ProofFixture, swarm_hybrid_signature::SigningKey) {
    let private = swarm_hybrid_signature::SigningKey::from_seeds(&ed_seed, &pq_seed);
    let pub_bytes = private.verifying_key().to_bytes();
    let key_id = sha256_hex(&pub_bytes);
    let mut trusted_key = base.trusted_key.clone();
    trusted_key["key_id"] = key_id.clone().into();
    trusted_key["public_key"] = URL_SAFE_NO_PAD.encode(&pub_bytes).into();
    let mut anchor = base.anchor.clone();
    anchor["schema_version"] = 2.into();
    anchor["domain"] = DOMAIN_HYBRID.into();
    anchor["key_id"] = key_id.into();
    let msg = preimage_bytes(&anchor);
    let sig = private.sign(b"", &msg).unwrap().to_bytes();
    anchor["signature"] = URL_SAFE_NO_PAD.encode(&sig).into();
    (
        ProofFixture {
            export: base.export.clone(),
            anchor,
            trusted_key,
            trusted_checkpoint: None,
        },
        private,
    )
}

#[test]
fn pq_hybrid_r2_01_public_anchor_requires_mandatory_ed25519_and_ml_dsa_65_pair() {
    let f = Fixture::new();
    f.call("config-apply", &signing_config(), "");
    let prepared = f.call(
        "evidence-key-prepare",
        &key_change("hybrid-prepare", 0, ""),
        "fixture-admin-token",
    );
    let id = prepared["key_id"].as_str().unwrap();
    let pub_raw = URL_SAFE_NO_PAD
        .decode(prepared["registry"]["keys"][id]["public_key"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        pub_raw.len(),
        HYBRID_PUBLIC_KEY_BYTES,
        "prepared public key must be mandatory hybrid Ed25519+ML-DSA-65 (1984 bytes), never Ed25519-only (32) or ML-DSA-65-only (1952)"
    );

    let activated = f.call(
        "evidence-key-activate",
        &key_change("hybrid-activate", 1, id),
        "fixture-second-admin-token",
    );
    let pin = activated["registry"]["keys"][id].clone();
    let bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let valid = proof_bundle(&bundle, &pin);

    assert_eq!(valid.anchor["schema_version"], 2);
    assert_eq!(valid.anchor["domain"], DOMAIN_HYBRID);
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

    // Append another event and verify mandatory-pair hybrid v2 checkpoint extension.
    f.call(
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "hybrid-mandate-1",
            "mandate_id": "m-hybrid-1",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/hybrid-1",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier"
        }),
        "fixture-admin-token",
    );
    let extended_bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let mut extended = proof_bundle(&extended_bundle, &pin);
    let ext_sig_raw = URL_SAFE_NO_PAD
        .decode(extended.anchor["signature"].as_str().unwrap())
        .unwrap();
    assert_eq!(ext_sig_raw.len(), HYBRID_SIGNATURE_BYTES);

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

    // Single-bit flip in either Ed25519 half or ML-DSA-65 half MUST be refused.
    for index in [
        0usize,
        ED25519_SIGNATURE_BYTES - 1,
        ED25519_SIGNATURE_BYTES,
        HYBRID_SIGNATURE_BYTES - 1,
    ] {
        let mut tampered = valid.clone();
        let mut flipped = sig_raw.clone();
        flipped[index] ^= 0x01;
        tampered.anchor["signature"] = URL_SAFE_NO_PAD.encode(&flipped).into();
        assert_eq!(
            swarm_engine::verify_public_trust(&serde_json::to_vec(&tampered).unwrap())
                .unwrap_err()
                .reason(),
            "trust-public-signature",
            "1-bit flip at byte {index} must be refused"
        );
    }

    // Missing/truncated component (Ed25519 only, ML-DSA-65 only, or trailing byte) MUST be refused.
    let extra = [sig_raw.as_slice(), &[0u8]].concat();
    for bad_sig in [
        &sig_raw[..ED25519_SIGNATURE_BYTES],
        &sig_raw[ED25519_SIGNATURE_BYTES..],
        &sig_raw[..HYBRID_SIGNATURE_BYTES - 1],
        extra.as_slice(),
    ] {
        let mut truncated = valid.clone();
        truncated.anchor["signature"] = URL_SAFE_NO_PAD.encode(bad_sig).into();
        assert_eq!(
            swarm_engine::verify_public_trust(&serde_json::to_vec(&truncated).unwrap())
                .unwrap_err()
                .reason(),
            "trust-public-signature-size"
        );
    }

    // Different-bytes splice: authentic Ed25519 on anchor 1 + authentic ML-DSA-65 on anchor 2
    // (same active key, different signed bytes) MUST be refused on both anchors.
    let splice_ed1_pq2 = [
        &sig_raw[..ED25519_SIGNATURE_BYTES],
        &ext_sig_raw[ED25519_SIGNATURE_BYTES..],
    ]
    .concat();
    let splice_ed2_pq1 = [
        &ext_sig_raw[..ED25519_SIGNATURE_BYTES],
        &sig_raw[ED25519_SIGNATURE_BYTES..],
    ]
    .concat();
    for (label, target, spliced) in [
        ("valid with ed1+pq2", &valid, &splice_ed1_pq2),
        ("valid with ed2+pq1", &valid, &splice_ed2_pq1),
        ("extended with ed1+pq2", &extended, &splice_ed1_pq2),
        ("extended with ed2+pq1", &extended, &splice_ed2_pq1),
    ] {
        let mut bad = target.clone();
        bad.trusted_checkpoint = None;
        bad.anchor["signature"] = URL_SAFE_NO_PAD.encode(spliced).into();
        assert_eq!(
            swarm_engine::verify_public_trust(&serde_json::to_vec(&bad).unwrap())
                .unwrap_err()
                .reason(),
            "trust-public-signature",
            "cross-message splice ({label}) must be refused"
        );
    }
}

#[test]
fn pq_hybrid_r2_02_refuses_single_alg_classical_v1_mldsa_v3_and_forged_halves_without_effect() {
    let f = Fixture::new();
    f.call("config-apply", &signing_config(), "");
    let prepared = f.call(
        "evidence-key-prepare",
        &key_change("hybrid-prepare-neg", 0, ""),
        "fixture-admin-token",
    );
    let id = prepared["key_id"].as_str().unwrap();
    let activated = f.call(
        "evidence-key-activate",
        &key_change("hybrid-activate-neg", 1, id),
        "fixture-second-admin-token",
    );
    let pin = activated["registry"]["keys"][id].clone();
    let bundle = f.call("public-anchor", &json!({}), "fixture-admin-token");
    let hybrid_valid = proof_bundle(&bundle, &pin);

    let classical_v1 = forge_classical_v1(&hybrid_valid);
    let mldsa_v3 = forge_mldsa_only_v3(&hybrid_valid);

    // 1. Direct verification MUST refuse classical Ed25519-only (v1) AND ML-DSA-65-only (v3).
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&classical_v1).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&mldsa_v3).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );

    // 2. Forgers holding only one half of the hybrid private key MUST be refused.
    let (known_hybrid, _) = forge_hybrid_with_seeds(&hybrid_valid, [0x11; 32], [0x22; 32]);
    let msg = preimage_bytes(&known_hybrid.anchor);
    let only_ed_match = swarm_hybrid_signature::SigningKey::from_seeds(&[0x11; 32], &[0x99; 32])
        .sign(b"", &msg)
        .unwrap()
        .to_bytes();
    let only_pq_match = swarm_hybrid_signature::SigningKey::from_seeds(&[0x88; 32], &[0x22; 32])
        .sign(b"", &msg)
        .unwrap()
        .to_bytes();
    let mut bad_pq_half = known_hybrid.clone();
    bad_pq_half.anchor["signature"] = URL_SAFE_NO_PAD.encode(&only_ed_match).into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&bad_pq_half).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-signature"
    );
    let mut bad_ed_half = known_hybrid.clone();
    bad_ed_half.anchor["signature"] = URL_SAFE_NO_PAD.encode(&only_pq_match).into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&bad_ed_half).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-signature"
    );

    // 3. Retention MUST refuse single-alg v1, single-alg v3, and single-half forgers with ZERO mutation.
    let mut retention = PublicCheckpointRetention::default();
    assert_eq!(retention.sequence(), None);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&classical_v1).unwrap(),
                &serde_json::to_vec(&classical_v1.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(retention.sequence(), None);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&mldsa_v3).unwrap(),
                &serde_json::to_vec(&mldsa_v3.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );
    assert_eq!(retention.sequence(), None);
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&bad_pq_half).unwrap(),
                &serde_json::to_vec(&bad_pq_half.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-signature"
    );
    assert_eq!(retention.sequence(), None);

    // Retain a valid mandatory-pair hybrid v2 checkpoint, then verify degraded inputs leave it untouched.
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
                &serde_json::to_vec(&classical_v1).unwrap(),
                &serde_json::to_vec(&classical_v1.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );
    assert_eq!(
        retention
            .retain(
                &serde_json::to_vec(&mldsa_v3).unwrap(),
                &serde_json::to_vec(&mldsa_v3.trusted_key).unwrap()
            )
            .unwrap_err()
            .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );
    assert_eq!(retention.sequence(), retained_seq);

    // 4. No single-algorithm bridge from classical v1 or ML-DSA-only v3 checkpoints.
    let mut hybrid_with_classical_cp = hybrid_valid.clone();
    hybrid_with_classical_cp.trusted_checkpoint = Some(json!({
        "anchor": classical_v1.anchor,
        "trusted_key": classical_v1.trusted_key
    }));
    assert_eq!(
        swarm_engine::verify_public_trust_checkpoint(
            &serde_json::to_vec(&hybrid_with_classical_cp).unwrap()
        )
        .unwrap_err()
        .reason(),
        "trust-public-anchor-prequantum-refused"
    );

    let mut hybrid_with_mldsa_cp = hybrid_valid.clone();
    hybrid_with_mldsa_cp.trusted_checkpoint = Some(json!({
        "anchor": mldsa_v3.anchor,
        "trusted_key": mldsa_v3.trusted_key
    }));
    assert_eq!(
        swarm_engine::verify_public_trust_checkpoint(
            &serde_json::to_vec(&hybrid_with_mldsa_cp).unwrap()
        )
        .unwrap_err()
        .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );

    // 5. Relabelling single-alg anchors under schema 2 or downgrading a hybrid key to v1/v3 MUST refuse.
    let mut classical_relabelled = classical_v1.clone();
    classical_relabelled.anchor["schema_version"] = 2.into();
    classical_relabelled.anchor["domain"] = DOMAIN_HYBRID.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&classical_relabelled).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );

    let mut mldsa_relabelled = mldsa_v3.clone();
    mldsa_relabelled.anchor["schema_version"] = 2.into();
    mldsa_relabelled.anchor["domain"] = DOMAIN_HYBRID.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&mldsa_relabelled).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );

    let mut hybrid_downgraded_v1 = hybrid_valid.clone();
    hybrid_downgraded_v1.anchor["schema_version"] = 1.into();
    hybrid_downgraded_v1.anchor["domain"] = DOMAIN_CLASSICAL_LEGACY.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&hybrid_downgraded_v1).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-prequantum-refused"
    );

    let mut hybrid_downgraded_v3 = hybrid_valid.clone();
    hybrid_downgraded_v3.anchor["schema_version"] = 3.into();
    hybrid_downgraded_v3.anchor["domain"] = DOMAIN_ML_DSA_ONLY_LEGACY.into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&hybrid_downgraded_v3).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-mldsa-only-refused"
    );

    // 6. Wrong domain separation on a hybrid anchor MUST refuse binding.
    let mut wrong_domain = hybrid_valid.clone();
    wrong_domain.anchor["domain"] = "swarm-rust-public-evidence-other".into();
    assert_eq!(
        swarm_engine::verify_public_trust(&serde_json::to_vec(&wrong_domain).unwrap())
            .unwrap_err()
            .reason(),
        "trust-public-anchor-binding"
    );
}
