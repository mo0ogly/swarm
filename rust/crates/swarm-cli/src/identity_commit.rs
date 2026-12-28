//! Product CLI surface for transactional `I_COMMIT` last-use authority on
//! non-HTTP identity operations (`agent.create`, `tool.invoke`, `memory.read`,
//! `memory.summarize`, `memory.transmit`):
//! `swarm-rust trust identity-commit apply|revoke-grant|revoke-instance|admit --root ROOT --input FILE|- [--json]`.
//!
//! Security & error invariants:
//! - Strictly post-quantum: zero pre-quantum asymmetric crypto dependencies.
//! - Strict `deny_unknown_fields` on every JSON input (rejects free-text
//!   `"reason"` or extra fields before opening Root).
//! - Bearer read strictly from `SWARM_TRUST_TOKEN` and zeroized on drop.
//! - Preserves observed receipts/outcomes across `write_output` / JSON encoding
//!   (`serde_json::to_vec_pretty`) failures (`Error::OutputAfterOutcome`, mapping
//!   `ENOSPC` to `"storage_unavailable"`), exposes `trust_publication()`,
//!   traverses wrapped `CliError` and `IdentityCommitError::RefusedWithCleanup`
//!   chains via `error.typed_causes()`, and emits safe structured markers in both
//!   `--json` and text mode.

use crate::{write_output, Arguments, CliError};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    error::Error as StdError,
    fmt,
    io::{self, Write},
    path::Path,
};
use swarm_engine::{
    agent_identity_kernel::{Actor, Decision, GoTime, Request, Snapshot},
    IdentityAuthorityReceipt, IdentityCommitError, RootStore, RootStoreError,
};
use swarm_identity_contract::Scope;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Apply,
    RevokeGrant,
    RevokeInstance,
    Admit,
}

impl Op {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "apply" => Some(Self::Apply),
            "revoke-grant" => Some(Self::RevokeGrant),
            "revoke-instance" => Some(Self::RevokeInstance),
            "admit" => Some(Self::Admit),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::RevokeGrant => "revoke-grant",
            Self::RevokeInstance => "revoke-instance",
            Self::Admit => "admit",
        }
    }

    fn is_mutating(self) -> bool {
        matches!(self, Self::Apply | Self::RevokeGrant | Self::RevokeInstance)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyInput {
    snapshot: Snapshot,
    scope: Scope,
    roots: BTreeSet<String>,
    #[serde(default)]
    expected_trust_revision: Option<i64>,
    #[serde(default)]
    expected_snapshot_revision: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeGrantInput {
    grant_id: String,
    at: GoTime,
    #[serde(default)]
    expected_snapshot_revision: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeInstanceInput {
    instance_id: String,
    at: GoTime,
    #[serde(default)]
    expected_snapshot_revision: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdmitInput {
    caller_actor: Actor,
    binding_id: String,
    session_digest: String,
    request: Request,
    at: GoTime,
    #[serde(default)]
    expected_trust_revision: Option<i64>,
    #[serde(default)]
    expected_snapshot_revision: Option<i64>,
    #[serde(default)]
    previous_decision: Option<Decision>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdmitOutcome {
    pub schema_version: u8,
    pub operation: String,
    pub resource: String,
    pub grant_id: String,
    pub content_digest: String,
    pub snapshot_revision: i64,
    pub trust_revision: i64,
    pub snapshot_digest: String,
    pub admitted: bool,
    pub decision: Decision,
}

#[derive(Clone, Debug)]
pub enum CompletedOutcome {
    Authority(IdentityAuthorityReceipt),
    Admitted(AdmitOutcome),
}

impl CompletedOutcome {
    fn publication(&self) -> Option<&'static str> {
        match self {
            Self::Authority(receipt) => Some(receipt.publication),
            Self::Admitted(_) => None,
        }
    }

    fn to_json(&self, op: Op) -> serde_json::Value {
        match self {
            Self::Authority(r) => serde_json::json!({
                "schema_version": 1,
                "command": op.as_str(),
                "snapshot_revision": r.snapshot_revision,
                "snapshot_digest": r.snapshot_digest,
                "trust_revision": r.trust_revision,
                "work_id": r.work_id,
                "plan_version": r.plan_version,
                "plan_digest": r.plan_digest,
                "roots_count": r.roots_count,
                "publication": r.publication,
                "trust_mutated": true,
            }),
            Self::Admitted(a) => serde_json::json!({
                "schema_version": 1,
                "command": op.as_str(),
                "admitted": a.admitted,
                "operation": a.operation,
                "resource": a.resource,
                "grant_id": a.grant_id,
                "content_digest": a.content_digest,
                "snapshot_revision": a.snapshot_revision,
                "trust_revision": a.trust_revision,
                "snapshot_digest": a.snapshot_digest,
                "decision": a.decision,
                "trust_mutated": false,
            }),
        }
    }
}

/// Typed CLI error for `swarm-rust trust identity-commit`, preserving observed
/// receipts, publication state, and IO/close causes across output failures.
pub enum Error {
    InputInvalid {
        reason: &'static str,
    },
    RootMutation {
        op: Op,
        cause: RootStoreError,
    },
    Admit {
        cause: IdentityCommitError<AdmitOutcome>,
    },
    CloseAfterOutcome {
        op: Op,
        outcome: CompletedOutcome,
        cause: RootStoreError,
    },
    OutputAfterOutcome {
        op: Op,
        outcome: CompletedOutcome,
        cause: io::Error,
    },
}

impl Error {
    fn admit_exit_code(cause: &IdentityCommitError<AdmitOutcome>) -> u8 {
        if cause.is_trust_authorization_refusal() {
            return 4;
        }
        match cause {
            IdentityCommitError::Kernel(_)
            | IdentityCommitError::TrustRevisionMismatch { .. }
            | IdentityCommitError::SnapshotRevisionMismatch { .. }
            | IdentityCommitError::CloseFailedAfterUse { .. } => 3,
            IdentityCommitError::RefusedWithCleanup { primary, .. } => {
                Self::admit_exit_code(primary)
            }
            _ => 2,
        }
    }

    fn admit_observation(cause: &IdentityCommitError<AdmitOutcome>) -> serde_json::Value {
        match cause {
            IdentityCommitError::CloseFailedAfterUse { outcome, cause } => serde_json::json!({
                "command": "admit",
                "admitted": outcome.admitted,
                "operation": outcome.operation,
                "resource": outcome.resource,
                "grant_id": outcome.grant_id,
                "snapshot_revision": outcome.snapshot_revision,
                "trust_revision": outcome.trust_revision,
                "close_failed": true,
                "close_code": cause.code(),
                "trust_mutated": false,
            }),
            IdentityCommitError::TrustRevisionMismatch { expected, actual } => {
                serde_json::json!({
                    "command": "admit",
                    "admitted": false,
                    "expected_trust_revision": expected,
                    "actual_trust_revision": actual,
                    "trust_mutated": false,
                })
            }
            IdentityCommitError::SnapshotRevisionMismatch { expected, actual } => {
                serde_json::json!({
                    "command": "admit",
                    "admitted": false,
                    "expected_snapshot_revision": expected,
                    "actual_snapshot_revision": actual,
                    "trust_mutated": false,
                })
            }
            IdentityCommitError::RefusedWithCleanup { primary, cleanup } => {
                let mut obs = Self::admit_observation(primary);
                obs["cleanup_failed"] = serde_json::json!(true);
                obs["cleanup_code"] = serde_json::json!(cleanup.code());
                obs
            }
            other => serde_json::json!({
                "command": "admit",
                "admitted": false,
                "reason": other.code(),
                "trust_mutated": false,
            }),
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::InputInvalid { .. } => "identity-commit-input-invalid",
            Self::RootMutation { cause, .. } => {
                if matches!(cause.trust_failure(), Some(swarm_engine::TrustError::Authorization)) {
                    "authorization_required"
                } else {
                    cause.code()
                }
            }
            Self::Admit { cause } => {
                if cause.is_trust_authorization_refusal() {
                    "authorization_required"
                } else {
                    cause.code()
                }
            }
            Self::CloseAfterOutcome { .. } => "identity-commit-close-after-outcome",
            Self::OutputAfterOutcome { cause, .. } => {
                if cause.raw_os_error() == Some(28) {
                    "storage_unavailable"
                } else {
                    "identity-commit-output-failed"
                }
            }
        }
    }

    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Self::InputInvalid { .. } => 2,
            Self::RootMutation { cause, .. } => {
                if matches!(cause.trust_failure(), Some(swarm_engine::TrustError::Authorization)) {
                    4
                } else if matches!(
                    cause.code(),
                    "identity-commit-trust-revision-mismatch"
                        | "identity-commit-snapshot-revision-mismatch"
                        | "identity-commit-grant-already-revoked"
                        | "identity-commit-instance-already-revoked"
                ) {
                    3
                } else {
                    2
                }
            }
            Self::Admit { cause } => Self::admit_exit_code(cause),
            Self::CloseAfterOutcome { .. } | Self::OutputAfterOutcome { .. } => 3,
        }
    }

    pub(crate) fn trust_publication(&self) -> Option<&'static str> {
        match self {
            Self::RootMutation { cause, .. } => cause.trust_publication(),
            Self::CloseAfterOutcome { outcome, .. }
            | Self::OutputAfterOutcome { outcome, .. } => outcome.publication(),
            Self::InputInvalid { .. } | Self::Admit { .. } => None,
        }
    }

    pub(crate) fn trust_state_may_be_recorded(&self) -> bool {
        self.trust_publication().is_some()
    }

    pub(crate) fn observation(&self) -> serde_json::Value {
        match self {
            Self::InputInvalid { reason } => serde_json::json!({
                "reason": reason,
                "trust_mutated": false,
            }),
            Self::RootMutation { op, cause } => serde_json::json!({
                "command": op.as_str(),
                "reason": cause.code(),
                "trust_publication": cause.trust_publication(),
                "trust_state_may_be_recorded": cause.trust_publication().is_some(),
            }),
            Self::Admit { cause } => Self::admit_observation(cause),
            Self::CloseAfterOutcome { op, outcome, cause } => {
                let mut v = outcome.to_json(*op);
                v["close_failed"] = serde_json::json!(true);
                v["close_code"] = serde_json::json!(cause.code());
                v
            }
            Self::OutputAfterOutcome { op, outcome, cause } => {
                let mut v = outcome.to_json(*op);
                v["output_failed"] = serde_json::json!(true);
                v["io_kind"] = serde_json::json!(format!("{:?}", cause.kind()));
                if let Some(errno) = cause.raw_os_error() {
                    v["os_errno"] = serde_json::json!(errno);
                }
                v
            }
        }
    }

    pub(crate) fn message(&self, english: bool) -> String {
        let base = if english {
            format!(
                "Trust identity-commit refused ({}); inspect persisted identity authority and Trust state before retrying.",
                self.code()
            )
        } else {
            format!(
                "Engagement d’identité Trust refusé ({}) ; vérifier l’autorité d’identité persistée et l’état Trust avant toute autre action.",
                self.code()
            )
        };
        let mut markers: Vec<String> = Vec::new();
        match self {
            Self::InputInvalid { reason } => markers.push(format!("reason={reason}")),
            Self::RootMutation { op, cause } => {
                markers.push(format!("command={}", op.as_str()));
                markers.push(format!("cause={}", cause.code()));
                if let Some(pub_state) = cause.trust_publication() {
                    markers.push(format!("trust_publication={pub_state}"));
                    markers.push("trust_state_may_be_recorded=true".to_owned());
                }
            }
            Self::Admit { cause } => {
                markers.push("command=admit".to_owned());
                markers.push(format!("cause={}", cause.safe_code_chain()));
                if let IdentityCommitError::CloseFailedAfterUse { outcome, .. } = cause {
                    markers.push("admitted=true".to_owned());
                    markers.push(format!("operation={}", outcome.operation));
                    markers.push(format!("snapshot_revision={}", outcome.snapshot_revision));
                }
            }
            Self::CloseAfterOutcome { op, outcome, cause } => {
                markers.push(format!("command={}", op.as_str()));
                markers.push(format!("close_code={}", cause.code()));
                append_outcome_markers(outcome, &mut markers);
            }
            Self::OutputAfterOutcome { op, outcome, cause } => {
                markers.push(format!("command={}", op.as_str()));
                markers.push("output_failed=true".to_owned());
                markers.push(format!("io_kind={:?}", cause.kind()));
                if let Some(errno) = cause.raw_os_error() {
                    markers.push(format!("os_errno={errno}"));
                }
                append_outcome_markers(outcome, &mut markers);
            }
        }
        format!("{base} [{}]", markers.join("; "))
    }
}

fn append_outcome_markers(outcome: &CompletedOutcome, markers: &mut Vec<String>) {
    match outcome {
        CompletedOutcome::Authority(r) => {
            markers.push(format!("snapshot_revision={}", r.snapshot_revision));
            markers.push(format!("trust_revision={}", r.trust_revision));
            markers.push(format!("trust_publication={}", r.publication));
            markers.push("trust_state_may_be_recorded=true".to_owned());
        }
        CompletedOutcome::Admitted(a) => {
            markers.push("admitted=true".to_owned());
            markers.push(format!("operation={}", a.operation));
            markers.push(format!("snapshot_revision={}", a.snapshot_revision));
            markers.push(format!("trust_revision={}", a.trust_revision));
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::InputInvalid { .. } => None,
            Self::RootMutation { cause, .. } => Some(cause),
            Self::Admit { cause } => Some(cause),
            Self::CloseAfterOutcome { cause, .. } => Some(cause),
            Self::OutputAfterOutcome { cause, .. } => Some(cause),
        }
    }
}

pub(crate) fn error_links<'a>(
    e: &'a (dyn StdError + 'static),
) -> (Vec<String>, Vec<&'a (dyn StdError + 'static)>) {
    if let Some(commit) = e.downcast_ref::<IdentityCommitError<AdmitOutcome>>() {
        let mut labels = vec![commit.code().to_owned()];
        let mut children: Vec<&'a (dyn StdError + 'static)> = Vec::new();
        match commit {
            IdentityCommitError::Refused(cause) => {
                labels.push(cause.code().to_owned());
                children.push(cause);
            }
            IdentityCommitError::Kernel(cause) => {
                labels.push(cause.code().to_owned());
                children.push(cause);
            }
            IdentityCommitError::RefusedWithCleanup { primary, cleanup } => {
                labels.push(primary.code().to_owned());
                labels.push(cleanup.code().to_owned());
                children.push(primary.as_ref());
                children.push(cleanup);
            }
            IdentityCommitError::CloseFailedAfterUse { cause, .. } => {
                labels.push(cause.code().to_owned());
                children.push(cause);
            }
            IdentityCommitError::NotInitialized
            | IdentityCommitError::TrustRevisionMismatch { .. }
            | IdentityCommitError::SnapshotRevisionMismatch { .. } => {}
        }
        return (labels, children);
    }
    let Some(err) = e.downcast_ref::<Error>() else {
        return (Vec::new(), Vec::new());
    };
    let mut labels = vec![err.code().to_owned()];
    let mut children: Vec<&'a (dyn StdError + 'static)> = Vec::new();
    match err {
        Error::InputInvalid { reason } => labels.push((*reason).to_owned()),
        Error::RootMutation { cause, .. } => {
            labels.push(cause.code().to_owned());
            children.push(cause);
        }
        Error::Admit { cause } => {
            labels.push(cause.code().to_owned());
            children.push(cause);
        }
        Error::CloseAfterOutcome { cause, .. } => {
            labels.push(cause.code().to_owned());
            children.push(cause);
        }
        Error::OutputAfterOutcome { cause, .. } => {
            labels.push(format!("io-kind:{:?}", cause.kind()));
            if let Some(errno) = cause.raw_os_error() {
                labels.push(format!("os-errno:{errno}"));
            }
            children.push(cause);
        }
    }
    (labels, children)
}

fn find_error(error: &CliError) -> Option<&Error> {
    error
        .typed_causes()
        .into_iter()
        .find_map(|cause| cause.downcast_ref::<Error>())
}

pub(crate) fn error_observation(error: &CliError) -> Option<serde_json::Value> {
    find_error(error).map(Error::observation)
}

pub(crate) fn error_exit_code(error: &CliError) -> Option<u8> {
    find_error(error).map(Error::exit_code)
}

pub(crate) fn error_trust_state_may_be_recorded(error: &CliError) -> bool {
    find_error(error).is_some_and(Error::trust_state_may_be_recorded)
}

fn decode_strict<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, &'static str> {
    let mut d = serde_json::Deserializer::from_slice(raw);
    let value = T::deserialize(&mut d).map_err(|_| "identity-commit-json-invalid")?;
    d.end().map_err(|_| "identity-commit-json-invalid")?;
    Ok(value)
}

fn wrap(cause: Error, english: bool) -> CliError {
    CliError::TrustIdentityCommit {
        cause: Box::new(cause),
        english,
    }
}

fn emit_outcome(
    op: Op,
    outcome: CompletedOutcome,
    json_mode: bool,
    english: bool,
    out: &mut dyn Write,
) -> Result<u8, CliError> {
    let bytes = if json_mode {
        match serde_json::to_vec_pretty(&outcome.to_json(op)) {
            Ok(mut b) => {
                b.push(b'\n');
                b
            }
            Err(e) => {
                return Err(wrap(
                    Error::OutputAfterOutcome {
                        op,
                        outcome,
                        cause: io::Error::other(e.to_string()),
                    },
                    english,
                ));
            }
        }
    } else {
        let mut line = match &outcome {
            CompletedOutcome::Authority(r) => format!(
                "identity-commit {} ok snapshot_revision={} trust_revision={} snapshot_digest={} publication={}\n",
                op.as_str(),
                r.snapshot_revision,
                r.trust_revision,
                r.snapshot_digest,
                r.publication,
            ),
            CompletedOutcome::Admitted(a) => format!(
                "identity-commit admit ok operation={} resource={} grant_id={} snapshot_revision={} trust_revision={} request_digest={}\n",
                a.operation,
                a.resource,
                a.grant_id,
                a.snapshot_revision,
                a.trust_revision,
                a.decision.request_digest,
            ),
        };
        if !line.ends_with('\n') {
            line.push('\n');
        }
        line.into_bytes()
    };
    match write_output(out, &bytes) {
        Ok(()) => Ok(0),
        Err(CliError::Output(cause)) => Err(wrap(
            Error::OutputAfterOutcome { op, outcome, cause },
            english,
        )),
        Err(other) => Err(other),
    }
}

/// Execute `swarm-rust trust identity-commit apply|revoke-grant|revoke-instance|admit --root ROOT --input FILE|- [--json]`.
pub(crate) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let english = a.language == "en";
    if a.pos.len() != 3
        || a.server
        || !a.output.is_empty()
        || !a.task.is_empty()
        || a.phase != "delivery"
        || a.root.is_empty()
        || a.input.is_empty()
    {
        return Err(CliError::Usage);
    }
    let Some(op) = Op::parse(&a.pos[2]) else {
        return Err(CliError::Usage);
    };
    let raw = (if a.input == "-" {
        swarm_engine::read_command_document(&mut io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(&a.input))
    })
    .map_err(CliError::CommandInput)?;

    // Decode strictly BEFORE opening Root so invalid or free-text ("reason")
    // inputs are rejected with zero Root IO.
    enum ParsedInput {
        Apply(ApplyInput),
        RevokeGrant(RevokeGrantInput),
        RevokeInstance(RevokeInstanceInput),
        Admit(AdmitInput),
    }
    let parsed = match op {
        Op::Apply => ParsedInput::Apply(
            decode_strict(&raw).map_err(|reason| wrap(Error::InputInvalid { reason }, english))?,
        ),
        Op::RevokeGrant => ParsedInput::RevokeGrant(
            decode_strict(&raw).map_err(|reason| wrap(Error::InputInvalid { reason }, english))?,
        ),
        Op::RevokeInstance => ParsedInput::RevokeInstance(
            decode_strict(&raw).map_err(|reason| wrap(Error::InputInvalid { reason }, english))?,
        ),
        Op::Admit => ParsedInput::Admit(
            decode_strict(&raw).map_err(|reason| wrap(Error::InputInvalid { reason }, english))?,
        ),
    };

    let token = Zeroizing::new(std::env::var("SWARM_TRUST_TOKEN").unwrap_or_default());
    let writable = op.is_mutating();
    let store = RootStore::open(Path::new(&a.root), writable)
        .map_err(|e| CliError::Root(Box::new(e)))?;

    let outcome_result: Result<CompletedOutcome, Error> = match parsed {
        ParsedInput::Apply(input) => store
            .apply_identity_authority(
                &token,
                &input.snapshot,
                &input.scope,
                &input.roots,
                input.expected_trust_revision,
                input.expected_snapshot_revision,
            )
            .map(CompletedOutcome::Authority)
            .map_err(|cause| Error::RootMutation { op, cause }),
        ParsedInput::RevokeGrant(input) => store
            .revoke_identity_grant(
                &token,
                &input.grant_id,
                input.at,
                input.expected_snapshot_revision,
            )
            .map(CompletedOutcome::Authority)
            .map_err(|cause| Error::RootMutation { op, cause }),
        ParsedInput::RevokeInstance(input) => store
            .revoke_identity_instance(
                &token,
                &input.instance_id,
                input.at,
                input.expected_snapshot_revision,
            )
            .map(CompletedOutcome::Authority)
            .map_err(|cause| Error::RootMutation { op, cause }),
        ParsedInput::Admit(input) => store
            .with_identity_operation_admission(
                &token,
                &input.caller_actor,
                &input.binding_id,
                &input.session_digest,
                &input.request,
                input.at,
                input.expected_trust_revision,
                input.expected_snapshot_revision,
                input.previous_decision.as_ref(),
                |adm| AdmitOutcome {
                    schema_version: 1,
                    operation: adm.operation().to_owned(),
                    resource: adm.resource().to_owned(),
                    grant_id: adm.grant_id().to_owned(),
                    content_digest: adm.content_digest().to_owned(),
                    snapshot_revision: adm.snapshot_revision(),
                    trust_revision: adm.trust_revision(),
                    snapshot_digest: adm.snapshot_digest().to_owned(),
                    admitted: true,
                    decision: adm.decision().clone(),
                },
            )
            .map(CompletedOutcome::Admitted)
            .map_err(|cause| Error::Admit { cause }),
    };

    let closed = store.close();
    match (outcome_result, closed) {
        (Ok(outcome), Ok(())) => emit_outcome(op, outcome, a.json, english, out),
        (Ok(outcome), Err(cause)) => Err(wrap(
            Error::CloseAfterOutcome { op, outcome, cause },
            english,
        )),
        (Err(primary), Ok(())) => Err(wrap(primary, english)),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(wrap(primary, english)),
            cleanup: Box::new(cleanup),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_traverse_wrapped_cli_errors_without_dropping_observation() {
        let receipt = IdentityAuthorityReceipt {
            schema_version: 1,
            snapshot_revision: 2,
            snapshot_digest: "a".repeat(64),
            trust_revision: 1,
            work_id: "w-1".to_owned(),
            plan_version: 1,
            plan_digest: "b".repeat(64),
            roots_count: 1,
            publication: "recorded",
        };
        let inner = wrap(
            Error::OutputAfterOutcome {
                op: Op::RevokeGrant,
                outcome: CompletedOutcome::Authority(receipt),
                cause: io::Error::from_raw_os_error(28),
            },
            true,
        );
        let wrapped = CliError::RootCleanup {
            primary: Box::new(inner),
            cleanup: Box::new(RootStoreError::Refused("test-cleanup")),
        };
        let obs = error_observation(&wrapped).expect("wrapped observation preserved");
        assert_eq!(obs["output_failed"], serde_json::json!(true));
        assert_eq!(obs["os_errno"], serde_json::json!(28));
        assert_eq!(obs["snapshot_revision"], serde_json::json!(2));
        assert_eq!(error_exit_code(&wrapped), Some(3));
        assert!(error_trust_state_may_be_recorded(&wrapped));
        assert_eq!(wrapped.trust_publication(), Some("recorded"));

        // RefusedWithCleanup preserves BOTH primary revision/exit fields AND secondary cleanup cause.
        let refused_cleanup = wrap(
            Error::Admit {
                cause: IdentityCommitError::RefusedWithCleanup {
                    primary: Box::new(IdentityCommitError::SnapshotRevisionMismatch {
                        expected: 2,
                        actual: 3,
                    }),
                    cleanup: RootStoreError::Refused("lock-release-failed"),
                },
            },
            true,
        );
        assert_eq!(error_exit_code(&refused_cleanup), Some(3));
        let cleanup_obs = error_observation(&refused_cleanup).expect("cleanup observation");
        assert_eq!(cleanup_obs["expected_snapshot_revision"], serde_json::json!(2));
        assert_eq!(cleanup_obs["actual_snapshot_revision"], serde_json::json!(3));
        assert_eq!(cleanup_obs["cleanup_failed"], serde_json::json!(true));
        assert_eq!(cleanup_obs["cleanup_code"], serde_json::json!("lock-release-failed"));
        let safe = crate::safe_causes(&refused_cleanup);
        assert!(
            safe.iter().any(|c| c.contains("lock-release-failed")),
            "secondary cleanup cause must be preserved in safe_causes(): {safe:?}"
        );
        assert!(
            refused_cleanup
                .typed_causes()
                .iter()
                .any(|c| c.downcast_ref::<RootStoreError>().is_some_and(|r| r.code() == "lock-release-failed")),
            "secondary cleanup RootStoreError must be preserved in typed_causes()"
        );
    }
}
