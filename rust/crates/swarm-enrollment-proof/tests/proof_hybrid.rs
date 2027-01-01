use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
#[cfg(feature = "test-fixtures")]
use std::io::{self, Cursor, Read};
use std::sync::{Arc, Barrier};
use swarm_enrollment_proof::{
    sign_response, sign_response_hybrid, Error, HybridVerifier, Verifier, HYBRID_DOMAIN, PROTOCOL,
    PROTOCOL_HYBRID,
};
use swarm_hybrid_signature::{
    SigningKey as HybridSigningKey, ED25519_PUBLIC_BYTES, ED25519_SIGNATURE_BYTES,
    ML_DSA_PUBLIC_BYTES, ML_DSA_SIGNATURE_BYTES, PUBLIC_KEY_BYTES, SIGNATURE_BYTES,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResponseWire {
    protocol: String,
    challenge_digest: String,
    payload: String,
    signature: String,
}

fn hybrid_key() -> HybridSigningKey {
    HybridSigningKey::from_seeds(&[7; 32], &[19; 32])
}

fn hybrid_verifier() -> HybridVerifier {
    HybridVerifier::new(&hybrid_key().verifying_key().to_bytes(), [11; 32]).unwrap()
}

fn decode_wire(raw: &[u8]) -> ResponseWire {
    serde_json::from_slice(raw).unwrap()
}

fn encode_wire(wire: &ResponseWire) -> Vec<u8> {
    serde_json::to_vec(wire).unwrap()
}

fn mutate_signature(raw: &[u8], signature: &str) -> Vec<u8> {
    let mut wire = decode_wire(raw);
    wire.signature = signature.to_string();
    encode_wire(&wire)
}

fn decode_sig_bytes(raw: &[u8]) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(decode_wire(raw).signature)
        .unwrap()
}

#[test]
fn hybrid_key_validation_rejects_classical_only_ml_dsa_only_and_malformed_keys() {
    let full = hybrid_key().verifying_key().to_bytes();
    assert_eq!(full.len(), PUBLIC_KEY_BYTES);

    // Classical Ed25519-only (32 bytes) and ML-DSA-65-only (1952 bytes) must refuse.
    for bad in [
        &[][..],
        &full[..ED25519_PUBLIC_BYTES],
        &full[ED25519_PUBLIC_BYTES..],
        &full[..PUBLIC_KEY_BYTES - 1],
        &[0u8; ED25519_PUBLIC_BYTES][..],
        &[0u8; ML_DSA_PUBLIC_BYTES][..],
    ] {
        assert!(matches!(HybridVerifier::new(bad, [11; 32]), Err(Error::Key)));
    }

    // Weak Ed25519 identity point with valid ML-DSA half must refuse.
    let mut weak = full.clone();
    weak[..ED25519_PUBLIC_BYTES].fill(0);
    weak[0] = 1;
    assert!(matches!(
        HybridVerifier::new(&weak, [11; 32]),
        Err(Error::Key)
    ));

    // Oversized key must refuse.
    let mut oversized = full;
    oversized.push(0);
    assert!(matches!(
        HybridVerifier::new(&oversized, [11; 32]),
        Err(Error::Key)
    ));
}

#[test]
fn hybrid_round_trip_owns_data_and_rejects_replay_and_wrong_owner() {
    let a = hybrid_verifier();
    let b = hybrid_verifier();
    let challenge = a.new_challenge([13; 32]).unwrap();
    let req = challenge.request();
    assert_eq!(req.protocol, PROTOCOL_HYBRID);
    assert_eq!(req.project_digest, "0b".repeat(32));
    assert_eq!(req.request_digest, "0d".repeat(32));

    let raw = sign_response_hybrid(&req, b"hybrid-payload\0<>&", &hybrid_key()).unwrap();
    let sig_bytes = decode_sig_bytes(&raw);
    assert_eq!(sig_bytes.len(), SIGNATURE_BYTES);

    // Distinct verifier instance with identical key/project must refuse without spending.
    assert!(matches!(b.verify(&challenge, &raw), Err(Error::Challenge)));

    let statement = a.verify(&challenge, &raw).unwrap();
    let mut copy = statement.payload();
    copy[0] = b'!';
    assert_eq!(statement.payload(), b"hybrid-payload\0<>&");
    let mut req_copy = statement.request();
    req_copy.nonce.clear();
    assert_eq!(statement.request(), challenge.request());

    // Replay must fail with Spent.
    assert!(matches!(a.verify(&challenge, &raw), Err(Error::Spent)));
}

#[test]
fn hybrid_refuses_single_algorithm_bit_flips_and_mismatched_bytes_without_spending() {
    let key = hybrid_key();
    let verifier = hybrid_verifier();
    let challenge = verifier.new_challenge([13; 32]).unwrap();
    let valid_a = sign_response_hybrid(&challenge.request(), b"payload-A", &key).unwrap();
    let valid_b = sign_response_hybrid(&challenge.request(), b"payload-B", &key).unwrap();
    let sig_a = decode_sig_bytes(&valid_a);
    let sig_b = decode_sig_bytes(&valid_b);

    // Positive control: canonical unsigned ResponseWire bytes match exactly what sign_response_hybrid signs.
    let mut unsigned_a = decode_wire(&valid_a);
    unsigned_a.signature.clear();
    let unsigned_a_bytes = encode_wire(&unsigned_a);
    let control_sig = key.sign(HYBRID_DOMAIN, &unsigned_a_bytes).unwrap();
    assert_eq!(control_sig.to_bytes(), sig_a);

    // 1. Classical v1 response must be refused (wrong protocol, no fallback).
    let classical_key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let classical_verifier =
        Verifier::new(classical_key.verifying_key().as_bytes(), [11; 32]).unwrap();
    let classical_challenge = classical_verifier.new_challenge([13; 32]).unwrap();
    let classical_raw =
        sign_response(&classical_challenge.request(), b"payload-A", &classical_key).unwrap();
    assert!(matches!(
        verifier.verify(&challenge, &classical_raw),
        Err(Error::Response)
    ));

    // 2. Ed25519-only 64-byte signature inside a canonical v2 envelope must refuse.
    let ed_only = mutate_signature(
        &valid_a,
        &URL_SAFE_NO_PAD.encode(&sig_a[..ED25519_SIGNATURE_BYTES]),
    );
    assert!(matches!(
        verifier.verify(&challenge, &ed_only),
        Err(Error::Signature)
    ));

    // 3. ML-DSA-65-only 3309-byte signature inside a canonical v2 envelope must refuse.
    let ml_only = mutate_signature(
        &valid_a,
        &URL_SAFE_NO_PAD.encode(&sig_a[ED25519_SIGNATURE_BYTES..]),
    );
    assert_eq!(sig_a[ED25519_SIGNATURE_BYTES..].len(), ML_DSA_SIGNATURE_BYTES);
    assert!(matches!(
        verifier.verify(&challenge, &ml_only),
        Err(Error::Signature)
    ));

    // 4. 1-bit flip in the Ed25519 half (start and end) must refuse even though ML-DSA-65 is valid.
    for idx in [0, ED25519_SIGNATURE_BYTES - 1] {
        let mut flipped = sig_a.clone();
        flipped[idx] ^= 0x01;
        let bad = mutate_signature(&valid_a, &URL_SAFE_NO_PAD.encode(&flipped));
        assert!(matches!(
            verifier.verify(&challenge, &bad),
            Err(Error::Signature)
        ));
    }

    // 5. 1-bit flip in the ML-DSA-65 half (start and end) must refuse even though Ed25519 is valid.
    for idx in [ED25519_SIGNATURE_BYTES, SIGNATURE_BYTES - 1] {
        let mut flipped = sig_a.clone();
        flipped[idx] ^= 0x01;
        let bad = mutate_signature(&valid_a, &URL_SAFE_NO_PAD.encode(&flipped));
        assert!(matches!(
            verifier.verify(&challenge, &bad),
            Err(Error::Signature)
        ));
    }

    // 6. Spliced signature: Ed25519 over payload-A + ML-DSA-65 over payload-B must refuse.
    let mut spliced = Vec::with_capacity(SIGNATURE_BYTES);
    spliced.extend_from_slice(&sig_a[..ED25519_SIGNATURE_BYTES]);
    spliced.extend_from_slice(&sig_b[ED25519_SIGNATURE_BYTES..]);
    let bad_splice_a = mutate_signature(&valid_a, &URL_SAFE_NO_PAD.encode(&spliced));
    let bad_splice_b = mutate_signature(&valid_b, &URL_SAFE_NO_PAD.encode(&spliced));
    assert!(matches!(
        verifier.verify(&challenge, &bad_splice_a),
        Err(Error::Signature)
    ));
    assert!(matches!(
        verifier.verify(&challenge, &bad_splice_b),
        Err(Error::Signature)
    ));

    // 7. Wrong domain separation on exact canonical unsigned bytes must refuse.
    let wrong_domain_sig = key
        .sign(b"swarm-enrollment-statement-v1\0response\0", &unsigned_a_bytes)
        .unwrap();
    let bad_domain = mutate_signature(&valid_a, &URL_SAFE_NO_PAD.encode(wrong_domain_sig.to_bytes()));
    assert!(matches!(
        verifier.verify(&challenge, &bad_domain),
        Err(Error::Signature)
    ));

    // 8. Wrong key and single-half key forgers on exact canonical unsigned bytes must refuse.
    for bad_signer in [
        HybridSigningKey::from_seeds(&[8; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[7; 32], &[20; 32]),
        HybridSigningKey::from_seeds(&[8; 32], &[19; 32]),
    ] {
        let forged_sig = bad_signer.sign(HYBRID_DOMAIN, &unsigned_a_bytes).unwrap();
        let bad_key = mutate_signature(&valid_a, &URL_SAFE_NO_PAD.encode(forged_sig.to_bytes()));
        assert!(matches!(
            verifier.verify(&challenge, &bad_key),
            Err(Error::Signature)
        ));
    }

    // 9. Non-canonical JSON envelopes (whitespace, reordered keys, \uXXXX escapes) must refuse.
    let raw_str = String::from_utf8(valid_a.clone()).unwrap();
    let reordered_value: serde_json::Value = serde_json::from_slice(&valid_a).unwrap();
    let reordered_bytes = serde_json::to_vec(&reordered_value).unwrap();
    assert_ne!(reordered_bytes, valid_a);
    let escaped = raw_str.replacen("swarm-", "\\u0073warm-", 1);
    for non_canonical in [
        format!(" {raw_str}").into_bytes(),
        format!("{raw_str} ").into_bytes(),
        reordered_bytes,
        escaped.into_bytes(),
    ] {
        assert!(matches!(
            verifier.verify(&challenge, &non_canonical),
            Err(Error::Response)
        ));
    }

    // 10. Non-canonical base64url in signature (padding) or payload (trailing bits) must refuse.
    let mut padded_sig = decode_wire(&valid_a).signature;
    padded_sig.push('=');
    let bad_sig_b64 = mutate_signature(&valid_a, &padded_sig);
    assert!(matches!(
        verifier.verify(&challenge, &bad_sig_b64),
        Err(Error::Signature)
    ));
    let mut bad_payload_wire = decode_wire(&valid_a);
    bad_payload_wire.payload = "AB".into(); // non-zero trailing bits in base64url for 1 byte
    let bad_payload_unsigned = encode_wire(&ResponseWire {
        signature: String::new(),
        ..bad_payload_wire.clone()
    });
    bad_payload_wire.signature =
        URL_SAFE_NO_PAD.encode(key.sign(HYBRID_DOMAIN, &bad_payload_unsigned).unwrap().to_bytes());
    assert!(matches!(
        verifier.verify(&challenge, &encode_wire(&bad_payload_wire)),
        Err(Error::Response)
    ));

    // 11. Challenge binding mismatch must refuse without consuming.
    let other_challenge = verifier.new_challenge([13; 32]).unwrap();
    let other_raw = sign_response_hybrid(&other_challenge.request(), b"payload-A", &key).unwrap();
    assert!(matches!(
        verifier.verify(&challenge, &other_raw),
        Err(Error::Binding)
    ));

    // After all degraded/invalid attempts, the challenge is still unspent and accepts the valid pair.
    let statement = verifier.verify(&challenge, &valid_a).unwrap();
    assert_eq!(statement.payload(), b"payload-A");
}

#[test]
fn sign_response_hybrid_rejects_v1_wrong_key_and_bad_nonce() {
    let key = hybrid_key();
    let verifier = hybrid_verifier();
    let challenge = verifier.new_challenge([13; 32]).unwrap();

    let mut bad_proto = challenge.request();
    bad_proto.protocol = PROTOCOL.into();
    assert!(matches!(
        sign_response_hybrid(&bad_proto, b"x", &key),
        Err(Error::Challenge)
    ));

    let other_key = HybridSigningKey::from_seeds(&[9; 32], &[21; 32]);
    assert!(matches!(
        sign_response_hybrid(&challenge.request(), b"x", &other_key),
        Err(Error::Challenge)
    ));

    let mut bad_nonce = challenge.request();
    bad_nonce.nonce = URL_SAFE_NO_PAD.encode([1u8; 31]);
    assert!(matches!(
        sign_response_hybrid(&bad_nonce, b"x", &key),
        Err(Error::Challenge)
    ));

    let mut padded_nonce = challenge.request();
    padded_nonce.nonce.push('=');
    assert!(matches!(
        sign_response_hybrid(&padded_nonce, b"x", &key),
        Err(Error::Challenge)
    ));
}

#[test]
fn hybrid_clones_share_consumption_with_exactly_one_concurrent_success() {
    let verifier = Arc::new(hybrid_verifier());
    let challenge = verifier.new_challenge([13; 32]).unwrap();
    let raw = Arc::new(sign_response_hybrid(&challenge.request(), b"once", &hybrid_key()).unwrap());
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let v = verifier.clone();
        let ch = challenge.clone();
        let r = raw.clone();
        let b = barrier.clone();
        handles.push(std::thread::spawn(move || {
            b.wait();
            v.verify(&ch, &r)
        }));
    }
    let mut ok = 0usize;
    let mut spent = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(stmt) => {
                assert_eq!(stmt.payload(), b"once");
                ok += 1;
            }
            Err(Error::Spent) => spent += 1,
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    assert_eq!(ok, 1);
    assert_eq!(spent, 3);
}

#[cfg(feature = "test-fixtures")]
#[test]
fn hybrid_entropy_failure_returns_no_challenge_and_next_attempt_recovers() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("fixture entropy failed"))
        }
    }
    let verifier = hybrid_verifier();
    assert!(matches!(
        verifier.challenge_with_reader([13; 32], &mut Broken),
        Err(Error::Io(_))
    ));
    assert!(matches!(
        verifier.challenge_with_reader([13; 32], &mut Cursor::new([0; 31])),
        Err(Error::Io(_))
    ));
    let challenge = verifier
        .challenge_with_reader([13; 32], &mut Cursor::new([17; 32]))
        .unwrap();
    let raw = sign_response_hybrid(&challenge.request(), b"recover", &hybrid_key()).unwrap();
    assert_eq!(verifier.verify(&challenge, &raw).unwrap().payload(), b"recover");
}
