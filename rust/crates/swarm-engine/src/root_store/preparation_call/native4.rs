//! Candidate-only reader of the private _native object, before any cutover.
//! No call from the SQL reader until receipt, transition and policy gates exist.
use super::super::preparation_call_monitor::Notice;
use super::{cause, requested_level, RootInstanceIdentity, SavedPolicy, E};
use crate::preparation_admission_binding::v2::{verify_prompt_bf25, Binding, Linkage};
use serde::Deserialize;
use serde_json::{value::RawValue, Value};

/// Independent evidence for one read. Caller must bound all inputs, check
/// current rights and receipt, and supply actual SQL identity and trusted
/// producer inputs. Never reconstruct expectations from the object under test.
#[cfg_attr(test, derive(Clone, Copy))]
pub(super) struct Witness<'a> {
    pub send: &'a [u8],
    pub principal: &'a str,
    pub admission_event: &'a str,
    pub receipt_binding: &'a Binding,
    pub turn: &'a crate::PreparationTurn,
    pub root: &'a RootInstanceIdentity,
    pub nonce: &'a str,
    pub settings_digest: &'a str,
    pub provider_source: &'a str,
    pub project: Option<&'a crate::ProjectContext>,
    pub policy: &'a SavedPolicy,
    pub monitor: Option<&'a Notice>,
    pub context: Option<&'a str>,
    pub instructions: &'a str,
    pub plan: Option<&'a str>,
    pub data: &'a Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Native4 {
    version: u32,
    root: Box<RawValue>,
    nonce: String,
    settings_digest: String,
    provider_source: String,
    request_level: String,
    prompt_provenance: Box<RawValue>,
    admission_binding: Box<RawValue>,
    project: Box<RawValue>,
    policy: Box<RawValue>,
    monitor: Box<RawValue>,
}

/// Match the producer's exact compact subdocument, including explicit null
/// for absent project or monitor. This is intentionally stricter than JSON
/// equivalence. Encoding errors retain their private cause.
fn matches_bytes(raw: &RawValue, expected: &impl serde::Serialize) -> Result<bool, E> {
    let bytes =
        crate::encode_model(expected).map_err(|e| cause("preparation-native4-encode", e))?;
    Ok(raw.get().as_bytes() == bytes.as_slice())
}

/// Verify exactly one v4 object using a v2 send, receipt binding and manifest.
/// The SQL caller must select this version explicitly, preserve duplicate keys,
/// validate custody and transport policy, and refuse errors without historical
/// fallback. Returns consistency only. No IO, lookup, admission or dispatch.
pub(super) fn verify_native4(raw: &[u8], w: &Witness<'_>) -> Result<(), E> {
    let invalid = || E::Refused("preparation-native4-mismatch");
    if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
        return Err(invalid());
    }
    let n: Native4 =
        serde_json::from_slice(raw).map_err(|e| cause("preparation-native4-invalid", e))?;
    if n.version != 4
        || w.nonce.is_empty()
        || n.nonce != w.nonce
        || w.settings_digest.is_empty()
        || n.settings_digest != w.settings_digest
        || w.provider_source.is_empty()
        || n.provider_source != w.provider_source
        || !matches_bytes(&n.root, w.root)?
        || !matches_bytes(&n.project, &w.project)?
        || !matches_bytes(&n.policy, w.policy)?
        || !matches_bytes(&n.monitor, &w.monitor)?
    {
        return Err(invalid());
    }
    let (link, intent) = Linkage::from_envelope_with_intent(
        w.send,
        w.principal,
        w.admission_event,
        w.receipt_binding,
    )?;
    if w.turn.preparation_id != intent.preparation_id
        || Some(w.turn.revision) != intent.expected_revision
        || w.turn.provider_digest != n.provider_source
        || w.turn.context_mode != intent.context_mode
        || w.turn.target != intent.target
        || w.plan.is_some() != (intent.target == "plan")
        || w.turn.question != crate::text::trim_space(&intent.message)
        || w.data.get("user_message").and_then(Value::as_str) != Some(intent.message.as_str())
        || w.data.get("history_mode").and_then(Value::as_str) != Some(intent.context_mode.as_str())
        || !matches_bytes(&n.project, &w.turn.project)?
        || w.context.is_some() != w.project.is_some()
        || i64::try_from(w.policy.timeout)
            .map_err(|e| cause("preparation-timeout-representation", e))?
            != w.turn.timeout_seconds
        || n.request_level != requested_level(&intent.level)?
        || (!n.request_level.is_empty() && w.turn.provider.starts_with("api-"))
    {
        return Err(invalid());
    }
    link.verify_record(
        n.admission_binding.get().as_bytes(),
        &w.turn.id,
        &w.turn.provider,
        &w.turn.request_hash,
    )
    .map_err(|e| cause("preparation-native4-binding-invalid", e))?;
    verify_prompt_bf25(
        n.prompt_provenance.get().as_bytes(),
        &w.turn.prompt,
        w.context,
        w.instructions,
        w.plan,
        w.data,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preparation_admission_binding::v2::assemble_prompt_bf25;
    use std::collections::BTreeMap;

    type Fixture = BTreeMap<String, Box<RawValue>>;
    /// Use the same typed serializers for trusted metadata. The witness
    /// stays independent of every mutation made to the private object.
    fn with_fixture(f: impl FnOnce(Fixture, &Witness<'_>)) {
        let intent = r#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#;
        let link = Linkage::prepare(intent.as_bytes(), "subject", "admit").unwrap();
        let send = format!(
            r#"{{"version":2,"admission_id":"{}","intent":{intent}}}"#,
            link.binding().admission_id()
        );
        let data = serde_json::json!({"documents":null,"sources":[],"adopted_brief":null,
            "method":"apex","method_sources":[],"history":[],"history_mode":"",
            "earlier_exchanges_not_sent":0,"user_message":"hello"});
        let (prompt, manifest) = assemble_prompt_bf25(None, "instructions", None, &data).unwrap();
        let turn = crate::PreparationTurn {
            prompt,
            id: link.turn_id().into(),
            preparation_id: "prep".into(),
            request_hash: link.join().into(),
            provider: "api-test".into(),
            revision: 1,
            provider_digest: "source".into(),
            question: "hello".into(),
            ..Default::default()
        };
        let root = RootInstanceIdentity {
            directory: (1, 2),
            database: (3, 4),
        };
        let policy = SavedPolicy {
            timeout: 0,
            observation: 1,
            response: None,
            event: None,
            h1: 1,
            h2: 1,
            transport: "json".into(),
        };
        let witness = Witness {
            send: send.as_bytes(),
            principal: "subject",
            admission_event: "admit",
            receipt_binding: link.binding(),
            turn: &turn,
            root: &root,
            nonce: "nonce",
            settings_digest: "settings",
            provider_source: "source",
            project: None,
            policy: &policy,
            monitor: None,
            context: None,
            instructions: "instructions",
            plan: None,
            data: &data,
        };
        let raw =
            |bytes: Vec<u8>| RawValue::from_string(String::from_utf8(bytes).unwrap()).unwrap();
        let mut fixture:Fixture=serde_json::from_str(r#"{"version":4,"nonce":"nonce","settings_digest":"settings","provider_source":"source","request_level":"","project":null,"monitor":null}"#).unwrap();
        fixture.insert("root".into(), raw(crate::encode_model(&root).unwrap()));
        fixture.insert("policy".into(), raw(crate::encode_model(&policy).unwrap()));
        fixture.insert(
            "admission_binding".into(),
            raw(link.binding().encode().unwrap()),
        );
        fixture.insert("prompt_provenance".into(), raw(manifest));
        f(fixture, &witness);
    }

    #[test]
    fn native4_checks_public_row_and_subject() {
        with_fixture(|valid, w| {
            let raw = serde_json::to_vec(&valid).unwrap();
            verify_native4(&raw, w).unwrap();
            let mut turn = (*w.turn).clone();
            turn.question = "changed".into();
            assert!(verify_native4(&raw, &Witness { turn: &turn, ..*w }).is_err());
            turn = (*w.turn).clone();
            turn.provider_digest = "other".into();
            assert!(verify_native4(&raw, &Witness { turn: &turn, ..*w }).is_err());
            assert!(verify_native4(&raw, &Witness { principal: "other", ..*w }).is_err());
            verify_native4(&raw, w).unwrap();
        });
    }

    #[test]
    fn native4_requires_binding_and_provenance() {
        with_fixture(|valid, w| {
            let verify = |raw: &[u8]| verify_native4(raw, w);
            let text = serde_json::to_string(&valid).unwrap();
            verify(text.as_bytes()).unwrap();
            for key in ["admission_binding", "prompt_provenance"] {
                let mut missing: Fixture = serde_json::from_str(&text).unwrap();
                assert!(missing.remove(key).is_some());
                assert!(verify(&serde_json::to_vec(&missing).unwrap()).is_err());
                missing.insert(key.into(), RawValue::from_string("null".into()).unwrap());
                assert!(verify(&serde_json::to_vec(&missing).unwrap()).is_err());
            }
            let v3 = text.replacen(r#""version":4"#, r#""version":3"#, 1);
            assert_ne!(v3, text);
            assert!(verify(v3.as_bytes()).is_err());
            let dup = format!(
                r#"{{"\u0061dmission_binding":{},{}"#,
                valid["admission_binding"].get(),
                &text[1..]
            );
            assert!(serde_json::from_str::<Value>(&dup).is_ok());
            assert!(matches!(verify(dup.as_bytes()), Err(E::Preparation(_))));
            verify(text.as_bytes()).unwrap();
        });
    }

    #[test]
    fn native4_rejects_substituted_receipt_root_and_prompt() {
        with_fixture(|mut valid, w| {
            let original = serde_json::to_vec(&valid).unwrap();
            verify_native4(&original, w).unwrap();
            let other=Linkage::prepare(br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#,"subject","other").unwrap();
            let (_, manifest) = assemble_prompt_bf25(None, "other", None, w.data).unwrap();
            for (key, bytes) in [
                ("admission_binding", other.binding().encode().unwrap()),
                ("prompt_provenance", manifest),
                ("root", br#"{"directory":[1,2],"database":[3,5]}"#.to_vec()),
                ("request_level", br#""standard""#.to_vec()),
                ("nonce", br#""private-marker""#.to_vec()),
            ] {
                let old = valid
                    .insert(
                        key.into(),
                        RawValue::from_string(String::from_utf8(bytes).unwrap()).unwrap(),
                    )
                    .unwrap();
                let changed = serde_json::to_vec(&valid).unwrap();
                assert_ne!(original, changed);
                let error = verify_native4(&changed, w).unwrap_err();
                assert!(!error.to_string().contains("private-marker"));
                valid.insert(key.into(), old);
                verify_native4(&serde_json::to_vec(&valid).unwrap(), w).unwrap();
            }
        });
    }
}
