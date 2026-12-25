//! Private v1 producer evidence, independent of subsequent replay input.
//! Both records share a local trust boundary. No external attestation.
use super::{absent, failure, filename, identity, trust, Admission, RootStore, E};
use crate::root_store::preparation_read::cause;
use serde::{Deserialize, Serialize};

const PREFIX: &str = "bf25-original-";
const INVALID: &str = "blp-admission-record-invalid";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Original {
    version: u32,
    intent: String,
    receipt: String,
}

/// Derive the private companion name exclusively from a valid admission ID.
fn name(id: &str) -> Result<String, E> {
    filename(id)?;
    Ok(format!("{PREFIX}{id}.receipt"))
}

/// Decode the independently stored producer pair. Bind the typed request to
/// the capture and the producer fingerprint. Neither replay nor caller fields
/// can supply missing bytes. No credential, log, mutation or authorization.
fn decode(raw: &[u8], expected: &str) -> Result<(Original, Admission), E> {
    let source: Original = serde_json::from_slice(raw).map_err(|e| cause(INVALID, e))?;
    if source.version != 1 || trust::encoded(&source).map_err(failure)? != raw {
        return Err(E::Refused(INVALID));
    }
    let record: Admission = serde_json::from_str(&source.receipt).map_err(|e| cause(INVALID, e))?;
    if record.schema_version != 1
        || name(&record.admission_id)? != expected
        || identity(
            &record.principal,
            &record.captured.preparation_id,
            &record.event_id,
        )? != record.admission_id
        || trust::encoded(&record).map_err(failure)? != source.receipt.as_bytes()
    {
        return Err(E::Refused(INVALID));
    }
    let send = super::super::preparation_call::validated_send(source.intent.as_bytes())?;
    record.captured.verify_replay(&send)?;
    let intent = serde_json::from_str(&source.intent).map_err(|e| cause(INVALID, e))?;
    let request = super::Request {
        schema_version: 1,
        event_id: record.event_id.clone(),
        expected_revision: record.policy_revision,
        expected_trust_revision: record.trust_revision,
        intent,
    };
    if trust::encoded(&request.intent).map_err(failure)? != source.intent.as_bytes()
        || trust::digest(&serde_json::json!({
            "operation":"blp-preparation-admit","principal":record.principal,"request":request
        }))
        .map_err(failure)?
            != record.request_digest
    {
        return Err(E::Refused(INVALID));
    }
    Ok((source, record))
}

/// Read only an existing companion. Only a clean absent-file error denotes
/// an unwitnessed legacy record. Failure to close or decode always propagates.
fn existing(root: &RootStore, path: &str) -> Result<Option<Vec<u8>>, E> {
    match root.directory.read_native_receipt(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e)
            if e.operation == crate::local_storage::LocalStorageOperation::OpenFile
                && e.cleanup.is_none()
                && absent(&e) =>
        {
            Ok(None)
        }
        Err(e) => Err(E::Storage(e)),
    }
}

/// Under exclusive Trust, stage the actual consumed intent and receipt before
/// the first admission publication. Return the receipt read from storage.
/// Resume only an identical, synced pair.
/// Preserve visible-but-uncertain outcomes. Never overwrite or backfill.
pub(super) fn stage(
    root: &RootStore,
    id: &str,
    intent: &[u8],
    receipt: &[u8],
    publication: &mut Option<&'static str>,
) -> Result<Vec<u8>, E> {
    let path = name(id)?;
    let pair = Original {
        version: 1,
        intent: std::str::from_utf8(intent)
            .map_err(|e| cause(INVALID, e))?
            .to_owned(),
        receipt: std::str::from_utf8(receipt)
            .map_err(|e| cause(INVALID, e))?
            .to_owned(),
    };
    let bytes = trust::encoded(&pair).map_err(failure)?;
    decode(&bytes, &path)?;
    if let Some(prior) = existing(root, &path)? {
        if prior != bytes {
            return Err(E::Refused("blp-admission-event-conflict"));
        }
        *publication = Some("admission-original-durability-unknown");
        root.directory
            .synchronize_existing(&path)
            .map_err(E::Storage)?;
    } else {
        let framed = crate::native_receipt::encode_sr2(&bytes).map_err(|e| cause(INVALID, e))?;
        if let Err(e) = root.directory.publish_new_with_fault(
            &path,
            &framed,
            crate::local_storage::AtomicStorageFault::None,
        ) {
            if e.publication == crate::PublicationState::RenamedDurabilityUnknown {
                *publication = Some("admission-original-durability-unknown");
            }
            return Err(E::Storage(e));
        }
    }
    *publication = Some("admission-original-staged");
    let retained = root.directory.read_native_receipt(&path).map_err(E::Storage)?;
    if retained != bytes {
        return Err(E::Refused(INVALID));
    }
    Ok(decode(&retained, &path)?.0.receipt.into_bytes())
}

/// Observe the companion under the caller's held Trust reservation.
/// Presence alone is not validity; stage and original verify the exact bytes.
pub(super) fn staged_exists(root: &RootStore, id: &str) -> Result<bool, E> {
    Ok(existing(root, &name(id)?)?.is_some())
}

/// Compare committed receipt bytes when an original exists. Historical v1
/// records without a witness remain readable but cannot prove migration.
pub(super) fn check(root: &RootStore, record: &Admission) -> Result<(), E> {
    let path = name(&record.admission_id)?;
    if let Some(raw) = existing(root, &path)? {
        let (source, _) = decode(&raw, &path)?;
        if source.receipt.as_bytes() != trust::encoded(record).map_err(failure)?
            || root
                .directory
                .read_native_receipt(&filename(&record.admission_id)?)
                .map_err(E::Storage)?
                != source.receipt.as_bytes()
        {
            return Err(E::Refused(INVALID));
        }
    }
    Ok(())
}

/// Detect an interrupted publication even when the ordinary receipt is absent.
/// Only a matching pending intent blocks this consumer. Malformed companions
/// cannot be safely scoped and fail closed. No restoration or send is attempted.
pub(in super::super) fn pending(
    root: &RootStore,
    raw: &[u8],
    matches: impl FnOnce(&Admission) -> bool,
) -> Result<(), E> {
    if !raw.starts_with(PREFIX.as_bytes()) {
        return Ok(());
    }
    let path = std::str::from_utf8(raw).map_err(|e| cause(INVALID, e))?;
    let bytes = root
        .directory
        .read_native_receipt(path)
        .map_err(E::Storage)?;
    let (source, record) = decode(&bytes, path)?;
    if matches(&record) {
        let receipt = existing(root, &filename(&record.admission_id)?)?
            .ok_or(E::Refused("blp-admission-recovery-required"))?;
        if receipt != source.receipt.as_bytes() {
            let actual: Admission =
                serde_json::from_slice(&receipt).map_err(|e| cause(INVALID, e))?;
            if actual.root != root.instance()? {
                return Err(E::Refused("preparation-root-instance-changed"));
            }
            return Err(E::Refused(INVALID));
        }
    }
    Ok(())
}

/// Resolve a producer witness from the bound Root, never from a replay.
/// Require the committed receipt, principal, event and exact assembly bytes.
/// Historical records with no companion cannot be promoted. No grant or IO
/// outside the caller's Trust and SQL reservations.
pub(in super::super) fn original(
    root: &RootStore,
    principal: &str,
    preparation: &str,
    event: &str,
) -> Result<(String, Admission), E> {
    let id = identity(principal, preparation, event)?;
    let path = name(&id)?;
    let raw = existing(root, &path)?.ok_or(E::Refused("preparation-original-intent-required"))?;
    let (source, record) = decode(&raw, &path)?;
    if record.root != root.instance()?
        || record.principal != principal
        || record.event_id != event
        || record.captured.preparation_id != preparation
        || existing(root, &filename(&id)?)?.as_deref() != Some(source.receipt.as_bytes())
    {
        return Err(E::Refused(INVALID));
    }
    Ok((source.intent, record))
}

/// Seed a synthetic producer pair for the isolated historical SQL fixture.
/// No current policy grant is inferred from this fabricated history.
#[cfg(test)]
pub(in super::super) fn seed(
    root: &RootStore,
    principal: &str,
    event: &str,
    raw: &[u8],
    turn: &crate::PreparationTurn,
    manifest: &super::super::preparation_prompt::Manifest,
    settings: &str,
) {
    let intent: serde_json::Value = serde_json::from_slice(raw).unwrap();
    let bytes = trust::encoded(&intent).unwrap();
    let request = super::Request {
        schema_version: 1,
        event_id: event.into(),
        expected_revision: 1,
        expected_trust_revision: 1,
        intent,
    };
    let id = identity(principal, &turn.preparation_id, event).unwrap();
    let record = Admission {
        schema_version: 1,
        admission_id: id.clone(),
        event_id: event.into(),
        principal: principal.into(),
        root: root.instance().unwrap(),
        trust_revision: 1,
        policy_revision: 1,
        policy_digest: "0".repeat(64),
        request_digest: trust::digest(&serde_json::json!({
            "operation":"blp-preparation-admit","principal":principal,"request":request
        }))
        .unwrap(),
        classification: super::Classification {
            level: "internal".into(),
            compartments: vec![],
        },
        captured: super::AdmissionCapture {
            preparation_id: turn.preparation_id.clone(),
            source_revision: turn.revision,
            provider: turn.provider.clone(),
            provider_source: turn.provider_digest.clone(),
            request_level: String::new(),
            target: turn.target.clone(),
            context_mode: turn.context_mode.clone(),
            request_hash: turn.request_hash.clone(),
            settings_digest: settings.into(),
            prompt: turn.prompt.clone(),
            provenance: manifest.clone(),
        },
    };
    let body = trust::encoded(&record).unwrap();
    let body = stage(root, &id, &bytes, &body, &mut None).unwrap();
    root.directory
        .publish_new_with_fault(
            &filename(&id).unwrap(),
            &crate::native_receipt::encode(&body).unwrap(),
            crate::local_storage::AtomicStorageFault::None,
        )
        .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_receipt::FrameFormat;

    #[test]
    fn custody_stage_emits_sr2_and_preserves_legacy_sr1_readback() {
        let dir = crate::fixture_root("sr2-custody-");
        let root = RootStore::initialize(&dir, &mut crate::SystemEnvironment).unwrap();

        // 1. Direct LocalDirectory SR2 publish + duplicate refusal + format readback.
        let sample = b"{\"synthetic\":\"sr2-direct\"}";
        root.directory
            .publish_native_receipt_sr2("direct-sr2.receipt", sample)
            .unwrap();
        let (fmt, read_back) = root
            .directory
            .read_native_receipt_with_format("direct-sr2.receipt")
            .unwrap();
        assert_eq!(fmt, FrameFormat::Sr2);
        assert_eq!(read_back, sample);
        assert!(root
            .directory
            .publish_native_receipt_sr2("direct-sr2.receipt", b"{\"other\":1}")
            .is_err());

        // 2. Real custody::stage companion emits SR2 on disk.
        let intent = serde_json::json!({
            "version": 1,
            "event_id": "sr2-intent",
            "preparation_id": "prep-sr2",
            "expected_revision": 1,
            "provider": "fixture",
            "capability_hash": "a".repeat(64),
            "message": "synthetic fixture message",
            "context_mode": "full"
        });
        let intent_bytes = trust::encoded(&intent).unwrap();
        let request = super::super::Request {
            schema_version: 1,
            event_id: "sr2-admit".into(),
            expected_revision: 1,
            expected_trust_revision: 1,
            intent,
        };
        let id = identity("sender", "prep-sr2", "sr2-admit").unwrap();
        let send = super::super::super::preparation_call::validated_send(&intent_bytes).unwrap();
        let encoded_send = crate::encode_model(&send).unwrap();
        let request_hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&encoded_send));
        let prompt_data = serde_json::json!({
            "documents": {},
            "sources": [],
            "adopted_brief": null,
            "method": "apex",
            "method_sources": [],
            "history": [],
            "history_mode": "full",
            "earlier_exchanges_not_sent": 0,
            "user_message": "synthetic fixture message"
        });
        let (prompt, provenance) = super::super::super::preparation_prompt::assemble(
            None,
            super::super::super::preparation_prompt::ENGINE_INSTRUCTIONS,
            None,
            &prompt_data,
        )
        .unwrap();
        let record = Admission {
            schema_version: 1,
            admission_id: id.clone(),
            event_id: "sr2-admit".into(),
            principal: "sender".into(),
            root: root.instance().unwrap(),
            trust_revision: 1,
            policy_revision: 1,
            policy_digest: "0".repeat(64),
            request_digest: trust::digest(&serde_json::json!({
                "operation": "blp-preparation-admit",
                "principal": "sender",
                "request": request
            }))
            .unwrap(),
            classification: super::super::Classification {
                level: "secret".into(),
                compartments: vec!["a".into()],
            },
            captured: super::super::AdmissionCapture {
                preparation_id: send.preparation_id,
                source_revision: send.expected_revision.unwrap(),
                provider: send.provider,
                provider_source: "b".repeat(64),
                request_level: String::new(),
                target: send.target,
                context_mode: send.context_mode,
                request_hash,
                settings_digest: "c".repeat(64),
                prompt,
                provenance,
            },
        };
        let body = trust::encoded(&record).unwrap();
        let mut pub_state = None;
        let staged = stage(&root, &id, &intent_bytes, &body, &mut pub_state).unwrap();
        assert_eq!(pub_state, Some("admission-original-staged"));
        assert_eq!(staged, body);

        let companion_name = name(&id).unwrap();
        let (staged_fmt, staged_raw) = root
            .directory
            .read_native_receipt_with_format(&companion_name)
            .unwrap();
        assert_eq!(staged_fmt, FrameFormat::Sr2);
        let on_disk = std::fs::read(dir.join(".swarm").join(&companion_name)).unwrap();
        assert!(on_disk.starts_with(b"SR2\n"));

        // 3. Historical SR1 companion remains fully readable via custody::existing.
        let legacy_sr1 = crate::native_receipt::encode(&staged_raw).unwrap();
        assert!(legacy_sr1.starts_with(b"SR1\n"));
        let legacy_path = dir.join(".swarm").join(&companion_name);
        std::fs::write(&legacy_path, &legacy_sr1).unwrap();
        let (legacy_fmt, legacy_bytes) = root
            .directory
            .read_native_receipt_with_format(&companion_name)
            .unwrap();
        assert_eq!(legacy_fmt, FrameFormat::Sr1);
        assert_eq!(legacy_bytes, staged_raw);
        assert_eq!(existing(&root, &companion_name).unwrap(), Some(staged_raw));
    }
}
