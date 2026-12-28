//! Transactional `I_COMMIT` last-use authority gate for non-HTTP identity
//! operations (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`,
//! `memory.transmit`).
//!
//! Binds the pure IA2.2 identity kernel ([`crate::agent_identity_kernel`]) and
//! M25+IA2.2 memory usage verdict ([`crate::memory_usage_decision`]) onto the
//! opened [`RootStore`] under held `trust-actions.lock` reservations:
//! - Writers (`apply_identity_authority`, `revoke_identity_grant`,
//!   `revoke_identity_instance`) hold exclusive `reserve_trust(true)`, require
//!   a current authenticated `I3/admin` Trust actor BEFORE checking expected
//!   revisions, enforce monotonic history-preserving transitions via
//!   [`validate_agent_identity_transition`], and atomically publish separate
//!   snapshot (`agent-identity-snapshot.json`) and authority
//!   (`agent-identity-authority.json`) files so untrusted snapshot edits alone
//!   can never manufacture authority.
//! - Last-use consumers (`with_identity_operation_admission` and
//!   `with_memory_usage_admission`) hold shared `reserve_trust(false)` across
//!   both last-use evaluation and the synchronous `sink` callback, excluding
//!   concurrent revocations while allowing independent authorized tasks to
//!   progress concurrently.
//!
//! Strictly post-quantum: contains zero pre-quantum asymmetric dependencies
//! (`Ed25519`, `X25519`, `RSA`, `ECDSA`, or hybrid fallbacks). All digests are
//! SHA-256 and local bearer authentication uses constant-time SHA-256 hashing.
//! Same-UID malicious writers remain outside OS confinement.

use super::{
    absent, finished,
    trust_store::{MAX_STATE, STATE},
    RootStore, RootStoreError as R,
};
use crate::{
    agent_identity_kernel::{
        evaluate_agent_identity, identity_digest, reuse_agent_identity_decision,
        validate_agent_identity_snapshot, validate_agent_identity_transition, Actor, Authority,
        Caller, Decision, GoTime, Request,
        Snapshot,
    },
    agent_launch_error::AgentLaunchError,
    local_storage::PublicationState,
    memory_usage_binding::MemoryUsageTarget,
    memory_usage_decision::{
        evaluate_memory_summary_usage, MemoryUsageDecision, MemoryUsageDecisionIds,
        MemoryUsageFrame,
    },
    trust::{self, authentication::Source, state::State, TrustError as E},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use swarm_identity_contract::{self as identity, Scope};

/// Persisted IA2.2 snapshot filename inside `.swarm/`. Separate from authority
/// bindings so snapshot data alone never confers authority.
const SNAPSHOT_FILE: &str = "agent-identity-snapshot.json";
/// Persisted protected authority filename inside `.swarm/` (root allowlist,
/// adopted scope, pinned `snapshot_digest`, and `trust_revision`).
const AUTHORITY_FILE: &str = "agent-identity-authority.json";
/// Technical format size ceiling for persisted identity snapshot JSON (mirrors
/// `trust_store::MAX_STATE`; not a business policy cap).
const MAX_IDENTITY_SNAPSHOT: usize = 8 * 1024 * 1024;
/// Technical format size ceiling for persisted authority metadata JSON (not a
/// business policy cap).
const MAX_IDENTITY_AUTHORITY: usize = 1024 * 1024;
/// Schema version of [`PersistedIdentityAuthority`].
const AUTHORITY_SCHEMA_VERSION: u8 = 1;

fn trust_failure(e: E) -> R {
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

fn push_root_codes(err: &R, out: &mut Vec<&'static str>) {
    match err {
        R::Cleanup { primary, cleanup } => {
            if let Some(primary) = primary {
                push_root_codes(primary, out);
            }
            push_root_codes(cleanup, out);
        }
        R::TrustPublished { primary, .. } => push_root_codes(primary, out),
        R::Refused(code) => out.push(code),
        other => out.push(other.code()),
    }
}

fn is_go_zero_time(t: GoTime) -> bool {
    t.0.unix_timestamp() == -62_135_596_800 && t.0.nanosecond() == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedIdentityAuthority {
    schema_version: u8,
    snapshot_digest: String,
    snapshot_revision: i64,
    trust_revision: i64,
    scope: Scope,
    roots: BTreeSet<String>,
}

impl PersistedIdentityAuthority {
    fn validate(&self) -> Result<(), R> {
        if self.schema_version != AUTHORITY_SCHEMA_VERSION
            || !identity::digest(self.snapshot_digest.as_bytes())
            || self.snapshot_revision < 1
            || self.trust_revision < 1
            || !self.scope.valid()
            || self.roots.is_empty()
            || !self.roots.iter().all(|id| identity::name(id.as_bytes()))
        {
            return Err(R::Refused("identity-commit-authority-invalid"));
        }
        Ok(())
    }
}

/// Persisted receipt returned by [`RootStore::apply_identity_authority`],
/// [`RootStore::revoke_identity_grant`], and
/// [`RootStore::revoke_identity_instance`].
///
/// Summarizes the exact committed snapshot and authority revisions alongside
/// the canonical SHA-256 `snapshot_digest`. Never carries bearer credentials or
/// private keys and grants no future runtime authority on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityAuthorityReceipt {
    pub schema_version: u8,
    pub snapshot_revision: i64,
    pub snapshot_digest: String,
    pub trust_revision: i64,
    pub work_id: String,
    pub plan_version: i64,
    pub plan_digest: String,
    pub roots_count: usize,
    pub publication: &'static str,
}

/// Immutable last-use admission witness constructed strictly inside
/// [`RootStore::with_identity_operation_admission`] from validated persisted
/// Root state under a held shared `reserve_trust(false)` reservation.
///
/// Carries no free-text `reason`, no credential, and no public constructor.
/// Authority freshness is confined to the synchronous `sink` callback while the
/// shared lock is held; callers must not persist or reuse a cloned witness
/// after `sink` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityOperationAdmission {
    decision: Decision,
    operation: String,
    resource: String,
    grant_id: String,
    content_digest: String,
    snapshot_revision: i64,
    trust_revision: i64,
    snapshot_digest: String,
}

impl IdentityOperationAdmission {
    /// Complete IA2.2 decision verified at last use.
    pub fn decision(&self) -> &Decision {
        &self.decision
    }
    /// Authorized operation (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`, or `memory.transmit`).
    pub fn operation(&self) -> &str {
        &self.operation
    }
    /// Exact authorized resource string verified at last use.
    pub fn resource(&self) -> &str {
        &self.resource
    }
    /// Grant identifier verified active (including full delegation chain) at last use.
    pub fn grant_id(&self) -> &str {
        &self.grant_id
    }
    /// Canonical SHA-256 content digest bound to the admitted request.
    pub fn content_digest(&self) -> &str {
        &self.content_digest
    }
    /// Persisted identity snapshot revision observed under the held reservation.
    pub fn snapshot_revision(&self) -> i64 {
        self.snapshot_revision
    }
    /// Persisted Trust configuration revision observed under the held reservation.
    pub fn trust_revision(&self) -> i64 {
        self.trust_revision
    }
    /// Canonical SHA-256 digest of the persisted identity snapshot observed under lock.
    pub fn snapshot_digest(&self) -> &str {
        &self.snapshot_digest
    }
}

/// Immutable last-use admission witness constructed strictly inside
/// [`RootStore::with_memory_usage_admission`] for a complete M25+IA2.2 memory
/// summary usage (`memory.read` / `memory.summarize` / `memory.transmit` for
/// requester + `memory.read` for recipient) under a held shared reservation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryUsageAdmission {
    decision: MemoryUsageDecision,
    snapshot_revision: i64,
    trust_revision: i64,
    snapshot_digest: String,
}

impl MemoryUsageAdmission {
    /// Complete M25+IA2.2 memory usage verdict verified at last use (never partial).
    pub fn decision(&self) -> &MemoryUsageDecision {
        &self.decision
    }
    /// Persisted identity snapshot revision observed under the held reservation.
    pub fn snapshot_revision(&self) -> i64 {
        self.snapshot_revision
    }
    /// Persisted Trust configuration revision observed under the held reservation.
    pub fn trust_revision(&self) -> i64 {
        self.trust_revision
    }
    /// Canonical SHA-256 digest of the persisted identity snapshot observed under lock.
    pub fn snapshot_digest(&self) -> &str {
        &self.snapshot_digest
    }
}

/// Typed outcome of [`RootStore::with_identity_operation_admission`] and
/// [`RootStore::with_memory_usage_admission`].
///
/// Every variant except [`Self::CloseFailedAfterUse`] guarantees the `sink`
/// callback was NEVER invoked (zero mutation / zero launch).
/// [`Self::RefusedWithCleanup`] retains both the exact pre-sink refusal and
/// secondary reservation close failure; [`Self::CloseFailedAfterUse`] preserves
/// the callback `outcome` alongside the storage cleanup cause.
pub enum IdentityCommitError<T> {
    /// Storage, Trust authentication, principal binding, or Root validation failure before `sink`.
    Refused(R),
    /// IA2.2 identity kernel or M25 memory-usage refusal before `sink` (preserves `agent-identity-*` / `memory-usage-*` code).
    Kernel(AgentLaunchError),
    /// Persisted identity snapshot or authority file is absent on this Root (`sink` not called).
    NotInitialized,
    /// Observed persisted Trust revision differs from the caller's contract-read revision (`sink` not called).
    TrustRevisionMismatch { expected: i64, actual: i64 },
    /// Observed persisted identity snapshot revision differs from the caller's contract-read revision (`sink` not called).
    SnapshotRevisionMismatch { expected: i64, actual: i64 },
    /// Pre-sink refusal blocked `sink` (zero mutation), then releasing the shared reservation also failed.
    RefusedWithCleanup {
        primary: Box<IdentityCommitError<T>>,
        cleanup: R,
    },
    /// `sink` ran and produced `outcome`, then releasing the shared reservation failed.
    CloseFailedAfterUse { outcome: T, cause: R },
}

impl<T> IdentityCommitError<T> {
    /// Stable safe diagnostic code containing no credential, token, or private text.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(R::Cleanup { .. }) => "identity-commit-refused-with-cleanup",
            Self::Refused(err) => err.code(),
            Self::Kernel(err) => err.code(),
            Self::NotInitialized => "identity-commit-not-initialized",
            Self::TrustRevisionMismatch { .. } => "identity-commit-trust-revision-mismatch",
            Self::SnapshotRevisionMismatch { .. } => "identity-commit-snapshot-revision-mismatch",
            Self::RefusedWithCleanup { .. } => "identity-commit-refused-with-cleanup",
            Self::CloseFailedAfterUse { .. } => "identity-commit-close-after-use",
        }
    }

    /// Return `true` only when the underlying refusal is a Trust authentication
    /// or authorization failure (distinct from storage, conflict, or kernel denial).
    pub fn is_trust_authorization_refusal(&self) -> bool {
        match self {
            Self::Refused(R::Trust(inner)) => matches!(inner.as_ref(), E::Authorization),
            Self::RefusedWithCleanup { primary, .. } => primary.is_trust_authorization_refusal(),
            _ => false,
        }
    }

    /// Join primary and cleanup leaf safe diagnostic codes with `"+"` without
    /// formatting `outcome`, tokens, or private OS/SQL messages.
    pub fn safe_code_chain(&self) -> String {
        match self {
            Self::Refused(err) => {
                let mut codes = Vec::new();
                push_root_codes(err, &mut codes);
                codes.join("+")
            }
            Self::Kernel(err) => err.code().to_owned(),
            Self::NotInitialized
            | Self::TrustRevisionMismatch { .. }
            | Self::SnapshotRevisionMismatch { .. } => self.code().to_owned(),
            Self::RefusedWithCleanup { primary, cleanup } => {
                let mut clean = Vec::new();
                push_root_codes(cleanup, &mut clean);
                format!("{}+{}", primary.safe_code_chain(), clean.join("+"))
            }
            Self::CloseFailedAfterUse { cause, .. } => {
                let mut clean = Vec::new();
                push_root_codes(cause, &mut clean);
                format!("{}+{}", self.code(), clean.join("+"))
            }
        }
    }
}

impl<T> std::fmt::Display for IdentityCommitError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.safe_code_chain())
    }
}

impl<T> std::fmt::Debug for IdentityCommitError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.safe_code_chain())
    }
}

impl<T: 'static> std::error::Error for IdentityCommitError<T> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(err) => Some(err),
            Self::Kernel(err) => Some(err),
            Self::RefusedWithCleanup { primary, .. } => Some(primary.as_ref()),
            Self::CloseFailedAfterUse { cause, .. } => Some(cause),
            Self::NotInitialized
            | Self::TrustRevisionMismatch { .. }
            | Self::SnapshotRevisionMismatch { .. } => None,
        }
    }
}

/// Strictly decode bounded JSON with no unknown fields (via `T`'s
/// `deny_unknown_fields`) and no trailing garbage.
fn decode_strict<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    code: &'static str,
) -> Result<T, R> {
    let mut d = serde_json::Deserializer::from_slice(bytes);
    d.disable_recursion_limit();
    let value = T::deserialize(serde_stacker::Deserializer::new(&mut d))
        .map_err(|_| R::Refused(code))?;
    d.end().map_err(|_| R::Refused(code))?;
    Ok(value)
}

/// Verify that the persisted snapshot matches the persisted authority pin
/// (`snapshot_revision` and canonical `snapshot_digest`). Refuses with
/// `agent-identity-snapshot-changed` before any transition, revocation, or
/// revision check so an on-disk snapshot tamper can never be laundered into
/// trusted authority.
fn verify_persisted_consistency(
    snapshot: &Snapshot,
    auth: &PersistedIdentityAuthority,
) -> Result<(), R> {
    if snapshot.revision != auth.snapshot_revision {
        return Err(R::Refused("agent-identity-snapshot-changed"));
    }
    let digest = identity_digest(snapshot).map_err(|e| R::Refused(e.code()))?;
    if digest != auth.snapshot_digest {
        return Err(R::Refused("agent-identity-snapshot-changed"));
    }
    Ok(())
}

fn read_trust_state(store: &RootStore) -> Result<State, R> {
    let st = match store.directory.read_bounded(STATE, MAX_STATE) {
        Ok(bytes) => State::decode(&bytes).map_err(trust_failure)?,
        Err(e) if absent(&e) => State::initial(),
        Err(e) => return Err(R::Storage(e)),
    };
    st.validate().map_err(trust_failure)?;
    st.require_supported().map_err(trust_failure)?;
    Ok(st)
}

fn read_persisted_identity(
    store: &RootStore,
) -> Result<Option<(Snapshot, PersistedIdentityAuthority)>, R> {
    let snapshot_bytes = match store
        .directory
        .read_bounded(SNAPSHOT_FILE, MAX_IDENTITY_SNAPSHOT)
    {
        Ok(bytes) => Some(bytes),
        Err(e) if absent(&e) => None,
        Err(e) => return Err(R::Storage(e)),
    };
    let authority_bytes = match store
        .directory
        .read_bounded(AUTHORITY_FILE, MAX_IDENTITY_AUTHORITY)
    {
        Ok(bytes) => Some(bytes),
        Err(e) if absent(&e) => None,
        Err(e) => return Err(R::Storage(e)),
    };
    match (snapshot_bytes, authority_bytes) {
        (None, None) => Ok(None),
        (Some(_), None) | (None, Some(_)) => {
            Err(R::Refused("identity-commit-authority-incomplete"))
        }
        (Some(s_bytes), Some(a_bytes)) => {
            let snapshot: Snapshot =
                decode_strict(&s_bytes, "identity-commit-snapshot-corrupt")?;
            let authority: PersistedIdentityAuthority =
                decode_strict(&a_bytes, "identity-commit-authority-corrupt")?;
            authority.validate()?;
            Ok(Some((snapshot, authority)))
        }
    }
}

fn publish_identity_files(
    store: &RootStore,
    snapshot: &Snapshot,
    authority: &PersistedIdentityAuthority,
    publication: &mut Option<&'static str>,
) -> Result<(), R> {
    let mut s_bytes =
        serde_json::to_vec_pretty(snapshot).map_err(|_| R::Refused("identity-commit-encode"))?;
    s_bytes.push(b'\n');
    if s_bytes.len() > MAX_IDENTITY_SNAPSHOT {
        return Err(R::Refused("identity-commit-snapshot-size"));
    }
    let mut a_bytes =
        serde_json::to_vec_pretty(authority).map_err(|_| R::Refused("identity-commit-encode"))?;
    a_bytes.push(b'\n');
    if a_bytes.len() > MAX_IDENTITY_AUTHORITY {
        return Err(R::Refused("identity-commit-authority-size"));
    }
    if let Err(e) = store.directory.publish(SNAPSHOT_FILE, &s_bytes) {
        if e.publication == PublicationState::RenamedDurabilityUnknown {
            *publication = Some("identity-snapshot-durability-unknown");
        }
        return Err(R::Storage(e));
    }
    *publication = Some("identity-snapshot-recorded");
    if let Err(e) = store.directory.publish(AUTHORITY_FILE, &a_bytes) {
        if e.publication == PublicationState::RenamedDurabilityUnknown {
            *publication = Some("identity-authority-durability-unknown");
        }
        return Err(R::Storage(e));
    }
    *publication = Some("recorded");
    Ok(())
}

impl RootStore {
    /// Atomically persist or advance the Root's IA2.2 identity snapshot and
    /// separate protected authority binding under an exclusive Trust
    /// reservation (`reserve_trust(true)`).
    ///
    /// Preconditions:
    /// - Root must be opened writable (`self.writable`).
    /// - `admin_token` must authenticate a current, non-disabled `I3/admin`
    ///   Trust identity (verified BEFORE any revision check so unauthenticated
    ///   callers never probe revisions).
    /// - `scope` must be valid (`scope.valid()`) and `roots` must be a
    ///   non-empty set of valid grant identifiers.
    /// - If a prior snapshot already exists on this Root,
    ///   [`validate_agent_identity_transition`] must accept `previous -> snapshot`
    ///   (monotonic revision, no deleted grants/instances, no un-revocation).
    ///
    /// Side effects: atomically publishes `.swarm/agent-identity-snapshot.json`
    /// and `.swarm/agent-identity-authority.json` bound to the current
    /// `trust-actions.json` revision (`st.revision`). Preserves
    /// `TrustPublished` publication markers on late durability or unlock errors.
    pub fn apply_identity_authority(
        &self,
        admin_token: &str,
        snapshot: &Snapshot,
        scope: &Scope,
        roots: &BTreeSet<String>,
        expected_trust_revision: Option<i64>,
        expected_snapshot_revision: Option<i64>,
    ) -> Result<IdentityAuthorityReceipt, R> {
        if !self.writable {
            return Err(R::Refused("root-readonly"));
        }
        let initial = self.instance()?;
        let reservation = self.directory.reserve_trust(true).map_err(R::Storage)?;
        let mut publication: Option<&'static str> = None;
        let result: Result<IdentityAuthorityReceipt, R> = (|| {
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            let st = read_trust_state(self)?;
            // Authenticate I3/admin BEFORE comparing any expected revision.
            let actor = trust::operations::authenticated(&st, Source::Local(admin_token))
                .map_err(trust_failure)?;
            trust::authentication::require_administrator(&actor).map_err(trust_failure)?;
            if st.revision < 1 {
                return Err(R::Refused("identity-commit-trust-uninitialized"));
            }
            if let Some(expected) = expected_trust_revision {
                if st.revision != expected {
                    return Err(R::Refused("identity-commit-trust-revision-mismatch"));
                }
            }
            let existing = read_persisted_identity(self)?;
            if let Some((prev, prev_auth)) = &existing {
                verify_persisted_consistency(prev, prev_auth)?;
            }
            let current_snap_rev = existing.as_ref().map(|(s, _)| s.revision).unwrap_or(0);
            if let Some(expected) = expected_snapshot_revision {
                if current_snap_rev != expected {
                    return Err(R::Refused("identity-commit-snapshot-revision-mismatch"));
                }
            }
            if snapshot.schema != 1 || snapshot.revision < 1 {
                return Err(R::Refused("agent-identity-snapshot-invalid"));
            }
            match &existing {
                Some((prev, _)) => validate_agent_identity_transition(prev, snapshot)
                    .map_err(|e| R::Refused(e.code()))?,
                None => validate_agent_identity_snapshot(snapshot)
                    .map_err(|e| R::Refused(e.code()))?,
            }
            let digest = identity_digest(snapshot).map_err(|e| R::Refused(e.code()))?;
            let persisted = PersistedIdentityAuthority {
                schema_version: AUTHORITY_SCHEMA_VERSION,
                snapshot_digest: digest.clone(),
                snapshot_revision: snapshot.revision,
                trust_revision: st.revision,
                scope: scope.clone(),
                roots: roots.clone(),
            };
            persisted.validate()?;
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            publish_identity_files(self, snapshot, &persisted, &mut publication)?;
            Ok(IdentityAuthorityReceipt {
                schema_version: AUTHORITY_SCHEMA_VERSION,
                snapshot_revision: persisted.snapshot_revision,
                snapshot_digest: persisted.snapshot_digest,
                trust_revision: persisted.trust_revision,
                work_id: persisted.scope.work_id,
                plan_version: persisted.scope.plan_version,
                plan_digest: persisted.scope.plan_digest,
                roots_count: persisted.roots.len(),
                publication: "recorded",
            })
        })();
        let cleanup = reservation.close().map_err(R::Storage);
        finished(result, cleanup).map_err(|e| retained(e, publication))
    }

    /// Revoke one persisted IA2.2 identity grant atomically under an exclusive
    /// Trust reservation (`reserve_trust(true)`), incrementing
    /// `snapshot.revision` without deleting historical grant records.
    ///
    /// Preconditions: writable Root, authenticated current `I3/admin` bearer
    /// (verified BEFORE comparing `expected_snapshot_revision`), valid `grant_id`,
    /// non-zero `at` timestamp, and an existing active (not yet revoked) grant.
    /// Serializes cleanly against concurrent shared `I_COMMIT` admissions.
    pub fn revoke_identity_grant(
        &self,
        admin_token: &str,
        grant_id: &str,
        at: GoTime,
        expected_snapshot_revision: Option<i64>,
    ) -> Result<IdentityAuthorityReceipt, R> {
        self.revoke_identity_target(admin_token, true, grant_id, at, expected_snapshot_revision)
    }

    /// Revoke one persisted IA2.2 runtime instance atomically under an
    /// exclusive Trust reservation (`reserve_trust(true)`), incrementing
    /// `snapshot.revision` without deleting historical instance records.
    ///
    /// Preconditions: writable Root, authenticated current `I3/admin` bearer
    /// (verified BEFORE comparing `expected_snapshot_revision`), valid
    /// `instance_id`, non-zero `at` timestamp, and an existing active instance.
    pub fn revoke_identity_instance(
        &self,
        admin_token: &str,
        instance_id: &str,
        at: GoTime,
        expected_snapshot_revision: Option<i64>,
    ) -> Result<IdentityAuthorityReceipt, R> {
        self.revoke_identity_target(
            admin_token,
            false,
            instance_id,
            at,
            expected_snapshot_revision,
        )
    }

    fn revoke_identity_target(
        &self,
        admin_token: &str,
        is_grant: bool,
        target_id: &str,
        at: GoTime,
        expected_snapshot_revision: Option<i64>,
    ) -> Result<IdentityAuthorityReceipt, R> {
        if !self.writable {
            return Err(R::Refused("root-readonly"));
        }
        if !identity::name(target_id.as_bytes()) {
            return Err(R::Refused(if is_grant {
                "identity-commit-grant-id-invalid"
            } else {
                "identity-commit-instance-id-invalid"
            }));
        }
        if is_go_zero_time(at) {
            return Err(R::Refused("agent-identity-clock-required"));
        }
        let initial = self.instance()?;
        let reservation = self.directory.reserve_trust(true).map_err(R::Storage)?;
        let mut publication: Option<&'static str> = None;
        let result: Result<IdentityAuthorityReceipt, R> = (|| {
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            let st = read_trust_state(self)?;
            let actor = trust::operations::authenticated(&st, Source::Local(admin_token))
                .map_err(trust_failure)?;
            trust::authentication::require_administrator(&actor).map_err(trust_failure)?;
            let (prev_snapshot, prev_auth) = read_persisted_identity(self)?
                .ok_or(R::Refused("identity-commit-not-initialized"))?;
            verify_persisted_consistency(&prev_snapshot, &prev_auth)?;
            if prev_auth.trust_revision != st.revision {
                return Err(R::Refused("agent-identity-authority-unavailable"));
            }
            if let Some(expected) = expected_snapshot_revision {
                if prev_snapshot.revision != expected {
                    return Err(R::Refused("identity-commit-snapshot-revision-mismatch"));
                }
            }
            let mut next_snapshot = prev_snapshot.clone();
            next_snapshot.revision = prev_snapshot
                .revision
                .checked_add(1)
                .ok_or(R::Refused("identity-commit-revision-overflow"))?;
            if is_grant {
                let grant = next_snapshot
                    .grants
                    .get_mut(target_id)
                    .ok_or(R::Refused("identity-commit-grant-not-found"))?;
                if grant.revoked_at.is_some() {
                    return Err(R::Refused("identity-commit-grant-already-revoked"));
                }
                grant.revoked_at = Some(at);
            } else {
                let instance = next_snapshot
                    .instances
                    .get_mut(target_id)
                    .ok_or(R::Refused("identity-commit-instance-not-found"))?;
                if instance.revoked_at.is_some() {
                    return Err(R::Refused("identity-commit-instance-already-revoked"));
                }
                instance.revoked_at = Some(at);
            }
            validate_agent_identity_transition(&prev_snapshot, &next_snapshot)
                .map_err(|e| R::Refused(e.code()))?;
            let digest = identity_digest(&next_snapshot).map_err(|e| R::Refused(e.code()))?;
            let next_auth = PersistedIdentityAuthority {
                schema_version: AUTHORITY_SCHEMA_VERSION,
                snapshot_digest: digest,
                snapshot_revision: next_snapshot.revision,
                trust_revision: st.revision,
                scope: prev_auth.scope,
                roots: prev_auth.roots,
            };
            next_auth.validate()?;
            if self.instance()? != initial {
                return Err(R::Refused("root-instance-changed"));
            }
            publish_identity_files(self, &next_snapshot, &next_auth, &mut publication)?;
            Ok(IdentityAuthorityReceipt {
                schema_version: AUTHORITY_SCHEMA_VERSION,
                snapshot_revision: next_auth.snapshot_revision,
                snapshot_digest: next_auth.snapshot_digest,
                trust_revision: next_auth.trust_revision,
                work_id: next_auth.scope.work_id,
                plan_version: next_auth.scope.plan_version,
                plan_digest: next_auth.scope.plan_digest,
                roots_count: next_auth.roots.len(),
                publication: "recorded",
            })
        })();
        let cleanup = reservation.close().map_err(R::Storage);
        finished(result, cleanup).map_err(|e| retained(e, publication))
    }

    /// Execute one bounded `I_COMMIT` operation sink (`agent.create`,
    /// `tool.invoke`, `memory.read`, `memory.summarize`, or `memory.transmit`)
    /// under a held shared Trust reservation (`reserve_trust(false)`) after
    /// re-evaluating the full IA2.2 last-use authority contract on the opened
    /// Root.
    ///
    /// Check order under the held shared flock (excluding concurrent exclusive
    /// revocations and Trust config writes until `sink` returns, while letting
    /// independent authorized tasks proceed concurrently):
    /// 1. Physical Root instance identity unchanged (`self.instance()`).
    /// 2. Persisted `trust-actions.json` decode/validate/supported and
    ///    `trust::operations::authenticated(token)` **BEFORE** any revision
    ///    comparison (prevents revision probing by unauthenticated callers).
    /// 3. Authenticated Trust subject matches `caller_actor.principal.id`
    ///    (prevents principal spoofing).
    /// 4. Optional `expected_trust_revision` matches current `st.revision`.
    /// 5. Persisted `agent-identity-snapshot.json` and
    ///    `agent-identity-authority.json` present and valid; optional
    ///    `expected_snapshot_revision` matches persisted `snapshot.revision`.
    /// 6. Persisted `authority.trust_revision == st.revision` (any Trust
    ///    `config-apply` invalidates stale identity authority until explicitly
    ///    re-applied at the current revision).
    /// 7. Full [`evaluate_agent_identity`] (and [`reuse_agent_identity_decision`]
    ///    when `previous_decision` is supplied), verifying exact operation,
    ///    resource, scope, content digest, delegation chain, root allowlist,
    ///    and absence of grant/instance revocation.
    /// 8. Synchronous `sink(&admission)` executes while the shared lock stays
    ///    held.
    ///
    /// Re-entrancy and limits: `sink` MUST NOT call an exclusive Trust writer
    /// (`reserve_trust(true)`) on the same Root, or the shared `flock` would
    /// deadlock. Same-UID malicious writers remain outside OS confinement.
    #[allow(clippy::too_many_arguments)]
    pub fn with_identity_operation_admission<T, F>(
        &self,
        token: &str,
        caller_actor: &Actor,
        binding_id: &str,
        session_digest: &str,
        request: &Request,
        at: GoTime,
        expected_trust_revision: Option<i64>,
        expected_snapshot_revision: Option<i64>,
        previous_decision: Option<&Decision>,
        sink: F,
    ) -> Result<T, IdentityCommitError<T>>
    where
        F: FnOnce(&IdentityOperationAdmission) -> T,
    {
        let initial = self.instance().map_err(IdentityCommitError::Refused)?;
        let reservation = self
            .directory
            .reserve_trust(false)
            .map_err(|e| IdentityCommitError::Refused(R::Storage(e)))?;
        let admission_result: Result<IdentityOperationAdmission, IdentityCommitError<T>> = (|| {
            if self.instance().map_err(IdentityCommitError::Refused)? != initial {
                return Err(IdentityCommitError::Refused(R::Refused(
                    "root-instance-changed",
                )));
            }
            let st = read_trust_state(self).map_err(IdentityCommitError::Refused)?;
            // Authenticate BEFORE comparing any expected revision.
            let actor = trust::operations::authenticated(&st, Source::Local(token))
                .map_err(|e| IdentityCommitError::Refused(trust_failure(e)))?;
            if actor.subject != caller_actor.principal.id {
                return Err(IdentityCommitError::Refused(trust_failure(
                    E::Authorization,
                )));
            }
            if let Some(expected) = expected_trust_revision {
                if st.revision != expected {
                    return Err(IdentityCommitError::TrustRevisionMismatch {
                        expected,
                        actual: st.revision,
                    });
                }
            }
            let (snapshot, persisted_auth) = read_persisted_identity(self)
                .map_err(IdentityCommitError::Refused)?
                .ok_or(IdentityCommitError::NotInitialized)?;
            if request.operation == "effect.execute" {
                return Err(IdentityCommitError::Refused(R::Refused(
                    "identity-commit-operation-unsupported",
                )));
            }
            verify_persisted_consistency(&snapshot, &persisted_auth)
                .map_err(IdentityCommitError::Refused)?;
            if let Some(expected) = expected_snapshot_revision {
                if persisted_auth.snapshot_revision != expected {
                    return Err(IdentityCommitError::SnapshotRevisionMismatch {
                        expected,
                        actual: persisted_auth.snapshot_revision,
                    });
                }
            }
            if persisted_auth.trust_revision != st.revision {
                return Err(IdentityCommitError::Kernel(AgentLaunchError::Refused(
                    "agent-identity-authority-unavailable",
                )));
            }
            let project_root = self.root.to_string_lossy().into_owned();
            let authority = Authority {
                project_root: project_root.clone(),
                snapshot_digest: persisted_auth.snapshot_digest.clone(),
                snapshot_revision: persisted_auth.snapshot_revision,
                trust_revision: st.revision,
                scope: persisted_auth.scope.clone(),
                roots: persisted_auth.roots.clone(),
            };
            let caller = Caller {
                project_root,
                actor: caller_actor.clone(),
                trust_revision: st.revision,
                expires_at: None,
                binding_id: binding_id.to_owned(),
                verified_at: at,
                session_digest: session_digest.to_owned(),
            };
            let decision = match previous_decision {
                Some(prev) => reuse_agent_identity_decision(
                    prev, &snapshot, &authority, &caller, request, at,
                )
                .map_err(IdentityCommitError::Kernel)?,
                None => evaluate_agent_identity(&snapshot, &authority, &caller, request, at)
                    .map_err(IdentityCommitError::Kernel)?,
            };
            Ok(IdentityOperationAdmission {
                decision,
                operation: request.operation.clone(),
                resource: request.resource.clone(),
                grant_id: request.grant_id.clone(),
                content_digest: request.content_digest.clone(),
                snapshot_revision: snapshot.revision,
                trust_revision: st.revision,
                snapshot_digest: persisted_auth.snapshot_digest,
            })
        })();
        match admission_result {
            Err(primary) => match reservation.close().map_err(R::Storage) {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(IdentityCommitError::RefusedWithCleanup {
                    primary: Box::new(primary),
                    cleanup,
                }),
            },
            Ok(admission) => {
                // Execute `sink` while the shared `trust-actions.lock` stays held.
                let outcome = sink(&admission);
                match reservation.close().map_err(R::Storage) {
                    Ok(()) => Ok(outcome),
                    Err(cause) => Err(IdentityCommitError::CloseFailedAfterUse { outcome, cause }),
                }
            }
        }
    }

    /// Execute one bounded M25+IA2.2 memory summary usage sink (`memory.read`,
    /// `memory.summarize`, `memory.transmit` for requester + independent
    /// `memory.read` per transmitted source for recipient) under a held shared
    /// Trust reservation (`reserve_trust(false)`).
    ///
    /// Preserves every invariant of [`Self::with_identity_operation_admission`]:
    /// Trust authentication before revision comparison, principal binding for
    /// requester, persisted snapshot/authority digest binding, complete
    /// non-partial evaluation via [`evaluate_memory_summary_usage`], and held
    /// shared lock across `sink(&admission)`.
    #[allow(clippy::too_many_arguments)]
    pub fn with_memory_usage_admission<T, F>(
        &self,
        token: &str,
        work: &crate::Work,
        launch: &crate::Launch,
        target: &MemoryUsageTarget,
        ids: &MemoryUsageDecisionIds,
        requester_actor: &Actor,
        requester_binding_id: &str,
        requester_session_digest: &str,
        recipient_binding_id: &str,
        recipient_session_digest: &str,
        at: GoTime,
        expected_trust_revision: Option<i64>,
        expected_snapshot_revision: Option<i64>,
        previous_decision: Option<&MemoryUsageDecision>,
        sink: F,
    ) -> Result<T, IdentityCommitError<T>>
    where
        F: FnOnce(&MemoryUsageAdmission) -> T,
    {
        let initial = self.instance().map_err(IdentityCommitError::Refused)?;
        let reservation = self
            .directory
            .reserve_trust(false)
            .map_err(|e| IdentityCommitError::Refused(R::Storage(e)))?;
        let admission_result: Result<MemoryUsageAdmission, IdentityCommitError<T>> = (|| {
            if self.instance().map_err(IdentityCommitError::Refused)? != initial {
                return Err(IdentityCommitError::Refused(R::Refused(
                    "root-instance-changed",
                )));
            }
            let st = read_trust_state(self).map_err(IdentityCommitError::Refused)?;
            // Authenticate requester BEFORE comparing any expected revision.
            let actor = trust::operations::authenticated(&st, Source::Local(token))
                .map_err(|e| IdentityCommitError::Refused(trust_failure(e)))?;
            if actor.subject != requester_actor.principal.id {
                return Err(IdentityCommitError::Refused(trust_failure(
                    E::Authorization,
                )));
            }
            if let Some(expected) = expected_trust_revision {
                if st.revision != expected {
                    return Err(IdentityCommitError::TrustRevisionMismatch {
                        expected,
                        actual: st.revision,
                    });
                }
            }
            let (snapshot, persisted_auth) = read_persisted_identity(self)
                .map_err(IdentityCommitError::Refused)?
                .ok_or(IdentityCommitError::NotInitialized)?;
            verify_persisted_consistency(&snapshot, &persisted_auth)
                .map_err(IdentityCommitError::Refused)?;
            if let Some(expected) = expected_snapshot_revision {
                if persisted_auth.snapshot_revision != expected {
                    return Err(IdentityCommitError::SnapshotRevisionMismatch {
                        expected,
                        actual: persisted_auth.snapshot_revision,
                    });
                }
            }
            if persisted_auth.trust_revision != st.revision {
                return Err(IdentityCommitError::Kernel(AgentLaunchError::Refused(
                    "agent-identity-authority-unavailable",
                )));
            }
            let project_root = self.root.to_string_lossy().into_owned();
            let authority = Authority {
                project_root: project_root.clone(),
                snapshot_digest: persisted_auth.snapshot_digest.clone(),
                snapshot_revision: persisted_auth.snapshot_revision,
                trust_revision: st.revision,
                scope: persisted_auth.scope.clone(),
                roots: persisted_auth.roots.clone(),
            };
            let requester = Caller {
                project_root: project_root.clone(),
                actor: requester_actor.clone(),
                trust_revision: st.revision,
                expires_at: None,
                binding_id: requester_binding_id.to_owned(),
                verified_at: at,
                session_digest: requester_session_digest.to_owned(),
            };
            let recipient = Caller {
                project_root,
                actor: Actor {
                    principal: target.recipient.principal.clone(),
                    instance_id: target.recipient.instance_id.clone(),
                },
                trust_revision: st.revision,
                expires_at: None,
                binding_id: recipient_binding_id.to_owned(),
                verified_at: at,
                session_digest: recipient_session_digest.to_owned(),
            };
            let frame = MemoryUsageFrame {
                snapshot: snapshot.clone(),
                authority,
                requester,
                recipient,
                at,
            };
            let decision = evaluate_memory_summary_usage(
                &self.root,
                work,
                launch,
                target,
                ids,
                &frame,
                previous_decision,
            )
            .map_err(IdentityCommitError::Kernel)?;
            Ok(MemoryUsageAdmission {
                decision,
                snapshot_revision: snapshot.revision,
                trust_revision: st.revision,
                snapshot_digest: persisted_auth.snapshot_digest,
            })
        })();
        match admission_result {
            Err(primary) => match reservation.close().map_err(R::Storage) {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(IdentityCommitError::RefusedWithCleanup {
                    primary: Box::new(primary),
                    cleanup,
                }),
            },
            Ok(admission) => {
                let outcome = sink(&admission);
                match reservation.close().map_err(R::Storage) {
                    Ok(()) => Ok(outcome),
                    Err(cause) => Err(IdentityCommitError::CloseFailedAfterUse { outcome, cause }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity_kernel::{Grant, Instance};
    use crate::memory_usage_binding::{memory_summary_usage_binding, Actor as BindingActor};
    use crate::models::{BrainstormAnswer, MemorySummaryProtection, Task};
    use crate::{Launch, MemorySummarySelection, SystemEnvironment, Work};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use swarm_identity_contract::{Permission, Principal};

    const ADMIN_TOKEN: &str = "r4-mem-admin-bearer-0123456789ab";
    const REQUESTER_TOKEN: &str = "r4-mem-req-bearer-0123456789abcd";

    fn sha_hex(ch: char) -> String {
        std::iter::repeat_n(ch, 64).collect()
    }

    fn go_time(raw: &str) -> GoTime {
        GoTime(
            time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
                .expect("valid RFC3339 fixture timestamp"),
        )
    }

    fn principal(id: &str, kind: &str) -> Principal {
        Principal {
            id: id.to_owned(),
            kind: kind.to_owned(),
            issuer: "urn:swarm:fixture:issuer".to_owned(),
            subject: format!("sub:{id}"),
        }
    }

    fn actor(id: &str, kind: &str, instance_id: &str) -> Actor {
        Actor {
            principal: principal(id, kind),
            instance_id: instance_id.to_owned(),
        }
    }

    fn perm(op: &str, resource: &str) -> Permission {
        Permission {
            operation: op.to_owned(),
            resource: resource.to_owned(),
        }
    }

    #[test]
    fn h05_r4_03_memory_usage_admission_blocks_revoked_requester_or_recipient_without_partial_verdict()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = RootStore::initialize(dir.path(), &mut SystemEnvironment).expect("init store");
        let cfg = json!({
            "schema_version": 1,
            "event_id": "cfg-r4-mem-1",
            "expected_revision": 0,
            "reason": "Bootstrap H05-R4 memory usage test root",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "delegation": { "max_depth": 4 },
            "identities": [
                { "subject": "admin-root", "integrity": 3, "roles": ["admin", "requester", "approver", "effect"], "token": ADMIN_TOKEN },
                { "subject": "requester", "integrity": 2, "roles": ["effect"], "token": REQUESTER_TOKEN },
                { "subject": "approver-peer", "integrity": 2, "roles": ["approver"], "token": "r4-mem-approver-bearer-012345678" }
            ]
        });
        store
            .trust("config-apply", &serde_json::to_vec(&cfg).unwrap(), "")
            .expect("config-apply");

        let at = go_time("2026-12-28T10:30:00Z");
        let mut work = Work {
            schema_version: 1,
            revision: 7,
            id: "work-memory-r4".into(),
            title: "Memory scope R4".into(),
            objective: "Exact context".into(),
            scope: "fixture".into(),
            criteria: Some(vec!["Current evidence".into()]),
            ..Default::default()
        };
        let mut receiver = Task::default();
        receiver.id = "target".into();
        receiver.title = "Receiver task".into();
        receiver.status = "todo".into();
        receiver.criteria = Some(vec!["Observe context".into()]);
        let mut dialogue0 = Task::default();
        dialogue0.id = "dialogue-0".into();
        dialogue0.brainstorm = true;
        dialogue0.question = "Question zéro".into();
        dialogue0.answers = Some(vec![BrainstormAnswer {
            attempt: "agent-0".into(),
            text: "Réponse zéro".into(),
            at: String::new(),
        }]);
        let mut dialogue1 = Task::default();
        dialogue1.id = "dialogue-1".into();
        dialogue1.brainstorm = true;
        dialogue1.question = "Question un".into();
        dialogue1.answers = Some(vec![BrainstormAnswer {
            attempt: "agent-1".into(),
            text: "Réponse un".into(),
            at: String::new(),
        }]);
        work.tasks = Some(vec![receiver, dialogue0, dialogue1]);

        let mut launch = Launch {
            summary_selection: Some(Box::new(MemorySummarySelection {
                schema_version: 1,
                cutoff: 4,
                reason: "Explicit memory choice".into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        launch.task_id = "target".into();
        launch.role = "worker".into();
        for hit in crate::project_memory::dialogue_hits(&work) {
            launch
                .summary_selection
                .as_mut()
                .unwrap()
                .dialogues
                .get_or_insert_with(Vec::new)
                .push(hit.ref_);
        }
        let choice = launch.summary_selection.as_mut().unwrap();
        let (packet, sources) =
            crate::memory_summary_selection::summary_sources(dir.path(), &work, "target", choice)
                .expect("summary_sources");
        choice.source_sha256 = packet.sha256;
        choice.protected = Some(vec![
            MemorySummaryProtection {
                id: "current".into(),
                message: sources[0].id.clone(),
                kind: "evidence".into(),
                state: "historical".into(),
            },
            MemorySummaryProtection {
                id: "intent".into(),
                message: sources[1].id.clone(),
                kind: "intention".into(),
                state: "future".into(),
            },
            MemorySummaryProtection {
                id: "evidence".into(),
                message: sources[2].id.clone(),
                kind: "evidence".into(),
                state: "historical".into(),
            },
        ]);

        let sc = Scope {
            work_id: work.id.clone(),
            plan_version: 2,
            plan_digest: sha_hex('d'),
        };
        let target_b = MemoryUsageTarget {
            scope: sc.clone(),
            task: launch.task_id.clone(),
            recipient: BindingActor {
                principal: principal("receiver-b", "service"),
                instance_id: "recv-inst-b".into(),
            },
        };
        let target_c = MemoryUsageTarget {
            scope: sc.clone(),
            task: launch.task_id.clone(),
            recipient: BindingActor {
                principal: principal("receiver-c", "service"),
                instance_id: "recv-inst-c".into(),
            },
        };

        let binding_b =
            memory_summary_usage_binding(dir.path(), &work, &launch, &target_b).expect("binding B");
        let reqs_b = binding_b
            .requests("mem-ev-b", "grant-mem-req")
            .expect("requests B");
        let req_perms: Vec<Permission> = reqs_b
            .iter()
            .map(|q| perm(&q.operation, &q.resource))
            .collect();
        let recv_perms: Vec<Permission> = binding_b
            .projection
            .as_ref()
            .unwrap()
            .sources
            .iter()
            .filter(|s| s.transmit)
            .map(|s| perm("memory.read", &s.resource))
            .collect();

        let not_before = Some(go_time("2026-10-01T00:00:00Z"));
        let expires_at = Some(go_time("2027-10-01T00:00:00Z"));
        let issuer = actor("admin-root", "service", "");
        let requester_actor = actor("requester", "service", "");

        let mut grants = BTreeMap::new();
        grants.insert(
            "grant-mem-req".to_owned(),
            Grant {
                id: "grant-mem-req".to_owned(),
                parent_id: String::new(),
                issuer: issuer.clone(),
                holder: requester_actor.clone(),
                scope: sc.clone(),
                trust_revision: 1,
                permissions: req_perms,
                delegable: vec![],
                not_before,
                expires_at,
                revoked_at: None,
            },
        );
        grants.insert(
            "grant-recv-b".to_owned(),
            Grant {
                id: "grant-recv-b".to_owned(),
                parent_id: String::new(),
                issuer: issuer.clone(),
                holder: actor("receiver-b", "service", "recv-inst-b"),
                scope: sc.clone(),
                trust_revision: 1,
                permissions: recv_perms.clone(),
                delegable: vec![],
                not_before,
                expires_at,
                revoked_at: None,
            },
        );
        grants.insert(
            "grant-recv-c".to_owned(),
            Grant {
                id: "grant-recv-c".to_owned(),
                parent_id: String::new(),
                issuer,
                holder: actor("receiver-c", "service", "recv-inst-c"),
                scope: sc.clone(),
                trust_revision: 1,
                permissions: recv_perms,
                delegable: vec![],
                not_before,
                expires_at,
                revoked_at: None,
            },
        );

        let mut instances = BTreeMap::new();
        instances.insert(
            "recv-inst-b".to_owned(),
            Instance {
                id: "recv-inst-b".to_owned(),
                logical_agent_id: "logical-recv-b".to_owned(),
                principal: principal("receiver-b", "service"),
                scope: sc.clone(),
                grant_id: "grant-recv-b".to_owned(),
                binding_id: "bind-recv-b".to_owned(),
                revoked_at: None,
            },
        );
        instances.insert(
            "recv-inst-c".to_owned(),
            Instance {
                id: "recv-inst-c".to_owned(),
                logical_agent_id: "logical-recv-c".to_owned(),
                principal: principal("receiver-c", "service"),
                scope: sc.clone(),
                grant_id: "grant-recv-c".to_owned(),
                binding_id: "bind-recv-c".to_owned(),
                revoked_at: None,
            },
        );

        let snapshot = Snapshot {
            schema: 1,
            revision: 1,
            grants,
            instances,
        };
        let roots = BTreeSet::from([
            "grant-mem-req".to_owned(),
            "grant-recv-b".to_owned(),
            "grant-recv-c".to_owned(),
        ]);
        store
            .apply_identity_authority(ADMIN_TOKEN, &snapshot, &sc, &roots, Some(1), Some(0))
            .expect("apply memory authority");

        let ids_b = MemoryUsageDecisionIds {
            event_id: "mem-ev-b".to_owned(),
            requester_grant: "grant-mem-req".to_owned(),
            recipient_grant: "grant-recv-b".to_owned(),
        };
        let ids_c = MemoryUsageDecisionIds {
            event_id: "mem-ev-c".to_owned(),
            requester_grant: "grant-mem-req".to_owned(),
            recipient_grant: "grant-recv-c".to_owned(),
        };

        let hits = AtomicUsize::new(0);
        let decision_b = store
            .with_memory_usage_admission(
                REQUESTER_TOKEN,
                &work,
                &launch,
                &target_b,
                &ids_b,
                &requester_actor,
                "",
                "",
                "bind-recv-b",
                &sha_hex('e'),
                at,
                Some(1),
                Some(1),
                None,
                |adm| {
                    assert!(!adm.decision().requester.is_empty());
                    assert!(!adm.decision().recipient.is_empty());
                    assert_eq!(adm.snapshot_revision(), 1);
                    hits.fetch_add(1, Ordering::SeqCst);
                    adm.decision().clone()
                },
            )
            .expect("initial memory usage admission B succeeds");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        store
            .revoke_identity_grant(ADMIN_TOKEN, "grant-recv-b", at, Some(1))
            .expect("revoke recipient B grant");
        let err_b = store
            .with_memory_usage_admission(
                REQUESTER_TOKEN,
                &work,
                &launch,
                &target_b,
                &ids_b,
                &requester_actor,
                "",
                "",
                "bind-recv-b",
                &sha_hex('e'),
                at,
                Some(1),
                Some(2),
                Some(&decision_b),
                |_| {
                    hits.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap_err();
        assert_eq!(err_b.code(), "agent-identity-grant-inactive");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        store
            .with_memory_usage_admission(
                REQUESTER_TOKEN,
                &work,
                &launch,
                &target_c,
                &ids_c,
                &requester_actor,
                "",
                "",
                "bind-recv-c",
                &sha_hex('e'),
                at,
                Some(1),
                Some(2),
                None,
                |adm| {
                    assert_eq!(adm.snapshot_revision(), 2);
                    hits.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("independent memory target C succeeds while B is revoked");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // Revoking the requester grant itself blocks target C without partial verdict.
        store
            .revoke_identity_grant(ADMIN_TOKEN, "grant-mem-req", at, Some(2))
            .expect("revoke requester grant");
        let err_req = store
            .with_memory_usage_admission(
                REQUESTER_TOKEN,
                &work,
                &launch,
                &target_c,
                &ids_c,
                &requester_actor,
                "",
                "",
                "bind-recv-c",
                &sha_hex('e'),
                at,
                Some(1),
                Some(3),
                None,
                |_| {
                    hits.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap_err();
        assert_eq!(err_req.code(), "agent-identity-grant-inactive");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        store.close().expect("close store");
    }
}
