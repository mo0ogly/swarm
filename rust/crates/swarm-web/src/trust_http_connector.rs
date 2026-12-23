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
