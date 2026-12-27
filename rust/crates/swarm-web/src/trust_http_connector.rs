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
    require_idempotency_key_echo: bool,
}

impl LoopbackEffectClient {
    /// Construct a client bound strictly to a loopback `SocketAddr` with an
    /// explicit caller-supplied IO timeout (zero timeout and non-loopback refuse).
    /// Echoed `Idempotency-Key` response headers are validated when present and
    /// optional when absent; use [`Self::with_echo_requirement`] to enforce echo.
    pub fn new(address: SocketAddr, io_timeout: Duration) -> Result<Self, ConnectorContractError> {
        Self::with_echo_requirement(address, io_timeout, false)
    }

    /// Construct a loopback-only HTTP/1 client with explicit IO timeout and
    /// explicit echoed `Idempotency-Key` response header enforcement.
    pub fn with_echo_requirement(
        address: SocketAddr,
        io_timeout: Duration,
        require_idempotency_key_echo: bool,
    ) -> Result<Self, ConnectorContractError> {
        if !address.ip().is_loopback() {
            return Err(ConnectorContractError::NonLoopbackAddress);
        }
        if io_timeout.is_zero() {
            return Err(ConnectorContractError::ZeroTimeout);
        }
        Ok(Self {
            address,
            io_timeout,
            require_idempotency_key_echo,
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
            Ok((status, echoed_keys, body)) => {
                if let Err(reason) = check_echoed_idempotency_headers(
                    idempotency_key,
                    &echoed_keys,
                    self.require_idempotency_key_echo,
                ) {
                    RemoteEffectOutcome::OutcomeUnknown { reason }
                } else {
                    classify_remote_response(idempotency_key, action_digest, status, &body)
                }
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
            Ok((status, echoed_keys, body)) => {
                if let Err(reason) = check_echoed_idempotency_headers(
                    idempotency_key,
                    &echoed_keys,
                    self.require_idempotency_key_echo,
                ) {
                    RemoteEffectOutcome::OutcomeUnknown { reason }
                } else {
                    match status {
                        200 => {
                            classify_remote_response(idempotency_key, expected_digest, 200, &body)
                        }
                        409 => RemoteEffectOutcome::InFlightConcurrent,
                        404 => RemoteEffectOutcome::OutcomeUnknown {
                            reason: "remote-receipt-absent",
                        },
                        _ => RemoteEffectOutcome::OutcomeUnknown {
                            reason: "remote-reconcile-status-unexpected",
                        },
                    }
                }
            }
            Err(reason) => RemoteEffectOutcome::OutcomeUnknown { reason },
        })
    }

    fn exchange(&self, request: &[u8]) -> Result<(u16, Vec<String>, Vec<u8>), &'static str> {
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
        parse_http1_response(&raw)
    }
}

/// Validate `Idempotency-Key` response headers echoed by a peer.
/// When `require_echo` is `false`, omission is allowed for legacy peers; when
/// `require_echo` is `true`, omission fails as `remote-idempotency-header-missing`.
/// Duplicate, malformed, or mismatching echoed keys always refuse as `OutcomeUnknown`.
fn check_echoed_idempotency_headers(
    expected_key: &str,
    echoed_keys: &[String],
    require_echo: bool,
) -> Result<(), &'static str> {
    match echoed_keys {
        [] if require_echo => Err("remote-idempotency-header-missing"),
        [] => Ok(()),
        [single] => match parse_idempotency_key_header(single) {
            Ok(parsed) if parsed == expected_key => Ok(()),
            _ => Err("remote-idempotency-header-mismatch"),
        },
        _ => Err("remote-idempotency-header-duplicate"),
    }
}

/// Parse a bounded HTTP/1.0 or HTTP/1.1 response frame strictly: rejects
/// oversized payloads, truncated headers, malformed header lines lacking `:`,
/// `Transfer-Encoding`, conflicting `Content-Length`, and body-length mismatch.
fn parse_http1_response(raw: &[u8]) -> Result<(u16, Vec<String>, Vec<u8>), &'static str> {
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
    let mut echoed_keys = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err("http1-header-malformed");
        };
        if name.is_empty() || name.bytes().any(|byte| byte.is_ascii_whitespace()) {
            return Err("http1-header-malformed");
        }
        let lower = name.to_ascii_lowercase();
        if lower == "transfer-encoding" {
            return Err("http1-transfer-encoding-unsupported");
        }
        if lower == "content-length" {
            let trimmed = value.trim();
            if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("http1-content-length-invalid");
            }
            let parsed: usize = trimmed
                .parse()
                .map_err(|_| "http1-content-length-invalid")?;
            if content_length.is_some_and(|prior| prior != parsed) {
                return Err("http1-content-length-conflict");
            }
            content_length = Some(parsed);
        }
        if lower == "idempotency-key" {
            echoed_keys.push(value.to_owned());
        }
    }
    let body = raw[split + 4..].to_vec();
    if let Some(expected_len) = content_length {
        if body.len() != expected_len {
            return Err("http1-body-length-mismatch");
        }
    }
    Ok((status, echoed_keys, body))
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
    /// Action's bound mandate is no longer currently active in Trust.
    MandateUnavailable { reason: String },
    /// Persisted Trust configuration revision changed between contract read and
    /// last-use admission before loopback TCP IO (`commit` or `reconcile`);
    /// zero remote TCP IO occurred.
    RevisionChanged { expected: i64, actual: i64 },
    /// Action uses a connector/operation not supported by this ledger HTTP bridge
    /// (for example `grant-access`); refused before opening any TCP socket.
    OperationUnsupported { operation: String },
    /// Pre-socket Trust authorization check explicitly refused `effect_token`
    /// (`TrustError::Authorization`: unknown, disabled, missing `effect` role,
    /// native scope mismatch, or insufficient Biba level); zero remote TCP IO occurred.
    EffectUnauthorized { code: String },
    /// Non-authorization pre-socket admission refusal (storage, root instance,
    /// proof integrity, secondary cleanup after a pre-sink refusal, or close
    /// failure after a pre-IO callback error); zero remote TCP IO occurred.
    /// `code` joins leaf safe diagnostic codes with `"+"` instead of collapsing
    /// `Cleanup` to `"root-cleanup"`.
    AdmissionRefused { code: String },
    /// Enabled `role_separation` policy forbids `effect` for this actor on this action; zero remote TCP IO occurred.
    RoleSeparationConflict,
    /// `event_id` is already present in Trust `event_digests`/`event_replies`; zero remote TCP IO occurred.
    EventAlreadyUsed,
    /// Trust data provenance policy refused `commit` before any remote TCP IO.
    DataPolicyDenied,
    /// Trust already holds a connector receipt for this `idempotency_key`; zero remote TCP IO occurred.
    IdempotencyConflict,
    /// `reconcile` requires an existing matching Trust connector receipt; zero remote TCP IO occurred.
    ConnectorReceiptMissing,
    /// `unknown_reconcile_seconds` cooldown has not elapsed yet; zero remote TCP IO occurred.
    ReconcileNotReady,
    /// Persisted `http_egress` policy is disabled (or absent in policy-required mode); zero remote TCP IO occurred.
    EgressDisabled,
    /// Target loopback port is not admitted by `http_egress.allowed_loopback_ports`; zero remote TCP IO occurred.
    EgressPortDenied,
    /// Legacy preflight technical/storage refusal variant retained for public
    /// enum compatibility (held-lock bridge admission now maps technical
    /// pre-socket refusals to [`Self::AdmissionRefused`]); zero remote TCP IO occurred.
    TrustPreflightError { code: String },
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
    /// Post-Gap-2 read-only recovery (`recover_approved_after_sync_failure`)
    /// observed that the action's bound mandate is no longer active in Trust
    /// (`reason`), so local `commit` was NOT attempted (zero Trust mutation and
    /// zero `POST /effects`), while retaining the exact read-only
    /// `remote_outcome` observed via `GET /receipts/{key}`.
    PostRemoteMandateRevoked {
        remote_outcome: RemoteEffectOutcome,
        reason: String,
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
            Self::RoleSeparationConflict => "trust-bridge-role-separation-conflict",
            Self::EventAlreadyUsed => "trust-bridge-event-already-used",
            Self::DataPolicyDenied => "trust-bridge-data-policy-denied",
            Self::IdempotencyConflict => "trust-bridge-idempotency-conflict",
            Self::ConnectorReceiptMissing => "trust-bridge-connector-receipt-missing",
            Self::ReconcileNotReady => "trust-bridge-reconcile-not-ready",
            Self::EgressDisabled => "trust-bridge-egress-disabled",
            Self::EgressPortDenied => "trust-bridge-egress-port-denied",
            Self::TrustPreflightError { .. } => "trust-bridge-preflight-error",
            Self::TrustActionMalformed(_) => "trust-bridge-action-malformed",
            Self::TrustHttp { .. } => "trust-bridge-trust-http-refused",
            Self::TrustStateUncertain { .. } => "trust-bridge-trust-state-uncertain",
            Self::TrustDenied { .. } => "trust-bridge-trust-denied",
            Self::TrustSyncFailedAfterRemote { .. } => "trust-bridge-sync-failed-after-remote",
            Self::PostRemoteMandateRevoked { .. } => "trust-bridge-post-remote-mandate-revoked",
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
    /// Loopback `GET /receipts/{key}` did not prove `Committed`; Trust stays in
    /// its prior state (`unknown` for `reconcile_unknown`, `approved` for
    /// `recover_approved_after_sync_failure`) untouched (`trust_mutated: false`).
    StillUnknown {
        action_id: String,
        reason: &'static str,
        trust_mutated: bool,
    },
}

/// End-to-end loopback-only bridge connecting Trust (`NativeHttpService` web
/// routes OR direct local `RootStore` via `*_on_root`) to a loopback IETF
/// HTTPAPI -09 effect peer.
///
/// Preconditions & authority:
/// - Target peer MUST be loopback (`NonLoopbackAddress` refuses before any Trust
///   or TCP call). [`Self::new`] requires an explicit non-zero caller
///   `io_timeout` (still bounded by persisted `http_egress.io_timeout_ms` when
///   present); [`Self::for_policy_peer`] takes zero hardcoded timeout and fails
///   closed (`EgressDisabled`) unless `.swarm/trust-actions.json` enables
///   `http_egress` and lists the target loopback port.
/// - Web-service methods (`commit_approved*`, `reconcile_unknown*`,
///   `recover_approved_after_sync_failure`) authenticate the native web session
///   through `NativeHttpService::handle` and run under the caller's `effect`
///   bearer token; direct `*_on_root` methods (used by `swarm-rust trust
///   effect-bridge`) run directly against the local `RootStore` via
///   `trust_as_principal` and held `reserve_trust(false)` barriers with the
///   exact same engine/Biba `I2`/`http_egress` admission predicates and no web
///   session.
/// - Never dispatches unapproved actions (`pending_approval`, `denied`, etc.),
///   never auto-retries uncertain outcomes, and never claims remote rollback.
#[cfg(target_os = "linux")]
pub struct TrustLoopbackEffectBridge {
    peer_address: SocketAddr,
    caller_timeout: Option<Duration>,
    require_configured_egress: bool,
}

#[cfg(target_os = "linux")]
impl TrustLoopbackEffectBridge {
    /// Construct a loopback-only Trust effect bridge with an explicit caller IO
    /// timeout. If the target Root has persisted an `http_egress` policy, its
    /// `enabled` gate, `allowed_loopback_ports`, `io_timeout_ms` upper bound,
    /// and `require_idempotency_key_echo` rule are still enforced pre-socket.
    pub fn new(peer_address: SocketAddr, io_timeout: Duration) -> Result<Self, BridgeError> {
        let _ = LoopbackEffectClient::new(peer_address, io_timeout)?;
        Ok(Self {
            peer_address,
            caller_timeout: Some(io_timeout),
            require_configured_egress: false,
        })
    }

    /// Construct a strictly policy-governed loopback Trust effect bridge with
    /// zero hardcoded timeout: fails closed (`BridgeError::EgressDisabled`)
    /// whenever the Root has no persisted enabled `http_egress` policy, enforces
    /// `allowed_loopback_ports`, and consumes the persisted `io_timeout_ms` and
    /// `require_idempotency_key_echo` directly from `.swarm/trust-actions.json`.
    pub fn for_policy_peer(peer_address: SocketAddr) -> Result<Self, BridgeError> {
        if !peer_address.ip().is_loopback() {
            return Err(BridgeError::Contract(
                ConnectorContractError::NonLoopbackAddress,
            ));
        }
        Ok(Self {
            peer_address,
            caller_timeout: None,
            require_configured_egress: true,
        })
    }

    fn effective_client(
        &self,
        policy: Option<&swarm_engine::HttpEgressPolicy>,
    ) -> Result<LoopbackEffectClient, BridgeError> {
        let (io_timeout, require_echo) = match (self.caller_timeout, policy) {
            (Some(caller), Some(egress)) => (
                caller.min(Duration::from_millis(egress.io_timeout_ms)),
                egress.require_idempotency_key_echo,
            ),
            (None, Some(egress)) => (
                Duration::from_millis(egress.io_timeout_ms),
                egress.require_idempotency_key_echo,
            ),
            (Some(caller), None) => (caller, false),
            (None, None) => return Err(BridgeError::EgressDisabled),
        };
        Ok(LoopbackEffectClient::with_echo_requirement(
            self.peer_address,
            io_timeout,
            require_echo,
        )?)
    }

    /// Execute one already-approved Trust action against the loopback peer and
    /// record the resulting state (`committed` or durable `unknown`) in Trust.
    ///
    /// Last-use authority guard: authenticates the native web session through
    /// `GET /api/v1/trust-actions` (`verify_native_session`), then executes
    /// `POST /effects` strictly inside
    /// [`crate::NativeHttpService::with_trust_effect_bridge_commit`], holding
    /// Trust's shared reservation (`reserve_trust(false)`) across BOTH full
    /// last-use revalidation (`effect_token` authentication + `effect` Biba
    /// `I2` invoke before optional `expected_revision`, proof chain,
    /// `native_admission`, unused `event_id`, `role_separation`, `data_policy`,
    /// `bound_action`, `local-ledger-simulation` connector, `action.state ==
    /// "approved"`, live mandate `active()` freshness including delegation
    /// ancestry, approval invariants, absence of prior connector receipt) AND
    /// the bounded TCP exchange. Wire payload is derived exclusively from the
    /// validated engine preflight witness, never from free-text justifications.
    ///
    /// Residual limit: `reserve_trust(false)` is released before the separate
    /// durable `commit` HTTP call (which takes `reserve_trust(true)`). A sync
    /// failure landing strictly between lock release and `commit` surfaces as
    /// `BridgeError::TrustSyncFailedAfterRemote`, preserving `RemoteEffectOutcome`
    /// without inferring rollback.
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
        Self::verify_native_session(service, authority, session_token)?;
        self.commit_approved_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            None,
        )
    }

    /// Execute the last-use-guarded loopback write and subsequent Trust `commit`
    /// while pinning an already-read `contract_revision` (for example from a
    /// prior `GET /api/v1/trust-actions` call).
    ///
    /// Security contract: authenticates `session_token` (plus Host/Cookie)
    /// through `NativeHttpService::handle` (`verify_native_session`) before any
    /// admission or TCP call, then enforces `expected_revision ==
    /// contract_revision` (strictly after `effect_token` authentication) plus
    /// all engine preflight predicates under a held shared `reserve_trust(false)`
    /// lock across `POST /effects`.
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
        Self::verify_native_session(service, authority, session_token)?;
        self.commit_approved_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            Some(contract_revision),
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
        expected_revision: Option<i64>,
    ) -> Result<BridgeOutcome, BridgeError> {
        let admitted_remote = service.with_trust_effect_bridge_commit(
            effect_token,
            action_id,
            event_id,
            expected_revision,
            Some(self.peer_address.port()),
            self.require_configured_egress,
            |preflight| self.dispatch_commit_preflight(preflight),
        );
        let (content_digest_owned, remote_outcome) =
            Self::map_admitted_bridge_result(admitted_remote, "approved", |(_, outcome)| outcome)?;
        Self::finalize_commit_remote_outcome(
            action_id,
            event_id,
            content_digest_owned.as_str(),
            remote_outcome,
            |op, body| Self::post_trust(service, authority, session_token, effect_token, op, body),
        )
    }

    /// Execute one already-approved Trust action directly against a local
    /// `RootStore` (no native web session required; used by the local operator
    /// CLI `swarm-rust trust effect-bridge commit`), holding Trust's shared
    /// reservation (`reserve_trust(false)`) across BOTH full last-use engine
    /// admission (including optional `expected_revision` and persisted
    /// `http_egress` enablement/port allowlist) and `POST /effects`.
    ///
    /// Security & error contract:
    /// - Identical `reserve_trust(false)` barrier, `TrustEffectAdmissionError`
    ///   preservation, and `http_egress` fail-closed rules as
    ///   [`Self::commit_approved_at_revision`].
    /// - Uses `RootStore::trust_as_principal` for the post-TCP local Trust
    ///   commit transition and preserves any observed `remote_outcome` inside
    ///   [`BridgeError::TrustSyncFailedAfterRemote`] on local write, denial, or
    ///   uncertain close failures.
    pub fn commit_approved_at_revision_on_root(
        &self,
        root: &std::path::Path,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
        expected_revision: Option<i64>,
    ) -> Result<BridgeOutcome, BridgeError> {
        use swarm_engine::{RootStore, TrustEffectAdmissionError as AdmErr};
        Self::validate_root_inputs(effect_token, event_id, action_id)?;
        let store = RootStore::open(root, false).map_err(|err| BridgeError::AdmissionRefused {
            code: AdmErr::<()>::root_code_chain(&err),
        })?;
        let result = store.with_trust_effect_bridge_commit_for_port(
            effect_token,
            action_id,
            event_id,
            expected_revision,
            Some(self.peer_address.port()),
            self.require_configured_egress,
            |preflight| self.dispatch_commit_preflight(preflight),
        );
        let admitted_remote = Self::join_root_admission_close(result, store.close());
        let (content_digest_owned, remote_outcome) =
            Self::map_admitted_bridge_result(admitted_remote, "approved", |(_, outcome)| outcome)?;
        Self::finalize_commit_remote_outcome(
            action_id,
            event_id,
            content_digest_owned.as_str(),
            remote_outcome,
            |op, body| Self::call_root_trust(root, effect_token, op, body),
        )
    }

    fn join_root_admission_close<T>(
        result: Result<
            Result<T, swarm_engine::TrustBridgePreflightRefusal>,
            swarm_engine::TrustEffectAdmissionError<
                Result<T, swarm_engine::TrustBridgePreflightRefusal>,
            >,
        >,
        closed: Result<(), swarm_engine::RootStoreError>,
    ) -> Result<
        Result<T, swarm_engine::TrustBridgePreflightRefusal>,
        swarm_engine::TrustEffectAdmissionError<
            Result<T, swarm_engine::TrustBridgePreflightRefusal>,
        >,
    > {
        use swarm_engine::{RootStoreError, TrustEffectAdmissionError as AdmErr};
        match (result, closed) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Ok(Err(refusal)), Err(cleanup)) => Err(AdmErr::RefusedWithCleanup {
                primary: Box::new(AdmErr::Refused(RootStoreError::Refused(refusal.code()))),
                cleanup,
            }),
            (Ok(Ok(value)), Err(cause)) => Err(AdmErr::CloseFailedAfterUse {
                outcome: Ok(value),
                cause,
            }),
            (Err(AdmErr::CloseFailedAfterUse { outcome, cause }), Ok(())) => {
                Err(AdmErr::CloseFailedAfterUse { outcome, cause })
            }
            (Err(AdmErr::CloseFailedAfterUse { outcome, cause }), Err(cleanup)) => {
                Err(AdmErr::CloseFailedAfterUse {
                    outcome,
                    cause: RootStoreError::Cleanup {
                        primary: Some(Box::new(cause)),
                        cleanup: Box::new(cleanup),
                    },
                })
            }
            (Err(other), Ok(())) => Err(other),
            (Err(AdmErr::RefusedWithCleanup { primary, cleanup: first }), Err(second)) => {
                Err(AdmErr::RefusedWithCleanup {
                    primary,
                    cleanup: RootStoreError::Cleanup {
                        primary: Some(Box::new(first)),
                        cleanup: Box::new(second),
                    },
                })
            }
            (Err(other), Err(cleanup)) => Err(AdmErr::RefusedWithCleanup {
                primary: Box::new(other),
                cleanup,
            }),
        }
    }

    fn dispatch_commit_preflight(
        &self,
        preflight: &swarm_engine::TrustBridgePreflight,
    ) -> Result<(String, RemoteEffectOutcome), BridgeError> {
        let client = self.effective_client(preflight.http_egress.as_ref())?;
        let digest = preflight.content_digest.clone();
        let payload = serde_json::to_vec(&serde_json::json!({
            "action_id": preflight.action_id,
            "action_digest": digest,
            "resource": preflight.resource,
            "amount_minor": preflight.amount_minor,
            "currency": preflight.currency,
            "beneficiary": preflight.beneficiary,
        }))
        .map_err(|_| BridgeError::TrustActionMalformed("payload-encoding"))?;
        let outcome = client.commit(&preflight.idempotency_key, &digest, &payload)?;
        Ok((digest, outcome))
    }

    fn map_preflight_refusal(
        refusal: swarm_engine::TrustBridgePreflightRefusal,
    ) -> BridgeError {
        use swarm_engine::TrustBridgePreflightRefusal as Refusal;
        match refusal {
            Refusal::EffectAuthorizationDenied => BridgeError::EffectUnauthorized {
                code: "trust-authorization-refused".to_owned(),
            },
            Refusal::EventAlreadyUsed => BridgeError::EventAlreadyUsed,
            Refusal::ActionNotFound => BridgeError::ActionNotFound,
            Refusal::ActionStateInvalid { expected } => {
                BridgeError::ActionStateInvalid { expected }
            }
            Refusal::MandateUnavailable { reason } => BridgeError::MandateUnavailable { reason },
            Refusal::RoleSeparationConflict => BridgeError::RoleSeparationConflict,
            Refusal::DataPolicyDenied => BridgeError::DataPolicyDenied,
            Refusal::IdempotencyConflict => BridgeError::IdempotencyConflict,
            Refusal::ConnectorReceiptMissing => BridgeError::ConnectorReceiptMissing,
            Refusal::ReconcileNotReady => BridgeError::ReconcileNotReady,
            Refusal::EgressDisabled => BridgeError::EgressDisabled,
            Refusal::EgressPortDenied => BridgeError::EgressPortDenied,
        }
    }

    fn sync_trust_code(err: &BridgeError) -> String {
        match err {
            BridgeError::AdmissionRefused { code } => code.clone(),
            other => other.code().to_owned(),
        }
    }

    fn finalize_commit_remote_outcome<F>(
        action_id: &str,
        event_id: &str,
        content_digest: &str,
        remote_outcome: RemoteEffectOutcome,
        mut apply_trust: F,
    ) -> Result<BridgeOutcome, BridgeError>
    where
        F: FnMut(&'static str, &serde_json::Value) -> Result<serde_json::Value, BridgeError>,
    {
        match &remote_outcome {
            RemoteEffectOutcome::Committed {
                receipt_id,
                action_digest,
                replayed,
            } => {
                let doc = apply_trust(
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
                    trust_code: Self::sync_trust_code(&err),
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
                apply_trust(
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
                    trust_code: Self::sync_trust_code(&err),
                })?;
                Ok(BridgeOutcome::UnknownRecorded {
                    action_id: action_id.to_owned(),
                    action_digest: content_digest.to_owned(),
                    reason,
                })
            }
            RemoteEffectOutcome::InFlightConcurrent => {
                apply_trust(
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
                    trust_code: Self::sync_trust_code(&err),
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
    /// Security contract: authenticates `session_token` (plus Host/Cookie)
    /// through `NativeHttpService::handle` (`verify_native_session`), then runs
    /// `GET /receipts/{key}` strictly inside
    /// [`crate::NativeHttpService::with_trust_effect_bridge_reconcile`], holding
    /// Trust's shared reservation (`reserve_trust(false)`) across BOTH full
    /// last-use `"reconcile"` revalidation (`effect_token` authority + Biba `I2`,
    /// unused `event_id`, `state == "unknown"`, matching Trust connector receipt,
    /// elapsed `unknown_reconcile_seconds` cooldown, persisted `http_egress`
    /// enablement + loopback port allowlist) AND the bounded TCP read.
    /// Transitions Trust `unknown -> reconciled` ONLY when the peer returns a
    /// verified `RemoteEffectOutcome::Committed` matching both `idempotency_key`
    /// and `content_digest`. Any other outcome keeps Trust untouched in
    /// `unknown`. Residual limit: `reserve_trust(false)` is released before the
    /// separate durable `reconcile` HTTP call (`reserve_trust(true)`); any lock
    /// release or Trust sync failure after `GET /receipts/{key}` surfaces as
    /// `BridgeError::TrustSyncFailedAfterRemote`, retaining the observed
    /// `RemoteEffectOutcome`.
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
        Self::verify_native_session(service, authority, session_token)?;
        self.reconcile_unknown_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            None,
        )
    }

    /// Reconcile a Trust action currently in state `unknown` while pinning an
    /// already-read `contract_revision` (for example from a prior
    /// `GET /api/v1/trust-actions` call).
    ///
    /// Enforces `expected_revision == contract_revision` strictly after
    /// `effect_token` authentication (so unauthenticated callers never probe
    /// `revision`) alongside all `"reconcile"` and `http_egress` predicates
    /// under a held shared `reserve_trust(false)` reservation across
    /// `GET /receipts/{key}`.
    pub fn reconcile_unknown_at_revision(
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
        Self::verify_native_session(service, authority, session_token)?;
        self.reconcile_unknown_with_verified_session(
            service,
            authority,
            session_token,
            effect_token,
            event_id,
            action_id,
            Some(contract_revision),
        )
    }

    fn reconcile_unknown_with_verified_session(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
        expected_revision: Option<i64>,
    ) -> Result<BridgeOutcome, BridgeError> {
        let admitted_remote = service.with_trust_effect_bridge_reconcile(
            effect_token,
            action_id,
            event_id,
            expected_revision,
            Some(self.peer_address.port()),
            self.require_configured_egress,
            |preflight| -> Result<RemoteEffectOutcome, BridgeError> {
                let client = self.effective_client(preflight.http_egress.as_ref())?;
                client
                    .reconcile(&preflight.idempotency_key, &preflight.content_digest)
                    .map_err(BridgeError::from)
            },
        );
        let remote_outcome =
            Self::map_admitted_bridge_result(admitted_remote, "unknown", |outcome| outcome)?;
        Self::finalize_reconcile_remote_outcome(
            action_id,
            event_id,
            remote_outcome,
            |op, body| Self::post_trust(service, authority, session_token, effect_token, op, body),
        )
    }

    /// Direct `RootStore`-backed read-only reconciliation for a Trust action in
    /// state `unknown` without pinning a contract revision (convenience wrapper
    /// over [`Self::reconcile_unknown_at_revision_on_root`]).
    pub fn reconcile_unknown_on_root(
        &self,
        root: &std::path::Path,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<BridgeOutcome, BridgeError> {
        self.reconcile_unknown_at_revision_on_root(root, effect_token, event_id, action_id, None)
    }

    /// Direct `RootStore`-backed read-only reconciliation for a Trust action in
    /// state `unknown` (used by `swarm-rust trust effect-bridge reconcile`),
    /// holding Trust's shared reservation (`reserve_trust(false)`) across full
    /// last-use admission (optional `expected_revision`, persisted
    /// `http_egress`, `unknown_reconcile_seconds`, `effect` Biba `I2`
    /// authority) and `GET /receipts/{key}`. Never emits `POST /effects`.
    pub fn reconcile_unknown_at_revision_on_root(
        &self,
        root: &std::path::Path,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
        expected_revision: Option<i64>,
    ) -> Result<BridgeOutcome, BridgeError> {
        use swarm_engine::{RootStore, TrustEffectAdmissionError as AdmErr};
        Self::validate_root_inputs(effect_token, event_id, action_id)?;
        let store = RootStore::open(root, false).map_err(|err| BridgeError::AdmissionRefused {
            code: AdmErr::<()>::root_code_chain(&err),
        })?;
        let result = store.with_trust_effect_bridge_reconcile_for_port(
            effect_token,
            action_id,
            event_id,
            expected_revision,
            Some(self.peer_address.port()),
            self.require_configured_egress,
            |preflight| -> Result<RemoteEffectOutcome, BridgeError> {
                let client = self.effective_client(preflight.http_egress.as_ref())?;
                client
                    .reconcile(&preflight.idempotency_key, &preflight.content_digest)
                    .map_err(BridgeError::from)
            },
        );
        let admitted_remote = Self::join_root_admission_close(result, store.close());
        let remote_outcome =
            Self::map_admitted_bridge_result(admitted_remote, "unknown", |outcome| outcome)?;
        Self::finalize_reconcile_remote_outcome(
            action_id,
            event_id,
            remote_outcome,
            |op, body| Self::call_root_trust(root, effect_token, op, body),
        )
    }

    fn finalize_reconcile_remote_outcome<F>(
        action_id: &str,
        event_id: &str,
        remote_outcome: RemoteEffectOutcome,
        mut apply_trust: F,
    ) -> Result<BridgeOutcome, BridgeError>
    where
        F: FnMut(&'static str, &serde_json::Value) -> Result<serde_json::Value, BridgeError>,
    {
        match &remote_outcome {
            RemoteEffectOutcome::Committed {
                receipt_id,
                action_digest,
                ..
            } => {
                apply_trust(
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
                    trust_code: Self::sync_trust_code(&err),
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

    /// Recover or audit an `approved` Trust action after a post-TCP Gap 2
    /// sync failure (`BridgeError::TrustSyncFailedAfterRemote` or process crash
    /// between releasing `reserve_trust(false)` and completing `POST ?action=commit`).
    ///
    /// Security & idempotency contract:
    /// - NEVER emits `POST /effects` (zero risk of duplicate remote execution).
    /// - Authenticates the native web session (`verify_native_session`) and runs
    ///   one atomic read-only engine preflight (`preflight_trust_post_remote_recovery`)
    ///   verifying `effect_token` authority, unused `event_id`, `state == "approved"`,
    ///   `bound_action`, `role_separation`, `local-ledger-simulation` connector,
    ///   persisted `http_egress` enablement/port allowlist, approval invariants,
    ///   and absence of prior connector receipt before any TCP IO.
    /// - Issues ONLY read-only `GET /receipts/{idempotency_key}` against the
    ///   loopback peer:
    ///   - If the bound mandate became unavailable during Gap 2 (`revoked`/`expired`),
    ///     NEVER calls `POST ?action=commit` (zero Trust mutation) and returns
    ///     `Err(BridgeError::PostRemoteMandateRevoked { remote_outcome, reason })`
    ///     retaining the exact observed remote state (`Committed`, `InFlightConcurrent`,
    ///     or `OutcomeUnknown { reason: "remote-receipt-absent" | .. }`).
    ///   - If the mandate is still active and the peer proves `Committed` matching
    ///     both `idempotency_key` and `content_digest`, calls `POST ?action=commit`
    ///     (`lose_response: false`) with `event_id` and returns
    ///     `Ok(BridgeOutcome::Committed { replayed: true, .. })`.
    ///   - If the mandate is still active and the peer does NOT prove `Committed`
    ///     (`404 remote-receipt-absent`, `409`, `5xx`, drop/timeout, mismatch),
    ///     leaves Trust untouched (`trust_mutated: false`) and returns
    ///     `Ok(BridgeOutcome::StillUnknown { .. })`.
    pub fn recover_approved_after_sync_failure(
        &self,
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<BridgeOutcome, BridgeError> {
        Self::validate_inputs(session_token, effect_token, event_id, action_id)?;
        Self::verify_native_session(service, authority, session_token)?;
        let preflight = Self::map_recovery_preflight(service.preflight_trust_post_remote_recovery(
            action_id,
            event_id,
            effect_token,
            Some(self.peer_address.port()),
            self.require_configured_egress,
        ))?;
        let client = self.effective_client(preflight.action.http_egress.as_ref())?;
        let remote_outcome = client.reconcile(
            preflight.action.idempotency_key.as_str(),
            preflight.action.content_digest.as_str(),
        )?;
        Self::finalize_recovery_remote_outcome(
            action_id,
            event_id,
            preflight.mandate_unavailable_reason,
            remote_outcome,
            |op, body| Self::post_trust(service, authority, session_token, effect_token, op, body),
        )
    }

    /// Direct `RootStore`-backed read-only post-Gap-2 recovery for an `approved`
    /// action (used by `swarm-rust trust effect-bridge recover-post-sync`).
    /// NEVER emits `POST /effects`, NEVER bypasses a revoked mandate, and
    /// enforces persisted `http_egress` enablement/port allowlist/echo rules.
    pub fn recover_approved_after_sync_failure_on_root(
        &self,
        root: &std::path::Path,
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<BridgeOutcome, BridgeError> {
        use swarm_engine::{RootStore, RootStoreError, TrustEffectAdmissionError as AdmErr};
        Self::validate_root_inputs(effect_token, event_id, action_id)?;
        let store = RootStore::open(root, false).map_err(|err| BridgeError::AdmissionRefused {
            code: AdmErr::<()>::root_code_chain(&err),
        })?;
        let preflight_raw = store.trust_preflight_post_remote_recovery(
            action_id,
            event_id,
            effect_token,
            Some(self.peer_address.port()),
            self.require_configured_egress,
        );
        let preflight = Self::map_recovery_preflight(match (preflight_raw, store.close()) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Ok(Ok(_)), Err(cleanup)) => Err(AdmErr::Refused(cleanup)),
            (Ok(Err(refusal)), Err(cleanup)) => Err(AdmErr::RefusedWithCleanup {
                primary: Box::new(AdmErr::Refused(RootStoreError::Refused(refusal.code()))),
                cleanup,
            }),
            (Err(other), Ok(())) => Err(other),
            (Err(AdmErr::RefusedWithCleanup { primary, cleanup: first }), Err(second)) => {
                Err(AdmErr::RefusedWithCleanup {
                    primary,
                    cleanup: RootStoreError::Cleanup {
                        primary: Some(Box::new(first)),
                        cleanup: Box::new(second),
                    },
                })
            }
            (Err(other), Err(cleanup)) => Err(AdmErr::RefusedWithCleanup {
                primary: Box::new(other),
                cleanup,
            }),
        })?;
        let client = self.effective_client(preflight.action.http_egress.as_ref())?;
        let remote_outcome = client.reconcile(
            preflight.action.idempotency_key.as_str(),
            preflight.action.content_digest.as_str(),
        )?;
        Self::finalize_recovery_remote_outcome(
            action_id,
            event_id,
            preflight.mandate_unavailable_reason,
            remote_outcome,
            |op, body| Self::call_root_trust(root, effect_token, op, body),
        )
    }

    fn map_recovery_preflight(
        result: Result<
            Result<
                swarm_engine::TrustPostRemoteRecoveryPreflight,
                swarm_engine::TrustBridgePreflightRefusal,
            >,
            swarm_engine::TrustEffectAdmissionError<()>,
        >,
    ) -> Result<swarm_engine::TrustPostRemoteRecoveryPreflight, BridgeError> {
        use swarm_engine::{RootStoreError, TrustEffectAdmissionError as AdmErr};
        match result {
            Ok(Ok(preflight)) => Ok(preflight),
            Ok(Err(refusal)) => Err(Self::map_preflight_refusal(refusal)),
            Err(AdmErr::Refused(err)) => {
                if matches!(
                    err,
                    RootStoreError::Refused("trust-bridge-operation-grant-access")
                ) {
                    return Err(BridgeError::OperationUnsupported {
                        operation: "grant-access".to_owned(),
                    });
                }
                if matches!(
                    err,
                    RootStoreError::Refused("trust-bridge-connector-unsupported")
                ) {
                    return Err(BridgeError::OperationUnsupported {
                        operation: "unsupported-connector".to_owned(),
                    });
                }
                if AdmErr::<()>::is_authorization_refusal(&err) {
                    return Err(BridgeError::EffectUnauthorized {
                        code: AdmErr::<()>::root_code_chain(&err),
                    });
                }
                Err(BridgeError::AdmissionRefused {
                    code: AdmErr::<()>::root_code_chain(&err),
                })
            }
            Err(AdmErr::RefusedWithCleanup { primary, cleanup }) => {
                Err(BridgeError::AdmissionRefused {
                    code: format!(
                        "{}+{}",
                        primary.safe_code_chain(),
                        AdmErr::<()>::root_code_chain(&cleanup)
                    ),
                })
            }
            Err(other) => Err(BridgeError::AdmissionRefused {
                code: other.safe_code_chain(),
            }),
        }
    }

    fn finalize_recovery_remote_outcome<F>(
        action_id: &str,
        event_id: &str,
        mandate_unavailable_reason: Option<String>,
        remote_outcome: RemoteEffectOutcome,
        mut apply_trust: F,
    ) -> Result<BridgeOutcome, BridgeError>
    where
        F: FnMut(&'static str, &serde_json::Value) -> Result<serde_json::Value, BridgeError>,
    {
        if let Some(reason) = mandate_unavailable_reason {
            return Err(BridgeError::PostRemoteMandateRevoked {
                remote_outcome,
                reason,
            });
        }
        match &remote_outcome {
            RemoteEffectOutcome::Committed {
                receipt_id,
                action_digest,
                ..
            } => {
                apply_trust(
                    "commit",
                    &serde_json::json!({
                        "schema_version": 1,
                        "event_id": event_id,
                        "action_id": action_id,
                        "lose_response": false,
                    }),
                )
                .and_then(|doc| Self::expect_trust_state(&doc, "committed", "recover-commit"))
                .map_err(|err| BridgeError::TrustSyncFailedAfterRemote {
                    remote_outcome: remote_outcome.clone(),
                    trust_code: Self::sync_trust_code(&err),
                })?;
                Ok(BridgeOutcome::Committed {
                    action_id: action_id.to_owned(),
                    remote_receipt_id: receipt_id.clone(),
                    action_digest: action_digest.clone(),
                    replayed: true,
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

    fn map_admitted_bridge_result<T, F>(
        admitted_remote: Result<
            Result<Result<T, BridgeError>, swarm_engine::TrustBridgePreflightRefusal>,
            swarm_engine::TrustEffectAdmissionError<
                Result<Result<T, BridgeError>, swarm_engine::TrustBridgePreflightRefusal>,
            >,
        >,
        expected_state: &'static str,
        extract_remote: F,
    ) -> Result<T, BridgeError>
    where
        F: FnOnce(T) -> RemoteEffectOutcome,
    {
        use swarm_engine::{RootStoreError, TrustEffectAdmissionError as AdmErr};
        match admitted_remote {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(err))) => Err(err),
            Ok(Err(refusal)) => Err(Self::map_preflight_refusal(refusal)),
            Err(AdmErr::ActionNotFound) => Err(BridgeError::ActionNotFound),
            Err(AdmErr::ActionStateInvalid { .. }) => Err(BridgeError::ActionStateInvalid {
                expected: expected_state,
            }),
            Err(AdmErr::RevisionMismatch { expected, actual }) => {
                Err(BridgeError::RevisionChanged { expected, actual })
            }
            Err(AdmErr::MandateUnavailable { reason }) => {
                Err(BridgeError::MandateUnavailable { reason })
            }
            Err(AdmErr::Refused(err)) => {
                if matches!(
                    err,
                    RootStoreError::Refused("trust-bridge-operation-grant-access")
                ) {
                    return Err(BridgeError::OperationUnsupported {
                        operation: "grant-access".to_owned(),
                    });
                }
                if matches!(
                    err,
                    RootStoreError::Refused("trust-bridge-connector-unsupported")
                ) {
                    return Err(BridgeError::OperationUnsupported {
                        operation: "unsupported-connector".to_owned(),
                    });
                }
                if AdmErr::<()>::is_authorization_refusal(&err) {
                    return Err(BridgeError::EffectUnauthorized {
                        code: AdmErr::<()>::root_code_chain(&err),
                    });
                }
                Err(BridgeError::AdmissionRefused {
                    code: AdmErr::<()>::root_code_chain(&err),
                })
            }
            Err(AdmErr::RefusedWithCleanup { primary, cleanup }) => {
                Err(BridgeError::AdmissionRefused {
                    code: format!(
                        "{}+{}",
                        primary.safe_code_chain(),
                        AdmErr::<()>::root_code_chain(&cleanup)
                    ),
                })
            }
            Err(AdmErr::CloseFailedAfterUse {
                outcome: Ok(Ok(value)),
                cause,
            }) => Err(BridgeError::TrustSyncFailedAfterRemote {
                remote_outcome: extract_remote(value),
                trust_code: AdmErr::<()>::root_code_chain(&cause),
            }),
            Err(AdmErr::CloseFailedAfterUse {
                outcome: Ok(Err(pre_io_err)),
                cause,
            }) => Err(BridgeError::AdmissionRefused {
                code: format!(
                    "{}+{}",
                    pre_io_err.code(),
                    AdmErr::<()>::root_code_chain(&cause)
                ),
            }),
            Err(AdmErr::CloseFailedAfterUse {
                outcome: Err(refusal),
                cause,
            }) => Err(BridgeError::AdmissionRefused {
                code: format!(
                    "{}+{}",
                    refusal.code(),
                    AdmErr::<()>::root_code_chain(&cause)
                ),
            }),
        }
    }

    fn validate_root_inputs(
        effect_token: &str,
        event_id: &str,
        action_id: &str,
    ) -> Result<(), BridgeError> {
        if effect_token.is_empty() {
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

    fn call_root_trust(
        root: &std::path::Path,
        effect_token: &str,
        op: &'static str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, BridgeError> {
        use swarm_engine::{RootStore, TrustEffectAdmissionError as AdmErr};
        let raw =
            serde_json::to_vec(body).map_err(|_| BridgeError::TrustActionMalformed("post-body"))?;
        let store = RootStore::open(root, true).map_err(|err| BridgeError::AdmissionRefused {
            code: AdmErr::<()>::root_code_chain(&err),
        })?;
        let result = store.trust_as_principal(op, &raw, effect_token);
        let publication = result.as_ref().ok().and_then(|reply| reply.publication);
        let closed = store.close();
        let reply = match (result, closed) {
            (Ok(reply), Ok(())) => reply,
            (Ok(_), Err(_)) if publication.is_some() => {
                return Err(BridgeError::TrustStateUncertain { operation: op });
            }
            (Ok(_), Err(close_err)) => {
                return Err(BridgeError::AdmissionRefused {
                    code: AdmErr::<()>::root_code_chain(&close_err),
                });
            }
            (Err(err), close_res) => {
                if err.trust_publication().is_some() {
                    return Err(BridgeError::TrustStateUncertain { operation: op });
                }
                let primary_code = AdmErr::<()>::root_code_chain(&err);
                let code = match close_res {
                    Ok(()) => primary_code,
                    Err(cleanup) => {
                        format!("{primary_code}+{}", AdmErr::<()>::root_code_chain(&cleanup))
                    }
                };
                return Err(BridgeError::AdmissionRefused { code });
            }
        };
        serde_json::from_slice(&reply.bytes)
            .map_err(|_| BridgeError::TrustStateUncertain { operation: op })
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

    fn verify_native_session(
        service: &crate::NativeHttpService,
        authority: &crate::LocalWebAuthority,
        session_token: &str,
    ) -> Result<(), BridgeError> {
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
        Ok(())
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

    #[test]
    fn http1_parser_rejects_malformed_headers_and_validates_echoed_idempotency_key() {
        // Malformed header line lacking ':' must refuse instead of being skipped.
        let malformed = b"HTTP/1.1 200 OK\r\nNotAValidHeader\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(
            parse_http1_response(malformed).unwrap_err(),
            "http1-header-malformed"
        );
        // Empty header name or whitespace in header name (RFC 9112 §5.1) refuses.
        let empty_name = b"HTTP/1.1 200 OK\r\n: value\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(
            parse_http1_response(empty_name).unwrap_err(),
            "http1-header-malformed"
        );
        let ws_name = b"HTTP/1.1 200 OK\r\nContent-Length : 2\r\n\r\n{}";
        assert_eq!(
            parse_http1_response(ws_name).unwrap_err(),
            "http1-header-malformed"
        );
        // Signed Content-Length ('+2') is rejected per RFC 9110 §8.6.
        let signed_cl = b"HTTP/1.1 200 OK\r\nContent-Length: +2\r\n\r\n{}";
        assert_eq!(
            parse_http1_response(signed_cl).unwrap_err(),
            "http1-content-length-invalid"
        );
        // Matching echoed Idempotency-Key response header is accepted.
        let echoed_ok =
            b"HTTP/1.1 201 Created\r\nIdempotency-Key: \"k1\"\r\nContent-Length: 2\r\n\r\n{}";
        let (status, keys, body) = parse_http1_response(echoed_ok).unwrap();
        assert_eq!(status, 201);
        assert_eq!(body, b"{}");
        assert!(check_echoed_idempotency_headers("k1", &keys, false).is_ok());
        assert!(check_echoed_idempotency_headers("k1", &keys, true).is_ok());
        assert!(check_echoed_idempotency_headers("k1", &[], false).is_ok());
        assert_eq!(
            check_echoed_idempotency_headers("k1", &[], true).unwrap_err(),
            "remote-idempotency-header-missing"
        );

        // Mismatching or malformed echoed Idempotency-Key refuses as OutcomeUnknown reason.
        assert_eq!(
            check_echoed_idempotency_headers("k2", &keys, false).unwrap_err(),
            "remote-idempotency-header-mismatch"
        );
        assert_eq!(
            check_echoed_idempotency_headers("k1", &["bare-token".to_owned()], true).unwrap_err(),
            "remote-idempotency-header-mismatch"
        );
        // Duplicate echoed Idempotency-Key headers refuse.
        let dup = b"HTTP/1.1 200 OK\r\nIdempotency-Key: \"k1\"\r\nIdempotency-Key: \"k1\"\r\nContent-Length: 2\r\n\r\n{}";
        let (_, dup_keys, _) = parse_http1_response(dup).unwrap();
        assert_eq!(
            check_echoed_idempotency_headers("k1", &dup_keys, false).unwrap_err(),
            "remote-idempotency-header-duplicate"
        );
    }
}
