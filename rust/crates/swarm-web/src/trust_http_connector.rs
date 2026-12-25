//! Bounded IETF HTTPAPI -09 idempotency codec and loopback HTTP/1 connector
//! contract for Trust effect verification.
//!
//! Purpose: provide a panic-free RFC 8941 `Idempotency-Key` formatter/parser,
//! explicit IETF `draft-ietf-httpapi-idempotency-key-header-09` response
//! classification (`200`/`201` committed, `409` concurrent in-flight, `422`
//! payload fingerprint mismatch, `400` header rejected, `5xx`/IO/mismatch ->
//! `OutcomeUnknown`), and a loopback-only HTTP/1 client (`commit` + `reconcile`)
//! to qualify outbound key propagation and network-drop recovery locally.
//!
//! Limits: enforces `SocketAddr::ip().is_loopback()` before any socket IO —
//! never opens arbitrary external internet endpoints or substitutes for
//! operator-configured TLS/allowlist/Biba+BLP egress admission. Caller supplies
//! the explicit IO timeout; no hidden policy timeout or retry loop exists here.

use serde::Deserialize;
use std::{
    error::Error,
    fmt,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

/// Technical bound on a single remote receipt HTTP response (1 MiB);
/// representation safety only, not an operator execution budget.
const MAX_REMOTE_RESPONSE_BYTES: usize = 1024 * 1024;

/// Typed pre-IO contract refusal for the loopback HTTP connector boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectorContractError {
    /// Key violates `swarm_identity_contract::name` (1..=100 ASCII `[A-Za-z0-9_-]`).
    InvalidKey,
    /// Header is not a valid RFC 8941 quoted identifier in the accepted alphabet.
    InvalidHeader,
    /// Action digest is not a 64-char lowercase hex SHA-256 digest.
    InvalidDigest,
    /// Supplied address is not loopback; remote internet egress is not admitted here.
    NonLoopbackAddress,
    /// Caller supplied a zero IO timeout.
    ZeroTimeout,
}

impl ConnectorContractError {
    /// Stable safe diagnostic code containing no raw payload or header text.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidKey => "trust-connector-key-invalid",
            Self::InvalidHeader => "trust-connector-header-invalid",
            Self::InvalidDigest => "trust-connector-digest-invalid",
            Self::NonLoopbackAddress => "trust-connector-non-loopback-refused",
            Self::ZeroTimeout => "trust-connector-timeout-invalid",
        }
    }
}

impl fmt::Display for ConnectorContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl Error for ConnectorContractError {}

/// Explicit outcome classification following IETF HTTPAPI -09 and Swarm's
/// uncertain-publication invariant: transport errors or mismatched receipts
/// ALWAYS produce `OutcomeUnknown`, never an inferred rollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteEffectOutcome {
    /// Remote connector returned HTTP 200/201 with a receipt matching both
    /// `idempotency_key` and `action_digest`.
    Committed {
        receipt_id: String,
        action_digest: String,
        replayed: bool,
    },
    /// IETF HTTPAPI -09 HTTP 409 Conflict: same key is currently in flight.
    InFlightConcurrent,
    /// IETF HTTPAPI -09 HTTP 422 Unprocessable Content: same key reused with a
    /// different request fingerprint; terminal refusal without remote mutation.
    FingerprintMismatch,
    /// HTTP 400 Bad Request: missing, duplicate, or malformed `Idempotency-Key`.
    HeaderRejected,
    /// Uncertain remote outcome (5xx, TCP drop/timeout, malformed or mismatched
    /// receipt, or absent receipt on reconcile). Requires explicit reconciliation.
    OutcomeUnknown { reason: &'static str },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteReceipt {
    idempotency_key: String,
    receipt_id: String,
    action_digest: String,
    #[serde(default)]
    replayed: bool,
}

/// Format an existing business `idempotency_key` as an RFC 8941 Structured
/// Field String (`"<key>"`). Because `swarm_identity_contract::name` restricts
/// bytes to ASCII `[A-Za-z0-9_-]{1,100}`, no escape sequences are needed.
pub fn format_idempotency_key_header(key: &str) -> Result<String, ConnectorContractError> {
    if !swarm_identity_contract::name(key.as_bytes()) {
        return Err(ConnectorContractError::InvalidKey);
    }
    Ok(format!("\"{key}\""))
}

/// Parse a single RFC 8941 quoted `Idempotency-Key` header value, trimming
/// HTTP/1 optional whitespace (`SP` / `HTAB`) outside the quotes only.
pub fn parse_idempotency_key_header(raw: &str) -> Result<&str, ConnectorContractError> {
    let trimmed = raw.trim_matches(|ch| ch == ' ' || ch == '\t');
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .filter(|value| swarm_identity_contract::name(value.as_bytes()))
        .ok_or(ConnectorContractError::InvalidHeader)?;
    Ok(inner)
}

/// Classify a remote HTTP status and body under IETF HTTPAPI -09 semantics.
///
/// Preconditions: `expected_key` and `expected_digest` are the local action's
/// authoritative bindings. A 200/201 response whose JSON receipt is malformed
/// or disagrees on key, digest, or non-empty `receipt_id` is NEVER accepted as
/// committed and instead returns `OutcomeUnknown`.
pub fn classify_remote_response(
    expected_key: &str,
    expected_digest: &str,
    status: u16,
    body: &[u8],
) -> RemoteEffectOutcome {
    if !swarm_identity_contract::name(expected_key.as_bytes())
        || !swarm_identity_contract::digest(expected_digest.as_bytes())
    {
        return RemoteEffectOutcome::OutcomeUnknown {
            reason: "local-expected-binding-invalid",
        };
    }
    match status {
        200 | 201 => match serde_json::from_slice::<RemoteReceipt>(body) {
            Ok(receipt)
                if receipt.idempotency_key == expected_key
                    && receipt.action_digest == expected_digest
                    && swarm_identity_contract::name(receipt.receipt_id.as_bytes()) =>
            {
                RemoteEffectOutcome::Committed {
                    receipt_id: receipt.receipt_id,
                    action_digest: receipt.action_digest,
                    replayed: receipt.replayed,
                }
            }
            Ok(_) => RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-receipt-mismatch",
            },
            Err(_) => RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-receipt-invalid-json",
            },
        },
        400 => RemoteEffectOutcome::HeaderRejected,
        409 => RemoteEffectOutcome::InFlightConcurrent,
        422 => RemoteEffectOutcome::FingerprintMismatch,
        500..=599 => RemoteEffectOutcome::OutcomeUnknown {
            reason: "remote-server-error",
        },
        _ => RemoteEffectOutcome::OutcomeUnknown {
            reason: "remote-status-unexpected",
        },
    }
}

/// Loopback-only HTTP/1.1 client exercising outbound `Idempotency-Key` commits
/// and idempotent `GET /receipts/{key}` reconciliation without automatic retry.
pub struct LoopbackEffectClient {
    address: SocketAddr,
    io_timeout: Duration,
}

impl LoopbackEffectClient {
    /// Construct a client bound strictly to a loopback `SocketAddr` with an
    /// explicit caller-supplied IO timeout (zero timeout and non-loopback refuse).
    pub fn new(address: SocketAddr, io_timeout: Duration) -> Result<Self, ConnectorContractError> {
        if !address.ip().is_loopback() {
            return Err(ConnectorContractError::NonLoopbackAddress);
        }
        if io_timeout.is_zero() {
            return Err(ConnectorContractError::ZeroTimeout);
        }
        Ok(Self {
            address,
            io_timeout,
        })
    }

    /// Submit one `POST /effects` command carrying RFC 8941 `Idempotency-Key`.
    /// Any transport drop, timeout, or truncated framing after connect returns
    /// `Ok(RemoteEffectOutcome::OutcomeUnknown { .. })` so callers reconcile
    /// rather than assuming rollback.
    pub fn commit(
        &self,
        idempotency_key: &str,
        action_digest: &str,
        payload: &[u8],
    ) -> Result<RemoteEffectOutcome, ConnectorContractError> {
        let header = format_idempotency_key_header(idempotency_key)?;
        if !swarm_identity_contract::digest(action_digest.as_bytes()) {
            return Err(ConnectorContractError::InvalidDigest);
        }
        let mut wire = format!(
            "POST /effects HTTP/1.1\r\n\
             Host: {}\r\n\
             Content-Type: application/json\r\n\
             Idempotency-Key: {header}\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n",
            self.address,
            payload.len()
        )
        .into_bytes();
        wire.extend_from_slice(payload);
        Ok(match self.exchange(&wire) {
            Ok((status, body)) => {
                classify_remote_response(idempotency_key, action_digest, status, &body)
            }
            Err(reason) => RemoteEffectOutcome::OutcomeUnknown { reason },
        })
    }

    /// Reconcile an uncertain commit by reading `GET /receipts/{key}` with no
    /// mutation and no `Idempotency-Key` header.
    pub fn reconcile(
        &self,
        idempotency_key: &str,
        expected_digest: &str,
    ) -> Result<RemoteEffectOutcome, ConnectorContractError> {
        if !swarm_identity_contract::name(idempotency_key.as_bytes()) {
            return Err(ConnectorContractError::InvalidKey);
        }
        if !swarm_identity_contract::digest(expected_digest.as_bytes()) {
            return Err(ConnectorContractError::InvalidDigest);
        }
        let wire = format!(
            "GET /receipts/{idempotency_key} HTTP/1.1\r\n\
             Host: {}\r\n\
             Connection: close\r\n\r\n",
            self.address
        )
        .into_bytes();
        // Read-only reconciliation: only HTTP 200 with a verified matching
        // receipt proves Committed, and 409 indicates an in-flight execution.
        // Unexpected 400/422/201/404/5xx on GET NEVER prove non-execution.
        Ok(match self.exchange(&wire) {
            Ok((200, body)) => {
                classify_remote_response(idempotency_key, expected_digest, 200, &body)
            }
            Ok((409, _)) => RemoteEffectOutcome::InFlightConcurrent,
            Ok((404, _)) => RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-receipt-absent",
            },
            Ok(_) => RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-reconcile-status-unexpected",
            },
            Err(reason) => RemoteEffectOutcome::OutcomeUnknown { reason },
        })
    }

    fn exchange(&self, request: &[u8]) -> Result<(u16, Vec<u8>), &'static str> {
        let mut stream = TcpStream::connect_timeout(&self.address, self.io_timeout)
            .map_err(|_| "tcp-connect")?;
        stream
            .set_read_timeout(Some(self.io_timeout))
            .map_err(|_| "tcp-timeout")?;
        stream
            .set_write_timeout(Some(self.io_timeout))
            .map_err(|_| "tcp-timeout")?;
        stream.write_all(request).map_err(|_| "tcp-write")?;
        stream.flush().map_err(|_| "tcp-flush")?;
        let mut raw = Vec::new();
        let mut limited = stream.take((MAX_REMOTE_RESPONSE_BYTES + 1) as u64);
        limited
            .read_to_end(&mut raw)
            .map_err(|_| "tcp-read-dropped")?;
        if raw.len() > MAX_REMOTE_RESPONSE_BYTES {
            return Err("remote-response-too-large");
        }
        let split = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or("http1-response-truncated")?;
        let head = std::str::from_utf8(&raw[..split]).map_err(|_| "http1-head-utf8")?;
        let mut lines = head.split("\r\n");
        let status_line = lines.next().ok_or("http1-status-missing")?;
        let mut parts = status_line.split_whitespace();
        let version = parts.next().ok_or("http1-version-missing")?;
        if version != "HTTP/1.1" && version != "HTTP/1.0" {
            return Err("http1-version-invalid");
        }
        let code = parts.next().ok_or("http1-status-invalid")?;
        if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("http1-status-invalid");
        }
        let status: u16 = code.parse().map_err(|_| "http1-status-invalid")?;
        let mut content_length: Option<usize> = None;
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                let lower = name.trim().to_ascii_lowercase();
                if lower == "transfer-encoding" {
                    return Err("http1-transfer-encoding-unsupported");
                }
                if lower == "content-length" {
                    let parsed: usize = value
                        .trim()
                        .parse()
                        .map_err(|_| "http1-content-length-invalid")?;
                    if content_length.is_some_and(|prior| prior != parsed) {
                        return Err("http1-content-length-conflict");
                    }
                    content_length = Some(parsed);
                }
            }
        }
        let body = raw[split + 4..].to_vec();
        if let Some(expected_len) = content_length {
            if body.len() != expected_len {
                return Err("http1-body-length-mismatch");
            }
        }
        Ok((status, body))
    }
}

/// Typed, content-free error returned by [`TrustLoopbackEffectBridge`].
/// Never embeds bearer tokens, session cookies, or raw request/response bodies.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeError {
    /// Pre-IO loopback connector contract refusal (e.g. non-loopback address or zero timeout).
    Contract(ConnectorContractError),
    /// Caller supplied an invalid `event_id` outside `swarm_identity_contract::name`.
    InvalidEventId,
    /// Caller supplied an invalid `action_id` outside `swarm_identity_contract::name`.
    InvalidActionId,
    /// Caller supplied an empty session or effect bearer token.
    EmptyCredential,
    /// Action does not exist in the Trust `show` projection.
    ActionNotFound,
    /// Action is not in the required Trust state before dispatching (`approved` or `unknown`).
    ActionStateInvalid { expected: &'static str },
    /// Action's bound mandate is no longer currently available in Trust (`mandate_status`).
    MandateUnavailable { reason: String },
    /// Persisted Trust configuration revision changed between contract read and
    /// last-use admission before writing; zero remote TCP IO occurred.
    RevisionChanged { expected: i64, actual: i64 },
    /// Action uses a connector/operation not supported by this ledger HTTP bridge
    /// (for example `grant-access`); refused before opening any TCP socket.
    OperationUnsupported { operation: String },
    /// Pre-socket Trust authorization check explicitly refused `effect_token`
    /// (`TrustError::Authorization`: unknown, disabled, missing `effect` role,
    /// insufficient Biba level, native/local mismatch, or separation conflict);
    /// zero remote TCP IO occurred.
    EffectUnauthorized { code: String },
    /// Non-authorization pre-socket admission refusal (storage, root instance,
    /// proof integrity, `idempotency_conflict`, data policy, secondary cleanup
    /// after a pre-sink refusal, or close failure after a pre-IO callback
    /// error); zero remote TCP IO occurred. `code` joins leaf safe diagnostic
    /// codes with `"+"` instead of collapsing `Cleanup` to `"root-cleanup"`.
    AdmissionRefused { code: String },
    /// Stored Trust action projection missed a required binding (`idempotency_key`, `content_digest`, etc.).
    TrustActionMalformed(&'static str),
    /// Protected Trust HTTP endpoint returned a non-200 status before any remote IO.
    TrustHttp { status: u16, code: String },
    /// Protected Trust HTTP endpoint reported uncertain/preserved state (`trust_state_may_be_recorded`)
    /// or failed JSON decoding; caller must reread Trust state before any action.
    TrustStateUncertain { operation: &'static str },
    /// Trust engine returned HTTP 200 with a journaled business denial (`state == "denied"`).
    TrustDenied { reason: String },
    /// Trust persistence failed AFTER the loopback peer was already contacted and
    /// produced `remote_outcome`, OR releasing the shared Trust reservation/Root
    /// failed after `sink` returned `remote_outcome` (including conservative
    /// retention of `422`/`400` without calling `commit`); callers must treat the
    /// remote outcome as observed rather than assuming rollback.
    TrustSyncFailedAfterRemote {
        remote_outcome: RemoteEffectOutcome,
        trust_code: String,
    },
}

#[cfg(target_os = "linux")]
impl BridgeError {
    /// Stable safe diagnostic code for callers and logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Contract(inner) => inner.code(),
            Self::InvalidEventId => "trust-bridge-event-id-invalid",
            Self::InvalidActionId => "trust-bridge-action-id-invalid",
            Self::EmptyCredential => "trust-bridge-credential-required",
            Self::ActionNotFound => "trust-bridge-action-not-found",
            Self::ActionStateInvalid { .. } => "trust-bridge-action-state-invalid",
            Self::MandateUnavailable { .. } => "trust-bridge-mandate-unavailable",
            Self::RevisionChanged { .. } => "trust-bridge-revision-changed",
            Self::OperationUnsupported { .. } => "trust-bridge-operation-unsupported",
            Self::EffectUnauthorized { .. } => "trust-bridge-effect-unauthorized",
            Self::AdmissionRefused { .. } => "trust-bridge-admission-refused",
            Self::TrustActionMalformed(_) => "trust-bridge-action-malformed",
            Self::TrustHttp { .. } => "trust-bridge-trust-http-refused",
            Self::TrustStateUncertain { .. } => "trust-bridge-trust-state-uncertain",
            Self::TrustDenied { .. } => "trust-bridge-trust-denied",
            Self::TrustSyncFailedAfterRemote { .. } => "trust-bridge-sync-failed-after-remote",
        }
    }
}

#[cfg(target_os = "linux")]
impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(target_os = "linux")]
impl Error for BridgeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Contract(inner) => Some(inner),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
impl From<ConnectorContractError> for BridgeError {
    fn from(value: ConnectorContractError) -> Self {
        Self::Contract(value)
    }
}

/// Observable outcome of coordinating one approved Trust action with an
/// isolated loopback IETF HTTPAPI -09 peer through [`TrustLoopbackEffectBridge`].
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeOutcome {
    /// Loopback peer returned a verified `Committed` receipt and Trust durably
    /// transitioned `approved -> committed`.
    Committed {
        action_id: String,
        remote_receipt_id: String,
        action_digest: String,
        replayed: bool,
    },
    /// Loopback peer outcome was uncertain (`OutcomeUnknown` or `409 InFlightConcurrent`)
    /// and Trust durably recorded `state == "unknown"` via `commit(lose_response: true)`.
    UnknownRecorded {
        action_id: String,
        action_digest: String,
        reason: &'static str,
    },
    /// Loopback peer refused before executing (`422` fingerprint mismatch or `400` header);
    /// Trust was NOT mutated and the action remains `approved`.
    RemoteRefused {
        action_id: String,
        kind: &'static str,
        trust_mutated: bool,
    },
    /// Loopback `GET /receipts/{key}` proved `Committed` matching `idempotency_key`
    /// and `content_digest`, and Trust durably transitioned `unknown -> reconciled`.
    Reconciled {
        action_id: String,
        remote_receipt_id: String,
        action_digest: String,
    },
    /// Loopback `GET /receipts/{key}` did not prove `Committed`; Trust stays `unknown`
    /// untouched (`trust_mutated: false`).
    StillUnknown {
        action_id: String,
        reason: &'static str,
        trust_mutated: bool,
    },
}

/// End-to-end loopback-only bridge connecting the protected Trust HTTP service
/// (`POST /api/v1/trust-actions`) to a loopback IETF HTTPAPI -09 effect peer.
///
/// Preconditions & authority:
/// - Target peer MUST be loopback (`NonLoopbackAddress` refuses before any Trust
///   or TCP call) and caller MUST pass an explicit non-zero `io_timeout`.
/// - Never bypasses Biba or native session/CSRF/Host/Origin checks: every Trust
///   read and write runs through `NativeHttpService::handle` with the caller's
///   explicit session credential and `effect` bearer token.
/// - Never dispatches unapproved actions (`pending_approval`, `denied`, etc.),
///   never auto-retries uncertain outcomes, and never claims remote rollback.
#[cfg(target_os = "linux")]
pub struct TrustLoopbackEffectBridge {
    client: LoopbackEffectClient,
}

#[cfg(target_os = "linux")]
impl TrustLoopbackEffectBridge {
    /// Construct a loopback-only Trust effect bridge with explicit IO timeout.
    pub fn new(peer_address: SocketAddr, io_timeout: Duration) -> Result<Self, BridgeError> {
        Ok(Self {
            client: LoopbackEffectClient::new(peer_address, io_timeout)?,
        })
    }

    /// Execute one already-approved Trust action against the loopback peer and
    /// record the resulting state (`committed` or durable `unknown`) in Trust.
    ///
    /// Last-use authority guard: after reading the contract revision from `show`
    /// and running fast-fail prechecks, the loopback `POST /effects` call runs
    /// strictly inside [`crate::NativeHttpService::with_trust_effect_admission`],
    /// holding Trust's shared reservation (`reserve_trust(false)`) across both
    /// full revalidation (`expected_revision`, `policy_revision`, operation,
    /// resource, proof chain, `native_admission`, role separation,
    /// `bound_action`, `data_policy`, approval evidence, `active` mandate +
    /// delegation chain, `effect` role and Biba I2+ Invoke) and the bounded TCP
    /// exchange. The wire payload is derived exclusively from the immutable
    /// engine witness ([`swarm_engine::TrustEffectAdmission`]), never from the
    /// unlocked `show` projection or any free-text justification (`reason`).
    /// A concurrent `mandate-revoke` or `config-apply` completing before the
    /// shared lock therefore refuses before any socket opens (zero remote
    /// mutation, zero Trust mutation); once the lock is held, exclusive writers
    /// wait until the bounded exchange returns.
    ///
    /// Residual limit: `reserve_trust(false)` is released before the separate
    /// durable `commit` HTTP call (which takes `reserve_trust(true)`). A
    /// revocation landing strictly between lock release and `commit` still
    /// surfaces as `BridgeError::TrustSyncFailedAfterRemote`, preserving the
    /// observed `RemoteEffectOutcome` without inferring rollback.
    ///
    /// - `RemoteEffectOutcome::Committed` -> Trust `commit` (`lose_response: false`).
    /// - `RemoteEffectOutcome::OutcomeUnknown` / `InFlightConcurrent` -> Trust
    ///   `commit` (`lose_response: true`) so `unknown` survives close/reopen.
    /// - `RemoteEffectOutcome::FingerprintMismatch` (422) / `HeaderRejected` (400)
    ///   -> zero Trust mutation (`trust_mutated: false`).
    /// - Any Trust or reservation-close failure after remote contact returns
    ///   `BridgeError::TrustSyncFailedAfterRemote` retaining the observed
    ///   `RemoteEffectOutcome` so callers never mistake it for a non-mutating refusal.
    pub fn commit_approved(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<BridgeOutcome, BridgeError> {
        Self::validate_inputs(session_token, effect_token, event_id, action_id)?;
        let (view, action) =
            Self::load_view_and_action(service, authority, session_token, action_id)?;
        let contract_revision = view
            .get("revision")
            .and_then(serde_json::Value::as_i64)
            .ok_or(BridgeError::TrustActionMalformed("revision"))?;
        if action.get("state").and_then(serde_json::Value::as_str) != Some("approved") {
            return Err(BridgeError::ActionStateInvalid {
                expected: "approved",
            });
        }
        let mandate_id = action
            .get("mandate_id")
            .and_then(serde_json::Value::as_str)
            .ok_or(BridgeError::TrustActionMalformed("mandate_id"))?;
        match view
            .get("mandate_status")
            .and_then(|status| status.get(mandate_id))
            .and_then(serde_json::Value::as_str)
        {
            Some("Mandat disponible") => {}
            Some(reason) => {
                return Err(BridgeError::MandateUnavailable {
                    reason: reason.to_owned(),
                });
            }
            None => return Err(BridgeError::TrustActionMalformed("mandate_status")),
        }

        self.commit_approved_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            contract_revision,
        )
    }

    /// Execute the last-use-guarded loopback write and subsequent Trust `commit`
    /// using an already-read `contract_revision` (for example from a prior
    /// `GET /api/v1/trust-actions` call).
    ///
    /// Security contract: authenticates `session_token` (plus Host/Cookie)
    /// through `NativeHttpService::handle` before any admission or TCP call
    /// (preserving the bridge's session invariant without short-circuiting on
    /// unlocked `mandate_status` or `view["revision"]`), then runs all
    /// authoritative checks (authentication before revision,
    /// `expected_revision == contract_revision`, operation, resource,
    /// delegation chain, proof chain, separation, `data_policy`, `effect` role
    /// and Biba I2+ Invoke) atomically under `reserve_trust(false)` across the
    /// bounded TCP `POST /effects` exchange before any socket opens.
    pub fn commit_approved_at_revision(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
        contract_revision: i64,
    ) -> Result<BridgeOutcome, BridgeError> {
        Self::validate_inputs(session_token, effect_token, event_id, action_id)?;
        // Verify session/Host/Cookie through NativeHttpService before any write
        // while still letting `with_trust_effect_admission` decide authoritatively
        // on `contract_revision` and current mandate availability.
        let (_view, _action) =
            Self::load_view_and_action(service, authority, session_token, action_id)?;
        self.commit_approved_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            contract_revision,
        )
    }

    fn commit_approved_with_verified_session(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
        contract_revision: i64,
    ) -> Result<BridgeOutcome, BridgeError> {
        let admitted_remote = service.with_trust_effect_admission(
            effect_token,
            action_id,
            Some(contract_revision),
            |admission| -> Result<(String, RemoteEffectOutcome), BridgeError> {
                if admission.connector_id() != "local-ledger-simulation"
                    || admission.operation() != "settle"
                {
                    return Err(BridgeError::OperationUnsupported {
                        operation: admission.operation().to_owned(),
                    });
                }
                let digest = admission.content_digest().to_owned();
                let payload = serde_json::to_vec(&serde_json::json!({
                    "action_id": admission.action_id(),
                    "action_digest": digest,
                    "resource": admission.resource(),
                    "amount_minor": admission.amount_minor(),
                    "currency": admission.currency(),
                    "beneficiary": admission.beneficiary(),
                }))
                .map_err(|_| BridgeError::TrustActionMalformed("payload-encoding"))?;
                let outcome = self
                    .client
                    .commit(admission.idempotency_key(), &digest, &payload)?;
                Ok((digest, outcome))
            },
        );
        let (content_digest_owned, remote_outcome) = match admitted_remote {
            Ok(Ok(pair)) => pair,
            Ok(Err(err)) => return Err(err),
            Err(swarm_engine::TrustEffectAdmissionError::ActionNotFound) => {
                return Err(BridgeError::ActionNotFound);
            }
            Err(swarm_engine::TrustEffectAdmissionError::ActionStateInvalid { .. }) => {
                return Err(BridgeError::ActionStateInvalid {
                    expected: "approved",
                });
            }
            Err(swarm_engine::TrustEffectAdmissionError::RevisionMismatch { expected, actual }) => {
                return Err(BridgeError::RevisionChanged { expected, actual });
            }
            Err(swarm_engine::TrustEffectAdmissionError::MandateUnavailable { reason }) => {
                return Err(BridgeError::MandateUnavailable { reason });
            }
            Err(swarm_engine::TrustEffectAdmissionError::Refused(err)) => {
                if swarm_engine::TrustEffectAdmissionError::<()>::is_authorization_refusal(&err) {
                    return Err(BridgeError::EffectUnauthorized {
                        code: swarm_engine::TrustEffectAdmissionError::<()>::root_code_chain(&err),
                    });
                }
                return Err(BridgeError::AdmissionRefused {
                    code: swarm_engine::TrustEffectAdmissionError::<()>::root_code_chain(&err),
                });
            }
            Err(swarm_engine::TrustEffectAdmissionError::RefusedWithCleanup {
                primary,
                cleanup,
            }) => {
                return Err(BridgeError::AdmissionRefused {
                    code: format!(
                        "{}+{}",
                        primary.safe_code_chain(),
                        swarm_engine::TrustEffectAdmissionError::<()>::root_code_chain(&cleanup)
                    ),
                });
            }
            Err(swarm_engine::TrustEffectAdmissionError::CloseFailedAfterUse {
                outcome: Ok((_digest, remote_outcome)),
                cause,
            }) => {
                return Err(BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome,
                    trust_code: swarm_engine::TrustEffectAdmissionError::<()>::root_code_chain(
                        &cause,
                    ),
                });
            }
            Err(swarm_engine::TrustEffectAdmissionError::CloseFailedAfterUse {
                outcome: Err(pre_io_err),
                cause,
            }) => {
                return Err(BridgeError::AdmissionRefused {
                    code: format!(
                        "{}+{}",
                        pre_io_err.code(),
                        swarm_engine::TrustEffectAdmissionError::<()>::root_code_chain(&cause)
                    ),
                });
            }
        };
        let content_digest = content_digest_owned.as_str();
        match &remote_outcome {
            RemoteEffectOutcome::Committed {
                receipt_id,
                action_digest,
                replayed,
            } => {
                let doc = Self::post_trust(
                    service,
                    authority,
                    session_token,
                    effect_token,
                    "commit",
                    &serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "action_id": action_id,
                        "lose_response": false,
                    }),
                )
                .and_then(|doc| {
                    Self::expect_trust_state(&doc, "committed", "commit")?;
                    Ok(doc)
                })
                .map_err(|err| BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome: remote_outcome.clone(),
                    trust_code: err.code().to_owned(),
                })?;
                let _ = doc;
                Ok(BridgeOutcome::Committed {
                    action_id: action_id.to_owned(),
                    remote_receipt_id: receipt_id.clone(),
                    action_digest: action_digest.clone(),
                    replayed: *replayed,
                })
            }
            RemoteEffectOutcome::OutcomeUnknown { reason } => {
                Self::post_trust(
                    service,
                    authority,
                    session_token,
                    effect_token,
                    "commit",
                    &serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "action_id": action_id,
                        "lose_response": true,
                    }),
                )
                .and_then(|doc| Self::expect_trust_state(&doc, "unknown", "commit-unknown"))
                .map_err(|err| BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome: remote_outcome.clone(),
                    trust_code: err.code().to_owned(),
                })?;
                Ok(BridgeOutcome::UnknownRecorded {
                    action_id: action_id.to_owned(),
                    action_digest: content_digest.to_owned(),
                    reason,
                })
            }
            RemoteEffectOutcome::InFlightConcurrent => {
                Self::post_trust(
                    service,
                    authority,
                    session_token,
                    effect_token,
                    "commit",
                    &serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "action_id": action_id,
                        "lose_response": true,
                    }),
                )
                .and_then(|doc| Self::expect_trust_state(&doc, "unknown", "commit-inflight"))
                .map_err(|err| BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome: remote_outcome.clone(),
                    trust_code: err.code().to_owned(),
                })?;
                Ok(BridgeOutcome::UnknownRecorded {
                    action_id: action_id.to_owned(),
                    action_digest: content_digest.to_owned(),
                    reason: "remote-in-flight-409",
                })
            }
            RemoteEffectOutcome::FingerprintMismatch => Ok(BridgeOutcome::RemoteRefused {
                action_id: action_id.to_owned(),
                kind: "fingerprint-mismatch-422",
                trust_mutated: false,
            }),
            RemoteEffectOutcome::HeaderRejected => Ok(BridgeOutcome::RemoteRefused {
                action_id: action_id.to_owned(),
                kind: "header-rejected-400",
                trust_mutated: false,
            }),
        }
    }

    /// Reconcile a Trust action currently in state `unknown` by reading
    /// `GET /receipts/{key}` from the loopback peer without mutation.
    ///
    /// Pre-socket checks verify `effect_token` authority and `state == "unknown"`.
    /// Transitions Trust `unknown -> reconciled` ONLY when the peer returns a
    /// verified `RemoteEffectOutcome::Committed` matching both `idempotency_key`
    /// and `content_digest`. Any other outcome keeps Trust untouched in `unknown`.
    pub fn reconcile_unknown(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<BridgeOutcome, BridgeError> {
        Self::validate_inputs(session_token, effect_token, event_id, action_id)?;
        let (_, action) = Self::load_view_and_action(service, authority, session_token, action_id)?;
        if action.get("state").and_then(serde_json::Value::as_str) != Some("unknown") {
            return Err(BridgeError::ActionStateInvalid {
                expected: "unknown",
            });
        }
        service
            .verify_trust_effect_bearer(effect_token)
            .map_err(|err| BridgeError::EffectUnauthorized {
                code: err.code().to_owned(),
            })?;
        let (key, content_digest) = Self::extract_bindings(&action)?;
        let remote_outcome = self.client.reconcile(key, content_digest)?;
        match &remote_outcome {
            RemoteEffectOutcome::Committed {
                receipt_id,
                action_digest,
                ..
            } => {
                Self::post_trust(
                    service,
                    authority,
                    session_token,
                    effect_token,
                    "reconcile",
                    &serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "action_id": action_id,
                    }),
                )
                .and_then(|doc| Self::expect_trust_state(&doc, "reconciled", "reconcile"))
                .map_err(|err| BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome: remote_outcome.clone(),
                    trust_code: err.code().to_owned(),
                })?;
                Ok(BridgeOutcome::Reconciled {
                    action_id: action_id.to_owned(),
                    remote_receipt_id: receipt_id.clone(),
                    action_digest: action_digest.clone(),
                })
            }
            RemoteEffectOutcome::InFlightConcurrent => Ok(BridgeOutcome::StillUnknown {
                action_id: action_id.to_owned(),
                reason: "remote-in-flight-409",
                trust_mutated: false,
            }),
            RemoteEffectOutcome::OutcomeUnknown { reason } => Ok(BridgeOutcome::StillUnknown {
                action_id: action_id.to_owned(),
                reason,
                trust_mutated: false,
            }),
            RemoteEffectOutcome::FingerprintMismatch | RemoteEffectOutcome::HeaderRejected => {
                Ok(BridgeOutcome::StillUnknown {
                    action_id: action_id.to_owned(),
                    reason: "remote-reconcile-status-unexpected",
                    trust_mutated: false,
                })
            }
        }
    }

    fn validate_inputs(
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<(), BridgeError> {
        if session_token.is_empty() || effect_token.is_empty() {
            return Err(BridgeError::EmptyCredential);
        }
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(BridgeError::InvalidEventId);
        }
        if !swarm_identity_contract::name(action_id.as_bytes()) {
            return Err(BridgeError::InvalidActionId);
        }
        Ok(())
    }

    fn extract_bindings(action: &serde_json::Value) -> Result<(&str, &str), BridgeError> {
        let key = action
            .get("idempotency_key")
            .and_then(serde_json::Value::as_str)
            .filter(|v| swarm_identity_contract::name(v.as_bytes()))
            .ok_or(BridgeError::TrustActionMalformed("idempotency_key"))?;
        let digest = action
            .get("content_digest")
            .and_then(serde_json::Value::as_str)
            .filter(|v| swarm_identity_contract::digest(v.as_bytes()))
            .ok_or(BridgeError::TrustActionMalformed("content_digest"))?;
        Ok((key, digest))
    }

    fn load_view_and_action(
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        action_id: &str,
    ) -> Result<(serde_json::Value, serde_json::Value), BridgeError> {
        let request = http::Request::builder()
            .method("GET")
            .uri("/api/v1/trust-actions")
            .header(http::header::HOST, authority.host())
            .header(
                http::header::COOKIE,
                format!("{}={session_token}", authority.cookie_name()),
            )
            .body(Vec::new())
            .map_err(|_| BridgeError::TrustActionMalformed("show-request"))?;
        let reply = service
            .handle(request)
            .map_err(|_| BridgeError::TrustStateUncertain { operation: "show" })?;
        let status = reply.response.status().as_u16();
        let doc: serde_json::Value = serde_json::from_slice(reply.response.body())
            .map_err(|_| BridgeError::TrustStateUncertain { operation: "show" })?;
        if status != 200 {
            let code = doc["failure"]["code"]
                .as_str()
                .unwrap_or("trust-show-refused")
                .to_owned();
            return Err(BridgeError::TrustHttp { status, code });
        }
        let action = doc
            .get("actions")
            .and_then(|actions| actions.get(action_id))
            .cloned()
            .ok_or(BridgeError::ActionNotFound)?;
        Ok((doc, action))
    }

    fn post_trust(
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        op: &'static str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, BridgeError> {
        let raw =
            serde_json::to_vec(body).map_err(|_| BridgeError::TrustActionMalformed("post-body"))?;
        let request = http::Request::builder()
            .method("POST")
            .uri(format!("/api/v1/trust-actions?action={op}"))
            .header(http::header::HOST, authority.host())
            .header(
                http::header::COOKIE,
                format!("{}={session_token}", authority.cookie_name()),
            )
            .header(http::header::ORIGIN, format!("http://{}", authority.host()))
            .header("x-swarm-csrf", authority.csrf_token())
            .header("authorization", format!("Bearer {effect_token}"))
            .body(raw)
            .map_err(|_| BridgeError::TrustActionMalformed("post-request"))?;
        let reply = service
            .handle(request)
            .map_err(|_| BridgeError::TrustStateUncertain { operation: op })?;
        if reply
            .failure
            .as_ref()
            .is_some_and(|err| err.trust_publication().is_some())
        {
            return Err(BridgeError::TrustStateUncertain { operation: op });
        }
        let status = reply.response.status().as_u16();
        let doc: serde_json::Value = serde_json::from_slice(reply.response.body())
            .map_err(|_| BridgeError::TrustStateUncertain { operation: op })?;
        if status != 200 {
            if doc.get("trust_state_may_be_recorded") == Some(&serde_json::Value::Bool(true)) {
                return Err(BridgeError::TrustStateUncertain { operation: op });
            }
            let code = doc["failure"]["code"]
                .as_str()
                .unwrap_or("trust-post-refused")
                .to_owned();
            return Err(BridgeError::TrustHttp { status, code });
        }
        Ok(doc)
    }

    fn expect_trust_state(
        doc: &serde_json::Value,
        expected: &'static str,
        operation: &'static str,
    ) -> Result<(), BridgeError> {
        match doc.get("state").and_then(serde_json::Value::as_str) {
            Some(state) if state == expected => Ok(()),
            Some("denied") => Err(BridgeError::TrustDenied {
                reason: doc
                    .get("reason")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("denied")
                    .to_owned(),
            }),
            _ => Err(BridgeError::TrustStateUncertain { operation }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn rfc8941_header_format_and_parse_enforce_identifier_bounds() {
        assert_eq!(
            format_idempotency_key_header("intent-1_ok").unwrap(),
            "\"intent-1_ok\""
        );
        assert_eq!(
            parse_idempotency_key_header("  \t \"intent-1_ok\" \t ").unwrap(),
            "intent-1_ok"
        );
        assert_eq!(
            format_idempotency_key_header("").unwrap_err(),
            ConnectorContractError::InvalidKey
        );
        assert_eq!(
            format_idempotency_key_header(&"a".repeat(101)).unwrap_err(),
            ConnectorContractError::InvalidKey
        );
        for bad in [
            "intent-1",
            "\"\"",
            "\"",
            "\"intent-1\";p=1",
            "\" intent-1 \"",
            "\"a\", \"b\"",
        ] {
            assert_eq!(
                parse_idempotency_key_header(bad).unwrap_err(),
                ConnectorContractError::InvalidHeader
            );
        }
    }

    #[test]
    fn ietf09_response_classifier_distinguishes_422_409_400_5xx_and_receipt_mismatch() {
        let ok_body = format!(
            r#"{{"idempotency_key":"k1","receipt_id":"rcpt-1","action_digest":"{DIGEST}","replayed":false}}"#
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 200, ok_body.as_bytes()),
            RemoteEffectOutcome::Committed {
                receipt_id: "rcpt-1".into(),
                action_digest: DIGEST.into(),
                replayed: false,
            }
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 409, b"{}"),
            RemoteEffectOutcome::InFlightConcurrent
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 422, b"{}"),
            RemoteEffectOutcome::FingerprintMismatch
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 400, b"{}"),
            RemoteEffectOutcome::HeaderRejected
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 503, b""),
            RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-server-error"
            }
        );
        // A 200 response with wrong key or bad JSON must never be treated as committed.
        assert_eq!(
            classify_remote_response("other-key", DIGEST, 200, ok_body.as_bytes()),
            RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-receipt-mismatch"
            }
        );
        assert_eq!(
            classify_remote_response("k1", DIGEST, 200, b"not-json"),
            RemoteEffectOutcome::OutcomeUnknown {
                reason: "remote-receipt-invalid-json"
            }
        );
        assert_eq!(
            classify_remote_response("", DIGEST, 200, ok_body.as_bytes()),
            RemoteEffectOutcome::OutcomeUnknown {
                reason: "local-expected-binding-invalid"
            }
        );
        assert_eq!(
            classify_remote_response("k1", "not-a-digest", 200, ok_body.as_bytes()),
            RemoteEffectOutcome::OutcomeUnknown {
                reason: "local-expected-binding-invalid"
            }
        );
    }

    #[test]
    fn client_refuses_non_loopback_address_and_zero_timeout() {
        let remote = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)), 443);
        assert_eq!(
            LoopbackEffectClient::new(remote, Duration::from_secs(2))
                .err()
                .unwrap(),
            ConnectorContractError::NonLoopbackAddress
        );
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080);
        assert_eq!(
            LoopbackEffectClient::new(local, Duration::ZERO)
                .err()
                .unwrap(),
            ConnectorContractError::ZeroTimeout
        );
    }
}
