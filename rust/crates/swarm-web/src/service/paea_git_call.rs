//! Trusted single-intent HTTP consumer of the guarded PAEA Git transfer and
//! promote calls. One exact prepared call, provisioned outside HTTP, is
//! consumed at most once through one authenticated POST; no request selects a
//! root, proposal, operation, declaration, pin or password. Both root paths
//! are trusted startup inputs, never request data, and both prepared physical
//! witnesses are checked against the actually opened roots before any session
//! publication or consumption.
use super::{close, root, HttpServiceError as E, NativeHttpService, RouteBody};
use http::{Method, Request};
use std::path::PathBuf;
use swarm_engine::{check_command_input_size, RootStore, RootStoreError};
use swarm_enrollment_authority::{
    authenticated_control::{AuthenticatedControl, CloseError, Context as UseContext},
    authenticated_startup, paea_action::Request as PaeaRequest,
};
use swarm_enrollment_state::Head;

/// Project the first attributed promotion observation through HTTP, Root and
/// IO wrappers. Primary causes precede independent cleanup; different calls are
/// never merged. Missing metadata is not an absence-of-effect claim. This pure
/// projection performs no readback, mutation, authentication or retry.
pub(super) fn error_observation(error: &E) -> Option<serde_json::Value> {
    use std::error::Error;
    let mut pending: Vec<&(dyn Error + 'static)> = vec![error];
    let mut seen: Vec<*const dyn Error> = Vec::new();
    while let Some(cause) = pending.pop() {
        let pointer = cause as *const dyn Error;
        if seen.iter().any(|prior| std::ptr::eq(*prior, pointer)) { continue; }
        seen.push(pointer);
        if let Some(promotion) = cause.downcast_ref::<swarm_engine::PaeaGitPromoteCallError>() {
            return Some(promotion.public_effect_observation());
        }
        if let Some(E::Close { primary, cleanup }) = cause.downcast_ref::<E>() {
            pending.push(cleanup.as_ref());
            if let Some(primary) = primary { pending.push(primary.as_ref()); }
            continue;
        }
        if let Some(source) = cause.downcast_ref::<PaeaGitCallSourceError>() {
            pending.extend(source.branches().into_iter().rev());
            continue;
        }
        pending.extend(swarm_engine::native_error_links(cause).children.into_iter()
            .rev().map(|(_, child)| child));
    }
    None
}

/// One exact prepared PAEA Git call with the trusted startup paths of BOTH
/// roots it binds (service and separate project), held outside HTTP between
/// preparation and single consumption. The prepared witnesses keep both
/// physical roots alive inside this process; the operator provisions the
/// exact permission out of band and opens the authority from the provisioned
/// declaration. This is a trusted startup input, not a queue, an identity
/// provider or a grant issuer: no account is created, no permission is minted
/// and no second run exists after the one-shot call.
pub struct PaeaGitCallSource {
    prepared: Prepared,
    /// Trusted startup path of the service root (the web Root itself); never
    /// request data. The path designates nothing by itself; the prepared
    /// physical witness comparison at bind and consumption is the contract.
    service_path: PathBuf,
    /// Trusted startup path of the separate project root; never request data.
    project_path: PathBuf,
}
/// The guarded native preparation itself performs no reference effect; only
/// the engine consumers below publish or read durable state under authority.
enum Prepared {
    /// Pack import observation (one-shot transfer job, no ref effect).
    Transfer(swarm_engine::PaeaGitTransferCall),
    /// Promotion with OLD-fenced commit or the explicit reconciliation
    /// observation (historical journal effect plus current direct Git ref).
    Promote(swarm_engine::PaeaGitPromoteCall),
}
impl PaeaGitCallSource {
    /// Trusted startup construction of a prepared transfer call source; both
    /// paths must be the same canonical roots the preparation witnesses bound.
    /// Nothing here performs IO or grants authority.
    pub fn new_transfer(
        prepared: swarm_engine::PaeaGitTransferCall,
        service_path: PathBuf,
        project_path: PathBuf,
    ) -> Self {
        Self {
            prepared: Prepared::Transfer(prepared),
            service_path,
            project_path,
        }
    }
    /// Trusted startup construction of a prepared promote call source; both
    /// paths must be the same canonical roots the preparation witnesses bound.
    /// Nothing here performs IO or grants authority.
    pub fn new_promote(
        prepared: swarm_engine::PaeaGitPromoteCall,
        service_path: PathBuf,
        project_path: PathBuf,
    ) -> Self {
        Self {
            prepared: Prepared::Promote(prepared),
            service_path,
            project_path,
        }
    }
    /// Stable protocol query spelling; both bind Service::GitPromotion.
    pub fn kind(&self) -> &'static str {
        match &self.prepared {
            Prepared::Transfer(_) => "transfer",
            Prepared::Promote(_) => "promote",
        }
    }
    /// Declared proposal to review verbatim; presentation only, no authority.
    pub fn proposal(&self) -> &swarm_protection_contract::Proposal {
        match &self.prepared {
            Prepared::Transfer(prepared) => prepared.proposal(),
            Prepared::Promote(prepared) => prepared.proposal(),
        }
    }
    /// Declared admission context retained verbatim; not an attestation.
    pub fn context(&self) -> &swarm_protection_contract::AdmissionContext {
        match &self.prepared {
            Prepared::Transfer(prepared) => prepared.context(),
            Prepared::Promote(prepared) => prepared.context(),
        }
    }
    /// Trusted startup path of the separate project root; never request data.
    /// Exposed read-only for the preview route's own root observation.
    pub fn project_path(&self) -> &std::path::Path {
        &self.project_path
    }
    /// Freeze one exact business Trust command (operation + canonical bytes)
    /// and prepare its fresh physical witness against THIS source's own project
    /// root. Trusted startup input only: no grant, no approval captured. Must
    /// run BEFORE `open()` — the exact `trust-action` permission derived from
    /// these bytes (witness root digest + operation + request digest) is what
    /// the operator provisions into the signed enrollment, so the held grant can
    /// never authorize a different operation, root or command. The returned
    /// source is bound to the authority with `open_git_call_with_approval`.
    /// Errors: prepare, project-close and witness-close failures stay typed
    /// `RootStoreError`s. On any failure path the opened project and any
    /// acquired witness are closed explicitly and every cause is retained
    /// (a successful witness beside a failed project close is itself closed
    /// and its outcome joined); nothing is left open.
    pub fn prepare_approval(
        &self,
        operation: swarm_enrollment_authority::trust_action::Operation,
        command: &[u8],
    ) -> Result<super::PaeaGitCallApprovalSource, RootStoreError> {
        let project = RootStore::open(&self.project_path, true)?;
        let result = project.trust_enrollment_request(operation, command);
        let closed = project.close();
        match (result, closed) {
            (Ok(prepared), Ok(())) => Ok(super::PaeaGitCallApprovalSource {
                prepared,
                operation,
                command: command.to_vec(),
            }),
            (Err(cause), Ok(())) => Err(cause),
            // The prepared witness succeeded but the project root failed to
            // close: close the owned witness explicitly and retain its own
            // outcome beside the close cause (no cause is dropped or replaced
            // by a bare code).
            (Ok(witness), Err(cleanup)) => match witness.close() {
                Ok(()) => Err(cleanup),
                Err(witness_close) => Err(RootStoreError::Cleanup {
                    primary: Some(Box::new(cleanup)),
                    cleanup: Box::new(witness_close),
                }),
            },
            (Err(cause), Err(cleanup)) => Err(RootStoreError::Cleanup {
                primary: Some(Box::new(cause)),
                cleanup: Box::new(cleanup),
            }),
        }
    }
    /// Compare both prepared physical witnesses against the actually opened
    /// service and project roots, exactly as bind and consumption do; the
    /// preview route uses this read-only observation, which performs no IO
    /// beyond the witnesses' inode observation and grants no authority.
    pub fn binding_matches(
        &self,
        project: &RootStore,
        service: &RootStore,
    ) -> Result<bool, RootStoreError> {
        match &self.prepared {
            Prepared::Transfer(prepared) => prepared.binding_matches(project, service),
            Prepared::Promote(prepared) => prepared.binding_matches(project, service),
        }
    }
    /// Exact permission data to provision separately, never an issued grant.
    pub fn request(&self) -> &PaeaRequest {
        match &self.prepared {
            Prepared::Transfer(prepared) => prepared.request(),
            Prepared::Promote(prepared) => prepared.request(),
        }
    }
    /// Explicitly release both held storage witnesses on every refusal path
    /// before `open()` consumes this source; `open()` owns the same release on
    /// its own startup refusal. Reuses the existing typed engine close; no
    /// authority, permission, persisted data or root state changes. Consuming
    /// `self` keeps every owner closed exactly once and a closed source cannot
    /// be opened afterwards.
    pub fn close_prepared(self) -> Result<(), RootStoreError> {
        match self.prepared {
            Prepared::Transfer(prepared) => prepared.close(),
            Prepared::Promote(prepared) => prepared.close(),
        }
    }
    /// Read-only observation of the durable Trust approval binding these exact
    /// canonical action bytes in the project root's own state, current at this
    /// last use. One bounded Trust read under the shared reservation decides
    /// both binding and freshness atomically; no approval is created, amended
    /// or re-interpreted here.
    fn agreement(
        &self,
        raw: &[u8],
    ) -> Result<Option<swarm_engine::PaeaGitAgreementMatch>, E> {
        let project = RootStore::open(&self.project_path, false)
            .map_err(|cause| root("paea-git-call-agreement-open", cause))?;
        let result = project.paea_git_agreement_match(raw);
        let closed = project.close();
        let value = match (result, closed) {
            (Ok(value), Ok(())) => Ok(value),
            (Ok(_), Err(cleanup)) => Err(root("paea-git-call-agreement-close", cleanup.into())),
            (Err(cause), Ok(())) => Err(root("paea-git-call-agreement", cause)),
            (Err(cause), Err(cleanup)) => Err(root(
                "paea-git-call-agreement",
                RootStoreError::Cleanup {
                    primary: Some(Box::new(cause)),
                    cleanup: Box::new(cleanup),
                },
            )),
        };
        value
    }
}
/// Startup/close causes are independent; a close failure is never consumption.
/// No path, pin, password, proposal or private nested diagnostic is formatted.
pub struct PaeaGitCallSourceError {
    pub startup: Option<authenticated_startup::Error>,
    pub authority_close: Option<CloseError>,
    pub prepared_close: Option<RootStoreError>,
}

/// One exact business Trust command frozen at trusted startup and bound to the
/// prepared call's own project-root witness: the enrolled permission, the
/// operation and the canonical bytes are fixed here, never by a request. No IO
/// beyond the prepare-time witness, no grant, no captured approval.
pub struct PaeaGitCallApprovalSource {
    prepared: swarm_engine::TrustEnrollmentRequest,
    operation: swarm_enrollment_authority::trust_action::Operation,
    command: Vec<u8>,
}
impl PaeaGitCallApprovalSource {
    /// Exact permission data to provision separately for the operator, never
    /// an issued grant. The same digest pair the status route reports.
    pub fn request(&self) -> &swarm_enrollment_authority::trust_action::Request {
        self.prepared.request()
    }
    /// Frozen operation; the approval route accepts no other.
    pub fn operation(&self) -> swarm_enrollment_authority::trust_action::Operation {
        self.operation
    }
    /// Canonical command bytes frozen at startup; the request body must be
    /// exactly these bytes (digest comparison), never a caller-selected term.
    pub fn command(&self) -> &[u8] {
        &self.command
    }
    /// Engine-side prepared enrollment request; consumed only by the guarded
    /// `call_trust_as_enrolled` chain, never exposed through any request path.
    pub(super) fn engine_request(&self) -> &swarm_engine::TrustEnrollmentRequest {
        &self.prepared
    }
    /// Explicitly release the held project witness on every refusal path
    /// before `bind_git_call_with_approval` attaches it to the held authority;
    /// `bind_approval` and the authority's own `close` own the same release
    /// afterwards. Reuses the existing typed engine close; no authority,
    /// permission, persisted data or root state changes. Consuming `self`
    /// keeps every owner closed exactly once.
    pub fn close_prepared(self) -> Result<(), RootStoreError> {
        self.prepared.close()
    }
}
impl PaeaGitCallSourceError {
    /// Complete retained causes; source() alone cannot enumerate cleanup errors.
    pub fn branches(&self) -> Vec<&(dyn std::error::Error + 'static)> {
        let mut causes: Vec<&(dyn std::error::Error + 'static)> = Vec::new();
        if let Some(e) = &self.startup {
            causes.push(e);
        }
        if let Some(e) = &self.authority_close {
            causes.push(e);
        }
        if let Some(e) = &self.prepared_close {
            causes.push(e);
        }
        causes
    }
}
impl std::fmt::Display for PaeaGitCallSourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("paea-git-call-source-failed")
    }
}
impl std::fmt::Debug for PaeaGitCallSourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for PaeaGitCallSourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.branches().into_iter().next()
    }
}

/// Join one promote reply with a root close. When the close fails after a
/// known engine outcome, the outcome is retained in a typed observation
/// envelope error before the generic close, so a recorded/replayed
/// publication or a reconciliation observation is never erased by an
/// independent cleanup refusal. Every other
/// shape reuses the existing generic close unchanged; no service-level state
/// is consulted and no cause is suppressed.
fn close_known(
    reply: Result<serde_json::Value, E>,
    closed: Result<(), RootStoreError>,
    known: Option<swarm_engine::PaeaGitPromoteOutcome>,
) -> Result<serde_json::Value, E> {
    if !matches!((&reply, &closed), (Ok(_), Err(_))) {
        return close(reply, closed);
    }
    match (reply, closed, known) {
        (Ok(_), Err(cleanup), Some(outcome)) => Err(root(
            "paea-git-call-known",
            RootStoreError::PaeaGitPromoteCall(Box::new(
                swarm_engine::PaeaGitPromoteCallError::Effect {
                    outcome: Some(outcome),
                    cause: cleanup,
                },
            )),
        )),
        (reply, closed, _) => close(reply, closed),
    }
}
/// One exact prepared call plus its current held authority, kept alive until
/// the single authenticated consumption or an explicit source close. An
/// optional prepared approval command (frozen operation + exact bytes bound to
/// the same project root) may be attached before serving; it is the only
/// sanctioned business-command channel onto the project root and nothing about
/// it is selectable by a request.
pub struct PaeaGitCallAuthority {
    source: PaeaGitCallSource,
    authority: AuthenticatedControl,
    head: Head,
    approval: Option<super::PaeaGitCallApprovalSource>,
}
impl PaeaGitCallAuthority {
    /// Read-only held authority/head access for the approval execution; both
    /// stay owned here and are never exposed through any request path.
    pub(super) fn approval_parts(&self) -> (&AuthenticatedControl, &Head) {
        (&self.authority, &self.head)
    }
    /// Read-only observation of the bound approval, if any.
    pub(super) fn bound_approval(&self) -> Option<&super::PaeaGitCallApprovalSource> {
        self.approval.as_ref()
    }
    /// Attach the prepared approval as the single bound approval command.
    pub(super) fn attach_approval(&mut self, source: super::PaeaGitCallApprovalSource) {
        self.approval = Some(source);
    }
}
impl PaeaGitCallSource {
    /// Open only an independently provisioned protected declaration/pin for
    /// this exact operator after the owner provisioned the prepared
    /// permission. On startup refusal the owned prepared call is closed and
    /// its cause retained beside the fixed refusal; no account is created, no
    /// head adopted and no grant issued.
    pub fn open(
        self,
        declaration: &str,
        pin: &str,
    ) -> Result<PaeaGitCallAuthority, PaeaGitCallSourceError> {
        match authenticated_startup::open(&swarm_enrollment_state::Context::new(), declaration, pin)
        {
            Ok((authority, head)) => Ok(PaeaGitCallAuthority {
                source: self,
                authority,
                head,
                approval: None,
            }),
            Err(startup) => Err(PaeaGitCallSourceError {
                startup: Some(startup),
                authority_close: None,
                prepared_close: self.close_prepared().err(),
            }),
        }
    }
}
impl PaeaGitCallAuthority {
    /// Read-only access to the held preparation for the preview route; no
    /// consumption, close or authority operation is reachable through it.
    pub(super) fn source(&self) -> &PaeaGitCallSource {
        &self.source
    }
    /// Public startup observation only; this does not authenticate the next
    /// call or promise that the held grant remains current. No secret body.
    pub(super) fn capability(&self) -> serde_json::Value {
        serde_json::json!({
            "scope":"single_prepared_git_call",
            "reason":"trusted-single-intent-git-call-bound",
            "call":self.source.kind(),
            "service":self.source.request().service().as_str(),
            "operation":self.source.request().operation().as_str(),
            "root_digest":self.source.request().root_digest(),
            "action_digest":self.source.request().action_digest(),
        })
    }
    /// Minimal startup observation served by the cookie-only status route
    /// (`GET /api/v1/paea/git-call`): the `bound` boolean ONLY. Nothing
    /// derived from the selected prepared request passes — not the digests,
    /// and not the selected `call`/`service`/`operation` either: a closed
    /// vocabulary does not make the selected value a constant, and no
    /// declassification right is created (BLP-RET-05). The full capability
    /// (scope, reason, call, service, operation, exact digests) is served
    /// exclusively by the guarded preview route behind the CURRENT reader
    /// verdict (`RootStore::paea_reader_verdict`). This projection never
    /// authenticates, never promises currency and never echoes any prior
    /// read.
    pub(super) fn status_capability(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
    /// Compare the prepared physical witnesses against the actually opened
    /// service and project roots, before transport publication. Both bindings
    /// must match; this precedes and never replaces the engine-side recheck
    /// under the held authority inside the guarded call itself.
    pub(super) fn check_roots(
        &self,
        service: &RootStore,
        project: &RootStore,
    ) -> Result<(), RootStoreError> {
        let bound = match &self.source.prepared {
            Prepared::Transfer(prepared) => prepared.binding_matches(project, service)?,
            Prepared::Promote(prepared) => prepared.binding_matches(project, service)?,
        };
        if bound {
            Ok(())
        } else {
            Err(RootStoreError::Refused("paea-git-call-root-binding"))
        }
    }
    /// The trusted startup path of the separate project root; never request
    /// data. The listener opens it read-only for the bind-time witness check.
    pub(super) fn project_path(&self) -> &std::path::Path {
        &self.source.project_path
    }
    /// Run only the configured exact call. The body must be the exact request
    /// file bytes (canonical digest comparison) and the kind must match the
    /// prepared call; both roots are opened writable here — the engine
    /// consumers recompare both physical witnesses under the held authority
    /// and enforce separated roots. Authority AfterUse and business causes
    /// stay typed through the engine wrappers; no second run exists inside
    /// one prepared call. A failed project close pairs inside the service
    /// close pairing so no outcome is downgraded or hidden by cleanup alone.
    pub fn call(&self, kind: &str, raw: &[u8], password: &[u8]) -> Result<serde_json::Value, E> {
        use sha2::{Digest, Sha256};
        if kind != self.source.kind() {
            return Err(E::Refused("paea-git-call-kind"));
        }
        let digest = Sha256::digest(raw)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if digest != self.source.request().action_digest() {
            return Err(E::Refused("paea-git-call-request"));
        }
        // Captured-agreement guard: a durable Trust approval must bind these
        // exact canonical bytes and still be current at last use (one locked
        // read decides binding and freshness atomically). Absence, a non-exact
        // approval, a pending/denied action, a superseded approval and a
        // revision change since the approval are all the same explicit
        // refusal — the browser provides neither authority nor a replacement
        // action, and no fallback grants the call without a real agreement.
        // This precedes any root open and never substitutes the engine-side
        // authority, witness, plan and policy checks that follow, which are
        // retained for both operations. The gate covers the Commit operation
        // only: a prepared Reconcile consumes no agreement, reads the journal
        // and the current direct ref, and never publishes, reserves or writes.
        if self.source.request().operation()
            == swarm_enrollment_authority::paea_action::Operation::Commit
            && self.source.agreement(raw)?.is_none()
        {
            return Err(E::Refused("paea-git-call-agreement"));
        }
        let service = RootStore::open(&self.source.service_path, true)
            .map_err(|cause| root("paea-git-call-open", cause))?;
        // Retain the exact engine outcome of the promote call so a later root
        // close failure cannot erase a known recorded/replayed/reconciled
        // observation.
        let mut promote_outcome: Option<swarm_engine::PaeaGitPromoteOutcome> = None;
        let result = (|| {
            let project = RootStore::open(&self.source.project_path, true)
                .map_err(|cause| root("paea-git-call-open", cause))?;
            let reply: Result<serde_json::Value, E> = (|| {
                self.check_roots(&service, &project)
                    .map_err(|cause| root("paea-git-call-root", cause))?;
                match &self.source.prepared {
                    Prepared::Transfer(prepared) => {
                        let receipt = service
                            .call_paea_git_transfer(
                                &project,
                                prepared,
                                &self.authority,
                                &UseContext::new(),
                                &self.head,
                                password,
                            )
                            .map_err(|e| {
                                root(
                                    "paea-git-call",
                                    RootStoreError::PaeaGitTransferCall(Box::new(e)),
                                )
                            })?;
                        Ok(serde_json::json!({
                            "schema_version":receipt.schema_version,
                            "event":"paea-git-call-result",
                            "call":"transfer",
                            "outcome":"prepared",
                            "candidate":receipt.candidate,
                            "pack_bytes":receipt.pack_bytes,
                            "pack_digest":receipt.pack_digest,
                        }))
                    }
                    Prepared::Promote(prepared) => {
                        let outcome = service
                            .call_paea_git_promote(
                                &project,
                                prepared,
                                &self.authority,
                                &UseContext::new(),
                                &self.head,
                                password,
                            )
                            .map_err(|e| {
                                root(
                                    "paea-git-call",
                                    RootStoreError::PaeaGitPromoteCall(Box::new(e)),
                                )
                            })?;
                        promote_outcome = Some(outcome.clone());
                        Ok(match &outcome {
                            swarm_engine::PaeaGitPromoteOutcome::Recorded {
                                intent_id,
                                action_digest,
                                target_ref,
                                new_oid,
                                replayed,
                            } => serde_json::json!({
                                "schema_version":1,
                                "event":"paea-git-call-result",
                                "call":"promote",
                                "outcome":"recorded",
                                "intent_id":intent_id,
                                "action_digest":action_digest,
                                "target_ref":target_ref,
                                "new_oid":new_oid,
                                "replayed":replayed,
                            }),
                            // The explicit reconciliation observation is a
                            // structured outcome, never an empty success, a
                            // negative result or an absence claim: it carries
                            // the historical journal effect (if any) and the
                            // actual current direct Git ref (null only when
                            // Git successfully listed no exact direct ref).
                            // FR : observation de réconciliation ; l'oid
                            // observé n'impute jamais la cause à l'intention.
                            swarm_engine::PaeaGitPromoteOutcome::Reconciled {
                                intent_id,
                                target_ref,
                                observed_oid,
                                recorded_effect,
                            } => serde_json::json!({
                                "schema_version":1,
                                "event":"paea-git-call-result",
                                "call":"promote",
                                "outcome":"reconciled",
                                "intent_id":intent_id,
                                "target_ref":target_ref,
                                "observed_oid":observed_oid,
                                "recorded_effect":recorded_effect,
                            }),
                        })
                    }
                }
            })();
            let closed = project.close();
            close_known(reply, closed, promote_outcome.clone())
        })();
        let closed = service.close();
        close_known(result, closed, promote_outcome)
    }
    /// Explicitly release the held authority and the prepared witnesses after
    /// all requests drain or on any refusal; all independent causes retained.
    /// This neither revokes the signed grant nor removes any persisted data.
    pub fn close(mut self) -> Result<(), PaeaGitCallSourceError> {
        let approval_close = self.approval.take().map(|a| a.close_prepared().err());
        let authority_close = self.authority.close().err();
        let prepared_close = self.source.close_prepared().err();
        let approval_close = approval_close.flatten();
        if authority_close.is_some() || prepared_close.is_some() || approval_close.is_some() {
            Err(PaeaGitCallSourceError {
                startup: None,
                authority_close,
                prepared_close: match (prepared_close, approval_close) {
                    (None, None) => None,
                    (Some(single), None) | (None, Some(single)) => Some(single),
                    (Some(primary), Some(cleanup)) => Some(RootStoreError::Cleanup {
                        primary: Some(Box::new(primary)),
                        cleanup: Box::new(cleanup),
                    }),
                },
            })
        } else {
            Ok(())
        }
    }
}
impl NativeHttpService {
    /// Read-only startup observation behind the ordinary session/Host/CSRF
    /// gate: `GET /api/v1/paea/git-call` reports whether a prepared call is
    /// bound, with its public capability and no consumption, secret or Root
    /// IO. An explicit `bound:false` distinguishes "no source bound" from a
    /// refused request; the operator never has to consume the one-shot call
    /// to observe its state (configured/applied/observed stay distinct).
    /// Read-only startup observation behind the ordinary session/Host/CSRF
    /// gate: `GET /api/v1/paea/git-call` reports ONLY whether a prepared call
    /// is bound — `bound:true` with a Null `capability`, no IO, secret or
    /// consumption. Under the BLP reader frontier (BLP-RET-05) NOTHING
    /// derived from the selected prepared request is served here — not the
    /// exact digests, and not the selected call/service/operation: not to a
    /// bare session, an unknown token, a disabled identity or an uncleared
    /// reader. Every refusal variant and the authorized full reading (full
    /// capability projection) stay on the guarded preview route (see
    /// `reader_bearer_token` and `RootStore::paea_reader_verdict`). An
    /// explicit `bound:false` distinguishes "no call prepared" from a refused
    /// request.
    pub(super) fn paea_git_call_status(&self) -> Result<RouteBody, E> {
        let reply = serde_json::json!({
            "schema_version":1,
            "event":"paea-git-call-status",
            "bound":self.paea_git_call.is_some(),
            "capability":self.paea_git_call.as_ref().map(|a|a.status_capability()),
        });
        Ok(RouteBody::plain(
            serde_json::to_vec(&reply).map_err(E::ResponseJson)?,
        ))
    }
    /// Trusted single-intent consumption route behind the ordinary
    /// session/Host/CSRF gate: `POST /api/v1/paea/git-call?call=transfer|promote`
    /// with header `Authorization: Enrollment <base64(password)>` and the
    /// exact request-file bytes as body. Any other method/kind/credential
    /// shape refuses before any Root open; a missing or already closed source
    /// refuses without consuming anything.
    pub(super) fn paea_git_call(&self, r: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        if r.method() == Method::GET || r.method() == Method::HEAD {
            return self.paea_git_call_status();
        }
        if r.method() != Method::POST {
            return Err(E::Method("POST"));
        }
        let kind = r
            .uri()
            .query()
            .and_then(|q| q.strip_prefix("call="))
            .filter(|k| matches!(*k, "transfer" | "promote"))
            .ok_or(E::Refused("paea-git-call-kind-required"))?;
        check_command_input_size(r.body()).map_err(E::Input)?;
        if r.headers().get_all(http::header::AUTHORIZATION).iter().count() > 1 {
            return Err(E::Refused("trust-authentication-header"));
        }
        let source = self
            .paea_git_call
            .as_ref()
            .ok_or(E::Refused("paea-git-call-source-unavailable"))?;
        let encoded = r
            .headers()
            .get(http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Enrollment "))
            .ok_or(E::Refused("paea-git-call-credential"))?;
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let mut password = zeroize::Zeroizing::new(Vec::new());
        URL_SAFE_NO_PAD
            .decode_vec(encoded, &mut password)
            .map_err(|_| E::Refused("paea-git-call-credential"))?;
        if password.is_empty() {
            return Err(E::Refused("paea-git-call-credential"));
        }
        let reply = source.call(kind, r.body(), password.as_slice())?;
        Ok(RouteBody::plain(
            serde_json::to_vec(&reply).map_err(E::ResponseJson)?,
        ))
    }
}


#[cfg(test)]
mod public_observation_tests {
    use super::*;

    /// Construct only a typed observation fixture, with no Root or Git effect.
    fn recorded_error() -> E {
        root("fixture-close", RootStoreError::PaeaGitPromoteCall(Box::new(
            swarm_engine::PaeaGitPromoteCallError::Effect {
                outcome: Some(swarm_engine::PaeaGitPromoteOutcome::Recorded {
                    intent_id: "intent".into(), action_digest: "digest".into(),
                    target_ref: "refs/heads/release".into(), new_oid: "candidate".into(), replayed: false,
                }), cause: RootStoreError::Refused("fixture-close"),
            },
        )))
    }

    #[test]
    fn public_error_body_retains_recorded_effect() {
        let reply = super::super::error_reply(recorded_error(), false).unwrap();
        assert!(!reply.response.status().is_success());
        let value: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
        assert_eq!(value["paea_git_effect"]["state"], "recorded");
        assert_eq!(value["paea_git_effect"]["intent_id"], "intent");
        assert_eq!(value["paea_git_effect"]["new_oid"], "candidate");
    }

    #[test]
    fn public_error_body_keeps_unproven_history_unknown() {
        let error = root("fixture-pre-effect", RootStoreError::PaeaGitPromoteCall(Box::new(
            swarm_engine::PaeaGitPromoteCallError::Action(RootStoreError::Refused("fixture-refusal")),
        )));
        let reply = super::super::error_reply(error, false).unwrap();
        let value: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
        assert_eq!(value["paea_git_effect"]["state"], "unknown");
        assert!(value["paea_git_effect"].get("intent_id").is_none());
    }

    #[test]
    fn head_retains_typed_observation_without_a_body() {
        let reply = super::super::error_reply(recorded_error(), true).unwrap();
        assert!(reply.response.body().is_empty());
        let observation = error_observation(reply.failure.as_ref().unwrap()).unwrap();
        assert_eq!(observation["state"], "recorded");
    }

    #[test]
    fn unrelated_error_does_not_invent_paea_metadata() {
        let reply = super::super::error_reply(E::Refused("fixture-unrelated"), false).unwrap();
        let value: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
        assert!(value.get("paea_git_effect").is_none());
    }
}
