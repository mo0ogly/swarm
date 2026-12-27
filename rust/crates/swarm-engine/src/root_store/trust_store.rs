//! Descriptor-bound trust transactions; no provider, process launch or hidden retry.
use super::{absent, finished, RootStore, RootStoreError as R};
use crate::{
    trust::{self, state::State, TrustError as E},
    TrustReply,
};
use time::OffsetDateTime;
use crate::trust::authentication::Source;
pub(super) const STATE: &str = "trust-actions.json";
const KEY: &str = "trust-actions-proof.key";
pub(super) const MAX_STATE: usize = 8 * 1024 * 1024;
fn failure(e: E) -> R {
    R::Trust(Box::new(e))
}
fn retained(e: R, publication: Option<&'static str>) -> R {
    match publication {
        Some(publication) => R::TrustPublished {
            primary: Box::new(e),
            publication,
        },
        None => e,
    }
}
/// Immutable last-use admission witness derived strictly from validated
/// persisted Trust state under a held shared `trust-actions.lock` reservation.
///
/// Purpose: supply the exact authorized operation, resource, policy revision
/// and action bindings to an effect sink without relying on unlocked pre-reads
/// or free-text justifications. It carries no `reason` field, no credential,
/// no serde constructor and no public initializer, so callers cannot forge or
/// override authority.
///
/// Authority freshness (not the Rust lifetime of this `Clone` value) is
/// confined to the synchronous callback of
/// [`RootStore::with_trust_effect_admission`]: callers must not persist or reuse
/// a cloned witness after `sink` returns and the shared lock is released.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustEffectAdmission {
    action_id: String,
    mandate_id: String,
    operation: &'static str,
    resource: String,
    policy_revision: i64,
    mandate_version: i64,
    content_digest: String,
    idempotency_key: String,
    connector_id: &'static str,
    amount_minor: i64,
    currency: String,
    beneficiary: String,
}

impl TrustEffectAdmission {
    /// Stored Trust action identifier verified as `approved`.
    pub fn action_id(&self) -> &str {
        &self.action_id
    }
    /// Mandate identifier verified active (including full delegation chain).
    pub fn mandate_id(&self) -> &str {
        &self.mandate_id
    }
    /// Protocol operation derived from the bound connector (`settle` or `grant-access`).
    pub fn operation(&self) -> &'static str {
        self.operation
    }
    /// Exact resource verified against both action and mandate.
    pub fn resource(&self) -> &str {
        &self.resource
    }
    /// Persisted Trust configuration revision observed under the held reservation.
    pub fn policy_revision(&self) -> i64 {
        self.policy_revision
    }
    /// Persisted mandate version observed under the held reservation.
    pub fn mandate_version(&self) -> i64 {
        self.mandate_version
    }
    /// Canonical action content digest verified by `bound_action`.
    pub fn content_digest(&self) -> &str {
        &self.content_digest
    }
    /// Stored business idempotency key verified absent from `connector_receipts`.
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }
    /// Fixed bound connector identifier (`local-ledger-simulation` or `local-access-simulation`).
    pub fn connector_id(&self) -> &'static str {
        self.connector_id
    }
    /// Authorized minor monetary amount (0 for access connector).
    pub fn amount_minor(&self) -> i64 {
        self.amount_minor
    }
    /// Authorized ISO currency code (empty for access connector).
    pub fn currency(&self) -> &str {
        &self.currency
    }
    /// Authorized beneficiary identifier (empty for access connector).
    pub fn beneficiary(&self) -> &str {
        &self.beneficiary
    }
}

/// Recursively collect leaf safe diagnostic codes from `RootStoreError` without
/// collapsing `RootStoreError::Cleanup` to `"root-cleanup"` or exposing private text.
fn push_root_codes(err: &R, out: &mut Vec<&'static str>) {
    match err {
        R::Cleanup { primary, cleanup } => {
            if let Some(primary) = primary {
                push_root_codes(primary, out);
            }
            push_root_codes(cleanup, out);
        }
        R::Refused(code) => out.push(code),
        other => out.push(other.code()),
    }
}

/// Typed outcome of [`RootStore::with_trust_effect_admission`].
///
/// Every variant except [`Self::CloseFailedAfterUse`] guarantees the effect
/// sink callback was NEVER invoked (zero external IO). [`Self::RefusedWithCleanup`]
/// preserves both the exact typed pre-sink refusal and secondary reservation/Root
/// close errors instead of collapsing them to `"root-cleanup"`. When the
/// callback did execute and lock/Root release subsequently failed,
/// [`Self::CloseFailedAfterUse`] retains the exact callback `outcome` alongside
/// the storage cleanup cause so callers never confuse a possibly-executed effect
/// with a pre-IO refusal.
pub enum TrustEffectAdmissionError<T> {
    /// Storage, authentication, Biba, chain, separation, binding or policy refusal before sink invocation.
    Refused(R),
    /// Requested action ID does not exist in persisted Trust state (sink not called).
    ActionNotFound,
    /// Stored action is not currently `approved` (sink not called).
    ActionStateInvalid { actual: String },
    /// Observed persisted Trust revision differs from the caller's contract-read revision (sink not called).
    RevisionMismatch { expected: i64, actual: i64 },
    /// Bound mandate (or an ancestor in its delegation chain) is unavailable at last use (sink not called).
    MandateUnavailable { reason: String },
    /// A pre-sink refusal blocked `sink` (zero external IO), then closing the
    /// reservation or Root also failed. Both typed `primary` and `cleanup` survive.
    RefusedWithCleanup {
        primary: Box<TrustEffectAdmissionError<T>>,
        cleanup: R,
    },
    /// Sink callback ran and produced `outcome`, then releasing the reservation or Root failed.
    CloseFailedAfterUse { outcome: T, cause: R },
}

impl<T> TrustEffectAdmissionError<T> {
    /// Stable safe diagnostic code family containing no credential or private payload.
    /// Maps `Refused(RootStoreError::Cleanup { .. })` to `"trust-effect-refused-with-cleanup"`
    /// rather than collapsing to `"root-cleanup"`; call [`Self::safe_code_chain`]
    /// to inspect every primary and secondary leaf code joined with `"+"`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(R::Cleanup { .. }) => "trust-effect-refused-with-cleanup",
            Self::Refused(err) => err.code(),
            Self::ActionNotFound => "trust-effect-action-not-found",
            Self::ActionStateInvalid { .. } => "trust-effect-action-state-invalid",
            Self::RevisionMismatch { .. } => "trust-effect-revision-mismatch",
            Self::MandateUnavailable { .. } => "trust-effect-mandate-unavailable",
            Self::RefusedWithCleanup { .. } => "trust-effect-refused-with-cleanup",
            Self::CloseFailedAfterUse { .. } => "trust-effect-close-after-use",
        }
    }

    /// Return `true` only when `err` is an explicit `TrustError::Authorization`
    /// refusal (not storage, conflict, integrity, data-policy, or cleanup).
    pub fn is_authorization_refusal(err: &R) -> bool {
        matches!(err, R::Trust(inner) if matches!(inner.as_ref(), E::Authorization))
    }

    /// Join every leaf safe diagnostic code inside `err` (recursing through
    /// `RootStoreError::Cleanup`) with `"+"`; never collapses to `"root-cleanup"`.
    pub fn root_code_chain(err: &R) -> String {
        let mut codes = Vec::new();
        push_root_codes(err, &mut codes);
        codes.join("+")
    }

    /// Join primary and cleanup leaf safe diagnostic codes with `"+"`.
    /// Never formats `outcome`, credentials, tokens, or nested private SQL/OS messages.
    pub fn safe_code_chain(&self) -> String {
        match self {
            Self::Refused(err) => Self::root_code_chain(err),
            Self::ActionNotFound
            | Self::ActionStateInvalid { .. }
            | Self::RevisionMismatch { .. }
            | Self::MandateUnavailable { .. } => self.code().to_owned(),
            Self::RefusedWithCleanup { primary, cleanup } => {
                format!(
                    "{}+{}",
                    primary.safe_code_chain(),
                    Self::root_code_chain(cleanup)
                )
            }
            Self::CloseFailedAfterUse { cause, .. } => {
                format!("{}+{}", self.code(), Self::root_code_chain(cause))
            }
        }
    }
}

impl<T> std::fmt::Display for TrustEffectAdmissionError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.safe_code_chain())
    }
}

impl<T> std::fmt::Debug for TrustEffectAdmissionError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.safe_code_chain())
    }
}

/// Standard error traversal for [`TrustEffectAdmissionError`].
/// `source()` walks primary/storage causes while [`Self::safe_code_chain`]
/// retains both primary and secondary cleanup codes (including nested
/// `RootStoreError::Cleanup` causes that single-link `source()` cannot list).
impl<T: 'static> std::error::Error for TrustEffectAdmissionError<T> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(err) => Some(err),
            Self::RefusedWithCleanup { primary, .. } => Some(primary.as_ref()),
            Self::CloseFailedAfterUse { cause, .. } => Some(cause),
            Self::ActionNotFound
            | Self::ActionStateInvalid { .. }
            | Self::RevisionMismatch { .. }
            | Self::MandateUnavailable { .. } => None,
        }
    }
}

/// Verify that `token` authenticates a current, non-disabled local Trust
/// identity holding role `effect` with Biba invoke clearance at `I2`.
/// Shared by `trust_check_effect_authority` and `with_trust_effect_admission`.
fn verify_effect_actor(st: &State, token: &str) -> Result<trust::authentication::Actor, R> {
    let actor = trust::operations::authenticated(st, Source::Local(token)).map_err(failure)?;
    if !trust::operations::role(&actor, "effect") {
        return Err(failure(E::Authorization));
    }
    trust::operations::access(&actor, 2, crate::biba::BibaAccess::Invoke).map_err(failure)?;
    Ok(actor)
}

impl RootStore {
    /// Read-only preflight checking that `token` authenticates a current,
    /// non-disabled Trust identity holding the `effect` role with Biba invoke
    /// clearance (`I2` or `I3`). Bound to the opened Root under a shared Trust
    /// reservation; performs no mutation and grants no effect authority by
    /// itself (the authoritative `commit` transition repeats full checks).
    pub fn trust_check_effect_authority(&self, token: &str) -> Result<(), R> {
        let initial = self.instance()?;
        let reservation = self.directory.reserve_trust(false).map_err(R::Storage)?;
        let result = (|| {
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            let st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes).map_err(failure)?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(R::Storage(e)),
            };
            st.validate().map_err(failure)?;
            st.require_supported().map_err(failure)?;
            verify_effect_actor(&st, token).map(|_| ())
        })();
        finished(result, reservation.close().map_err(R::Storage))
    }

    /// Execute one bounded external effect sink under a held shared Trust
    /// reservation (`reserve_trust(false)`) after revalidating the full last-use
    /// authority contract on the opened Root.
    ///
    /// Inputs: `token` (local bearer with `effect` role and Biba I2+ Invoke),
    /// `action_id` (validated identifier), optional `expected_revision` (the
    /// Trust configuration revision observed when the caller read the contract,
    /// refusing drift before the sink runs), and synchronous `sink`.
    ///
    /// Check order under the held shared flock (excluding concurrent
    /// `mandate-revoke` and `config-apply` exclusive writers until `sink`
    /// returns, while allowing concurrent shared checks for independent tasks):
    /// physical Root instance, `trust-actions.json` decode/validate/supported,
    /// **`verify_effect_actor(token)` BEFORE `expected_revision`** (so
    /// unauthenticated callers never probe `st.revision`), `expected_revision`,
    /// `action.state == "approved"`, `proof::verify_chain`, `native_admission`,
    /// `separation::conflict`, `bound_action` (re-deriving action/mandate digests
    /// and matching operation, resource, currency, beneficiary, amount and
    /// connector), `data_policy::action_admission`, absence of conflicting
    /// `connector_receipts`, matching approval evidence and separation of
    /// duties, and `active` mandate freshness including full delegation
    /// ancestry. Only then is [`TrustEffectAdmission`] constructed strictly
    /// from validated stored bytes (never caller-supplied justifications) and
    /// passed to `sink(&admission)`.
    ///
    /// Errors: any pre-sink failure returns without invoking `sink`. Secondary
    /// lock-release failures after a pre-sink refusal return
    /// [`TrustEffectAdmissionError::RefusedWithCleanup`], retaining both the
    /// typed primary refusal and the cleanup cause. If releasing the shared
    /// lock fails after `sink` ran,
    /// [`TrustEffectAdmissionError::CloseFailedAfterUse`] preserves `outcome`
    /// alongside the storage cause.
    ///
    /// Re-entrancy and limits: `sink` MUST NOT call an exclusive Trust writer
    /// (`reserve_trust(true)`) on the same Root, or the shared `flock` would
    /// deadlock. Holds a shared lock, not a cross-store distributed
    /// transaction: callers performing a subsequent durable `commit` (exclusive
    /// lock) must handle a revocation arriving between lock release and `commit`
    /// as a post-remote sync error, never as an inferred rollback. Same-UID
    /// malicious writers remain outside OS confinement.
    pub fn with_trust_effect_admission<T, F>(
        &self,
        token: &str,
        action_id: &str,
        expected_revision: Option<i64>,
        sink: F,
    ) -> Result<T, TrustEffectAdmissionError<T>>
    where
        F: FnOnce(&TrustEffectAdmission) -> T,
    {
        if !swarm_identity_contract::name(action_id.as_bytes()) {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                "action_id invalide",
            ))));
        }
        let initial = self.instance().map_err(TrustEffectAdmissionError::Refused)?;
        let reservation = self
            .directory
            .reserve_trust(false)
            .map_err(|e| TrustEffectAdmissionError::Refused(R::Storage(e)))?;
        let admission_result: Result<TrustEffectAdmission, TrustEffectAdmissionError<T>> = (|| {
            if self.instance().map_err(TrustEffectAdmissionError::Refused)? != initial {
                return Err(TrustEffectAdmissionError::Refused(R::Refused(
                    "root-instance-changed",
                )));
            }
            let st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes)
                    .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(TrustEffectAdmissionError::Refused(R::Storage(e))),
            };
            st.validate()
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            st.require_supported()
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            // Authenticate BEFORE checking expected_revision so unauthenticated
            // callers can never probe the persisted revision number.
            let actor = verify_effect_actor(&st, token)
                .map_err(TrustEffectAdmissionError::Refused)?;
            if let Some(expected) = expected_revision {
                if st.revision != expected {
                    return Err(TrustEffectAdmissionError::RevisionMismatch {
                        expected,
                        actual: st.revision,
                    });
                }
            }
            let action = st
                .actions
                .get(action_id)
                .ok_or(TrustEffectAdmissionError::ActionNotFound)?;
            let actual_state = trust::operations::text(action, "state");
            if actual_state != "approved" {
                return Err(TrustEffectAdmissionError::ActionStateInvalid {
                    actual: actual_state.to_owned(),
                });
            }
            let exported = trust::proof::export(&st)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            trust::proof::verify_chain(&exported)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            let now = OffsetDateTime::now_utc();
            let mut cmd: trust::command::Command = swarm_wire_json::decode(b"{}")
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e.into())))?;
            cmd.action_id = action_id.to_owned();
            trust::operations::native_admission(&st, "commit", &cmd, &actor, now)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            if trust::separation::conflict(&st, "commit", &cmd, &actor)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?
            {
                return Err(TrustEffectAdmissionError::Refused(failure(E::Authorization)));
            }
            trust::operations::bound_action(&st, action)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            trust::data_policy::action_admission(&st, "commit", action_id)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            let key = trust::operations::text(action, "idempotency_key");
            if !swarm_identity_contract::name(key.as_bytes()) {
                return Err(TrustEffectAdmissionError::Refused(failure(E::Integrity(
                    "trust-idempotency-key-invalid",
                ))));
            }
            if st.connector_receipts.contains_key(key) {
                return Err(TrustEffectAdmissionError::Refused(failure(E::Conflict(
                    "idempotency_conflict",
                ))));
            }
            let content_digest = trust::operations::text(action, "content_digest");
            if !swarm_identity_contract::digest(content_digest.as_bytes()) {
                return Err(TrustEffectAdmissionError::Refused(failure(E::Integrity(
                    "trust-content-digest-invalid",
                ))));
            }
            let approver = trust::operations::text(action, "approver");
            let requester = trust::operations::text(action, "requester");
            let has_approval = st.evidence.iter().any(|e| {
                e.kind == "approve"
                    && e.object_id == action_id
                    && e.content_digest == content_digest
                    && e.actor == approver
                    && e.result == "approved"
            });
            if !has_approval
                || approver.is_empty()
                || (st.policy.require_separation && approver == requester)
            {
                return Err(TrustEffectAdmissionError::Refused(failure(E::Authorization)));
            }
            let mandate_id = trust::operations::text(action, "mandate_id");
            let inactive_reason = trust::operations::active(&st, mandate_id, now)
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            if !inactive_reason.is_empty() {
                return Err(TrustEffectAdmissionError::MandateUnavailable {
                    reason: inactive_reason,
                });
            }
            let mandate = st.mandates.get(mandate_id).ok_or_else(|| {
                TrustEffectAdmissionError::Refused(failure(E::Integrity("trust-mandate-missing")))
            })?;
            let connector_id = match action
                .get("connector")
                .filter(|v| !v.is_null())
                .map(|c| trust::operations::text(c, "id"))
            {
                None | Some("local-ledger-simulation") => "local-ledger-simulation",
                Some("local-access-simulation") => "local-access-simulation",
                Some(_) => {
                    return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                        "connecteur simulé inconnu ou paramètres invalides",
                    ))));
                }
            };
            let operation = if connector_id == "local-access-simulation" {
                "grant-access"
            } else {
                "settle"
            };
            Ok(TrustEffectAdmission {
                action_id: action_id.to_owned(),
                mandate_id: mandate_id.to_owned(),
                operation,
                resource: trust::operations::text(action, "resource").to_owned(),
                policy_revision: st.revision,
                mandate_version: trust::operations::number(mandate, "version"),
                content_digest: content_digest.to_owned(),
                idempotency_key: key.to_owned(),
                connector_id,
                amount_minor: trust::operations::number(action, "amount_minor"),
                currency: trust::operations::text(action, "currency").to_owned(),
                beneficiary: trust::operations::text(action, "beneficiary").to_owned(),
            })
        })();
        let admission = match admission_result {
            Ok(value) => value,
            Err(primary) => match reservation.close() {
                Ok(()) => return Err(primary),
                Err(cleanup) => {
                    return Err(TrustEffectAdmissionError::RefusedWithCleanup {
                        primary: Box::new(primary),
                        cleanup: R::Storage(cleanup),
                    });
                }
            },
        };
        let outcome = sink(&admission);
        match reservation.close() {
            Ok(()) => Ok(outcome),
            Err(cause) => Err(TrustEffectAdmissionError::CloseFailedAfterUse {
                outcome,
                cause: R::Storage(cause),
            }),
        }
    }

    /// Execute one bounded loopback-bridge `commit` sink under a held shared
    /// Trust reservation (`reserve_trust(false)`), combining PR #303's full
    /// `preflight_effect_bridge` predicates (`event_id` unused, `role_separation`,
    /// `data_policy`, `bound_action`, `native_admission`, `active`, approvals,
    /// `local-ledger-simulation` connector, receipt absence) with H05-Geoffrey-Swarm-R1's
    /// auth-before-revision `expected_revision` check and held-lock sink barrier.
    ///
    /// Re-entrancy and limits: `sink` MUST NOT re-enter Trust with an exclusive
    /// writer (`reserve_trust(true)`) on the same Root (self-deadlock on held
    /// shared `flock`). Secondary close errors after a refusal return
    /// [`TrustEffectAdmissionError::RefusedWithCleanup`]; close errors after
    /// `sink` ran return [`TrustEffectAdmissionError::CloseFailedAfterUse`]
    /// retaining `outcome`.
    pub fn with_trust_effect_bridge_commit<T, F>(
        &self,
        token: &str,
        action_id: &str,
        event_id: &str,
        expected_revision: Option<i64>,
        sink: F,
    ) -> Result<
        Result<T, trust::TrustBridgePreflightRefusal>,
        TrustEffectAdmissionError<Result<T, trust::TrustBridgePreflightRefusal>>,
    >
    where
        F: FnOnce(&trust::TrustBridgePreflight) -> T,
    {
        self.with_trust_effect_bridge_commit_for_port(
            token,
            action_id,
            event_id,
            expected_revision,
            None,
            false,
            sink,
        )
    }

    /// Execute one bounded loopback-bridge `commit` sink under a held shared
    /// Trust reservation (`reserve_trust(false)`), combining full preflight,
    /// auth-before-revision `expected_revision`, and persisted `http_egress`
    /// enablement + loopback port allowlist checks before invoking `sink`.
    pub fn with_trust_effect_bridge_commit_for_port<T, F>(
        &self,
        token: &str,
        action_id: &str,
        event_id: &str,
        expected_revision: Option<i64>,
        peer_port: Option<u16>,
        require_configured_egress: bool,
        sink: F,
    ) -> Result<
        Result<T, trust::TrustBridgePreflightRefusal>,
        TrustEffectAdmissionError<Result<T, trust::TrustBridgePreflightRefusal>>,
    >
    where
        F: FnOnce(&trust::TrustBridgePreflight) -> T,
    {
        self.with_trust_effect_bridge_operation_for_port(
            "commit",
            token,
            action_id,
            event_id,
            expected_revision,
            peer_port,
            require_configured_egress,
            sink,
        )
    }

    /// Execute one bounded loopback-bridge `reconcile` sink (`GET /receipts/{key}`)
    /// under a held shared Trust reservation (`reserve_trust(false)`), combining
    /// auth-before-revision `expected_revision`, full `"reconcile"` preflight
    /// (`state == "unknown"`, matching connector receipt, elapsed
    /// `unknown_reconcile_seconds` cooldown, unused `event_id`), and persisted
    /// `http_egress` enablement + loopback port allowlist checks before invoking
    /// `sink`.
    ///
    /// Re-entrancy and limits: `sink` MUST NOT re-enter Trust with an exclusive
    /// writer (`reserve_trust(true)`) on the same Root (self-deadlock on held
    /// shared `flock`). Secondary close errors after a refusal return
    /// [`TrustEffectAdmissionError::RefusedWithCleanup`]; close errors after
    /// `sink` ran return [`TrustEffectAdmissionError::CloseFailedAfterUse`]
    /// retaining `outcome`.
    pub fn with_trust_effect_bridge_reconcile_for_port<T, F>(
        &self,
        token: &str,
        action_id: &str,
        event_id: &str,
        expected_revision: Option<i64>,
        peer_port: Option<u16>,
        require_configured_egress: bool,
        sink: F,
    ) -> Result<
        Result<T, trust::TrustBridgePreflightRefusal>,
        TrustEffectAdmissionError<Result<T, trust::TrustBridgePreflightRefusal>>,
    >
    where
        F: FnOnce(&trust::TrustBridgePreflight) -> T,
    {
        self.with_trust_effect_bridge_operation_for_port(
            "reconcile",
            token,
            action_id,
            event_id,
            expected_revision,
            peer_port,
            require_configured_egress,
            sink,
        )
    }

    fn with_trust_effect_bridge_operation_for_port<T, F>(
        &self,
        operation: &str,
        token: &str,
        action_id: &str,
        event_id: &str,
        expected_revision: Option<i64>,
        peer_port: Option<u16>,
        require_configured_egress: bool,
        sink: F,
    ) -> Result<
        Result<T, trust::TrustBridgePreflightRefusal>,
        TrustEffectAdmissionError<Result<T, trust::TrustBridgePreflightRefusal>>,
    >
    where
        F: FnOnce(&trust::TrustBridgePreflight) -> T,
    {
        type BridgeErr<T> =
            TrustEffectAdmissionError<Result<T, trust::TrustBridgePreflightRefusal>>;
        if !matches!(operation, "commit" | "reconcile") {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Unsupported(
                "trust-bridge-operation-unsupported",
            ))));
        }
        if !swarm_identity_contract::name(action_id.as_bytes()) {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                "action_id invalide",
            ))));
        }
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                "event_id invalide",
            ))));
        }
        let initial = self.instance().map_err(TrustEffectAdmissionError::Refused)?;
        let reservation = self
            .directory
            .reserve_trust(false)
            .map_err(|e| TrustEffectAdmissionError::Refused(R::Storage(e)))?;
        let preflight_result: Result<
            Result<trust::TrustBridgePreflight, trust::TrustBridgePreflightRefusal>,
            BridgeErr<T>,
        > = (|| {
            if self.instance().map_err(TrustEffectAdmissionError::Refused)? != initial {
                return Err(TrustEffectAdmissionError::Refused(R::Refused(
                    "root-instance-changed",
                )));
            }
            let st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes)
                    .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(TrustEffectAdmissionError::Refused(R::Storage(e))),
            };
            st.validate()
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            st.require_supported()
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            // Authenticate BEFORE checking expected_revision so unauthenticated
            // callers cannot probe st.revision (H05 P2-3).
            if let Err(err) = verify_effect_actor(&st, token) {
                if TrustEffectAdmissionError::<()>::is_authorization_refusal(&err) {
                    return Ok(Err(trust::TrustBridgePreflightRefusal::EffectAuthorizationDenied));
                }
                return Err(TrustEffectAdmissionError::Refused(err));
            }
            if let Some(expected) = expected_revision {
                if st.revision != expected {
                    return Err(TrustEffectAdmissionError::RevisionMismatch {
                        expected,
                        actual: st.revision,
                    });
                }
            }
            trust::operations::preflight_effect_bridge(
                &st,
                operation,
                action_id,
                event_id,
                Source::Local(token),
                OffsetDateTime::now_utc(),
                peer_port,
                require_configured_egress,
            )
            .map_err(|e| {
                if matches!(e, E::Unsupported("trust-bridge-connector-unsupported")) {
                    let is_access = st
                        .actions
                        .get(action_id)
                        .and_then(|a| a.get("connector"))
                        .and_then(|c| c.get("id"))
                        .and_then(serde_json::Value::as_str)
                        == Some("local-access-simulation");
                    let code = if is_access {
                        "trust-bridge-operation-grant-access"
                    } else {
                        "trust-bridge-connector-unsupported"
                    };
                    return TrustEffectAdmissionError::Refused(R::Refused(code));
                }
                TrustEffectAdmissionError::Refused(failure(e))
            })
        })();
        match preflight_result {
            Ok(Ok(preflight)) => {
                let outcome = Ok(sink(&preflight));
                match reservation.close() {
                    Ok(()) => Ok(outcome),
                    Err(cause) => Err(TrustEffectAdmissionError::CloseFailedAfterUse {
                        outcome,
                        cause: R::Storage(cause),
                    }),
                }
            }
            Ok(Err(refusal)) => match reservation.close() {
                Ok(()) => Ok(Err(refusal)),
                Err(cleanup) => Err(TrustEffectAdmissionError::RefusedWithCleanup {
                    primary: Box::new(TrustEffectAdmissionError::Refused(R::Refused(
                        refusal.code(),
                    ))),
                    cleanup: R::Storage(cleanup),
                }),
            },
            Err(primary) => match reservation.close() {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(TrustEffectAdmissionError::RefusedWithCleanup {
                    primary: Box::new(primary),
                    cleanup: R::Storage(cleanup),
                }),
            },
        }
    }

    /// Atomic read-only preflight for `TrustLoopbackEffectBridge` under one
    /// shared Trust reservation bound to the opened Root instance.
    ///
    /// Runs the engine's exact admission predicates for `"commit"` or
    /// `"reconcile"` (proof chain, actor auth + `effect` Biba `I2`, native
    /// scope, unused `event_id`, action binding/state, `role_separation`,
    /// `data_policy`, mandate freshness, approval invariants, and reconcile
    /// receipt/cooldown) without mutating Trust state or relying on localized
    /// presentation labels. Does not replace the authoritative exclusive-lock
    /// write transition.
    pub fn trust_preflight_effect_bridge(
        &self,
        op: &str,
        action_id: &str,
        event_id: &str,
        token: &str,
    ) -> Result<
        Result<trust::TrustBridgePreflight, trust::TrustBridgePreflightRefusal>,
        R,
    > {
        self.trust_preflight_effect_bridge_for_port(op, action_id, event_id, token, None, false)
    }
    /// Atomic read-only preflight for `TrustLoopbackEffectBridge` including
    /// persisted `http_egress` gate and loopback port allowlist verification
    /// under one shared Trust reservation bound to the opened Root instance.
    ///
    /// When `require_configured_egress` is `true`, an omitted `http_egress`
    /// block refuses fail-closed with `TrustBridgePreflightRefusal::EgressDisabled`.
    /// When `http_egress` is present, both `enabled == true` and `peer_port`
    /// membership in `allowed_loopback_ports` are enforced before any TCP IO.
    pub fn trust_preflight_effect_bridge_for_port(
        &self,
        op: &str,
        action_id: &str,
        event_id: &str,
        token: &str,
        peer_port: Option<u16>,
        require_configured_egress: bool,
    ) -> Result<
        Result<trust::TrustBridgePreflight, trust::TrustBridgePreflightRefusal>,
        R,
    > {
        let initial = self.instance()?;
        let reservation = self.directory.reserve_trust(false).map_err(R::Storage)?;
        let result = (|| {
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            let st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes).map_err(failure)?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(R::Storage(e)),
            };
            st.validate().map_err(failure)?;
            trust::operations::preflight_effect_bridge(
                &st,
                op,
                action_id,
                event_id,
                Source::Local(token),
                OffsetDateTime::now_utc(),
                peer_port,
                require_configured_egress,
            )
            .map_err(failure)
        })();
        finished(result, reservation.close().map_err(R::Storage))
    }

    /// Atomic read-only preflight for post-Gap-2 recovery on an `approved`
    /// action after a post-TCP Trust sync failure.
    ///
    /// Runs under a held shared Trust reservation (`reserve_trust(false)`) bound
    /// to the opened Root instance. Validates the full `effect` actor, proof
    /// chain, action binding, unused `event_id`, role separation, persisted
    /// `http_egress` enablement and loopback `peer_port` allowlist (failing
    /// closed with `EgressDisabled` when `require_configured_egress` is true
    /// and no policy is configured), `approved` state, and absence of prior
    /// connector receipt without mutating Trust. Preserves secondary
    /// reservation close errors via `RefusedWithCleanup` and never authorizes a
    /// second `POST /effects` or bypasses a revoked mandate
    /// (`mandate_unavailable_reason: Some(reason)`).
    pub fn trust_preflight_post_remote_recovery(
        &self,
        action_id: &str,
        event_id: &str,
        token: &str,
        peer_port: Option<u16>,
        require_configured_egress: bool,
    ) -> Result<
        Result<trust::TrustPostRemoteRecoveryPreflight, trust::TrustBridgePreflightRefusal>,
        TrustEffectAdmissionError<()>,
    > {
        if !swarm_identity_contract::name(action_id.as_bytes()) {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                "action_id invalide",
            ))));
        }
        if !swarm_identity_contract::name(event_id.as_bytes()) {
            return Err(TrustEffectAdmissionError::Refused(failure(E::Invalid(
                "event_id invalide",
            ))));
        }
        let initial = self.instance().map_err(TrustEffectAdmissionError::Refused)?;
        let reservation = self
            .directory
            .reserve_trust(false)
            .map_err(|e| TrustEffectAdmissionError::Refused(R::Storage(e)))?;
        let preflight_result: Result<
            Result<trust::TrustPostRemoteRecoveryPreflight, trust::TrustBridgePreflightRefusal>,
            TrustEffectAdmissionError<()>,
        > = (|| {
            if self.instance().map_err(TrustEffectAdmissionError::Refused)? != initial {
                return Err(TrustEffectAdmissionError::Refused(R::Refused(
                    "root-instance-changed",
                )));
            }
            let st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes)
                    .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(TrustEffectAdmissionError::Refused(R::Storage(e))),
            };
            st.validate()
                .map_err(|e| TrustEffectAdmissionError::Refused(failure(e)))?;
            trust::operations::preflight_post_remote_recovery(
                &st,
                action_id,
                event_id,
                Source::Local(token),
                OffsetDateTime::now_utc(),
                peer_port,
                require_configured_egress,
            )
            .map_err(|e| {
                if matches!(e, E::Unsupported("trust-bridge-connector-unsupported")) {
                    let is_access = st
                        .actions
                        .get(action_id)
                        .and_then(|a| a.get("connector"))
                        .and_then(|c| c.get("id"))
                        .and_then(serde_json::Value::as_str)
                        == Some("local-access-simulation");
                    let code = if is_access {
                        "trust-bridge-operation-grant-access"
                    } else {
                        "trust-bridge-connector-unsupported"
                    };
                    return TrustEffectAdmissionError::Refused(R::Refused(code));
                }
                TrustEffectAdmissionError::Refused(failure(e))
            })
        })();
        match (preflight_result, reservation.close().map_err(R::Storage)) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Ok(Ok(_)), Err(cleanup)) => Err(TrustEffectAdmissionError::Refused(cleanup)),
            (Ok(Err(refusal)), Err(cleanup)) => Err(TrustEffectAdmissionError::RefusedWithCleanup {
                primary: Box::new(TrustEffectAdmissionError::Refused(R::Refused(
                    refusal.code(),
                ))),
                cleanup,
            }),
            (Err(primary), Ok(())) => Err(primary),
            (Err(primary), Err(cleanup)) => Err(TrustEffectAdmissionError::RefusedWithCleanup {
                primary: Box::new(primary),
                cleanup,
            }),
        }
    }
    /// Read-only observation of the current persisted Trust revision, without
    /// executing any trust operation or reserving the trust lock: a shared
    /// reader is deliberately NOT taken because this is presentation-only
    /// observation beside an already running protocol, not a transaction.
    /// The bounded state file is decoded and validated like every other trust
    /// read; `Ok(None)` distinguishes an absent journal (never initialized)
    /// from a readable revision. Decode/validate failures refuse typed and
    /// are never converted to a fabricated revision or empty success. The
    /// observed value proves no current grant, authority or acceptance.
    pub fn trust_revision(&self) -> Result<Option<i64>, R> {
        match self.directory.read_bounded(STATE, MAX_STATE) {
            Ok(raw) => {
                let state = State::decode(&raw).map_err(failure)?;
                state.validate().map_err(failure)?;
                state
                    .require_supported()
                    .map_err(failure)?;
                Ok(Some(state.revision))
            }
            // Absent journal: explicitly uninitialized trust state, a real
            // observed prerequisite state for preview consumers, not an error.
            Err(e) if absent(&e) => Ok(None),
            Err(e) => Err(R::Storage(e)),
        }
    }
    /// Execute the trust protocol against this opened root under its historical
    /// flock. Local configuration requires operator ownership; business actions
    /// authenticate their own stored token. Late errors retain publication state.
    /// Unsupported active policies refuse, never fall back to local identities.
    pub fn trust(&self, operation: &str, raw: &[u8], token: &str) -> Result<TrustReply, R> {
        self.trust_scoped(operation, raw, Source::Local(token), false)
    }
    /// Run a native-session business request. Configuration bootstrap is allowed
    /// only on an unconfigured root; afterwards preview/apply and their replays
    /// require a current local I3 administrator under the same state reservation.
    /// A session cookie alone grants no configuration authority after bootstrap.
    /// Local operator recovery remains the separate `trust` entry point.
    pub fn trust_as_principal(&self, operation: &str, raw: &[u8], token: &str) -> Result<TrustReply, R> {
        self.trust_scoped(operation, raw, Source::Local(token), true)
    }
    /// Serialize one request; the fixed caller context selects authentication,
    /// never an input field or operator policy. Preserve publication on errors.
    pub(super) fn trust_scoped(&self, operation: &str, raw: &[u8], token: Source<'_>, principal: bool) -> Result<TrustReply, R> {
        #[cfg(target_os="linux")]
        if matches!(operation,"blp-preparation-admit"|"blp-preparation-admission-show"|"blp-preparation-transport") {
            if operation=="blp-preparation-transport" {
                return super::preparation_transport::execute(self,operation,raw,token);
            }
            return self.with_preparation_control(operation,token,principal,|| {
                super::preparation_admission::execute(self,operation,raw,token)
            });
        }
        self.with_preparation_control(operation,token,principal,||self.trust_scoped_reserved(operation,raw,token,principal))
    }
    /// Acquire the egress writer before any SQL/Trust reservation for an identity
    /// or BLP-policy mutation or admission publication. Preflight
    /// rejects unauthorized waiters but grants no authority; callback must repeat
    /// current admission. Preserve recorded publication on late release failure.
    pub(super) fn with_preparation_control(&self, operation: &str, token: Source<'_>, principal: bool,
        apply: impl FnOnce()->Result<TrustReply,R>) -> Result<TrustReply,R> {
        if !matches!(operation,"config-apply"|"blp-policy-apply"|"blp-preparation-admit") { return apply(); }
        if !self.writable { return Err(R::Refused("read-only-root")); }
        // Reject unauthorized control before waiting behind provider IO. This
        // snapshot grants nothing: the authoritative path authenticates again.
        self.preparation_control_preflight(operation,token,principal)?;
        let egress=self.directory.reserve_preparation_egress(true).map_err(R::Storage)?;
        let result=apply();
        let publication=result.as_ref().ok().and_then(|reply|reply.publication);
        finished(result,egress.close().map_err(R::Storage)).map_err(|error|retained(error,publication))
    }
    /// Observe control authority under a short Trust read before acquiring the
    /// egress writer. Current I3/admin is required exactly where the existing
    /// operation requires it; unconfigured session bootstrap/local recovery
    /// retain their prior contract. Final authorization is always repeated.
    fn preparation_control_preflight(&self, operation: &str, token: Source<'_>, principal: bool) -> Result<(),R> {
        let reservation=self.directory.reserve_trust(false).map_err(R::Storage)?;
        let result=(||{
            let state=match self.directory.read_bounded(STATE,MAX_STATE) {
                Ok(raw)=>State::decode(&raw).map_err(failure)?,
                Err(error) if absent(&error)=>State::initial(),
                Err(error)=>return Err(R::Storage(error)),
            };
            state.validate().map_err(failure)?;
            if operation=="blp-preparation-admit" {
                let actor=trust::authentication::authenticated(&state,token).map_err(failure)?;
                let policy=state.confidentiality.as_ref().ok_or(R::Refused("blp-policy-required"))?
                    .current().map_err(failure)?;
                if !policy.policy().clearances.contains_key(&actor.subject) {
                    return Err(R::Refused("blp-access-denied"));
                }
            } else if operation=="blp-policy-apply" || (principal && state.revision!=0) {
                let actor=trust::authentication::authenticated(&state,token).map_err(failure)?;
                trust::authentication::require_administrator(&actor).map_err(failure)?;
            }
            Ok(())
        })();
        finished(result,reservation.close().map_err(R::Storage))
    }
    /// Apply the existing Trust protocol after any required egress writer is
    /// held. Short business reservations and publication/cleanup semantics stay
    /// unchanged; configuration/BLP mutations repeat current authentication here.
    /// Object-attribution preview uses a shared reservation and may open a
    /// readonly Root; producer refusal/close errors propagate without publication.
    pub(super) fn trust_scoped_reserved(&self, operation: &str, raw: &[u8], token: Source<'_>, principal: bool) -> Result<TrustReply,R> {
        let readonly = matches!(
            operation,
            "show" | "export" | "anchor" | "config-preview" | "read-object" | "read-original" | "public-anchor"
                | "blp-show" | "blp-policy-preview" | "blp-object-attribute-preview" | "blp-check" | "blp-preparation-check"
                | "blp-preparation-transport" | "security-show"
        );
        if !readonly && !self.writable {
            return Err(R::Refused("read-only-root"));
        }
        let initial = self.instance()?;
        let reservation = self
            .directory
            .reserve_trust(!readonly)
            .map_err(R::Storage)?;
        let mut publication = None;
        let result = (|| {
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            let mut st = match self.directory.read_bounded(STATE, MAX_STATE) {
                Ok(bytes) => State::decode(&bytes).map_err(failure)?,
                Err(e) if absent(&e) => State::initial(),
                Err(e) => return Err(R::Storage(e)),
            };
            st.validate().map_err(failure)?;
            if !readonly {
                match self
                    .directory
                    .read_bounded("trust-actions.json.initializing", MAX_STATE)
                {
                    Err(e) if absent(&e) => {}
                    Ok(_) => return Err(failure(E::Conflict("trust-initialization-pending"))),
                    Err(e) => return Err(R::Storage(e)),
                }
            }
            let now = OffsetDateTime::now_utc();
            let operator = if principal && (operation=="audit-transaction" || matches!(operation, "config-preview" | "config-apply") && st.revision != 0) {
                st.require_supported().map_err(failure)?;
                let actor = trust::operations::authenticated(&st, token).map_err(failure)?;
                trust::authentication::require_administrator(&actor).map_err(failure)?;
                actor.subject.clone()
            } else { "local-operator".to_owned() };
            let mut planned = None;
            let bytes = match operation {
                "security-show" => trust::security::observe(&st,raw,token)?,
                #[cfg(target_os="linux")]
                "blp-preparation-input-attribute" => {
                    let (bytes,state)=super::preparation_admission::attribute(self,&mut st,raw,token,now)?;
                    planned=state;bytes
                }
                #[cfg(target_os="linux")]
                "blp-preparation-destination-attribute" => {
                    let (bytes,state)=super::preparation_transport::destination_attribute(self,&mut st,raw,token,now)?;
                    planned=state;bytes
                }

                #[cfg(target_os="linux")]
                "blp-preparation-attribute" => {
                    let (bytes, publication) = super::preparation_attribution::execute(self, &mut st, raw, token, now)?;
                    planned = publication;
                    bytes
                }
                #[cfg(not(target_os="linux"))]
                "blp-preparation-attribute" => return Err(R::Refused("blp-preparation-platform-unsupported")),
                #[cfg(target_os="linux")]
                "blp-preparation-check" => super::preparation_call::confidentiality_check(self, &st, raw, token)?,
                #[cfg(not(target_os="linux"))]
                "blp-preparation-check" => return Err(R::Refused("blp-preparation-platform-unsupported")),
                "blp-show" | "blp-policy-preview" | "blp-policy-apply" | "blp-check"
                | "blp-object-attribute" | "blp-object-attribute-preview" => {
                    let (bytes, state)=trust::confidentiality::execute(&mut st,operation,raw,token,now).map_err(failure)?;
                    planned=state; bytes
                }
                #[cfg(target_os="linux")]
                "public-anchor"=>super::trust_evidence_runtime::anchor(self,&st,raw,token,now)?,
                #[cfg(target_os="linux")]
                "evidence-key-prepare"|"evidence-key-activate"|"evidence-key-revoke"=>{
                    let document:serde_json::Value=serde_json::from_slice(raw).map_err(|e|failure(e.into()))?;
                    let replayed=document["event_id"].as_str().is_some_and(|id|st.event_digests.contains_key(id));
                    let bytes=super::trust_evidence_runtime::change(self,&mut st,operation,raw,token,now)?;
                    if !replayed{publication=Some("signing-capability-changed");}
                    planned=Some(if replayed{"replayed"}else{"recorded"});bytes
                }
                "audit-transaction"=>{
                    st.require_supported().map_err(failure)?;
                    let actor=trust::operations::authenticated(&st,token).map_err(failure)?;
                    trust::authentication::require_administrator(&actor).map_err(failure)?;
                    let report=trust::audit::transaction(&st,raw).map_err(failure)?;
                    let mut value:serde_json::Value=serde_json::from_slice(&report).map_err(|e|failure(e.into()))?;
                    let id=value["action_id"].as_str().ok_or_else(||failure(E::Integrity("trust-audit-action-missing")))?.to_owned();
                    let mut command:trust::command::Command=swarm_wire_json::decode(b"{}").map_err(|e|failure(e.into()))?;
                    command.action_id=id.clone();
                    trust::operations::append(&mut st,"audit-access",&command,&actor,&id,&trust::hash(&report),"read","consultation de transaction autorisée",raw,now,None).map_err(failure)?;
                    let access=st.evidence.last().ok_or_else(||failure(E::Integrity("trust-audit-event-missing")))?;
                    value["audit_access"]=serde_json::json!({"sequence":access.sequence.to_string(),"hash":access.hash,"actor":access.actor,"report_digest":access.content_digest});
                    value["access_recorded"]=true.into();planned=Some("recorded");
                    use base64::Engine;
                    value["report_base64"]=base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&report).into();
                    trust::encoded(&value).map_err(failure)?
                }
                "show" => {
                    let mut view=st.public().map_err(failure)?;
                    #[cfg(target_os="linux")]
                    {view["public_evidence_runtime"]=super::trust_evidence_runtime::view(self,&st)?;}
                    trust::encoded(&view).map_err(failure)?
                }
                "export" => {
                    // HTTP exports contain the attributed audit reasons and originals.
                    // Local CLI access remains governed by the opened Root.
                    if principal {
                        st.require_supported().map_err(failure)?;
                        let actor = trust::operations::authenticated(&st, token).map_err(failure)?;
                        trust::authentication::require_administrator(&actor).map_err(failure)?;
                    }
                    trust::encoded(&trust::proof::export(&st).map_err(failure)?).map_err(failure)?
                }
                "anchor" => {
                    let key = self.trust_key()?;
                    trust::encoded(
                        &trust::proof::anchor(&trust::proof::export(&st).map_err(failure)?, &key)
                            .map_err(failure)?,
                    )
                    .map_err(failure)?
                }
                "config-preview" => {
                    trust::config::change(&mut st, raw, true, now, &operator)
                        .map_err(failure)?
                }
                "config-apply" => {
                    planned = Some(
                        if st.event_replies.contains_key(
                            &serde_json::from_slice::<serde_json::Value>(raw)
                                .map_err(|e| failure(e.into()))?["event_id"]
                                .as_str()
                                .unwrap_or("")
                                .to_owned(),
                        ) {
                            "replayed"
                        } else {
                            "recorded"
                        },
                    );
                    trust::config::change(&mut st, raw, false, now, &operator)
                        .map_err(failure)?
                }
                _ => {
                    let outcome = trust::operations::execute(&mut st, operation, raw, token, now)
                        .map_err(failure)?;
                    planned = outcome.publication;
                    outcome.bytes
                }
            };
            if !readonly && planned == Some("recorded") {
                st.validate().map_err(failure)?;
                trust::proof::verify_chain(&trust::proof::export(&st).map_err(failure)?)
                    .map_err(failure)?;
                if self.instance()? != initial {
                    return Err(R::Refused("root-instance-changed"));
                }
                match self.trust_key() {
                    Ok(_) => {}
                    Err(e)
                        if operation == "config-apply"
                            && st.revision == 1
                            && matches!(&e,R::Storage(s) if absent(s)) =>
                    {
                        let mut key = [0u8; 32];
                        getrandom::getrandom(&mut key)
                            .map_err(|_| R::Refused("trust-entropy-unavailable"))?;
                        let mut bytes = key
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                            .into_bytes();
                        bytes.push(b'\n');
                        if let Err(e)=self.directory.publish_new_with_fault(KEY,&bytes,crate::local_storage::AtomicStorageFault::None){
                            if e.publication==crate::PublicationState::RenamedDurabilityUnknown{publication=Some("key-durability-unknown");}
                            return Err(R::Storage(e));
                        }
                        publication = Some("key-created");
                    }
                    Err(e) => return Err(e),
                }
                let mut saved = serde_json::to_vec_pretty(&st).map_err(|e| failure(e.into()))?;
                saved.push(b'\n');
                if saved.len() > MAX_STATE {
                    return Err(failure(E::Invalid("trust-state-format-bound")));
                }
                if let Err(e) = self.directory.publish(STATE, &saved) {
                    if e.publication == crate::PublicationState::RenamedDurabilityUnknown {
                        publication = Some("durability-unknown");
                    }
                    return Err(R::Storage(e));
                }
                publication = Some("recorded");
            } else {
                publication = planned;
            }
            Ok(TrustReply { bytes, publication })
        })();
        // Transition errors before publication cannot claim a committed mutation.
        // A replay describes an older retained result, never a new effect.
        let cleanup = reservation.close().map_err(R::Storage);
        finished(result, cleanup).map_err(|e| retained(e, publication))
    }
    /// Read the separately retained symmetric proof key. Loss/malformed material
    /// refuses; it is never regenerated for an existing configured history.
    fn trust_key(&self) -> Result<Vec<u8>, R> {
        let bytes = self.directory.read_bounded(KEY, 65).map_err(R::Storage)?;
        let raw =
            std::str::from_utf8(&bytes).map_err(|_| failure(E::Integrity("trust-key-encoding")))?;
        trust::proof::decode_key(raw).map_err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P2-1/P3-3 guard: `RefusedWithCleanup` and `root_code_chain` preserve both
    /// the typed primary refusal and nested `Cleanup` leaf codes without
    /// collapsing to `"root-cleanup"` or formatting callback payloads.
    #[test]
    fn admission_error_preserves_primary_and_cleanup_codes_without_leaking_outcome() {
        let nested_cleanup = R::Cleanup {
            primary: Some(Box::new(R::Refused("lock-release-failed"))),
            cleanup: Box::new(R::Refused("root-close-failed")),
        };
        let err: TrustEffectAdmissionError<&str> = TrustEffectAdmissionError::RefusedWithCleanup {
            primary: Box::new(TrustEffectAdmissionError::MandateUnavailable {
                reason: "mandat révoqué".to_owned(),
            }),
            cleanup: nested_cleanup,
        };
        assert_eq!(
            err.safe_code_chain(),
            "trust-effect-mandate-unavailable+lock-release-failed+root-close-failed"
        );
        assert_eq!(
            format!("{err:?}"),
            "trust-effect-mandate-unavailable+lock-release-failed+root-close-failed"
        );
        let after_use = TrustEffectAdmissionError::CloseFailedAfterUse {
            outcome: "secret-payload-must-not-appear",
            cause: R::Cleanup {
                primary: Some(Box::new(R::Refused("flock-unlock"))),
                cleanup: Box::new(R::Refused("db-close")),
            },
        };
        let rendered = format!("{after_use} | {after_use:?}");
        assert!(!rendered.contains("secret-payload-must-not-appear"));
        assert_eq!(
            after_use.safe_code_chain(),
            "trust-effect-close-after-use+flock-unlock+db-close"
        );
        assert!(TrustEffectAdmissionError::<()>::is_authorization_refusal(
            &failure(E::Authorization)
        ));
        assert!(!TrustEffectAdmissionError::<()>::is_authorization_refusal(
            &failure(E::Conflict("idempotency_conflict"))
        ));
        assert!(!TrustEffectAdmissionError::<()>::is_authorization_refusal(
            &R::Refused("root-instance-changed")
        ));
        // P2-6 guard: TrustBridgePreflightRefusal preserves its specific code inside RefusedWithCleanup.
        let refusal_cleanup: TrustEffectAdmissionError<()> =
            TrustEffectAdmissionError::RefusedWithCleanup {
                primary: Box::new(TrustEffectAdmissionError::Refused(R::Refused(
                    trust::TrustBridgePreflightRefusal::RoleSeparationConflict.code(),
                ))),
                cleanup: R::Refused("root-close-failed"),
            };
        assert_eq!(
            refusal_cleanup.safe_code_chain(),
            "trust-bridge-role-separation-conflict+root-close-failed"
        );
        assert_eq!(
            trust::TrustBridgePreflightRefusal::EventAlreadyUsed.code(),
            "trust-bridge-event-already-used"
        );
        // H05-R2-04 guard: std::error::Error traversal and non-collapsing code()
        // on Refused(RootStoreError::Cleanup { .. }).
        let refused_cleanup: TrustEffectAdmissionError<()> =
            TrustEffectAdmissionError::Refused(R::Cleanup {
                primary: Some(Box::new(R::Refused("trust-proof-integrity"))),
                cleanup: Box::new(R::Refused("root-close-failed")),
            });
        assert_eq!(refused_cleanup.code(), "trust-effect-refused-with-cleanup");
        assert_eq!(
            refused_cleanup.safe_code_chain(),
            "trust-proof-integrity+root-close-failed"
        );
        let err_ref: &dyn std::error::Error = &refused_cleanup;
        assert!(err_ref.source().is_some());
        let with_cleanup_ref: &dyn std::error::Error = &err;
        assert_eq!(
            with_cleanup_ref.source().map(|s| s.to_string()).as_deref(),
            Some("trust-effect-mandate-unavailable")
        );
        let after_use_ref: &dyn std::error::Error = &after_use;
        assert!(after_use_ref.source().is_some());
        let leaf: TrustEffectAdmissionError<()> = TrustEffectAdmissionError::ActionNotFound;
        assert!(std::error::Error::source(&leaf).is_none());
    }
}
