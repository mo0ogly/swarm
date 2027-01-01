mod common;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use common::document;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use swarm_enrollment_authority::publication::{
    prepare, Enrollment, Error as PublicationError, Publication, PUBLICATION_PURPOSE,
};
use swarm_enrollment_authority::{encode, sign_enrollment_paired};
use swarm_enrollment_proof::{Error as ProofError, HybridVerifier};
use swarm_enrollment_state::{sign_change_paired, Context, Head, Journal};
use swarm_hybrid_signature::{SigningKey as HybridSigningKey, ED25519_SIGNATURE_BYTES};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResponseWire {
    protocol: String,
    challenge_digest: String,
    payload: String,
    signature: String,
}

fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

fn publication(head: Head) -> Publication {
    let d = document();
    let snapshot = b"{\"agents\":[]}".to_vec();
    Publication {
        schema_version: 1,
        purpose: PUBLICATION_PURPOSE.into(),
        project_digest: d.project_digest.clone(),
        principal: d.principal.clone(),
        session_digest: "e".repeat(64),
        session_verified_at: d.not_before,
        session_expires_at: d.expires_at,
        scope: d.scope.clone(),
        trust_revision: d.trust_revision,
        enrollment: Enrollment {
            id: d.enrollment_id,
            generation: 1,
            head,
            document_digest: hash(&encode(&document()).unwrap()),
        },
        event_id: "event-hybrid-1".into(),
        snapshot_revision: 1,
        snapshot_digest: hash(&snapshot),
        snapshot,
        root_grants: vec!["root-2".into(), "root-1".into()],
        previous_registry_head_digest: String::new(),
    }
}

#[test]
fn hybrid_publication_end_to_end_verifies_valid_pair_and_refuses_degraded_and_revoked() {
    let dir = tempfile::tempdir_in(common::fixture_area::area()).unwrap();
    let project = [11u8; 32];
    let key = HybridSigningKey::from_seeds(&[7; 32], &[19; 32]);
    let doc = document();

    let journal = Journal::open_paired(
        &Context::new(),
        dir.path().join("paired-pub.sqlite"),
        &key.verifying_key().to_bytes(),
        project,
    )
    .unwrap();
    let raw_enroll = sign_enrollment_paired(&key, project, &Head::default(), &doc).unwrap();
    let head = journal
        .apply(&Context::new(), &Head::default(), &raw_enroll)
        .unwrap();

    let p = publication(head.clone());
    let prepared = prepare(&p).unwrap();

    // Wrong project verifier must fail challenge binding immediately.
    let wrong_project_verifier =
        HybridVerifier::new(&key.verifying_key().to_bytes(), [12u8; 32]).unwrap();
    assert_eq!(
        prepared
            .new_challenge_hybrid(&wrong_project_verifier)
            .err()
            .unwrap()
            .code(),
        "binding"
    );

    let verifier = HybridVerifier::new(&key.verifying_key().to_bytes(), project).unwrap();
    let challenge = prepared.new_challenge_hybrid(&verifier).unwrap();
    let raw_response = journal
        .sign_active_paired(
            &Context::new(),
            &head,
            &doc.enrollment_id,
            challenge.request(),
            &key,
        )
        .unwrap();

    // Degraded response with flipped ML-DSA-65 half inside a canonical v2 JSON envelope
    // must refuse with ProofError::Signature without spending the challenge.
    let mut wire: ResponseWire = serde_json::from_slice(&raw_response).unwrap();
    let mut sig = URL_SAFE_NO_PAD.decode(&wire.signature).unwrap();
    sig[ED25519_SIGNATURE_BYTES] ^= 0x01;
    wire.signature = URL_SAFE_NO_PAD.encode(&sig);
    let bad_ml_dsa = serde_json::to_vec(&wire).unwrap();
    assert!(matches!(
        verifier.verify(&challenge, &bad_ml_dsa),
        Err(ProofError::Signature)
    ));

    // Valid mandatory Ed25519 + ML-DSA-65 pair succeeds and decodes the exact document.
    let statement = verifier.verify(&challenge, &raw_response).unwrap();
    assert_eq!(
        prepared.check_active_hybrid(&statement, doc.not_before).unwrap(),
        doc
    );

    // Session window boundaries refuse fail-closed with PublicationError::Session.
    assert!(matches!(
        prepared.check_active_hybrid(&statement, doc.expires_at),
        Err(PublicationError::Session)
    ));

    // Document digest mismatch must reach publication's own hash(&body) != document_digest check
    // (fresh challenge bound to prepared_mismatch so decode_active_hybrid succeeds first).
    let mut mismatched = p.clone();
    mismatched.enrollment.document_digest = "f".repeat(64);
    let prepared_mismatch = prepare(&mismatched).unwrap();
    let ch_mismatch = prepared_mismatch.new_challenge_hybrid(&verifier).unwrap();
    let raw_mismatch = journal
        .sign_active_paired(
            &Context::new(),
            &head,
            &doc.enrollment_id,
            ch_mismatch.request(),
            &key,
        )
        .unwrap();
    let stmt_mismatch = verifier.verify(&ch_mismatch, &raw_mismatch).unwrap();
    assert!(matches!(
        prepared_mismatch.check_active_hybrid(&stmt_mismatch, doc.not_before),
        Err(PublicationError::Binding)
    ));

    // Revoking the paired enrollment prevents any new active hybrid response.
    let revoke = sign_change_paired(&key, project, &head, "revoke", &doc.enrollment_id, b"")
        .unwrap();
    let revoked_head = journal.apply(&Context::new(), &head, &revoke).unwrap();
    let p_revoked = publication(revoked_head.clone());
    let prepared_revoked = prepare(&p_revoked).unwrap();
    let ch_revoked = prepared_revoked.new_challenge_hybrid(&verifier).unwrap();
    assert_eq!(
        journal
            .sign_active_paired(
                &Context::new(),
                &revoked_head,
                &doc.enrollment_id,
                ch_revoked.request(),
                &key
            )
            .unwrap_err()
            .code(),
        "revoked"
    );
}
