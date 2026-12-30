//! Native CLI surface for `SWARM-APEX-HAMADA-R1` (post-relay superseded
//! planning refusals, controlled deputy read/handoff, `P1-08-Hamada-R4` signed
//! revocation orders, and A4 common-window metrics).
//!
//! # Authority & isolation boundaries
//! - `list`, `read`, `handoff`, `direct-list`, `direct-events`, `direct-read`,
//!   and `direct-handoff` operate on the native planning fence (`Work` scope
//!   `(holder, generation, scope_revision, lease_until)`,
//!   `native_planning_superseded_refusals`, and schema-38
//!   `direct_planning_superseded_refusals`); they never authenticate
//!   cryptographic principal signatures or close a scope.
//! - `relay-*` and `revocation-*` operate on the dedicated per-Root relay store
//!   (`<root>/.swarm/late-decision-relay.sqlite3`), strictly separate from
//!   `state.db` (schema 38) and `EngineSettings` (v57). Read-only commands open
//!   with `SQLITE_OPEN_READ_ONLY` and never create files on an uninitialized Root.
//! - Every timestamp, window bound, mandate parameter, and pinned public key is
//!   explicitly supplied by the caller; zero hidden operator policies or default
//!   clocks exist here.

use crate::{json_bytes, write_output, Arguments, CliError};
use serde::Deserialize;
use std::{
    io::{self, Write},
    path::Path,
};
use swarm_engine::{
    build_registry_from_wire,
    late_decision_relay::{validate_metrics_window, validate_rfc3339},
    LateDecisionError, LateDecisionRelayOpenMode, LateDecisionRelayStore, PinnedPrincipalKeyWire,
    RevocationOutcome, RootStore, SignedRevocationOrderWire, SpiffePrincipalBindingWire,
    SpiffeTrustBundle, AUTH_SCHEME_LOCAL_HYBRID, AUTH_SCHEME_SPIFFE_HYBRID,
};

const REQUEST_SCHEMA_VERSION: u32 = 1;
const AUTHORITY_NATIVE_FENCE: &str = "native-planning-fence";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadSupersededRequest {
    schema_version: u32,
    claim_id: String,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffSupersededRequest {
    schema_version: u32,
    claim_id: String,
    event_id: String,
    expected_revision: i64,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadDirectSupersededRequest {
    schema_version: u32,
    event_id: String,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffDirectSupersededRequest {
    schema_version: u32,
    refusal_event_id: String,
    handoff_event_id: String,
    expected_revision: i64,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayScopeRegisterRequest {
    schema_version: u32,
    work_id: String,
    scope_id: String,
    holder_principal_id: String,
    generation: i64,
    scope_revision: i64,
    can_close: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayScopeShowRequest {
    schema_version: u32,
    work_id: String,
    scope_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayAuthorityRequest {
    schema_version: u32,
    action: String,
    work_id: String,
    scope_id: String,
    principal_id: String,
    #[serde(default)]
    granted_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevocationApplyRequest {
    schema_version: u32,
    received_at: String,
    identities: Vec<PinnedPrincipalKeyWire>,
    order: SignedRevocationOrderWire,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevocationShowRequest {
    schema_version: u32,
    order_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayMetricsRequest {
    schema_version: u32,
    window_start: String,
    window_end: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpiffeBundleRecordRequest {
    schema_version: u32,
    recorded_at: String,
    bundle: SpiffeTrustBundle,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpiffeBindingRecordRequest {
    schema_version: u32,
    bound_at: String,
    binding: SpiffePrincipalBindingWire,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpiffeBindingRevokeRequest {
    schema_version: u32,
    principal_id: String,
    revoked_at: String,
}

fn read_input<T: for<'de> Deserialize<'de>>(a: &Arguments) -> Result<T, CliError> {
    if a.input.is_empty() {
        return Err(CliError::Usage);
    }
    let raw = if a.input == "-" {
        swarm_engine::read_command_document(&mut io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    }
    .map_err(CliError::CommandInput)?;
    serde_json::from_slice(&raw).map_err(CliError::LateDecisionInput)
}

fn close_root<T>(result: Result<T, CliError>, store: RootStore) -> Result<T, CliError> {
    match (result, store.close()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(err), Ok(())) => Err(err),
        (Ok(_), Err(cleanup)) => Err(CliError::Root(Box::new(cleanup))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

fn close_relay<T>(
    result: Result<T, LateDecisionError>,
    relay: LateDecisionRelayStore,
) -> Result<T, CliError> {
    match (result, relay.close()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(err), Ok(())) => Err(CliError::LateDecision(Box::new(err))),
        (Ok(_), Err(cleanup)) => Err(CliError::LateDecision(Box::new(cleanup))),
        (Err(primary), Err(cleanup)) => Err(CliError::LateDecision(Box::new(
            LateDecisionError::Cleanup {
                primary: Box::new(primary),
                cleanup: Box::new(cleanup),
            },
        ))),
    }
}

fn check_schema(version: u32) -> Result<(), CliError> {
    if version != REQUEST_SCHEMA_VERSION {
        return Err(CliError::LateDecision(Box::new(
            LateDecisionError::InvalidInput("late-decision-request-schema-invalid"),
        )));
    }
    Ok(())
}

/// Dispatch `swarm-rust late-decision <subcommand> --root ROOT [--input FILE|-] [--json]`.
///
/// Preconditions: caller supplies a supported subcommand and rejects unrelated
/// flags (`--server`, `--output`, `--task`, non-default `--phase`).
/// Outputs: writes a single canonical JSON document to `out` and flushes it.
/// Errors: preserves typed `RootStoreError`, `LateDecisionError`, JSON/input
/// decoding errors, and secondary close/output failures without converting
/// refusals into empty successes.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() < 2
        || a.server
        || !a.output.is_empty()
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let root_err = |e| CliError::Root(Box::new(e));
    match a.pos[1].as_str() {
        "list" => {
            if a.pos.len() > 3 || !a.input.is_empty() {
                return Err(CliError::Usage);
            }
            let work_id = a.pos.get(2).map(String::as_str);
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = store
                .list_superseded_planning_refusals(work_id)
                .map_err(root_err)
                .and_then(|items| {
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "work_id": work_id,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "items": items,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "direct-list" => {
            if a.pos.len() > 3 || !a.input.is_empty() {
                return Err(CliError::Usage);
            }
            let work_id = a.pos.get(2).map(String::as_str);
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = store
                .list_direct_planning_superseded_refusals(work_id)
                .map_err(root_err)
                .and_then(|items| {
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "work_id": work_id,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "items": items,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "direct-events" => {
            if a.pos.len() != 3 || !a.input.is_empty() {
                return Err(CliError::Usage);
            }
            let event_id = a.pos[2].as_str();
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = store
                .list_direct_planning_superseded_refusal_events(event_id)
                .map_err(root_err)
                .and_then(|events| {
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "events": events,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "direct-read" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: ReadDirectSupersededRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            let mut store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = store
                .read_direct_superseded_planning_refusal(
                    &req.event_id,
                    &req.holder,
                    req.generation,
                    req.scope_revision,
                    &req.at,
                )
                .map_err(root_err)
                .and_then(|read| {
                    let evidence: serde_json::Value = serde_json::from_slice(&read.evidence_bytes)
                        .map_err(|e| {
                            CliError::LateDecision(Box::new(LateDecisionError::Encode(
                                "planning-direct-refusal-evidence-json-invalid",
                                e,
                            )))
                        })?;
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "record": read.record,
                        "artifact": read.artifact,
                        "evidence": evidence,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "direct-handoff" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: HandoffDirectSupersededRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            let mut store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let mut recorded: Option<(String, i64)> = None;
            let result = store
                .deliver_direct_superseded_refusal_handoff(
                    &req.refusal_event_id,
                    &req.handoff_event_id,
                    req.expected_revision,
                    &req.holder,
                    req.generation,
                    req.scope_revision,
                    &req.at,
                )
                .map_err(root_err)
                .and_then(|work| {
                    recorded = Some((work.id.clone(), work.revision));
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "closure_applied": false,
                        "work_id": work.id,
                        "work_revision": work.revision,
                        "refusal_event_id": req.refusal_event_id,
                        "handoff_event_id": req.handoff_event_id,
                        "work": work,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = match close_root(result, store) {
                Ok(bytes) => bytes,
                Err(primary) => {
                    return Err(match recorded {
                        Some((work, revision)) => CliError::PlanningStatePreserved {
                            primary: Box::new(primary),
                            work,
                            revision,
                            english: a.language == "en",
                        },
                        None => primary,
                    });
                }
            };
            if let Err(primary) = write_output(out, &bytes) {
                return Err(match recorded {
                    Some((work, revision)) => CliError::PlanningStatePreserved {
                        primary: Box::new(primary),
                        work,
                        revision,
                        english: a.language == "en",
                    },
                    None => primary,
                });
            }
            Ok(0)
        }
        "read" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: ReadSupersededRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            let mut store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = store
                .read_superseded_planning_refusal(
                    &req.claim_id,
                    &req.holder,
                    req.generation,
                    req.scope_revision,
                    &req.at,
                )
                .map_err(root_err)
                .and_then(|read| {
                    let evidence: serde_json::Value = serde_json::from_slice(&read.evidence_bytes)
                        .map_err(|e| {
                            CliError::LateDecision(Box::new(LateDecisionError::Encode(
                                "planning-superseded-evidence-json-invalid",
                                e,
                            )))
                        })?;
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "record": read.record,
                        "artifact": read.artifact,
                        "evidence": evidence,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "handoff" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: HandoffSupersededRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            let mut store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let mut recorded: Option<(String, i64)> = None;
            let result = store
                .deliver_superseded_refusal_handoff(
                    &req.claim_id,
                    &req.event_id,
                    req.expected_revision,
                    &req.holder,
                    req.generation,
                    req.scope_revision,
                    &req.at,
                )
                .map_err(root_err)
                .and_then(|work| {
                    recorded = Some((work.id.clone(), work.revision));
                    json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTHORITY_NATIVE_FENCE,
                        "closure_applied": false,
                        "work_id": work.id,
                        "work_revision": work.revision,
                        "claim_id": req.claim_id,
                        "event_id": req.event_id,
                        "work": work,
                    }))
                    .map_err(CliError::Output)
                });
            let bytes = match close_root(result, store) {
                Ok(bytes) => bytes,
                Err(primary) => {
                    return Err(match recorded {
                        Some((work, revision)) => CliError::PlanningStatePreserved {
                            primary: Box::new(primary),
                            work,
                            revision,
                            english: a.language == "en",
                        },
                        None => primary,
                    });
                }
            };
            if let Err(primary) = write_output(out, &bytes) {
                return Err(match recorded {
                    Some((work, revision)) => CliError::PlanningStatePreserved {
                        primary: Box::new(primary),
                        work,
                        revision,
                        english: a.language == "en",
                    },
                    None => primary,
                });
            }
            Ok(0)
        }
        "relay-scope-register" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RelayScopeRegisterRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            if !swarm_identity_contract::name(req.work_id.as_bytes())
                || !swarm_identity_contract::name(req.scope_id.as_bytes())
                || !swarm_identity_contract::name(req.holder_principal_id.as_bytes())
                || req.generation <= 0
                || req.scope_revision <= 0
            {
                return Err(CliError::LateDecision(Box::new(
                    LateDecisionError::InvalidInput("scope-registration-invalid"),
                )));
            }
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let mut relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::CreateWritable)
                    .map_err(root_err)?
                    .ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::CorruptedState(
                            "late-decision-relay-writable-missing",
                        )))
                    })?;
                let res = relay.register_scope(
                    &req.work_id,
                    &req.scope_id,
                    &req.holder_principal_id,
                    req.generation,
                    req.scope_revision,
                    req.can_close,
                );
                let mandate = close_relay(res, relay)?;
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "mandate": mandate,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "relay-scope-show" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RelayScopeShowRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            if !swarm_identity_contract::name(req.work_id.as_bytes())
                || !swarm_identity_contract::name(req.scope_id.as_bytes())
            {
                return Err(CliError::LateDecision(Box::new(
                    LateDecisionError::InvalidInput("relay-scope-query-invalid"),
                )));
            }
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = (|| {
                match store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                    .map_err(root_err)?
                {
                    None => json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": false,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "work_id": req.work_id,
                        "scope_id": req.scope_id,
                        "mandate": serde_json::Value::Null,
                        "revocation_authorities": Vec::<String>::new(),
                        "evidence_pieces": Vec::<serde_json::Value>::new(),
                    }))
                    .map_err(CliError::Output),
                    Some(relay) => {
                        let read_res = (|| {
                            let mandate = relay.scope_mandate(&req.work_id, &req.scope_id)?;
                            let authorities =
                                relay.list_revocation_authorities(&req.work_id, &req.scope_id)?;
                            let pieces =
                                relay.list_evidence_pieces_for_scope(&req.work_id, &req.scope_id)?;
                            Ok((mandate, authorities, pieces))
                        })();
                        let (mandate, authorities, pieces) = close_relay(read_res, relay)?;
                        json_bytes(&serde_json::json!({
                            "schema_version": 1,
                            "relay_initialized": true,
                            "authority": AUTH_SCHEME_LOCAL_HYBRID,
                            "work_id": req.work_id,
                            "scope_id": req.scope_id,
                            "mandate": mandate,
                            "revocation_authorities": authorities,
                            "evidence_pieces": pieces,
                        }))
                        .map_err(CliError::Output)
                    }
                }
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "relay-authority" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RelayAuthorityRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            if !swarm_identity_contract::name(req.work_id.as_bytes())
                || !swarm_identity_contract::name(req.scope_id.as_bytes())
                || !swarm_identity_contract::name(req.principal_id.as_bytes())
            {
                return Err(CliError::LateDecision(Box::new(
                    LateDecisionError::InvalidInput("revocation-authority-identity-invalid"),
                )));
            }
            let grant_at = match req.action.as_str() {
                "grant" => {
                    let at = req.granted_at.as_deref().ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::InvalidInput(
                            "revocation-grant-at-required",
                        )))
                    })?;
                    validate_rfc3339(at, "revocation-grant-at-invalid")
                        .map_err(|e| CliError::LateDecision(Box::new(e)))?;
                    Some(at.to_owned())
                }
                "revoke" => {
                    if req.granted_at.is_some() {
                        return Err(CliError::LateDecision(Box::new(
                            LateDecisionError::InvalidInput("revocation-revoke-unexpected-timestamp"),
                        )));
                    }
                    None
                }
                _ => {
                    return Err(CliError::LateDecision(Box::new(
                        LateDecisionError::InvalidInput("revocation-authority-action-invalid"),
                    )));
                }
            };
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let maybe_relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ExistingWritable)
                    .map_err(root_err)?;
                let Some(mut relay) = maybe_relay else {
                    if grant_at.is_some() {
                        return Err(CliError::LateDecision(Box::new(
                            LateDecisionError::NotFound("revocation-scope-not-found"),
                        )));
                    }
                    return json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "action": req.action,
                        "work_id": req.work_id,
                        "scope_id": req.scope_id,
                        "principal_id": req.principal_id,
                        "changed": false,
                        "revocation_authorities": Vec::<String>::new(),
                    }))
                    .map_err(CliError::Output);
                };
                let op_res = (|| {
                    let changed = if let Some(at) = grant_at.as_deref() {
                        relay.grant_revocation_authority(
                            &req.work_id,
                            &req.scope_id,
                            &req.principal_id,
                            at,
                        )?
                    } else {
                        relay.revoke_revocation_authority(
                            &req.work_id,
                            &req.scope_id,
                            &req.principal_id,
                        )?
                    };
                    let authorities =
                        relay.list_revocation_authorities(&req.work_id, &req.scope_id)?;
                    Ok((changed, authorities))
                })();
                let (changed, authorities) = close_relay(op_res, relay)?;
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "action": req.action,
                    "work_id": req.work_id,
                    "scope_id": req.scope_id,
                    "principal_id": req.principal_id,
                    "changed": changed,
                    "revocation_authorities": authorities,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "revocation-apply" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RevocationApplyRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            validate_rfc3339(&req.received_at, "revocation-received-at-invalid")
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let registry = build_registry_from_wire(&req.identities)
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let signed = req
                .order
                .to_signed()
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            // Verify signature BEFORE opening writable relay DB so invalid wire
            // payloads never create or touch an uninitialized relay store.
            let _ = signed
                .verify_identity(&registry)
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let mut relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ExistingWritable)
                    .map_err(root_err)?
                    .ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::NotFound(
                            "revocation-scope-not-found",
                        )))
                    })?;
                let op_res = relay.apply_revocation_order(&signed, &req.received_at, &registry);
                let outcome = close_relay(op_res, relay)?;
                let conflict = matches!(
                    outcome,
                    RevocationOutcome::PolicyVersionConflict { .. }
                        | RevocationOutcome::PayloadConflict { .. }
                );
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "conflict": conflict,
                    "result": outcome,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "revocation-show" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RevocationShowRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            if !swarm_identity_contract::name(req.order_id.as_bytes()) {
                return Err(CliError::LateDecision(Box::new(
                    LateDecisionError::InvalidInput("revocation-order-id-invalid"),
                )));
            }
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = (|| {
                match store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                    .map_err(root_err)?
                {
                    None => json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": false,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "order_id": req.order_id,
                        "order": serde_json::Value::Null,
                        "acknowledgements": Vec::<serde_json::Value>::new(),
                        "conflicts": Vec::<serde_json::Value>::new(),
                    }))
                    .map_err(CliError::Output),
                    Some(relay) => {
                        let read_res = (|| {
                            let order = relay.revocation_order(&req.order_id)?;
                            let acknowledgements =
                                relay.revocation_acknowledgements(&req.order_id)?;
                            let conflicts = relay.revocation_conflicts(&req.order_id)?;
                            Ok((order, acknowledgements, conflicts))
                        })();
                        let (order, acknowledgements, conflicts) = close_relay(read_res, relay)?;
                        json_bytes(&serde_json::json!({
                            "schema_version": 1,
                            "relay_initialized": true,
                            "authority": AUTH_SCHEME_LOCAL_HYBRID,
                            "order_id": req.order_id,
                            "order": order,
                            "acknowledgements": acknowledgements,
                            "conflicts": conflicts,
                        }))
                        .map_err(CliError::Output)
                    }
                }
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "relay-metrics" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: RelayMetricsRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            validate_metrics_window(&req.window_start, &req.window_end)
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = (|| {
                match store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                    .map_err(root_err)?
                {
                    None => json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": false,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "window_start": req.window_start,
                        "window_end": req.window_end,
                        "metrics": serde_json::Value::Null,
                    }))
                    .map_err(CliError::Output),
                    Some(relay) => {
                        let res =
                            relay.compute_window_metrics(&req.window_start, &req.window_end);
                        let metrics = close_relay(res, relay)?;
                        json_bytes(&serde_json::json!({
                            "schema_version": 1,
                            "relay_initialized": true,
                            "authority": AUTH_SCHEME_LOCAL_HYBRID,
                            "window_start": req.window_start,
                            "window_end": req.window_end,
                            "metrics": metrics,
                        }))
                        .map_err(CliError::Output)
                    }
                }
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "spiffe-status" => {
            if a.pos.len() != 2 || !a.input.is_empty() {
                return Err(CliError::Usage);
            }
            let store = RootStore::open(Path::new(&a.root), false).map_err(root_err)?;
            let result = (|| {
                let settings = store.settings().map_err(root_err)?;
                let policy = settings
                    .values
                    .spiffe_federation_policy()
                    .map_err(|e| CliError::Root(Box::new(swarm_engine::RootStoreError::Settings(e))))?;
                match store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                    .map_err(root_err)?
                {
                    None => json_bytes(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": false,
                        "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                        "policy": policy,
                        "bundles": Vec::<serde_json::Value>::new(),
                        "bindings": Vec::<serde_json::Value>::new(),
                    }))
                    .map_err(CliError::Output),
                    Some(relay) => {
                        let read_res = (|| {
                            let bundles = relay.list_spiffe_trust_bundles()?;
                            let bindings = relay.list_spiffe_principal_bindings()?;
                            Ok((bundles, bindings))
                        })();
                        let (bundles, bindings) = close_relay(read_res, relay)?;
                        json_bytes(&serde_json::json!({
                            "schema_version": 1,
                            "relay_initialized": true,
                            "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                            "policy": policy,
                            "bundles": bundles,
                            "bindings": bindings,
                        }))
                        .map_err(CliError::Output)
                    }
                }
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "spiffe-bundle-record" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: SpiffeBundleRecordRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            validate_rfc3339(&req.recorded_at, "spiffe-bundle-recorded-at-invalid")
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            req.bundle
                .validate()
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let settings = store.settings().map_err(root_err)?;
                let policy = settings
                    .values
                    .spiffe_federation_policy()
                    .map_err(|e| CliError::Root(Box::new(swarm_engine::RootStoreError::Settings(e))))?;
                policy
                    .enforce_federated_access(&req.bundle.trust_domain, None)
                    .map_err(|e| CliError::LateDecision(Box::new(e)))?;
                let mut relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::CreateWritable)
                    .map_err(root_err)?
                    .ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::CorruptedState(
                            "late-decision-relay-missing-after-create",
                        )))
                    })?;
                let op_res = relay.record_spiffe_trust_bundle(&req.bundle, &req.recorded_at);
                let saved = close_relay(op_res, relay)?;
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                    "bundle": saved,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "spiffe-binding-record" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: SpiffeBindingRecordRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            validate_rfc3339(&req.bound_at, "spiffe-binding-bound-at-invalid")
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let binding = req
                .binding
                .to_binding()
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let settings = store.settings().map_err(root_err)?;
                let policy = settings
                    .values
                    .spiffe_federation_policy()
                    .map_err(|e| CliError::Root(Box::new(swarm_engine::RootStoreError::Settings(e))))?;
                policy
                    .enforce_federated_access(binding.trust_domain(), None)
                    .map_err(|e| CliError::LateDecision(Box::new(e)))?;
                let mut relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::CreateWritable)
                    .map_err(root_err)?
                    .ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::CorruptedState(
                            "late-decision-relay-missing-after-create",
                        )))
                    })?;
                let op_res = relay.record_spiffe_principal_binding(&binding, &req.bound_at);
                let saved = close_relay(op_res, relay)?;
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                    "binding": saved,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        "spiffe-binding-revoke" => {
            if a.pos.len() != 2 {
                return Err(CliError::Usage);
            }
            let req: SpiffeBindingRevokeRequest = read_input(a)?;
            check_schema(req.schema_version)?;
            validate_rfc3339(&req.revoked_at, "spiffe-binding-revoked-at-invalid")
                .map_err(|e| CliError::LateDecision(Box::new(e)))?;
            let store = RootStore::open(Path::new(&a.root), true).map_err(root_err)?;
            let result = (|| {
                let mut relay = store
                    .open_late_decision_relay(LateDecisionRelayOpenMode::ExistingWritable)
                    .map_err(root_err)?
                    .ok_or_else(|| {
                        CliError::LateDecision(Box::new(LateDecisionError::NotFound(
                            "late-decision-relay-uninitialized",
                        )))
                    })?;
                let op_res =
                    relay.revoke_spiffe_principal_binding(&req.principal_id, &req.revoked_at);
                let revoked = close_relay(op_res, relay)?;
                json_bytes(&serde_json::json!({
                    "schema_version": 1,
                    "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                    "principal_id": req.principal_id,
                    "revoked": revoked,
                }))
                .map_err(CliError::Output)
            })();
            let bytes = close_root(result, store)?;
            write_output(out, &bytes)?;
            Ok(0)
        }
        _ => Err(CliError::Usage),
    }
}
