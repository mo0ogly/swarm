//! Linux-only, pure BF25 linkage. No receipt access, admission or dispatch.
//! Caller must enforce the existing size limits before allocating and keep
//! private fields and chained errors out of public diagnostics.
pub use crate::root_store::{
    assemble_prompt_bf25, project_historical_prompt_bf25, verify_prompt_bf25,
};
use std::fmt;
use swarm_protection_contract::{
    canonical_id, digest, intent_join_string, parse_canonical_id, parse_intent_join, DigestDomain,
    DigestReference, SemanticDigestError,
};
/// Safe codes only. Nested causes can contain private input and must stay internal.
pub enum Error {
    Json(serde_json::Error),
    Digest(SemanticDigestError),
    Invalid,
    Mismatch,
}
impl Error {
    /// Stable codes independent of the private values and parser message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Mismatch => "preparation-bf25-linkage-mismatch",
            _ => "preparation-bf25-linkage-invalid",
        }
    }
    /// Public French diagnostic. Does not publish the private cause.
    pub fn message_fr(&self) -> &'static str {
        "Liaison BF25 invalide ou incohérente. Vérifiez le reçu, le principal et l’intention."
    }
    /// Public English diagnostic. Does not emit a log or grant permission.
    pub fn message_en(&self) -> &'static str {
        "Invalid or inconsistent BF25 binding. Check the receipt, principal and intent."
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(e) => Some(e),
            Self::Digest(e) => Some(e),
            _ => None,
        }
    }
}
impl From<SemanticDigestError> for Error {
    fn from(e: SemanticDigestError) -> Self {
        Self::Digest(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Wire<'a> {
    version: u8,
    admission_id: String,
    principal: String,
    #[serde(borrow)]
    captured_intent: &'a serde_json::value::RawValue,
}
/// Structurally checked protocol data. No authentication is implied.
#[derive(PartialEq, Eq)]
pub struct Binding {
    admission_id: String,
    principal: String,
    captured_intent: DigestReference,
}
impl Binding {
    /// Derive the bound references from the canonical producer bytes and
    /// independently established admission event. Refuses invalid identity data.
    fn derive(principal: &str, prep: &str, event: &str, encoded: &[u8]) -> Result<Self, Error> {
        if !swarm_identity_contract::text(principal.as_bytes())
            || !swarm_identity_contract::name(event.as_bytes())
        {
            return Err(Error::Invalid);
        }
        let id = digest(
            DigestDomain::AdmissionKey,
            &[principal.as_bytes(), prep.as_bytes(), event.as_bytes()],
        )?;
        let key = canonical_id(DigestDomain::AdmissionKey, &id)?;
        let intent = digest(DigestDomain::Intent, &[encoded])?;
        Ok(Self {
            admission_id: key,
            principal: principal.into(),
            captured_intent: DigestReference::from_parts(DigestDomain::Intent, intent),
        })
    }
    /// Decode a strict object without fallback. Validate both domains and
    /// preserve original parse causes. Consumers must recompute before use.
    pub fn decode(raw: &[u8]) -> Result<Self, Error> {
        if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return Err(Error::Invalid);
        }
        let w: Wire<'_> = serde_json::from_slice(raw)?;
        if w.version != 2
            || !swarm_identity_contract::text(w.principal.as_bytes())
            || parse_canonical_id(&w.admission_id)?.0 != DigestDomain::AdmissionKey
            || !w.captured_intent.get().starts_with('{')
        {
            return Err(Error::Invalid);
        }
        let captured_intent = DigestReference::from_json_for_domain(
            w.captured_intent.get().as_bytes(),
            DigestDomain::Intent,
        )?;
        Ok(Self {
            admission_id: w.admission_id,
            principal: w.principal,
            captured_intent,
        })
    }
    /// Encode only for authorized private storage. No publication or IO.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let reference = serde_json::value::RawValue::from_string(self.captured_intent.to_json())?;
        Ok(serde_json::to_vec(&Wire {
            version: 2,
            principal: self.principal.clone(),
            admission_id: self.admission_id.clone(),
            captured_intent: &reference,
        })?)
    }
    /// Return the private canonical admission key for exact receipt lookup.
    pub fn admission_id(&self) -> &str {
        &self.admission_id
    }
}

/// Check the inner intent before the compatibility decoder can merge repeated
/// fields, ignore nulls or fold case. Consume one object only and preserve
/// decoded key uniqueness. The existing producer still validates semantics.
fn strict_intent(raw: &[u8]) -> Result<(), serde_json::Error> {
    struct Strict;
    impl<'de> serde::de::Visitor<'de> for Strict {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a BF25 send intent object")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
            use serde::de::Error as _;
            let mut keys = std::collections::BTreeSet::new();
            while let Some(k) = map.next_key::<String>()? {
                if !keys.insert(k.clone()) {
                    return Err(M::Error::custom("duplicate send field"));
                }
                match k.as_str() {
                    "version" | "expected_revision" => {
                        map.next_value::<i64>()?;
                    }
                    "level" | "model_policy_hash" | "context_mode" | "target"
                    | "preparation_id" | "event_id" | "provider" | "capability_hash"
                    | "message" => {
                        map.next_value::<String>()?;
                    }
                    _ => return Err(M::Error::custom("unknown send field")),
                }
            }
            Ok(())
        }
    }
    let mut parser = serde_json::Deserializer::from_slice(raw);
    serde::Deserializer::deserialize_map(&mut parser, Strict)?;
    parser.end()
}

/// Recomputed identity for one validated request. Never a dispatch capability.
/// The caller still owes current receipt, actor, root, capture and policy checks.
pub struct Linkage {
    binding: Binding,
    turn_id: String,
    provider: String,
    join: String,
}
/// Derive the physical BF25 turn name from a previously validated send.
/// Identity only: a match does not establish receipt, principal or permission.
/// Preserve typed encoding errors and perform no IO or state mutation.
pub(crate) fn validated_turn_id(intent: &crate::root_store::PreparationSend) -> Result<String, crate::RootStoreError> {
    use crate::root_store::preparation_read::cause;
    let key = digest(
        DigestDomain::TurnKey,
        &[intent.preparation_id.as_bytes(), intent.event_id.as_bytes()],
    )
    .map_err(|e| cause("preparation-bf25-turn-invalid", e))?;
    canonical_id(DigestDomain::TurnKey, &key)
        .map_err(|e| cause("preparation-bf25-turn-invalid", e))
}
impl Linkage {
    /// Validate the inner send and derive both keys from the appropriate events.
    /// Supply the independently authenticated subject and receipt's admission
    /// event. Returns a typed error for invalid input or encoding. No storage IO.
    pub fn prepare(
        raw: &[u8],
        principal: &str,
        admission_event: &str,
    ) -> Result<Self, crate::RootStoreError> {
        Self::prepare_with_intent(raw, principal, admission_event).map(|(link, _)| link)
    }
    /// Return the same checked private intent alongside the linkage so native
    /// readers can compare the actual row without decoding an untrusted copy.
    /// No IO or grant. Preserve the public wrapper's validation failures.
    pub(crate) fn prepare_with_intent(
        raw: &[u8],
        principal: &str,
        admission_event: &str,
    ) -> Result<(Self, crate::root_store::PreparationSend), crate::RootStoreError> {
        use crate::root_store::preparation_read::cause;
        strict_intent(raw).map_err(|e| cause("preparation-bf25-intent-invalid", e))?;
        let intent = crate::root_store::validated_send(raw)?;
        let encoded =
            crate::encode_model(&intent).map_err(|e| cause("preparation-send-encode", e))?;
        let binding = Binding::derive(principal, &intent.preparation_id, admission_event, &encoded)
            .map_err(|e| cause("preparation-bf25-linkage-invalid", e))?;
        let turn_id = validated_turn_id(&intent)?;
        let join = intent_join_string(&binding.captured_intent)
            .map_err(|e| cause("preparation-bf25-join-invalid", e))?;
        Ok((
            Self {
                binding,
                turn_id,
                provider: intent.provider.clone(),
                join,
            },
            intent,
        ))
    }
    /// Borrow the private linkage for authorized encoding, without granting access.
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    /// Borrow the complete canonical turn key for storage lookup.
    pub fn turn_id(&self) -> &str {
        &self.turn_id
    }
    /// Borrow the versioned join text for persistence alongside the provider.
    pub fn join(&self) -> &str {
        &self.join
    }
    /// Check the exact stored binding, turn key and provider/intent join against
    /// the recomputed candidate. Any malformed or mismatched field refuses. This
    /// does not authorize replay, resolve legacy mappings or establish freshness.
    pub fn verify_record(
        &self,
        raw: &[u8],
        turn_id: &str,
        provider: &str,
        join: &str,
    ) -> Result<(), Error> {
        let stored = Binding::decode(raw)?;
        let intent = parse_intent_join(join)?;
        if stored != self.binding
            || turn_id != self.turn_id
            || provider != self.provider
            || intent != self.binding.captured_intent
        {
            return Err(Error::Mismatch);
        }
        Ok(())
    }
}

/// Strict public send v2 request. No caller-supplied actor or receipt event.
/// Keep the original inner JSON so duplicate fields survive to the strict parser.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    version: u8,
    admission_id: String,
    #[serde(borrow)]
    intent: &'a serde_json::value::RawValue,
}

/// Recognize a strictly shaped v2 envelope before any Root read. A malformed
/// envelope cannot enter the legacy decoder as a valid legacy intent because
/// its fields are unknown there. The inner intent remains subject to its
/// original version-one strict validator. This provides routing only.
pub(crate) fn routed_intent(raw: &[u8]) -> Result<Option<crate::root_store::PreparationSend>, crate::RootStoreError> {
    use crate::root_store::preparation_read::cause;
    let wire = match serde_json::from_slice::<Envelope<'_>>(raw) {
        Ok(wire) => wire,
        Err(_) => return Ok(None),
    };
    if wire.version != 2 || parse_canonical_id(&wire.admission_id)
        .map_err(|e| cause("preparation-send-invalid", Error::Digest(e)))?.0 != DigestDomain::AdmissionKey
    {
        return Err(crate::RootStoreError::Refused("preparation-send-invalid"));
    }
    crate::root_store::validated_send(wire.intent.get().as_bytes()).map(Some)
}

impl Linkage {
    /// Match an untrusted send v2 request against an independently authenticated
    /// principal, event and binding from the exact verified receipt. The
    /// caller enforces IO size policy and must still verify the complete receipt,
    /// capture, root, destination and currency before any effect. Returns private
    /// linkage data or a safe typed refusal. Never looks up a file or sends data.
    pub fn from_envelope(
        raw: &[u8],
        principal: &str,
        admission_event: &str,
        admitted: &Binding,
    ) -> Result<Self, crate::RootStoreError> {
        Self::from_envelope_with_intent(raw, principal, admission_event, admitted)
            .map(|(link, _)| link)
    }
    /// Return the same checked private intent alongside the linkage so native
    /// readers can compare the actual row without decoding an untrusted copy.
    /// No IO or grant. Preserve the public wrapper's validation failures.
    pub(crate) fn from_envelope_with_intent(
        raw: &[u8],
        principal: &str,
        admission_event: &str,
        admitted: &Binding,
    ) -> Result<(Self, crate::root_store::PreparationSend), crate::RootStoreError> {
        use crate::root_store::preparation_read::cause;
        let invalid = |e| cause("preparation-bf25-envelope-invalid", e);
        if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return Err(invalid(Error::Invalid));
        }
        let wire: Envelope<'_> =
            serde_json::from_slice(raw).map_err(|e| invalid(Error::Json(e)))?;
        if wire.version != 2 {
            return Err(invalid(Error::Invalid));
        }
        let (link, intent) =
            Self::prepare_with_intent(wire.intent.get().as_bytes(), principal, admission_event)?;
        // Exact equality with the recomputed canonical ba2- identifier also
        // rejects alternate spellings and historical or wrong-domain keys.
        if wire.admission_id != link.binding.admission_id || admitted != &link.binding {
            return Err(invalid(Error::Mismatch));
        }
        Ok((link, intent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SEND: &[u8]=br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#;
    fn fixture() -> Linkage {
        Linkage::prepare(SEND, "subject", "admit").unwrap()
    }
    #[test]
    fn v2_validated_identity_and_reordered_send() {
        let x = fixture();
        let raw = x.binding.encode().unwrap();
        x.verify_record(&raw, &x.turn_id, "api-test", &x.join)
            .unwrap();
        let reordered=br#"{"message":"hello","version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test"}"#;
        let y = Linkage::prepare(reordered, "subject", "admit").unwrap();
        y.verify_record(&raw, &x.turn_id, "api-test", &x.join)
            .unwrap();
        assert_eq!(x.turn_id,"pt2-gKrorMAarMUqbBZOHlF7sjgT3kEH8mueGxb6dxo0uuwtXJlqOgCtaYgX4Qlg0FknLTqKaW4QwDzIty4l2Xcw3g");
        assert_eq!(x.binding.admission_id,"ba2-JxC0eQYzAjNFzS4VpTKgOugFIfcQ8uyzlhEty7jiDWIYMNOvGXPdzmzyg7j911V29k4K8uFPE8Rvj6HrTJ2h9Q");
        assert!(x.join.starts_with("bf25:1:sha3-512:swarm.bf25.intent.v2:"));
        assert!(Linkage::prepare(SEND, "subject", "bad/event").is_err());
        let text = std::str::from_utf8(SEND).unwrap();
        for extra in [
            r#""mess\u0061ge":"early""#,
            r#""MESSAGE":"early""#,
            r#""level":null"#,
        ] {
            let invalid = text.replacen('{', &format!("{{{extra},"), 1);
            assert!(Linkage::prepare(invalid.as_bytes(), "subject", "admit").is_err());
        }
        assert!(Linkage::prepare(b"{}", "subject", "admit").is_err());
    }
    #[test]
    fn v2_replay_rejects_independent_substitutions() {
        let x = fixture();
        let raw = x.binding.encode().unwrap();
        let check = |y: Linkage| y.verify_record(&raw, &x.turn_id, "api-test", &x.join);
        check(fixture()).unwrap();
        assert!(check(Linkage::prepare(SEND, "other", "admit").unwrap()).is_err());
        assert!(check(Linkage::prepare(SEND, "subject", "renewed").unwrap()).is_err());
        let changed = String::from_utf8(SEND.to_vec())
            .unwrap()
            .replace("hello", "changed");
        assert!(check(Linkage::prepare(changed.as_bytes(), "subject", "admit").unwrap()).is_err());
        assert!(x.verify_record(&raw, &x.turn_id, "other", &x.join).is_err());
        assert!(x
            .verify_record(&raw, &x.binding.admission_id, "api-test", &x.join)
            .is_err());
        assert!(x
            .verify_record(&raw, &x.turn_id, "api-test", &"a".repeat(64))
            .is_err());
        check(fixture()).unwrap();
    }

    #[test]
    fn v2_strict_object_domains_and_redaction() {
        let x = fixture();
        let raw = x.binding.encode().unwrap();
        let s = std::str::from_utf8(&raw).unwrap();
        let nested = x.binding.captured_intent.to_json();
        let bad = |wire: &str| {
            assert_ne!(wire, s);
            let e = Binding::decode(wire.as_bytes()).err().expect("invalid");
            let msg = format!("{e:?} {e}");
            assert!(!msg.contains("subject") && !msg.contains(&x.binding.admission_id));
        };
        Binding::decode(&raw).unwrap();
        bad(&s.replace(&x.binding.admission_id, &format!("ba-{}", "a".repeat(64))));
        bad(&s.replace(&x.binding.admission_id, &x.turn_id));
        bad(&s.replace("swarm.bf25.intent.v2", "swarm.bf25.policy.v2"));
        bad(&s.replacen('{', r#"{"pr\u0069ncipal":"subject","#, 1));
        bad(&s.replace(&nested, &nested.replacen('{', r#"{"version":1,"#, 1)));
        bad(&s.replace(&nested, "null"));
        bad(&s.replace(
            &nested,
            &format!(
                r#"[1,"sha3-512","swarm.bf25.intent.v2","{}"]"#,
                x.binding.captured_intent.hex_value()
            ),
        ));
        bad(&format!(
            r#"[2,"{}","subject",{}]"#,
            x.binding.admission_id, nested
        ));
        bad(&s.replace(r#""version":2"#, r#""version":1"#));
        bad(&s.replace("subject", " subject"));
        bad(&s.replacen('{', r#"{"unknown":0,"#, 1));
        Binding::decode(&raw).unwrap();
    }

    #[test]
    fn v2_envelope_requires_exact_admission_and_preserves_inner_duplicates() {
        let x = fixture();
        let intent = std::str::from_utf8(SEND).unwrap();
        let id = x.binding.admission_id();
        let raw = format!(r#"{{"version":2,"admission_id":"{id}","intent":{intent}}}"#);
        let read = |s: &str| Linkage::from_envelope(s.as_bytes(), "subject", "admit", &x.binding);
        let y = read(&raw).unwrap();
        x.verify_record(
            &y.binding.encode().unwrap(),
            y.turn_id(),
            "api-test",
            y.join(),
        )
        .unwrap();
        for bad in [
            raw.replace(id, x.turn_id()),
            raw.replace("hello", "changed"),
            raw.replacen('{', r#"{"principal":"subject","#, 1),
            raw.replacen('{', r#"{"version":2,"#, 1),
            raw.replace(r#""version":2"#, r#""version":1"#),
            raw.replace(intent, "null"),
            raw.replace(intent, &intent.replacen('{', r#"{"message":"changed","#, 1)),
            format!(r#"[2,"{id}",{intent}]"#),
        ] {
            assert_ne!(bad, raw);
            assert!(read(&bad).is_err());
        }
        assert!(Linkage::from_envelope(raw.as_bytes(), "other", "admit", &x.binding).is_err());
        assert!(
            Linkage::from_envelope(raw.as_bytes(), "subject", "different", &x.binding).is_err()
        );
        read(&raw).unwrap();
    }
}
