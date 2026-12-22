//! Candidate-only reader of the private _native object, before any cutover.
//! No call from the SQL reader until receipt, transition and policy gates exist.
pub(super) mod receipt;
use super::super::preparation_call_monitor::Notice;
use super::{cause, requested_level, RootInstanceIdentity, SavedPolicy, E};
use crate::preparation_admission_binding::v2::{
    assemble_prompt_bf25, verify_prompt_bf25, Binding, Linkage,
};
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

/// The immutable row fields observed by the actual capture producer. Later
/// process status, answer and usage are not part of this initial witness.
#[derive(serde::Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct TurnIdentity {
    id: String,
    preparation_id: String,
    created_at: String,
    revision: i64,
    method_hash: String,
    provider: String,
    provider_digest: String,
    request_hash: String,
    question: String,
    context_mode: String,
    target: String,
    model_route: Option<Box<crate::ModelRoute>>,
    timeout_seconds: i64,
    timeout_maximum: i64,
}
impl From<&crate::PreparationTurn> for TurnIdentity {
    fn from(turn: &crate::PreparationTurn) -> Self {
        Self {
            id: turn.id.clone(), preparation_id: turn.preparation_id.clone(),
            created_at: turn.created_at.clone(), revision: turn.revision,
            method_hash: turn.method_hash.clone(), provider: turn.provider.clone(),
            provider_digest: turn.provider_digest.clone(), request_hash: turn.request_hash.clone(),
            question: turn.question.clone(), context_mode: turn.context_mode.clone(),
            target: turn.target.clone(), model_route: turn.model_route.clone(),
            timeout_seconds: turn.timeout_seconds, timeout_maximum: turn.timeout_maximum,
        }
    }
}

/// Private initial producer witness retained from the actual capture callback.
/// Never serializes the public turn DTO as a source of prompt bytes: that DTO
/// omits the prompt. Exact original assembly inputs are the expected source.
/// Initial monitor must be absent; later worker metadata has its own contract.
/// No Debug, credentials, rights, publication or independent custody proof.
#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WitnessSource {
    turn: TurnIdentity,
    root: RootInstanceIdentity,
    nonce: String,
    settings_digest: String,
    provider_source: String,
    project: Option<crate::ProjectContext>,
    policy: SavedPolicy,
    context: Option<String>,
    instructions: String,
    plan: Option<String>,
    data: Value,
}
impl WitnessSource {
    /// Capture the initial inputs before rollback; never infer them from the
    /// object to be checked. The prospective caller protects these bytes.
    pub(super) fn capture(w: &Witness<'_>) -> Result<Self, E> {
        if w.monitor.is_some() {
            return Err(E::Refused("preparation-native4-witness-phase"));
        }
        Ok(Self {
            turn: TurnIdentity::from(w.turn), root: w.root.clone(),
            nonce: w.nonce.into(), settings_digest: w.settings_digest.into(),
            provider_source: w.provider_source.into(), project: w.project.cloned(),
            policy: w.policy.clone(), context: w.context.map(str::to_owned),
            instructions: w.instructions.into(), plan: w.plan.map(str::to_owned), data: w.data.clone(),
        })
    }

    /// Reconstruct the initial pending row and Native4 bytes from retained
    /// producer inputs and the already checked admission linkage. No fresh
    /// identity, nonce, clock or current prompt source may enter reconstruction.
    /// This does not authenticate the retained witness or grant publication.
    pub(super) fn reconstruct_initial(
        &self, send: &[u8], principal: &str, admission_event: &str,
        binding: &Binding,
    ) -> Result<(crate::PreparationTurn, Vec<u8>), E> {
        let identity = &self.turn;
        let (prompt, _) = super::super::preparation_prompt::assemble(
            self.context.as_deref(), &self.instructions, self.plan.as_deref(), &self.data,
        )?;
        let turn = crate::PreparationTurn {
            id: identity.id.clone(), preparation_id: identity.preparation_id.clone(),
            status: "pending".into(), created_at: identity.created_at.clone(),
            revision: identity.revision, method_hash: identity.method_hash.clone(),
            provider: identity.provider.clone(), provider_digest: identity.provider_digest.clone(),
            request_hash: identity.request_hash.clone(), question: identity.question.clone(),
            prompt, context_mode: identity.context_mode.clone(), target: identity.target.clone(),
            project: self.project.clone().map(Box::new), model_route: identity.model_route.clone(),
            timeout_seconds: identity.timeout_seconds, timeout_maximum: identity.timeout_maximum,
            ..Default::default()
        };
        let native = native4_bytes(&Witness {
            send, principal, admission_event, receipt_binding: binding, turn: &turn,
            root: &self.root, nonce: &self.nonce, settings_digest: &self.settings_digest,
            provider_source: &self.provider_source, project: self.project.as_ref(),
            policy: &self.policy, monitor: None, context: self.context.as_deref(),
            instructions: &self.instructions, plan: self.plan.as_deref(), data: &self.data,
        })?;
        Ok((turn, native))
    }

    /// Check the actual prospective row and Native4 object using expected
    /// inputs from the retained producer. Linkage must be independently
    /// reconstructed from the original request by the caller. No I/O.
    pub(super) fn verify_substitute(
        &self, send: &[u8], principal: &str, admission_event: &str,
        binding: &Binding, turn: &crate::PreparationTurn, native: &[u8],
    ) -> Result<ExpectedCapture, E> {
        if TurnIdentity::from(turn) != self.turn {
            return Err(E::Refused("preparation-native4-witness-turn-mismatch"));
        }
        verify_native4(native, &Witness {
            send, principal, admission_event, receipt_binding: binding, turn,
            root: &self.root, nonce: &self.nonce, settings_digest: &self.settings_digest,
            provider_source: &self.provider_source, project: self.project.as_ref(),
            policy: &self.policy, monitor: None, context: self.context.as_deref(),
            instructions: &self.instructions, plan: self.plan.as_deref(), data: &self.data,
        })
    }
}

#[derive(serde::Serialize, Deserialize)]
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

/// Private candidate wire format. Keep nested values raw until their own
/// checks to preserve duplicate keys and exact provenance bytes.
#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureWire {
    capture_version: u32,
    preparation_id: String,
    source_revision: i64,
    provider: String,
    provider_source: String,
    request_level: String,
    target: String,
    context_mode: String,
    intent_reference: Box<RawValue>,
    settings_digest: String,
    prompt: String,
    provenance: Box<RawValue>,
}

/// Expected lineage derived only after checking the native object and turn.
/// Not a receipt, an authorization or evidence of current classification.
pub(super) struct ExpectedCapture {
    wire: CaptureWire,
    intent: swarm_protection_contract::DigestReference,
}

impl ExpectedCapture {
    /// Encode the private witness for an authorized caller only. Retains the
    /// verified manifest bytes and a typed Intent object. Encoding failures
    /// retain the cause and never produce an empty success. No storage IO.
    pub(super) fn encode(&self) -> Result<Vec<u8>, E> {
        crate::encode_model(&self.wire).map_err(|e| cause("preparation-capture2-encode", e))
    }

    /// Check a bounded raw capture against all eleven independently verified
    /// fields. Compare the intent by typed value and provenance byte for byte.
    /// No legacy retry, policy decision, change of authority or storage IO.
    pub(super) fn verify(&self, raw: &[u8]) -> Result<(), E> {
        use swarm_protection_contract::{DigestDomain, DigestReference};
        let mismatch = || E::Refused("preparation-capture2-mismatch");
        if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return Err(mismatch());
        }
        let candidate: CaptureWire =
            serde_json::from_slice(raw).map_err(|e| cause("preparation-capture2-invalid", e))?;
        let expected = &self.wire;
        if candidate.capture_version != 2
            || candidate.preparation_id != expected.preparation_id
            || candidate.source_revision != expected.source_revision
            || candidate.provider != expected.provider
            || candidate.provider_source != expected.provider_source
            || candidate.request_level != expected.request_level
            || candidate.target != expected.target
            || candidate.context_mode != expected.context_mode
            || candidate.settings_digest != expected.settings_digest
            || candidate.prompt != expected.prompt
            || candidate.provenance.get() != expected.provenance.get()
            || !candidate.intent_reference.get().starts_with('{')
        {
            return Err(mismatch());
        }
        let reference = DigestReference::from_json_for_domain(
            candidate.intent_reference.get().as_bytes(),
            DigestDomain::Intent,
        )
        .map_err(|e| cause("preparation-capture2-intent-invalid", e))?;
        if reference != self.intent {
            return Err(mismatch());
        }
        Ok(())
    }
}

/// Verify exactly one v4 object using a v2 send, receipt binding and manifest.
/// The SQL caller must select this version explicitly, preserve duplicate keys,
/// validate custody and transport policy, and refuse errors without historical
/// fallback. Returns expected capture fields for comparison with an independent
/// receipt. No IO, lookup, admission or dispatch.
pub(super) fn verify_native4(raw: &[u8], w: &Witness<'_>) -> Result<ExpectedCapture, E> {
    verified_inputs(raw, w).map(|(capture, _)| capture)
}

/// Return the verified typed intent alongside its capture so the receipt
/// uses identical input bytes without trusting a second request decoder.
/// Same failures as verify_native4. Neither value grants authority.
fn verified_inputs(
    raw: &[u8],
    w: &Witness<'_>,
) -> Result<(ExpectedCapture, crate::root_store::PreparationSend), E> {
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
    )?;
    // verify_record has already compared this join to the recomputed binding.
    let reference = swarm_protection_contract::parse_intent_join(&w.turn.request_hash)
        .map_err(|e| cause("preparation-capture2-join-invalid", e))?;
    let intent_reference = RawValue::from_string(reference.to_json())
        .map_err(|e| cause("preparation-capture2-intent-encode", e))?;
    Ok((
        ExpectedCapture {
            intent: reference,
            wire: CaptureWire {
                capture_version: 2,
                preparation_id: intent.preparation_id.clone(),
                source_revision: w.turn.revision,
                provider: intent.provider.clone(),
                provider_source: n.provider_source,
                request_level: n.request_level,
                target: intent.target.clone(),
                context_mode: intent.context_mode.clone(),
                intent_reference,
                settings_digest: n.settings_digest,
                prompt: w.turn.prompt.clone(),
                provenance: n.prompt_provenance,
            },
        },
        intent,
    ))
}

/// Wrap canonical producer bytes as a raw subdocument without re-encoding,
/// so every nested value keeps the exact bytes verified_inputs compares.
/// Parse failures retain their private cause and never emit partial output.
fn raw_subdocument(bytes: &[u8]) -> Result<Box<RawValue>, E> {
    serde_json::from_slice(bytes).map_err(|e| cause("preparation-native4-encode", e))
}

/// Canonical encoding of one trusted witness value as a raw subdocument,
/// through the same encoder matches_bytes compares against.
fn encoded_subdocument(value: &impl serde::Serialize) -> Result<Box<RawValue>, E> {
    let bytes =
        crate::encode_model(value).map_err(|e| cause("preparation-native4-encode", e))?;
    raw_subdocument(&bytes)
}

/// Build the private Native 4 bytes exclusively from captured data: the
/// witness fields, the captured send rederived through the linkage the
/// caller already verified, and the BF25 manifest reassembled from the
/// captured assembly inputs. No stored object, tested JSON or historical
/// format is ever a source. The existing reader is the only acceptance
/// gate: if verified_inputs refuses the candidate for this witness, no
/// bytes are returned. Performs no IO, storage, attestation, recording,
/// classification, dispatch or authority change and adds no public API;
/// the caller keeps input bounds, current rights, receipt custody and any
/// future persistence. Preparation for a SQL hookup, not a consumer.
pub(super) fn native4_bytes(w: &Witness<'_>) -> Result<Vec<u8>, E> {
    let (link, intent) = Linkage::from_envelope_with_intent(
        w.send,
        w.principal,
        w.admission_event,
        w.receipt_binding,
    )?;
    // The true producer's BF25 manifest, reassembled from the captured
    // assembly inputs; equality with the captured prompt is enforced by
    // the reader gate below, never assumed here.
    let (_, manifest) = assemble_prompt_bf25(w.context, w.instructions, w.plan, w.data)?;
    let binding = link
        .binding()
        .encode()
        .map_err(|e| cause("preparation-native4-encode", e))?;
    let n = Native4 {
        version: 4,
        root: encoded_subdocument(w.root)?,
        nonce: w.nonce.to_owned(),
        settings_digest: w.settings_digest.to_owned(),
        provider_source: w.provider_source.to_owned(),
        request_level: requested_level(&intent.level)?.into(),
        prompt_provenance: raw_subdocument(&manifest)?,
        admission_binding: raw_subdocument(&binding)?,
        project: encoded_subdocument(&w.project)?,
        policy: encoded_subdocument(w.policy)?,
        monitor: encoded_subdocument(&w.monitor)?,
    };
    let bytes = serde_json::to_vec(&n).map_err(|e| cause("preparation-native4-encode", e))?;
    // Refuse before any handover: the bytes leave only if the reader
    // accepts them for this exact witness.
    verified_inputs(&bytes, w).map(|_| bytes)
}

/// Reproduce the historical turn key, including its legacy truncation.
/// Only for locating or checking a previously validated send, never a grant.
fn legacy_id(intent: &super::PreparationSend) -> String {
    format!(
        "pt-{}",
        &super::hash(format!("{}\0{}", intent.preparation_id, intent.event_id).as_bytes())[..32]
    )
}

/// Compare an independently retained inner send to a proposed replay and
/// a turn already checked by the historical reader. Compare canonical bytes
/// before checking the legacy hash and the lossy display projection. Reject
/// missing, malformed or conflicting evidence without IO or data disclosure.
/// Caller must establish custody, Root, principal and admission event. The
/// returned linkage alone proves neither provenance nor permission to send.
fn verify_historical_intent(
    turn: &crate::PreparationTurn,
    original: Option<&[u8]>,
    proposed: &[u8],
    principal: &str,
    admission_event: &str,
) -> Result<Linkage, E> {
    let source = original.ok_or(E::Refused("preparation-original-intent-required"))?;
    let (_, old) = Linkage::prepare_with_intent(source, principal, admission_event)?;
    let (link, new) = Linkage::prepare_with_intent(proposed, principal, admission_event)?;
    let encode = |intent: &super::PreparationSend| {
        crate::encode_model(intent).map_err(|e| cause("preparation-send-encode", e))
    };
    let bytes = encode(&old)?;
    if bytes != encode(&new)?
        || turn.id != legacy_id(&old)
        || turn.request_hash != super::hash(&bytes)
        || turn.preparation_id != old.preparation_id
        || turn.provider != old.provider
        || Some(turn.revision) != old.expected_revision
        || turn.question != crate::text::trim_space(&old.message)
        || turn.context_mode != old.context_mode
        || turn.target != old.target
    {
        return Err(E::Refused("preparation-event-conflict"));
    }
    Ok(link)
}

/// Presence only. No variant grants a reservation, replay or dispatch.
pub(super) enum EventSlot {
    Empty,
    Historical,
    Current,
}

/// Inspect both physical names for one strictly validated inner send, inside
/// the caller's guarded immediate transaction. Require an actual writer on
/// main and look up keys there without starting or upgrading a transaction. SQLite errors propagate.
/// Writer state proves neither the original BEGIN mode nor caller authority.
/// Reject autocommit, inactive or read-only main snapshots, ambiguous
/// rows and foreign parents. Propagate SQL and statement cleanup failures.
/// The caller still owes Root, durable transition and exact request checks,
/// plus current reader authorization. No body read, mutation or provider IO.
pub(super) fn lookup_event(
    tx: &rusqlite::Connection,
    raw: &[u8],
    principal: &str,
    admission_event: &str,
) -> Result<EventSlot, E> {
    if tx.is_autocommit() {
        return Err(E::Refused("preparation-transaction-required"));
    }
    if tx.transaction_state(Some("main")).map_err(E::Sql)? != rusqlite::TransactionState::Write {
        return Err(E::Refused("preparation-main-writer-required"));
    }
    let (link, intent) = Linkage::prepare_with_intent(raw, principal, admission_event)?;
    let legacy = legacy_id(&intent);
    let mut stmt = tx
        .prepare("SELECT id,preparation_id FROM main.preparation_turns WHERE id IN (?1,?2)")
        .map_err(E::Sql)?;
    let result = (|| {
        let mut rows = stmt
            .query([legacy.as_str(), link.turn_id()])
            .map_err(E::Sql)?;
        let Some(row) = rows.next().map_err(E::Sql)? else {
            return Ok(EventSlot::Empty);
        };
        let id: String = row.get(0).map_err(E::Sql)?;
        let parent: String = row.get(1).map_err(E::Sql)?;
        if parent != intent.preparation_id || rows.next().map_err(E::Sql)?.is_some() {
            return Err(E::Refused("preparation-event-conflict"));
        }
        if id == legacy {
            Ok(EventSlot::Historical)
        } else if id == link.turn_id() {
            Ok(EventSlot::Current)
        } else {
            Err(E::Refused("preparation-event-conflict"))
        }
    })();
    super::finished(result, stmt.finalize().map_err(E::Sql))
}

/// Private inputs supplied together by the independent custodian. The
/// receipt binding covers the subject, admission event and captured intent.
/// Root is checked separately. Construction alone cannot prove custody.
#[derive(Clone, Copy)]
pub(super) struct HistoricalEvidence<'a> {
    pub root: &'a RootInstanceIdentity,
    pub context: Option<&'a str>,
    pub instructions: &'a str,
    pub plan: Option<&'a str>,
    pub data: &'a Value,
    pub original: &'a [u8],
    pub receipt_binding: &'a Binding,
}

/// Compare the connected store with retained directory and database handles
/// and the current project pathname before and after a private read. This
/// cannot detect a swap restored between observations or confine a peer.
/// A failed initial check skips the read. A failed
/// final check suppresses success and preserves any primary failure. The
/// caller owns the binding and guards. This grants no rights or transaction.
fn with_bound_root<T>(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    read: impl FnOnce(&RootInstanceIdentity) -> Result<T, E>,
) -> Result<T, E> {
    let expected = binding.instance()?;
    let observe = || {
        if store.instance()? != expected {
            return Err(E::Refused("preparation-root-instance-changed"));
        }
        super::super::material_path::verify_material_path(store, binding)
    };
    observe()?;
    let result = read(&expected);
    super::finished(result, observe())
}

/// Identity portion of one private transition entry. The outer receipt
/// must separately bind project, policy, source labels and inventory.
#[derive(serde::Serialize)]
struct MappingRow<'a> {
    root: &'a RootInstanceIdentity,
    principal: &'a str,
    preparation_id: &'a str,
    revision: i64,
    send_event: &'a str,
    admission_event: &'a str,
    admission_id: &'a str,
    provider: &'a str,
    provider_source: &'a str,
    old_turn: &'a str,
    old_request_hash: &'a str,
    new_turn: &'a str,
    new_intent: &'a str,
    prompt: Box<RawValue>,
}

/// Private projection from the verified row, never a dispatch or migration grant.
pub(super) struct HistoricalMapping {
    root: RootInstanceIdentity,
    old_turn: String,
    link: Linkage,
    bytes: Vec<u8>,
}

impl HistoricalMapping {
    /// Target key for comparison only. The historical turn remains in place.
    pub(super) fn turn_id(&self) -> &str {
        self.link.turn_id()
    }

    /// Borrow the canonical identity row for protected staging. Do not log it.
    pub(super) fn encoded(&self) -> &[u8] {
        &self.bytes
    }

    /// Compare bounded readback with the complete recomputed row. Reject even
    /// duplicate fields or alternate encodings. No IO or freshness guarantee.
    pub(super) fn verify_readback(&self, raw: &[u8]) -> Result<(), E> {
        if raw != self.encoded() {
            return Err(E::Refused("preparation-transition-mapping-mismatch"));
        }
        Ok(())
    }
}

/// Compare a nonempty, caller-bounded batch of independently derived rows
/// with protected readback for one retained Root. Reject duplicate historical
/// or target keys and require exact coverage independent of storage order.
/// No IO or grant. The caller must separately prove inventory completeness,
/// source custody, project, policy, transaction and freshness.
pub(super) fn verify_mapping_batch(
    binding: &crate::root_store::RootBinding,
    expected: &[&HistoricalMapping],
    stored: &[&[u8]],
) -> Result<(), E> {
    use std::collections::BTreeSet;
    let mismatch = || E::Refused("preparation-transition-mapping-mismatch");
    if expected.is_empty() || expected.len() != stored.len() {
        return Err(mismatch());
    }
    let root = binding.instance()?;
    let mut previous = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut remaining = BTreeSet::new();
    for row in expected {
        if row.root != root {
            return Err(E::Refused("preparation-root-instance-changed"));
        }
        if !previous.insert(row.old_turn.as_str())
            || !targets.insert(row.turn_id())
            || !remaining.insert(row.encoded())
        {
            return Err(mismatch());
        }
    }
    for &bytes in stored {
        if !remaining.remove(bytes) {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// One bounded input for the pre-cutover inventory. The caller authenticates
/// the subject and verifies independent custody before presenting the send.
pub(super) struct HistoricalInput<'a> {
    pub evidence: HistoricalEvidence<'a>,
    pub proposed: &'a [u8],
    pub principal: &'a str,
    pub admission_event: &'a str,
}

/// Bounded private readback for one preparation. The caller must check
/// the actor and supply independently stored rows and expected revisions.
pub(super) struct HistoricalReadback<'a> {
    pub policy_revision: u64,
    pub trust_revision: i64,
    pub mappings: &'a [&'a [u8]],
    pub groups: &'a [Vec<Vec<u8>>],
}

/// Private result of a successful historical comparison. It binds the
/// observed Root, project, preparation, reader, complete policy history,
/// mappings and attribution groups. It is not a published receipt, independent
/// anchor or write authority. Keep these bytes under the existing custody.
pub(super) struct HistoricalProjection {
    bytes: Vec<u8>,
}
impl HistoricalProjection {
    /// Borrow the exact local projection for a future authorized destination.
    pub(super) fn encoded(&self) -> &[u8] {
        &self.bytes
    }

    /// Technical content address for private staging, not a BF25 digest domain
    /// or cryptographic authorization proof. Exact bytes are checked separately.
    fn filename(&self) -> String {
        format!("bf25-transition-{}.receipt", super::hash(self.encoded()))
    }

    /// Read only the exact framed candidate from the retained Root directory.
    /// Caller holds the transaction and Trust guard. Storage errors retain
    /// their cause; absence cannot fall back to a newly computed projection.
    fn verify_stored(&self, binding: &crate::root_store::RootBinding) -> Result<(), E> {
        match binding.directory().read_native_receipt(&self.filename()) {
            Ok(raw) => self.verify_readback(&raw),
            Err(e) if e.operation == crate::local_storage::LocalStorageOperation::OpenFile
                && e.cleanup.is_none() && crate::root_store::absent(&e) =>
                Err(E::Refused("preparation-transition-projection-not-found")),
            Err(e) => Err(E::Storage(e)),
        }
    }

    /// Compare a bounded independent readback with the exact projection.
    /// No freshness, custody, persistence or authority is established here.
    pub(super) fn verify_readback(&self, raw: &[u8]) -> Result<(), E> {
        if raw != self.encoded() {
            return Err(E::Refused("preparation-transition-projection-mismatch"));
        }
        Ok(())
    }
}

/// Encode only inputs already matched inside the guarded transaction.
/// Normalize mapping order, since mapping coverage is set-valued; preserve
/// the verified revision and attribution ordering. No write or new digest.
fn encode_historical_projection(
    root: &RootInstanceIdentity,
    project: &[u8],
    preparation: &str,
    reader: &str,
    history: &crate::trust::confidentiality::Record,
    stored: &HistoricalReadback<'_>,
) -> Result<HistoricalProjection, E> {
    let parse = |raw: &[u8]| -> Result<Box<RawValue>, E> {
        serde_json::from_slice(raw).map_err(|e| cause("preparation-transition-projection-invalid", e))
    };
    let mut mappings = stored.mappings.to_vec();
    mappings.sort_unstable();
    let mappings = mappings.into_iter().map(parse).collect::<Result<Vec<_>, _>>()?;
    let groups = stored.groups.iter().map(|group| {
        group.iter().map(|row| parse(row)).collect::<Result<Vec<_>, E>>()
    }).collect::<Result<Vec<_>, E>>()?;
    #[derive(serde::Serialize)]
    struct Wire<'a> {
        version: u32,
        root: &'a RootInstanceIdentity,
        project: &'a [u8],
        preparation: &'a str,
        reader: &'a str,
        policy_revision: u64,
        trust_revision: i64,
        policy_history: &'a crate::trust::confidentiality::Record,
        mappings: Vec<Box<RawValue>>,
        groups: Vec<Vec<Box<RawValue>>>,
    }
    let bytes = serde_json::to_vec(&Wire {
        version: 1,
        root,
        project,
        preparation,
        reader,
        policy_revision: stored.policy_revision,
        trust_revision: stored.trust_revision,
        policy_history: history,
        mappings,
        groups,
    }).map_err(|e| cause("preparation-transition-projection-encode", e))?;
    Ok(HistoricalProjection { bytes })
}

/// Compare historical evidence under a shared Trust lock followed by an
/// immediate SQL transaction. Supply the trusted authentication source and
/// independently expected current reader, distinct from historical subjects.
/// Caller supplies an authorized writable Root
/// with no existing Trust reservation or transaction. The lock file may be
/// created. Always roll back this comparison and close the lock, retaining
/// cleanup failures. No application write, dispatch or authorization grant.
pub(super) fn verify_historical_readback(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    preparation: &str,
    inputs: &[HistoricalInput<'_>],
    source: crate::trust::authentication::Source<'_>,
    expected_reader: &str,
    stored: HistoricalReadback<'_>,
) -> Result<HistoricalProjection, E> {
    verify_historical_guarded(store, binding, preparation, inputs, source, expected_reader, stored, false)
}

/// Require a locally retained framed projection in addition to the fresh
/// historical comparison, under the same reader authentication, Trust lock
/// and immediate SQL transaction. No publication or independent retention
/// is established; missing or changed bytes refuse before returning output.
pub(super) fn verify_historical_stored(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    preparation: &str,
    inputs: &[HistoricalInput<'_>],
    source: crate::trust::authentication::Source<'_>,
    expected_reader: &str,
    stored: HistoricalReadback<'_>,
) -> Result<HistoricalProjection, E> {
    verify_historical_guarded(store, binding, preparation, inputs, source, expected_reader, stored, true)
}

/// Share the existing rollback, lock and Root checks. The fixed entry point
/// selects whether a retained frame is required, never a caller policy field.
fn verify_historical_guarded(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    preparation: &str,
    inputs: &[HistoricalInput<'_>],
    source: crate::trust::authentication::Source<'_>,
    expected_reader: &str,
    stored: HistoricalReadback<'_>,
    require_stored: bool,
) -> Result<HistoricalProjection, E> {
    if !store.writable {
        return Err(E::Refused("root-read-only"));
    }
    if !store.db.is_autocommit() {
        return Err(E::Refused("preparation-transaction-already-active"));
    }
    with_bound_root(store, binding, |_| {
        let lock = store.directory.reserve_trust(false).map_err(E::Storage)?;
        let result = (|| {
            let mut tx = rusqlite::Transaction::new_unchecked(
                &store.db,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(E::Sql)?;
            let checked = verify_historical_readback_in_tx(
                store, binding, preparation, inputs, source, expected_reader, stored,
            ).and_then(|projection| {
                if require_stored {
                    projection.verify_stored(binding)?;
                }
                Ok(projection)
            });
            // Preserve the explicit rollback failure without a silent retry on Drop.
            tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            super::finished(checked, tx.rollback().map_err(E::Sql))
        })();
        super::finished(result, lock.close().map_err(E::Storage))
    })
}

/// Recompute the SQL inventory and compare both readbacks under the caller's
/// immediate transaction. Reject invalid or unsupported Trust state and stale
/// revisions before row access. Read bounded Trust bytes from the bound
/// directory without bootstrapping a missing file. The caller must already
/// hold the Trust lock. Authenticate the expected reader against the same
/// state before accessing turns. Recheck Root identity after group validation.
/// No disclosure, grant, persistent write or proof of custody of the inputs.
fn verify_historical_readback_in_tx(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    preparation: &str,
    inputs: &[HistoricalInput<'_>],
    source: crate::trust::authentication::Source<'_>,
    expected_reader: &str,
    stored: HistoricalReadback<'_>,
) -> Result<HistoricalProjection, E> {
    use super::super::trust_store::{MAX_STATE, STATE};
    with_bound_root(store, binding, |root| {
        let bytes = store
            .directory
            .read_bounded(STATE, MAX_STATE)
            .map_err(E::Storage)?;
        let failure = |e| E::Trust(Box::new(e));
        let state = crate::trust::state::State::decode(&bytes).map_err(failure)?;
        state.validate().map_err(failure)?;
        state.require_supported().map_err(failure)?;
        let reader = crate::trust::authentication::authenticated(&state, source).map_err(failure)?;
        if expected_reader.is_empty() || reader.subject != expected_reader {
            return Err(failure(crate::trust::TrustError::Authorization));
        }
        super::super::preparation_admission::current(
            &state,
            stored.policy_revision,
            stored.trust_revision,
        )?;
        let history = state
            .confidentiality
            .as_ref()
            .ok_or(E::Refused("blp-policy-required"))?;
        let preview = verify_historical_inventory_in_tx(
            store,
            binding,
            preparation,
            inputs,
            stored.mappings,
            history,
        )?;
        preview.verify(stored.groups)?;
        encode_historical_projection(
            root, store.root.as_os_str().as_encoded_bytes(), preparation,
            &reader.subject, history, &stored,
        )
    })
}

/// Verify a nonempty all-v3 preparation against its complete main-table ID
/// set under the caller's guarded immediate transaction. Recompute every row
/// on that connection, then compare independently read mapping bytes. Reject
/// foreign preparations before row access, missing or extra IDs and stale
/// projections. Preserve SQL, finalization and binding errors. No writes,
/// dispatch, grant, or guarantee about other preparations or external files.
/// Project the union of validated slices against caller-authenticated history
/// for this Root path only. Return private revision groups, including withdrawals.
/// Reject missing or ambiguous labels. Caller bounds total prompt bytes and
/// must verify stored groups separately before relying on any correspondence.
fn verify_historical_inventory_in_tx<'h>(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    preparation: &str,
    inputs: &[HistoricalInput<'_>],
    stored: &[&[u8]],
    history: &'h crate::trust::confidentiality::Record,
) -> Result<crate::trust::confidentiality::slice_v2::HistoricalPreview<'h>, E> {
    let mismatch = || E::Refused("preparation-transition-inventory-mismatch");
    if inputs.is_empty() || inputs.len() != stored.len() {
        return Err(mismatch());
    }
    with_bound_root(store, binding, |root| {
        let mut rows = Vec::new();
        let mut prompts = Vec::new();
        for input in inputs {
            let intent = super::validated_send(input.proposed)?;
            if intent.preparation_id != preparation {
                return Err(mismatch());
            }
            let (original, receipt) = super::super::preparation_admission::custody::original(
                store, input.principal, preparation, input.admission_event,
            )?;
            let supplied = super::validated_send(input.evidence.original)?;
            let retained = super::validated_send(original.as_bytes())?;
            if crate::encode_model(&supplied).map_err(|e| cause("preparation-send-encode", e))?
                != crate::encode_model(&retained).map_err(|e| cause("preparation-send-encode", e))?
            {
                return Err(E::Refused("preparation-event-conflict"));
            }
            let (mapping, prompt) = historical_row_and_prompt(
                &store.db,
                root,
                Some(HistoricalEvidence { original: original.as_bytes(), ..input.evidence }),
                input.proposed,
                input.principal,
                input.admission_event,
                Some(&receipt.captured),
            )?;
            rows.push(mapping);
            prompts.push(prompt);
        }
        let expected: Vec<_> = rows.iter().collect();
        verify_mapping_batch(binding, &expected, stored)?;
        let mut remaining: std::collections::BTreeSet<_> =
            rows.iter().map(|row| row.old_turn.as_str()).collect();
        let mut statement = store
            .db
            .prepare("SELECT id FROM main.preparation_turns WHERE preparation_id=?1")
            .map_err(E::Sql)?;
        let result = (|| {
            let mut ids = statement.query([preparation]).map_err(E::Sql)?;
            while let Some(row) = ids.next().map_err(E::Sql)? {
                let id: String = row.get(0).map_err(E::Sql)?;
                if !remaining.remove(id.as_str()) {
                    return Err(mismatch());
                }
            }
            if !remaining.is_empty() {
                return Err(mismatch());
            }
            Ok(())
        })();
        super::finished(result, statement.finalize().map_err(E::Sql))?;
        let mut slices = Vec::new();
        for (text, manifest) in &prompts {
            slices.extend(manifest.verified_slices(text)?);
        }
        crate::trust::confidentiality::slice_v2::project(
            history,
            store.root.as_os_str().as_encoded_bytes(),
            slices,
        )
    })
}

/// Bind a historical lookup to the caller's open Root and its own main
/// writer transaction. The expected identity comes from a retained binding.
/// Observe both descriptors before and after the read, retaining paired
/// failures. No transaction is started and no identity grants custody,
/// authorization, durable transition or permission to dispatch.
pub(super) fn historical_link_in_tx(
    store: &crate::root_store::RootStore,
    binding: &crate::root_store::RootBinding,
    evidence: Option<HistoricalEvidence<'_>>,
    proposed: &[u8],
    principal: &str,
    admission_event: &str,
) -> Result<HistoricalMapping, E> {
    with_bound_root(store, binding, |expected| {
        compare_historical_row(
            &store.db,
            expected,
            evidence,
            proposed,
            principal,
            admission_event,
        )
    })
}

/// Read an existing native v3 turn under the caller's guarded immediate
/// transaction. Require one historical slot, the original private send and
/// a matching binding and Root. A missing v3 envelope, inconsistent provider
/// or different request fails closed. No turn, status or prompt is returned.
/// The framed message must also match before deriving the mapping.
/// This checks identity only, not eligibility, source custody, transition
/// durability, reader rights or delivery. Never create or reserve on failure.
fn compare_historical_row(
    tx: &rusqlite::Connection,
    root: &RootInstanceIdentity,
    evidence: Option<HistoricalEvidence<'_>>,
    proposed: &[u8],
    principal: &str,
    admission_event: &str,
) -> Result<HistoricalMapping, E> {
    historical_row_and_prompt(tx, root, evidence, proposed, principal, admission_event, None)
        .map(|(mapping, _)| mapping)
}

/// Apply the same row checks and retain the exact SQL prompt with the
/// reconstructed manifest for transaction-local projection only. Never log
/// or serialize this pair. Propagate identity, decoding and assembly errors.
fn historical_row_and_prompt(
    tx: &rusqlite::Connection,
    root: &RootInstanceIdentity,
    evidence: Option<HistoricalEvidence<'_>>,
    proposed: &[u8],
    principal: &str,
    admission_event: &str,
    admitted: Option<&super::AdmissionCapture>,
) -> Result<
    (
        HistoricalMapping,
        (String, super::super::preparation_prompt::Manifest),
    ),
    E,
> {
    if !matches!(
        lookup_event(tx, proposed, principal, admission_event)?,
        EventSlot::Historical
    ) {
        return Err(E::Refused("preparation-historical-turn-required"));
    }
    let intent = super::validated_send(proposed)?;
    let (turn, native, body) = super::record_with_body(tx, &legacy_id(&intent))?;
    let native = native.ok_or(E::Refused("preparation-call-private-invalid"))?;
    if &native.root != root {
        return Err(E::Refused("preparation-root-instance-changed"));
    }
    if native.version != 3
        || native.provider_source.is_empty()
        || native.provider_source != turn.provider_digest
        || native.request_level != requested_level(&intent.level)?
    {
        return Err(E::Refused("preparation-event-conflict"));
    }
    native
        .prompt_provenance
        .as_ref()
        .ok_or(E::Refused("blp-preparation-provenance-required"))?
        .verify_user_message(&turn.prompt, &intent.message)?;
    let evidence = evidence.ok_or(E::Refused("preparation-original-intent-required"))?;
    if evidence.root != root {
        return Err(E::Refused("preparation-root-instance-changed"));
    }
    let link = verify_historical_intent(
        &turn,
        Some(evidence.original),
        proposed,
        principal,
        admission_event,
    )?;
    if link.binding() != evidence.receipt_binding {
        return Err(E::Refused("preparation-event-conflict"));
    }
    // Preserve the stored manifest token. Re-encoding a parsed manifest
    // would hide a substituted representation before the byte comparison.
    #[derive(Deserialize)]
    struct StoredRow<'a> {
        #[serde(rename = "_native", borrow)]
        native: StoredNative<'a>,
    }
    #[derive(Deserialize)]
    struct StoredNative<'a> {
        #[serde(borrow)]
        prompt_provenance: &'a RawValue,
    }
    let stored: StoredRow<'_> =
        serde_json::from_slice(&body).map_err(|e| cause("preparation-call-private-invalid", e))?;
    let witness = super::super::preparation_prompt::historical_witness(
        stored.native.prompt_provenance.get().as_bytes(),
        &turn.prompt,
        evidence.context,
        evidence.instructions,
        evidence.plan,
        evidence.data,
    )?;
    // Inventory callers always supply the separately retained capture.
    // The isolated identity-only helper cannot establish producer custody.
    if let Some(capture) = admitted {
        if capture.prompt != turn.prompt
            || capture.provider_source != native.provider_source
            || capture.settings_digest != native.settings_digest
            || crate::encode_model(&capture.provenance)
                .map_err(|e| cause("preparation-historical-manifest-encode", e))?
                != stored.native.prompt_provenance.get().as_bytes()
        {
            return Err(E::Refused("preparation-event-conflict"));
        }
    }
    let mapping = MappingRow {
        root,
        principal,
        preparation_id: &turn.preparation_id,
        revision: turn.revision,
        send_event: &intent.event_id,
        admission_event,
        admission_id: link.binding().admission_id(),
        provider: &turn.provider,
        provider_source: &native.provider_source,
        old_turn: &turn.id,
        old_request_hash: &turn.request_hash,
        new_turn: link.turn_id(),
        new_intent: link.join(),
        prompt: receipt::reference(
            swarm_protection_contract::DigestDomain::Prompt,
            &[turn.prompt.as_bytes()],
        )?,
    };
    let bytes = crate::encode_model(&mapping)
        .map_err(|e| cause("preparation-transition-mapping-encode", e))?;
    Ok((
        HistoricalMapping {
            root: root.clone(),
            old_turn: turn.id,
            link,
            bytes,
        },
        (turn.prompt, witness),
    ))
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
    fn native4_build_matches_reader_from_witness() {
        with_fixture(|valid, w| {
            // Built exclusively from the witness; no tested JSON is a source.
            let built = native4_bytes(w).unwrap();
            let expected = verify_native4(&built, w).unwrap();
            let original = WitnessSource::capture(w).unwrap();
            let encoded = crate::encode_model(&original).unwrap();
            let retained: WitnessSource = serde_json::from_slice(&encoded).unwrap();
            let reconstructed = retained.verify_substitute(
                w.send, w.principal, w.admission_event, w.receipt_binding, w.turn, &built,
            ).unwrap();
            assert_eq!(expected.encode().unwrap(), reconstructed.encode().unwrap());
            let (initial, rebuilt) = retained.reconstruct_initial(
                w.send, w.principal, w.admission_event, w.receipt_binding,
            ).unwrap();
            assert!(TurnIdentity::from(&initial) == TurnIdentity::from(w.turn));
            assert_eq!(initial.prompt, w.turn.prompt);
            assert_eq!(rebuilt, built);
            let mut changed_turn = w.turn.clone();
            changed_turn.method_hash = "substituted".into();
            assert!(matches!(retained.verify_substitute(
                w.send, w.principal, w.admission_event, w.receipt_binding, &changed_turn, &built,
            ), Err(E::Refused("preparation-native4-witness-turn-mismatch"))));
            let mut changed_source: WitnessSource = serde_json::from_slice(&encoded).unwrap();
            changed_source.instructions.push_str(" substituted");
            assert!(changed_source.verify_substitute(
                w.send, w.principal, w.admission_event, w.receipt_binding, w.turn, &built,
            ).is_err());
            // Reading the historical fixture bytes yields the same capture.
            let raw = serde_json::to_vec(&valid).unwrap();
            let from_fixture = verify_native4(&raw, w).unwrap();
            assert_eq!(expected.encode().unwrap(), from_fixture.encode().unwrap());
            // Full object agreement, key order aside.
            assert_eq!(
                serde_json::from_slice::<Value>(&built).unwrap(),
                serde_json::from_slice::<Value>(&raw).unwrap()
            );
            // The built bytes keep passing the reader, and the derived capture
            // keeps round-tripping through its own verifier.
            verify_native4(&built, w).unwrap();
            let capture = expected.encode().unwrap();
            expected.verify(&capture).unwrap();
        });
    }

    #[test]
    fn native4_build_refuses_modified_witness() {
        with_fixture(|valid, w| {
            let built = native4_bytes(w).unwrap();
            verify_native4(&built, w).unwrap();
            // A different admission event breaks the caller-verified linkage.
            let other = Linkage::prepare(
                br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#,
                "subject",
                "other",
            )
            .unwrap();
            assert!(native4_bytes(&Witness { receipt_binding: other.binding(), ..*w }).is_err());
            assert!(native4_bytes(&Witness { principal: "other", ..*w }).is_err());
            // Modified captured assembly inputs change the BF25 prompt.
            assert!(native4_bytes(&Witness { instructions: "other", ..*w }).is_err());
            // Empty captured marker: the reader refuses inside the builder.
            assert!(native4_bytes(&Witness { nonce: "", ..*w }).is_err());
            // Same admission key, different captured intent: the substituted
            // send fails the linkage equality, so no bytes are handed over.
            let intent = r#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"other"}"#;
            let substituted = Linkage::prepare(intent.as_bytes(), "subject", "admit").unwrap();
            let send = format!(
                r#"{{"version":2,"admission_id":"{}","intent":{intent}}}"#,
                substituted.binding().admission_id()
            );
            assert!(native4_bytes(&Witness {
                send: send.as_bytes(),
                receipt_binding: substituted.binding(),
                ..*w
            })
            .is_err());
            // A mutated captured turn also refuses, as in the reader tests.
            let mut turn = (*w.turn).clone();
            turn.question = "changed".into();
            assert!(native4_bytes(&Witness { turn: &turn, ..*w }).is_err());
            // The reader refuses the same witness modifications on built bytes.
            assert!(verify_native4(&built, &Witness { instructions: "other", ..*w }).is_err());
            assert!(verify_native4(&built, &Witness { receipt_binding: other.binding(), ..*w }).is_err());
            assert!(verify_native4(&built, &Witness { principal: "other", ..*w }).is_err());
            // The untouched witness still builds and verifies afterwards.
            verify_native4(&native4_bytes(w).unwrap(), w).unwrap();
            verify_native4(&serde_json::to_vec(&valid).unwrap(), w).unwrap();
        });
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
            assert!(verify_native4(
                &raw,
                &Witness {
                    principal: "other",
                    ..*w
                }
            )
            .is_err());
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
                let error = verify_native4(&changed, w)
                    .err()
                    .expect("substitution must fail");
                assert!(!error.to_string().contains("private-marker"));
                valid.insert(key.into(), old);
                verify_native4(&serde_json::to_vec(&valid).unwrap(), w).unwrap();
            }
        });
    }
    #[test]
    fn capture2_refuses_missing_null_and_duplicate_fields() {
        with_fixture(|valid, w| {
            let expected = verify_native4(&serde_json::to_vec(&valid).unwrap(), w).unwrap();
            let raw = expected.encode().unwrap();
            expected.verify(&raw).unwrap();

            // RawValue keeps nested values byte-identical when we rebuild the object.
            let base: Fixture = serde_json::from_slice(&raw).unwrap();

            expected
                .verify(&serde_json::to_vec(&base).unwrap())
                .unwrap();
            const FIELDS: [&str; 12] = [
                "capture_version",
                "preparation_id",
                "source_revision",
                "provider",
                "provider_source",
                "request_level",
                "target",
                "context_mode",
                "intent_reference",
                "settings_digest",
                "prompt",
                "provenance",
            ];

            for field in FIELDS {
                let mut missing: Fixture = serde_json::from_slice(&raw).unwrap();
                assert!(
                    missing.remove(field).is_some(),
                    "{field} absent from fixture"
                );
                assert!(
                    expected
                        .verify(&serde_json::to_vec(&missing).unwrap())
                        .is_err(),
                    "missing {field} was accepted"
                );

                let mut nulled = missing;
                nulled.insert(
                    field.to_string(),
                    RawValue::from_string("null".to_string()).unwrap(),
                );
                assert!(
                    expected
                        .verify(&serde_json::to_vec(&nulled).unwrap())
                        .is_err(),
                    "null {field} was accepted"
                );
            }

            // "\u0063apture_version" unescapes to "capture_version": a duplicate key
            // invisible to byte-level matching. Injected right after the top-level '{'.
            let brace = raw
                .iter()
                .position(|&b| b == b'{')
                .expect("capture2 encodes as a JSON object");
            let injected: &[u8] = br#""\u0063apture_version":2,"#;
            let duplicated: Vec<u8> = [&raw[..=brace], injected, &raw[brace + 1..]].concat();
            assert!(
                expected.verify(&duplicated).is_err(),
                "escaped duplicate capture_version was accepted"
            );

            let mut positional: Fixture = serde_json::from_slice(&raw).unwrap();
            let intent: Value = serde_json::from_str(positional["intent_reference"].get()).unwrap();
            let array = serde_json::json!([
                intent["version"],
                intent["algorithm"],
                intent["domain"],
                intent["value"]
            ]);
            positional.insert(
                "intent_reference".into(),
                RawValue::from_string(array.to_string()).unwrap(),
            );
            assert!(expected
                .verify(&serde_json::to_vec(&positional).unwrap())
                .is_err());
            assert!(serde_json::from_slice::<Value>(&duplicated).is_ok());
            // Recovery: after all refusals the verifier still accepts the pristine encoding.
            expected.verify(&raw).unwrap();
        });
    }
    #[test]
    fn capture2_checks_all_eleven_components_and_recovers() {
        with_fixture(|valid, w| {
            let expected = verify_native4(&serde_json::to_vec(&valid).unwrap(), w).unwrap();
            let raw = expected.encode().unwrap();
            expected.verify(&raw).unwrap();
            let mut fields: Fixture = serde_json::from_slice(&raw).unwrap();
            assert_eq!(fields.len(), 12);
            // Keep both replacement witnesses internally valid. A different
            // admitted intention or another manifest is still not this capture.
            let other=Linkage::prepare(br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"changed"}"#,"subject","admit").unwrap();
            let reference = swarm_protection_contract::parse_intent_join(other.join())
                .unwrap()
                .to_json();
            let (_, manifest) = assemble_prompt_bf25(None, "different", None, w.data).unwrap();
            let manifest = std::str::from_utf8(&manifest).unwrap();
            for (key, value) in [
                ("capture_version", "1"),
                ("preparation_id", r#""other""#),
                ("source_revision", "2"),
                ("provider", r#""api-other""#),
                ("provider_source", r#""new-source""#),
                ("request_level", r#""standard""#),
                ("target", r#""brief""#),
                ("context_mode", r#""recent""#),
                ("intent_reference", reference.as_str()),
                ("settings_digest", r#""new-settings""#),
                ("prompt", r#""private-marker""#),
                ("provenance", manifest),
            ] {
                let original = fields
                    .insert(key.into(), RawValue::from_string(value.into()).unwrap())
                    .unwrap();
                assert_ne!(original.get(), value);
                let error = expected
                    .verify(&serde_json::to_vec(&fields).unwrap())
                    .unwrap_err();
                assert!(matches!(error, E::Refused("preparation-capture2-mismatch")));
                fields.insert(key.into(), original);
                expected
                    .verify(&serde_json::to_vec(&fields).unwrap())
                    .unwrap();
            }
        });
    }
    use super::receipt::{ExpectedReceipt, Snapshot};
    use swarm_confidentiality::{Classification, Level, Policy};

    /// Inert one-level policy with one subject. No live authority involved.
    fn fixture_policy() -> Policy {
        Policy {
            schema_version: 1,
            levels: vec![Level {
                id: "internal".into(),
                name_fr: "Interne".into(),
                name_en: "Internal".into(),
            }],
            compartments: vec![],
            clearances: BTreeMap::from([(
                "subject".into(),
                Classification {
                    level: "internal".into(),
                    compartments: vec![],
                },
            )]),
            preparation_quarantine: false,
            provider_internet_denied: false,
        }
    }

    /// Exercise all fixture slices with the same label, then deny the last one
    /// and a stale Trust snapshot before allowing recovery.
    fn with_receipt(f: impl FnOnce(&ExpectedReceipt)) {
        with_fixture(|native, w| {
            let raw = serde_json::to_vec(&native).unwrap();
            let policy = fixture_policy();
            let state = Snapshot {
                policy: &policy,
                revision: 1,
                entry_trust_revision: 2,
                trust_revision: 2,
            };
            let label = policy.clearances["subject"].clone();
            let mut rows = BTreeMap::new();
            let mut count = 0;
            let expected = ExpectedReceipt::derive(&raw, w, &state, |idx, r| {
                assert_eq!(idx, count);
                assert!(r.domain() == swarm_protection_contract::DigestDomain::Slice);
                rows.insert(r.to_json(), slice_row(*r, 1, "internal"));
                count += 1;
                Ok(label.clone())
            })
            .unwrap();
            let manifest: Value = serde_json::from_str(native["prompt_provenance"].get()).unwrap();
            assert_eq!(count, manifest["parts"].as_array().unwrap().len());
            assert!(count > 1);
            let records: Vec<_> = rows.values().map(String::as_bytes).collect();
            let index = SliceIndex::history([(&policy, 1, &records[..])]).unwrap();
            let indexed = ExpectedReceipt::derive_indexed(&raw, w, &state, b"/p", &index).unwrap();
            expected.verify(&indexed.encode().unwrap()).unwrap();
            assert!(matches!(
                ExpectedReceipt::derive_indexed(&raw, w, &state, b"/q", &index),
                Err(E::Refused("blp-classification-required"))
            ));
            let partial = SliceIndex::history([(&policy, 1, &records[1..])]).unwrap();
            assert!(matches!(
                ExpectedReceipt::derive_indexed(&raw, w, &state, b"/p", &partial),
                Err(E::Refused("blp-classification-required"))
            ));
            expected
                .verify(
                    &ExpectedReceipt::derive_indexed(&raw, w, &state, b"/p", &index)
                        .unwrap()
                        .encode()
                        .unwrap(),
                )
                .unwrap();
            let missing = ExpectedReceipt::derive(&raw, w, &state, |idx, _| {
                if idx + 1 == count {
                    Err(E::Refused("blp-classification-required"))
                } else {
                    Ok(label.clone())
                }
            });
            assert!(matches!(
                missing,
                Err(E::Refused("blp-classification-required"))
            ));
            let stale = Snapshot {
                trust_revision: 3,
                ..state
            };
            assert!(matches!(
                ExpectedReceipt::derive(&raw, w, &stale, |_, _| unreachable!()),
                Err(E::Refused("blp-policy-stale"))
            ));
            let recovered =
                ExpectedReceipt::derive(&raw, w, &state, |_, _| Ok(label.clone())).unwrap();
            expected.verify(&recovered.encode().unwrap()).unwrap();
            f(&expected);
        });
    }

    #[test]
    fn receipt2_binds_policy_request_and_classification() {
        with_receipt(|expected| {
            let raw = expected.encode().unwrap();
            expected.verify(&raw).unwrap();
            let mut fields: Fixture = serde_json::from_slice(&raw).unwrap();
            let policy = fields["policy_reference"].get().to_owned();
            let request = fields["request_reference"].get().to_owned();
            for (key, value) in [
                ("schema_version", "1"),
                ("event_id", r#""other""#),
                ("principal", r#""other""#),
                ("trust_revision", "3"),
                ("policy_revision", "2"),
                ("root", r#"{"directory":[1,2],"database":[3,5]}"#),
                ("policy_reference", request.as_str()),
                ("request_reference", policy.as_str()),
                ("classification", r#"{"level":"other","compartments":[]}"#),
                ("admission_id", r#""ba-legacy""#),
            ] {
                let original = fields
                    .insert(key.into(), RawValue::from_string(value.into()).unwrap())
                    .unwrap();
                assert_ne!(original.get(), value);
                assert!(matches!(
                    expected.verify(&serde_json::to_vec(&fields).unwrap()),
                    Err(E::Refused("preparation-receipt2-mismatch"))
                ));
                fields.insert(key.into(), original);
            }
            let mut capture: Fixture = serde_json::from_str(fields["captured"].get()).unwrap();
            capture.insert(
                "source_revision".into(),
                RawValue::from_string("2".into()).unwrap(),
            );
            fields.insert(
                "captured".into(),
                RawValue::from_string(serde_json::to_string(&capture).unwrap()).unwrap(),
            );
            assert!(matches!(
                expected.verify(&serde_json::to_vec(&fields).unwrap()),
                Err(E::Refused("preparation-capture2-mismatch"))
            ));
            expected.verify(&raw).unwrap();
        });
    }
    #[test]
    fn receipt2_rejects_malformed_and_replays_original() {
        const KEYS: [&str; 11] = [
            "schema_version",
            "admission_id",
            "event_id",
            "principal",
            "root",
            "trust_revision",
            "policy_revision",
            "policy_reference",
            "request_reference",
            "classification",
            "captured",
        ];

        with_receipt(|expected| {
            // Positive control: the receipt's own encoding must verify.
            let raw: Vec<u8> = expected.encode().unwrap();
            expected.verify(&raw).unwrap();

            let must_reject = |bytes: &[u8]| assert!(expected.verify(bytes).is_err());
            // A missing key must be refused, for every required field.
            for key in KEYS {
                let mut fixture: Fixture = serde_json::from_slice(&raw).unwrap();
                assert!(
                    fixture.remove(key).is_some(),
                    "encoded receipt lacks `{key}`"
                );
                must_reject(&serde_json::to_vec(&fixture).unwrap());
            }

            // A null value must be refused, for every required field.
            for key in KEYS {
                let mut fixture: Fixture = serde_json::from_slice(&raw).unwrap();
                fixture.insert(
                    key.to_owned(),
                    RawValue::from_string("null".to_owned()).unwrap(),
                );
                must_reject(&serde_json::to_vec(&fixture).unwrap());
            }

            // Escaped duplicate `schema_version`: "\u0073chema_version" decodes to the
            // same member name, so this is a duplicate key and must be refused —
            // even if the repeated value is identical.
            let mut fixture: Fixture = serde_json::from_slice(&raw).unwrap();
            fixture.remove("schema_version");
            let rest = serde_json::to_string(&fixture).unwrap();
            let duplicated = format!(
                "{{\"schema_version\":2,\"\\u0073chema_version\":2,{}}}",
                &rest[1..rest.len() - 1]
            );
            assert!(serde_json::from_str::<Value>(&duplicated).is_ok());
            must_reject(duplicated.as_bytes());

            // Recovery: the untouched original bytes still verify afterwards.
            expected.verify(&raw).unwrap();
        });
    }
    #[test]
    fn receipt2_refuses_wrong_name_and_recovers() {
        with_receipt(|expected| {
            let valid = expected.filename().unwrap();
            let bytes = expected.encode().unwrap();
            expected.verify_named(&valid, &bytes).unwrap();
            let mut other = valid.clone().into_bytes();
            let i = "blp-admission-v2-".len();
            other[i] = if other[i] == b'A' { b'B' } else { b'A' };
            let other = String::from_utf8(other).unwrap();
            assert!(swarm_protection_contract::parse_receipt_name(&other).is_ok());
            for name in [
                other,
                format!("./{valid}"),
                format!("dir/{valid}"),
                valid.to_uppercase(),
            ] {
                assert!(matches!(
                    expected.verify_named(&name, &bytes),
                    Err(E::Refused("preparation-receipt2-name"))
                ));
                expected.verify_named(&valid, &bytes).unwrap();
            }
        });
    }

    const ADMISSION_REQUEST: &str = r#"{"schema_version":2,"event_id":"admit","expected_revision":1,"expected_trust_revision":2,"intent":{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}}"#;

    #[test]
    fn request2_matches_receipt_and_refuses_invalid_inputs() {
        with_receipt(|expected| {
            let policy = fixture_policy();
            let state = Snapshot {
                policy: &policy,
                revision: 1,
                entry_trust_revision: 2,
                trust_revision: 2,
            };
            let raw = ADMISSION_REQUEST;
            let fields: Fixture = serde_json::from_slice(&expected.encode().unwrap()).unwrap();
            let fields_intent = raw
                .split_once("\"intent\":")
                .unwrap()
                .1
                .strip_suffix('}')
                .unwrap();
            let check = || {
                let (link, r) = state.prepare_request(raw.as_bytes(), "subject").unwrap();
                assert!(r.get() == fields["request_reference"].get());
                let id: String = serde_json::from_str(fields["admission_id"].get()).unwrap();
                assert!(link.binding().admission_id() == id);
            };
            check();
            for bad in [
                raw.replace("schema_version\":2", "schema_version\":1"),
                raw.replace("expected_trust_revision\":2", "expected_trust_revision\":3"),
                raw.replacen("expected_revision\":1", "expected_revision\":2", 1),
                raw.replace("\"admit\"", "\"admit\",\"event_id\":\"admit\""),
                raw.replace("\"hello\"", "\"hello\",\"message\":\"hello\""),
                raw.replace("\"intent\":", "\"principal\":\"subject\",\"intent\":"),
                raw.replace(fields_intent, "null"),
                format!(r#"[2,"admit",1,2,{}]"#, fields_intent),
            ] {
                assert!(bad != raw);
                assert!(state.prepare_request(bad.as_bytes(), "subject").is_err());
                check();
            }
        });
    }
    /// Isolated private storage only. Bind to the actual fixture Root, then
    /// distinguish a missing file, bad extent and valid frame with wrong actor.
    #[test]
    fn receipt2_reads_private_frame_and_recovers() {
        let area = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
            .expect("external recipe fixture area required");
        let dir = tempfile::tempdir_in(&area).unwrap();
        let root =
            crate::root_store::RootStore::initialize(dir.path(), &mut crate::SystemEnvironment)
                .unwrap();
        let binding = root.bind_root().unwrap();
        let instance = binding.instance().unwrap();
        with_fixture(|mut native, w| {
            native.insert(
                "root".into(),
                serde_json::value::to_raw_value(&instance).unwrap(),
            );
            let witness = Witness {
                root: &instance,
                ..*w
            };
            let policy = fixture_policy();
            let state = Snapshot {
                policy: &policy,
                revision: 1,
                entry_trust_revision: 2,
                trust_revision: 2,
            };
            let expected = ExpectedReceipt::derive(
                &serde_json::to_vec(&native).unwrap(),
                &witness,
                &state,
                |_, _| Ok(policy.clearances["subject"].clone()),
            )
            .unwrap();
            let name = expected.filename().unwrap();
            let bytes = expected.encode().unwrap();
            let framed = crate::native_receipt::encode(&bytes).unwrap();
            let raw = ADMISSION_REQUEST;
            let egress = root.directory.reserve_preparation_egress(true).unwrap();
            let lock = root.directory.reserve_trust(true).unwrap();
            let mut publication = None;
            let actual_native = serde_json::to_vec(&native).unwrap();
            let stage = |publication: &mut Option<&'static str>, input: &str| {
                let source = WitnessSource::capture(&witness).unwrap();
                expected.stage_original(
                    &root, &binding, &state, "subject", input.as_bytes(),
                    source, witness.turn, &actual_native, publication,
                )
            };
            assert_eq!(stage(&mut publication, raw).unwrap(), bytes);
            assert_eq!(publication, Some("admission-original-staged"));
            assert_eq!(stage(&mut publication, raw).unwrap(), bytes);
            let different = format!("{raw} ");
            assert!(matches!(stage(&mut publication, &different),
                Err(E::Refused("blp-admission-event-conflict"))));
            let original_name = expected.original_filename().unwrap();
            let original_frame = root.directory.read(&original_name).unwrap();
            let verify = |store: &crate::root_store::RootStore, snapshot: &Snapshot<'_>, input: &str| {
                expected.verify_stored(store, &binding, snapshot, "subject", input.as_bytes(), witness.turn, &actual_native)
            };
            let restore = || {
                root.directory.publish(&name, &framed).unwrap();
                verify(&root, &state, raw).unwrap();
            };
            restore();
            let raw_original = root.directory.read_native_receipt(&original_name).unwrap();
            let text = std::str::from_utf8(&raw_original).unwrap();
            assert_eq!(text.matches(r#""nonce":"nonce""#).count(), 1);
            let changed = text.replace(r#""nonce":"nonce""#, r#""nonce":"substituted""#);
            let changed_frame = crate::native_receipt::encode(changed.as_bytes()).unwrap();
            root.directory.publish(&original_name, &changed_frame).unwrap();
            assert!(matches!(verify(&root, &state, raw), Err(E::Refused("preparation-native4-mismatch"))));
            root.directory.publish(&original_name, &original_frame).unwrap();
            verify(&root, &state, raw).unwrap();
            let mut wrong_row = witness.turn.clone();
            wrong_row.method_hash = "substituted-row".into();
            assert!(matches!(expected.verify_stored(
                &root, &binding, &state, "subject", raw.as_bytes(), &wrong_row, &actual_native,
            ), Err(E::Refused("preparation-native4-witness-turn-mismatch"))));
            root.directory.remove(&original_name).unwrap();
            assert!(matches!(verify(&root, &state, raw),
                Err(E::Refused("blp-admission-recovery-required"))));
            assert!(matches!(stage(&mut publication, raw),
                Err(E::Refused("blp-admission-recovery-required"))));
            root.directory.publish(&original_name, &original_frame).unwrap();
            verify(&root, &state, raw).unwrap();
            lock.close().unwrap();
            egress.close().unwrap();
            let changed = raw.replace("hello", " hello ");
            let (same_id, _) = state.prepare_request(changed.as_bytes(), "subject").unwrap();
            assert_eq!(
                same_id.binding().admission_id(),
                witness.receipt_binding.admission_id()
            );
            assert!(matches!(
                verify(&root, &state, &changed),
                Err(E::Refused("preparation-receipt2-mismatch"))
            ));
            verify(&root, &state, raw).unwrap();
            let mut other_policy = fixture_policy();
            other_policy.levels[0].name_fr = "Interne modifié".into();
            let other_state = Snapshot {
                policy: &other_policy,
                revision: state.revision,
                entry_trust_revision: state.entry_trust_revision,
                trust_revision: state.trust_revision,
            };
            assert!(matches!(
                verify(&root, &other_state, raw),
                Err(E::Refused("preparation-receipt2-mismatch"))
            ));
            verify(&root, &state, raw).unwrap();
            root.directory.remove(&name).unwrap();
            // The request mismatch must not be masked by a missing receipt.
            assert!(matches!(
                verify(&root, &state, &changed),
                Err(E::Refused("preparation-receipt2-mismatch"))
            ));
            assert!(matches!(
                verify(&root, &state, raw),
                Err(E::Refused("blp-admission-not-found"))
            ));
            restore();
            root.directory
                .publish(&name, &framed[..framed.len() - 1])
                .unwrap();
            assert!(matches!(verify(&root, &state, raw), Err(E::Storage(_))));
            restore();
            let mut foreign: Fixture = serde_json::from_slice(&bytes).unwrap();
            foreign.insert(
                "principal".into(),
                serde_json::value::to_raw_value(&"other").unwrap(),
            );
            let wrong =
                crate::native_receipt::encode(&serde_json::to_vec(&foreign).unwrap()).unwrap();
            root.directory.publish(&name, &wrong).unwrap();
            assert!(matches!(
                verify(&root, &state, raw),
                Err(E::Refused("preparation-receipt2-mismatch"))
            ));
            restore();
            let other = tempfile::tempdir_in(&area).unwrap();
            let other_root = crate::root_store::RootStore::initialize(
                other.path(),
                &mut crate::SystemEnvironment,
            )
            .unwrap();
            assert!(matches!(
                verify(&other_root, &state, raw),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            let foreign_binding = other_root.bind_root().unwrap();
            // The local store and receipt still agree. Only the borrowed
            // binding differs. A copied receipt must also fail on its new Root.
            verify(&root, &state, raw).unwrap();
            assert!(matches!(
                expected.verify_stored(&root, &foreign_binding, &state, "subject", raw.as_bytes(), witness.turn, &actual_native),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            other_root.directory.publish(&name, &framed).unwrap();
            assert!(other_root.directory.read_native_receipt(&name).unwrap() == bytes);
            assert!(matches!(
                expected.verify_stored(
                    &other_root,
                    &foreign_binding,
                    &state,
                    "subject",
                    raw.as_bytes(),
                    witness.turn,
                    &actual_native,
                ),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            foreign_binding.close().unwrap();
            other_root.close().unwrap();
            verify(&root, &state, raw).unwrap();
        });
        binding.close().unwrap();
        root.close().unwrap();
    }
    use crate::trust::confidentiality::slice_v2::SliceIndex;
    use swarm_protection_contract::{DigestDomain, DigestReference};

    /// Synthetic v2 row retaining an explicit actor and project, no grant.
    fn slice_row(reference: DigestReference, revision: u64, level: &str) -> String {
        format!(
            r#"{{"attribution_version":2,"canonical_reference":{},"project_path":[47,112],"policy_revision":{},"level":"{}","compartments":[],"actor":"admin","at":"2026-01-01T00:00:00Z","reason":"fixture"}}"#,
            reference.to_json(),
            revision,
            level
        )
    }

    #[test]
    fn slice2_rejects_mixed_and_ambiguous_rows() {
        let policy = fixture_policy();
        let r = DigestReference::from_parts(DigestDomain::Slice, [0; 64]);
        let raw = slice_row(r, 1, "internal");
        let check = |s: &str| {
            let rows = [s.as_bytes()];
            SliceIndex::history([(&policy, 1, &rows[..])])?.resolve(&policy, 1, b"/p", &r)
        };
        assert!(check(&raw).is_ok());
        let ver = r#""attribution_version":2"#;
        for bad in [
            raw.replace(&format!("{ver},"), ""),
            raw.replace(ver, r#""attribution_version":null"#),
            raw.replace(ver, &format!("{ver},{ver}")),
            raw.replace(ver, r#""attribution_version":1"#),
            raw.replace(ver, &format!(r#"{ver},"canonical_digest":"""#)),
            raw.replace(r#""actor":"admin""#, r#""actor":"admin","actor":"admin""#),
            raw.replace("swarm.bf25.slice.v2", "swarm.bf25.prompt.v2"),
            raw.replace(r#""version":1"#, r#""version":1,"version":1"#),
            raw.replace("[47,112]", "[112]"),
            raw.replace("internal", "unknown"),
            format!("[{raw}]"),
        ] {
            assert!(bad != raw);
            assert!(check(&bad).is_err());
            assert!(check(&raw).is_ok());
        }
    }

    #[test]
    fn slice2_remembers_prior_label_but_not_prior_access() {
        let mut policy = fixture_policy();
        policy.levels.push(Level {
            id: "private".into(),
            name_fr: "Privé".into(),
            name_en: "Private".into(),
        });
        let r = DigestReference::from_parts(DigestDomain::Slice, [1; 64]);
        let first = slice_row(r, 1, "private");
        let keep = slice_row(r, 3, "private");
        let down = slice_row(r, 3, "internal");
        let rows = [first.as_bytes()];
        let one = (&policy, 1, &rows[..]);
        let gap = (&policy, 2, &[] as &[&[u8]]);
        let valid = [keep.as_bytes()];
        let last = (&policy, 3, &valid[..]);
        let check = || {
            let index = SliceIndex::history([one, gap, last]).unwrap();
            assert!(index.resolve(&policy, 3, b"/p", &r).unwrap().level == "private");
        };
        check();
        let index = SliceIndex::history([one, gap, last]).unwrap();
        assert!(index.resolve(&policy, 3, b"/q", &r).is_err());
        assert!(index.resolve(&policy, 1, b"/p", &r).is_err());
        assert!(SliceIndex::history([one, gap])
            .unwrap()
            .resolve(&policy, 2, b"/p", &r)
            .is_err());
        assert!(SliceIndex::history([one, last]).is_err());
        assert!(matches!(
            SliceIndex::history([one, gap, (&policy, 3, &[down.as_bytes()][..])]),
            Err(E::Refused("blp-attribution-history-downgrade"))
        ));
        assert!(matches!(
            SliceIndex::history([(&policy, 1, &[first.as_bytes(), first.as_bytes()][..])]),
            Err(E::Refused("blp-attribution-conflict"))
        ));
        check();
    }

    #[test]
    fn event_lookup_distinguishes_versions_and_recovers() {
        let raw = br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#;
        let old = format!("pt-{}", &super::super::hash(b"prep\0send")[..32]);
        let link = Linkage::prepare(raw, "subject", "admit").unwrap();
        let current = link.turn_id();
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE preparation_turns(id TEXT PRIMARY KEY, preparation_id TEXT NOT NULL)",
        )
        .unwrap();
        // A healthy writer must see the empty table before negative cases.
        {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .unwrap();
            assert!(matches!(
                lookup_event(&tx, raw, "subject", "admit"),
                Ok(EventSlot::Empty)
            ));
            tx.rollback().unwrap();
        }
        {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)
                .unwrap();
            assert!(matches!(
                lookup_event(&tx, raw, "subject", "admit"),
                Err(E::Refused("preparation-main-writer-required"))
            ));
            let count: i64 = tx
                .query_row("SELECT COUNT(*) FROM preparation_turns", [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 0);
            assert_eq!(
                tx.transaction_state(Some("main")).unwrap(),
                rusqlite::TransactionState::Read
            );
            assert!(matches!(
                lookup_event(&tx, raw, "subject", "admit"),
                Err(E::Refused("preparation-main-writer-required"))
            ));
            tx.rollback().unwrap();
        }
        assert!(matches!(
            lookup_event(&db, raw, "subject", "admit"),
            Err(E::Refused("preparation-transaction-required"))
        ));
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let read = || lookup_event(&tx, raw, "subject", "admit");
        let insert = |id: &str| {
            tx.execute("INSERT INTO preparation_turns VALUES (?1,'prep')", [id])
                .unwrap();
        };
        insert("unrelated");
        assert!(matches!(read(), Ok(EventSlot::Empty)));
        insert(&old);
        assert!(matches!(read(), Ok(EventSlot::Historical)));
        insert(current);
        assert!(matches!(
            read(),
            Err(E::Refused("preparation-event-conflict"))
        ));
        tx.execute("DELETE FROM preparation_turns WHERE id=?1", [&old])
            .unwrap();
        assert!(matches!(read(), Ok(EventSlot::Current)));
        tx.execute(
            "UPDATE preparation_turns SET preparation_id='other' WHERE id=?1",
            [current],
        )
        .unwrap();
        assert!(matches!(
            read(),
            Err(E::Refused("preparation-event-conflict"))
        ));
        tx.execute(
            "UPDATE preparation_turns SET preparation_id='prep' WHERE id=?1",
            [current],
        )
        .unwrap();
        assert!(matches!(read(), Ok(EventSlot::Current)));
        tx.rollback().unwrap();
    }

    #[test]
    fn historical_intent_requires_original_and_recovers() {
        let raw = br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":" hello "}"#;
        let reordered = br#"{"message":" hello ","provider":"api-test","version":1,"preparation_id":"prep","event_id":"send","expected_revision":1}"#;
        let trimmed = br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#;
        let intent = super::super::validated_send(raw).unwrap();
        let mut turn = crate::PreparationTurn {
            id: format!("pt-{}", &super::super::hash(b"prep\0send")[..32]),
            preparation_id: "prep".into(),
            request_hash: super::super::hash(&crate::encode_model(&intent).unwrap()),
            provider: "api-test".into(),
            revision: 1,
            question: "hello".into(),
            ..Default::default()
        };
        let check = |t: &crate::PreparationTurn, source: Option<&[u8]>, proposed: &[u8]| {
            verify_historical_intent(t, source, proposed, "subject", "admit")
        };
        let ok = check(&turn, Some(raw), reordered).unwrap();
        assert_eq!(
            ok.turn_id(),
            Linkage::prepare(raw, "subject", "admit").unwrap().turn_id()
        );
        assert!(matches!(
            check(&turn, None, raw),
            Err(E::Refused("preparation-original-intent-required"))
        ));
        assert!(matches!(
            check(&turn, Some(raw), trimmed),
            Err(E::Refused("preparation-event-conflict"))
        ));
        assert!(matches!(
            check(&turn, Some(trimmed), trimmed),
            Err(E::Refused("preparation-event-conflict"))
        ));
        turn.provider = "other".into();
        assert!(matches!(
            check(&turn, Some(raw), raw),
            Err(E::Refused("preparation-event-conflict"))
        ));
        turn.provider = "api-test".into();
        assert!(check(&turn, Some(raw), raw).is_ok());
    }

    #[test]
    fn historical_sql_link_checks_root_and_recovers() {
        with_fixture(|_, w| {
            let raw = br#"{"version":1,"preparation_id":"prep","event_id":"send","expected_revision":1,"provider":"api-test","message":"hello"}"#;
            let intent = super::super::validated_send(raw).unwrap();
            let (prompt, manifest) = crate::root_store::preparation_prompt::assemble(
                w.context,
                w.instructions,
                w.plan,
                w.data,
            )
            .unwrap();
            let producer_manifest = manifest.clone();
            let mut turn = w.turn.clone();
            turn.prompt = prompt;
            turn.id = legacy_id(&intent);
            turn.request_hash = super::super::hash(&crate::encode_model(&intent).unwrap());
            turn.status = "interrupted".into();
            let native = super::super::Native {
                version: 3,
                root: w.root.clone(),
                nonce: w.nonce.into(),
                settings_digest: w.settings_digest.into(),
                provider_source: w.provider_source.into(),
                request_level: String::new(),
                prompt_provenance: Some(manifest),
                project: None,
                policy: w.policy.clone(),
                monitor: None,
            };
            let mut db = rusqlite::Connection::open_in_memory().unwrap();
            db.execute_batch("CREATE TABLE preparation_turns(id TEXT PRIMARY KEY,preparation_id TEXT NOT NULL,status TEXT NOT NULL,body BLOB NOT NULL)").unwrap();
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .unwrap();
            let evidence = HistoricalEvidence {
                context: w.context,
                instructions: w.instructions,
                plan: w.plan,
                data: w.data,
                root: w.root,
                original: raw,
                receipt_binding: w.receipt_binding,
            };
            let check = |root: &RootInstanceIdentity, source, subject: &str, event: &str| {
                compare_historical_row(&tx, root, source, raw, subject, event)
            };
            let read = |root: &RootInstanceIdentity| {
                check(root, Some(evidence), w.principal, w.admission_event)
            };
            assert!(matches!(
                read(w.root),
                Err(E::Refused("preparation-historical-turn-required"))
            ));
            // The preflight, save, body lookup and readback must agree on main.
            tx.execute_batch(
                "CREATE TEMP TABLE preparation_turns AS SELECT * FROM main.preparation_turns",
            )
            .unwrap();
            super::super::save(&tx, &turn, &native, true).unwrap();
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            let changed_instructions = format!("{} ", w.instructions);
            let substituted = HistoricalEvidence {
                instructions: &changed_instructions,
                ..evidence
            };
            assert!(matches!(
                check(w.root, Some(substituted), w.principal, w.admission_event),
                Err(E::Refused("preparation-historical-manifest-mismatch"))
            ));
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            // Keep the same parsed manifest but change its original wire bytes.
            let mut spaced = super::super::encoded(&turn, &native).unwrap();
            let marker = br#""prompt_provenance":{"#;
            let position = spaced.windows(marker.len()).position(|v| v == marker).unwrap();
            spaced.insert(position + marker.len(), b' ');
            assert_eq!(
                tx.execute(
                    "UPDATE main.preparation_turns SET body=?1 WHERE id=?2",
                    rusqlite::params![spaced, turn.id],
                )
                .unwrap(),
                1
            );
            super::super::turn(&tx, &turn.id).unwrap();
            assert!(matches!(
                read(w.root),
                Err(E::Refused("preparation-historical-manifest-mismatch"))
            ));
            super::super::save(&tx, &turn, &native, false).unwrap();
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            let temporary: i64 = tx
                .query_row("SELECT COUNT(*) FROM temp.preparation_turns", [], |row| row.get(0))
                .unwrap();
            assert_eq!(temporary, 0);
            super::super::save(&tx, &turn, &native, false).unwrap();
            assert!(matches!(
                check(w.root, None, w.principal, w.admission_event),
                Err(E::Refused("preparation-original-intent-required"))
            ));
            // Synthetic decoy, not a valid command record. Even identical send
            // bytes under the same event key in another journal cannot supply
            // independently held evidence. Keep the decoy during recovery.
            tx.execute_batch(
                "CREATE TABLE main.preparation_commands(
                    preparation_id TEXT NOT NULL, event_id TEXT NOT NULL,
                    request BLOB NOT NULL, response BLOB NOT NULL,
                    PRIMARY KEY(preparation_id,event_id))",
            )
            .unwrap();
            assert_eq!(
                tx.execute(
                    "INSERT INTO main.preparation_commands VALUES(?1,?2,?3,X'')",
                    rusqlite::params![intent.preparation_id, intent.event_id, &raw[..]],
                )
                .unwrap(),
                1
            );
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            assert!(matches!(
                check(w.root, None, w.principal, w.admission_event),
                Err(E::Refused("preparation-original-intent-required"))
            ));
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            let unchanged: Vec<u8> = tx
                .query_row(
                    "SELECT request FROM main.preparation_commands
                     WHERE preparation_id=?1 AND event_id=?2",
                    rusqlite::params![intent.preparation_id, intent.event_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(unchanged.as_slice(), &raw[..]);
            for (subject, event) in [("other", w.admission_event), (w.principal, "other")] {
                assert!(matches!(
                    check(w.root, Some(evidence), subject, event),
                    Err(E::Refused("preparation-event-conflict"))
                ));
            }
            let mut other = w.root.clone();
            other.database = (3, 5);
            assert!(matches!(
                read(&other),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            // Same display question and request hash, valid but different prompt.
            let mut data = (*w.data).clone();
            data["user_message"] = serde_json::json!(" hello ");
            let (prompt, manifest) = crate::root_store::preparation_prompt::assemble(
                w.context,
                w.instructions,
                w.plan,
                &data,
            )
            .unwrap();
            let mut changed = turn.clone();
            changed.prompt = prompt;
            let mut native = native;
            let saved = native.prompt_provenance.replace(manifest);
            super::super::save(&tx, &changed, &native, false).unwrap();
            assert!(matches!(
                read(w.root),
                Err(E::Refused("preparation-event-conflict"))
            ));
            native.prompt_provenance = saved;
            super::super::save(&tx, &turn, &native, false).unwrap();
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            let foreign = HistoricalEvidence {
                root: &other,
                ..evidence
            };
            assert!(matches!(
                compare_historical_row(
                    &tx,
                    w.root,
                    Some(foreign),
                    raw,
                    w.principal,
                    w.admission_event,
                ),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            assert_eq!(read(w.root).unwrap().turn_id(), w.turn.id);
            super::super::verify_record(
                &tx,
                &turn,
                &super::super::encoded(&turn, &native).unwrap(),
            )
            .unwrap();
            tx.rollback().unwrap();

            // The row and evidence can agree on a foreign Root. Only the
            // connected store distinguishes that pair from local evidence.
            let area = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
                .expect("external recipe fixture area required");
            let dir = tempfile::tempdir_in(&area).unwrap();
            let store =
                crate::root_store::RootStore::initialize(dir.path(), &mut crate::SystemEnvironment)
                    .unwrap();
            let local_binding = store.bind_root().unwrap();
            let local = local_binding.instance().unwrap();
            let other_dir = tempfile::tempdir_in(&area).unwrap();
            let other_store = crate::root_store::RootStore::initialize(
                other_dir.path(),
                &mut crate::SystemEnvironment,
            )
            .unwrap();
            let remote_binding = other_store.bind_root().unwrap();
            let remote = remote_binding.instance().unwrap();
            assert_ne!(local.database, remote.database);
            let trust_lock = store.directory.reserve_trust(true).unwrap();
            let tx = rusqlite::Transaction::new_unchecked(
                &store.db,
                rusqlite::TransactionBehavior::Immediate,
            )
            .unwrap();
            let linked = |binding: &crate::root_store::RootBinding,
                          identity: &RootInstanceIdentity| {
                historical_link_in_tx(
                    &store,
                    binding,
                    Some(HistoricalEvidence {
                        root: identity,
                        ..evidence
                    }),
                    raw,
                    w.principal,
                    w.admission_event,
                )
            };
            // The connected schema requires the parent that the isolated
            // turn table above deliberately omits. Keep foreign keys enabled.
            let parent = crate::Preparation {
                id: turn.preparation_id.clone(),
                revision: 1,
                ..Default::default()
            };
            assert_eq!(
                tx.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                1
            );
            assert_eq!(
                tx.execute(
                    "INSERT INTO main.preparations(id,revision,body) VALUES(?1,?2,?3)",
                    rusqlite::params![parent.id, parent.revision, crate::encode_model(&parent).unwrap()],
                )
                .unwrap(),
                1
            );
            native.root = local.clone();
            super::super::save(&tx, &turn, &native, true).unwrap();
            assert_eq!(linked(&local_binding, &local).unwrap().turn_id(), w.turn.id);
            let mapping = linked(&local_binding, &local).unwrap();
            let original = mapping.encoded();
            mapping.verify_readback(original).unwrap();
            let batch =
                |stored: &[&[u8]]| verify_mapping_batch(&local_binding, &[&mapping], stored);
            batch(&[original]).unwrap();
            assert!(matches!(
                verify_mapping_batch(&local_binding, &[], &[]),
                Err(E::Refused("preparation-transition-mapping-mismatch"))
            ));
            assert!(matches!(
                verify_mapping_batch(&remote_binding, &[&mapping], &[original]),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            assert!(matches!(
                verify_mapping_batch(&local_binding, &[&mapping, &mapping], &[original, original]),
                Err(E::Refused("preparation-transition-mapping-mismatch"))
            ));
            for invalid in [&[][..], &[original, original][..], &[&original[1..]][..]] {
                assert!(matches!(
                    batch(invalid),
                    Err(E::Refused("preparation-transition-mapping-mismatch"))
                ));
            }
            batch(&[original]).unwrap();
            // Two different send events may share the same visible message.
            let second_raw = br#"{"version":1,"preparation_id":"prep","event_id":"send2","expected_revision":1,"provider":"api-test","message":"hello"}"#;
            let (second_link, second_intent) =
                Linkage::prepare_with_intent(second_raw, w.principal, "admit2").unwrap();
            let mut second_turn = turn.clone();
            second_turn.id = legacy_id(&second_intent);
            second_turn.request_hash =
                super::super::hash(&crate::encode_model(&second_intent).unwrap());
            let instructions2 = "distinct instructions for the second turn";
            let (prompt2, manifest2) = crate::root_store::preparation_prompt::assemble(
                w.context,
                instructions2,
                w.plan,
                w.data,
            )
            .unwrap();
            second_turn.prompt = prompt2;
            let prior = native.prompt_provenance.replace(manifest2.clone());
            super::super::save(&tx, &second_turn, &native, true).unwrap();
            native.prompt_provenance = prior;
            let second = historical_link_in_tx(
                &store,
                &local_binding,
                Some(HistoricalEvidence {
                    root: &local,
                    original: second_raw,
                    instructions: instructions2,
                    receipt_binding: second_link.binding(),
                    ..evidence
                }),
                second_raw,
                w.principal,
                "admit2",
            )
            .unwrap();
            let pair =
                |rows: &[&[u8]]| verify_mapping_batch(&local_binding, &[&mapping, &second], rows);
            pair(&[second.encoded(), original]).unwrap();
            assert!(matches!(
                pair(&[original, original]),
                Err(E::Refused("preparation-transition-mapping-mismatch"))
            ));
            pair(&[original, second.encoded()]).unwrap();
            let sources = [
                HistoricalInput {
                    evidence: HistoricalEvidence {
                        root: &local,
                        ..evidence
                    },
                    proposed: raw,
                    principal: w.principal,
                    admission_event: w.admission_event,
                },
                HistoricalInput {
                    evidence: HistoricalEvidence {
                        root: &local,
                        original: second_raw,
                        instructions: instructions2,
                        receipt_binding: second_link.binding(),
                        ..evidence
                    },
                    proposed: second_raw,
                    principal: w.principal,
                    admission_event: "admit2",
                },
            ];
            let (history, _, _, count) = crate::root_store::preparation_prompt::label_fixture(
                &[&producer_manifest, &manifest2],
                store.root.as_os_str().as_encoded_bytes(),
            );
            let inventory = |parent: &str, inputs: &[HistoricalInput<'_>], rows: &[&[u8]]| {
                verify_historical_inventory_in_tx(
                    &store,
                    &local_binding,
                    parent,
                    inputs,
                    rows,
                    &history,
                )
            };
            let complete = [original, second.encoded()];
            use crate::root_store::preparation_admission::custody::seed;
            seed(&store, w.principal, w.admission_event, raw, &turn, &producer_manifest, w.settings_digest);
            // A proposed second send and its mapping cannot replace a missing original.
            assert!(matches!(
                inventory("prep", &sources, &complete),
                Err(E::Refused("preparation-original-intent-required"))
            ));
            seed(&store, w.principal, "admit2", second_raw, &second_turn, &manifest2, w.settings_digest);
            let preview = inventory("prep", &sources, &complete).unwrap();
            let labels = preview.rows();
            assert_eq!(labels.len(), 2);
            assert_eq!(labels[0].len(), count);
            assert!(labels[1].is_empty());
            preview.verify(labels).unwrap();
            assert!(matches!(
                preview.verify(&labels[..1]),
                Err(E::Refused("blp-attribution-projection-mismatch"))
            ));
            preview.verify(labels).unwrap();
            let mut state = crate::trust::state::State::initial();
            let token = "synthetic-readback-credential";
            let subject = "fixture-reader";
            state.identities.push(crate::trust_types::TrustIdentity {
                subject: subject.into(),
                token_hash: crate::trust_types::token_hash(token),
                enrollment_principal: None,
                native_scope: None,
                integrity: 1,
                roles: Vec::new(),
                disabled: false,
            });
            state.revision = 1;
            state.history.push(serde_json::json!({"revision": 1}));
            state.confidentiality = Some(history.clone());
            let publish_state = |state: &crate::trust::state::State| {
                store
                    .directory
                    .publish(
                        crate::root_store::trust_store::STATE,
                        &serde_json::to_vec_pretty(state).unwrap(),
                    )
                    .unwrap();
            };
            publish_state(&state);
            let check_readback =
                |policy_revision, trust_revision, mappings: &[&[u8]], groups: &[Vec<Vec<u8>>]| {
                    verify_historical_readback_in_tx(
                        &store,
                        &local_binding,
                        "prep",
                        &sources,
                        crate::trust::authentication::Source::Local(token),
                        subject,
                        HistoricalReadback {
                            policy_revision,
                            trust_revision,
                            mappings,
                            groups,
                        },
                    )
                };
            let control = || check_readback(2, 1, &complete, labels);
            let projected = control().unwrap();
            let wire: Value = serde_json::from_slice(projected.encoded()).unwrap();
            assert_eq!(wire["preparation"], "prep");
            assert_eq!(wire["reader"], subject);
            assert_eq!(wire["policy_revision"], 2);
            assert_eq!(wire["trust_revision"], 1);
            assert_eq!(wire["mappings"].as_array().unwrap().len(), complete.len());
            assert_eq!(wire["groups"].as_array().unwrap().len(), labels.len());
            assert_eq!(wire["policy_history"], serde_json::to_value(state.confidentiality.as_ref().unwrap()).unwrap());
            let reversed: Vec<_> = complete.iter().rev().copied().collect();
            let same = check_readback(2, 1, &reversed, labels).unwrap();
            projected.verify_readback(same.encoded()).unwrap();
            let mut changed = projected.encoded().to_vec();
            changed.push(b' ');
            assert!(matches!(projected.verify_readback(&changed),
                Err(E::Refused("preparation-transition-projection-mismatch"))));
            // Same credential, changed current mapping or withdrawn identity.
            // Neither case may borrow a historical subject's authority.
            let mut reassigned = state.clone();
            reassigned.identities[0].subject = "different-reader".into();
            let mut disabled = state.clone();
            disabled.identities[0].disabled = true;
            for changed in [&reassigned, &disabled] {
                publish_state(changed);
                assert!(matches!(
                    control(),
                    Err(E::Trust(cause)) if matches!(*cause, crate::trust::TrustError::Authorization)
                ));
                publish_state(&state);
                control().unwrap();
            }
            for (policy, trust) in [(1, 1), (2, 2)] {
                assert!(matches!(
                    check_readback(policy, trust, &complete, labels),
                    Err(E::Refused("blp-policy-stale"))
                ));
                control().unwrap();
            }
            let mut corrupt = state.clone();
            corrupt.history.clear();
            publish_state(&corrupt);
            assert!(matches!(control(), Err(E::Trust(_))));
            publish_state(&state);
            control().unwrap();
            let mut advanced = state.clone();
            advanced.revision = 2;
            advanced.history.push(serde_json::json!({"revision": 2}));
            publish_state(&advanced);
            assert!(matches!(
                check_readback(2, 2, &complete, labels),
                Err(E::Refused("blp-policy-stale"))
            ));
            publish_state(&state);
            control().unwrap();
            assert!(matches!(
                check_readback(2, 1, &complete, &labels[..1]),
                Err(E::Refused("blp-attribution-projection-mismatch"))
            ));
            control().unwrap();
            assert!(matches!(
                check_readback(2, 1, &[original, original], labels),
                Err(E::Refused("preparation-transition-mapping-mismatch"))
            ));
            control().unwrap();
            let (partial, _, _, partial_count) =
                crate::root_store::preparation_prompt::label_fixture(
                    &[&producer_manifest],
                    store.root.as_os_str().as_encoded_bytes(),
                );
            assert!(partial_count < count);
            assert!(matches!(
                verify_historical_inventory_in_tx(
                    &store,
                    &local_binding,
                    "prep",
                    &sources,
                    &complete,
                    &partial
                ),
                Err(E::Refused("blp-classification-required"))
            ));
            inventory("prep", &sources, &complete)
                .unwrap()
                .verify(labels)
                .unwrap();
            let (foreign, _, _, _) = crate::root_store::preparation_prompt::label_fixture(
                &[&producer_manifest, &manifest2],
                other_store.root.as_os_str().as_encoded_bytes(),
            );
            assert!(matches!(
                verify_historical_inventory_in_tx(
                    &store,
                    &local_binding,
                    "prep",
                    &sources,
                    &complete,
                    &foreign
                ),
                Err(E::Refused("blp-classification-required"))
            ));
            inventory("prep", &sources, &complete)
                .unwrap()
                .verify(labels)
                .unwrap();
            // The supplied subset is internally consistent but misses a SQL row.
            batch(&[original]).unwrap();
            assert!(matches!(
                inventory("prep", &sources[..1], &[original]),
                Err(E::Refused("preparation-transition-inventory-mismatch"))
            ));
            assert!(matches!(
                inventory("other", &sources, &complete),
                Err(E::Refused("preparation-transition-inventory-mismatch"))
            ));
            inventory("prep", &sources, &[second.encoded(), original]).unwrap();
            let fields: BTreeMap<&str, &RawValue> = serde_json::from_slice(original).unwrap();
            assert_eq!(fields.len(), 14);
            assert_eq!(
                fields["old_turn"].get(),
                serde_json::to_string(&turn.id).unwrap()
            );
            assert_eq!(
                fields["new_turn"].get(),
                serde_json::to_string(&w.turn.id).unwrap()
            );
            for value in fields.values() {
                // Preserve field order, escapes and every unrelated byte.
                let token = value.get().as_bytes();
                let start = (token.as_ptr() as usize)
                    .checked_sub(original.as_ptr() as usize)
                    .unwrap();
                assert_eq!(&original[start..start + token.len()], token);
                assert_ne!(token, b"null");
                let mut changed = original.to_vec();
                changed.splice(start..start + token.len(), b"null".iter().copied());
                assert!(matches!(
                    mapping.verify_readback(&changed),
                    Err(E::Refused("preparation-transition-mapping-mismatch"))
                ));
            }
            let mut duplicate = original.to_vec();
            duplicate.splice(1..1, br#""revision":1,"#.iter().copied());
            assert!(matches!(
                mapping.verify_readback(&duplicate),
                Err(E::Refused("preparation-transition-mapping-mismatch"))
            ));
            linked(&local_binding, &local)
                .unwrap()
                .verify_readback(original)
                .unwrap();
            native.root = remote.clone();
            super::super::save(&tx, &turn, &native, false).unwrap();
            // A previously valid in-memory batch cannot vouch for a changed row.
            pair(&complete).unwrap();
            assert!(matches!(
                inventory("prep", &sources, &complete),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            assert_eq!(
                compare_historical_row(
                    &tx,
                    &remote,
                    Some(HistoricalEvidence {
                        root: &remote,
                        ..evidence
                    }),
                    raw,
                    w.principal,
                    w.admission_event,
                )
                .unwrap()
                .turn_id(),
                w.turn.id
            );
            assert!(matches!(
                linked(&remote_binding, &remote),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            assert!(matches!(
                linked(&local_binding, &local),
                Err(E::Refused("preparation-root-instance-changed"))
            ));
            super::super::verify_record(
                &tx,
                &turn,
                &super::super::encoded(&turn, &native).unwrap(),
            )
            .unwrap();
            native.root = local.clone();
            super::super::save(&tx, &turn, &native, false).unwrap();
            assert_eq!(linked(&local_binding, &local).unwrap().turn_id(), w.turn.id);
            linked(&local_binding, &local)
                .unwrap()
                .verify_readback(original)
                .unwrap();
            inventory("prep", &sources, &complete).unwrap();
            control().unwrap();
            let guarded = |groups: &[Vec<Vec<u8>>]| {
                verify_historical_readback(
                    &store,
                    &local_binding,
                    "prep",
                    &sources,
                    crate::trust::authentication::Source::Local(token),
                    subject,
                    HistoricalReadback {
                        policy_revision: 2,
                        trust_revision: 1,
                        mappings: &complete,
                        groups,
                    },
                )
            };
            // Only the isolated fixture persists its two seed rows. Release
            // the setup lock before exercising the reader-owned reservation.
            tx.commit().unwrap();
            trust_lock.close().unwrap();
            let projected = guarded(labels).unwrap();
            let retained = || verify_historical_stored(
                &store, &local_binding, "prep", &sources,
                crate::trust::authentication::Source::Local(token), subject,
                HistoricalReadback { policy_revision: 2, trust_revision: 1, mappings: &complete, groups: labels },
            );
            assert!(matches!(retained(), Err(E::Refused("preparation-transition-projection-not-found"))));
            let name = projected.filename();
            let frame = crate::native_receipt::encode(projected.encoded()).unwrap();
            // The owned fixture alone stages bytes. The reader under test has
            // no publication path or authority to recreate a missing frame.
            store.directory.publish_new_with_fault(
                &name, &frame, crate::local_storage::AtomicStorageFault::None,
            ).unwrap();
            let reread = retained().unwrap();
            projected.verify_readback(reread.encoded()).unwrap();
            assert!(store.directory.publish_new_with_fault(
                &name, &frame, crate::local_storage::AtomicStorageFault::None,
            ).is_err());
            retained().unwrap();
            let wrong = crate::native_receipt::encode(b"{}").unwrap();
            store.directory.publish(&name, &wrong).unwrap();
            assert!(matches!(retained(), Err(E::Refused("preparation-transition-projection-mismatch"))));
            store.directory.publish(&name, &frame).unwrap();
            retained().unwrap();
            store.directory.remove(&name).unwrap();
            assert!(matches!(retained(), Err(E::Refused("preparation-transition-projection-not-found"))));
            guarded(labels).unwrap();
            assert!(store.db.is_autocommit());
            let outer = rusqlite::Transaction::new_unchecked(
                &store.db,
                rusqlite::TransactionBehavior::Immediate,
            )
            .unwrap();
            assert!(matches!(
                guarded(labels),
                Err(E::Refused("preparation-transaction-already-active"))
            ));
            assert!(!store.db.is_autocommit());
            outer.rollback().unwrap();
            guarded(labels).unwrap();
            assert!(matches!(
                guarded(&labels[..1]),
                Err(E::Refused("blp-attribution-projection-mismatch"))
            ));
            assert!(store.db.is_autocommit());
            guarded(labels).unwrap();
            // Both fixtures retain their own live descriptors. Substituting
            // the project path alone must invalidate an otherwise valid read.
            let here = dir.path().join(".swarm");
            let away = other_dir.path().join(".swarm");
            let saved = dir.path().join("held-root");
            let switched = with_bound_root(&store, &local_binding, |_| {
                std::fs::rename(&here, &saved).unwrap();
                std::fs::rename(&away, &here).unwrap();
                Ok(())
            });
            assert!(matches!(
                switched,
                Err(E::Cleanup { primary: None, cleanup })
                    if matches!(*cleanup, E::Refused("material-project-instance-changed"))
            ));
            assert!(matches!(
                guarded(labels),
                Err(E::Refused("material-project-instance-changed"))
            ));
            std::fs::rename(&here, &away).unwrap();
            std::fs::rename(&saved, &here).unwrap();
            guarded(labels).unwrap();
            remote_binding.close().unwrap();
            local_binding.close().unwrap();
            other_store.close().unwrap();
            store.close().unwrap();
        });
    }
}
