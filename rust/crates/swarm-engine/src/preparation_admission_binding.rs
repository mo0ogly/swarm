//! Strict, data-only preparation admission linkage, not an authorization gate.
//!
//! This proposed C1a codec performs no IO, lookup, authentication, emission or
//! mutation. A future consumer must authenticate the principal, read and verify
//! the exact current receipt, and compare the entire authoritative capture.
//! A syntactically valid reference, hash or subject is never that evidence.
//! The IO boundary must enforce its existing saved input-size policy before
//! calling this allocating codec; no additional operator-policy cap is hidden here.
#[cfg(target_os = "linux")]
pub mod v2;

use serde::{Deserialize, Serialize};
use std::{error::Error, fmt};

/// Structurally checked linkage data. Fields are private to prevent unchecked
/// construction; possession of this value still confers no authority.
/// Deliberately has no Debug implementation containing private subjects or IDs.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct AdmissionBinding {
    admission_id: String,
    principal: String,
    captured_request_hash: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    admission_id: String,
    principal: String,
    captured_request_hash: String,
}

/// Safe structural failure categories, with no supplied values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingViolation {
    /// Root is not an explicit JSON object, including positional struct arrays.
    Object,
    /// JSON syntax, shape, duplicate, missing, unknown or incorrectly typed field.
    Json,
    /// Admission reference does not use the existing ba- plus digest grammar.
    AdmissionId,
    /// Subject is empty, contains controls or has surrounding Unicode whitespace.
    Principal,
    /// Captured intention digest is not the existing lowercase digest format.
    RequestHash,
}

/// Fixed public diagnostic with an optional original private JSON cause.
/// Display/Debug never expose inputs. The typed source is retained for controlled
/// diagnostics only: consumers must not publish the raw cause chain, which may
/// contain an untrusted JSON member name. No error implies a runtime refusal or
/// absence of prior effects: this codec itself never performs effects.
pub struct BindingError {
    violation: BindingViolation,
    source: Option<serde_json::Error>,
}

impl BindingError {
    /// Stable diagnostic category; not a new HTTP/CLI operation or status code.
    pub fn code(&self) -> &'static str {
        "preparation-admission-binding-invalid"
    }

    /// Return the safe structural category without values or raw parser text.
    pub fn violation(&self) -> BindingViolation {
        self.violation
    }

    /// Fixed French diagnostic suitable for an authorized log/console/UI consumer.
    /// Returning text does not emit a log or make this an installed UX feature.
    pub fn message_fr(&self) -> &'static str {
        "La liaison d’admission est invalide. Vérifiez la référence, le principal et l’intention capturée. Aucun droit n’est accordé par ce décodage."
    }

    /// Fixed English diagnostic; contains no supplied value or private cause.
    /// Actual logging, localization and effect reporting belong to the consumer.
    pub fn message_en(&self) -> &'static str {
        "The admission binding is invalid. Check the reference, principal and captured intent. Decoding grants no authority."
    }

    fn invalid(violation: BindingViolation) -> Self {
        Self { violation, source: None }
    }

    fn json(source: serde_json::Error) -> Self {
        Self { violation: BindingViolation::Json, source: Some(source) }
    }
}

impl fmt::Display for BindingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl fmt::Debug for BindingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("BindingError")
            .field("code", &self.code())
            .field("violation", &self.violation)
            .finish()
    }
}

impl Error for BindingError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source.as_ref().map(|error| error as &(dyn Error + 'static))
    }
}

impl AdmissionBinding {
    /// Borrow the reference to resolve through the existing receipt-name helper.
    /// It is not a filesystem path or a permission to read that receipt.
    pub fn admission_id(&self) -> &str { &self.admission_id }

    /// Borrow the opaque subject. A consumer must independently authenticate it;
    /// neither this accessor nor decode identifies a real actor or account.
    pub fn principal(&self) -> &str { &self.principal }

    /// Borrow the existing captured intention hash, not a digest of the complete
    /// receipt or proof that all capture fields match. Full equality is separate.
    pub fn captured_request_hash(&self) -> &str { &self.captured_request_hash }
}

/// Decode exactly three required string fields from strict UTF-8 JSON.
/// Unknown/duplicate/missing/null/wrong-type fields refuse; no defaults, coercion,
/// lossy normalization, path interpretation or legacy fallback is applied.
/// Digest width/encoding reuse the existing protocol representation; subject
/// validation reuses the opaque text contract, without an operator-policy cap.
/// Returns data only or a safe error retaining an original private JSON cause.
pub fn decode(raw: &[u8]) -> Result<AdmissionBinding, BindingError> {
    // Serde-derived structs also accept positional sequences. Require the JSON
    // object representation before that visitor; only JSON whitespace is skipped.
    // The full typed parse below still owns syntax/end-of-input and duplicate
    // validation. No Value intermediate may erase duplicate object members.
    let first = raw.iter().copied()
        .find(|&byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    if first != Some(b'{') {
        return Err(BindingError::invalid(BindingViolation::Object));
    }
    let wire: Wire = serde_json::from_slice(raw).map_err(BindingError::json)?;
    let suffix = wire.admission_id.strip_prefix("ba-")
        .ok_or_else(|| BindingError::invalid(BindingViolation::AdmissionId))?;
    if !swarm_identity_contract::digest(suffix.as_bytes()) {
        return Err(BindingError::invalid(BindingViolation::AdmissionId));
    }
    if !swarm_identity_contract::text(wire.principal.as_bytes()) {
        return Err(BindingError::invalid(BindingViolation::Principal));
    }
    if !swarm_identity_contract::digest(wire.captured_request_hash.as_bytes()) {
        return Err(BindingError::invalid(BindingViolation::RequestHash));
    }
    Ok(AdmissionBinding {
        admission_id: wire.admission_id,
        principal: wire.principal,
        captured_request_hash: wire.captured_request_hash,
    })
}

/// Encode structurally checked data using the existing ordered Go-escaped JSON
/// encoder. Does not publish a receipt, save a native turn or grant authority.
/// The returned bytes contain private linkage data and require an authorized
/// consumer; codec failure retains its typed cause behind a safe diagnostic.
pub fn encode(binding: &AdmissionBinding) -> Result<Vec<u8>, BindingError> {
    swarm_wire_json::encode(binding).map_err(BindingError::json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "admission_id": format!("ba-{}", "a".repeat(64)),
            "principal": "synthetic-service@example.test",
            "captured_request_hash": "b".repeat(64)
        })).expect("synthetic valid fixture")
    }

    /// Establish the same-input-family positive control before invalid variants.
    fn control() {
        let binding = decode(&valid()).expect("valid structural control");
        assert_eq!(binding.principal(), "synthetic-service@example.test");
        assert_eq!(binding.captured_request_hash(), "b".repeat(64));
    }

    fn field(name: &str, value: serde_json::Value) -> Vec<u8> {
        let mut object: serde_json::Value = serde_json::from_slice(&valid()).expect("fixture JSON");
        object[name] = value;
        serde_json::to_vec(&object).expect("synthetic variant")
    }

    #[test]
    fn canonical_roundtrip_preserves_all_linkage_bytes() {
        let raw = valid();
        let before = raw.clone();
        let binding = decode(&raw).expect("valid binding");
        let encoded = encode(&binding).expect("encode checked data");
        let restored = decode(&encoded).expect("decode exact encoded data");
        assert!(binding == restored);
        assert_eq!(binding.admission_id(), format!("ba-{}", "a".repeat(64)));
        assert_eq!(raw, before);
        assert!(String::from_utf8(encoded).expect("UTF-8").starts_with("{\"admission_id\":"));
    }

    #[test]
    fn missing_null_wrong_type_and_unknown_fields_refuse_then_recover() {
        for name in ["admission_id", "principal", "captured_request_hash"] {
            for value in [serde_json::Value::Null, serde_json::json!(false), serde_json::json!(7), serde_json::json!([]), serde_json::json!({})] {
                control();
                assert!(matches!(decode(&field(name, value)), Err(error) if error.violation() == BindingViolation::Json));
                control();
            }
            control();
            let mut object: serde_json::Value = serde_json::from_slice(&valid()).expect("fixture");
            object.as_object_mut().expect("object").remove(name);
            assert!(decode(&serde_json::to_vec(&object).expect("variant")).is_err());
        }
        control();
        assert!(decode(&field("private-extra-field", serde_json::json!("private-sentinel"))).is_err());
        control();
    }

    #[test]
    fn duplicate_fields_including_escaped_names_refuse() {
        for name in ["admission_id", "principal", "captured_request_hash", "princ\\u0069pal"] {
            control();
            let raw = String::from_utf8(valid()).expect("fixture UTF-8");
            let duplicate = format!("{},\"{}\":\"private-sentinel\"}}", &raw[..raw.len()-1], name);
            assert!(matches!(decode(duplicate.as_bytes()), Err(error) if error.violation() == BindingViolation::Json));
        }
        control();
    }

    #[test]
    fn admission_reference_uses_existing_technical_grammar() {
        for value in [String::new(), "ba-".into(), format!("ba-{}", "a".repeat(63)), format!("ba-{}", "A".repeat(64)), format!("xx-{}", "a".repeat(64)), format!("../ba-{}", "a".repeat(64))] {
            control();
            assert!(matches!(decode(&field("admission_id", serde_json::json!(value))), Err(error) if error.violation() == BindingViolation::AdmissionId));
        }
        control();
    }

    #[test]
    fn principal_is_opaque_text_not_an_authenticated_identity() {
        for value in ["", " leading", "trailing ", "line\nbreak", "zero\0byte", "\u{2003}subject"] {
            control();
            assert!(matches!(decode(&field("principal", serde_json::json!(value))), Err(error) if error.violation() == BindingViolation::Principal));
        }
        control();
        let unicode = decode(&field("principal", serde_json::json!("service:équipe"))).expect("opaque valid text");
        assert_eq!(unicode.principal(), "service:équipe");
    }

    #[test]
    fn request_hash_rejects_noncanonical_values() {
        for value in [String::new(), "b".repeat(63), "b".repeat(65), "B".repeat(64), "g".repeat(64)] {
            control();
            assert!(matches!(decode(&field("captured_request_hash", serde_json::json!(value))), Err(error) if error.violation() == BindingViolation::RequestHash));
        }
        control();
    }

    #[test]
    fn malformed_json_never_becomes_a_legacy_or_empty_success() {
        for raw in [b"".as_slice(), b"null", b"[]", b"{}", b"{", b"\xff", b"\"private-sentinel\""] {
            control();
            assert!(decode(raw).is_err());
        }
        control();
        let mut trailing = valid(); trailing.extend_from_slice(b" null");
        assert!(decode(&trailing).is_err());
        control();
    }

    #[test]
    fn complete_positional_arrays_refuse_without_erasing_named_duplicates() {
        let positional = format!(r#"["ba-{}","subject","{}"]"#, "a".repeat(64), "b".repeat(64));
        for raw in [positional.clone(), format!(" \n\t{positional}\r ")] {
            control();
            let error = decode(raw.as_bytes()).err().expect("positional root refuses");
            assert_eq!(error.violation(), BindingViolation::Object);
            assert!(error.source().is_none(), "representation guard has no parser failure to replace");
            let padded = format!(" \n\t{}\r ", String::from_utf8(valid()).expect("valid object"));
            assert!(decode(padded.as_bytes()).is_ok(), "valid object with JSON whitespace recovers");
        }
        control();
    }

    #[test]
    fn public_diagnostics_are_redacted_and_original_parser_cause_is_retained() {
        control();
        let error = decode(&field("private-sentinel", serde_json::json!("not-public"))).err().expect("unknown field");
        assert_eq!(error.code(), "preparation-admission-binding-invalid");
        assert!(error.message_fr().contains("liaison"));
        assert!(error.message_en().contains("binding"));
        assert!(!format!("{} {}", error.message_fr(), error.message_en()).contains("private-sentinel"));
        assert!(!format!("{error} {error:?}").contains("private-sentinel"));
        assert!(error.source().expect("typed original parser failure").is::<serde_json::Error>());
        let structural = decode(&field("principal", serde_json::json!(" private-sentinel"))).err().expect("invalid subject");
        assert!(structural.source().is_none());
        assert!(!format!("{structural} {structural:?}").contains("private-sentinel"));
        control();
    }
}
