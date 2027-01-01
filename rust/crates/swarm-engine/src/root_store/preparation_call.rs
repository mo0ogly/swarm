//! Explicit API/CLI text preparation admission and worker state. No Work dispatch.
mod native4;
use super::RootInstanceIdentity;
use super::{
    finished,
    preparation_read::{body, cause, stored},
    RootStore, RootStoreError as E,
};
use crate::{EngineSettingsValues, PreparationTurn};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Go-compatible explicit send intent. Secrets and context never enter Debug.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PreparationSend {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub level: String,
    #[serde(rename = "model_policy_hash", skip_serializing_if = "String::is_empty")]
    pub policy_hash: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub context_mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    pub version: i64,
    pub preparation_id: String,
    pub event_id: String,
    pub expected_revision: Option<i64>,
    pub provider: String,
    pub capability_hash: String,
    pub message: String,
}
/// Strict ordered wire projection prevents duplicate/type/null erasure before
/// request identity is calculated. No IO, execution or policy adoption.
pub fn decode_send(raw: &[u8]) -> Result<PreparationSend, E> {
    use crate::model_wire::Kind;
    crate::work::decode_mode(
        raw,
        &[
            ("level", Kind::String),
            ("model_policy_hash", Kind::String),
            ("context_mode", Kind::String),
            ("target", Kind::String),
            ("version", Kind::Int64),
            ("preparation_id", Kind::String),
            ("event_id", Kind::String),
            ("expected_revision", Kind::Pointer(&Kind::Int64)),
            ("provider", Kind::String),
            ("capability_hash", Kind::String),
            ("message", Kind::String),
        ],
        true,
    )
    .map_err(|e| cause("preparation-send-invalid", e))
}
/// Explicit stop intention. Go ordered alias/null rules are applied before
/// this DTO is consumed; no process ownership or rights follow from its fields.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct PreparationStop {
    pub preparation_id: String,
    pub turn_id: String,
}
/// Decode an exact public stop intention without erasing duplicate/type/null
/// behavior. Root still owns ID, physical-store and process-registration checks.
pub fn decode_stop(raw: &[u8]) -> Result<PreparationStop, E> {
    use crate::model_wire::Kind;
    crate::work::decode_mode(
        raw,
        &[("preparation_id", Kind::String), ("turn_id", Kind::String)],
        true,
    )
    .map_err(|e| cause("preparation-stop-invalid", e))
}
/// Redacted configured text capabilities. A digest is freshness, not authentication.
#[derive(Serialize)]
pub struct PreparationCallCapabilities {
    pub enabled: bool,
    pub policy: PreparationCallPolicyView,
    pub providers: Vec<PreparationApiCapability>,
    /// Individually refused CLI selections remain explicit without blocking APIs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_providers: Vec<PreparationUnavailableProvider>,
}
/// Redacted availability observation; reason is a static engine family, no path
/// or credential. A later send repeats validation and retains original causes.
#[derive(Serialize)]
pub struct PreparationUnavailableProvider { pub name: String, pub reason: String }
#[derive(Serialize)]
pub struct PreparationApiCapability {
    pub name: String,
    pub model: String,
    pub digest: String,
    /// CLI mode observations. Empty base model/digest means auto is unavailable;
    /// an explicit available mode must be chosen. API omits this additive field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<PreparationLevelCapability>>,
}
/// Readonly requested CLI mode. Model/policy/digest are present only for a valid
/// current route; a refused mode carries a static reason, never a guessed model.
#[derive(Serialize)]
pub struct PreparationLevelCapability {
    pub level: String, pub available: bool, pub model: String,
    pub policy_hash: String, pub digest: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}
/// UI projection of saved settings. Keys and private provider metadata omitted.
#[derive(Serialize)]
pub struct PreparationCallPolicyView {
    pub message_max_bytes: Option<usize>,
    pub context_max_bytes: Option<usize>,
    pub turn_limit: Option<usize>,
    pub response_max_bytes: Option<usize>,
    pub timeout_seconds: u64,
    pub timeout_maximum_seconds: u64,
    pub refresh_ms: u64,
    pub transport: String,
}
/// Private immutable admission input. Captured from the shared send producer;
/// serialization never grants authority and contains no provider credential.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AdmissionCapture {
    pub(super) preparation_id: String,
    pub(super) source_revision: i64,
    pub(super) provider: String,
    pub(super) provider_source: String,
    pub(super) request_level: String,
    pub(super) target: String,
    pub(super) context_mode: String,
    pub(super) request_hash: String,
    pub(super) settings_digest: String,
    pub(super) prompt: String,
    pub(super) provenance: super::preparation_prompt::Manifest,
}

impl AdmissionCapture {
    /// Compare a validated replay with the immutable v1 capture after the
    /// caller checks the receipt and current rights. Preserve encoding and
    /// provenance failures, refuse inconsistent fields without disclosing
    /// content. No IO, recapture, migration or dispatch authorization.
    pub(super) fn verify_replay(&self, send: &PreparationSend) -> Result<(), E> {
        let encoded = crate::encode_model(send).map_err(|e| cause("preparation-send-encode", e))?;
        if self.preparation_id != send.preparation_id
            || Some(self.source_revision) != send.expected_revision
            || self.provider != send.provider
            || self.target != send.target
            || self.context_mode != send.context_mode
            || self.request_level != requested_level(&send.level)?
            || self.request_hash != hash(&encoded)
        {
            return Err(E::Refused("blp-admission-record-invalid"));
        }
        self.provenance.verify_user_message(&self.prompt, &send.message)
    }
}

/// Private row snapshot for the worker gate. The nonce never leaves
/// gated_turn. This snapshot conveys no permission to dispatch or disclose.
pub(super) struct TurnCustody {
    pub(super) turn: PreparationTurn,
    pub(super) request_level: String,
    pub(super) settings_digest: String,
    provider_source: String,
    provenance: Option<super::preparation_prompt::Manifest>,
}

impl TurnCustody {
    /// Project the same verified row for worker and helper, dropping the
    /// private nonce. Pure conversion, never a registration or a grant.
    fn from_record(t: PreparationTurn, n: Native) -> Self {
        Self {
            request_level: n.request_level,
            settings_digest: n.settings_digest,
            provider_source: n.provider_source,
            provenance: n.prompt_provenance,
            turn: t,
        }
    }

    /// Compare a matching verified admission with the actual worker row.
    /// Require the same typed provenance even for identical prompt text.
    /// A legacy envelope cannot stand in for a classified send. Encoding
    /// failures preserve their cause. No IO, mutation or grant.
    pub(super) fn check_capture(&self, capture: &AdmissionCapture) -> Result<(), E> {
        let saved = self.provenance.as_ref()
            .ok_or(E::Refused("blp-preparation-provenance-required"))?;
        let encode = |manifest: &super::preparation_prompt::Manifest| {
            crate::encode_model(manifest).map_err(|e| cause("preparation-provenance-encode", e))
        };
        if capture.source_revision != self.turn.revision
            || capture.prompt != self.turn.prompt
            || capture.target != self.turn.target
            || capture.context_mode != self.turn.context_mode
            || capture.request_level != self.request_level
            || capture.provider_source != self.provider_source
            || capture.provider_source != self.turn.provider_digest
            || encode(saved)? != encode(&capture.provenance)?
        {
            return Err(E::Refused("blp-transport-source-changed"));
        }
        Ok(())
    }
}

/// Read one recorded native turn under the caller's material guard with its
/// actual current kernel registration and private nonce-token custody check.
/// Historical rows and rows with any other registered process refuse: the
/// gate observes only a turn the calling process itself registered. No state
/// changes; every read/decode/token cause propagates unchanged.
pub(super) fn gated_turn(root: &RootStore, id: &str, token: &str) -> Result<TurnCustody, E> {
    let (t, n) = registered_turn(root, id, token)?;
    Ok(TurnCustody::from_record(t, n))
}

/// Read the running row under the material guard for the calling worker.
/// Refuse stale registration, nonce or Root before using private policy.
fn registered_turn(root: &RootStore, id: &str, token: &str) -> Result<(PreparationTurn, Native), E> {
    let identity = crate::SupervisorIdentity::current()
        .map_err(|e| cause("preparation-worker-identity", e))?;
    let (t, n) = turn(&root.db, id)?;
    if t.status != "running"
        || token != hash(n.nonce.as_bytes())
        || t.supervisor_pid != identity.pid()
        || t.supervisor_stamp != identity.process_stamp()
        || t.host != identity.host()
    {
        return Err(E::Refused("preparation-worker-registration-mismatch"));
    }
    if n.root != root.instance()? {
        return Err(E::Refused("preparation-root-instance-changed"));
    }
    Ok((t, n))
}

/// Return only the target for the CLI positional check. Both the strict v2
/// envelope and the legacy decoder preserve their own validation; the actual
/// admission boundary revalidates the bytes and authenticates the reader.
pub fn decode_send_target(raw: &[u8]) -> Result<String, E> {
    match crate::preparation_admission_binding::v2::routed_intent(raw)? {
        Some(intent) => Ok(intent.preparation_id),
        None => decode_send(raw).map(|intent| intent.preparation_id),
    }
}

/// Validate one legacy-compatible send intent for either producer consumer.
/// No capture, mutation, classification or transport occurs on failure.
pub(crate) fn validated_send(raw: &[u8]) -> Result<PreparationSend,E> {
        let r = decode_send(raw)?;
        if r.version != 1
            || !crate::valid_preparation_key(&r.preparation_id)
            || !crate::valid_preparation_key(&r.event_id)
            || r.expected_revision.is_none_or(|v| v < 1)
            || !swarm_identity_contract::name(r.provider.as_bytes())
            || !matches!(r.context_mode.as_str(), "" | "full" | "recent")
            || !matches!(r.target.as_str(), "" | "brief" | "plan")
            || crate::text::trim_space(&r.message).is_empty()
        {
            return Err(E::Refused("preparation-send-invalid"));
        }
    Ok(r)
}

/// Private persistence envelope; public historical DTO always omits prompt.
/// Nonce/kernel/datastore association does not authenticate another local user.
#[derive(Serialize, Deserialize)]
struct Native {
    version: i64,
    root: RootInstanceIdentity,
    nonce: String,
    settings_digest: String,
    provider_source: String,
    /// Native v2/v3 explicit CLI level. Empty auto omits this field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    request_level: String,
    /// Native v3 requires engine-produced byte provenance. Historical v1/v2
    /// remain readable without it and acquire no confidentiality authority.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "decode_present_provenance")]
    prompt_provenance: Option<super::preparation_prompt::Manifest>,
    project: Option<crate::ProjectContext>,
    policy: SavedPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    monitor: Option<super::preparation_call_monitor::Notice>,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedPolicy {
    timeout: u64,
    observation: u64,
    response: Option<usize>,
    event: Option<usize>,
    h1: usize,
    h2: u32,
    transport: String,
}
/// Borrow the exact prompt assembly inputs within the capture transaction.
/// The producer passes these same inputs to the assembler and its consumer.
/// No copy of the assembled prompt, public fields, storage or authority.
struct CapturedAssembly<'a> {
    context: Option<&'a str>,
    instructions: &'a str,
    plan: Option<&'a str>,
    data: &'a serde_json::Value,
}
#[derive(Serialize)]
struct Stored<'a> {
    #[serde(flatten)]
    turn: &'a PreparationTurn,
    prompt: &'a str,
    #[serde(rename = "_native")]
    native: &'a Native,
}
/// Worker request is private to the trusted executable adapter. No Debug or
/// Serialize: keys/prompts must not become output, argv or environment values.
pub struct PreparationApiRequest {
    pub base_url: String,
    pub key: String,
    pub model: String,
    pub prompt: String,
    pub transport: String,
    pub response_max_bytes: Option<usize>,
    pub event_max_bytes: Option<usize>,
    pub http1_max_headers: usize,
    pub http2_max_header_bytes: u32,
    pub timeout_seconds: u64,
    pub observation_ms: u64,
}
/// Stable SHA of actual bytes. Integrity/freshness only, never identity proof.
fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
/// Encode private storage with explicit prompt rather than the readonly DTO.
fn encoded(t: &PreparationTurn, n: &Native) -> Result<Vec<u8>, E> {
    crate::encode_model(&Stored {
        turn: t,
        prompt: &t.prompt,
        native: n,
    })
    .map_err(|e| cause("preparation-call-encode", e))
}
/// Normalize routing only; the original wire request remains the replay identity.
/// Known v1 model-policy level names are protocol vocabulary, never a fallback
/// or permission. API selection separately rejects nonautomatic requests.
fn requested_level(value:&str)->Result<&str,E>{
    match value {""|"auto"=>Ok(""),"simple"|"standard"|"exigeant"=>Ok(value),_=>Err(E::Refused("preparation-send-invalid"))}
}
/// Accept legacy v1/v2 and v3 with mandatory prompt provenance. Old workers
/// refuse v3 instead of silently ignoring its required consistency check.
/// This shape check creates no process custody, Root binding or replay authority.
fn native_metadata_valid(n:Option<&Native>,provider:&str)->bool{
    match n {None=>true,Some(n)=>{
        let explicit = !provider.starts_with("api-") && matches!(n.request_level.as_str(),"simple"|"standard"|"exigeant");
        match n.version {
            1=>n.request_level.is_empty() && n.prompt_provenance.is_none(),
            2=>explicit && n.prompt_provenance.is_none(),
            3=>(n.request_level.is_empty() || explicit) && n.prompt_provenance.is_some(),
            _=>false,
        }
    }}
}
/// Null is invalid provenance; an omitted field is allowed only on legacy
/// envelope versions. No supplied metadata grants classification or identity.
fn decode_present_provenance<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<super::preparation_prompt::Manifest>, D::Error> {
    super::preparation_prompt::Manifest::deserialize(d).map(Some)
}
/// Decode an explicitly present native envelope; null is malformed, whereas a
/// missing field is historical. No legacy fallback follows invalid metadata.
fn decode_present_native<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Native>, D::Error> {
    Native::deserialize(d).map(Some)
}
/// Read one main-database row under its SQL identity and authoritative status. Public fields
/// retain Go wire projection; native metadata, when present, remains strictly
/// decoded. Absence is observable historical data, never worker authority.
/// SQL, body, codec and finalization failures are preserved; no mutation occurs.
fn record(db: &Connection, id: &str) -> Result<(PreparationTurn, Option<Native>), E> {
    record_with_body(db, id).map(|(turn, native, _)| (turn, native))
}

/// Return the verified row and its exact private SQL body from one read.
/// Preserve record errors including statement finalization. The original
/// bytes are for in-process checks only and must never reach diagnostics.
fn record_with_body(db: &Connection, id: &str) -> Result<(PreparationTurn, Option<Native>, Vec<u8>), E> {
    let mut s = db
        .prepare("SELECT preparation_id,status,body FROM main.preparation_turns WHERE id=?1")
        .map_err(E::Sql)?;
    let result = (|| {
        let mut rows = s.query([id]).map_err(E::Sql)?;
        let row = rows
            .next()
            .map_err(E::Sql)?
            .ok_or(E::Refused("preparation-turn-not-found"))?;
        let parent: String = row.get(0).map_err(E::Sql)?;
        let status: String = row.get(1).map_err(E::Sql)?;
        let raw = body(row, 2)?;
        let mut t: PreparationTurn =
            crate::work::decode(&raw, crate::preparation_turn::shape_preparation_turn())
                .map_err(|e| cause("preparation-dialogue-document-invalid", e))?;
        // Public fields use Go ordered projection; private versioned metadata is a
        // native-owned strict object and has no inherited alias semantics.
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(rename = "_native", default, deserialize_with = "decode_present_native")]
            native: Option<Native>,
        }
        let n = serde_json::from_slice::<Envelope>(&raw)
            .map_err(|e| cause("preparation-call-private-invalid", e))?
            .native;
        if t.id != id || t.preparation_id != parent || !native_metadata_valid(n.as_ref(), &t.provider) {
            return Err(E::Refused("preparation-dialogue-row-identity-mismatch"));
        }
        if let Some(manifest) = n.as_ref().and_then(|n|n.prompt_provenance.as_ref()) {
            manifest.verify(&t.prompt)?;
        }
        t.status = status;
        Ok((t, n, raw))
    })();
    finished(result, s.finalize().map_err(E::Sql))
}

/// Read-only BLP diagnostic for one recorded native prompt. Caller holds the
/// Trust reservation over this validated state. Authenticate before row lookup;
/// bind parent, physical Root, current policy revision and every source digest.
/// Missing provenance/attribution or insufficient clearance refuses without
/// prompt bytes. An optional slice index asks for exact equality with the
/// renderer for its captured origin, using validated captured settings for
/// plan and project context. Project context also requires agreement with the
/// private and public retained context metadata. Missing evidence or mismatched
/// bytes refuse. The diagnostic grants no Biba grade, dispatch, destination
/// or future authority. Request decoding, settings, context read, material,
/// SQL, rollback and encoding failures retain their original causes.
pub(super) fn confidentiality_check(root: &RootStore, state: &crate::trust::state::State,
    raw: &[u8], source: crate::trust::authentication::Source<'_>) -> Result<Vec<u8>, E>
{
    use crate::trust::authentication;
    let failure = |e| E::Trust(Box::new(e));
    state.require_supported().map_err(failure)?;
    let actor = authentication::authenticated(state, source).map_err(failure)?;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Check {
        schema_version: u32,
        expected_revision: u64,
        preparation_id: String,
        turn_id: String,
        engine_source_index: Option<usize>,
    }
    let request: Check = swarm_wire_json::decode(raw)
        .map_err(|e| cause("blp-preparation-check-invalid", e))?;
    if request.schema_version != 1 || !crate::valid_preparation_key(&request.preparation_id)
        || !crate::valid_preparation_key(&request.turn_id)
    { return Err(E::Refused("blp-preparation-check-invalid")); }
    let entry = state.confidentiality.as_ref().ok_or(E::Refused("blp-policy-required"))?
        .current().map_err(failure)?;
    if entry.revision() != request.expected_revision || entry.trust_revision() != state.revision {
        return Err(E::Refused("blp-policy-stale"));
    }
    // Unknown readers must not learn row existence or source-attribution status.
    if !entry.policy().clearances.contains_key(&actor.subject) {
        return Err(E::Refused("blp-access-denied"));
    }
    super::material_path::with_material_read(root, || {
        let mut tx = root.db.unchecked_transaction().map_err(E::Sql)?;
        tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
        let result = (|| {
            let (turn, native) = record(&tx, &request.turn_id)?;
            if turn.preparation_id != request.preparation_id { return Err(E::Refused("blp-preparation-parent-mismatch")); }
            let native = native.ok_or(E::Refused("blp-preparation-provenance-required"))?;
            if native.root != root.instance()? { return Err(E::Refused("preparation-root-instance-changed")); }
            let manifest = native.prompt_provenance.as_ref().ok_or(E::Refused("blp-preparation-provenance-required"))?;
            let sources = manifest.classifications(&turn.prompt, entry, root.root.as_os_str().as_encoded_bytes())?;
            let domain = swarm_confidentiality::ExecutionDomain::prepare(entry.policy(), entry.revision(), &actor.subject, &sources)
                .map_err(|e| E::Refused(e.code()))?;
            let mut observation = serde_json::json!({"schema_version":1,"diagnostic_only":true,
                "runtime_authorized":false,"actor":actor.subject,"policy_revision":entry.revision().to_string(),
                "prompt_sha256":hash(turn.prompt.as_bytes()),"source_count":sources.len(),
                "output_classification":domain.output_classification()});
            if let Some(index) = request.engine_source_index {
                // Use only the validated history of the bound Root. Publishing
                // a later settings revision does not change the captured inputs.
                let historical_values = || {
                    root.read_settings()?
                        .history
                        .into_iter()
                        .find(|entry| entry.digest == native.settings_digest)
                        .map(|entry| entry.change.values)
                        .ok_or(E::Refused("preparation-integrity-settings-unavailable"))
                };
                let (kind, digest) = manifest.engine_source(
                    &turn.prompt,
                    index,
                    || {
                        if turn.target != "plan" {
                            return Err(E::Refused("preparation-prompt-provenance-invalid"));
                        }
                        plan_contract(&historical_values()?)
                    },
                    || {
                        let unavailable = || E::Refused("preparation-integrity-project-context-unavailable");
                        let recorded = native.project.as_ref().ok_or_else(unavailable)?;
                        if turn.project.as_deref() != Some(recorded) {
                            return Err(unavailable());
                        }
                        let limits = historical_values()?.context_policy_limits().map_err(E::Settings)?;
                        let current = crate::read_project_context(&root.root, "preparation", &limits)
                            .map_err(E::Context)?
                            .ok_or_else(unavailable)?;
                        if &current.context != recorded {
                            return Err(unavailable());
                        }
                        Ok(current.prompt)
                    },
                )?;
                observation["engine_source_integrity"] = serde_json::json!({
                    "kind": kind,
                    "source_index": index,
                    "source_revision": turn.revision.to_string(),
                    "sha256": digest,
                });
            }
            crate::trust::encoded(&observation).map_err(failure)
        })();
        finished(result, tx.rollback().map_err(E::Sql))
    })
}
/// Resolve one captured source for an already authenticated, cleared control
/// administrator. The caller owns the current Trust reservation. This readonly
/// single-row snapshot reuses any caller transaction and verifies parent,
/// source revision, Root instance and full native
/// provenance before returning a digest/count; no prompt text or label is
/// returned. SQL/material cleanup failures remain failures, with no attribution
/// published. Historical rows lacking provenance refuse rather than migrate.
pub(super) fn attribution_source(root: &RootStore, preparation: &str, id: &str,
    revision: i64, index: usize) -> Result<(String, usize), E>
{
    super::material_path::with_material_read(root, || {
        // One SELECT owns the complete captured row. Reuse an outer enrolled
        // transaction when present; starting another transaction would refuse.
        let (turn, native) = record(&root.db, id)?;
        if turn.preparation_id != preparation { return Err(E::Refused("blp-preparation-parent-mismatch")); }
        if turn.revision != revision { return Err(E::Refused("preparation-revision-conflict")); }
        let native = native.ok_or(E::Refused("blp-preparation-provenance-required"))?;
        if native.root != root.instance()? { return Err(E::Refused("preparation-root-instance-changed")); }
        let manifest = native.prompt_provenance.as_ref().ok_or(E::Refused("blp-preparation-provenance-required"))?;
        let (digest, count) = manifest.source_digest(&turn.prompt, index)?;
        Ok((digest.to_owned(), count))
    })
}

/// Require the native envelope before worker or dispatch operations.
/// Historical rows never acquire process custody through a successful read.
/// Underlying read errors remain unchanged; missing metadata refuses explicitly.
fn turn(db: &Connection, id: &str) -> Result<(PreparationTurn, Native), E> {
    let (turn, native) = record(db, id)?;
    Ok((turn, native.ok_or(E::Refused("preparation-call-private-invalid"))?))
}
/// Replay recorded intent without granting legacy process ownership. All
/// historical statuses are readonly after parent/hash comparison; the public
/// adapter uses dispatch_if_native before considering a worker. Native records
/// retain strict metadata validation. No reservation or settings grant follows.
fn replay_turn(db: &Connection, id: &str, parent: &str, request_hash: &str) -> Result<PreparationTurn, E> {
    let (turn, _native) = record(db, id)?;
    if turn.preparation_id != parent || turn.request_hash != request_hash {
        return Err(E::Refused("preparation-event-conflict"));
    }
    // Native validation still occurs in record; replay grants no dispatch right.
    Ok(turn)
}

/// Store exactly one main-database row and verify bytes/status after all SQL triggers.
fn save(db: &Connection, t: &PreparationTurn, n: &Native, insert: bool) -> Result<(), E> {
    let raw = encoded(t, n)?;
    let changed = if insert {
        db.execute(
            "INSERT INTO main.preparation_turns(id,preparation_id,status,body) VALUES(?1,?2,?3,?4)",
            params![t.id, t.preparation_id, t.status, raw],
        )
    } else {
        db.execute(
            "UPDATE main.preparation_turns SET status=?3,body=?4 WHERE id=?1 AND preparation_id=?2",
            params![t.id, t.preparation_id, t.status, raw],
        )
    }
    .map_err(E::Sql)?;
    if changed != 1 {
        return Err(E::Refused("preparation-call-row-unmatched"));
    }
    verify_record(db, t, &raw)
}

/// Read back the complete staged turn from main after every SQL write/trigger has run.
/// This readonly witness must precede commit; no later write may invalidate it.
fn verify_record(db: &Connection, t: &PreparationTurn, raw: &[u8]) -> Result<(), E> {
    let mut s=db.prepare("SELECT count(*) FROM main.preparation_turns WHERE id=?1 AND preparation_id=?2 AND status=?3 AND CAST(body AS BLOB)=?4").map_err(E::Sql)?;
    let count = s
        .query_row(params![t.id, t.preparation_id, t.status, raw], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(E::Sql);
    if finished(count, s.finalize().map_err(E::Sql))? != 1 {
        return Err(E::Refused("preparation-call-row-unmatched"));
    }
    Ok(())
}

/// Deployment override is existing emergency policy; no hidden enabled fallback.
pub(super) fn deployment_disabled() -> bool {
    std::env::var_os("SWARM_PREPARATION_DISABLED").is_some_and(|v| v == "1")
}
impl RootStore {
    /// Read configured API and eligible CLI capabilities under saved policy and descriptor custody.
    /// Legacy unconfigured policy refuses; this does not contact the provider or
    /// certify availability. Disabled deployment/setting yields enabled=false.
    pub fn preparation_call_capabilities(&self) -> Result<PreparationCallCapabilities, E> {
        let reservation = self.directory.reserve(false, false).map_err(E::Storage)?;
        let result = (|| {
            let settings = self.read_settings()?;
            let p = settings
                .values
                .preparation_call_policy()
                .map_err(E::Settings)?;
            let all = self.api_connections()?;
            let mut providers = Vec::new();
            let mut unavailable_providers = Vec::new();
            for c in all.connections {
                if c.disabled || !c.has_key {
                    continue;
                }
                let (selected, digest) = self.preparation_api_provider(&c.provider, &settings.values)?;
                let digest = hash(
                    format!(
                        "{}\0{}",
                        digest,
                        settings
                            .history
                            .last()
                            .ok_or(E::Refused("preparation-settings-history-missing"))?
                            .digest
                    )
                    .as_bytes(),
                );
                providers.push(PreparationApiCapability {
                    name: c.provider,
                    model: selected.model,
                    digest,
                    levels: None,
                });
            }
            let launch = settings.values.agent_launch_policy().map_err(E::Settings)?;
            let raw = self.directory.read_capped("providers.json", launch.provider_bytes).map_err(E::Storage)?;
            let configured = crate::decode_providers(&raw).map_err(|e|cause("preparation-provider-invalid",e))?;
            for (name, provider) in configured.providers.into_iter().flatten() {
                if !cli::eligible(&provider) {continue;}
                if !launch.allow_unverified {unavailable_providers.push(PreparationUnavailableProvider{name,reason:"agent-provider-verified-context-required".into()});continue;}
                let (capability, unavailable)=self.preparation_cli_capability(&name,&settings)?;
                if let Some(value)=capability {providers.push(value);}
                if let Some(value)=unavailable {unavailable_providers.push(value);}

            }
            Ok(PreparationCallCapabilities {
                enabled: p.enabled && !deployment_disabled(),
                policy: PreparationCallPolicyView {
                    message_max_bytes: p.message_max_bytes,
                    context_max_bytes: p.context_max_bytes,
                    turn_limit: p.turn_limit,
                    response_max_bytes: p.response_max_bytes,
                    timeout_seconds: p.timeout_seconds,
                    timeout_maximum_seconds: p.timeout_maximum_seconds,
                    refresh_ms: p.refresh_ms,
                    transport: p.transport,
                },
                providers,
                unavailable_providers,
            })
        })();
        finished(result, reservation.close().map_err(E::Storage))
    }
    /// Select exact active configured API model/key and hash both catalogues.
    /// CLI/API namespace collisions and malformed sources refuse; no fallback.
    pub(super) fn preparation_api_provider(
        &self,
        name: &str,
        settings: &EngineSettingsValues,
    ) -> Result<
        (
            crate::provider_connection_catalogue::ConnectionState,
            String,
        ),
        E,
    > {
        let policy = settings.agent_launch_policy().map_err(E::Settings)?;
        let raw = self
            .directory
            .read_capped("ai-connections.json", policy.provider_bytes)
            .map_err(E::Storage)?;
        let cli = self
            .directory
            .read_capped("providers.json", policy.provider_bytes)
            .map_err(E::Storage)?;
        let cli_dto =
            crate::decode_providers(&cli).map_err(|e| cause("preparation-provider-invalid", e))?;
        if cli_dto.schema_version != 1 {
            return Err(E::Refused("preparation-provider-schema-invalid"));
        }
        crate::provider_connection_catalogue::guard(Some(&raw), &cli_dto, "")
            .map_err(|e| E::Launch(Box::new(e)))?;
        let id = name
            .strip_prefix("api-")
            .filter(|s| swarm_identity_contract::name(s.as_bytes()))
            .ok_or(E::Refused("preparation-provider-adapter-unported"))?;
        let c = crate::provider_connection_catalogue::records(Some(&raw))
            .map_err(|e| E::Launch(Box::new(e)))?
            .remove(id)
            .ok_or(E::Refused("preparation-provider-not-configured"))?;
        if c.id != id || c.disabled || c.key.is_empty() || c.model.is_empty() {
            return Err(E::Refused("preparation-provider-unavailable"));
        }
        Ok((
            c,
            hash(&[hash(&raw).as_bytes(), b"\0", hash(&cli).as_bytes()].concat()),
        ))
    }
    /// Run a guarded immediate transaction under the shared storage retry and
    /// settings reservation. Commit failure is explicitly outcome-uncertain;
    /// postcommit binding/close failures never prove rollback. No network here.
    fn preparation_call_tx<T>(
        &self,
        apply: impl Fn(&Connection, &crate::EngineSettingsDocument) -> Result<T, E>,
    ) -> Result<T, E> {
        if !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        let binding = self.bind_root()?;
        let mut committed = false;
        let result = crate::agent_storage_retry::execute_borrowed(
            &self.db,
            &self.directory,
            false,
            |db, settings| {
                super::material_path::verify_material_path(self, &binding)?;
                if !binding.matches(self)? {
                    return Err(E::Refused("preparation-root-instance-changed"));
                }
                let mut tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)
                    .map_err(E::Sql)?;
                tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
                let result = apply(&tx, settings).and_then(|v| {
                    super::material_path::verify_material_path(self, &binding)?;
                    if !binding.matches(self)? {
                        return Err(E::Refused("preparation-root-instance-changed"));
                    }
                    Ok(v)
                });
                match result {
                    Err(e) => finished(Err(e), tx.rollback().map_err(E::Sql)),
                    Ok(v) => {
                        if let Err(error) = tx.commit() {
                            let primary = cause("preparation-call-commit-uncertain", error);
                            // A failed deferred COMMIT can leave SQLite's write
                            // transaction open. Explicit rollback preserves the
                            // original cause and makes this Root reusable; an
                            // autocommit outcome remains uncertain, not retried
                            // as a fresh provider action.
                            return if db.is_autocommit() {
                                Err(primary)
                            } else {
                                finished(Err(primary), db.execute_batch("ROLLBACK").map_err(E::Sql))
                            };
                        }
                        committed = true;
                        super::material_path::verify_material_path(self, &binding)?;
                        if !binding.matches(self)? {
                            return Err(E::Refused("preparation-root-instance-changed"));
                        }
                        Ok(v)
                    }
                }
            },
        );
        let result = finished(result, binding.close());
        match result {
            Err(e) if committed => Err(cause("preparation-call-state-preserved", e)),
            other => other,
        }
    }
}

/// The transaction distinguishes a fresh insert from a read of an existing
/// event. Pending status alone carries no evidence of a fresh insert.
enum SendOutcome {
    Created(PreparationTurn),
    Replayed(PreparationTurn),
}

impl SendOutcome {
    fn turn(&self) -> &PreparationTurn {
        match self {
            Self::Created(turn) | Self::Replayed(turn) => turn,
        }
    }

    fn into_turn(self) -> PreparationTurn {
        match self {
            Self::Created(turn) | Self::Replayed(turn) => turn,
        }
    }
}

impl RootStore {
    /// Admit one explicit text-only API turn, reserving budget and private prompt
    /// atomically. Replay returns the recorded turn before freshness checks and
    /// never repeats a reservation or provider call. Historical terminal levels
    /// may be replayed; new levels remain restricted, replay grants no dispatch.
    /// Current source/settings,
    /// revision, adopted brief and context limits are checked under custody.
    /// Current explicit BLP quarantine refuses before admission/replay. A shared
    /// egress reservation fences identity/BLP policy changes through admission; successful
    /// recording survives a later release error through PreparationRecorded.
    /// This method creates pending data only; dispatch is a separate owned gate.
    /// BF-16c: `reader_token` is the caller's local bearer credential (`None` =
    /// bare session, never authorization). Once this preparation's recorded
    /// turns match at least one admission receipt (classified domain), the
    /// shared reader verdict runs BEFORE the turn is returned — both on the
    /// replay path (the recorded turn with its classified answer) and on the
    /// first-admission path (the assembled prompt embeds earlier classified
    /// history). A refusal rolls the transaction back: no turn is recorded, no
    /// budget reserved, no byte served. Zero matched receipts keeps the legacy
    /// bare-session path.
    pub fn preparation_send<W: crate::WorkEnvironment>(
        &self,
        raw: &[u8],
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<PreparationTurn, E> {
        self.preparation_send_outcome(raw, environment, reader_token)
            .map(SendOutcome::into_turn)
    }

    /// Send through the Web/CLI contract. Only a fresh confirmed insert can
    /// request dispatch. A replay returns the retained turn under its reader
    /// checks even when it is pending and unclaimed. Dispatch can fail after
    /// recording or starting work; preserve the recorded ID and original cause.
    /// Returns the same turn projection as the record-only API.
    pub fn preparation_send_and_dispatch<W: crate::WorkEnvironment>(
        &self,
        raw: &[u8],
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<PreparationTurn, E> {
        let outcome = self.preparation_send_outcome(raw, environment, reader_token)?;
        if let SendOutcome::Created(ref turn) = outcome {
            self.preparation_dispatch_if_native(&turn.id)
                .map_err(|primary| E::PreparationRecorded {
                    primary: Box::new(primary),
                    id: turn.id.clone(),
                    revision: turn.revision,
                })?;
        }
        Ok(outcome.into_turn())
    }

    /// Preserve the outcome through quarantine and transaction release. Any
    /// error from either boundary prevents automatic dispatch.
    fn preparation_send_outcome<W: crate::WorkEnvironment>(
        &self,
        raw: &[u8],
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<SendOutcome, E> {
        if !self.writable { return Err(E::Refused("root-read-only")); }
        let mut receipt = None;
        self.with_preparation_egress(|| {
            let outcome = self.preparation_send_unquarantined(raw, environment, reader_token)?;
            let turn = outcome.turn();
            receipt = Some((turn.id.clone(), turn.revision));
            Ok(outcome)
        }).map_err(|primary| match receipt {
            Some((id, revision)) => E::PreparationRecorded { primary: Box::new(primary), id, revision },
            None => primary,
        })
    }
    /// Admit the legacy-shaped intent only while the caller holds the current
    /// quarantine reservation. Preserves replay, source/budget validation and
    /// recorded/uncertain commit errors; performs no provider IO or adoption.
    fn preparation_send_unquarantined<W: crate::WorkEnvironment>(
        &self,
        raw: &[u8],
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<SendOutcome, E> {
        if crate::preparation_admission_binding::v2::routed_intent(raw)?.is_some() {
            return self.preflight_send2(reader_token);
        }
        let r = validated_send(raw)?;
        let request_hash =
            hash(&crate::encode_model(&r).map_err(|e| cause("preparation-send-encode", e))?);
        // A staged classified admission must never take the unclassified
        // path or reserve a turn. The egress reader excludes its publisher.
        for name in self.directory.names().map_err(E::Storage)? {
            super::preparation_admission::custody::pending(self, &name, |a| {
                a.captured.preparation_id == r.preparation_id
                    && a.captured.provider == r.provider
                    && a.captured.request_hash == request_hash
            })?;
        }
        let id = format!(
            "pt-{}",
            &hash(format!("{}\0{}", r.preparation_id, r.event_id).as_bytes())[..32]
        );
        let bf25_id = crate::preparation_admission_binding::v2::validated_turn_id(&r)?;
        let at = environment.timestamp().map_err(E::Runtime)?;
        // Opaque generated gate token; no claimed cryptographic agent identity.
        let nonce = environment.identifier("pc-").map_err(E::Runtime)?;
        self.preparation_call_tx(|db,settings|{
            // Refuse the BF25 physical name before any legacy replay, capture,
            // or reservation. Only a verified transition may resolve that name.
            let mut stmt = db.prepare(
                "SELECT count(CASE WHEN id=?1 THEN 1 END), count(CASE WHEN id=?2 THEN 1 END)
                 FROM main.preparation_turns WHERE id IN (?1,?2)"
            ).map_err(E::Sql)?;
            let counts = stmt.query_row([&id, &bf25_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            }).map_err(E::Sql);
            let (exists, current_exists) = finished(counts, stmt.finalize().map_err(E::Sql))?;
            if current_exists != 0 {
                return Err(E::Refused("preparation-event-conflict"));
            }
            if exists>0{
                let turn=replay_turn(db,&id,&r.preparation_id,&request_hash)?;
                // BF-16c presentation frontier: a replay serves the recorded
                // turn (classified answer included). Decide the reader before
                // returning any byte — same shared verdict, same codes.
                let p=super::preparation_read::stored(db,&r.preparation_id)?;
                super::preparation_dialogue::reader_verdict(
                    self,
                    db,
                    &p,
                    &super::preparation_read::recorded_turn_keys(db,&p)?,
                    reader_token,
                )?;
                return Ok(SendOutcome::Replayed(turn));
            }
            let (t,n,p)=self.capture_in_tx(db,settings,&r,at.clone(),nonce.clone(),id.clone(),request_hash.clone(), |t,n,p,_| Ok((t,n,p)))?;
            save(db,&t,&n,true)?;
            // BF-16c presentation frontier: the just-recorded turn makes this
            // preparation's classified domain matchable by admission receipts
            // (same provider/request-hash keys), and the assembled prompt
            // embeds earlier classified history. Decide the reader INSIDE the
            // transaction: a refusal rolls the whole admission back — no turn
            // row, no budget reservation, no byte served.
            super::preparation_dialogue::reader_verdict(
                self,
                db,
                &p,
                &super::preparation_read::recorded_turn_keys(db,&p)?,
                reader_token,
            )?;
            let reservation = super::preparation_call_budget::reserve(db, &p, &t.id)?;
            verify_record(db, &t, &encoded(&t, &n)?)?;
            super::preparation_call_budget::verify(db, &reservation)?;
            Ok(SendOutcome::Created(t))
        })
    }
    /// Guard the actual public v2 consumer before receipt or witness lookup.
    /// The caller holds the egress reservation. Authenticate the local token
    /// under the current Trust reservation and refuse absent independent
    /// receipt custody. No legacy replay, SQL, budget or dispatch is attempted.
    fn preflight_send2(&self, reader_token: Option<&str>) -> Result<SendOutcome, E> {
        use super::{preparation_dialogue as dialogue, reader_guard::ReaderIdentityState};
        let initial = self.instance()?;
        let guard = self.directory.reserve_trust(false).map_err(E::Storage)?;
        let result = (|| {
            let (state, actor) = match self.reader_identity_state(reader_token)? {
                ReaderIdentityState::BareSession => return Err(E::Refused(dialogue::AUTHENTICATION_REQUIRED)),
                ReaderIdentityState::AbsentJournal => return Err(E::Refused(dialogue::POLICY_REQUIRED)),
                ReaderIdentityState::Current { state, actor } => (state, actor),
            };
            let current = state.confidentiality.as_ref().ok_or(E::Refused(dialogue::POLICY_REQUIRED))?
                .current().map_err(|e| E::Trust(Box::new(e)))?;
            if current.trust_revision() != state.revision {
                return Err(E::Refused(dialogue::POLICY_STALE));
            }
            if !current.policy().clearances.contains_key(&actor.subject) {
                return Err(E::Refused("blp-dialogue-access-denied"));
            }
            if self.instance()? != initial {
                return Err(E::Refused("preparation-root-instance-changed"));
            }
            Err(E::Refused("blp-admission-v2-custody-required"))
        })();
        finished(result, guard.close().map_err(E::Storage))
    }

    /// Shared historical send producer. All source/settings/provider/limit
    /// checks and prompt assembly occur here under the caller's SQL/settings
    /// snapshot. Returns captured intent plus native provenance and parent,
    /// without recording a turn, reserving budget or invoking a provider.
    /// The consumer runs inside the existing transaction with the assembled
    /// turn, private metadata and borrowed original inputs. Its errors propagate
    /// to the same transaction boundary; receipt custody remains its obligation.
    fn capture_in_tx<T>(&self, db: &Connection, settings: &crate::EngineSettingsDocument,
        r: &PreparationSend, at: String, nonce: String, id: String, request_hash: String,
        consume: impl FnOnce(PreparationTurn, Native, crate::Preparation, &CapturedAssembly<'_>) -> Result<T,E>)
        -> Result<T, E>
    {
            let requested=requested_level(&r.level)?;
            if r.provider.starts_with("api-") && !requested.is_empty(){return Err(E::Refused("preparation-send-invalid"));}
            let policy=settings.values.preparation_call_policy().map_err(E::Settings)?;
            if !policy.enabled || deployment_disabled(){return Err(E::Refused("preparation-call-disabled"));}
            if policy.message_max_bytes.is_some_and(|n|r.message.len()>n){return Err(E::Refused("preparation-message-over-limit"));}
            let p=stored(db,&r.preparation_id)?;
            if r.expected_revision!=Some(p.revision){return Err(E::Refused("preparation-revision-conflict"));}
            let read=settings.values.preparation_read_policy().map_err(E::Settings)?;
            let mut observed=super::preparation_methods::catalogue(&self.root,read.method_max_bytes)?;
            let selected=observed.value.iter().find(|m|m.id==if p.method=="audit_pdca"{"audit-pdca"}else{&p.method} && m.available).ok_or(E::Refused("preparation-method-unavailable"));
            let method=match selected{Ok(m)=>m,Err(mut e)=>{for c in observed.causes.drain(..){e=E::Cleanup{primary:Some(Box::new(e)),cleanup:Box::new(c)};}return Err(e);}};
            if method.sha256!=p.method_hash{return Err(E::Refused("preparation-stale-method"));}
            let methods=super::preparation_methods::prompt_sources(&self.root,method,read.method_max_bytes)?;
            let (provider,source)=self.preparation_selected_provider_level(&r.provider,&settings.values,requested)?;
            let digest=hash(format!("{}\0{}",source,settings.history.last().ok_or(E::Refused("preparation-settings-history-missing"))?.digest).as_bytes());
            let route=provider.route(&digest);
            // Canonical CLI model-policy hash plus the existing native cap-hash
            // alias; the mandatory fresh capability binds both to actual sources.
            if r.capability_hash!=digest || (!r.policy_hash.is_empty() && r.policy_hash!=digest && route.as_ref().map(|r|r.policy_hash.as_str())!=Some(r.policy_hash.as_str())){return Err(E::Refused("preparation-capability-stale"));}
            let mut turns=super::preparation_dialogue::read(db,&p,Some(&method.sha256),&self.instance()?)?;
            if turns.iter().any(PreparationTurn::active){return Err(E::Refused("preparation-turn-active"));}
            if policy.turn_limit.is_some_and(|n|turns.len()>=n){return Err(E::Refused("preparation-turn-limit"));}
            for doc in p.documents.iter().flat_map(|docs|docs.values()).chain(p.adopted_brief.iter().map(Box::as_ref)){
                if !crate::preparation_models::document_digest_matches(doc){return Err(E::Refused("preparation-document-digest-mismatch"));}
            }
            if r.target=="plan"{
                let brief=p.adopted_brief.as_deref().ok_or(E::Refused("preparation-stale-brief"))?;
                if p.documents.as_ref().and_then(|d|d.get("brief")).is_none_or(|b|b.sha256!=brief.sha256) || p.documents.as_ref().and_then(|d|d.get("besoin")).map_or("",|d|d.sha256.as_str())!=brief.need_hash{return Err(E::Refused("preparation-stale-brief"));}
            }
            let project=crate::read_project_context(&self.root,"preparation",&settings.values.context_policy_limits().map_err(E::Settings)?).map_err(E::Context)?;
            let omitted=if r.context_mode=="recent"{turns.len().saturating_sub(1)}else{0};
            if omitted>0{turns.drain(..omitted);}
            let history:Vec<_>=turns.iter().map(|t|serde_json::json!({"question":t.question,"answer":t.answer,"status":t.status})).collect();
            let data=serde_json::json!({"documents":p.documents,"sources":p.sources,"adopted_brief":p.adopted_brief,"method":p.method,"method_sources":methods,"history":history,"history_mode":r.context_mode,"earlier_exchanges_not_sent":omitted,"user_message":r.message});
            let plan=if r.target=="plan"{Some(plan_contract(&settings.values)?)}else{None};
            let (project_prompt,project_context)=match project{
                Some(captured)=>(Some(captured.prompt),Some(captured.context)),
                None=>(None,None),
            };
            let assembly=CapturedAssembly{
                context:project_prompt.as_deref(),
                instructions:super::preparation_prompt::ENGINE_INSTRUCTIONS,
                plan:plan.as_deref(),
                data:&data,
            };
            let (prompt,prompt_provenance)=super::preparation_prompt::assemble(
                assembly.context,assembly.instructions,assembly.plan,assembly.data)?;
            if policy.context_max_bytes.is_some_and(|n|prompt.len()>n){return Err(E::Refused("preparation-context-over-limit"));}
            let t=PreparationTurn{id:id.clone(),preparation_id:p.id.clone(),status:"pending".into(),created_at:at.clone(),revision:p.revision,method_hash:method.sha256.clone(),provider:r.provider.clone(),provider_digest:source.clone(),request_hash:request_hash.clone(),question:crate::text::trim_space(&r.message).into(),prompt,context_mode:r.context_mode.clone(),target:r.target.clone(),project:project_context.as_ref().map(|context|Box::new(context.clone())),model_route:route.clone().map(Box::new),timeout_seconds:i64::try_from(policy.timeout_seconds).map_err(|e|cause("preparation-timeout-representation",e))?,timeout_maximum:i64::try_from(policy.timeout_maximum_seconds).map_err(|e|cause("preparation-timeout-representation",e))?,..Default::default()};
            let event=settings.values.agent_execution_policy().map_err(E::Settings)?.event_max_bytes.0.map(|v|usize::try_from(v.0)).transpose().map_err(|e|cause("preparation-event-representation",e))?;
            let n=Native{monitor:None,version:3,prompt_provenance:Some(prompt_provenance),request_level:requested.into(),root:self.instance()?,nonce:nonce.clone(),settings_digest:settings.history.last().ok_or(E::Refused("preparation-settings-history-missing"))?.digest.clone(),provider_source:source,project:project_context,policy:SavedPolicy{timeout:policy.timeout_seconds,observation:policy.observation_ms,response:policy.response_max_bytes,event,h1:policy.http1_max_headers,h2:policy.http2_max_header_bytes,transport:policy.transport}};
        consume(t,n,p,&assembly)
    }

    /// Capture the SAME producer as send in a rolled-back read transaction,
    /// under existing saved settings/contention and material-Root guards.
    /// Returns private bytes/provenance only to trusted admission consumers;
    /// never writes SQL, reserves budget, dispatches or assigns classification.
    /// Caller owns Trust authority; this requires an autocommit Root connection.
    /// Every read/rollback/material/close cause propagates without a fallback.
    pub(super) fn capture_admission_intent(&self, raw: &[u8]) -> Result<AdmissionCapture, E> {
        use crate::WorkEnvironment;
        let r=validated_send(raw)?;
        let request_hash=hash(&crate::encode_model(&r).map_err(|e|cause("preparation-send-encode",e))?);
        let id=format!("pt-{}",&hash(format!("{}\0{}",r.preparation_id,r.event_id).as_bytes())[..32]);
        let mut environment=crate::SystemEnvironment;
        let at=environment.timestamp().map_err(E::Runtime)?;
        let nonce=environment.identifier("pc-").map_err(E::Runtime)?;
        crate::agent_storage_retry::execute_borrowed(&self.db,&self.directory,false,|db,settings| {
            super::material_path::with_material_read(self,|| {
                let mut tx=Transaction::new_unchecked(db,TransactionBehavior::Deferred).map_err(E::Sql)?;
                tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
                let result=self.capture_in_tx(&tx,settings,&r,at.clone(),nonce.clone(),id.clone(),request_hash.clone(),
                    |t,n,_,_| Ok(AdmissionCapture {preparation_id:t.preparation_id,
                        source_revision:t.revision,provider:t.provider,provider_source:n.provider_source,
                        request_level:n.request_level,target:t.target,context_mode:t.context_mode,
                        request_hash:t.request_hash,settings_digest:n.settings_digest,prompt:t.prompt,
                        provenance:n.prompt_provenance.ok_or(E::Refused("blp-preparation-provenance-required"))?}));
                finished(result,tx.rollback().map_err(E::Sql))
            })
        })
    }

    /// Prepare a private v2 receipt candidate using the actual capture producer.
    /// The caller is the current authenticated admission actor under the Trust
    /// reservation, with the validated complete policy history. The same saved
    /// settings and material guard cover capture and classification. Roll back
    /// the SQL read transaction before returning any bytes. No receipt write,
    /// budget, business turn, provider call or independent custody proof.
    pub(super) fn capture_receipt_candidate(
        &self, raw: &[u8], principal: &str,
        history: &crate::trust::confidentiality::Record, trust_revision: i64,
    ) -> Result<Vec<u8>, E> {
        use crate::WorkEnvironment;
        let entry = history.current().map_err(|e| E::Trust(Box::new(e)))?;
        let snapshot = native4::receipt::Snapshot {
            policy: entry.policy(), revision: entry.revision(),
            entry_trust_revision: entry.trust_revision(), trust_revision,
        };
        let request = snapshot.prepare_details(raw, principal)?;
        let send = request.send_envelope()?;
        let mut environment = crate::SystemEnvironment;
        let at = environment.timestamp().map_err(E::Runtime)?;
        let nonce = environment.identifier("pc-").map_err(E::Runtime)?;
        crate::agent_storage_retry::execute_borrowed(&self.db,&self.directory,false,|db,settings| {
            super::material_path::with_material_read(self,|| {
                let mut tx=Transaction::new_unchecked(db,TransactionBehavior::Deferred).map_err(E::Sql)?;
                tx.set_drop_behavior(rusqlite::DropBehavior::Ignore);
                let result = self.capture_in_tx(
                    &tx, settings, &request.intent, at.clone(), nonce.clone(),
                    request.link.turn_id().to_owned(), request.link.join().to_owned(),
                    |turn, native, _, assembly| {
                        let witness = native4::Witness {
                            send: &send, principal, admission_event: &request.event_id,
                            receipt_binding: request.link.binding(), turn: &turn,
                            root: &native.root, nonce: &native.nonce,
                            settings_digest: &native.settings_digest,
                            provider_source: &native.provider_source,
                            project: native.project.as_ref(), policy: &native.policy,
                            monitor: native.monitor.as_ref(), context: assembly.context,
                            instructions: assembly.instructions, plan: assembly.plan, data: assembly.data,
                        };
                        let manifest = native.prompt_provenance.as_ref()
                            .ok_or(E::Refused("blp-preparation-provenance-required"))?;
                        let project = self.root.as_os_str().as_encoded_bytes();
                        let preview = crate::trust::confidentiality::slice_v2::project(
                            history, project, manifest.verified_slices(&turn.prompt)?,
                        )?;
                        let index = preview.verify(preview.rows())?;
                        let bytes = native4::native4_bytes(&witness)?;
                        let expected = native4::receipt::ExpectedReceipt::derive_indexed(
                            &bytes, &witness, &snapshot, project, &index,
                        )?;
                        let source = native4::WitnessSource::capture(&witness)?;
                        let encoded = crate::encode_model(&source)
                            .map_err(|e| cause("preparation-native4-witness-encode", e))?;
                        let retained: native4::WitnessSource = serde_json::from_slice(&encoded)
                            .map_err(|e| cause("preparation-native4-witness-invalid", e))?;
                        let (reconstructed, reconstructed_bytes) = retained.reconstruct_initial(
                            &send, principal, &request.event_id, request.link.binding(),
                        )?;
                        if reconstructed_bytes != bytes || reconstructed.prompt != turn.prompt {
                            return Err(E::Refused("preparation-native4-witness-reconstruction-mismatch"));
                        }
                        let capture = retained.verify_substitute(
                            &send, principal, &request.event_id, request.link.binding(), &reconstructed, &reconstructed_bytes,
                        )?;
                        expected.verify_capture(&capture)?;
                        expected.verify_capture(&retained.verify_substitute(
                            &send, principal, &request.event_id, request.link.binding(), &turn, &bytes,
                        )?)?;
                        let reconstructed_receipt = native4::receipt::ExpectedReceipt::derive_retained(
                            raw, principal, &retained, &snapshot, history, project,
                        )?;
                        expected.verify(&reconstructed_receipt.encode()?)?;
                        expected.encode()
                    },
                );
                finished(result, tx.rollback().map_err(E::Sql))
            })
        })
    }

}

/// Current saved plan/task policies accompany a fixed wire-format example.
/// Values in the example demonstrate syntax only and grant no future launch.
fn plan_contract(settings: &EngineSettingsValues) -> Result<String, E> {
    let plan = settings.preparation_plan_policy().map_err(E::Settings)?;
    let task = settings.mutation_limits().map_err(E::Settings)?.task;
    Ok(format!("\nLe champ plan contient un objet JSON version1 avec objective, assumptions[], questions[{{question,answer}}], tasks[]. Chaque tâche a id,title,role=worker,scope,deliverable,depends[],criteria[],proof,entry,validation,delivery,stop,max_attempts,max_tool_calls. Références connues, sans cycle. Les réponses de questions restent vides. Aucun résultat ou coût mesuré inventé. Les contrôles décrivent des preuves futures. Les paramètres et plafonds effectifs sont {plan:?} et {task:?}. Le format externe reste message et plan sérialisé en chaîne.\n",plan=plan,task=task))
}

impl RootStore {
    /// At a public send receipt, dispatch only an observed native pending turn.
    /// Historical replay returns false without spawning, reservation or process
    /// adoption. Strict native decoding/Root binding still apply; the existing
    /// gated dispatcher repeats its authoritative checks after this observation.
    /// True means the native dispatch path was requested, not provider execution.
    /// Transaction/storage/spawn/cleanup errors preserve their original causes.
    pub fn preparation_dispatch_if_native(&self, id: &str) -> Result<bool, E> {
        let eligible = self.preparation_call_tx(|db, _| {
            let (t, native) = record(db,id)?;
            let Some(n) = native else { return Ok(false); };
            if n.root != self.instance()? { return Err(E::Refused("preparation-root-instance-changed")); }
            Ok(t.status == "pending" && t.supervisor_pid == 0)
        })?;
        if eligible { self.preparation_dispatch(id)?; }
        Ok(eligible)
    }

    /// Start only an unclaimed pending native turn behind an anonymous stdin
    /// gate. Record the actual child PID/start stamp before releasing the nonce.
    /// Exact replay cannot start a second claimed call. Failure kills/reaps only
    /// this owned unstarted child, preserving cleanup causes and pending history.
    /// This starts the same Rust executable, never a configured shell command.
    pub fn preparation_dispatch(&self, id: &str) -> Result<(), E> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("/proc/self/exe")
            .args(["_prepare_turn", id, "--root"])
            .arg(&self.root)
            .arg("--json")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| cause("preparation-worker-spawn", e))?;
        let mut registration = None;
        let result = (|| {
            let observed = crate::observe_linux_process(child.id())
                .map_err(|e| cause("preparation-worker-observe", e))?;
            let host = crate::SupervisorIdentity::current()
                .map_err(|e| cause("preparation-worker-observe", e))?;
            let nonce = self.preparation_call_tx(|db, _| {
                let (mut t, n) = turn(db, id)?;
                if t.status != "pending" || t.supervisor_pid != 0 {
                    return Ok(None);
                }
                if n.root != self.instance()? {
                    return Err(E::Refused("preparation-root-instance-changed"));
                }
                t.supervisor_pid = i64::from(observed.pid());
                t.supervisor_stamp = observed.process_stamp().into();
                t.host = host.host().into();
                save(db, &t, &n, false)?;
                Ok(Some((
                    n.nonce,
                    super::preparation_call_monitor::Registration {
                        root: n.root,
                        pid: t.supervisor_pid,
                        stamp: t.supervisor_stamp,
                        host: t.host,
                    },
                )))
            })?;
            if let Some((nonce, registered)) = nonce {
                registration = Some(registered);
                let mut gate = child
                    .stdin
                    .take()
                    .ok_or(E::Refused("preparation-worker-gate-missing"))?;
                let token = hash(nonce.as_bytes());
                let sent = gate
                    .write_all(token.as_bytes())
                    .and_then(|_| gate.flush())
                    .map_err(|e| cause("preparation-worker-gate-write", e));
                use std::os::fd::IntoRawFd;
                finished(
                    sent,
                    nix::unistd::close(gate.into_raw_fd())
                        .map_err(|e| cause("preparation-worker-gate-close", e)),
                )?;
                Ok(true)
            } else {
                Ok(false)
            }
        })();
        match result {
            Ok(true) => {
                let registered =
                    registration.ok_or(E::Refused("preparation-worker-registration-missing"))?;
                match super::preparation_call_monitor::reap(
                    child,
                    self.root.clone(),
                    id.into(),
                    registered.clone(),
                ) {
                    Ok(()) => Ok(()),
                    Err((mut child, primary)) => {
                        let killed = child
                            .kill()
                            .map_err(|e| cause("preparation-worker-cancel", e));
                        let reaped = child
                            .wait()
                            .map(|_| ())
                            .map_err(|e| cause("preparation-worker-reap", e));
                        let recovered = self.preparation_monitor_settle(
                            id,
                            &registered,
                            super::preparation_call_monitor::Notice::new(
                                "preparation-worker-monitor-spawn-failed",
                                None,
                            ),
                        );
                        finished(finished(finished(Err(primary), killed), reaped), recovered)
                    }
                }
            }
            other => {
                let primary = match other {
                    Ok(false) => Ok(()),
                    Err(e) => Err(e),
                    _ => unreachable!(),
                };
                let killed = child
                    .kill()
                    .map_err(|e| cause("preparation-worker-cancel", e));
                let reaped = child
                    .wait()
                    .map(|_| ())
                    .map_err(|e| cause("preparation-worker-reap", e));
                let recovered = match registration {
                    Some(r) => self.preparation_monitor_settle(
                        id,
                        &r,
                        super::preparation_call_monitor::Notice::new(
                            "preparation-worker-dispatch-incomplete",
                            None,
                        ),
                    ),
                    None => Ok(()),
                };
                finished(finished(finished(primary, killed), reaped), recovered)
            }
        }
    }
    /// Claim a registered pending turn using its private stdin token, current
    /// kernel PID/stamp/host, physical Root, source and settings. Recheck budget
    /// and move reserved→estimated BEFORE returning a request able to contact
    /// the provider. Explicit quarantine refuses before that transition. This
    /// observation is not a lease for future IO: actual transport rechecks under
    /// its own held reservation. Subsequent cancellation/error never refunds estimated.
    pub fn preparation_worker_claim(
        &self,
        id: &str,
        token: &str,
    ) -> Result<PreparationWorkerRequest, E> {
        self.with_preparation_egress(|| self.preparation_worker_claim_unquarantined(id, token))
    }
    /// Build a request only under the caller's quarantine reservation. Kernel
    /// registration, freshness and budget checks remain authoritative; actual
    /// API/CLI transport must reacquire the reservation at last use.
    fn preparation_worker_claim_unquarantined(
        &self,
        id: &str,
        token: &str,
    ) -> Result<PreparationWorkerRequest, E> {
        let identity = crate::SupervisorIdentity::current()
            .map_err(|e| cause("preparation-worker-identity", e))?;
        self.preparation_call_tx(|db, settings| {
            let (mut t, n) = turn(db, id)?;
            if t.status != "pending"
                || token != hash(n.nonce.as_bytes())
                || t.supervisor_pid != identity.pid()
                || t.supervisor_stamp != identity.process_stamp()
                || t.host != identity.host()
            {
                return Err(E::Refused("preparation-worker-registration-mismatch"));
            }
            self.preparation_call_current(&t, &n, settings)?;
            let p = stored(db, &t.preparation_id)?;
            if p.revision != t.revision || p.method_hash != t.method_hash {
                return Err(E::Refused("preparation-call-stale"));
            }
            let (provider, source) =
                self.preparation_selected_provider_level(&t.provider, &settings.values, &n.request_level)?;
            if source != n.provider_source {
                return Err(E::Refused("preparation-provider-source-changed"));
            }
            let w = super::preparation_call_budget::existing(db, &p, id)?;
            t.status = "running".into();
            save(db, &t, &n, false)?;
            super::preparation_call_budget::mark_attempt(db, &w)?;
            verify_record(db, &t, &encoded(&t, &n)?)?;
            Ok(match provider {
                cli::Selected::Api(provider) => PreparationWorkerRequest::Api(PreparationApiRequest {
                    base_url: provider.base_url, key: provider.key, model: provider.model,
                    prompt: t.prompt, transport: n.policy.transport,
                    response_max_bytes: n.policy.response, event_max_bytes: n.policy.event,
                    http1_max_headers: n.policy.h1, http2_max_header_bytes: n.policy.h2,
                    timeout_seconds: n.policy.timeout, observation_ms: n.policy.observation,
                }),
                cli::Selected::Cli { .. } => PreparationWorkerRequest::Cli(PreparationCliRequest {
                    response_max_bytes: n.policy.response, event_max_bytes: n.policy.event,
                    timeout_seconds: n.policy.timeout, observation_ms: n.policy.observation,
                }),
            })
        })
    }
    /// Check admission assumptions against current saved policy and observed
    /// method/project bytes. This is freshness, not OS confinement or a lease.
    fn preparation_call_current(
        &self,
        t: &PreparationTurn,
        n: &Native,
        s: &crate::EngineSettingsDocument,
    ) -> Result<(), E> {
        let p = s.values.preparation_call_policy().map_err(E::Settings)?;
        let event = s
            .values
            .agent_execution_policy()
            .map_err(E::Settings)?
            .event_max_bytes
            .0
            .map(|v| usize::try_from(v.0))
            .transpose()
            .map_err(|e| cause("preparation-event-representation", e))?;
        let expected = SavedPolicy {
            timeout: p.timeout_seconds,
            observation: p.observation_ms,
            response: p.response_max_bytes,
            event,
            h1: p.http1_max_headers,
            h2: p.http2_max_header_bytes,
            transport: p.transport.clone(),
        };
        if n.policy != expected {
            return Err(E::Refused("preparation-call-policy-changed"));
        }
        if !p.enabled || deployment_disabled() {
            return Err(E::Refused("preparation-call-disabled"));
        }
        if n.root != self.instance()?
            || n.settings_digest
                != s.history
                    .last()
                    .ok_or(E::Refused("preparation-settings-history-missing"))?
                    .digest
        {
            return Err(E::Refused("preparation-call-source-changed"));
        }
        let read = s.values.preparation_read_policy().map_err(E::Settings)?;
        let observed = super::preparation_methods::catalogue(&self.root, read.method_max_bytes)?;
        if !observed
            .value
            .iter()
            .any(|m| m.available && m.sha256 == t.method_hash)
        {
            let e = observed.causes.into_iter().fold(
                E::Refused("preparation-stale-method"),
                |primary, cleanup| E::Cleanup {
                    primary: Some(Box::new(primary)),
                    cleanup: Box::new(cleanup),
                },
            );
            return Err(e);
        }
        let context = crate::read_project_context(
            &self.root,
            "preparation",
            &s.values.context_policy_limits().map_err(E::Settings)?,
        )
        .map_err(E::Context)?;
        if context.map(|p| p.context) != n.project {
            return Err(E::Refused("preparation-project-context-changed"));
        }
        Ok(())
    }
    /// Poll current owned worker state. A stop, revision/policy/source change or
    /// physical Root change cancels local HTTP; this proves no remote rollback.
    /// Unknown observation/SQL errors propagate instead of a healthy fallback.
    pub fn preparation_worker_continue(&self, id: &str) -> Result<bool, E> {
        let identity = crate::SupervisorIdentity::current()
            .map_err(|e| cause("preparation-worker-identity", e))?;
        let reservation = self.directory.reserve(false, false).map_err(E::Storage)?;
        let result = super::material_path::with_material_read(self, || {
            let (t, n) = turn(&self.db, id)?;
            if t.supervisor_pid != identity.pid()
                || t.supervisor_stamp != identity.process_stamp()
                || t.host != identity.host()
            {
                return Err(E::Refused("preparation-worker-registration-mismatch"));
            }
            if t.status != "running" {
                return Ok(false);
            }
            let s = self.read_settings()?;
            self.preparation_call_current(&t, &n, &s)?;
            let p = stored(&self.db, &t.preparation_id)?;
            let (_, source) = self.preparation_selected_provider_level(&t.provider, &s.values, &n.request_level)?;
            Ok(p.revision == t.revision
                && p.method_hash == t.method_hash
                && source == n.provider_source)
        });
        finished(result, reservation.close().map_err(E::Storage))
    }
    /// Persist the owned worker's final answer or safe failure code. Cancellation
    /// wins over a concurrently arriving answer. An attempted reservation stays
    /// estimated regardless of local output, usage or failure; no cost invented.
    /// Answer validation rejects unknown fields, nonstring/empty message, document
    /// policy overflow and invalid plan. Documents are never adopted here.
    /// With no answer, an omitted or blank diagnostic receives a stable
    /// failure code. Existing terminal outcomes are returned unchanged.
    pub fn preparation_worker_finish<W: crate::WorkEnvironment>(
        &self,
        id: &str,
        answer: Option<&str>,
        usage: Option<&crate::Usage>,
        failure: &str,
        environment: &mut W,
    ) -> Result<PreparationTurn, E> {
        let identity = crate::SupervisorIdentity::current()
            .map_err(|e| cause("preparation-worker-identity", e))?;
        // One timestamp for a real transition, including transaction retries.
        let clock = std::cell::RefCell::new((environment, None::<String>));
        self.preparation_call_tx(|db, settings| {
            let (mut t, n) = turn(db, id)?;
            if t.supervisor_pid != identity.pid()
                || t.supervisor_stamp != identity.process_stamp()
                || t.host != identity.host()
                || n.root != self.instance()?
            {
                return Err(E::Refused("preparation-worker-registration-mismatch"));
            }
            if !matches!(t.status.as_str(), "pending" | "running" | "stopping") {
                return Ok(t);
            }
            let stopping = t.status == "stopping";
            t.status = if stopping {
                "interrupted"
            } else if answer.is_some() {
                "answered"
            } else {
                "failed"
            }
            .into();
            let mut clock = clock.borrow_mut();
            t.ended_at = match &clock.1 {
                Some(at) => at.clone(),
                None => {
                    let at = clock.0.timestamp().map_err(E::Runtime)?;
                    clock.1 = Some(at.clone());
                    at
                }
            };
            drop(clock);
            if let Some(raw) = answer.filter(|_| !stopping) {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Answer {
                    message: String,
                    #[serde(default)]
                    brief: String,
                    #[serde(default)]
                    plan: String,
                }
                // Strict native provider response: duplicates/unknowns refuse.
                let mut a: Answer = serde_json::from_str(raw)
                    .map_err(|e| cause("preparation-answer-invalid", e))?;
                if crate::text::trim_space(&a.message).is_empty()
                    || (t.target == "plan" && (!a.brief.is_empty() || a.plan.is_empty()))
                    || (t.target != "plan" && !a.plan.is_empty())
                {
                    return Err(E::Refused("preparation-answer-invalid"));
                }
                let cap = settings
                    .values
                    .preparation_write_policy()
                    .map_err(E::Settings)?
                    .document_max_bytes;
                if cap.is_some_and(|n| a.brief.len() > n || a.plan.len() > n) {
                    return Err(E::Refused("preparation-answer-over-limit"));
                }
                if !a.plan.is_empty() {
                    let p = stored(db, &t.preparation_id)?;
                    let mut parsed = super::preparation_plan::validate_draft(
                        a.plan.as_bytes(),
                        &p.method,
                        &settings
                            .values
                            .preparation_plan_policy()
                            .map_err(E::Settings)?,
                        &settings.values.mutation_limits().map_err(E::Settings)?.task,
                    )?;
                    // Provider output never supplies operator decisions. Keep
                    // proposal counts truthful; the explicit use-proposal writer
                    // alone restores identical previously saved questions.
                    for question in parsed.questions.iter_mut().flatten() {
                        question.answer.clear();
                    }
                    let dependencies =
                        parsed
                            .tasks
                            .iter()
                            .flatten()
                            .try_fold(0usize, |count, task| {
                                count
                                    .checked_add(task.depends.as_ref().map_or(0, Vec::len))
                                    .ok_or(E::Refused("preparation-plan-count-overflow"))
                            })?;
                    a.plan = String::from_utf8(
                        crate::encode_model(&parsed)
                            .map_err(|e| cause("preparation-plan-encode", e))?,
                    )
                    .map_err(|e| cause("preparation-plan-utf8", e))?;
                    if cap.is_some_and(|n| a.plan.len() > n) {
                        return Err(E::Refused("preparation-answer-over-limit"));
                    }
                    t.plan_summary = Some(Box::new(crate::PreparationPlanSummary {
                        missions: i64::try_from(parsed.tasks.as_ref().map_or(0, Vec::len))
                            .map_err(|e| cause("preparation-plan-count", e))?,
                        dependencies: i64::try_from(dependencies)
                            .map_err(|e| cause("preparation-plan-count", e))?,
                        open_questions: i64::try_from(
                            parsed.questions.as_ref().map_or(0, Vec::len),
                        )
                        .map_err(|e| cause("preparation-plan-count", e))?,
                    }));
                }
                t.answer = Some(Box::new(crate::PreparationAnswer {
                    message: a.message,
                    brief: a.brief,
                    plan: a.plan,
                }));
                t.usage = usage.cloned().map(Box::new);
            } else {
                if !stopping || t.error.is_empty() {
                    t.error = if stopping {
                        "preparation-call-interrupted"
                    } else if crate::text::trim_space(failure).is_empty() {
                        "preparation-call-failed"
                    } else {
                        failure
                    }
                    .into();
                }
            }
            save(db, &t, &n, false)?;
            let settlement = super::preparation_call_budget::release_unstarted(db, id)?;
            verify_record(db, &t, &encoded(&t, &n)?)?;
            super::preparation_call_budget::verify_settlement(db, &settlement)?;
            Ok(t)
        })
    }
    /// Explicitly request cancellation of a native or historical turn. Legacy
    /// pending calls are fenced in SQL; a live legacy worker receives only a
    /// stopping request. Unknown ownership refuses terminal recovery; no signal
    /// or native worker authority is inferred. Pending calls have not
    /// contacted a provider and release only reserved rows. Running calls become
    /// stopping; the owning worker observes this and cancels its HTTP future.
    /// A proven dead/reused kernel process may be settled interrupted without
    /// refunding estimated. Unknown kernel errors refuse; no raw-PID signal.
    /// BF-16c: `reader_token` decides a terminal-turn serve (the `!t.active()`
    /// branch and the legacy terminal branch return the recorded turn with its
    /// classified answer) with the same shared reader verdict as the dialogue;
    /// a refusal rolls the transaction back — the terminal state is untouched.
    /// The producer-internal monitor settle path passes `None`: it settles a
    /// turn it produced itself and serves no classified bytes to any reader
    /// (mirrors the deliberately-uncontrolled `preparation_call::read`).
    pub fn preparation_stop<W: crate::WorkEnvironment>(
        &self,
        preparation: &str,
        id: &str,
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<PreparationTurn, E> {
        if !crate::valid_preparation_key(preparation) || !crate::valid_preparation_key(id) {
            return Err(E::Refused("preparation-stop-invalid"));
        }
        let at = environment.timestamp().map_err(E::Runtime)?;
        self.preparation_call_tx(|db, _| {
            let (mut t, n) = record(db, id)?;
            if t.preparation_id != preparation {
                return Err(E::Refused("preparation-turn-owner-mismatch"));
            }
            let Some(n) = n else {
                // BF-16c: legacy terminal rows serve their recorded answer too.
                if !t.active() {
                    let p=super::preparation_read::stored(db,&t.preparation_id)?;
                    super::preparation_dialogue::reader_verdict(
                        self, db, &p,
                        &super::preparation_read::recorded_turn_keys(db,&p)?,
                        reader_token,
                    )?;
                }
                return legacy::stop(db, t, &at);
            };
            if n.root != self.instance()? {
                return Err(E::Refused("preparation-turn-owner-mismatch"));
            }
            if !t.active() {
                // BF-16c presentation frontier: a terminal turn serves its
                // recorded answer. Decide the reader before returning it.
                let p=super::preparation_read::stored(db,&t.preparation_id)?;
                super::preparation_dialogue::reader_verdict(
                    self, db, &p,
                    &super::preparation_read::recorded_turn_keys(db,&p)?,
                    reader_token,
                )?;
                return Ok(t);
            }
            if t.supervisor_pid != 0
                && t.host
                    != crate::SupervisorIdentity::current()
                        .map_err(|e| cause("preparation-worker-host", e))?
                        .host()
            {
                return Err(E::Refused("preparation-worker-host-mismatch"));
            }
            let pending = t.status == "pending";
            let dead = if t.supervisor_pid == 0 {
                true
            } else {
                let pid = u32::try_from(t.supervisor_pid)
                    .map_err(|e| cause("preparation-worker-pid", e))?;
                match crate::observe_linux_process(pid) {
                    Ok(p) => p.process_stamp() != t.supervisor_stamp,
                    Err(e) if e.confirms_absence() => true,
                    Err(e) => return Err(cause("preparation-worker-observe", e)),
                }
            };
            let mut settlement = None;
            if pending || dead {
                t.status = "interrupted".into();
                t.ended_at = at.clone();
                if t.error.is_empty() {
                    t.error = "preparation-call-interrupted".into();
                }
                settlement = Some(super::preparation_call_budget::release_unstarted(db, id)?);
            } else {
                t.status = "stopping".into();
            }
            save(db, &t, &n, false)?;
            if let Some(settlement) = settlement {
                super::preparation_call_budget::verify_settlement(db, &settlement)?;
            }
            Ok(t)
        })
    }
}

/// Validate active history without adopting historical workers. Native envelopes
/// must bind the opened Root; legacy rows are observations only. No signal,
/// mutation, provider call, expiry heuristic or process ownership follows.
pub(super) fn active_history(
    db: &Connection,
    id: &str,
    root: &RootInstanceIdentity,
) -> Result<(), E> {
    let (t, n) = record(db, id)?;
    if !t.active() || n.is_some_and(|n| n.root != *root) {
        return Err(E::Refused("preparation-turn-owner-mismatch"));
    }
    Ok(())
}

/// Retain a private worker's typed failure behind a safe static diagnostic.
/// Consumers must not render raw provider bodies/credentials in nested causes.
/// No state change or proof of absent provider effect follows from this wrapper.
pub fn worker_error(
    code: &'static str,
    error: impl std::error::Error + Send + Sync + 'static,
) -> E {
    cause(code, error)
}

impl RootStore {
    /// Retain safe evidence for an unresolved owned child, then use the same
    /// public stop path as an operator. Finished answers are untouched. Physical
    /// Root and complete PID/stamp/host registration must match; no raw signal,
    /// new call or budget refund follows. Failed record/stop/close remains an
    /// explicit error for the owning service and manual recovery.
    pub(super) fn preparation_monitor_settle(
        &self,
        id: &str,
        r: &super::preparation_call_monitor::Registration,
        notice: super::preparation_call_monitor::Notice,
    ) -> Result<(), E> {
        let parent = self.preparation_call_tx(|db, _| {
            let (mut t, mut n) = turn(db, id)?;
            if n.root != r.root
                || self.instance()? != r.root
                || t.supervisor_pid != r.pid
                || t.supervisor_stamp != r.stamp
                || t.host != r.host
            {
                return Err(E::Refused("preparation-monitor-registration-mismatch"));
            }
            if !t.active() {
                return Ok(None);
            }
            t.error = notice.code.clone();
            n.monitor = Some(super::preparation_call_monitor::Notice {
                code: notice.code.clone(),
                io_kind: notice.io_kind.clone(),
                errno: notice.errno,
            });
            save(db, &t, &n, false)?;
            Ok(Some(t.preparation_id))
        })?;
        if let Some(parent) = parent {
            // BF-16c: producer-internal settle — no reader is served here; the
            // turn this monitor produced is settled by its own producer. The
            // explicit None is the deliberate producer exemption documented on
            // preparation_stop.
            self.preparation_stop(&parent, id, &mut crate::SystemEnvironment, None)?;
        }
        Ok(())
    }
}

#[path = "preparation_call_cli.rs"]
mod cli;
pub use cli::{PreparationWorkerRequest, PreparationCliRequest, execute_preparation_cli_gate};

#[cfg(test)]
mod level_tests {
    use super::*;
    /// Shape-only sample; inode/count values are test data, never worker custody.
    fn sample() -> Native {
        Native {version:1,prompt_provenance:None,root:RootInstanceIdentity{directory:(1,2),database:(3,4)},nonce:"fixture".into(),settings_digest:"fixture".into(),provider_source:"fixture".into(),request_level:String::new(),project:None,monitor:None,policy:SavedPolicy{timeout:0,observation:1,response:None,event:None,h1:1,h2:1,transport:"json".into()}}
    }
    #[test]
    fn levels_normalize_routing_without_inventing_a_choice(){
        assert_eq!(requested_level("" ).unwrap(),"");assert_eq!(requested_level("auto").unwrap(),"");
        for level in ["simple","standard","exigeant"]{assert_eq!(requested_level(level).unwrap(),level);}
        for level in ["Auto"," standard","other"]{assert!(requested_level(level).is_err());}
    }
    #[test]
    fn private_versions_refuse_ambiguous_or_api_explicit_level(){
        let mut n=sample();assert!(native_metadata_valid(Some(&n),"fixture"));assert!(native_metadata_valid(Some(&n),"api-local"));
        n.request_level="standard".into();assert!(!native_metadata_valid(Some(&n),"fixture"));n.version=2;assert!(native_metadata_valid(Some(&n),"fixture"));assert!(!native_metadata_valid(Some(&n),"api-local"));
        for level in ["","auto","other"]{n.request_level=level.into();assert!(!native_metadata_valid(Some(&n),"fixture"));}
        n.version=3;n.request_level="standard".into();assert!(!native_metadata_valid(Some(&n),"fixture"));
    }
    #[test]
    fn v1_encoding_omits_new_field_and_v2_retains_exact_request(){
        let mut n=sample();let value=serde_json::to_value(&n).unwrap();assert_eq!(value["version"],1);assert!(value.get("request_level").is_none());
        n.version=2;n.request_level="standard".into();let raw=serde_json::to_vec(&n).unwrap();let decoded:Native=serde_json::from_slice(&raw).unwrap();assert_eq!(decoded.request_level,"standard");assert!(native_metadata_valid(Some(&decoded),"fixture"));
    }
    /// Produce a v3 private row using the same assembly/codec as send. The SQL
    /// fixture is in memory, never a live mission, provider or identity proof.
    pub(super) fn provenance_row() -> (PreparationTurn, Native) {
        provenance_row_with_instructions("engine")
    }
    /// Construct the same owned fixture with explicit instruction bytes and
    /// the original synthetic project slice. No files or SQL are read.
    pub(super) fn provenance_row_with_instructions(instructions: &str) -> (PreparationTurn, Native) {
        provenance_row_with_sources(instructions, None, Some("profile"))
    }
    /// Create a native-row fixture using the production prompt assembler and
    /// optional plan and context bytes. The caller supplies the retained
    /// settings digest and context metadata, if any. No files or SQL are read.
    pub(super) fn provenance_row_with_sources(
        instructions: &str,
        plan: Option<&str>,
        project: Option<&str>,
    ) -> (PreparationTurn, Native) {
        let data=serde_json::json!({"documents":null,"sources":[],"adopted_brief":null,
            "method":"apex","method_sources":[],"history":[],"history_mode":"full",
            "earlier_exchanges_not_sent":0,"user_message":"fixture-user-message"});
        let (prompt,manifest)=super::super::preparation_prompt::assemble(project,instructions,plan,&data).unwrap();
        let mut n=sample();n.version=3;n.prompt_provenance=Some(manifest);
        let t=PreparationTurn{id:"turn".into(),preparation_id:"preparation".into(),provider:"api-fixture".into(),status:"pending".into(),prompt,
            target:if plan.is_some() { "plan".into() } else { String::new() },..Default::default()};
        (t,n)
    }
    #[test]
    fn replay_binds_capture_to_send_and_recovers() {
        let (turn, native) = provenance_row();
        let mut send = validated_send(br#"{"version":1,"preparation_id":"preparation","event_id":"send","expected_revision":1,"provider":"api-fixture","message":"fixture-user-message","context_mode":"full"}"#).unwrap();
        let mut capture = AdmissionCapture {
            preparation_id: turn.preparation_id,
            source_revision: 1,
            provider: turn.provider,
            provider_source: native.provider_source,
            request_level: native.request_level,
            target: turn.target,
            context_mode: send.context_mode.clone(),
            request_hash: hash(&crate::encode_model(&send).unwrap()),
            settings_digest: native.settings_digest,
            prompt: turn.prompt,
            provenance: native.prompt_provenance.unwrap(),
        };
        capture.verify_replay(&send).unwrap();
        capture.source_revision = 2;
        assert!(matches!(
            capture.verify_replay(&send),
            Err(E::Refused("blp-admission-record-invalid"))
        ));
        capture.source_revision = 1;
        capture.verify_replay(&send).unwrap();
        send.message.push(' ');
        assert!(matches!(
            capture.verify_replay(&send),
            Err(E::Refused("blp-admission-record-invalid"))
        ));
        // Even a matching request hash cannot replace the original framed message.
        capture.request_hash = hash(&crate::encode_model(&send).unwrap());
        assert!(matches!(
            capture.verify_replay(&send),
            Err(E::Refused("preparation-event-conflict"))
        ));
        send.message = "fixture-user-message".into();
        capture.request_hash = hash(&crate::encode_model(&send).unwrap());
        capture.verify_replay(&send).unwrap();
    }

    #[test]
    fn v3_requires_provenance_and_preserves_cli_level_validation() {
        let (_,mut n)=provenance_row();assert!(native_metadata_valid(Some(&n),"api-fixture"));
        n.request_level="standard".into();assert!(!native_metadata_valid(Some(&n),"api-fixture"));
        assert!(native_metadata_valid(Some(&n),"fixture"));
        n.prompt_provenance=None;assert!(!native_metadata_valid(Some(&n),"fixture"));
        let (_,n)=provenance_row();let mut wire=serde_json::to_value(n).unwrap();wire["prompt_provenance"]=serde_json::Value::Null;
        assert!(serde_json::from_value::<Native>(wire).is_err());
    }
    #[test]
    fn private_record_refuses_changed_prompt_before_worker_and_recovers() {
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE preparation_turns(id TEXT,preparation_id TEXT,status TEXT,body BLOB)").unwrap();
        let (t,n)=provenance_row();let original=encoded(&t,&n).unwrap();
        db.execute("INSERT INTO preparation_turns VALUES('turn','preparation','pending',?1)",[&original]).unwrap();
        let (read, _)=record(&db,"turn").unwrap();assert_eq!(read.prompt,t.prompt);
        let mut changed=t;changed.prompt=changed.prompt.replace("fixture-user-message","changed-user-message");
        db.execute("UPDATE preparation_turns SET body=?1",[encoded(&changed,&n).unwrap()]).unwrap();
        let error=record(&db,"turn").err().unwrap();assert!(error.to_string().contains("preparation-prompt-provenance-invalid"));
        db.execute("UPDATE preparation_turns SET body=?1",[&original]).unwrap();
        assert!(record(&db,"turn").is_ok());
        db.close().unwrap();
    }
}

#[path = "preparation_call_legacy.rs"]
mod legacy;

#[cfg(test)]
#[path = "preparation_confidentiality_tests.rs"]
mod confidentiality_tests;
