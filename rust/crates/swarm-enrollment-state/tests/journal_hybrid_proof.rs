mod common;
use ed25519_dalek::SigningKey as ClassicalSigningKey;
use swarm_enrollment_proof::{HybridVerifier, Verifier};
use swarm_enrollment_state::{
    decode_active_reply, sign_change, sign_change_paired, Context, Error, Head, Journal,
};
use swarm_hybrid_signature::SigningKey as HybridSigningKey;

#[test]
fn paired_journal_signs_active_hybrid_response_and_refuses_downgrades_and_revocations() {
    let dir = tempfile::tempdir_in(common::fixture_area::area()).unwrap();
    let project = [11u8; 32];
    let key = HybridSigningKey::from_seeds(&[7; 32], &[19; 32]);
    let other_key = HybridSigningKey::from_seeds(&[8; 32], &[20; 32]);
    let classical_key = ClassicalSigningKey::from_bytes(&[7; 32]);

    let paired_path = dir.path().join("paired.sqlite");
    let paired = Journal::open_paired(
        &Context::new(),
        &paired_path,
        &key.verifying_key().to_bytes(),
        project,
    )
    .unwrap();

    let enroll = sign_change_paired(&key, project, &Head::default(), "enroll", "alice", b"doc-v2")
        .unwrap();
    let head = paired.apply(&Context::new(), &Head::default(), &enroll).unwrap();

    // Positive mandatory hybrid flow: Journal::sign_active_paired -> HybridVerifier::verify.
    let verifier = HybridVerifier::new(&key.verifying_key().to_bytes(), project).unwrap();
    let challenge = verifier.new_challenge([13; 32]).unwrap();
    let raw = paired
        .sign_active_paired(&Context::new(), &head, "alice", challenge.request(), &key)
        .unwrap();
    let statement = verifier.verify(&challenge, &raw).unwrap();
    let reply = decode_active_reply(&statement.payload()).unwrap();
    assert_eq!(reply.head, head);
    assert_eq!(reply.record.id, "alice");
    assert_eq!(reply.record.body, b"doc-v2");

    // Classical sign_active must refuse a paired 1984-byte journal (no silent downgrade).
    let classical_verifier =
        Verifier::new(classical_key.verifying_key().as_bytes(), project).unwrap();
    let v1_challenge = classical_verifier.new_challenge([13; 32]).unwrap();
    assert!(matches!(
        paired.sign_active(
            &Context::new(),
            &head,
            "alice",
            v1_challenge.request(),
            &classical_key
        ),
        Err(Error::Context)
    ));

    // Paired sign_active_paired must refuse a v1 challenge request.
    assert_eq!(
        paired
            .sign_active_paired(&Context::new(), &head, "alice", v1_challenge.request(), &key)
            .unwrap_err()
            .code(),
        "challenge"
    );

    // Wrong hybrid signing key or wrong project digest must refuse as Context.
    let ch2 = verifier.new_challenge([14; 32]).unwrap();
    assert!(matches!(
        paired.sign_active_paired(&Context::new(), &head, "alice", ch2.request(), &other_key),
        Err(Error::Context)
    ));
    let mut wrong_project = ch2.request();
    wrong_project.project_digest = "22".repeat(32);
    assert!(matches!(
        paired.sign_active_paired(&Context::new(), &head, "alice", wrong_project, &key),
        Err(Error::Context)
    ));

    // Classical 32-byte journal must refuse sign_active_paired as Context.
    let classical_path = dir.path().join("classical.sqlite");
    let classical_journal = Journal::open(
        &Context::new(),
        &classical_path,
        classical_key.verifying_key().as_bytes(),
        project,
    )
    .unwrap();
    let c_enroll = sign_change(
        &classical_key,
        project,
        &Head::default(),
        "enroll",
        "alice",
        b"doc-v1",
    )
    .unwrap();
    let c_head = classical_journal
        .apply(&Context::new(), &Head::default(), &c_enroll)
        .unwrap();
    assert!(matches!(
        classical_journal.sign_active_paired(
            &Context::new(),
            &c_head,
            "alice",
            ch2.request(),
            &key
        ),
        Err(Error::Context)
    ));

    // After revocation, sign_active_paired refuses with Revoked at new head and Head at stale head.
    let revoke = sign_change_paired(&key, project, &head, "revoke", "alice", b"").unwrap();
    let revoked_head = paired.apply(&Context::new(), &head, &revoke).unwrap();
    assert_eq!(
        paired
            .sign_active_paired(&Context::new(), &revoked_head, "alice", ch2.request(), &key)
            .unwrap_err()
            .code(),
        "revoked"
    );
    assert_eq!(
        paired
            .sign_active_paired(&Context::new(), &head, "alice", ch2.request(), &key)
            .unwrap_err()
            .code(),
        "head"
    );
}
