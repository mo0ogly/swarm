//! Mandatory hybrid Ed25519 + ML-DSA-65 account, group, API key, and session
//! registry checks on a real signed SQLite journal in the configured fixture area.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::SigningKey as ClassicalSigningKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use swarm_authority::{
    accounts::{Accounts, Group, Profile},
    config::AuthorityConfig,
    policy::Action,
    sessions::Sessions,
};
use swarm_enrollment_authority::credentials::Parameters;
use swarm_enrollment_state::{sign_change, sign_change_paired, Context, Journal};
use swarm_hybrid_signature::{
    SigningKey as HybridSigningKey, ED25519_SIGNATURE_BYTES, ML_DSA_SIGNATURE_BYTES,
    SIGNATURE_BYTES,
};

const P: Parameters = Parameters {
    memory_kib: 8,
    passes: 1,
    parallelism: 1,
};

const PROJECT: [u8; 32] = [11; 32];
const PAIR_DOMAIN: &[u8] = b"swarm-c07-parent-ed25519-ml-dsa-65-v1\0";
const CHANGE_PREFIX: &[u8] = b"swarm-enrollment-change-v1\0change\0";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeWire {
    protocol: String,
    authority_key_id: String,
    project_digest: String,
    sequence: i64,
    previous: String,
    operation: String,
    id: String,
    body: String,
    signature: String,
}

fn fixture_dir() -> tempfile::TempDir {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

fn hybrid_key() -> HybridSigningKey {
    HybridSigningKey::from_seeds(&[7; 32], &[19; 32])
}

fn classical_key() -> ClassicalSigningKey {
    ClassicalSigningKey::from_bytes(&[7; 32])
}

fn installation() -> String {
    "ab".repeat(32)
}

fn profile(roles: &[&str], integrity: i64) -> Profile {
    Profile {
        display_name: "Ana Hybrid".into(),
        roles: roles.iter().map(|r| (*r).to_string()).collect(),
        integrity,
        attributes: BTreeMap::from([("team".into(), "pq".into())]),
    }
}

fn mutate_change_sig(raw: &[u8], signature: &str) -> Vec<u8> {
    let mut wire: ChangeWire = serde_json::from_slice(raw).unwrap();
    wire.signature = signature.to_string();
    serde_json::to_vec(&wire).unwrap()
}

fn signed_change_bytes(raw: &[u8]) -> Vec<u8> {
    let mut wire: ChangeWire = serde_json::from_slice(raw).unwrap();
    wire.signature.clear();
    let unsigned = serde_json::to_vec(&wire).unwrap();
    [CHANGE_PREFIX, unsigned.as_slice()].concat()
}

#[test]
fn paired_accounts_groups_api_keys_and_sessions_persist_under_mandatory_hybrid() {
    let dir = fixture_dir();
    let db = dir.path().join("accounts-paired.sqlite");
    let ctx = Context::new();
    let inst = installation();

    let a = Accounts::open_paired(&ctx, &db, hybrid_key(), PROJECT, &inst).unwrap();
    assert!(a.is_paired());

    // Accounts: create, verify, set_password, update_profile.
    a.create(&ctx, "ana", &profile(&["operator"], 2), b"pw-v1", P)
        .unwrap();
    a.set_password(&ctx, "ana", b"pw-v2", P).unwrap();
    assert_eq!(
        a.verify(&ctx, "ana", b"pw-v1").unwrap_err().code(),
        "account-authentication-refused"
    );
    let view = a.verify(&ctx, "ana", b"pw-v2").unwrap();
    assert_eq!((view.generation, view.integrity), (2, 2));
    a.update_profile(&ctx, "ana", &profile(&["operator"], 3))
        .unwrap();

    // Groups: create, effective roles union, rename, delete.
    let grp = Group {
        key: "ops".into(),
        label: "Operations".into(),
        roles: vec!["approver".into()],
        members: vec!["ana".into()],
    };
    a.create_group(&ctx, &grp).unwrap();
    let current = a.current(&ctx, "ana").unwrap().unwrap();
    assert_eq!(current.roles, vec!["approver", "operator"]);
    let renamed = Group {
        key: "ops-pq".into(),
        ..grp
    };
    a.rename_group(&ctx, "ops", &renamed).unwrap();
    assert!(a.group(&ctx, "ops").unwrap().is_none());
    assert_eq!(a.group(&ctx, "ops-pq").unwrap().unwrap().members, vec!["ana"]);

    // Personal API keys on the paired hybrid journal.
    let (secret, key_view) = a
        .create_key(&ctx, "ana", "ci-bot", Action::Write, 100, 200)
        .unwrap();
    let (resolved, scope, id) = a.resolve_key(&ctx, &secret, 150).unwrap();
    assert_eq!(
        (resolved.subject.as_str(), scope, id.as_str()),
        ("ana", Action::Write, key_view.id.as_str())
    );
    assert_eq!(a.keys(&ctx, Some("ana")).unwrap().len(), 1);

    // Sessions authenticate against the paired hybrid Accounts store.
    let mut cfg = AuthorityConfig::installation().unwrap();
    cfg.session_absolute_seconds = 100;
    cfg.session_idle_seconds = 30;
    let sessions = Sessions::new(cfg);
    let (cookie, signed_in) = sessions.login(&ctx, &a, "ana", b"pw-v2", 100).unwrap();
    assert_eq!(signed_in.roles, vec!["approver", "operator"]);
    let checked = sessions.resolve(&ctx, &a, &cookie, 110).unwrap();
    assert_eq!(checked.subject, "ana");

    // Persistence across close + reopen with Accounts::open_paired.
    let head_before = a.head(&ctx).unwrap();
    a.close().unwrap();
    let b = Accounts::open_paired(&ctx, &db, hybrid_key(), PROJECT, &inst).unwrap();
    assert!(b.is_paired());
    assert_eq!(b.head(&ctx).unwrap(), head_before);
    assert_eq!(b.verify(&ctx, "ana", b"pw-v2").unwrap().roles, vec!["approver", "operator"]);
    assert_eq!(b.resolve_key(&ctx, &secret, 150).unwrap().2, key_view.id);

    // Revocations (API key, group, account) persist under paired hybrid signatures.
    b.revoke_key(&ctx, &key_view.id, Some("ana")).unwrap();
    assert_eq!(
        b.resolve_key(&ctx, &secret, 150).unwrap_err().code(),
        "key-refused"
    );
    b.delete_group(&ctx, "ops-pq").unwrap();
    assert!(b.group(&ctx, "ops-pq").unwrap().is_none());
    b.disable(&ctx, "ana").unwrap();
    assert!(b.current(&ctx, "ana").unwrap().is_none());
}

#[test]
fn cross_mode_and_degraded_hybrid_signatures_refuse_without_mutation() {
    let dir = fixture_dir();
    let ctx = Context::new();
    let inst = installation();

    // 1. Classical 32-byte journal refuses Accounts::open_paired without mutating DB.
    let classical_db = dir.path().join("legacy-classical.sqlite");
    let legacy = Accounts::open(&ctx, &classical_db, classical_key(), PROJECT, &inst).unwrap();
    assert!(!legacy.is_paired());
    legacy
        .create(&ctx, "legacy-user", &profile(&["viewer"], 1), b"legacy-pw", P)
        .unwrap();
    let legacy_head = legacy.head(&ctx).unwrap();
    legacy.close().unwrap();

    assert_eq!(
        Accounts::open_paired(&ctx, &classical_db, hybrid_key(), PROJECT, &inst)
            .err()
            .unwrap()
            .code(),
        "context"
    );
    let legacy_reopened =
        Accounts::open(&ctx, &classical_db, classical_key(), PROJECT, &inst).unwrap();
    assert_eq!(legacy_reopened.head(&ctx).unwrap(), legacy_head);
    legacy_reopened.close().unwrap();

    // 2. Paired 1984-byte journal refuses classical Accounts::open and wrong/half-forged keys.
    let paired_db = dir.path().join("paired-strict.sqlite");
    let paired = Accounts::open_paired(&ctx, &paired_db, hybrid_key(), PROJECT, &inst).unwrap();
    paired
        .create(&ctx, "ana", &profile(&["operator"], 2), b"ana-pw", P)
        .unwrap();
    let head = paired.head(&ctx).unwrap();
    let list_before = paired.list(&ctx).unwrap();

    assert_eq!(
        Accounts::open(&ctx, &paired_db, classical_key(), PROJECT, &inst)
            .err()
            .unwrap()
            .code(),
        "context"
    );
    for wrong_key in [
        HybridSigningKey::from_seeds(&[8; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[7; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[8; 32], &[19; 32]),
    ] {
        assert_eq!(
            Accounts::open_paired(&ctx, &paired_db, wrong_key, PROJECT, &inst)
                .err()
                .unwrap()
                .code(),
            "context"
        );
    }

    // 3. Degraded/single-algorithm/bit-flipped/spliced/forged proposals refuse on the paired
    // journal with exact codes and zero mutation.
    let key = hybrid_key();
    let raw_journal =
        Journal::open_paired(&ctx, &paired_db, &key.verifying_key().to_bytes(), PROJECT).unwrap();
    let valid_a = sign_change_paired(&key, PROJECT, &head, "enroll", "probe/a", b"body-A").unwrap();
    let valid_b = sign_change_paired(&key, PROJECT, &head, "enroll", "probe/b", b"body-B").unwrap();
    let sig_a = URL_SAFE_NO_PAD
        .decode(serde_json::from_slice::<ChangeWire>(&valid_a).unwrap().signature)
        .unwrap();
    let sig_b = URL_SAFE_NO_PAD
        .decode(serde_json::from_slice::<ChangeWire>(&valid_b).unwrap().signature)
        .unwrap();
    assert_eq!(sig_a.len(), SIGNATURE_BYTES);
    assert_eq!(sig_a[ED25519_SIGNATURE_BYTES..].len(), ML_DSA_SIGNATURE_BYTES);

    // Positive controls: ChangeWire preserves exact canonical JSON and exact signed bytes.
    assert_eq!(
        mutate_change_sig(&valid_a, &URL_SAFE_NO_PAD.encode(&sig_a)),
        valid_a
    );
    let signed_a_bytes = signed_change_bytes(&valid_a);
    assert_eq!(
        key.sign(PAIR_DOMAIN, &signed_a_bytes).unwrap().to_bytes(),
        sig_a
    );

    // Classical Ed25519-only proposal (wrong authority_key_id for 1984 B pinned journal)
    let classical_prop =
        sign_change(&classical_key(), PROJECT, &head, "enroll", "probe/a", b"body-A").unwrap();
    assert_eq!(
        raw_journal
            .apply(&ctx, &head, &classical_prop)
            .unwrap_err()
            .code(),
        "context"
    );

    // Ed25519-only 64-byte signature inside canonical paired proposal
    let ed_only = mutate_change_sig(
        &valid_a,
        &URL_SAFE_NO_PAD.encode(&sig_a[..ED25519_SIGNATURE_BYTES]),
    );
    assert_eq!(
        raw_journal.apply(&ctx, &head, &ed_only).unwrap_err().code(),
        "change"
    );

    // ML-DSA-65-only 3309-byte signature inside canonical paired proposal
    let ml_only = mutate_change_sig(
        &valid_a,
        &URL_SAFE_NO_PAD.encode(&sig_a[ED25519_SIGNATURE_BYTES..]),
    );
    assert_eq!(
        raw_journal.apply(&ctx, &head, &ml_only).unwrap_err().code(),
        "change"
    );

    // 1-bit flip in Ed25519 half and in ML-DSA-65 half
    for idx in [
        0,
        ED25519_SIGNATURE_BYTES - 1,
        ED25519_SIGNATURE_BYTES,
        SIGNATURE_BYTES - 1,
    ] {
        let mut flipped = sig_a.clone();
        flipped[idx] ^= 0x01;
        let bad = mutate_change_sig(&valid_a, &URL_SAFE_NO_PAD.encode(&flipped));
        assert_eq!(
            raw_journal.apply(&ctx, &head, &bad).unwrap_err().code(),
            "change",
            "bit flip at {idx}"
        );
    }

    // Spliced halves across different bytes (Ed25519 of body-A + ML-DSA-65 of body-B)
    let mut spliced = Vec::with_capacity(SIGNATURE_BYTES);
    spliced.extend_from_slice(&sig_a[..ED25519_SIGNATURE_BYTES]);
    spliced.extend_from_slice(&sig_b[ED25519_SIGNATURE_BYTES..]);
    let bad_splice_a = mutate_change_sig(&valid_a, &URL_SAFE_NO_PAD.encode(&spliced));
    let bad_splice_b = mutate_change_sig(&valid_b, &URL_SAFE_NO_PAD.encode(&spliced));
    assert_eq!(
        raw_journal
            .apply(&ctx, &head, &bad_splice_a)
            .unwrap_err()
            .code(),
        "change"
    );
    assert_eq!(
        raw_journal
            .apply(&ctx, &head, &bad_splice_b)
            .unwrap_err()
            .code(),
        "change"
    );

    // Single-half key forgers signing the exact pinned authority_key_id bytes (reaches verify)
    for forger in [
        HybridSigningKey::from_seeds(&[8; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[7; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[8; 32], &[19; 32]),
    ] {
        let forged_sig = forger.sign(PAIR_DOMAIN, &signed_a_bytes).unwrap();
        let forged = mutate_change_sig(&valid_a, &URL_SAFE_NO_PAD.encode(forged_sig.to_bytes()));
        assert_eq!(
            raw_journal.apply(&ctx, &head, &forged).unwrap_err().code(),
            "change"
        );
    }

    // Confirm zero mutation occurred across all degraded/forged attempts.
    assert_eq!(paired.head(&ctx).unwrap(), head);
    assert_eq!(paired.list(&ctx).unwrap(), list_before);

    // Positive control after all refusals: the exact canonical valid_a proposal applies cleanly.
    let next_head = raw_journal.apply(&ctx, &head, &valid_a).unwrap();
    assert_eq!(next_head.sequence, head.sequence + 1);
    assert_eq!(paired.head(&ctx).unwrap(), next_head);
}
