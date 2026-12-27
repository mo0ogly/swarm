//! Local operator CLI entrypoint for the policy-governed loopback Trust
//! effect bridge (`I_COMMIT` commit-at-revision, `unknown` reconcile-at-revision,
//! and read-only post-Gap-2 recovery).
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
//!   `TrustSyncFailedAfterRemote`, `TrustStateUncertain`, and
//!   `OutputAfterOutcome`) in BOTH JSON and text-mode diagnostics without ever
//!   claiming rollback or turning a denial/output failure into an empty success.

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
pub enum BridgeOp {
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

    pub(crate) fn as_str(self) -> &'static str {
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
    /// Encoding, writing, or flushing stdout failed AFTER the bridge already
    /// produced `outcome` (which may have already mutated both the loopback
    /// peer and `.swarm/trust-actions.json`). Retains the full `outcome` and
    /// underlying `io::Error` so callers never mistake a late output failure
    /// for rollback or non-execution.
    OutputAfterOutcome {
        op: BridgeOp,
        outcome: BridgeOutcome,
        cause: io::Error,
    },
}

impl Error {
    /// Stable safe diagnostic code for CLI JSON/text output and exit mapping.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::InvalidAddress => "trust-bridge-address-invalid",
            Self::InvalidInput(_) => "trust-bridge-input-invalid",
            Self::Bridge(inner) => inner.code(),
            Self::OutputAfterOutcome { cause, .. } if cause.raw_os_error() == Some(28) => {
                "storage_unavailable"
            }
            Self::OutputAfterOutcome { .. } => "trust-bridge-output-failed",
        }
    }

    /// Exit code aligned with Swarm CLI Trust conventions:
    /// 4 = authorization/policy refusal, 3 = state/revision/revocation conflict,
    /// 2 = validation/transport/output/uncertain failure.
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

    /// Known durable Trust publication label when stdout failed AFTER a
    /// mutating bridge outcome (`Committed`, `UnknownRecorded`, `Reconciled`).
    pub(crate) fn trust_publication(&self) -> Option<&'static str> {
        match self {
            Self::OutputAfterOutcome { outcome, .. } => match outcome {
                BridgeOutcome::Committed { .. } => Some("committed"),
                BridgeOutcome::UnknownRecorded { .. } => Some("unknown"),
                BridgeOutcome::Reconciled { .. } => Some("reconciled"),
                BridgeOutcome::RemoteRefused { .. } | BridgeOutcome::StillUnknown { .. } => None,
            },
            _ => None,
        }
    }

    /// Whether the local Trust state may have been mutated despite failure
    /// (requires operator readback before any further action).
    pub(crate) fn trust_state_may_be_recorded(&self) -> bool {
        match self {
            Self::OutputAfterOutcome { .. } => self.trust_publication().is_some(),
            Self::Bridge(BridgeError::TrustStateUncertain { .. }) => true,
            Self::Bridge(BridgeError::TrustSyncFailedAfterRemote { trust_code, .. }) => {
                trust_code == "trust-bridge-trust-state-uncertain"
            }
            _ => false,
        }
    }

    /// Safe structured observation attached to CLI JSON failure reports when
    /// remote/revision/revocation/output context is known. Never includes
    /// secrets or raw remote payloads.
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
            Self::OutputAfterOutcome { op, outcome, .. } => {
                let mut obs = outcome_json(*op, outcome);
                obs["output_failed"] = serde_json::json!(true);
                obs["remote_io_attempted"] = serde_json::json!(true);
                Some(obs)
            }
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

    /// Localized safe human diagnostic for text mode (when `--json` is
    /// omitted). Retains safe structured post-remote, publication, and
    /// uncertainty markers without exposing credentials or raw payloads.
    pub(crate) fn message(&self, english: bool) -> String {
        let base = if english {
            format!(
                "Trust loopback effect bridge refused ({}); inspect persisted Trust state and observed remote outcome before any further action.",
                self.code()
            )
        } else {
            format!(
                "Pont d’effet Trust loopback refusé ({}) ; vérifier l’état Trust persisté et le résultat distant observé avant toute autre action.",
                self.code()
            )
        };
        let detail = match self {
            Self::Bridge(BridgeError::PostRemoteMandateRevoked {
                remote_outcome,
                reason,
            }) => Some(format!(
                "remote_outcome={}; mandate_unavailable_reason={reason}; trust_mutated=false",
                remote_outcome_summary(remote_outcome)
            )),
            Self::Bridge(BridgeError::TrustSyncFailedAfterRemote {
                remote_outcome,
                trust_code,
            }) => {
                let mut s = format!(
                    "remote_outcome={}; trust_code={trust_code}",
                    remote_outcome_summary(remote_outcome)
                );
                if self.trust_state_may_be_recorded() {
                    s.push_str("; trust_state_may_be_recorded=true");
                }
                Some(s)
            }
            Self::Bridge(BridgeError::TrustStateUncertain { operation }) => Some(format!(
                "operation={operation}; trust_state_may_be_recorded=true"
            )),
            Self::Bridge(BridgeError::RevisionChanged { expected, actual }) => {
                Some(format!("expected_revision={expected}; actual_revision={actual}; trust_mutated=false"))
            }
            Self::Bridge(BridgeError::MandateUnavailable { reason }) => {
                Some(format!("mandate_unavailable_reason={reason}; trust_mutated=false"))
            }
            Self::OutputAfterOutcome { op, outcome, cause } => {
                let mut s = format!(
                    "operation={}; {}; io_kind={:?}",
                    op.as_str(),
                    outcome_summary(outcome),
                    cause.kind()
                );
                if let Some(errno) = cause.raw_os_error() {
                    s.push_str(&format!("; os_errno={errno}"));
                }
                if let Some(pub_state) = self.trust_publication() {
                    s.push_str(&format!(
                        "; trust_publication={pub_state}; trust_state_may_be_recorded=true"
                    ));
                }
                Some(s)
            }
            _ => None,
        };
        match detail {
            Some(extra) => format!("{base} [{extra}]"),
            None => base,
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
            Self::OutputAfterOutcome { cause, .. } => Some(cause),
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
            Error::OutputAfterOutcome { cause, .. } => {
                labels.push(err.code().to_owned());
                children.push(cause);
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

fn find_bridge_error(error: &CliError) -> Option<&Error> {
    error
        .typed_causes()
        .into_iter()
        .find_map(|cause| cause.downcast_ref::<Error>())
}

/// Extract safe `trust_effect_bridge` observation metadata through any outer
/// `CliError` wrapper (`TrustPublication`, `RootCleanup`, `AuxiliaryState`, etc.).
pub(crate) fn error_observation(error: &CliError) -> Option<serde_json::Value> {
    find_bridge_error(error).and_then(Error::observation)
}

/// Extract exit code override through any outer `CliError` wrapper when a
/// `TrustEffectBridge` refusal is present in the typed cause chain.
pub(crate) fn error_exit_code(error: &CliError) -> Option<u8> {
    find_bridge_error(error).map(Error::exit_code)
}

/// True when any `TrustEffectBridge` cause in the typed wrapper chain reports
/// recorded or uncertain local Trust persistence requiring readback.
pub(crate) fn error_trust_state_may_be_recorded(error: &CliError) -> bool {
    find_bridge_error(error).is_some_and(Error::trust_state_may_be_recorded)
}

fn remote_outcome_summary(outcome: &RemoteEffectOutcome) -> String {
    match outcome {
        RemoteEffectOutcome::Committed {
            receipt_id,
            replayed,
            ..
        } => format!("committed(receipt_id={receipt_id},replayed={replayed})"),
        RemoteEffectOutcome::InFlightConcurrent => "in_flight_concurrent".to_owned(),
        RemoteEffectOutcome::FingerprintMismatch => "fingerprint_mismatch".to_owned(),
        RemoteEffectOutcome::HeaderRejected => "header_rejected".to_owned(),
        RemoteEffectOutcome::OutcomeUnknown { reason } => format!("outcome_unknown({reason})"),
    }
}

fn outcome_summary(outcome: &BridgeOutcome) -> String {
    match outcome {
        BridgeOutcome::Committed {
            action_id,
            remote_receipt_id,
            replayed,
            ..
        } => format!(
            "outcome=committed; action_id={action_id}; receipt_id={remote_receipt_id}; replayed={replayed}; trust_mutated=true"
        ),
        BridgeOutcome::UnknownRecorded {
            action_id, reason, ..
        } => format!(
            "outcome=unknown_recorded; action_id={action_id}; reason={reason}; trust_mutated=true"
        ),
        BridgeOutcome::RemoteRefused {
            action_id,
            kind,
            trust_mutated,
        } => format!(
            "outcome=remote_refused; action_id={action_id}; kind={kind}; trust_mutated={trust_mutated}"
        ),
        BridgeOutcome::Reconciled {
            action_id,
            remote_receipt_id,
            ..
        } => format!(
            "outcome=reconciled; action_id={action_id}; receipt_id={remote_receipt_id}; trust_mutated=true"
        ),
        BridgeOutcome::StillUnknown {
            action_id,
            reason,
            trust_mutated,
        } => format!(
            "outcome=still_unknown; action_id={action_id}; reason={reason}; trust_mutated={trust_mutated}"
        ),
    }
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
/// `effect` bearer strictly from `SWARM_TRUST_TOKEN`. Any output/flush failure
/// after a completed bridge outcome preserves the exact observed outcome and
/// Trust publication state inside [`Error::OutputAfterOutcome`].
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
        return Err(wrap(Error::InvalidInput(
            "trust-bridge-schema-version-invalid",
        )));
    }
    if op == BridgeOp::RecoverPostSync && req.expected_revision.is_some() {
        return Err(wrap(Error::InvalidInput(
            "trust-bridge-expected-revision-unsupported",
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
        BridgeOp::Reconcile => bridge.reconcile_unknown_at_revision_on_root(
            root,
            token.as_str(),
            req.event_id.as_str(),
            req.action_id.as_str(),
            req.expected_revision,
        ),
        BridgeOp::RecoverPostSync => bridge.recover_approved_after_sync_failure_on_root(
            root,
            token.as_str(),
            req.event_id.as_str(),
            req.action_id.as_str(),
        ),
    }
    .map_err(|err| wrap(Error::Bridge(err)))?;

    let bytes = match json_bytes(&outcome_json(op, &outcome)) {
        Ok(bytes) => bytes,
        Err(cause) => {
            return Err(wrap(Error::OutputAfterOutcome { op, outcome, cause }));
        }
    };
    if let Err(CliError::Output(cause)) = write_output(out, &bytes) {
        return Err(wrap(Error::OutputAfterOutcome { op, outcome, cause }));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_traverse_wrapped_cli_errors_without_dropping_observation() {
        let inner = CliError::TrustEffectBridge {
            cause: Box::new(Error::Bridge(BridgeError::PostRemoteMandateRevoked {
                remote_outcome: RemoteEffectOutcome::Committed {
                    receipt_id: "rcpt-wrap-1".to_owned(),
                    action_digest:
                        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                            .to_owned(),
                    replayed: true,
                },
                reason: "mandat révoqué".to_owned(),
            })),
            english: false,
        };
        let wrapped = CliError::TrustPublication {
            primary: Box::new(inner),
            publication: "approved",
        };
        assert_eq!(error_exit_code(&wrapped), Some(3));
        let obs = error_observation(&wrapped).expect("wrapped observation preserved");
        assert_eq!(obs["remote_outcome"]["receipt_id"], "rcpt-wrap-1");
        assert_eq!(obs["trust_mutated"], false);

        let out_err = CliError::TrustPublication {
            primary: Box::new(CliError::TrustEffectBridge {
                cause: Box::new(Error::OutputAfterOutcome {
                    op: BridgeOp::Commit,
                    outcome: BridgeOutcome::Committed {
                        action_id: "act-1".to_owned(),
                        remote_receipt_id: "rcpt-out-1".to_owned(),
                        action_digest:
                            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                                .to_owned(),
                        replayed: false,
                    },
                    cause: io::Error::from_raw_os_error(28),
                }),
                english: true,
            }),
            publication: "committed",
        };
        assert_eq!(out_err.code(), "storage_unavailable");
        assert!(error_trust_state_may_be_recorded(&out_err));
        let obs2 = error_observation(&out_err).expect("output observation preserved");
        assert_eq!(obs2["remote_receipt_id"], "rcpt-out-1");
        assert_eq!(obs2["output_failed"], true);
    }
}
