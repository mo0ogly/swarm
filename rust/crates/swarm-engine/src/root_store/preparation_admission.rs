//! Immutable authenticated pre-transport domains. No capsule is a legacy turn,
//! worker request, budget reservation or provider-send capability.
pub(super) mod custody;
use super::{absent, finished, RootStore, RootStoreError as E, RootInstanceIdentity};
use crate::trust::{self, authentication::{self, Source}, state::State};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use swarm_confidentiality::{Classification, ExecutionDomain};
use super::preparation_call::AdmissionCapture;

/// Explicit admission identity and unchanged legacy-compatible send intent.
/// No actor, output label, destination or execution permission may be supplied.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema_version: u32,
    event_id: String,
    expected_revision: u64,
    expected_trust_revision: i64,
    intent: Value,
}
/// Explicit control attribution for one freshly captured input slice. Unknown
/// duplicate objects retain the canonical attribution conflict, never overwrite.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attribute {
    schema_version: u32,
    event_id: String,
    expected_revision: u64,
    expected_trust_revision: i64,
    intent: Value,
    source_index: usize,
    classification: Classification,
    reason: String,
}
/// Metadata read selects only a private admission ID, never a filesystem path.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Show {
    schema_version: u32,
    admission_id: String,
    expected_revision: u64,
    expected_trust_revision: i64,
}
/// Private producer-written record. Decoding/framing alone grants nothing;
/// every read reconstructs the domain under current authority and exact sources.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Admission {
    pub(super) schema_version: u32,
    pub(super) admission_id: String,
    pub(super) event_id: String,
    pub(super) principal: String,
    pub(super) root: RootInstanceIdentity,
    pub(super) trust_revision: i64,
    pub(super) policy_revision: u64,
    pub(super) policy_digest: String,
    pub(super) request_digest: String,
    pub(super) classification: Classification,
    pub(super) captured: AdmissionCapture,
}

/// Stable safe wrapper; diagnostics never include prompt or credential bytes.
fn failure(e: trust::TrustError) -> E { E::Trust(Box::new(e)) }
/// Require an already authenticated principal's current policy grant before any
/// context/file lookup. The returned entry remains under the caller's Trust lock.
pub(super) fn current(state: &State, revision: u64, trust_revision: i64)
    -> Result<&trust::confidentiality::Entry, E>
{
    let entry=state.confidentiality.as_ref().ok_or(E::Refused("blp-policy-required"))?.current().map_err(failure)?;
    if revision!=entry.revision() || trust_revision!=state.revision || entry.trust_revision()!=state.revision {
        return Err(E::Refused("blp-policy-stale"));
    }
    Ok(entry)
}
/// Domain-separated opaque identity scoped to actor, parent and idempotence key;
/// neither the digest nor possession of the ID is a permission or OS boundary.
fn identity(principal: &str, preparation: &str, event: &str) -> Result<String,E> {
    Ok(format!("ba-{}",trust::digest(&json!({"operation":"blp-preparation-admit",
        "principal":principal,"preparation_id":preparation,"event_id":event})).map_err(failure)?))
}
/// Technical filename grammar. Exact hash width is protocol representation,
/// not an operator policy or caller-selected path.
pub(super) fn filename(id: &str) -> Result<String,E> {
    let hash=id.strip_prefix("ba-").ok_or(E::Refused("blp-admission-invalid"))?;
    if hash.len()!=64 || !hash.bytes().all(|c|c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        return Err(E::Refused("blp-admission-invalid"));
    }
    Ok(format!("blp-admission-{hash}.receipt"))
}
/// Only entries outside the reserved byte prefix may be ignored. Until the
/// transition reader is connected, even a canonical v2 name is unsupported
/// here. Reject non-UTF8 reserved entries before any legacy empty-match path.
fn historical_name(raw: &[u8]) -> Result<Option<&str>, E> {
    use swarm_protection_contract::RECEIPT_RESERVED_PREFIX;
    if !raw.starts_with(RECEIPT_RESERVED_PREFIX.as_bytes()) {
        return Ok(None);
    }
    let invalid = || E::Refused("blp-admission-record-invalid");
    let name = std::str::from_utf8(raw).map_err(|_| invalid())?;
    let hash = name
        .strip_prefix(RECEIPT_RESERVED_PREFIX)
        .and_then(|tail| tail.strip_suffix(".receipt"))
        .ok_or_else(invalid)?;
    if filename(&format!("ba-{hash}")).map_err(|_| invalid())? != name {
        return Err(invalid());
    }
    Ok(Some(name))
}

/// Read one directory entry for the historical dialogue and worker scans.
/// Return None only outside the reserved namespace. A malformed name, missing
/// or unreadable frame, unsupported schema or substituted admission ID fails
/// the entire scan before filtering by preparation. No rights or writes.
pub(super) fn scan_entry(root: &RootStore, raw: &[u8]) -> Result<Option<Admission>, E> {
    let Some(name) = historical_name(raw)? else {
        return Ok(None);
    };
    let bytes = root.directory.read_native_receipt(name).map_err(|e| {
        if e.operation == crate::local_storage::LocalStorageOperation::OpenFile
            && e.cleanup.is_none()
            && absent(&e)
        {
            E::Refused("blp-admission-not-found")
        } else {
            E::Storage(e)
        }
    })?;
    let admission: Admission = serde_json::from_slice(&bytes)
        .map_err(|e| super::preparation_read::cause("blp-admission-record-invalid", e))?;
    if admission.schema_version != 1
        || filename(&admission.admission_id)
            .map_err(|_| E::Refused("blp-admission-record-invalid"))?
            != name
        || admission.admission_id
            != identity(
                &admission.principal,
                &admission.captured.preparation_id,
                &admission.event_id,
            )?
    {
        return Err(E::Refused("blp-admission-record-invalid"));
    }
    Ok(Some(admission))
}

/// Evidence-only publication reservation. The private receipt remains the
/// authorization source; this locally retained event only prevents an
/// unobserved disappearance from being interpreted as a fresh admission.
const PUBLICATION_EVENT: &str = "blp-admission-publication-v1";

/// The public Trust export carries only a commitment to the recorded turn
/// selector, never the preparation, provider, original prompt or credentials.
fn publication_scope(preparation: &str, provider: &str, request_hash: &str) -> Result<String, E> {
    trust::digest(&json!({"domain":"blp-admission-scope-v1",
        "preparation":preparation,"provider":provider,"request_hash":request_hash})).map_err(failure)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicationWitness {
    schema_version: u32,
    kind: String,
    admission_id: String,
    receipt_digest: String,
    request_scope: String,
}

/// Observe the validated local journal even if no receipt file is visible.
/// A retained commitment matching a recorded turn prevents legacy fallback
/// when its receipt disappeared. Historical Roots with no journal/event
/// remain eligible for their existing checks. No external freshness claim.
/// Caller owns the existing material/egress guard; this read starts no writer.
pub(super) fn require_publication_custody(
    root: &RootStore, preparation: &str, turns: &[crate::PreparationTurn],
) -> Result<(), E> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let raw = match root.directory.read_bounded(super::trust_store::STATE, super::trust_store::MAX_STATE) {
        Ok(raw) => raw,
        Err(e) if absent(&e) => return Ok(()),
        Err(e) => return Err(E::Storage(e)),
    };
    let state = State::decode(&raw).map_err(failure)?;
    state.validate().map_err(failure)?;
    state.require_supported().map_err(failure)?;
    let scopes = turns.iter().map(|t| publication_scope(preparation, &t.provider, &t.request_hash))
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    for event in state.evidence.iter().filter(|e| e.kind == PUBLICATION_EVENT) {
        let encoded = state.originals.get(&event.original_digest)
            .ok_or(E::Refused("blp-admission-record-invalid"))?;
        let original = STANDARD.decode(encoded)
            .map_err(|e| super::preparation_read::cause("blp-admission-record-invalid", e))?;
        let witness: PublicationWitness = swarm_wire_json::decode(&original).map_err(|e| failure(e.into()))?;
        if witness.schema_version != 1 || witness.kind != PUBLICATION_EVENT
            || witness.admission_id != event.object_id || witness.receipt_digest != event.content_digest
            || trust::hash(&original) != event.original_digest
            || witness.request_scope.len() != 64
            || !witness.request_scope.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(E::Refused("blp-admission-record-invalid"));
        }
        if scopes.contains(&witness.request_scope) {
            let name = filename(&witness.admission_id)?;
            match root.directory.read_native_receipt(&name) {
                Ok(bytes) if trust::hash(&bytes) == witness.receipt_digest => {}
                Ok(_) => return Err(E::Refused("blp-admission-record-invalid")),
                Err(e) if absent(&e) => return Err(E::Refused("blp-admission-recovery-required")),
                Err(e) => return Err(E::Storage(e)),
            }
        }
    }
    Ok(())
}

/// Find one retained commitment in the current, validated Trust state.
/// Conflicting duplicate evidence is an integrity refusal, never replay.
fn publication_digest<'a>(state: &'a State, id: &str) -> Result<Option<&'a str>, E> {
    let mut matching = state.evidence.iter().filter(|e| {
        e.kind == PUBLICATION_EVENT && e.object_id == id
    });
    let digest = matching.next().map(|e| e.content_digest.as_str());
    if matching.next().is_some() {
        return Err(E::Refused("blp-admission-event-conflict"));
    }
    Ok(digest)
}

/// Verify evidence-bound receipt bytes before using a new-format publication.
/// Old retained receipts have no event and retain their historical behavior.
/// This check does not attest a checkpoint outside the Root.
fn verify_publication(root: &RootStore, state: &State, admission: &Admission) -> Result<(), E> {
    if let Some(expected) = publication_digest(state, &admission.admission_id)? {
        let body = trust::encoded(admission).map_err(failure)?;
        if trust::hash(&body) != expected {
            return Err(E::Refused("blp-admission-event-conflict"));
        }
        custody::original(root, &admission.principal, &admission.captured.preparation_id, &admission.event_id)?;
    }
    Ok(())
}

/// Persist a minimal evidence event while the caller owns the egress and
/// Trust writer reservations. No authority revision, grant, SQL or dispatch
/// mutation. State publication is retained on late failures; a matching staged
/// companion is required for subsequent completion.
fn record_publication(root: &RootStore, state: &mut State,
    actor: &authentication::Actor, admission: &Admission, body: &[u8],
    publication: &mut Option<&'static str>) -> Result<(), E> {
    let digest = trust::hash(body);
    if let Some(prior) = publication_digest(state, &admission.admission_id)? {
        return if prior == digest { Ok(()) } else { Err(E::Refused("blp-admission-event-conflict")) };
    }
    let raw = trust::encoded(&json!({"schema_version":1,
        "kind":PUBLICATION_EVENT,"admission_id":admission.admission_id,
        "receipt_digest":digest,
        "request_scope":publication_scope(&admission.captured.preparation_id,
            &admission.captured.provider, &admission.captured.request_hash)?})).map_err(failure)?;
    let command: trust::command::Command = swarm_wire_json::decode(b"{}").map_err(|e| failure(e.into()))?;
    trust::operations::append(state, PUBLICATION_EVENT, &command, actor,
        &admission.admission_id, &digest, "recorded",
        "Admission publication reserved under current policy", &raw,
        time::OffsetDateTime::now_utc(), None).map_err(failure)?;
    state.validate().map_err(failure)?;
    let mut saved = serde_json::to_vec_pretty(state).map_err(|e| failure(e.into()))?;
    saved.push(b'\n');
    if saved.len() > super::trust_store::MAX_STATE {
        return Err(failure(trust::TrustError::Invalid("trust-state-format-bound")));
    }
    if let Err(e) = root.directory.publish(super::trust_store::STATE, &saved) {
        if e.publication == crate::PublicationState::RenamedDurabilityUnknown {
            *publication = Some("admission-witness-durability-unknown");
        }
        return Err(E::Storage(e));
    }
    *publication = Some("admission-witness-recorded");
    if root.directory.read_bounded(super::trust_store::STATE,super::trust_store::MAX_STATE).map_err(E::Storage)? != saved {
        return Err(E::Refused("blp-admission-record-invalid"));
    }
    Ok(())
}

/// Stable ordinary-staleness refusal code of `verify`'s policy-currency block
/// (recorded trust revision, policy revision or policy digest no longer
/// current). Shared with the dialogue reader's after-verify result adapter in
/// `preparation_dialogue.rs` so producer and consumer never diverge.
pub(super) const POLICY_CHANGED: &str = "blp-admission-policy-changed";
/// Verify complete stored bytes, owner, Root and current policy before exposing
/// metadata. Reconstruct the exact fixed label; stale grants/policies or any
/// mismatch refuse. This checks consistency, not malicious same-UID rollback.
pub(super) fn verify(root: &RootStore, state: &State, principal: &str, admission: &Admission) -> Result<usize,E> {
    if admission.principal!=principal { return Err(E::Refused("blp-admission-not-found")); }
    if admission.schema_version!=1 || admission.captured.source_revision<1
        || !crate::valid_preparation_key(&admission.captured.preparation_id)
        || !swarm_identity_contract::name(admission.captured.provider.as_bytes())
        || !swarm_identity_contract::name(admission.event_id.as_bytes())
        || admission.admission_id!=identity(principal,&admission.captured.preparation_id,&admission.event_id)?
        || admission.request_digest.len()!=64 || !admission.request_digest.bytes().all(|c|c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    { return Err(E::Refused("blp-admission-record-invalid")); }
    if admission.root!=root.instance()? { return Err(E::Refused("preparation-root-instance-changed")); }
    custody::check(root, admission)?;
    verify_publication(root, state, admission)?;
    let entry=state.confidentiality.as_ref().ok_or(E::Refused("blp-policy-required"))?.current().map_err(failure)?;
    if admission.trust_revision!=state.revision || entry.trust_revision()!=state.revision
        || admission.policy_revision!=entry.revision()
        || admission.policy_digest!=trust::digest(entry.policy()).map_err(failure)? {
        return Err(E::Refused(POLICY_CHANGED));
    }
    let sources=admission.captured.provenance.classifications(&admission.captured.prompt,entry,root.root.as_os_str().as_encoded_bytes())?;
    let domain=ExecutionDomain::prepare(entry.policy(),entry.revision(),principal,&sources).map_err(|e|E::Refused(e.code()))?;
    if domain.output_classification()!=&admission.classification { return Err(E::Refused("blp-admission-record-invalid")); }
    Ok(sources.len())
}
/// Whether one fully verified CURRENT admission can stand as replacement
/// authority for one ordinary-stale admission of the same opened Root and
/// unchanged captured lineage, for the dialogue reader's public renewal
/// recovery only. Inputs are two producer-written records as stored; the
/// caller must already have run `verify` on `current` and observed success,
/// and on `stale` the exact `Refused(POLICY_CHANGED)` result — this function
/// re-checks neither currency nor record validity and performs no IO, decode
/// or mutation. Returns `Ok(true)` only when: same principal; same Root
/// instance identity; same recorded output classification (strict `==`); and
/// the captured lineage is byte-identical — every `AdmissionCapture` field
/// compared directly (preparation_id, source_revision, provider,
/// provider_source, request_level, target, context_mode, request_hash,
/// settings_digest, prompt) plus the prompt provenance `Manifest` compared
/// through its serialized bytes, so provenance equality requires identical
/// parts, digests and schema. Returns `Ok(false)` for ordinary semantic
/// inequality: a different principal, Root instance, label, captured field or
/// serialized provenance content. An actual provenance serialization error is
/// NOT converted to `Ok(false)`: it is returned as the typed
/// `RootStoreError::Trust` cause through this module's existing failure
/// conversion, so the caller propagates the original safe diagnostic and
/// refuses the whole read instead of silently reporting non-coverage or
/// serving. Deliberately NOT compared:
/// `admission_id`, `event_id` and `request_digest` (a renewal legitimately
/// redesigns them), and `trust_revision`, `policy_revision`, `policy_digest`
/// (their divergence is the staleness being covered). Limitation recorded:
/// coverage requires the STRICTLY same output classification — a current
/// admission with a higher label does NOT cover a lower-labeled stale one,
/// so no general higher-label coverage is implemented and a renewal that
/// raises the label keeps the stale 403 until re-admission at the same
/// label; no mission/date/event-key exception exists. A current admission
/// from a different principal, source capture or classification never
/// covers an old stale one. Second limitation: the `Err` branch is
/// contract-preserved but not evidence-backed — no fault is test-injected,
/// because a valid producer-written `Manifest` representation cannot fail to
/// serialize.
pub(super) fn equivalent_current_covers(stale: &Admission, current: &Admission) -> Result<bool,E> {
    if stale.principal!=current.principal || stale.root!=current.root
        || stale.classification!=current.classification {
        return Ok(false);
    }
    let a=&stale.captured; let b=&current.captured;
    if a.preparation_id!=b.preparation_id || a.source_revision!=b.source_revision
        || a.provider!=b.provider || a.provider_source!=b.provider_source
        || a.request_level!=b.request_level || a.target!=b.target
        || a.context_mode!=b.context_mode || a.request_hash!=b.request_hash
        || a.settings_digest!=b.settings_digest || a.prompt!=b.prompt {
        return Ok(false);
    }
    let left=serde_json::to_vec(&a.provenance).map_err(|e|failure(e.into()))?;
    let right=serde_json::to_vec(&b.provenance).map_err(|e|failure(e.into()))?;
    Ok(left==right)
}

/// Return fixed metadata only to the current authenticated owner. No prompt,
/// worker gate, key or supplied label becomes an execution capability.
fn metadata(admission: &Admission, source_count: usize) -> Result<Vec<u8>,E> {
    trust::encoded(&json!({"schema_version":1,"admitted":true,"state":"admitted-no-transport",
        "admission_id":admission.admission_id,"principal":admission.principal,
        "preparation_id":admission.captured.preparation_id,"source_revision":admission.captured.source_revision.to_string(),
        "policy_revision":admission.policy_revision.to_string(),"trust_revision":admission.trust_revision.to_string(),
        "prompt_sha256":trust::hash(admission.captured.prompt.as_bytes()),"source_count":source_count,
        "output_classification":admission.classification,"runtime_authorized":false,"runtime_enforced":false})).map_err(failure)
}

/// Attribute a freshly captured source under the outer exclusive Trust lock.
/// The current I3/admin must dominate its explicit label before source lookup.
/// Reuses the unchanged send producer but records no turn/reservation/IO. Only
/// a digest of the request enters the canonical event reason, never user text.
/// Canonical attribution owns uniqueness, no-declassification and publication.
pub(super) fn attribute(root: &RootStore, state: &mut State, raw: &[u8], source: Source<'_>, now: time::OffsetDateTime)
    -> Result<(Vec<u8>,Option<&'static str>),E>
{
    state.require_supported().map_err(failure)?;
    let actor=authentication::authenticated(state,source).map_err(failure)?;
    authentication::require_administrator(&actor).map_err(failure)?;
    let req: Attribute=swarm_wire_json::decode(raw).map_err(|e|failure(e.into()))?;
    if req.schema_version!=1 || !swarm_identity_contract::name(req.event_id.as_bytes())
        || req.reason.trim().is_empty() || req.reason.chars().any(char::is_control) { return Err(E::Refused("blp-admission-invalid")); }
    let entry=current(state,req.expected_revision,req.expected_trust_revision)?;
    entry.policy().check_read(&actor.subject,Some(&req.classification)).map_err(|e|E::Refused(e.code()))?;
    let captured=root.capture_admission_intent(&trust::encoded(&req.intent).map_err(failure)?)?;
    let (digest,count)=captured.provenance.source_digest(&captured.prompt,req.source_index)?;
    let reason=serde_json::to_string(&json!({"operation":"blp-preparation-input-attribute",
        "request_digest":trust::digest(&req).map_err(failure)?,"source_index":req.source_index,"reason":req.reason})).map_err(|e|failure(e.into()))?;
    let input=trust::encoded(&json!({"schema_version":1,"event_id":req.event_id,
        "expected_revision":req.expected_revision,"expected_trust_revision":req.expected_trust_revision,
        "canonical_digest":digest,"project_path":root.root.to_str().ok_or(E::Refused("blp-attribute-project-invalid"))?,
        "classification":req.classification,"reason":reason})).map_err(failure)?;
    let (bytes,publication)=trust::confidentiality::execute(state,"blp-object-attribute",&input,source,now).map_err(failure)?;
    let mut result: Value=serde_json::from_slice(&bytes).map_err(|e|failure(e.into()))?;
    result["producer_captured"]=true.into();result["capture_phase"]="pre-admission".into();
    result["source_index"]=req.source_index.into();result["source_count"]=count.into();
    Ok((trust::encoded(&result).map_err(failure)?,publication))
}

/// Execute immutable admission/metadata read under a held current Trust snapshot.
/// Authenticate/grant before lookup; admission captures and joins EVERY source
/// before create-only publication. Replays never recapture or change the fixed
/// context. New publications retain a local Trust evidence commitment;
/// no SQL/business turn/budget, authority revision or provider IO.
/// Private receipts use observed native framing, not a new operator size cap.
/// Late publication/sync/Root/lock-close failures retain known/uncertain effects.
/// This grants no sink authority, OS confinement or output-reader protection.
pub(super) fn execute(root: &RootStore, op: &str, raw: &[u8], source: Source<'_>) -> Result<trust::TrustReply,E> {
    let readonly=op=="blp-preparation-admission-show";
    if !readonly && !root.writable { return Err(E::Refused("read-only-root")); }
    let initial=root.instance()?;
    let lock=root.directory.reserve_trust(!readonly).map_err(E::Storage)?;
    let mut publication=None;
    let result=(|| {
        let mut state=match root.directory.read_bounded(super::trust_store::STATE,super::trust_store::MAX_STATE) {
            Ok(bytes)=>State::decode(&bytes).map_err(failure)?,
            Err(e) if absent(&e)=>State::initial(),Err(e)=>return Err(E::Storage(e)),
        };state.validate().map_err(failure)?;state.require_supported().map_err(failure)?;
        let actor=authentication::authenticated(&state,source).map_err(failure)?;
        let entry=state.confidentiality.as_ref().ok_or(E::Refused("blp-policy-required"))?.current().map_err(failure)?;
        if !entry.policy().clearances.contains_key(&actor.subject) { return Err(E::Refused("blp-access-denied")); }
        if readonly {
            let req: Show=swarm_wire_json::decode(raw).map_err(|e|failure(e.into()))?;
            if req.schema_version!=1 { return Err(E::Refused("blp-admission-invalid")); }
            current(&state,req.expected_revision,req.expected_trust_revision)?;
            let bytes=root.directory.read_native_receipt(&filename(&req.admission_id)?).map_err(|e|if absent(&e){E::Refused("blp-admission-not-found")}else{E::Storage(e)})?;
            let admission: Admission=serde_json::from_slice(&bytes).map_err(|e|super::preparation_read::cause("blp-admission-record-invalid",e))?;
            if admission.admission_id!=req.admission_id { return Err(E::Refused("blp-admission-record-invalid")); }
            return Ok(trust::TrustReply{bytes:metadata(&admission,verify(root,&state,&actor.subject,&admission)?)?,publication:None});
        }
        let req: Request=swarm_wire_json::decode(raw).map_err(|e|failure(e.into()))?;
        if !matches!(req.schema_version, 1 | 2) || !swarm_identity_contract::name(req.event_id.as_bytes()) {
            return Err(E::Refused("blp-admission-invalid"));
        }
        current(&state,req.expected_revision,req.expected_trust_revision)?;
        if req.schema_version == 2 {
            // Prepare from the original strict v2 request under the already
            // held admission guards. No candidate can become an admission
            // until the independent receipt publication contract is connected.
            let history = state.confidentiality.as_ref().ok_or(E::Refused("blp-policy-required"))?;
            root.capture_receipt_candidate(raw, &actor.subject, history, state.revision)?;
            return Err(E::Refused("blp-admission-v2-custody-required"));
        }
        let intent_bytes=trust::encoded(&req.intent).map_err(failure)?;
        let intent=super::preparation_call::decode_send(&intent_bytes)?;
        if !crate::valid_preparation_key(&intent.preparation_id) { return Err(E::Refused("blp-admission-invalid")); }
        let id=identity(&actor.subject,&intent.preparation_id,&req.event_id)?;
        let name=filename(&id)?;
        let fingerprint=trust::digest(&json!({"operation":op,"principal":actor.subject,"request":req})).map_err(failure)?;
        match root.directory.read_native_receipt(&name) {
            Ok(bytes)=>{
                let admission: Admission=serde_json::from_slice(&bytes).map_err(|e|super::preparation_read::cause("blp-admission-record-invalid",e))?;
                if admission.admission_id!=id || admission.request_digest!=fingerprint { return Err(E::Refused("blp-admission-event-conflict")); }
                let count = verify(root, &state, &actor.subject, &admission)?;
                let replay = super::preparation_call::validated_send(&intent_bytes)?;
                admission.captured.verify_replay(&replay)?;
                let bytes = metadata(&admission, count)?;
                publication=Some("admission-durability-unknown");
                root.directory.synchronize_existing(&name).map_err(E::Storage)?;
                publication=Some("admission-replayed");return Ok(trust::TrustReply{bytes,publication});
            }
            Err(e) if e.operation == crate::local_storage::LocalStorageOperation::OpenFile
                && e.cleanup.is_none() && absent(&e)=>{}, Err(e)=>return Err(E::Storage(e)),
        }
        if publication_digest(&state, &id)?.is_some() && !custody::staged_exists(root, &id)? {
            return Err(E::Refused("blp-admission-recovery-required"));
        }
        let captured=root.capture_admission_intent(&intent_bytes)?;
        let sources=captured.provenance.classifications(&captured.prompt,entry,root.root.as_os_str().as_encoded_bytes())?;
        let domain=ExecutionDomain::prepare(entry.policy(),entry.revision(),&actor.subject,&sources).map_err(|e|E::Refused(e.code()))?;
        let admission=Admission{schema_version:1,admission_id:id,event_id:req.event_id,principal:actor.subject.clone(),
            root:initial.clone(),trust_revision:state.revision,policy_revision:entry.revision(),
            policy_digest:trust::digest(entry.policy()).map_err(failure)?,request_digest:fingerprint,
            classification:domain.output_classification().clone(),captured};
        let bytes=metadata(&admission,sources.len())?;
        let body=trust::encoded(&admission).map_err(failure)?;
        if root.instance()?!=initial { return Err(E::Refused("preparation-root-instance-changed")); }
        // The companion must precede the evidence event, and the evidence
        // event must precede the public receipt. Recovery can compare exact
        // staged bytes, never silently manufacture an admission.
        let retained=custody::stage(root, &admission.admission_id, &intent_bytes, &body, &mut publication)?;
        record_publication(root, &mut state, &actor, &admission, &body, &mut publication)?;
        let framed=crate::native_receipt::encode(&retained).map_err(|e|super::preparation_read::cause("blp-admission-encode",e))?;
        if root.instance()?!=initial { return Err(E::Refused("preparation-root-instance-changed")); }
        if let Err(e)=root.directory.publish_new_with_fault(&name,&framed,crate::local_storage::AtomicStorageFault::None) {
            if e.publication==crate::PublicationState::RenamedDurabilityUnknown { publication=Some("admission-durability-unknown"); }
            return Err(E::Storage(e));
        }
        publication=Some("admission-recorded");
        let (original, stored)=custody::original(root, &actor.subject, &intent.preparation_id, &admission.event_id)?;
        if original.as_bytes()!=intent_bytes || trust::encoded(&stored).map_err(failure)?!=body {
            return Err(E::Refused("blp-admission-record-invalid"));
        }
        if root.instance()?!=initial { return Err(E::Refused("preparation-root-instance-changed")); }
        Ok(trust::TrustReply{bytes,publication})
    })();
    finished(result,lock.close().map_err(E::Storage)).map_err(|primary|match publication {
        Some(publication)=>E::TrustPublished{primary:Box::new(primary),publication},None=>primary,
    })
}

/// A malformed reserved byte sequence must never become an empty scan.
/// No IO. Restore a valid historical witness after each rejection.
#[test]
fn historical_name_refuses_reserved_variants() {
    let hex = "0123456789abcdef".repeat(4);
    let valid = format!("blp-admission-{hex}.receipt");
    let check = || {
        assert!(matches!(historical_name(valid.as_bytes()), Ok(Some(n)) if n == valid.as_str()));
        assert!(matches!(historical_name(b"blp-admissio\xff"), Ok(None)));
    };
    check();
    for bad in [
        format!("blp-admission-{}.receipt", hex.to_uppercase()).into_bytes(),
        format!("blp-admission-{}.receipt", &hex[..63]).into_bytes(),
        format!("blp-admission-{hex}0.receipt").into_bytes(),
        format!("blp-admission-{hex}.receiptx").into_bytes(),
        format!("blp-admission-{hex}").into_bytes(),
        b"blp-admission-\xff".to_vec(),
        swarm_protection_contract::receipt_name(&[0u8; 64]).into_bytes(),
    ] {
        assert!(matches!(
            historical_name(&bad),
            Err(E::Refused("blp-admission-record-invalid"))
        ));
        check();
    }
}
