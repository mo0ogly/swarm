//! Pure wire codec of the `current` module: the closed
//! `swarm-enrollment-change-v2` frame, its canonical Go-JSON encoding, the
//! two SHA3-512 domains and the single hybrid dual-signature call, plus
//! the internal test battery. No IO, no storage, no policy, no freshness.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_512};
use swarm_hybrid_signature::{Signature as HybridSignature, SigningKey as HybridSigningKey};

use super::{hex_lower, is_lower_hex, Authority, Error, Head, PROTOCOL, VerifiedProposal};

/// Hybrid signature domain: the primitive receives exactly this prefix
/// followed by the canonical empty-signature frame bytes, concatenated
/// once by the primitive itself. The bytes are
/// `swarm-enrollment-change-v2` NUL `change` NUL; the NULs are Rust
/// escapes, never literal backslash bytes.
const SIGN_DOMAIN: &[u8] = b"swarm-enrollment-change-v2\0change\0";

/// SHA3-512 domain prefix of the predicted event digest:
/// `SHA3-512(b"swarm-enrollment-event-v2\0" || exact canonical signed
/// frame bytes)`, rendered as 128 lowercase hex digits. Hash equality is a
/// value match only; it never proves authorship and never grants a right.
const EVENT_DIGEST_DOMAIN: &[u8] = b"swarm-enrollment-event-v2\0";

/// The closed frame: exact member set, exact member order, nothing else.
///
/// `deny_unknown_fields` refuses unknown members at parse time; serde's
/// derived implementation refuses duplicate members; member order,
/// whitespace and alternate spellings are refused by the canonical
/// re-encode byte comparison. The declaration order below is the canonical
/// wire order and must never change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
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

impl Frame {
    /// Protocol and field validation in the fixed documented order; the
    /// first failure is the only error. Pure; no IO.
    fn validate_fields(&self) -> Result<(), Error> {
        if self.protocol != PROTOCOL {
            return Err(Error::Context);
        }
        if !is_lower_hex(&self.authority_key_id, 128) {
            return Err(Error::Context);
        }
        if !is_lower_hex(&self.project_digest, 64) {
            return Err(Error::Context);
        }
        if self.sequence <= 0 {
            return Err(Error::Context);
        }
        let previous_shape_ok = if self.sequence == 1 {
            self.previous.is_empty()
        } else {
            is_lower_hex(&self.previous, 128)
        };
        if !previous_shape_ok {
            return Err(Error::Context);
        }
        if self.operation != "enroll" && self.operation != "revoke" {
            return Err(Error::Context);
        }
        if self.operation == "revoke" && !self.body.is_empty() {
            return Err(Error::Context);
        }
        // v1 identifier rule, preserved verbatim in meaning: non-empty
        // after trimming and free of control characters.
        if self.id.trim().is_empty() || self.id.chars().any(char::is_control) {
            return Err(Error::Context);
        }
        Ok(())
    }
}

/// Decode one canonical unpadded base64url text.
///
/// The existing strict engine refuses padding, foreign alphabet bytes and
/// non-zero trailing bits with its typed cause, retained as
/// [`Error::Base64`]. A string that decodes but does not re-encode to
/// itself is refused as [`Error::NonCanonical`]. Pure; the decoded output
/// is proportional to the already-supplied text (the whole input JSON is
/// allocated by contract); no hidden limit is added to the variable body.
fn decode_canonical_base64(value: &str) -> Result<Vec<u8>, Error> {
    let decoded = URL_SAFE_NO_PAD.decode(value).map_err(Error::Base64)?;
    if URL_SAFE_NO_PAD.encode(&decoded) != value {
        return Err(Error::NonCanonical);
    }
    Ok(decoded)
}

/// Decode a signature into its fixed protocol-sized buffer, without allocating
/// storage proportional to untrusted signature text. Preserve strict base64
/// syntax and capacity causes; shorter representations retain the primitive's
/// malformed-signature error. No IO or policy limit is introduced.
fn decode_signature(value: &str) -> Result<HybridSignature, Error> {
    let mut bytes = [0u8; swarm_hybrid_signature::SIGNATURE_BYTES];
    let length = URL_SAFE_NO_PAD.decode_slice(value, &mut bytes).map_err(|cause| {
        match cause {
            base64::DecodeSliceError::DecodeError(inner) => Error::Base64(inner),
            other => Error::SignatureCapacity(other),
        }
    })?;
    if URL_SAFE_NO_PAD.encode(&bytes[..length]) != value {
        return Err(Error::NonCanonical);
    }
    HybridSignature::from_bytes(&bytes[..length]).map_err(Error::Crypto)
}

/// Predicted event digest: SHA3-512 over the event domain followed by the
/// exact canonical signed frame bytes, as 128 lowercase hex digits.
fn event_digest_hex(raw: &[u8]) -> String {
    let mut hasher = Sha3_512::new();
    hasher.update(EVENT_DIGEST_DOMAIN);
    hasher.update(raw);
    hex_lower(&hasher.finalize())
}

/// Sign one protocol-limited v2 enrollment change proposal.
///
/// Purpose: produce the canonical signed frame bytes for exactly one
/// enrollment change. This is not a general signing endpoint: the raw
/// hybrid signing key is supplied already owned by the caller, the guarded
/// signer type itself is untouched, and the only message ever signed is
/// the fixed domain followed by the canonical empty-signature copy of the
/// protocol frame.
///
/// Input: `key`, the already-owned hybrid signing key; `authority`, the
/// expected authority; `project`, the independent opaque 32-byte project
/// digest; `base`, the independent base head; `operation`, `enroll` or
/// `revoke`; `id`, the v1-rule identifier; `body`, the payload bytes
/// (empty for a revocation).
///
/// Preconditions: the key's FULL public bytes must equal the expected
/// authority pin bytes, checked first and in full before anything is
/// signed; the base must be extendable (its sequence plus one must not
/// overflow).
///
/// Output: the canonical signed frame bytes (Go-JSON encoding, exact
/// member order, unpadded base64url signature of exactly
/// `SIGNATURE_BYTES` bytes). Errors, first failure only:
/// [`Error::AuthorityMismatch`] on the key/pin mismatch, [`Error::Head`]
/// on base extension overflow, [`Error::Context`] for any field violation
/// (unknown operation, empty or control-character identifier, non-empty
/// revocation body), [`Error::Json`] on the pure canonical encoding,
/// [`Error::Crypto`] if the hybrid primitive fails to sign. The ML-DSA
/// half is deterministic, so repeated calls with the same inputs produce
/// the same bytes. No IO, no clock, no randomness, no storage; a signature
/// or hash never grants a right.
pub fn sign_change(
    key: &HybridSigningKey,
    authority: &Authority,
    project: [u8; 32],
    base: &Head,
    operation: &str,
    id: &str,
    body: &[u8],
) -> Result<Vec<u8>, Error> {
    // Full-byte binding between the raw key and the expected pin, before
    // any signing happens.
    if key.verifying_key().to_bytes() != authority.public_bytes() {
        return Err(Error::AuthorityMismatch);
    }
    let sequence = match base.sequence().checked_add(1) {
        Some(sequence) => sequence,
        None => return Err(Error::Head),
    };
    let frame = Frame {
        protocol: PROTOCOL.to_string(),
        authority_key_id: authority.key_id().to_string(),
        project_digest: hex_lower(&project),
        sequence,
        previous: base.digest().to_string(),
        operation: operation.to_string(),
        id: id.to_string(),
        body: URL_SAFE_NO_PAD.encode(body),
        signature: String::new(),
    };
    frame.validate_fields()?;
    // Message: the canonical whole frame copy with the signature empty.
    // The primitive itself concatenates domain and message exactly once;
    // this code never pre-concatenates a second prefix.
    let message = swarm_wire_json::encode(&frame).map_err(Error::Json)?;
    let signature = key.sign(SIGN_DOMAIN, &message).map_err(Error::Crypto)?;
    let signed = Frame {
        signature: URL_SAFE_NO_PAD.encode(signature.to_bytes()),
        ..frame
    };
    swarm_wire_json::encode(&signed).map_err(Error::Json)
}

/// Verify one v2 enrollment change proposal against an independent base.
///
/// Purpose: the pure acceptance check of the codec. Nothing is committed,
/// recorded or observed; success yields a [`VerifiedProposal`] whose next
/// head is PREDICTED only.
///
/// Input: `raw`, the candidate frame bytes; `authority`, the expected
/// authority; `project`, the independent expected 32-byte project digest;
/// `base`, the independent base head (already shape-validated by the
/// [`Head`] type).
///
/// Refusal order, first failure only:
/// 1. typed JSON decode ([`Error::Json`], typed serde cause);
/// 2. canonical re-encode byte-for-byte equality ([`Error::NonCanonical`],
///    no cause), rejecting member order, whitespace and alternate
///    spellings (serde already refused duplicates and unknown members);
/// 3. protocol and field context ([`Error::Context`]) in the fixed order:
///    protocol label (v1 refused here), authority-key-id format,
///    project-digest format, sequence positivity, previous-head shape,
///    operation, revocation-empty-body and v1 identifier rule; after all
///    field shapes pass, authority-key-id equality with the expected
///    authority, then project-digest equality with the expected project;
/// 4. body and signature encodings ([`Error::Base64`] with the typed
///    strict-decoder cause, [`Error::SignatureCapacity`] with the fixed-buffer
///    decoder cause for an oversized signature, [`Error::NonCanonical`] for
///    a decodable but non-canonical spelling, [`Error::Crypto`] with the hybrid
///    malformed cause for a shorter signature);
/// 5. exactly one dual Ed25519 + ML-DSA-65 verification
///    ([`Error::Crypto`], typed hybrid cause) over the fixed domain and
///    the canonical empty-signature copy of the frame; the chain is never
///    compared before this step;
/// 6. chain against the base ([`Error::Head`], no cause): the base plus
///    one must not overflow and the frame sequence and previous digest
///    must match it. A structure-valid frame whose signed fields were
///    mutated therefore refuses as crypto, and a correctly signed frame
///    for a different valid base refuses as head.
///
/// Output: the verified proposal retaining the exact canonical signed
/// bytes and all frame values. Errors: as above. No IO, no callbacks, no
/// clock; no freshness, permission or admission is decided here.
pub fn verify_change(
    raw: &[u8],
    authority: &Authority,
    project: [u8; 32],
    base: &Head,
) -> Result<VerifiedProposal, Error> {
    let frame: Frame = swarm_wire_json::decode(raw).map_err(Error::Json)?;
    let canonical = swarm_wire_json::encode(&frame).map_err(Error::Json)?;
    if canonical.as_slice() != raw {
        return Err(Error::NonCanonical);
    }
    frame.validate_fields()?;
    if frame.authority_key_id != authority.key_id() {
        return Err(Error::Context);
    }
    if frame.project_digest != hex_lower(&project) {
        return Err(Error::Context);
    }
    let body = decode_canonical_base64(&frame.body)?;
    let signature = decode_signature(&frame.signature)?;
    let mut message_frame = frame.clone();
    message_frame.signature = String::new();
    let message = swarm_wire_json::encode(&message_frame).map_err(Error::Json)?;
    authority
        .verifying_key
        .verify(SIGN_DOMAIN, &message, &signature)
        .map_err(Error::Crypto)?;
    let expected_sequence = match base.sequence().checked_add(1) {
        Some(sequence) => sequence,
        None => return Err(Error::Head),
    };
    if frame.sequence != expected_sequence || frame.previous != base.digest() {
        return Err(Error::Head);
    }
    let event_digest = event_digest_hex(raw);
    Ok(VerifiedProposal {
        raw: raw.to_vec(),
        authority_key_id: frame.authority_key_id,
        project_digest: frame.project_digest,
        sequence: frame.sequence,
        previous: frame.previous,
        operation: frame.operation,
        id: frame.id,
        body,
        event_digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as StdError;
    use swarm_enrollment_config::AuthorityPin;

    const ED25519_SEED_A: [u8; 32] = [0x31; 32];
    const ML_DSA_SEED_A: [u8; 32] = [0x5a; 32];
    const ED25519_SEED_B: [u8; 32] = [0x41; 32];
    const ML_DSA_SEED_B: [u8; 32] = [0x6b; 32];
    const PROJECT_A: [u8; 32] = [0xa7; 32];
    const PROJECT_B: [u8; 32] = [0x3c; 32];
    // Independently pinned copy of the signature domain; never derived
    // from the production constant.
    const SIGN_DOMAIN_LITERAL: &[u8] = b"swarm-enrollment-change-v2\0change\0";

    fn key_a() -> HybridSigningKey {
        HybridSigningKey::from_seeds(&ED25519_SEED_A, &ML_DSA_SEED_A)
    }

    fn key_b() -> HybridSigningKey {
        HybridSigningKey::from_seeds(&ED25519_SEED_B, &ML_DSA_SEED_B)
    }

    /// Pin parsed through the public reexport, from the key's real public
    /// bytes. Synthetic deterministic seeds only; no entropy, no IO.
    fn pin_for(key: &HybridSigningKey) -> AuthorityPin {
        let text = URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes());
        AuthorityPin::parse(&text).expect("fixture pin parses")
    }

    fn authority_a() -> Authority {
        Authority::new(&pin_for(&key_a())).expect("authority A builds")
    }

    fn authority_b() -> Authority {
        Authority::new(&pin_for(&key_b())).expect("authority B builds")
    }

    fn valid_enroll_raw(authority: &Authority) -> Vec<u8> {
        sign_change(
            &key_a(),
            authority,
            PROJECT_A,
            &Head::genesis(),
            "enroll",
            "device-1",
            b"payload-bytes",
        )
        .expect("control proposal signs")
    }

    fn assert_control_verifies(raw: &[u8], authority: &Authority) -> VerifiedProposal {
        verify_change(raw, authority, PROJECT_A, &Head::genesis())
            .expect("control proposal verifies")
    }

    /// String surgery on the canonical frame text: replace the first exact
    /// occurrence and keep every other byte, so the result stays a
    /// canonical spelling of its own (possibly forged) content.
    fn replace_first(raw: &[u8], old: &str, new: &str) -> Vec<u8> {
        let text = std::str::from_utf8(raw).expect("canonical frame is utf-8");
        assert!(text.contains(old), "fixture substring must be present");
        text.replacen(old, new, 1).into_bytes()
    }

    /// A valid 128-hex digest different from every fixture head digest.
    fn other_digest() -> String {
        let mut hasher = Sha3_512::new();
        hasher.update(b"another independent valid head digest");
        hex_lower(&hasher.finalize())
    }

    #[test]
    fn full_roundtrip_exact_bytes_and_independent_domain_recalculation() {
        let key = key_a();
        let authority =
            Authority::new(&pin_for(&key)).expect("authority builds from the fixture pin");
        let base = Head::genesis();
        let raw = sign_change(
            &key,
            &authority,
            PROJECT_A,
            &base,
            "enroll",
            "device-1",
            b"payload-bytes",
        )
        .expect("control proposal signs");
        // Synthetic fixture vector only: this print establishes no public
        // classification for real enrollment frame contents.
        // No seed, no key byte and no pin text is ever printed.
        println!("source vector: {}", String::from_utf8_lossy(&raw));

        let proposal = verify_change(&raw, &authority, PROJECT_A, &base)
            .expect("control proposal verifies");
        assert_eq!(proposal.raw(), raw.as_slice(), "retained bytes are exact");
        assert_eq!(proposal.sequence(), 1);
        assert_eq!(proposal.previous(), "");
        assert_eq!(proposal.authority_key_id(), authority.key_id());
        assert_eq!(proposal.project_digest().len(), 64);
        assert_eq!(proposal.project_digest(), hex_lower(&PROJECT_A));
        assert_eq!(proposal.operation(), "enroll");
        assert_eq!(proposal.id(), "device-1");
        assert_eq!(proposal.body(), b"payload-bytes".as_slice());
        assert_eq!(
            proposal.next_head(),
            Head::new(1, proposal.event_digest()).expect("predicted head shape")
        );

        // Exact signature bytes, both halves, recomputed independently:
        // the hybrid primitive is deterministic for fixed inputs.
        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");
        let mut message_frame = frame.clone();
        message_frame.signature = String::new();
        let message =
            swarm_wire_json::encode(&message_frame).expect("canonical message encodes");
        let expected = key.sign(SIGN_DOMAIN, &message).expect("deterministic re-sign");
        let signature_bytes =
            URL_SAFE_NO_PAD.decode(&frame.signature).expect("signature decodes");
        assert_eq!(signature_bytes.len(), swarm_hybrid_signature::SIGNATURE_BYTES);
        let parsed =
            HybridSignature::from_bytes(&signature_bytes).expect("hybrid shape");
        assert_eq!(parsed.ed25519(), expected.ed25519(), "ed25519 half exact");
        assert_eq!(parsed.ml_dsa(), expected.ml_dsa(), "ml-dsa-65 half exact");

        // Independent SHA3 recalculation of the key domain.
        let mut key_hasher = Sha3_512::new();
        key_hasher.update(b"swarm-enrollment-key-v2\0");
        key_hasher.update(key.verifying_key().to_bytes());
        let key_id_recomputed = hex_lower(&key_hasher.finalize());
        assert_eq!(key_id_recomputed, authority.key_id());
        assert_eq!(key_id_recomputed, frame.authority_key_id);

        // Independent SHA3 recalculation of the event domain over the
        // exact canonical signed bytes.
        let mut event_hasher = Sha3_512::new();
        event_hasher.update(b"swarm-enrollment-event-v2\0");
        event_hasher.update(&raw);
        assert_eq!(
            hex_lower(&event_hasher.finalize()),
            proposal.event_digest()
        );
    }

    #[test]
    fn signature_half_tampering_absent_and_truncated_refusals_recover() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);

        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");
        let signature_text = frame.signature.clone();
        let decoded = URL_SAFE_NO_PAD
            .decode(&signature_text)
            .expect("control signature decodes");

        // One flipped byte inside the Ed25519 half: dual crypto refusal.
        let mut classical = decoded.clone();
        classical[3] ^= 0x40;
        let classical_tampered =
            replace_first(&raw, &signature_text, &URL_SAFE_NO_PAD.encode(&classical));
        assert!(matches!(
            verify_change(&classical_tampered, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));

        // One flipped byte inside the ML-DSA-65 half: dual crypto refusal.
        let mut post_quantum = decoded.clone();
        post_quantum[64 + 128] ^= 0x01;
        let post_quantum_tampered =
            replace_first(&raw, &signature_text, &URL_SAFE_NO_PAD.encode(&post_quantum));
        assert!(matches!(
            verify_change(&post_quantum_tampered, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));

        // Absent signature: the empty string decodes but has no hybrid
        // shape, refused with the typed malformed cause.
        let absent = replace_first(&raw, &signature_text, "");
        assert!(matches!(
            verify_change(&absent, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));

        // Truncated signature: one hundred decoded bytes.
        let truncated = replace_first(
            &raw,
            &signature_text,
            &URL_SAFE_NO_PAD.encode(&decoded[..100]),
        );
        assert!(matches!(
            verify_change(&truncated, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));

        // Recovery: the pristine control still parses and verifies.
        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn wrong_pin_project_and_protocol_refusals_recover() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);

        // A different, equally valid pin is refused on the key-id binding
        // before any cryptographic work.
        let other = authority_b();
        assert!(matches!(
            verify_change(&raw, &other, PROJECT_A, &Head::genesis()),
            Err(Error::Context)
        ));

        // If the frame forges the other authority's key id, the binding
        // passes and the dual signature itself refuses; against the true
        // authority the binding still refuses.
        let forged = replace_first(&raw, authority.key_id(), other.key_id());
        assert!(matches!(
            verify_change(&forged, &other, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));
        assert!(matches!(
            verify_change(&forged, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Context)
        ));

        // Wrong project digest.
        assert!(matches!(
            verify_change(&raw, &authority, PROJECT_B, &Head::genesis()),
            Err(Error::Context)
        ));

        // Wrong protocol label: v1 is refused as context, after
        // canonicality and before any cryptographic work.
        let v1 = replace_first(&raw, PROTOCOL, "swarm-enrollment-change-v1");
        assert!(matches!(
            verify_change(&v1, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Context)
        ));

        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn json_canonicality_refusals_recover() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);

        // Duplicate member (same value, appended last): serde's derived
        // implementation refuses it at parse time with a typed cause.
        let mut duplicated = String::from_utf8(raw.clone()).expect("canonical frame is utf-8");
        duplicated.pop();
        duplicated.push_str(",\"id\":\"device-1\"}");
        assert!(matches!(
            verify_change(duplicated.as_bytes(), &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Json(_))
        ));

        // Unknown member: deny_unknown_fields, typed serde cause.
        let mut unknown = String::from_utf8(raw.clone()).expect("canonical frame is utf-8");
        unknown.pop();
        unknown.push_str(",\"extra\":1}");
        assert!(matches!(
            verify_change(unknown.as_bytes(), &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Json(_))
        ));

        // Member order: alphabetical order parses but is not canonical.
        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");
        let reordered = serde_json::json!({
            "authority_key_id": frame.authority_key_id,
            "body": frame.body,
            "id": frame.id,
            "operation": frame.operation,
            "previous": frame.previous,
            "project_digest": frame.project_digest,
            "protocol": frame.protocol,
            "sequence": frame.sequence,
            "signature": frame.signature,
        })
        .to_string();
        assert!(matches!(
            verify_change(reordered.as_bytes(), &authority, PROJECT_A, &Head::genesis()),
            Err(Error::NonCanonical)
        ));

        // Whitespace is not canonical.
        let spaced = {
            let text = String::from_utf8(raw.clone()).expect("canonical frame is utf-8");
            format!("{{ {}", &text[1..])
        };
        assert!(matches!(
            verify_change(spaced.as_bytes(), &authority, PROJECT_A, &Head::genesis()),
            Err(Error::NonCanonical)
        ));

        // Positive control: signing a '<' emits the canonical escape and
        // verifies.
        let escaped = sign_change(
            &key_a(),
            &authority,
            PROJECT_A,
            &Head::genesis(),
            "enroll",
            "a<b",
            b"payload-bytes",
        )
        .expect("escaped identifier signs");
        assert!(String::from_utf8_lossy(&escaped).contains("\\u003c"));
        verify_change(&escaped, &authority, PROJECT_A, &Head::genesis())
            .expect("canonical html escape verifies");


        // HTML spelling: a literal '<' in the identifier must be spelled
        // with the Go escape on this wire; the literal form is non-canonical
        // and is refused before any cryptographic work.
        let literal = replace_first(&escaped, "a\\u003cb", "a<b");
        assert!(matches!(
            verify_change(&literal, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::NonCanonical)
        ));

        verify_change(&escaped, &authority, PROJECT_A, &Head::genesis())
            .expect("canonical HTML recovery after literal refusal");

        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn base64_engine_strictness_refusals_recover() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);

        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");
        let body_text = frame.body.clone();
        let signature_text = frame.signature.clone();

        // Padding: the strict unpadded engine refuses it outright.
        let padded = replace_first(&raw, &body_text, &format!("{body_text}=="));
        assert!(matches!(
            verify_change(&padded, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Base64(_))
        ));

        // Foreign alphabet byte: '+' belongs to no URL-safe alphabet here.
        let foreign = replace_first(&raw, &body_text, "+GF5bG9hZC1ieXRlcw");
        assert!(matches!(
            verify_change(&foreign, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Base64(_))
        ));

        // Non-zero trailing bits in the final two characters: refused by
        // the strict engine itself with its typed cause.
        let bad_tail = replace_first(&raw, &body_text, "cGF5bG9hZC1ieXRlcx");
        assert!(matches!(
            verify_change(&bad_tail, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Base64(_))
        ));

        // A one-character body has no valid base64 length.
        let short = replace_first(&raw, &body_text, "c");
        assert!(matches!(
            verify_change(&short, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Base64(_))
        ));

        // An interior-symbol mutation stays canonical (it decodes and
        // re-encodes to itself), so it is a signature refusal, never a
        // canonicality refusal.
        let interior = replace_first(&raw, &body_text, "cGG5bG9hZC1ieXRlcw");
        assert!(matches!(
            verify_change(&interior, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Crypto(_))
        ));

        // The same strictness applies to the signature text.
        let padded_signature =
            replace_first(&raw, &signature_text, &format!("{signature_text}=="));
        assert!(matches!(
            verify_change(&padded_signature, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Base64(_))
        ));

        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn head_shape_and_overflow_refusals() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        let proposal = assert_control_verifies(&raw, &authority);
        let digest128 = proposal.event_digest().to_string();
        assert_eq!(digest128.len(), 128);

        // Control heads: genesis and one positive link.
        assert_eq!(Head::genesis().sequence(), 0);
        assert_eq!(Head::genesis().digest(), "");
        Head::new(1, &digest128).expect("positive head with a full digest");

        // Zero with a non-empty digest is refused.
        assert!(matches!(Head::new(0, &digest128), Err(Error::Head)));
        assert!(matches!(Head::new(0, "ab"), Err(Error::Head)));
        // Positive with a wrong-length digest is refused.
        assert!(matches!(Head::new(3, "abc"), Err(Error::Head)));
        // Positive with an uppercase digest is refused.
        assert!(matches!(
            Head::new(3, &digest128.to_uppercase()),
            Err(Error::Head)
        ));
        // Negative sequences are refused whatever the digest.
        assert!(matches!(Head::new(-1, ""), Err(Error::Head)));
        assert!(matches!(Head::new(-2, &digest128), Err(Error::Head)));

        // Overflow: the boundary head is representable but cannot be
        // extended; signing and verifying both refuse as head.
        let boundary = Head::new(i64::MAX, &digest128).expect("boundary head is representable");
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &boundary,
                "enroll",
                "device-1",
                b"x"
            ),
            Err(Error::Head)
        ));
        assert!(matches!(
            verify_change(&raw, &authority, PROJECT_A, &boundary),
            Err(Error::Head)
        ));

        // Recovery: the pristine control still verifies on its true base.
        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn operation_id_and_revoke_body_invariants_recover() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);

        // Unknown operation refuses at signing and at verification.
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &Head::genesis(),
                "rotate",
                "device-1",
                b""
            ),
            Err(Error::Context)
        ));
        let rotated = replace_first(
            &raw,
            "\"operation\":\"enroll\"",
            "\"operation\":\"rotate\"",
        );
        assert!(matches!(
            verify_change(&rotated, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Context)
        ));

        // A revocation must carry an empty body: refusal when signing, and
        // refusal when the mutation reaches verification.
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &Head::genesis(),
                "revoke",
                "device-1",
                b"x"
            ),
            Err(Error::Context)
        ));
        let revoke_raw = sign_change(
            &key_a(),
            &authority,
            PROJECT_A,
            &Head::genesis(),
            "revoke",
            "device-1",
            b"",
        )
        .expect("empty-body revocation signs");
        verify_change(&revoke_raw, &authority, PROJECT_A, &Head::genesis())
            .expect("empty-body revocation verifies");
        let revoked_with_body = replace_first(&revoke_raw, "\"body\":\"\"", "\"body\":\"cGF5\"");
        assert!(matches!(
            verify_change(&revoked_with_body, &authority, PROJECT_A, &Head::genesis()),
            Err(Error::Context)
        ));

        // The v1 identifier rule is preserved: empty, whitespace-only and
        // control-character identifiers refuse; a trimmed-non-empty
        // identifier with surrounding spaces stays valid.
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &Head::genesis(),
                "enroll",
                "",
                b"payload-bytes"
            ),
            Err(Error::Context)
        ));
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &Head::genesis(),
                "enroll",
                "   ",
                b""
            ),
            Err(Error::Context)
        ));
        assert!(matches!(
            sign_change(
                &key_a(),
                &authority,
                PROJECT_A,
                &Head::genesis(),
                "enroll",
                "a\u{7}b",
                b""
            ),
            Err(Error::Context)
        ));
        let padded_id = sign_change(
            &key_a(),
            &authority,
            PROJECT_A,
            &Head::genesis(),
            "enroll",
            " device-1 ",
            b"",
        )
        .expect("v1 rule keeps trimmed-non-empty identifiers");
        verify_change(&padded_id, &authority, PROJECT_A, &Head::genesis())
            .expect("padded identifier verifies");

        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn sequence_mutation_is_crypto_and_stale_base_is_head() {
        let authority = authority_a();
        let genesis = Head::genesis();
        let raw1 = valid_enroll_raw(&authority);
        let proposal1 = verify_change(&raw1, &authority, PROJECT_A, &genesis)
            .expect("first link verifies");
        let head1 = proposal1.next_head();

        // A second, correctly signed link on the predicted head verifies.
        let raw2 = sign_change(
            &key_a(),
            &authority,
            PROJECT_A,
            &head1,
            "enroll",
            "device-2",
            b"second",
        )
        .expect("second link signs");
        let proposal2 = verify_change(&raw2, &authority, PROJECT_A, &head1)
            .expect("second link verifies");
        assert_eq!(proposal2.sequence(), 2);
        assert_eq!(proposal2.previous(), head1.digest());

        // Structure-valid sequence mutation without re-signing: the dual
        // signature refuses, whatever base is offered. Mutating signed
        // fields cannot target the chain before crypto passes.
        let bumped = replace_first(&raw2, "\"sequence\":2", "\"sequence\":3");
        assert!(matches!(
            verify_change(&bumped, &authority, PROJECT_A, &head1),
            Err(Error::Crypto(_))
        ));
        assert!(matches!(
            verify_change(&bumped, &authority, PROJECT_A, &genesis),
            Err(Error::Crypto(_))
        ));

        // Stale but correctly signed frame on another valid base: the
        // chain comparison refuses as head after the signature has passed.
        let other = Head::new(1, &other_digest()).expect("other base head");
        assert!(matches!(
            verify_change(&raw2, &authority, PROJECT_A, &other),
            Err(Error::Head)
        ));
        assert!(matches!(
            verify_change(&raw2, &authority, PROJECT_A, &genesis),
            Err(Error::Head)
        ));

        // Recovery: both links verify against their true bases.
        verify_change(&raw1, &authority, PROJECT_A, &genesis).expect("first link recovers");
        verify_change(&raw2, &authority, PROJECT_A, &head1).expect("second link recovers");
    }

    #[test]
    fn wrapper_diagnostics_are_fixed_and_typed_causes_downcast() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);
        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");

        // Unknown member: typed serde cause, fixed wrapper labels.
        let mut unknown = String::from_utf8(raw.clone()).expect("canonical frame is utf-8");
        unknown.pop();
        unknown.push_str(",\"extra\":1}");
        let err = verify_change(unknown.as_bytes(), &authority, PROJECT_A, &Head::genesis())
            .err()
            .expect("unknown member refuses");
        assert_eq!(err.code(), "enrollment-current-json");
        assert!(!err.to_string().contains("extra"), "wrapper Display carries no input");
        assert!(!format!("{err:?}").contains("extra"), "wrapper Debug carries no input");
        err.source()
            .expect("typed cause retained")
            .downcast_ref::<serde_json::Error>()
            .expect("serde cause downcasts");

        // The serde cause may quote input values; the wrapper must not.
        let typed = replace_first(&raw, "\"sequence\":1", "\"sequence\":\"one\"");
        let err = verify_change(&typed, &authority, PROJECT_A, &Head::genesis())
            .err()
            .expect("wrong sequence type refuses");
        assert_eq!(err.code(), "enrollment-current-json");
        let cause = err
            .source()
            .expect("typed cause retained")
            .downcast_ref::<serde_json::Error>()
            .expect("serde cause downcasts");
        assert!(
            cause.to_string().contains("one"),
            "underlying causes may retain input for authorized inspection"
        );
        assert!(!err.to_string().contains("one"), "wrapper Display mirrors no cause text");
        assert!(!format!("{err:?}").contains("one"), "wrapper Debug mirrors no cause text");

        // Base64 cause downcasts.
        let padded = replace_first(&raw, &frame.body, &format!("{}==", frame.body));
        let err = verify_change(&padded, &authority, PROJECT_A, &Head::genesis())
            .err()
            .expect("padded body refuses");
        assert_eq!(err.code(), "enrollment-current-base64");
        err.source()
            .expect("typed cause retained")
            .downcast_ref::<base64::DecodeError>()
            .expect("base64 cause downcasts");

        // Hybrid cause downcasts; the wrapper carries no signature text.
        let mut corrupted =
            URL_SAFE_NO_PAD.decode(&frame.signature).expect("signature decodes");
        corrupted[0] ^= 0x01;
        let tampered = replace_first(&raw, &frame.signature, &URL_SAFE_NO_PAD.encode(&corrupted));
        let err = verify_change(&tampered, &authority, PROJECT_A, &Head::genesis())
            .err()
            .expect("tampered signature refuses");
        assert_eq!(err.code(), "enrollment-current-signature");
        assert!(
            !err.to_string().contains(&frame.signature[..16]),
            "wrapper Display carries no signature text"
        );
        let cause = err
            .source()
            .expect("typed cause retained")
            .downcast_ref::<swarm_hybrid_signature::Error>()
            .expect("hybrid cause downcasts");
        assert_eq!(cause.code(), "hybrid-signature-invalid");

        // No-cause invariants keep fixed codes and no source.
        let literal = replace_first(&raw, "\"device-1\"", "\"a<b\"");
        let err = verify_change(&literal, &authority, PROJECT_A, &Head::genesis())
            .err()
            .expect("literal html spelling refuses");
        assert_eq!(err.code(), "enrollment-current-noncanonical");
        assert!(err.source().is_none(), "canonicality carries no cause");

        let err = verify_change(&raw, &authority, PROJECT_B, &Head::genesis())
            .err()
            .expect("wrong project refuses");
        assert_eq!(err.code(), "enrollment-current-context");
        assert!(err.source().is_none(), "context carries no cause");

        let other = Head::new(1, &other_digest()).expect("other base head");
        let err = verify_change(&raw, &authority, PROJECT_A, &other)
            .err()
            .expect("stale base refuses");
        assert_eq!(err.code(), "enrollment-current-head");
        assert!(err.source().is_none(), "head refusal carries no cause");

        assert_control_verifies(&raw, &authority);
    }

    #[test]
    fn external_primitive_verifies_single_domain_prefix() {
        let key = key_a();
        let authority = Authority::new(&pin_for(&key)).expect("authority builds");
        let raw = sign_change(
            &key,
            &authority,
            PROJECT_A,
            &Head::genesis(),
            "enroll",
            "device-1",
            b"payload-bytes",
        )
        .expect("control proposal signs");
        verify_change(&raw, &authority, PROJECT_A, &Head::genesis())
            .expect("wrapper control verifies");

        // The production domain equals the independently pinned literal.
        assert_eq!(SIGN_DOMAIN, SIGN_DOMAIN_LITERAL);

        // Independent reconstruction of the signed message: the canonical
        // signed frame with the signature member emptied by string surgery
        // only, then cross-checked against the canonical encoder.
        let frame: Frame = swarm_wire_json::decode(&raw).expect("control frame parses");
        let message = replace_first(&raw, &frame.signature, "");
        let mut expected_frame = frame.clone();
        expected_frame.signature = String::new();
        assert_eq!(
            swarm_wire_json::encode(&expected_frame).expect("canonical empty-signature copy"),
            message,
            "the emptied copy is exactly the canonical message"
        );

        // External primitive verification, not the wrapper on both sides:
        // exactly one domain prefix was signed.
        let signature = HybridSignature::from_bytes(
            &URL_SAFE_NO_PAD.decode(&frame.signature).expect("signature decodes"),
        )
        .expect("hybrid shape");
        let verifying_key = key.verifying_key();
        verifying_key
            .verify(SIGN_DOMAIN_LITERAL, &message, &signature)
            .expect("external primitive verifies the single-prefixed message");
        let doubled = [SIGN_DOMAIN_LITERAL, SIGN_DOMAIN_LITERAL].concat();
        assert!(
            verifying_key.verify(&doubled, &message, &signature).is_err(),
            "a doubled domain prefix is not what was signed"
        );
        verifying_key.verify(SIGN_DOMAIN_LITERAL, &message, &signature)
            .expect("single-domain recovery after doubled-domain refusal");
        assert_control_verifies(&raw, &authority);
    }

    /// The signing key must match the independently supplied full pin; a
    /// refused mismatch must leave the pure signer usable with the valid key.
    #[test]
    fn signing_key_pin_mismatch_refuses_and_recovers() {
        let authority = authority_a();
        let control = valid_enroll_raw(&authority);
        assert_control_verifies(&control, &authority);
        let error = sign_change(
            &key_b(), &authority, PROJECT_A, &Head::genesis(),
            "enroll", "device-1", b"payload-bytes",
        ).expect_err("mismatched signing key must refuse");
        assert!(matches!(error, Error::AuthorityMismatch));
        assert_control_verifies(&valid_enroll_raw(&authority), &authority);
        let head = Head::new(1, &other_digest()).expect("valid head");
        assert_eq!(format!("{head:?}"), "Head { .. }");
    }

    /// Real decoder counterexample: an oversized protocol signature must refuse
    /// through the fixed-buffer decoder, retaining its typed capacity cause.
    /// The valid synthetic control runs before the fault and again on recovery.
    #[test]
    fn signature_protocol_capacity_keeps_slice_decoder_cause_and_recovers() {
        let authority = authority_a();
        let raw = valid_enroll_raw(&authority);
        assert_control_verifies(&raw, &authority);
        let mut frame: Frame = swarm_wire_json::decode(&raw).expect("control frame decodes");
        frame.signature = URL_SAFE_NO_PAD.encode(vec![
            0u8;
            swarm_hybrid_signature::SIGNATURE_BYTES + 1
        ]);
        let oversized = swarm_wire_json::encode(&frame).expect("fault frame is canonical");
        let error = verify_change(&oversized, &authority, PROJECT_A, &Head::genesis())
            .expect_err("oversized signature refuses");
        let source = StdError::source(&error).expect("decoder keeps the typed cause");
        assert!(
            matches!(
                source.downcast_ref::<base64::DecodeSliceError>(),
                Some(base64::DecodeSliceError::OutputSliceTooSmall)
            ),
            "signature decode must retain its fixed protocol-buffer capacity cause"
        );
        assert_control_verifies(&raw, &authority);
    }
}
