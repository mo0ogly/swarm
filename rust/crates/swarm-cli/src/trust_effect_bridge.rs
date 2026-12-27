//! Local operator CLI entrypoint for the policy-governed loopback Trust
//! effect bridge (`I_COMMIT` commit-at-revision, `unknown` reconcile, and
//! read-only post-Gap-2 recovery).
//!
//! Security & configuration contract:
//! - Loopback-only (`TrustLoopbackEffectBridge::for_policy_peer`): refuses any
//!   non-loopback address pre-Root and fails closed whenever `.swarm/trust-actions.json`
//!   has no enabled `http_egress` policy or omits the target loopback port.
//! - Zero hardcoded IO timeout or fallback: timeout and `Idempotency-Key` echo
//!   enforcement come strictly from persisted `http_egress`.
//! - Strict JSON input (`#[serde(deny_unknown_fields)]`): rejects free-text
//!   fields (such as `reason`), credentials, or URLs before opening Root or TCP.
//! - `effect_token` comes exclusively from `SWARM_TRUST_TOKEN` (zeroized on
//!   drop, never accepted in argv/JSON, never rendered in output or diagnostics).
//! - Preserves observed remote outcomes (`PostRemoteMandateRevoked`,
//!   `TrustSyncFailedAfterRemote`, `TrustStateUncertain`) in structured
//!   diagnostics without ever claiming rollback or turning a denial into success.

use crate::{json_bytes, write_output, Arguments, CliError};
use serde::Deserialize;
use std::{
    fmt,
    io::{self, Write},
    net::SocketAddr,
    path::Path,
};
use swarm_web::trust_http_connector::{
    BridgeError, BridgeOutcome, RemoteEffectOutcome, TrustLoopbackEffectBridge,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BridgeOp {
    Commit,
    Reconcile,
    RecoverPostSync,
}

impl BridgeOp {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "commit" => Some(Self::Commit),
            "reconcile" => Some(Self::Reconcile),
            "recover-post-sync" => Some(Self::RecoverPostSync),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Reconcile => "reconcile",
            Self::RecoverPostSync => "recover-post-sync",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BridgeRequest {
    schema_version: u64,
    event_id: String,
    action_id: String,
    #[serde(default)]
    expected_revision: Option<i64>,
}

/// Typed, content-free error returned by `swarm-rust trust effect-bridge`.
/// Never embeds bearer tokens, raw JSON input, or remote payload bodies.
#[derive(Debug)]
pub enum Error {
    InvalidAddress,
    InvalidInput(&'static str),
    Bridge(BridgeError),
}

impl Error {
    /// Stable safe diagnostic code for CLI JSON/text output and exit mapping.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::InvalidAddress => "trust-bridge-address-invalid",
            Self::InvalidInput(_) => "trust-bridge-input-invalid",
            Self::Bridge(inner) => inner.code(),
        }
    }

    /// Exit code aligned with Swarm CLI Trust conventions:
    /// 4 = authorization/policy refusal, 3 = state/revision/revocation conflict,
    /// 2 = validation/transport/uncertain failure.
    pub(crate) fn exit_code(&self) -> u8 {
        match self.code() {
            "trust-bridge-effect-unauthorized"
            | "trust-bridge-credential-required"
            | "trust-bridge-egress-disabled"
            | "trust-bridge-egress-port-denied"
            | "trust-bridge-role-separation-conflict"
            | "trust-bridge-data-policy-denied" => 4,
            "trust-bridge-revision-changed"
            | "trust-bridge-mandate-unavailable"
            | "trust-bridge-event-already-used"
            | "trust-bridge-idempotency-conflict"
            | "trust-bridge-action-state-invalid"
            | "trust-bridge-post-remote-mandate-revoked" => 3,
            _ => 2,
        }
    }

    /// Whether the local Trust state may have been mutated despite failure
    /// (requires operator readback before any further action).
    pub(crate) fn trust_state_may_be_recorded(&self) -> bool {
        match self {
            Self::Bridge(BridgeError::TrustStateUncertain { .. }) => true,
            Self::Bridge(BridgeError::TrustSyncFailedAfterRemote { trust_code, .. }) => {
                trust_code == "trust-bridge-trust-state-uncertain"
            }
            _ => false,
        }
    }

    /// Safe structured observation attached to CLI JSON failure reports when
    /// remote/revision/revocation context is known. Never includes secrets or
    /// raw remote payloads.
    pub(crate) fn observation(&self) -> Option<serde_json::Value> {
        match self {
            Self::InvalidInput(reason) => Some(serde_json::json!({
                "reason": reason,
                "remote_io_attempted": false,
                "trust_mutated": false,
            })),
            Self::InvalidAddress => Some(serde_json::json!({
                "remote_io_attempted": false,
                "trust_mutated": false,
            })),
            Self::Bridge(BridgeError::RevisionChanged { expected, actual }) => {
                Some(serde_json::json!({
                    "expected_revision": expected,
                    "actual_revision": actual,
                    "remote_io_attempted": false,
                    "trust_mutated": false,
                }))
            }
            Self::Bridge(BridgeError::ActionStateInvalid { expected }) => {
                Some(serde_json::json!({
                    "expected_state": expected,
                    "remote_io_attempted": false,
                    "trust_mutated": false,
                }))
            }
            Self::Bridge(BridgeError::MandateUnavailable { reason }) => {
                Some(serde_json::json!({
                    "mandate_unavailable_reason": reason,
                    "remote_io_attempted": false,
                    "trust_mutated": false,
                }))
            }
            Self::Bridge(BridgeError::TrustSyncFailedAfterRemote {
                remote_outcome,
                trust_code,
            }) => Some(serde_json::json!({
                "remote_outcome": remote_outcome_json(remote_outcome),
                "trust_code": trust_code,
                "remote_io_attempted": true,
            })),
            Self::Bridge(BridgeError::PostRemoteMandateRevoked {
                remote_outcome,
                reason,
            }) => Some(serde_json::json!({
                "remote_outcome": remote_outcome_json(remote_outcome),
                "mandate_unavailable_reason": reason,
                "remote_io_attempted": true,
                "trust_mutated": false,
            })),
            Self::Bridge(BridgeError::TrustStateUncertain { operation }) => {
                Some(serde_json::json!({
                    "operation": operation,
                    "trust_state_may_be_recorded": true,
                }))
            }
            Self::Bridge(BridgeError::TrustDenied { reason }) => Some(serde_json::json!({
                "reason": reason,
            })),
            Self::Bridge(BridgeError::AdmissionRefused { code })
            | Self::Bridge(BridgeError::EffectUnauthorized { code })
            | Self::Bridge(BridgeError::TrustPreflightError { code }) => {
                Some(serde_json::json!({
                    "detail_code": code,
                    "remote_io_attempted": false,
                    "trust_mutated": false,
                }))
            }
            _ => None,
        }
    }

    pub(crate) fn message(&self, english: bool) -> String {
        if english {
            format!(
                "Trust loopback effect bridge refused ({}); inspect persisted Trust state and observed remote outcome before any further action.",
                self.code()
            )
        } else {
            format!(
                "Pont d’effet Trust loopback refusé ({}) ; vérifier l’état Trust persisté et le résultat distant observé avant toute autre action.",
                self.code()
            )
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bridge(inner) => Some(inner),
            _ => None,
        }
    }
}

/// Traverse safe diagnostic labels and typed child errors for CLI `safe_causes`
/// and `typed_causes` without formatting private payloads or credentials.
pub(crate) fn error_links<'a>(
    error: &'a (dyn std::error::Error + 'static),
) -> (Vec<String>, Vec<&'a (dyn std::error::Error + 'static)>) {
    if let Some(err) = error.downcast_ref::<Error>() {
        let mut labels = Vec::new();
        let mut children: Vec<&'a (dyn std::error::Error + 'static)> = Vec::new();
        match err {
            Error::InvalidAddress => labels.push(err.code().to_owned()),
            Error::InvalidInput(reason) => {
                labels.push(err.code().to_owned());
                labels.push((*reason).to_owned());
            }
            Error::Bridge(bridge) => {
                match bridge {
                    BridgeError::TrustSyncFailedAfterRemote { trust_code, .. } => {
                        labels.push(trust_code.clone());
                    }
                    BridgeError::AdmissionRefused { code }
                    | BridgeError::EffectUnauthorized { code }
                    | BridgeError::TrustPreflightError { code } => {
                        labels.push(code.clone());
                    }
                    _ => {}
                }
                children.push(bridge);
            }
        }
        return (labels, children);
    }
    if let Some(bridge) = error.downcast_ref::<BridgeError>() {
        let mut children: Vec<&'a (dyn std::error::Error + 'static)> = Vec::new();
        if let Some(src) = std::error::Error::source(bridge) {
            children.push(src);
        }
        return (vec![bridge.code().to_owned()], children);
    }
    (Vec::new(), Vec::new())
}

/// Extract safe `trust_effect_bridge` observation metadata from a `CliError`.
pub(crate) fn error_observation(error: &CliError) -> Option<serde_json::Value> {
    if let CliError::TrustEffectBridge { cause, .. } = error {
        return cause.observation();
    }
    None
}

/// Extract exit code override if `error` is a `TrustEffectBridge` refusal.
pub(crate) fn error_exit_code(error: &CliError) -> Option<u8> {
    if let CliError::TrustEffectBridge { cause, .. } = error {
        return Some(cause.exit_code());
    }
    None
}

/// True when `error` is a `TrustEffectBridge` failure whose Trust persistence
/// outcome is uncertain and requires readback.
pub(crate) fn error_trust_state_may_be_recorded(error: &CliError) -> bool {
    matches!(
        error,
        CliError::TrustEffectBridge { cause, .. } if cause.trust_state_may_be_recorded()
    )
}

fn remote_outcome_json(outcome: &RemoteEffectOutcome) -> serde_json::Value {
    match outcome {
        RemoteEffectOutcome::Committed {
            receipt_id,
            action_digest,
            replayed,
        } => serde_json::json!({
            "kind": "committed",
            "receipt_id": receipt_id,
            "action_digest": action_digest,
            "replayed": replayed,
        }),
        RemoteEffectOutcome::InFlightConcurrent => serde_json::json!({
            "kind": "in_flight_concurrent",
        }),
        RemoteEffectOutcome::FingerprintMismatch => serde_json::json!({
            "kind": "fingerprint_mismatch",
        }),
        RemoteEffectOutcome::HeaderRejected => serde_json::json!({
            "kind": "header_rejected",
        }),
        RemoteEffectOutcome::OutcomeUnknown { reason } => serde_json::json!({
            "kind": "outcome_unknown",
            "reason": reason,
        }),
    }
}

fn outcome_json(op: BridgeOp, outcome: &BridgeOutcome) -> serde_json::Value {
    match outcome {
        BridgeOutcome::Committed {
            action_id,
            remote_receipt_id,
            action_digest,
            replayed,
        } => serde_json::json!({
            "schema_version": 1,
            "scope": "loopback-only",
            "operation": op.as_str(),
            "outcome": "committed",
            "action_id": action_id,
            "remote_receipt_id": remote_receipt_id,
            "action_digest": action_digest,
            "replayed": replayed,
            "trust_mutated": true,
        }),
        BridgeOutcome::UnknownRecorded {
            action_id,
            action_digest,
            reason,
        } => serde_json::json!({
            "schema_version": 1,
            "scope": "loopback-only",
            "operation": op.as_str(),
            "outcome": "unknown_recorded",
            "action_id": action_id,
            "action_digest": action_digest,
            "reason": reason,
            "trust_mutated": true,
        }),
        BridgeOutcome::RemoteRefused {
            action_id,
            kind,
            trust_mutated,
        } => serde_json::json!({
            "schema_version": 1,
            "scope": "loopback-only",
            "operation": op.as_str(),
            "outcome": "remote_refused",
            "action_id": action_id,
            "kind": kind,
            "trust_mutated": trust_mutated,
        }),
        BridgeOutcome::Reconciled {
            action_id,
            remote_receipt_id,
            action_digest,
        } => serde_json::json!({
            "schema_version": 1,
            "scope": "loopback-only",
            "operation": op.as_str(),
            "outcome": "reconciled",
            "action_id": action_id,
            "remote_receipt_id": remote_receipt_id,
            "action_digest": action_digest,
            "trust_mutated": true,
        }),
        BridgeOutcome::StillUnknown {
            action_id,
            reason,
            trust_mutated,
        } => serde_json::json!({
            "schema_version": 1,
            "scope": "loopback-only",
            "operation": op.as_str(),
            "outcome": "still_unknown",
            "action_id": action_id,
            "reason": reason,
            "trust_mutated": trust_mutated,
        }),
    }
}

/// Validate CLI shape, decode bounded strict JSON input, bind the loopback-only
/// policy-governed bridge (`for_policy_peer`), execute the selected Trust
/// loopback effect bridge operation against `--root`, and flush the structured
/// JSON result. Never reads credentials from argv or JSON input; reads the
/// `effect` bearer strictly from `SWARM_TRUST_TOKEN`.
pub(crate) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 4
        || a.server
        || a.input.is_empty()
        || !a.output.is_empty()
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    let Some(op) = BridgeOp::parse(a.pos[2].as_str()) else {
        return Err(CliError::Usage);
    };
    let english = a.language == "en";
    let wrap = |cause: Error| CliError::TrustEffectBridge {
        cause: Box::new(cause),
        english,
    };

    let peer_addr: SocketAddr = a.pos[3]
        .parse()
        .map_err(|_| wrap(Error::InvalidAddress))?;
    let bridge = TrustLoopbackEffectBridge::for_policy_peer(peer_addr)
        .map_err(|err| wrap(Error::Bridge(err)))?;

    let raw = (if a.input == "-" {
        swarm_engine::read_command_document(&mut io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    })
    .map_err(CliError::CommandInput)?;

    let req: BridgeRequest = serde_json::from_slice(&raw)
        .map_err(|_| wrap(Error::InvalidInput("trust-bridge-json-invalid")))?;
    if req.schema_version != 1 {
        return Err(wrap(Error::InvalidInput("trust-bridge-schema-version-invalid")));
    }
    if op != BridgeOp::Commit && req.expected_revision.is_some() {
        return Err(wrap(Error::InvalidInput(
            "trust-bridge-expected-revision-commit-only",
        )));
    }
    if req.expected_revision.is_some_and(|rev| rev < 1) {
        return Err(wrap(Error::InvalidInput(
            "trust-bridge-expected-revision-invalid",
        )));
    }

    let token = Zeroizing::new(std::env::var("SWARM_TRUST_TOKEN").unwrap_or_default());
    let root = Path::new(&a.root);
    let outcome = match op {
        BridgeOp::Commit => bridge.commit_approved_at_revision_on_root(
            root,
            token.as_str(),
            req.event_id.as_str(),
            req.action_id.as_str(),
            req.expected_revision,
        ),
        BridgeOp::Reconcile => bridge.reconcile_unknown_on_root(
            root,
            token.as_str(),
            req.event_id.as_str(),
            req.action_id.as_str(),
        ),
        BridgeOp::RecoverPostSync => bridge.recover_approved_after_sync_failure_on_root(
            root,
            token.as_str(),
            req.event_id.as_str(),
            req.action_id.as_str(),
        ),
    }
    .map_err(|err| wrap(Error::Bridge(err)))?;

    let bytes = json_bytes(&outcome_json(op, &outcome)).map_err(CliError::Output)?;
    write_output(out, &bytes)?;
    Ok(0)
}
