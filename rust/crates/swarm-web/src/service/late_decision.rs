//! Protected native HTTP endpoints for `SWARM-APEX-HAMADA-R1` (post-relay
//! superseded planning refusals, controlled deputy read/handoff, `P1-08-Hamada-R4`
//! signed revocation orders, and A4 common-window metrics).
//!
//! # Security & isolation boundaries
//! - Every route runs behind the shared Host/session/Origin/CSRF (or authority
//!   assertion) gate, `check_binding` (owned Root descriptor), and
//!   `check_command_input_size`.
//! - `GET /api/v1/late-decision/superseded` returns metadata only (zero evidence
//!   bytes disclosed without a live planning-fence read via `POST .../read`).
//! - `GET` routes touching the relay store open it strictly read-only
//!   (`SQLITE_OPEN_READ_ONLY`) and return `relay_initialized: false` without
//!   creating files on disk when absent.
//! - `POST /api/v1/late-decision/revocation/apply` validates the wire structure
//!   and mandatory hybrid `Ed25519 + ML-DSA-65` signature BEFORE opening the
//!   writable relay store (refusing single-algorithm `Ed25519`-only and
//!   `ML-DSA-65`-only keys or signatures with `400 Bad Request` and zero side
//!   effects), returns `200 OK` on `Applied` or `Duplicate`, and returns
//!   `409 Conflict` with the full structured `RevocationOutcome` JSON payload
//!   on `PolicyVersionConflict` or `PayloadConflict`.
//! - All timestamps, window bounds, keys, and fences are caller-supplied; no
//!   implicit clock, default window, or hidden operator policy exists here.

use super::{close, root, HttpServiceError as E, NativeHttpService, RouteBody};
use http::{Method, Request, StatusCode};
use serde::Deserialize;
use swarm_engine::{
    build_registry_from_wire, LateDecisionError, LateDecisionRelayOpenMode, LateDecisionRelayStore,
    PinnedPrincipalKeyWire, RevocationOutcome, RootStore, RootStoreError,
    SignedRevocationOrderWire, AUTH_SCHEME_LOCAL_HYBRID, AUTH_SCHEME_SPIFFE_HYBRID,
};

const REQUEST_SCHEMA_VERSION: u32 = 1;
const AUTHORITY_NATIVE_FENCE: &str = "native-planning-fence";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadSupersededBody {
    schema_version: u32,
    claim_id: String,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffSupersededBody {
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
struct ReadDirectSupersededBody {
    schema_version: u32,
    event_id: String,
    holder: String,
    generation: i64,
    scope_revision: i64,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffDirectSupersededBody {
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
struct RevocationApplyBody {
    schema_version: u32,
    received_at: String,
    identities: Vec<PinnedPrincipalKeyWire>,
    order: SignedRevocationOrderWire,
}

/// Advertised route capabilities for `/api/v1/native-capabilities`.
/// Fixed static vocabulary; grants no permission or runtime authority.
pub(super) fn capabilities() -> [&'static str; 12] {
    [
        "superseded-list",
        "superseded-read",
        "superseded-handoff",
        "direct-list",
        "direct-events",
        "direct-read",
        "direct-handoff",
        "scope-show",
        "metrics-show",
        "revocation-show",
        "revocation-apply",
        "spiffe-status",
    ]
}

/// Map typed caller refusals from `late-decision-*` `RootStore` operations to
/// exact 4xx HTTP statuses while keeping storage, corruption, path/binding, and
/// cleanup errors at 500 Internal Server Error.
pub(super) fn root_status(operation: &str, cause: &RootStoreError) -> Option<StatusCode> {
    if !operation.starts_with("late-decision-") {
        return None;
    }
    if matches!(
        cause,
        RootStoreError::Cleanup { .. }
            | RootStoreError::Storage(_)
            | RootStoreError::Sql(_)
            | RootStoreError::Runtime(_)
            | RootStoreError::Encode(_)
            | RootStoreError::WorkRecorded { .. }
            | RootStoreError::Published { .. }
    ) {
        return Some(StatusCode::INTERNAL_SERVER_ERROR);
    }
    match cause.code() {
        "planning-claim-invalid"
        | "planning-direct-refusal-event-invalid"
        | "planning-work-invalid"
        | "planning-superseded-reader-invalid"
        | "planning-superseded-handoff-invalid"
        | "planning-superseded-handoff-event-invalid"
        | "planning-superseded-clock-invalid"
        | "planning-request-invalid"
        | "planning-scope-invalid"
        | "planning-holder-invalid"
        | "planning-generation-invalid"
        | "planning-revision-invalid" => Some(StatusCode::BAD_REQUEST),
        "planning-superseded-refusal-not-found"
        | "planning-direct-refusal-not-found"
        | "planning-scope-not-found"
        | "work-missing"
        | "unknown_work" => Some(StatusCode::NOT_FOUND),
        "stale_lease"
        | "revision_conflict"
        | "event_conflict"
        | "planning-decision-stopped"
        | "planning-not-enabled"
        | "planning-mission-paused"
        | "mission_archived" => Some(StatusCode::CONFLICT),
        "planning-superseded-mission" => {
            let is_business_pause_or_archive = matches!(
                cause,
                RootStoreError::Launch(inner)
                    if std::error::Error::source(inner.as_ref())
                        .and_then(|s| s.downcast_ref::<swarm_engine::MissionSupervisionError>())
                        .is_some_and(|m| matches!(
                            m,
                            swarm_engine::MissionSupervisionError::Refused(
                                "planning-mission-paused" | "mission_archived"
                            )
                        ))
            );
            if is_business_pause_or_archive {
                Some(StatusCode::CONFLICT)
            } else {
                Some(StatusCode::INTERNAL_SERVER_ERROR)
            }
        }
        _ => None,
    }
}

/// Map [`LateDecisionError`] variants to exact HTTP status codes.
/// Storage, schema, corruption, post-effect commit uncertainty, and cleanup
/// wrappers ALWAYS remain 500 Internal Server Error.
pub(super) fn relay_status(error: &LateDecisionError) -> StatusCode {
    match error {
        LateDecisionError::InvalidInput(_)
        | LateDecisionError::Timestamp(_, _)
        | LateDecisionError::Signature(_)
        | LateDecisionError::Spiffe(_) => StatusCode::BAD_REQUEST,
        LateDecisionError::UnauthorizedReader(_) | LateDecisionError::UnauthorizedRevocation(_) => {
            StatusCode::FORBIDDEN
        }
        LateDecisionError::NotFound(_) => StatusCode::NOT_FOUND,
        LateDecisionError::InvalidTransition(_) | LateDecisionError::InvalidReceipt(_) => {
            StatusCode::CONFLICT
        }
        LateDecisionError::PlanningFenceRefused(inner) => match inner.code() {
            "stale_lease" | "revision_conflict" | "planning-decision-stopped" => {
                StatusCode::CONFLICT
            }
            "planning-scope-not-found" => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_REQUEST,
        },
        LateDecisionError::Encode(_, _)
        | LateDecisionError::CorruptedState(_)
        | LateDecisionError::SchemaVersion { .. }
        | LateDecisionError::RecipientFailed(_)
        | LateDecisionError::CommitAfterRecipientEffect { .. }
        | LateDecisionError::HandoverWitnessFailed(_)
        | LateDecisionError::Sql(_)
        | LateDecisionError::Cleanup { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn require_get_or_head(request: &Request<Vec<u8>>) -> Result<(), E> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(E::Method("GET, HEAD"));
    }
    if !request.body().is_empty() {
        return Err(E::Refused("late-decision-read-body-invalid"));
    }
    Ok(())
}

fn require_post_no_query(request: &Request<Vec<u8>>) -> Result<(), E> {
    if request.method() != Method::POST {
        return Err(E::Method("POST"));
    }
    if request.uri().query().is_some_and(|q| !q.is_empty()) {
        return Err(E::Refused("late-decision-query-invalid"));
    }
    swarm_engine::check_command_input_size(request.body()).map_err(E::Input)
}

fn check_schema(version: u32) -> Result<(), E> {
    if version != REQUEST_SCHEMA_VERSION {
        return Err(E::LateDecision(Box::new(LateDecisionError::InvalidInput(
            "late-decision-request-schema-invalid",
        ))));
    }
    Ok(())
}

fn parse_optional_work_query(raw: Option<&str>) -> Result<Option<String>, E> {
    let mut work = None;
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "work" if work.is_none() && !value.is_empty() => work = Some(value.into_owned()),
            _ => return Err(E::Refused("late-decision-query-invalid")),
        }
    }
    if let Some(ref w) = work {
        if !swarm_identity_contract::name(w.as_bytes()) {
            return Err(E::Refused("late-decision-query-invalid"));
        }
    }
    Ok(work)
}

fn parse_scope_query(raw: Option<&str>) -> Result<(String, String), E> {
    let (mut work, mut scope) = (None, None);
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "work" if work.is_none() && !value.is_empty() => work = Some(value.into_owned()),
            "scope" if scope.is_none() && !value.is_empty() => scope = Some(value.into_owned()),
            _ => return Err(E::Refused("late-decision-query-invalid")),
        }
    }
    let work = work
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Refused("late-decision-query-invalid"))?;
    let scope = scope
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Refused("late-decision-query-invalid"))?;
    Ok((work, scope))
}

fn parse_order_id_query(raw: Option<&str>) -> Result<String, E> {
    let mut order_id = None;
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "order_id" if order_id.is_none() && !value.is_empty() => {
                order_id = Some(value.into_owned())
            }
            _ => return Err(E::Refused("late-decision-query-invalid")),
        }
    }
    order_id
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Refused("late-decision-query-invalid"))
}

fn parse_event_id_query(raw: Option<&str>) -> Result<String, E> {
    let mut event_id = None;
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "event_id" if event_id.is_none() && !value.is_empty() => {
                event_id = Some(value.into_owned())
            }
            _ => return Err(E::Refused("late-decision-query-invalid")),
        }
    }
    event_id
        .filter(|v| swarm_identity_contract::name(v.as_bytes()))
        .ok_or(E::Refused("late-decision-query-invalid"))
}

fn parse_metrics_query(raw: Option<&str>) -> Result<(String, String), E> {
    let (mut start_raw, mut end_raw) = (None, None);
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "window_start" if start_raw.is_none() && !value.is_empty() => {
                start_raw = Some(value.into_owned())
            }
            "window_end" if end_raw.is_none() && !value.is_empty() => {
                end_raw = Some(value.into_owned())
            }
            _ => return Err(E::Refused("late-decision-query-invalid")),
        }
    }
    let window_start = start_raw.ok_or(E::Refused("late-decision-query-invalid"))?;
    let window_end = end_raw.ok_or(E::Refused("late-decision-query-invalid"))?;
    let start = swarm_wire_json::go_rfc3339::parse(&window_start).map_err(|e| {
        E::LateDecision(Box::new(LateDecisionError::Timestamp(
            "metrics-window-start-invalid",
            e,
        )))
    })?;
    let end = swarm_wire_json::go_rfc3339::parse(&window_end).map_err(|e| {
        E::LateDecision(Box::new(LateDecisionError::Timestamp(
            "metrics-window-end-invalid",
            e,
        )))
    })?;
    if start >= end {
        return Err(E::LateDecision(Box::new(LateDecisionError::InvalidInput(
            "metrics-window-inverted",
        ))));
    }
    Ok((window_start, window_end))
}

fn close_relay<T>(
    result: Result<T, LateDecisionError>,
    relay: LateDecisionRelayStore,
) -> Result<T, E> {
    match (result, relay.close()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(err), Ok(())) => Err(E::LateDecision(Box::new(err))),
        (Ok(_), Err(cleanup)) => Err(E::LateDecision(Box::new(cleanup))),
        (Err(primary), Err(cleanup)) => Err(E::LateDecision(Box::new(LateDecisionError::Cleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }))),
    }
}

impl NativeHttpService {
    /// Dispatch the 12 protected `/api/v1/late-decision/*` routes.
    pub(super) fn late_decision(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        match request.uri().path() {
            "/api/v1/late-decision/superseded" => self.late_decision_superseded_list(request),
            "/api/v1/late-decision/superseded/read" => self.late_decision_superseded_read(request),
            "/api/v1/late-decision/superseded/handoff" => {
                self.late_decision_superseded_handoff(request)
            }
            "/api/v1/late-decision/direct" => self.late_decision_direct_list(request),
            "/api/v1/late-decision/direct/events" => self.late_decision_direct_events(request),
            "/api/v1/late-decision/direct/read" => self.late_decision_direct_read(request),
            "/api/v1/late-decision/direct/handoff" => self.late_decision_direct_handoff(request),
            "/api/v1/late-decision/scope" => self.late_decision_scope_show(request),
            "/api/v1/late-decision/metrics" => self.late_decision_metrics(request),
            "/api/v1/late-decision/revocation" => self.late_decision_revocation_show(request),
            "/api/v1/late-decision/revocation/apply" => {
                self.late_decision_revocation_apply(request)
            }
            "/api/v1/late-decision/spiffe/status" => self.late_decision_spiffe_status(request),
            _ => Err(E::Refused("web-route-unported")),
        }
    }

    /// `GET/HEAD /api/v1/late-decision/direct[?work=ID]` — metadata only for
    /// schema-38 post-relay direct `planning.decide` refusals; never reads disk.
    fn late_decision_direct_list(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let work_id = parse_optional_work_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let items = store
                .list_direct_planning_superseded_refusals(work_id.as_deref())
                .map_err(|e| root("late-decision-direct-list", e))?;
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "work_id": work_id,
                "authority": AUTHORITY_NATIVE_FENCE,
                "items": items,
            }))
            .map(RouteBody::plain)
            .map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// `GET/HEAD /api/v1/late-decision/direct/events?event_id=ID` — append-only
    /// audit trail (`recorded`, `replay_refused`, `payload_conflict`).
    fn late_decision_direct_events(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let event_id = parse_event_id_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let events = store
                .list_direct_planning_superseded_refusal_events(&event_id)
                .map_err(|e| root("late-decision-direct-events", e))?;
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "event_id": event_id,
                "authority": AUTHORITY_NATIVE_FENCE,
                "events": events,
            }))
            .map(RouteBody::plain)
            .map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// `POST /api/v1/late-decision/direct/read` — controlled read of one direct
    /// post-relay refusal artifact for the verified active scope holder only.
    fn late_decision_direct_read(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_post_no_query(request)?;
        let body: ReadDirectSupersededBody =
            serde_json::from_slice(request.body()).map_err(E::Json)?;
        check_schema(body.schema_version)?;
        let mut store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let read = store
                .read_direct_superseded_planning_refusal(
                    &body.event_id,
                    &body.holder,
                    body.generation,
                    body.scope_revision,
                    &body.at,
                )
                .map_err(|e| root("late-decision-direct-read", e))?;
            let evidence: serde_json::Value =
                serde_json::from_slice(&read.evidence_bytes).map_err(|e| {
                    E::LateDecision(Box::new(LateDecisionError::Encode(
                        "planning-direct-refusal-evidence-json-invalid",
                        e,
                    )))
                })?;
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "authority": AUTHORITY_NATIVE_FENCE,
                "record": read.record,
                "artifact": read.artifact,
                "evidence": evidence,
            }))
            .map(RouteBody::plain)
            .map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// `POST /api/v1/late-decision/direct/handoff` — idempotent non-closing
    /// deputy inbox handoff of a verified direct post-relay refusal artifact.
    fn late_decision_direct_handoff(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_post_no_query(request)?;
        let body: HandoffDirectSupersededBody =
            serde_json::from_slice(request.body()).map_err(E::Json)?;
        check_schema(body.schema_version)?;
        let mut store = RootStore::open(&self.root, true).map_err(|e| root("open", e))?;
        let mut recorded: Option<(String, i64)> = None;
        let result = (|| {
            self.check_binding(&store)?;
            let work = store
                .deliver_direct_superseded_refusal_handoff(
                    &body.refusal_event_id,
                    &body.handoff_event_id,
                    body.expected_revision,
                    &body.holder,
                    body.generation,
                    body.scope_revision,
                    &body.at,
                )
                .map_err(|e| root("late-decision-direct-handoff", e))?;
            recorded = Some((work.id.clone(), work.revision));
            let bytes = serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "authority": AUTHORITY_NATIVE_FENCE,
                "closure_applied": false,
                "work_id": work.id,
                "work_revision": work.revision,
                "refusal_event_id": body.refusal_event_id,
                "handoff_event_id": body.handoff_event_id,
                "work": work,
            }))
            .map_err(E::ResponseJson)?;
            let mut route_body = RouteBody::plain(bytes);
            route_body.recorded_work = recorded.clone();
            Ok(route_body)
        })();
        match (close(result, store.close()), recorded) {
            (Err(primary), Some((work, revision))) => Err(E::Recorded {
                primary: Box::new(primary),
                work,
                revision,
            }),
            (other, _) => other,
        }
    }

    /// `GET/HEAD /api/v1/late-decision/superseded[?work=ID]` — metadata only,
    /// never reads or discloses refusal evidence bytes.
    fn late_decision_superseded_list(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let work_id = parse_optional_work_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let items = store
                .list_superseded_planning_refusals(work_id.as_deref())
                .map_err(|e| root("late-decision-superseded-list", e))?;
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "work_id": work_id,
                "authority": AUTHORITY_NATIVE_FENCE,
                "items": items,
            }))
            .map(RouteBody::plain)
            .map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// `POST /api/v1/late-decision/superseded/read` — controlled read of one
    /// superseded refusal artifact for the live active scope holder only.
    fn late_decision_superseded_read(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_post_no_query(request)?;
        let body: ReadSupersededBody = serde_json::from_slice(request.body()).map_err(E::Json)?;
        check_schema(body.schema_version)?;
        let mut store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let read = store
                .read_superseded_planning_refusal(
                    &body.claim_id,
                    &body.holder,
                    body.generation,
                    body.scope_revision,
                    &body.at,
                )
                .map_err(|e| root("late-decision-superseded-read", e))?;
            let evidence: serde_json::Value =
                serde_json::from_slice(&read.evidence_bytes).map_err(|e| {
                    E::LateDecision(Box::new(LateDecisionError::Encode(
                        "planning-superseded-evidence-json-invalid",
                        e,
                    )))
                })?;
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "authority": AUTHORITY_NATIVE_FENCE,
                "record": read.record,
                "artifact": read.artifact,
                "evidence": evidence,
            }))
            .map(RouteBody::plain)
            .map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// `POST /api/v1/late-decision/superseded/handoff` — idempotent non-closing
    /// deputy inbox handoff of a verified superseded refusal artifact.
    fn late_decision_superseded_handoff(
        &self,
        request: &Request<Vec<u8>>,
    ) -> Result<RouteBody, E> {
        require_post_no_query(request)?;
        let body: HandoffSupersededBody =
            serde_json::from_slice(request.body()).map_err(E::Json)?;
        check_schema(body.schema_version)?;
        let mut store = RootStore::open(&self.root, true).map_err(|e| root("open", e))?;
        let mut recorded: Option<(String, i64)> = None;
        let result = (|| {
            self.check_binding(&store)?;
            let work = store
                .deliver_superseded_refusal_handoff(
                    &body.claim_id,
                    &body.event_id,
                    body.expected_revision,
                    &body.holder,
                    body.generation,
                    body.scope_revision,
                    &body.at,
                )
                .map_err(|e| root("late-decision-superseded-handoff", e))?;
            recorded = Some((work.id.clone(), work.revision));
            let bytes = serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "authority": AUTHORITY_NATIVE_FENCE,
                "closure_applied": false,
                "work_id": work.id,
                "work_revision": work.revision,
                "claim_id": body.claim_id,
                "event_id": body.event_id,
                "work": work,
            }))
            .map_err(E::ResponseJson)?;
            let mut route_body = RouteBody::plain(bytes);
            route_body.recorded_work = recorded.clone();
            Ok(route_body)
        })();
        match (close(result, store.close()), recorded) {
            (Err(primary), Some((work, revision))) => Err(E::Recorded {
                primary: Box::new(primary),
                work,
                revision,
            }),
            (result, _) => result,
        }
    }

    /// `GET/HEAD /api/v1/late-decision/scope?work=W&scope=S` — read-only relay
    /// scope mandate, revocation authorities, and preserved evidence pieces.
    fn late_decision_scope_show(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let (work_id, scope_id) = parse_scope_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            match store
                .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                .map_err(|e| root("late-decision-relay-open", e))?
            {
                None => serde_json::to_vec(&serde_json::json!({
                    "schema_version": 1,
                    "relay_initialized": false,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "work_id": work_id,
                    "scope_id": scope_id,
                    "mandate": serde_json::Value::Null,
                    "revocation_authorities": Vec::<String>::new(),
                    "evidence_pieces": Vec::<serde_json::Value>::new(),
                }))
                .map(RouteBody::plain)
                .map_err(E::ResponseJson),
                Some(relay) => {
                    let read_res = (|| {
                        let mandate = relay.scope_mandate(&work_id, &scope_id)?;
                        let authorities = relay.list_revocation_authorities(&work_id, &scope_id)?;
                        let pieces = relay.list_evidence_pieces_for_scope(&work_id, &scope_id)?;
                        Ok((mandate, authorities, pieces))
                    })();
                    let (mandate, authorities, pieces) = close_relay(read_res, relay)?;
                    serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": true,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "work_id": work_id,
                        "scope_id": scope_id,
                        "mandate": mandate,
                        "revocation_authorities": authorities,
                        "evidence_pieces": pieces,
                    }))
                    .map(RouteBody::plain)
                    .map_err(E::ResponseJson)
                }
            }
        })();
        close(result, store.close())
    }

    /// `GET/HEAD /api/v1/late-decision/metrics?window_start=...&window_end=...`
    /// — A4 common-window metrics (returns `relay_initialized: false, metrics: null`
    /// when uninitialized, never fabricating a zero stale ratio).
    fn late_decision_metrics(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let (window_start, window_end) = parse_metrics_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            match store
                .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                .map_err(|e| root("late-decision-relay-open", e))?
            {
                None => serde_json::to_vec(&serde_json::json!({
                    "schema_version": 1,
                    "relay_initialized": false,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "window_start": window_start,
                    "window_end": window_end,
                    "metrics": serde_json::Value::Null,
                }))
                .map(RouteBody::plain)
                .map_err(E::ResponseJson),
                Some(relay) => {
                    let res = relay.compute_window_metrics(&window_start, &window_end);
                    let metrics = close_relay(res, relay)?;
                    serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": true,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "window_start": window_start,
                        "window_end": window_end,
                        "metrics": metrics,
                    }))
                    .map(RouteBody::plain)
                    .map_err(E::ResponseJson)
                }
            }
        })();
        close(result, store.close())
    }

    /// `GET/HEAD /api/v1/late-decision/revocation?order_id=ID` — read-only
    /// inspection of an R4 revocation order, its initial + duplicate
    /// acknowledgements, and any persisted conflicts.
    fn late_decision_revocation_show(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        let order_id = parse_order_id_query(request.uri().query())?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            match store
                .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                .map_err(|e| root("late-decision-relay-open", e))?
            {
                None => serde_json::to_vec(&serde_json::json!({
                    "schema_version": 1,
                    "relay_initialized": false,
                    "authority": AUTH_SCHEME_LOCAL_HYBRID,
                    "order_id": order_id,
                    "order": serde_json::Value::Null,
                    "acknowledgements": Vec::<serde_json::Value>::new(),
                    "conflicts": Vec::<serde_json::Value>::new(),
                }))
                .map(RouteBody::plain)
                .map_err(E::ResponseJson),
                Some(relay) => {
                    let read_res = (|| {
                        let order = relay.revocation_order(&order_id)?;
                        let acknowledgements = relay.revocation_acknowledgements(&order_id)?;
                        let conflicts = relay.revocation_conflicts(&order_id)?;
                        Ok((order, acknowledgements, conflicts))
                    })();
                    let (order, acknowledgements, conflicts) = close_relay(read_res, relay)?;
                    serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": true,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "order_id": order_id,
                        "order": order,
                        "acknowledgements": acknowledgements,
                        "conflicts": conflicts,
                    }))
                    .map(RouteBody::plain)
                    .map_err(E::ResponseJson)
                }
            }
        })();
        close(result, store.close())
    }

    /// `POST /api/v1/late-decision/revocation/apply` — apply a signed R4
    /// revocation order under pinned local mandatory hybrid
    /// `Ed25519 + ML-DSA-65` keys.
    ///
    /// Returns `200 OK` on `Applied` or `Duplicate`, and `409 Conflict` with
    /// the complete structured JSON conflict document on `PolicyVersionConflict`
    /// or `PayloadConflict`. Any relay/root close failure overrides 200/409
    /// with `500 Internal Server Error` preserving both causes.
    fn late_decision_revocation_apply(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_post_no_query(request)?;
        let body: RevocationApplyBody = serde_json::from_slice(request.body()).map_err(E::Json)?;
        check_schema(body.schema_version)?;
        swarm_wire_json::go_rfc3339::parse(&body.received_at).map_err(|e| {
            E::LateDecision(Box::new(LateDecisionError::Timestamp(
                "revocation-received-at-invalid",
                e,
            )))
        })?;
        let registry = build_registry_from_wire(&body.identities)
            .map_err(|e| E::LateDecision(Box::new(e)))?;
        let signed = body
            .order
            .to_signed()
            .map_err(|e| E::LateDecision(Box::new(e)))?;
        // Verify signature before opening writable store so invalid wire inputs
        // never create or touch an uninitialized relay store.
        let _ = signed
            .verify_identity(&registry)
            .map_err(|e| E::LateDecision(Box::new(e)))?;
        let store = RootStore::open(&self.root, true).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let mut relay = store
                .open_late_decision_relay(LateDecisionRelayOpenMode::ExistingWritable)
                .map_err(|e| root("late-decision-relay-open", e))?
                .ok_or_else(|| {
                    E::LateDecision(Box::new(LateDecisionError::NotFound(
                        "revocation-scope-not-found",
                    )))
                })?;
            let op_res = relay.apply_revocation_order(&signed, &body.received_at, &registry);
            let outcome = close_relay(op_res, relay)?;
            match &outcome {
                RevocationOutcome::PolicyVersionConflict { .. } => {
                    let code = "revocation-policy-version-conflict";
                    let doc = serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "error": code,
                        "failure": { "code": code },
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "conflict": true,
                        "result": outcome,
                    }))
                    .map_err(E::ResponseJson)?;
                    Err(E::ConflictDocument { code, body: doc })
                }
                RevocationOutcome::PayloadConflict { .. } => {
                    let code = "revocation-payload-conflict";
                    let doc = serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "error": code,
                        "failure": { "code": code },
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "conflict": true,
                        "result": outcome,
                    }))
                    .map_err(E::ResponseJson)?;
                    Err(E::ConflictDocument { code, body: doc })
                }
                RevocationOutcome::Applied { .. } | RevocationOutcome::Duplicate { .. } => {
                    serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "authority": AUTH_SCHEME_LOCAL_HYBRID,
                        "conflict": false,
                        "result": outcome,
                    }))
                    .map(RouteBody::plain)
                    .map_err(E::ResponseJson)
                }
            }
        })();
        close(result, store.close())
    }

    /// `GET/HEAD /api/v1/late-decision/spiffe/status` — strictly read-only
    /// inspection of the persisted `EngineSettings` v57 SPIFFE federation
    /// policy, recorded trust bundles, and injective principal bindings. Never
    /// creates files when the relay store is uninitialized.
    fn late_decision_spiffe_status(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        require_get_or_head(request)?;
        if request.uri().query().is_some_and(|q| !q.is_empty()) {
            return Err(E::Refused("late-decision-query-invalid"));
        }
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let settings = store
                .settings()
                .map_err(|e| root("late-decision-spiffe-settings", e))?;
            let policy = settings
                .values
                .spiffe_federation_policy()
                .map_err(|e| root("late-decision-spiffe-settings", RootStoreError::Settings(e)))?;
            match store
                .open_late_decision_relay(LateDecisionRelayOpenMode::ReadOnly)
                .map_err(|e| root("late-decision-relay-open", e))?
            {
                None => serde_json::to_vec(&serde_json::json!({
                    "schema_version": 1,
                    "relay_initialized": false,
                    "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                    "policy": policy,
                    "bundles": Vec::<serde_json::Value>::new(),
                    "bindings": Vec::<serde_json::Value>::new(),
                }))
                .map(RouteBody::plain)
                .map_err(E::ResponseJson),
                Some(relay) => {
                    let read_res = (|| {
                        let bundles = relay.list_spiffe_trust_bundles()?;
                        let bindings = relay.list_spiffe_principal_bindings()?;
                        Ok((bundles, bindings))
                    })();
                    let (bundles, bindings) = close_relay(read_res, relay)?;
                    serde_json::to_vec(&serde_json::json!({
                        "schema_version": 1,
                        "relay_initialized": true,
                        "authority": AUTH_SCHEME_SPIFFE_HYBRID,
                        "policy": policy,
                        "bundles": bundles,
                        "bindings": bindings,
                    }))
                    .map(RouteBody::plain)
                    .map_err(E::ResponseJson)
                }
            }
        })();
        close(result, store.close())
    }
}
