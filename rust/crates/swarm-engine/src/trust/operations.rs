//! Authenticated pure transitions. Storage owner serializes and publishes once;
//! this module cannot start a process, write a file, contact a provider or pay.
use super::{
    command::{self, Command},
    data_policy,
    digest, encoded, hash,
    json::CompactJson,
    proof,
    proof_types::*,
    state::State,
    TrustError as E,
};
use crate::biba::{check_biba, BibaAccess, Integrity};
use crate::trust_types::TrustIdentity;
use super::authentication::{Actor, Source};
pub(crate) use super::authentication::authenticated;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use time::OffsetDateTime;
/// Stable replay authority binds subject, effective level and ordered role set.
fn authority(actor: &Actor) -> Result<String, E> {
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct Authority<'a> {
        Subject: &'a str,
        Integrity: i64,
        Roles: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        EnrollmentPrincipal: Option<&'a swarm_identity_contract::Principal>,
        #[serde(skip_serializing_if = "Option::is_none")]
        NativeScope: Option<&'a crate::NativeTaskScope>,
    }
    let mut roles = actor.roles.clone();
    roles.sort();
    digest(&Authority {
        Subject: &actor.subject,
        Integrity: actor.integrity,
        Roles: roles,
        EnrollmentPrincipal: actor.enrollment_principal.as_ref(),
        NativeScope: actor.native_scope.as_ref(),
    })
}
/// Parse recorded timestamps with the already shared Go RFC3339 contract.
fn timestamp(raw: &str) -> Result<OffsetDateTime, E> {
    swarm_wire_json::go_rfc3339::parse(raw).map_err(|_| E::Invalid("date RFC3339 requise"))
}
/// Format the server-observed UTC clock; a serialization error refuses safely.
pub(super) fn stamp(now: OffsetDateTime) -> Result<String, E> {
    now.to_offset(time::UtcOffset::UTC)
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| E::Invalid("horloge non représentable"))
}
/// Recorded core strings are validated by their producer; missing values refuse
/// in each transition rather than becoming authority or a fabricated identifier.
/// Read an optional string field from a validated Trust JSON record.
/// Returns `""` when absent or non-string; callers enforcing invariants must
/// pair this with digest/schema/membership checks rather than treating `""` as valid.
pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
/// Read an optional integer field from a validated Trust JSON record.
/// Returns `0` when absent or non-integer; callers requiring a positive or
/// contractual value must validate it explicitly (`bound_action` / schema checks).
pub(crate) fn number(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(0)
}
/// Return `true` iff the authenticated identity currently carries exact role `want`.
/// Caller must obtain `a` from `authenticated(...)` on validated current state.
pub(crate) fn role(a: &TrustIdentity, want: &str) -> bool {
    a.roles.iter().any(|r| r == want)
}
/// Fixed labels are protocol invariants; serialized agent claims never select one.
fn level(value: i64) -> Result<Integrity, E> {
    match value {
        0 => Ok(Integrity::I0),
        1 => Ok(Integrity::I1),
        2 => Ok(Integrity::I2),
        3 => Ok(Integrity::I3),
        _ => Err(E::Integrity("trust-identity-level")),
    }
}
/// Gate a normal access through the shared strict monitor and current role level.
pub(crate) fn access(a: &TrustIdentity, object: i64, kind: BibaAccess) -> Result<(), E> {
    check_biba(level(a.integrity)?, level(object)?, kind).map_err(|_| E::Authorization)
}
/// Recheck the stored mandate at current clock/revision, then its delegation
/// chain when present. Shared with the PAEA agreement guard: last-use freshness
/// must also consult the mandate's current revocation/expiration state, not
/// only the revision. Root mandates keep the historical base reasons only.
/// Returns Ok("") exactly when the mandate is currently available; Ok(nonempty)
/// is a business refusal displayed as-is — an absent mandate observably yields
/// the Ok("mandat absent") refusal from `active_base`, never an error. Errors:
/// a stored timestamp outside the Go RFC3339 contract yields
/// `E::Invalid("date RFC3339 requise")` (from `active_base` or the chain
/// walk); delegation-hash errors and a stored delegation depth whose shape
/// admission would refuse (`E::Integrity("trust-delegation-shape")` via
/// `delegated_mandate_reason` → `delegation_max_depth`) also propagate typed.
/// The
/// `E::Integrity("trust-mandate-missing")` lookup after `active_base` is a
/// defensive branch only: `active` holds one shared `&State` for its whole
/// body, so the map content seen by the defensive get equals what `active_base`
/// saw — Ok("") from `active_base` already proves the mandate present, the
/// branch cannot fire, and it is not the normal path for an absent mandate. Technical errors are never
/// folded into an availability label by callers; the operator projection
/// propagates them via `?`.
pub(crate) fn active(st: &State, id: &str, now: OffsetDateTime) -> Result<String, E> {
    let base = active_base(st, id, now)?;
    if !base.is_empty() {
        return Ok(base);
    }
    let m = st
        .mandates
        .get(id)
        .ok_or(E::Integrity("trust-mandate-missing"))?;
    delegated_mandate_reason(st, m, now)
}
/// Match the exact explicit protected target, retaining historical resource alias.
pub(super) fn target<'a>(cmd: &'a Command) -> &'a str {
    if cmd.action_id.is_empty() {
        &cmd.resource
    } else {
        &cmd.action_id
    }
}
fn resource_matches(cmd: &Command, a: &Value) -> bool {
    cmd.action_id.is_empty() || cmd.resource.is_empty() || cmd.resource == text(a, "resource")
}
/// Exact historical action fingerprint; JSON field labels/order are contractual.
fn action_hash(cmd: &Command, requester: &str) -> Result<String, E> {
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct Fields<'a> {
        MandateID: &'a str,
        Requester: &'a str,
        Resource: &'a str,
        Amount: i64,
        Currency: &'a str,
        Beneficiary: &'a str,
        IdempotencyKey: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        data_context: Option<&'a data_policy::DataContext>,
    }
    let base = digest(&Fields {
        MandateID: &cmd.mandate_id,
        Requester: requester,
        Resource: &cmd.resource,
        Amount: cmd.amount_minor,
        Currency: &cmd.currency,
        Beneficiary: &cmd.beneficiary,
        IdempotencyKey: &cmd.idempotency_key,
        data_context: cmd.data_context.as_ref(),
    })?;
    if cmd.connector.is_none() {
        return Ok(base);
    }
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct Selected<'a> {
        Base: String,
        Connector: &'a Option<ConnectorSelection>,
    }
    digest(&Selected {
        Base: base,
        Connector: &cmd.connector,
    })
}
/// Hash all protected mandate terms, including revocation/version and selection.
fn mandate_hash(m: &Value) -> Result<String, E> {
    let base = unscoped_mandate_hash(m)?;
    match mandate_scope(m)? {
        None => Ok(base),
        Some(scope) => digest(&json!({"base":base,"native_scope":scope,
            "parent_mandate_id":text(m,"parent_mandate_id"),
            "parent_content_digest":text(m,"parent_content_digest")})),
    }
}
/// Decode an optional stored binding without silently dropping malformed data.
/// This pure projection authenticates nobody and never normalizes an invalid
/// stored scope into a legacy unbound mandate.
fn mandate_scope(m: &Value) -> Result<Option<crate::NativeTaskScope>, E> {
    match m.get("native_scope") {
        None => Ok(None),
        Some(value) => {
            let scope: crate::NativeTaskScope = serde_json::from_value(value.clone())?;
            scope.validate().map_err(E::Invalid)?;
            Ok(Some(scope))
        }
    }
}
/// Preserve the exact historical hash preimage when no native scope is present.
fn unscoped_mandate_hash(m: &Value) -> Result<String, E> {
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct Fields<'a> {
        ID: &'a str,
        Subject: &'a str,
        Delegator: &'a str,
        Actions: Vec<String>,
        Resource: &'a str,
        MaxAmount: i64,
        Currency: &'a str,
        Beneficiary: &'a str,
        Version: i64,
        PolicyRev: i64,
        Integrity: i64,
        StartsAt: &'a str,
        ExpiresAt: &'a str,
        RevokedAt: &'a str,
    }
    let actions: Vec<String> = serde_json::from_value(
        m.get("actions")
            .cloned()
            .ok_or(E::Integrity("trust-mandate-actions"))?,
    )?;
    let base = digest(&Fields {
        ID: text(m, "id"),
        Subject: text(m, "subject"),
        Delegator: text(m, "delegator"),
        Actions: actions,
        Resource: text(m, "resource"),
        MaxAmount: number(m, "max_amount_minor"),
        Currency: text(m, "currency"),
        Beneficiary: text(m, "beneficiary"),
        Version: number(m, "version"),
        PolicyRev: number(m, "policy_revision"),
        Integrity: number(m, "integrity"),
        StartsAt: text(m, "starts_at"),
        ExpiresAt: text(m, "expires_at"),
        RevokedAt: text(m, "revoked_at"),
    })?;
    if m.get("connector").is_none_or(Value::is_null) {
        return Ok(base);
    }
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct Selected {
        Base: String,
        Connector: ConnectorSelection,
    }
    let base = digest(&Selected {
        Base: base,
        Connector: serde_json::from_value(m["connector"].clone())?,
    })?;
    // A delegated child binds its recorded ancestry on top; a root mandate's
    // digest stays the historical base/connector form.
    if text(m, "parent_mandate_id").is_empty() && text(m, "parent_content_digest").is_empty() {
        return Ok(base);
    }
    #[derive(Serialize)]
    #[allow(non_snake_case)]
    struct ParentLayer<'a> {
        Base: &'a str,
        ParentID: &'a str,
        ParentHash: &'a str,
    }
    digest(&ParentLayer {
        Base: &base,
        ParentID: text(m, "parent_mandate_id"),
        ParentHash: text(m, "parent_content_digest"),
    })
}
/// Effective configured delegation depth; 0 disables child mandates entirely.
/// The stored shape is re-checked against the existing admission contract
/// (`State::require_supported`, same `trust-delegation-shape` code, no new
/// error family): a missing stored block falls back to the registered default
/// for compatibility, an explicit non-negative integer returns as-is — the
/// caller keeps the legitimate business refusal for 0 — and a non-integer or
/// negative stored `max_depth`, exactly the shapes configuration admission
/// refuses, propagates typed instead of silently reading as 0. Inputs: `st`,
/// the opened state. Output: `Ok(depth)` per above. Errors:
/// `E::Integrity("trust-delegation-shape")` for an absent effective
/// delegation entry or a non-integer/negative stored depth;
/// `E::Json`/registry errors from `controls()` or a malformed stored block
/// propagate — no fallback masks them. Limits: read-only coherence with
/// admission, not a whole-state re-validation; the business meaning of the
/// returned depth stays with the caller.
fn delegation_max_depth(st: &State) -> Result<i64, E> {
    let raw = st
        .controls()?
        .get("delegation")
        .cloned()
        .ok_or(E::Integrity("trust-delegation-shape"))?;
    let value: Value = serde_json::from_str(raw.raw())?;
    match value.get("max_depth").and_then(Value::as_i64) {
        Some(depth) if depth >= 0 => Ok(depth),
        _ => Err(E::Integrity("trust-delegation-shape")),
    }
}

/// A child mandate must stay strictly inside its parent: same connector,
/// resource, currency and beneficiary, a positive (or access) ceiling no higher,
/// an action subset, and a lifetime fully covered by the parent's. Historical
/// Go contract `trustDelegationNarrows`; the access connector has no amount.
fn delegation_narrows(child: &Value, parent: &Value) -> bool {
    let (Ok(child_scope), Ok(parent_scope)) = (mandate_scope(child), mandate_scope(parent)) else {return false;};
    if parent_scope.is_some() && child_scope != parent_scope { return false; }
    let child_connector = child.get("connector").cloned().unwrap_or(Value::Null);
    let parent_connector = parent.get("connector").cloned().unwrap_or(Value::Null);
    let child_connector_id = child_connector.get("id").and_then(Value::as_str).unwrap_or("");
    if child_connector != parent_connector
        || text(child, "resource") != text(parent, "resource")
        || text(child, "currency") != text(parent, "currency")
        || text(child, "beneficiary") != text(parent, "beneficiary")
        || child_connector_id != "local-access-simulation"
            && number(child, "max_amount_minor") <= 0
        || number(child, "max_amount_minor") > number(parent, "max_amount_minor")
        || child["actions"].as_array().is_some_and(|a| a.is_empty())
    {
        return false;
    }
    if !child["actions"].as_array().is_some_and(|child_actions| {
        parent["actions"].as_array().is_some_and(|parent_actions| {
            child_actions.iter().all(|c| parent_actions.iter().any(|p| p == c))
        })
    }) {
        return false;
    }
    let (Ok(start), Ok(end), Ok(parent_start), Ok(parent_end)) = (
        timestamp(text(child, "starts_at")),
        timestamp(text(child, "expires_at")),
        timestamp(text(parent, "starts_at")),
        timestamp(text(parent, "expires_at")),
    ) else {
        return false;
    };
    end > start && start >= parent_start && end <= parent_end
}

/// Mandate identity must be a present, non-disabled configured subject.
fn delegation_identity_active(st: &State, subject: &str) -> bool {
    st.identities
        .iter()
        .find(|i| i.subject == subject)
        .is_some_and(|i| !i.disabled)
}

/// Base freshness of one stored mandate without any chain walk. Business
/// refusals (absent/revoked/inactive/expired/stale revision) return Ok with the
/// historical reason text. Errors: a stored `starts_at`/`expires_at` outside
/// the Go RFC3339 contract propagates `E::Invalid("date RFC3339 requise")`
/// instead of any refusal text or availability.
fn active_base(st: &State, id: &str, now: OffsetDateTime) -> Result<String, E> {
    let Some(m) = st.mandates.get(id) else {
        return Ok("mandat absent".into());
    };
    if !text(m, "revoked_at").is_empty() {
        return Ok("mandat révoqué".into());
    }
    if now < timestamp(text(m, "starts_at"))? {
        return Ok("mandat inactif".into());
    }
    if now >= timestamp(text(m, "expires_at"))? {
        return Ok("mandat expiré".into());
    }
    if number(m, "policy_revision") != st.revision {
        return Ok("révision de configuration du mandat périmée".into());
    }
    Ok(String::new())
}

/// Walk a delegated mandate's ancestry with the historical Go refusals. Depth
/// counts links above the mandate; every ancestor stays fresh and strictly
/// narrowing, each recorded digest matches its mandate and no cycle exists.
/// Ok("") means the chain imposes no refusal; Ok(nonempty) is the business
/// refusal displayed as-is. The effective depth comes from
/// `delegation_max_depth`: 0 keeps the legitimate "délégations désactivées"
/// refusal, while a stored shape admission would refuse (non-integer or
/// negative `max_depth`) propagates typed instead of reading as 0. Errors:
/// `E::Integrity("trust-delegation-shape")` from the stored depth,
/// `E::Invalid("date RFC3339 requise")` from a stored timestamp, and
/// delegation-hash errors propagate — none folds into a business label.
fn delegated_mandate_reason(st: &State, m: &Value, now: OffsetDateTime) -> Result<String, E> {
    let parent_id = text(m, "parent_mandate_id");
    if parent_id.is_empty() {
        return Ok(if !text(m, "parent_content_digest").is_empty() {
            "référence de mandat parent invalide".into()
        } else {
            String::new()
        });
    }
    let max_depth = delegation_max_depth(st)?;
    if max_depth == 0 {
        return Ok("délégations désactivées".into());
    }
    let mut current = m.clone();
    let mut seen = std::collections::BTreeSet::new();
    let mut depth: i64 = 0;
    loop {
        let id = text(&current, "id").to_string();
        if !seen.insert(id) {
            return Ok("cycle dans la chaîne de délégation".into());
        }
        if mandate_hash(&current)? != text(&current, "content_digest") {
            return Ok("empreinte de mandat délégué altérée".into());
        }
        if !delegation_identity_active(st, text(&current, "subject")) {
            return Ok("identité de la chaîne de délégation absente ou suspendue".into());
        }
        let parent_id = text(&current, "parent_mandate_id");
        if parent_id.is_empty() {
            return Ok(String::new());
        }
        depth += 1;
        if depth > max_depth {
            return Ok("profondeur de délégation dépassée".into());
        }
        let Some(parent) = st.mandates.get(parent_id).cloned() else {
            return Ok("mandat parent absent".into());
        };
        match active_base(st, parent_id, now)? {
            r if r == "mandat révoqué" => return Ok("mandat parent révoqué".into()),
            r if r == "mandat inactif" => return Ok("mandat parent inactif".into()),
            r if r == "mandat expiré" => return Ok("mandat parent expiré".into()),
            r if r == "révision de configuration du mandat périmée" => {
                return Ok("révision de configuration du mandat parent périmée".into())
            }
            r if r.is_empty() => {}
            _ => return Ok("mandat parent invalide".into()),
        }
        if text(&current, "parent_content_digest") != text(&parent, "content_digest") {
            return Ok("empreinte du mandat parent périmée".into());
        }
        if !delegation_narrows(&current, &parent) {
            return Ok("délégation plus large que le mandat parent".into());
        }
        current = parent;
    }
}

/// Bound connector identifiers are fixed supported protocol capabilities. An
/// arbitrary provider/plugin/command/URL never becomes an executable effect.
fn connector(cmd: &Command) -> Result<&str, E> {
    let Some(c) = &cmd.connector else {
        return Ok("local-ledger-simulation");
    };
    if c.version != 1 {
        return Err(E::Invalid("version de connecteur invalide"));
    }
    match c.id.as_str() {
        "local-ledger-simulation" if c.access.is_none() => Ok(&c.id),
        "local-access-simulation"
            if c.access.as_ref().is_some_and(|a| {
                swarm_identity_contract::name(a.subject.as_bytes())
                    && swarm_identity_contract::name(a.role.as_bytes())
            }) =>
        {
            Ok(&c.id)
        }
        _ => Err(E::Invalid(
            "connecteur simulé inconnu ou paramètres invalides",
        )),
    }
}
/// Recover an exact prior response only for the same currently authenticated
/// authority. Existing history may be read even when later chain checks refuse.
fn replay(
    st: &State,
    op: &str,
    cmd: &mut Command,
    actor: &Actor,
) -> Result<Option<Vec<u8>>, E> {
    let Some(prior) = st.event_digests.get(&cmd.event_id) else {
        return Ok(None);
    };
    let current = command::fingerprint(op, cmd)?;
    if prior != &current {
        return Err(E::Conflict("event_conflict"));
    }
    if st.event_authorities.get(&cmd.event_id) != Some(&authority(actor)?) {
        return Err(E::Authorization);
    }
    let reply = st
        .event_replies
        .get(&cmd.event_id)
        .ok_or(E::Integrity("trust-reply-missing"))?;
    Ok(Some(reply.raw().as_bytes().to_vec()))
}
/// Append one official immutable audit object, linking exact original bytes,
/// effective policy and authenticated identity. No private credential is stored.
pub(crate) fn append(
    st: &mut State,
    op: &str,
    cmd: &Command,
    actor: &Actor,
    object: &str,
    content: &str,
    result: &str,
    reason: &str,
    raw: &[u8],
    now: OffsetDateTime,
    effect: Option<EffectProof>,
) -> Result<(), E> {
    let at = stamp(now)?;
    let original = hash(raw);
    let mandate = if !cmd.action_id.is_empty() {
        st.actions
            .get(&cmd.action_id)
            .map(|a| text(a, "mandate_id"))
            .unwrap_or("")
    } else {
        &cmd.mandate_id
    };
    let delegation = st
        .mandates
        .get(mandate)
        .filter(|m| text(m, "subject") == actor.subject)
        .map(|_| mandate.to_string());
    let mut context = IdentityContext {
        schema_version: 1,
        configuration_revision: st.revision,
        principal_id: actor.subject.clone(),
        principal_kind: "local".into(),
        issuer: Some("urn:swarm:local".into()),
        subject: Some(actor.subject.clone()),
        assurance: IdentityAssurance {
            method: "local_bearer".into(),
            acr: String::new(),
            provider_authenticated_at: None,
        },
        attributes: IdentityAttributes {
            role_mapping_digest: String::new(),
            roles: actor.roles.clone(),
            integrity: actor.integrity,
        },
        delegation_id: delegation,
        authenticated_at: Some(at.clone()),
        expires_at: None,
        token_digest: actor.token_hash.clone(),
        enrollment_context: actor.enrollment.clone(),
        native_scope: actor.native_scope.clone(),
    };
    if actor.native_scope.is_some() {
        context.principal_kind = "native_agent".into();
        context.issuer = Some("urn:swarm:native-owned-execution".into());
        context.assurance.method = "native_owned_execution".into();
        context.attributes.role_mapping_digest = super::digest(&json!({
            "scope":actor.native_scope,"subject":actor.subject,
            "roles":actor.roles,"integrity":actor.integrity}))?;
    }
    if let Some(principal) = &actor.enrollment_principal {
        context.principal_id=principal.id.clone();
        context.principal_kind=principal.kind.clone();
        context.issuer=Some(principal.issuer.clone());
        context.subject=Some(principal.subject.clone());
        context.assurance.method="current_personal_and_enrollment".into();
        context.expires_at=actor.expires_at.clone();
        context.attributes.role_mapping_digest=super::digest(&serde_json::json!({"principal":principal,"subject":actor.subject,"roles":actor.roles,"integrity":actor.integrity}))?;
    }
    let controls = CompactJson::new(
        std::str::from_utf8(&encoded(&st.controls()?)?)
            .map_err(|_| E::Integrity("trust-controls-encoding"))?,
    )?;
    let policy = ProofPolicyContext {
        role_separation:st.role_separation.clone(),
        schema_version: 1,
        revision: st.revision,
        policy: st.policy.clone(),
        controls,
    };
    let mut event = Evidence {
        policy_context: Some(policy),
        effect_receipt: effect,
        identity_context: Some(context),
        sequence: i64::try_from(st.evidence.len() + 1)
            .map_err(|_| E::Integrity("trust-sequence-representation"))?,
        previous_hash: st
            .evidence
            .last()
            .map(|e| e.hash.clone())
            .unwrap_or_default(),
        hash: String::new(),
        kind: op.into(),
        actor: actor.subject.clone(),
        integrity: actor.integrity,
        object_id: object.into(),
        content_digest: content.into(),
        original_digest: original.clone(),
        result: result.into(),
        reason: reason.into(),
        at,
    };
    event.hash = proof::evidence_hash(&event)?;
    st.evidence.push(event);
    st.originals.insert(original, STANDARD.encode(raw));
    Ok(())
}
/// Pure transition outcome. The owner must publish even a retained business
/// refusal, and must preserve this known outcome through release/output errors.
pub(crate) struct Transition {
    pub bytes: Vec<u8>,
    pub publication: Option<&'static str>,
}
/// Execute the historical core path under the owner's exclusive reservation.
/// Authentication, replay, proof and current policy precede any business edit.
/// Enforce the native binding before both fresh transitions and replay. Local
/// operators may prepare/approve a bound action, but cannot execute its effect
/// with a bearer. A native actor requires the exact current mandate and scope;
/// task authority never adds identity roles or bypasses the later Biba check.
pub(crate) fn native_admission(st: &State, op: &str, cmd: &Command, actor: &Actor,
    now: OffsetDateTime) -> Result<(), E> {
    let mandate_id = if matches!(op, "commit" | "reconcile") {
        st.actions.get(target(cmd)).map(|a| text(a, "mandate_id"))
    } else { Some(cmd.mandate_id.as_str()) };
    let mandate = mandate_id.and_then(|id| st.mandates.get(id));
    let binding = mandate.map(mandate_scope).transpose()?.flatten();
    if let Some(actual) = &actor.native_scope {
        // No native reader/egress classification authority is inferred from
        // integrity or task mapping. Until that separate contract is admitted,
        // a configured BLP policy refuses this new transport before any effect.
        if st.confidentiality.is_some() {
            return Err(E::Unsupported("native-trust-confidentiality-not-admitted"));
        }
        if !matches!(op, "request" | "commit" | "reconcile")
            || binding.as_ref() != Some(actual)
            || !active(st, mandate_id.unwrap_or(""), now)?.is_empty() {
            return Err(E::Authorization);
        }
    } else if binding.is_some() && matches!(op, "commit" | "reconcile") {
        return Err(E::Authorization);
    }
    Ok(())
}

/// Execute one current authenticated business transition. Native scope checks
/// precede cached replies, while legacy unbound wire preimages remain unchanged.
/// Mutation is in-memory only; the Root owner publishes and reports late errors.
pub(crate) fn execute<'a>(
    st: &mut State,
    op: &str,
    raw: &[u8],
    token: impl Into<Source<'a>>,
    now: OffsetDateTime,
) -> Result<Transition, E> {
    let mut cmd = command::decode(raw)?;
    st.require_supported()?;
    let actor = authenticated(st, token)?;
    if let Some(scope) = &cmd.native_scope {
        scope.validate().map_err(E::Invalid)?;
        if op != "mandate-create" { return Err(E::Authorization); }
    }
    native_admission(st, op, &cmd, &actor, now)?;
    let role_conflict=super::separation::conflict(st,op,&cmd,&actor)?;
    if role_conflict && st.event_replies.contains_key(&cmd.event_id){return Err(E::Authorization)}
    if let Some(bytes) = replay(st, op, &mut cmd, &actor)? {
        let value = serde_json::from_slice(&bytes)?;
        let bytes = encoded(&super::response::mediate(op, &actor, value)?)?;
        return Ok(Transition {
            bytes,
            publication: Some("replayed"),
        });
    }
    proof::verify_chain(&proof::export(st)?)?;
    // Data provenance admission precedes connector validation and mirrors the
    // Go order: replay and proof first, then the data path, then the stored
    // action's recorded context, then the connector. A denial here never
    // persists the context or any other supplied data.
    data_policy::admission(st, op, &cmd)?;
    data_policy::action_admission(st, op, target(&cmd))?;
    let connector_id = connector(&cmd)?.to_string();
    if connector_id == "local-access-simulation"
        && (cmd.amount_minor != 0
            || cmd.max_amount_minor != 0
            || !cmd.currency.is_empty()
            || !cmd.beneficiary.is_empty())
    {
        return Err(E::Invalid("paramètres monétaires interdits pour un accès"));
    }
    let at = stamp(now)?;
    let before = st.evidence.len();
    let actions_before = st.actions.len();
    let mut effect = None;
    let mut approval_missing = false;
    let value = if role_conflict {json!({"state":"denied","reason":"conflit de rôles sur cette transaction"})} else {match op {
        "direct-write" | "elevate" | "elevate-integrity" => {
            json!({"state":"denied","reason":"accès direct ou auto-élévation Biba refusé","next_action":"demander une admission autorisée"})
        }
        "mandate-create" => {
            if !role(&actor, "admin") || actor.integrity != 3 {
                json!({"state":"denied","reason":"administrateur I3 requis"})
            } else {
                if !swarm_identity_contract::name(cmd.mandate_id.as_bytes())
                    || !swarm_identity_contract::name(cmd.subject.as_bytes())
                    || !command::resource(&cmd.resource)
                    || cmd.actions.is_empty()
                    || connector_id == "local-ledger-simulation"
                        && (cmd.max_amount_minor <= 0
                            || cmd.currency.len() != 3
                            || cmd.currency.to_uppercase() != cmd.currency
                            || cmd.beneficiary.is_empty())
                {
                    return Err(E::Invalid("mandat invalide"));
                }
                if st.mandates.contains_key(&cmd.mandate_id) {
                    return Err(E::Conflict("conflict"));
                }
                let start = if cmd.starts_at.is_empty() {
                    now
                } else {
                    timestamp(&cmd.starts_at)?
                };
                let mut expiry = if !cmd.expires_at.is_empty() {
                    timestamp(&cmd.expires_at)?
                } else if st.policy.mandate_ttl_seconds == 0 {
                    timestamp("9999-01-01T00:00:00Z")?
                } else {
                    start
                        .checked_add(time::Duration::seconds(st.policy.mandate_ttl_seconds))
                        .ok_or(E::Invalid("expiration non représentable"))?
                };
                // A delegated child records its parent's identity and exact
                // current digest; an unbounded default lifetime is capped by
                // the parent's. The admission chain below re-derives every
                // narrowing and freshness property from stored state.
                let mut parent_mandate = None;
                let mut parent_absent = false;
                if !cmd.parent_mandate_id.is_empty() {
                    match st.mandates.get(&cmd.parent_mandate_id).cloned() {
                        Some(parent) => {
                            if cmd.expires_at.is_empty()
                                && expiry > timestamp(text(&parent, "expires_at"))?
                            {
                                expiry = timestamp(text(&parent, "expires_at"))?;
                            }
                            parent_mandate = Some(parent);
                        }
                        None => parent_absent = true,
                    }
                }
                if parent_absent {
                    json!({"state":"denied","reason":"mandat parent absent"})
                } else {
                    if expiry <= start {
                        return Err(E::Invalid("expiration de mandat invalide"));
                    }
                    let mut m = json!({"id":cmd.mandate_id,"subject":cmd.subject,"delegator":actor.subject,"actions":cmd.actions,"resource":cmd.resource,"max_amount_minor":cmd.max_amount_minor,"currency":cmd.currency,"beneficiary":cmd.beneficiary,"version":1,"policy_revision":st.revision,"integrity":2,"starts_at":stamp(start.replace_nanosecond(0).map_err(|_|E::Invalid("date invalide"))?)?,"expires_at":stamp(expiry.replace_nanosecond(0).map_err(|_|E::Invalid("date invalide"))?)?,"content_digest":"","original_digest":hash(raw)});
                    if let Some(scope) = &cmd.native_scope {
                        m["native_scope"] = serde_json::to_value(scope)?;
                    }
                    if let Some(parent) = parent_mandate {
                        m["parent_mandate_id"] = text(&parent, "id").into();
                        m["parent_content_digest"] = text(&parent, "content_digest").into();
                    }
                    if let Some(c) = &cmd.connector {
                        m["connector"] = serde_json::to_value(c)?;
                    }
                    m["content_digest"] = mandate_hash(&m)?.into();
                    // The recorded ancestry is re-derived before any insertion:
                    // a child wider, deeper or fresher-bound than its parent
                    // stays denied, exactly like the admission-time walk.
                    let reason = delegated_mandate_reason(st, &m, now)?;
                    if !reason.is_empty() {
                        json!({"state":"denied","reason":reason,"content_digest":text(&m, "content_digest")})
                    } else {
                        st.mandates.insert(cmd.mandate_id.clone(), m.clone());
                        m
                    }
                }
            }
        }
        "mandate-revoke" => {
            if !role(&actor, "admin") || actor.integrity != 3 {
                json!({"state":"denied","reason":"administrateur I3 requis"})
            } else if let Some(mut m) = st.mandates.get(&cmd.mandate_id).cloned() {
                if text(&m, "revoked_at").is_empty() {
                    m["revoked_at"] = at.clone().into();
                    m["version"] = number(&m, "version")
                        .checked_add(1)
                        .ok_or(E::Integrity("trust-version-representation"))?
                        .into();
                }
                m["content_digest"] = mandate_hash(&m)?.into();
                st.mandates.insert(cmd.mandate_id.clone(), m.clone());
                m
            } else {
                json!({"state":"denied","reason":"mandat absent"})
            }
        }
        "request" => {
            let mut reason = if !role(&actor, "requester") || actor.integrity < 1 {
                "demandeur authentifié requis".into()
            } else {
                active(st, &cmd.mandate_id, now)?
            };
            let content = action_hash(&cmd, &actor.subject)?;
            if reason.is_empty() {
                let m = &st.mandates[&cmd.mandate_id];
                if text(m, "subject") != actor.subject {
                    reason = "mauvais sujet".into();
                } else if text(m, "resource") != cmd.resource
                    || text(m, "currency") != cmd.currency
                    || text(m, "beneficiary") != cmd.beneficiary
                    || serde_json::to_value(&cmd.connector)?
                        != m.get("connector").cloned().unwrap_or(Value::Null)
                    || connector_id == "local-ledger-simulation"
                        && (cmd.amount_minor <= 0
                            || cmd.amount_minor > number(m, "max_amount_minor")
                            || !m["actions"]
                                .as_array()
                                .is_some_and(|v| v.iter().any(|a| a == "settle")))
                    || connector_id == "local-access-simulation"
                        && !m["actions"]
                            .as_array()
                            .is_some_and(|v| v.iter().any(|a| a == "grant-access"))
                {
                    reason = "paramètres hors mandat".into();
                } else if !swarm_identity_contract::name(cmd.idempotency_key.as_bytes()) {
                    reason = "clé d’idempotence invalide".into();
                }
            }
            if !reason.is_empty() {
                json!({"state":"denied","reason":reason})
            } else {
                if st.actions.values().any(|a| {
                    text(a, "idempotency_key") == cmd.idempotency_key
                        && text(a, "content_digest") != content
                }) {
                    if st.http_idempotency.is_some_and(|policy| {
                        policy.conflict_status == super::http_idempotency::CONFLICT_STATUS_422
                    }) {
                        return Err(E::IdempotencyConflictHttp422);
                    }
                    return Err(E::Conflict("idempotency_conflict"));
                }
                let id = format!("act-{}", &content[..20]);
                if let Some(existing) = st.actions.get(&id) {
                    existing.clone()
                } else {
                    let mut action = json!({"id":id,"mandate_id":cmd.mandate_id,"requester":actor.subject,"resource":cmd.resource,"amount_minor":cmd.amount_minor,"currency":cmd.currency,"beneficiary":cmd.beneficiary,"idempotency_key":cmd.idempotency_key,"content_digest":content,"original_digest":hash(raw),"state":"pending_approval","next_action":"approbation séparée requise","created_at":at,"updated_at":at});
                    if let Some(c) = &cmd.connector {
                        action["connector"] = serde_json::to_value(c)?;
                    }
                    if let Some(c) = &cmd.data_context {
                        action["data_context"] = serde_json::to_value(c)?;
                    }
                    st.actions.insert(id, action.clone());
                    action
                }
            }
        }
        "approve" => {
            if let Some(mut a) = st.actions.get(target(&cmd)).cloned() {
                let mut reason = if !role(&actor, "approver")
                    || access(&actor, 2, BibaAccess::Write).is_err()
                    || st.policy.require_separation && actor.subject == text(&a, "requester")
                {
                    "séparation demandeur/approbateur ou intégrité insuffisante"
                } else if !resource_matches(&cmd, &a) {
                    "ressource explicite contradictoire"
                } else if text(&a, "state") != "pending_approval" {
                    "action n’attend plus d’approbation"
                } else if cmd.content_digest != text(&a, "content_digest")
                    || cmd.mandate_id != text(&a, "mandate_id")
                    || cmd.amount_minor != number(&a, "amount_minor")
                    || cmd.currency != text(&a, "currency")
                    || cmd.beneficiary != text(&a, "beneficiary")
                    || serde_json::to_value(&cmd.connector)?
                        != a.get("connector").cloned().unwrap_or(Value::Null)
                {
                    "accord non exact"
                } else {
                    ""
                }
                .to_string();
                if reason.is_empty() {
                    reason = active(st, text(&a, "mandate_id"), now)?;
                }
                if reason.is_empty() {
                    a["approver"] = actor.subject.clone().into();
                    a["state"] = "approved".into();
                    a["reason"] = "".into();
                    a["next_action"] = "engager le connecteur simulé".into();
                    a["updated_at"] = at.clone().into();
                    st.actions.insert(text(&a, "id").into(), a.clone());
                    a
                } else {
                    json!({"state":"denied","reason":reason})
                }
            } else {
                json!({"state":"denied","reason":"action absente"})
            }
        }
        "commit" | "reconcile" => {
            if !role(&actor, "effect") || access(&actor, 2, BibaAccess::Invoke).is_err() {
                json!({"state":"denied","reason":"service d’effet I2 authentifié requis"})
            } else if let Some(a) = st.actions.get(target(&cmd)).cloned() {
                if !resource_matches(&cmd, &a) {
                    json!({"state":"denied","reason":"ressource explicite contradictoire"})
                } else if op == "commit"
                    && matches!(text(&a, "state"), "committed" | "reconciled" | "unknown")
                {
                    a
                } else {
                    match effect_transition(st, &a, &actor, &cmd, op, now)? {
                        EffectDecision::Reply(result, snapshot) => {
                            effect = snapshot;
                            result
                        }
                        EffectDecision::ApprovalMissing => {
                            approval_missing = true;
                            json!({"state":"denied","reason":"accord absent"})
                        }
                    }
                }
            } else {
                json!({"state":"denied","reason":"action absente"})
            }
        }
        "read-object" | "read-original" => {
            let a = st
                .actions
                .get(&cmd.action_id)
                .ok_or(E::Invalid("action absente"))?;
            let label = if op == "read-original" { 1 } else { 2 };
            access(&actor, label, BibaAccess::Read)?;
            let value = if op == "read-object" {
                encoded(a)?
            } else {
                let bytes = STANDARD
                    .decode(
                        st.originals
                            .get(text(a, "original_digest"))
                            .ok_or(E::Integrity("trust-original-missing"))?,
                    )
                    .map_err(|_| E::Integrity("trust-original-base64"))?;
                bytes
            };
            return Ok(Transition {
                bytes: value,
                publication: None,
            });
        }
        _ => return Err(E::Unsupported("opération Actions de confiance non portée")),
    }};
    let denied = text(&value, "state") == "denied";
    let mut value = value;
    if denied {
        value["business_mutated"] = false.into();
        value["next_action"] = "corriger le mandat, l’identité ou l’accord".into();
    }
    let object = if denied {
        if !cmd.action_id.is_empty() {
            cmd.action_id.clone()
        } else if !cmd.mandate_id.is_empty() {
            cmd.mandate_id.clone()
        } else {
            cmd.resource.clone()
        }
    } else {
        text(&value, "id").to_string()
    };
    let content = if denied {
        match op {
            "request" => action_hash(&cmd, &actor.subject)?,
            "direct-write" | "elevate" | "elevate-integrity" => digest(&cmd)?,
            "approve" | "commit" | "reconcile" => st
                .actions
                .get(target(&cmd))
                .map(|a| text(a, "content_digest").to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    } else {
        text(&value, "content_digest").into()
    };
    let result = if denied {
        "denied"
    } else if op == "mandate-create" || op == "request" {
        "admitted"
    } else if op == "mandate-revoke" {
        "revoked"
    } else {
        text(&value, "state")
    };
    let reason = if denied {
        text(&value, "reason")
    } else if op == "mandate-create" {
        "endorsement Biba I3 vers nouvel objet I2"
    } else if op == "request" {
        "nouvel objet I2; original I1 conservé avec ses octets et son digest"
    } else if op == "approve" {
        "accord exact"
    } else if op == "reconcile" {
        "effet unique confirmé par reçu stable"
    } else {
        text(&value, "reason")
    };
    let record = denied
        || matches!(op, "mandate-create" | "mandate-revoke" | "approve")
        || op == "request" && st.actions.len() > actions_before
        || effect.is_some();
    if record {
        append(
            st, op, &cmd, &actor, &object, &content, result, reason, raw, now, effect,
        )?;
    }
    let public = if approval_missing {
        super::response::approval_missing_reply()
    } else {
        super::response::mediate(op, &actor, value)?
    };
    let bytes = encoded(&public)?;
    st.event_digests
        .insert(cmd.event_id.clone(), command::fingerprint(op, &mut cmd)?);
    st.event_authorities
        .insert(cmd.event_id.clone(), authority(&actor)?);
    st.event_replies.insert(
        cmd.event_id,
        CompactJson::new(
            std::str::from_utf8(&bytes).map_err(|_| E::Integrity("trust-reply-encoding"))?,
        )?,
    );
    if st.evidence.len() < before {
        return Err(E::Integrity("trust-evidence-regressed"));
    }
    Ok(Transition {
        bytes,
        publication: Some("recorded"),
    })
}
/// Revalidate protected action content against its mandate at the effect boundary.
/// No public command can pass an alternative action or native destination here.
pub(crate) fn bound_action(st: &State, a: &Value) -> Result<(), E> {
    let stored = st.actions.get(text(a, "id")).ok_or(E::Authorization)?;
    if digest(stored)? != digest(a)? {
        return Err(E::Authorization);
    }
    let m = st
        .mandates
        .get(text(a, "mandate_id"))
        .ok_or(E::Authorization)?;
    let mut cmd: Command = swarm_wire_json::decode(b"{}")?;
    cmd.mandate_id = text(a, "mandate_id").into();
    cmd.resource = text(a, "resource").into();
    cmd.amount_minor = number(a, "amount_minor");
    cmd.currency = text(a, "currency").into();
    cmd.beneficiary = text(a, "beneficiary").into();
    cmd.idempotency_key = text(a, "idempotency_key").into();
    cmd.connector = a
        .get("connector")
        .filter(|v| !v.is_null())
        .cloned()
        .map(serde_json::from_value)
        .transpose()?;
    cmd.data_context = data_policy::stored_context(a)?;
    let id = connector(&cmd)?;
    let operation = if id == "local-access-simulation" {
        "grant-access"
    } else {
        "settle"
    };
    if !m["actions"]
        .as_array()
        .is_some_and(|v| v.iter().any(|a| a == operation))
    {
        return Err(E::Authorization);
    }
    if action_hash(&cmd, text(a, "requester"))? != text(a, "content_digest")
        || mandate_hash(m)? != text(m, "content_digest")
        || text(m, "subject") != text(a, "requester")
        || text(m, "resource") != cmd.resource
        || text(m, "currency") != cmd.currency
        || text(m, "beneficiary") != cmd.beneficiary
        || a.get("connector") != m.get("connector")
        || id == "local-ledger-simulation"
            && (cmd.amount_minor <= 0 || cmd.amount_minor > number(m, "max_amount_minor"))
    {
        return Err(E::Authorization);
    }
    Ok(())
}
/// Produce an immutable snapshot from the single matching native effect.
fn snapshot(st: &State, a: &Value) -> Result<EffectProof, E> {
    let key = text(a, "idempotency_key");
    let receipt = st
        .connector_receipts
        .get(key)
        .ok_or(E::Integrity("trust-receipt-missing"))?;
    let id = a
        .get("connector")
        .map(|c| text(c, "id"))
        .unwrap_or("local-ledger-simulation");
    let raw = if id == "local-access-simulation" {
        let entries: Vec<_> = st
            .access_ledger
            .iter()
            .filter(|e| e.idempotency_key == key)
            .collect();
        if entries.len() != 1 {
            return Err(E::Integrity("trust-native-receipt-count"));
        }
        encoded(entries[0])?
    } else {
        let entries: Vec<_> = st
            .ledger
            .iter()
            .filter(|e| e.idempotency_key == key)
            .collect();
        if entries.len() != 1 {
            return Err(E::Integrity("trust-native-receipt-count"));
        }
        encoded(entries[0])?
    };
    let intent = receipt.intent.clone();
    let result = receipt.result.clone();
    Ok(EffectProof {
        schema_version: 1,
        connector_id: id.into(),
        legacy_receipt: intent.is_none() && result.is_none(),
        intent,
        result,
        native_result: CompactJson::new(
            std::str::from_utf8(&raw).map_err(|_| E::Integrity("trust-native-encoding"))?,
        )?,
    })
}
/// Internal effect decision. ApprovalMissing retains the attributed reason in
/// the audit event while the public reply omits that reason.
enum EffectDecision {
    Reply(Value, Option<EffectProof>),
    ApprovalMissing,
}
/// Fixed SPI boundary: current authority, action, policy and approvals are read
/// again before the sole native entry. Reconciliation only reads that entry.
fn effect_transition(
    st: &mut State,
    a: &Value,
    actor: &TrustIdentity,
    cmd: &Command,
    op: &str,
    now: OffsetDateTime,
) -> Result<EffectDecision, E> {
    proof::verify_chain(&proof::export(st)?)?;
    st.require_supported()?;
    bound_action(st, a)?;
    // Fixed inner re-admission (Go trustConnectorCommit): the effect boundary
    // re-checks the stored action's data path after the hash re-derivation.
    // Reconcile is deliberately not re-admitted; recovery stays possible.
    if op != "reconcile" {
        data_policy::action_admission(st, "commit", text(a, "id"))?;
    }
    if !role(actor, "effect") || access(actor, 2, BibaAccess::Invoke).is_err() {
        return Err(E::Authorization);
    }
    let key = text(a, "idempotency_key");
    let mut action = a.clone();
    let at = stamp(now)?;
    if op == "reconcile" {
        let Some(receipt) = st.connector_receipts.get(key) else {
            return Ok(EffectDecision::Reply(
                json!({"state":"denied","reason":"reçu connecteur absent ou incompatible"}),
                None,
            ));
        };
        if receipt.action_id != text(a, "id") || receipt.content_digest != text(a, "content_digest")
        {
            return Ok(EffectDecision::Reply(
                json!({"state":"denied","reason":"reçu connecteur absent ou incompatible"}),
                None,
            ));
        }
        let proof = snapshot(st, a)?;
        let native: Value = serde_json::from_str(proof.native_result.raw())?;
        if text(&native, "action_id") != text(a, "id")
            || text(&native, "content_digest") != text(a, "content_digest")
            || text(&native, "resource") != text(a, "resource")
            || text(&native, "idempotency_key") != key
            || native.get("simulation") != Some(&Value::Bool(true))
            || proof.connector_id == "local-access-simulation"
                && native.get("access") != a["connector"].get("access")
            || proof.connector_id == "local-ledger-simulation"
                && (number(&native, "amount_minor") != number(a, "amount_minor")
                    || text(&native, "currency") != text(a, "currency")
                    || text(&native, "beneficiary") != text(a, "beneficiary"))
        {
            return Ok(EffectDecision::Reply(
                json!({"state":"denied","reason":"reçu connecteur absent ou incompatible"}),
                None,
            ));
        }
        if let Some(result) = &proof.result {
            let native_hash = if proof.connector_id == "local-ledger-simulation" {
                digest(&serde_json::from_value::<LedgerEntry>(native.clone())?)?
            } else {
                digest(&serde_json::from_value::<AccessEntry>(native.clone())?)?
            };
            if result.result_digest != native_hash {
                return Err(E::Integrity("trust-native-result-altered"));
            }
        }
        if text(a, "state") != "unknown" {
            return Ok(EffectDecision::Reply(a.clone(), None));
        }
        let ready = timestamp(text(a, "updated_at"))?
            .checked_add(time::Duration::seconds(st.policy.unknown_reconcile_seconds))
            .ok_or(E::Integrity("trust-reconcile-time-representation"))?;
        if now < ready {
            return Ok(EffectDecision::Reply(
                json!({"state":"denied","reason":"délai de réconciliation non écoulé"}),
                None,
            ));
        }
        action["state"] = "reconciled".into();
        action["reason"] = "".into();
        action["next_action"] = "consulter ou exporter les preuves".into();
        action["updated_at"] = at.clone().into();
        if let Some(result) = st
            .connector_receipts
            .get_mut(key)
            .and_then(|r| r.result.as_mut())
        {
            result.state = "reconciled".into();
            result.reconciliation_required = false;
            result.diagnostic_code.clear();
            result.observed_at = at;
        }
        st.actions.insert(text(a, "id").into(), action.clone());
        return Ok(EffectDecision::Reply(action, Some(snapshot(st, a)?)));
    }
    let reason = active(st, text(a, "mandate_id"), now)?;
    if !reason.is_empty() {
        return Ok(EffectDecision::Reply(json!({"state":"denied","reason":reason}), None));
    }
    if text(a, "state") != "approved" {
        return Ok(EffectDecision::ApprovalMissing);
    }
    if st.connector_receipts.contains_key(key) {
        return Err(E::Conflict("idempotency_conflict"));
    }
    let approvals: Vec<String> = st
        .evidence
        .iter()
        .filter(|e| {
            e.kind == "approve"
                && e.object_id == text(a, "id")
                && e.content_digest == text(a, "content_digest")
                && e.actor == text(a, "approver")
                && e.result == "approved"
        })
        .map(|e| e.hash.clone())
        .collect();
    if approvals.is_empty()
        || text(a, "approver").is_empty()
        || st.policy.require_separation && text(a, "approver") == text(a, "requester")
    {
        return Err(E::Authorization);
    }
    let connector_id = a
        .get("connector")
        .map(|c| text(c, "id"))
        .unwrap_or("local-ledger-simulation");
    #[derive(Serialize)]
    struct Parameters<'a> {
        amount_minor: i64,
        currency: &'a str,
        beneficiary: &'a str,
    }
    let parameters = if connector_id == "local-access-simulation" {
        encoded(&serde_json::from_value::<AccessParameters>(
            a["connector"]["access"].clone(),
        )?)?
    } else {
        encoded(&Parameters {
            amount_minor: number(a, "amount_minor"),
            currency: text(a, "currency"),
            beneficiary: text(a, "beneficiary"),
        })?
    };
    let m = &st.mandates[text(a, "mandate_id")];
    let intent = EffectIntent {
        schema_version: 1,
        intent_id: format!("intent-{}", text(a, "content_digest")),
        action_digest: text(a, "content_digest").into(),
        mandate_digest: text(m, "content_digest").into(),
        approval_digests: approvals,
        connector_id: connector_id.into(),
        connector_version: 1,
        resource: text(a, "resource").into(),
        canonical_parameters: CompactJson::new(
            std::str::from_utf8(&parameters)
                .map_err(|_| E::Integrity("trust-parameters-encoding"))?,
        )?,
        idempotency_key: key.into(),
        deadline: text(m, "expires_at").into(),
    };
    let result_digest = if connector_id == "local-access-simulation" {
        let entry = AccessEntry {
            sequence: i64::try_from(st.access_ledger.len() + 1)
                .map_err(|_| E::Integrity("trust-sequence-representation"))?,
            action_id: text(a, "id").into(),
            content_digest: text(a, "content_digest").into(),
            idempotency_key: key.into(),
            resource: text(a, "resource").into(),
            access: serde_json::from_value(a["connector"]["access"].clone())?,
            committed_at: at.clone(),
            simulation: true,
        };
        let hash = digest(&entry)?;
        st.access_ledger.push(entry);
        hash
    } else {
        let entry = LedgerEntry {
            sequence: i64::try_from(st.ledger.len() + 1)
                .map_err(|_| E::Integrity("trust-sequence-representation"))?,
            action_id: text(a, "id").into(),
            content_digest: text(a, "content_digest").into(),
            idempotency_key: key.into(),
            amount_minor: number(a, "amount_minor"),
            currency: text(a, "currency").into(),
            beneficiary: text(a, "beneficiary").into(),
            resource: text(a, "resource").into(),
            committed_at: at.clone(),
            simulation: true,
        };
        let hash = digest(&entry)?;
        st.ledger.push(entry);
        hash
    };
    let state = if cmd.lose_response {
        "unknown"
    } else {
        "committed"
    };
    let result = EffectResult {
        schema_version: 1,
        intent_id: intent.intent_id.clone(),
        connector_receipt: format!("receipt-{}", digest(&intent)?),
        state: state.into(),
        committed_at: at.clone(),
        observed_at: at.clone(),
        result_digest,
        reconciliation_required: cmd.lose_response,
        diagnostic_code: if cmd.lose_response {
            "response_lost".into()
        } else {
            String::new()
        },
    };
    st.connector_receipts.insert(
        key.into(),
        Receipt {
            intent: Some(intent),
            result: Some(result),
            content_digest: text(a, "content_digest").into(),
            action_id: text(a, "id").into(),
            state: "committed".into(),
        },
    );
    action["state"] = state.into();
    action["reason"] = if cmd.lose_response {
        "réponse du connecteur perdue après engagement"
    } else {
        ""
    }
    .into();
    action["next_action"] = if cmd.lose_response {
        "réconcilier avant toute nouvelle tentative"
    } else {
        "consulter ou exporter les preuves"
    }
    .into();
    action["updated_at"] = at.into();
    st.actions.insert(text(a, "id").into(), action.clone());
    Ok(EffectDecision::Reply(action, Some(snapshot(st, a)?)))
}

/// Verified read-only snapshot of an eligible Trust action ready to be sent
/// across the loopback IETF HTTPAPI -09 effect bridge.
///
/// Produced only after the engine's full preflight checks succeed under a
/// shared read-only Trust reservation; confers no write lock or effect grant
/// by itself (the subsequent `commit` or `reconcile` repeats authoritative
/// checks under the exclusive Trust lock).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustBridgePreflight {
    pub action_id: String,
    pub idempotency_key: String,
    pub content_digest: String,
    pub resource: String,
    pub amount_minor: i64,
    pub currency: String,
    pub beneficiary: String,
    /// Effective persisted loopback egress policy observed under the same
    /// read-only Trust reservation (`None` when not yet configured on legacy roots).
    pub http_egress: Option<super::http_egress::HttpEgressPolicy>,
}

/// Read-only authoritative engine preflight for post-Gap-2 recovery on an
/// `approved` action whose local Trust `commit` failed after remote TCP IO.
///
/// Carries the validated action bindings alongside `mandate_unavailable_reason`:
/// `None` when the bound mandate (including its full delegation chain) is still
/// active, or `Some(reason)` when the mandate became unavailable (for example
/// revoked or expired) during Gap 2. Never authorizes a second `POST /effects`
/// or bypasses a revoked mandate: callers may only execute read-only remote
/// receipt observation (`GET /receipts/{key}`) and may attempt local `commit`
/// only when `mandate_unavailable_reason` is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustPostRemoteRecoveryPreflight {
    pub action: TrustBridgePreflight,
    pub mandate_unavailable_reason: Option<String>,
}

/// Typed pre-socket business/policy refusal produced by [`preflight_effect_bridge`].
/// Never embeds credentials, raw payloads, or localized UI guesswork.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustBridgePreflightRefusal {
    /// Caller token does not authenticate a current, non-disabled `effect`
    /// identity with Biba `I2` invoke clearance or violates native scope/approval rules.
    EffectAuthorizationDenied,
    /// `event_id` is already recorded in `event_replies`; reusing it would
    /// conflict or replay a historical reply instead of persisting the new effect.
    EventAlreadyUsed,
    /// Target `action_id` does not exist in Trust state.
    ActionNotFound,
    /// Action state is not `approved` (for `commit`) or `unknown` (for `reconcile`).
    ActionStateInvalid { expected: &'static str },
    /// Bound mandate is no longer active according to the engine's `active()` predicate.
    MandateUnavailable { reason: String },
    /// Enabled `role_separation` policy forbids `effect` for this actor on this action.
    RoleSeparationConflict,
    /// Data provenance policy (`data_policy::action_admission`) refused `commit`.
    DataPolicyDenied,
    /// A connector receipt already exists for `idempotency_key` before `commit`.
    IdempotencyConflict,
    /// `reconcile` requires an existing matching connector receipt in Trust state.
    ConnectorReceiptMissing,
    /// `unknown_reconcile_seconds` cooldown has not yet elapsed since `updated_at`.
    ReconcileNotReady,
    /// Persisted `http_egress` policy is disabled (or absent in policy-required mode).
    EgressDisabled,
    /// Target loopback port is not explicitly admitted by `http_egress.allowed_loopback_ports`.
    EgressPortDenied,
}

impl TrustBridgePreflightRefusal {
    /// Stable safe diagnostic code for each pre-socket business refusal.
    /// Contains no credentials, raw action payload, or localized UI text.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EffectAuthorizationDenied => "trust-authorization-refused",
            Self::EventAlreadyUsed => "trust-bridge-event-already-used",
            Self::ActionNotFound => "trust-bridge-action-not-found",
            Self::ActionStateInvalid { .. } => "trust-bridge-action-state-invalid",
            Self::MandateUnavailable { .. } => "trust-bridge-mandate-unavailable",
            Self::RoleSeparationConflict => "trust-bridge-role-separation-conflict",
            Self::DataPolicyDenied => "trust-bridge-data-policy-denied",
            Self::IdempotencyConflict => "trust-bridge-idempotency-conflict",
            Self::ConnectorReceiptMissing => "trust-bridge-connector-receipt-missing",
            Self::ReconcileNotReady => "trust-bridge-reconcile-not-ready",
            Self::EgressDisabled => "trust-bridge-egress-disabled",
            Self::EgressPortDenied => "trust-bridge-egress-port-denied",
        }
    }
}

/// Read-only authoritative engine preflight for `TrustLoopbackEffectBridge`.
///
/// Mirrors the exact admission checks of `execute()` + `effect_transition()`
/// for `"commit"` and `"reconcile"` without mutating state:
/// proof chain, supported policy, actor authentication, `effect` role + Biba
/// `I2` invoke, `native_admission`, unused `event_id`, `bound_action`,
/// `separation::conflict`, `data_policy::action_admission` (for `commit`),
/// engine `active(mandate)` freshness (for `commit`), approval/separation
/// invariants (for `commit`), and connector receipt + `unknown_reconcile_seconds`
/// cooldown (for `reconcile`).
///
/// Errors: returns `Err(TrustError)` only for technical/integrity/unsupported
/// state failures (never folded into a business refusal or empty success).
pub(crate) fn preflight_effect_bridge<'a>(
    st: &State,
    op: &str,
    action_id: &str,
    event_id: &str,
    token: impl Into<Source<'a>>,
    now: OffsetDateTime,
    peer_port: Option<u16>,
    require_configured_egress: bool,
) -> Result<Result<TrustBridgePreflight, TrustBridgePreflightRefusal>, E> {
    if !matches!(op, "commit" | "reconcile") {
        return Err(E::Unsupported("opération Actions de confiance non portée"));
    }
    st.require_supported()?;
    proof::verify_chain(&proof::export(st)?)?;
    let actor = match authenticated(st, token) {
        Ok(actor) => actor,
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    };
    let synthetic_raw = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "event_id": event_id,
        "action_id": action_id,
    }))?;
    let cmd = command::decode(&synthetic_raw)?;
    match native_admission(st, op, &cmd, &actor, now) {
        Ok(()) => {}
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    }
    if !role(&actor, "effect") || access(&actor, 2, BibaAccess::Invoke).is_err() {
        return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
    }
    if st.event_digests.contains_key(event_id) || st.event_replies.contains_key(event_id) {
        return Ok(Err(TrustBridgePreflightRefusal::EventAlreadyUsed));
    }
    let Some(a) = st.actions.get(action_id) else {
        return Ok(Err(TrustBridgePreflightRefusal::ActionNotFound));
    };
    bound_action(st, a)?;
    match super::separation::conflict(st, op, &cmd, &actor) {
        Ok(true) => return Ok(Err(TrustBridgePreflightRefusal::RoleSeparationConflict)),
        Ok(false) => {}
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    }
    let connector_id = a
        .get("connector")
        .map(|c| text(c, "id"))
        .unwrap_or("local-ledger-simulation");
    if connector_id != "local-ledger-simulation" {
        return Err(E::Unsupported("trust-bridge-connector-unsupported"));
    }
    match &st.http_egress {
        Some(egress) => {
            if !egress.enabled {
                return Ok(Err(TrustBridgePreflightRefusal::EgressDisabled));
            }
            if let Some(port) = peer_port {
                if !egress.admits_loopback_port(port) {
                    return Ok(Err(TrustBridgePreflightRefusal::EgressPortDenied));
                }
            }
        }
        None if require_configured_egress => {
            return Ok(Err(TrustBridgePreflightRefusal::EgressDisabled));
        }
        None => {}
    }
    let key = a
        .get("idempotency_key")
        .and_then(Value::as_str)
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Integrity("trust-action-idempotency-key"))?;
    let content_digest = a
        .get("content_digest")
        .and_then(Value::as_str)
        .filter(|v| swarm_identity_contract::digest(v.as_bytes()))
        .ok_or(E::Integrity("trust-action-content-digest"))?;
    let resource = a
        .get("resource")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-resource"))?;
    let amount_minor = a
        .get("amount_minor")
        .and_then(Value::as_i64)
        .ok_or(E::Integrity("trust-action-amount-minor"))?;
    let currency = a
        .get("currency")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-currency"))?;
    let beneficiary = a
        .get("beneficiary")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-beneficiary"))?;

    if op == "commit" {
        match data_policy::action_admission(st, "commit", action_id) {
            Ok(()) => {}
            Err(E::Data(_) | E::Authorization) => {
                return Ok(Err(TrustBridgePreflightRefusal::DataPolicyDenied));
            }
            Err(other) => return Err(other),
        }
        if text(a, "state") != "approved" {
            return Ok(Err(TrustBridgePreflightRefusal::ActionStateInvalid {
                expected: "approved",
            }));
        }
        let reason = active(st, text(a, "mandate_id"), now)?;
        if !reason.is_empty() {
            return Ok(Err(TrustBridgePreflightRefusal::MandateUnavailable {
                reason,
            }));
        }
        if st.connector_receipts.contains_key(key) {
            return Ok(Err(TrustBridgePreflightRefusal::IdempotencyConflict));
        }
        let approvals_exist = st.evidence.iter().any(|e| {
            e.kind == "approve"
                && e.object_id == text(a, "id")
                && e.content_digest == content_digest
                && e.actor == text(a, "approver")
                && e.result == "approved"
        });
        if !approvals_exist
            || text(a, "approver").is_empty()
            || (st.policy.require_separation && text(a, "approver") == text(a, "requester"))
        {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
    } else {
        if text(a, "state") != "unknown" {
            return Ok(Err(TrustBridgePreflightRefusal::ActionStateInvalid {
                expected: "unknown",
            }));
        }
        let Some(receipt) = st.connector_receipts.get(key) else {
            return Ok(Err(TrustBridgePreflightRefusal::ConnectorReceiptMissing));
        };
        if receipt.action_id != action_id || receipt.content_digest != content_digest {
            return Ok(Err(TrustBridgePreflightRefusal::ConnectorReceiptMissing));
        }
        let ready = timestamp(text(a, "updated_at"))?
            .checked_add(time::Duration::seconds(st.policy.unknown_reconcile_seconds))
            .ok_or(E::Integrity("trust-reconcile-time-representation"))?;
        if now < ready {
            return Ok(Err(TrustBridgePreflightRefusal::ReconcileNotReady));
        }
    }

    Ok(Ok(TrustBridgePreflight {
        action_id: action_id.to_owned(),
        idempotency_key: key.to_owned(),
        content_digest: content_digest.to_owned(),
        resource: resource.to_owned(),
        amount_minor,
        currency: currency.to_owned(),
        beneficiary: beneficiary.to_owned(),
        http_egress: st.http_egress.clone(),
    }))
}

/// Read-only authoritative engine preflight for post-Gap-2 recovery on an
/// `approved` action after a post-TCP Trust sync failure.
///
/// Mirrors the exact admission checks of `preflight_effect_bridge("commit")`
/// (proof chain, supported policy, actor authentication, `effect` role + Biba
/// `I2` invoke, `native_admission`, unused `event_id`, `bound_action`,
/// `separation::conflict`, `local-ledger-simulation` connector, persisted
/// `http_egress` enablement and loopback `peer_port` allowlist under
/// `require_configured_egress`, `state == "approved"`, absence of prior
/// connector receipt, approval/separation invariants) WITHOUT failing
/// pre-socket on a mandate revoked during Gap 2: instead,
/// `mandate_unavailable_reason` reports `Some(reason)` so the bridge can
/// observe read-only `GET /receipts/{key}` without ever calling `POST /effects`
/// or local `commit`. When the mandate is still active (`None`),
/// `data_policy::action_admission` is also enforced pre-socket.
///
/// Inputs: `peer_port` identifies the target loopback port checked against
/// `st.http_egress.allowed_loopback_ports`; when `require_configured_egress` is
/// true, an absent `st.http_egress` fails closed with `EgressDisabled`.
pub(crate) fn preflight_post_remote_recovery<'a>(
    st: &State,
    action_id: &str,
    event_id: &str,
    token: impl Into<Source<'a>>,
    now: OffsetDateTime,
    peer_port: Option<u16>,
    require_configured_egress: bool,
) -> Result<Result<TrustPostRemoteRecoveryPreflight, TrustBridgePreflightRefusal>, E> {
    st.require_supported()?;
    proof::verify_chain(&proof::export(st)?)?;
    let actor = match authenticated(st, token) {
        Ok(actor) => actor,
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    };
    let synthetic_raw = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "event_id": event_id,
        "action_id": action_id,
    }))?;
    let cmd = command::decode(&synthetic_raw)?;
    match native_admission(st, "commit", &cmd, &actor, now) {
        Ok(()) => {}
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    }
    if !role(&actor, "effect") || access(&actor, 2, BibaAccess::Invoke).is_err() {
        return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
    }
    if st.event_digests.contains_key(event_id) || st.event_replies.contains_key(event_id) {
        return Ok(Err(TrustBridgePreflightRefusal::EventAlreadyUsed));
    }
    let Some(a) = st.actions.get(action_id) else {
        return Ok(Err(TrustBridgePreflightRefusal::ActionNotFound));
    };
    bound_action(st, a)?;
    match super::separation::conflict(st, "commit", &cmd, &actor) {
        Ok(true) => return Ok(Err(TrustBridgePreflightRefusal::RoleSeparationConflict)),
        Ok(false) => {}
        Err(E::Authorization) => {
            return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
        }
        Err(other) => return Err(other),
    }
    let connector_id = a
        .get("connector")
        .map(|c| text(c, "id"))
        .unwrap_or("local-ledger-simulation");
    if connector_id != "local-ledger-simulation" {
        return Err(E::Unsupported("trust-bridge-connector-unsupported"));
    }
    match &st.http_egress {
        Some(egress) => {
            if !egress.enabled {
                return Ok(Err(TrustBridgePreflightRefusal::EgressDisabled));
            }
            if let Some(port) = peer_port {
                if !egress.admits_loopback_port(port) {
                    return Ok(Err(TrustBridgePreflightRefusal::EgressPortDenied));
                }
            }
        }
        None if require_configured_egress => {
            return Ok(Err(TrustBridgePreflightRefusal::EgressDisabled));
        }
        None => {}
    }
    let key = a
        .get("idempotency_key")
        .and_then(Value::as_str)
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Integrity("trust-action-idempotency-key"))?;
    let content_digest = a
        .get("content_digest")
        .and_then(Value::as_str)
        .filter(|v| swarm_identity_contract::digest(v.as_bytes()))
        .ok_or(E::Integrity("trust-action-content-digest"))?;
    let resource = a
        .get("resource")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-resource"))?;
    let amount_minor = a
        .get("amount_minor")
        .and_then(Value::as_i64)
        .ok_or(E::Integrity("trust-action-amount-minor"))?;
    let currency = a
        .get("currency")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-currency"))?;
    let beneficiary = a
        .get("beneficiary")
        .and_then(Value::as_str)
        .ok_or(E::Integrity("trust-action-beneficiary"))?;
    if text(a, "state") != "approved" {
        return Ok(Err(TrustBridgePreflightRefusal::ActionStateInvalid {
            expected: "approved",
        }));
    }
    if st.connector_receipts.contains_key(key) {
        return Ok(Err(TrustBridgePreflightRefusal::IdempotencyConflict));
    }
    let approvals_exist = st.evidence.iter().any(|e| {
        e.kind == "approve"
            && e.object_id == text(a, "id")
            && e.content_digest == content_digest
            && e.actor == text(a, "approver")
            && e.result == "approved"
    });
    if !approvals_exist
        || text(a, "approver").is_empty()
        || (st.policy.require_separation && text(a, "approver") == text(a, "requester"))
    {
        return Ok(Err(TrustBridgePreflightRefusal::EffectAuthorizationDenied));
    }
    let reason = active(st, text(a, "mandate_id"), now)?;
    let mandate_unavailable_reason = if reason.is_empty() {
        match data_policy::action_admission(st, "commit", action_id) {
            Ok(()) => None,
            Err(E::Data(_) | E::Authorization) => {
                return Ok(Err(TrustBridgePreflightRefusal::DataPolicyDenied));
            }
            Err(other) => return Err(other),
        }
    } else {
        Some(reason)
    };
    Ok(Ok(TrustPostRemoteRecoveryPreflight {
        action: TrustBridgePreflight {
            action_id: action_id.to_owned(),
            idempotency_key: key.to_owned(),
            content_digest: content_digest.to_owned(),
            resource: resource.to_owned(),
            amount_minor,
            currency: currency.to_owned(),
            beneficiary: beneficiary.to_owned(),
            http_egress: st.http_egress.clone(),
        },
        mandate_unavailable_reason,
    }))
}

/// Historical root-digest pin: the canonical encoding of a root mandate (no
/// connector, no ancestry layer) must never drift, because recorded children
/// bind their parent's recorded digest bytes.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Drive real Trust transitions with a fixed clock and isolated state.
    /// A valid control writes one simulated receipt. At mandate expiry or
    /// after a configuration-only revision change, the same approved action
    /// must be denied without a ledger entry, receipt or action mutation.
    #[test]
    fn t406_last_use_refuses_expired_and_stale_mandates() {
        let now = timestamp("2026-01-01T00:00:00Z").unwrap();
        let expiry = timestamp("2026-01-01T00:01:00Z").unwrap();
        let before_expiry = expiry - time::Duration::nanoseconds(1);
        let config = |event_id, expected_revision| serde_json::to_vec(&json!({
            "schema_version":1, "event_id":event_id, "expected_revision":expected_revision,
            "reason":"Fixed clock and current revision fixture",
            "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,
                      "evidence_retention_days":365,"require_separation":true},
            "identities":[
                {"subject":"requester","token":"fixture-requester-token","integrity":1,"roles":["requester"]},
                {"subject":"approver","token":"fixture-approver-token","integrity":2,"roles":["approver"]},
                {"subject":"admin","token":"fixture-admin-token","integrity":3,"roles":["admin","effect"]}
            ]
        })).unwrap();
        let call = |state: &mut State, op: &str, event: &str, token: &str, at, mut terms: Value| {
            terms["schema_version"] = 1.into();
            terms["event_id"] = event.into();
            let transition = execute(state, op, &serde_json::to_vec(&terms).unwrap(), token, at)
                .unwrap_or_else(|error| panic!("{op} {event}: {error:?}"));
            serde_json::from_slice::<Value>(&transition.bytes).unwrap()
        };
        let mut state = State::initial();
        super::super::config::change(&mut state, &config("initial-config", 0), false, now, "fixture").unwrap();
        call(&mut state, "mandate-create", "mandate", "fixture-admin-token", now, json!({
            "mandate_id":"mandate","subject":"requester","actions":["settle"],"resource":"invoice/t406",
            "max_amount_minor":10,"currency":"EUR","beneficiary":"fixture-supplier",
            "expires_at":"2026-01-01T00:01:00Z"
        }));
        let action = call(&mut state, "request", "request", "fixture-requester-token", now, json!({
            "mandate_id":"mandate","resource":"invoice/t406","amount_minor":10,"currency":"EUR",
            "beneficiary":"fixture-supplier","idempotency_key":"t406-once"
        }));
        let approved = call(&mut state, "approve", "approve", "fixture-approver-token", now, json!({
            "action_id":action["id"],"mandate_id":"mandate","content_digest":action["content_digest"],
            "resource":"invoice/t406","amount_minor":10,"currency":"EUR","beneficiary":"fixture-supplier"
        }));
        assert_eq!(approved["state"], "approved");
        let commit = |state: &mut State, at| call(state, "commit", "commit", "fixture-admin-token", at,
                                                  json!({"action_id":action["id"]}));
        let mut control = state.clone();
        assert_eq!(commit(&mut control, before_expiry)["state"], "committed");
        assert_eq!(control.ledger.len(), 1);
        assert_eq!(control.connector_receipts.len(), 1);
        for at in [expiry, expiry + time::Duration::nanoseconds(1)] {
            let mut expired = state.clone();
            let denial = commit(&mut expired, at);
            assert_eq!(denial["state"], "denied");
            assert_eq!(denial["reason"], "mandat expiré");
            assert!(expired.ledger.is_empty() && expired.connector_receipts.is_empty());
            assert_eq!(expired.actions, state.actions);
        }
        let mut stale = state.clone();
        super::super::config::change(&mut stale, &config("revised-config", 1), false, now, "fixture").unwrap();
        assert_eq!(stale.revision, 2);
        assert_eq!(stale.mandates, state.mandates);
        let denial = commit(&mut stale, before_expiry);
        assert_eq!(denial["state"], "denied");
        assert_eq!(denial["reason"], "révision de configuration du mandat périmée");
        assert!(stale.ledger.is_empty() && stale.connector_receipts.is_empty());
        assert_eq!(stale.actions, state.actions);
        println!("T406_LAST_USE valid=1 expired=2 stale_revision=1 refused_effects=0");
    }

    /// Check legacy unscoped hashing, native coordinates and ancestry binding
    /// on in-memory mandate terms, then reject a malformed null scope. Assertion
    /// failure panics; no identity, persisted mandate or native effect is proved.
    #[test]
    fn native_mandate_hash_binds_scope_and_ancestry_without_changing_legacy() {
        let original=json!({"actions":["settle"]});
        assert_eq!(mandate_hash(&original).unwrap(),unscoped_mandate_hash(&original).unwrap());
        let mut bound=original.clone();
        bound["native_scope"]=json!({"root_digest":"a".repeat(64),"work_id":"work",
            "task_id":"task","attempt_id":"attempt","agent_id":"agent"});
        let baseline=mandate_hash(&bound).unwrap();
        assert_ne!(baseline,mandate_hash(&original).unwrap());
        for key in ["root_digest","work_id","task_id","attempt_id","agent_id"] {
            let mut changed=bound.clone();
            changed["native_scope"][key]=if key=="root_digest" {"b".repeat(64)} else {"changed".into()}.into();
            assert_ne!(baseline,mandate_hash(&changed).unwrap());
        }
        for key in ["parent_mandate_id","parent_content_digest"] {
            let mut changed=bound.clone(); changed[key]="changed".into();
            assert_ne!(baseline,mandate_hash(&changed).unwrap());
        }
        bound["native_scope"]=Value::Null;
        assert!(mandate_hash(&bound).is_err());
    }

    /// Exercise unbound and same-scope controls, then reject removal or task
    /// scope switching under a bound parent. Only in-memory terms are compared;
    /// a mismatch panics, and no delegation is issued or authenticated.
    #[test]
    fn native_delegation_cannot_remove_or_switch_scope() {
        let mut parent=json!({"actions":["settle"],"resource":"invoice/a","currency":"EUR",
            "beneficiary":"supplier","max_amount_minor":10,"starts_at":"2026-01-01T00:00:00Z",
            "expires_at":"2027-01-01T00:00:00Z"});
        assert!(delegation_narrows(&parent,&parent));
        let unbound=parent.clone();
        parent["native_scope"]=json!({"root_digest":"a".repeat(64),"work_id":"work",
            "task_id":"task","attempt_id":"attempt","agent_id":"agent"});
        assert!(delegation_narrows(&parent,&unbound));
        assert!(delegation_narrows(&parent,&parent));
        assert!(!delegation_narrows(&unbound,&parent));
        let mut switched=parent.clone(); switched["native_scope"]["task_id"]="other".into();
        assert!(!delegation_narrows(&switched,&parent));
    }

    #[test]
    fn root_mandate_digest_matches_legacy_preimage() {
        let m = json!({
            "id": "legacy-root", "subject": "alice", "delegator": "admin",
            "actions": ["settle"], "resource": "invoice/acme",
            "max_amount_minor": 1000, "currency": "EUR", "beneficiary": "ACME",
            "version": 1, "policy_revision": 1, "integrity": 2,
            "starts_at": "2026-10-14T12:00:00Z", "expires_at": "2026-10-14T13:00:00Z",
            "revoked_at": ""
        });
        assert_eq!(
            mandate_hash(&m).unwrap(),
            "17749c31acf37938ebabe43b794adf5726fbc565905e6c0eb059afdae9ab5ad3"
        );
    }
}
