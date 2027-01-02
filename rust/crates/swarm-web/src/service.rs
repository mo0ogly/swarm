//! Typed HTTP dispatcher with a separate owner-observed HTTP/1 transport.
//! Supported Go paths are deliberately partial; unknown operations never fall back.
use crate::{LocalWebAuthority, WebAccessError, WebPrincipal};
mod listener;
#[cfg(test)]
mod status_tests;
mod live;
mod live_events;
mod otel;
mod login;
mod native_admin;
mod native_preparation;
mod transport;
pub use transport::{NativeOutcomeObserver, NativeRefusalObserver, NativeRequestError, NativeServerReport};
mod observation;
mod settings;
mod paea_reconcile;
mod trust;
mod trust_enrollment;
pub use trust_enrollment::{TrustEnrollmentSource, TrustEnrollmentSourceError};
#[cfg(target_os = "linux")]
mod paea_git_call;
mod paea_git_call_preview;
#[cfg(target_os = "linux")]
mod paea_git_call_approval;
#[cfg(target_os = "linux")]
pub use paea_git_call::{PaeaGitCallAuthority, PaeaGitCallSourceError};
#[cfg(target_os = "linux")]
pub use paea_git_call::PaeaGitCallSource;
#[cfg(target_os = "linux")]
pub use paea_git_call::PaeaGitCallApprovalSource;
mod paea;
mod planning;
mod workflow_architecture;
mod lifecycle_inventory;
mod mission;
mod cockpit_read;
mod observer;
mod swl;
mod work_budget;
mod work_resume;
mod agent_logs;
mod task_actions;
#[cfg(target_os = "linux")]
mod operator_correction;
#[cfg(target_os = "linux")]
mod orchestration_signals;
mod agent_transcript;
mod pricing;
mod provider_policies;
mod provider_models;
mod provider_admin;
mod api_connections;
mod provider_wait;
mod log_query;
mod runtime_health;
mod session_visit;
mod log_read_policy;
mod activity;
mod activity_policy;
mod exchanges;
mod graph_performance;
mod graph_batch;
mod web_request_policy;
mod run_limits_admin;
mod api_connection_probe;
pub use api_connection_probe::ProviderProbeReceipt;
#[cfg(target_os = "linux")]
mod admin_budget;
#[cfg(target_os = "linux")]
mod reviewer_model;
#[cfg(target_os = "linux")]
mod quotas;
#[cfg(target_os = "linux")]
mod late_decision;
use http::{
    header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE},
    HeaderValue, Method, Request, Response, StatusCode,
};
pub use listener::{NativeHttpServer, NativeServerError};
pub use observation::{
    NativeJobOutcome, NativeObservationCause, NativeObservationFailure, NativeOutcomeRecord,
};
use serde::Deserialize;
use settings::SettingsOperation;
use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
};
use swarm_engine::{RootBinding, RootStore, RootStoreError, SystemEnvironment};
use swarm_wire_json::projection::{self, Fields, Kind};
/// Known settings-history entry returned by Root apply/replay, captured before
/// response encoding/close. Event revision differs from current revision when an
/// older event is replayed after later changes. This proves neither new bytes,
/// crash durability, authenticated operator identity nor a signed audit receipt.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RecordedConfiguration {
    pub event_id: String,
    pub event_revision: swarm_engine::SettingCount,
    pub current_revision: swarm_engine::SettingCount,
    pub replayed: bool,
}
/// Safe typed service failures; no raw body/header/credential appears in diagnostics.
/// Original causes and known recorded Work survive response/close aggregation.
pub enum HttpServiceError {
    /// Independent trusted-source startup/close causes beside any earlier error.
    EnrollmentSource { primary: Option<Box<Self>>, cause: Box<TrustEnrollmentSourceError> },
    /// Independent prepared-git-call startup/close causes beside any earlier
    /// error. A close failure is never consumption; no grant or head exists.
    #[cfg(target_os = "linux")]
    GitCallSource { primary: Option<Box<Self>>, cause: Box<PaeaGitCallSourceError> },
    /// Local output failure after a manual probe; possible contact survives.
    ProviderProbe { primary: Box<Self>, receipt: std::sync::Arc<ProviderProbeReceipt> },
    /// A known preparation receipt preceded a later response/close failure.
    PreparationRecorded { primary: Box<Self>, id: String, revision: i64 },
    ConfigurationRecorded {
        primary: Box<Self>,
        configuration: RecordedConfiguration,
    },
    ConfigurationState {
        primary: Box<Self>,
    },
    Session(swarm_engine::WebSessionError),
    SessionState {
        primary: Box<Self>,
    },
    Access(WebAccessError),
    Input(swarm_engine::CommandInputError),
    /// Pure PAEA input/binding/lifecycle refusal, preserving its typed cause.
    Protection(swarm_protection_contract::Error),
    Projection(projection::Error),
    Json(serde_json::Error),
    /// Server response serialization failed. Retains the original cause and
    /// reports500; unlike request JSON this never attributes failure to input.
    /// Any separate recorded-state wrapper remains authoritative.
    ResponseJson(serde_json::Error),
    LoginEncoding(std::str::Utf8Error),
    HeaderEncoding(http::header::InvalidHeaderValue),
    Model(swarm_engine::WorkError),
    Request(swarm_engine::Error),
    Root {
        operation: &'static str,
        cause: Box<RootStoreError>,
    },
    Close {
        primary: Option<Box<Self>>,
        cleanup: Box<RootStoreError>,
    },
    Recorded {
        primary: Box<Self>,
        work: String,
        revision: i64,
    },
    ResponseEncoding {
        primary: Box<Self>,
        cause: serde_json::Error,
    },
    /// A trusted auxiliary receipt survived a later response/close error.
    /// Not a failed cleanup action, business approval or retry permission.
    AuxiliaryState { primary:Box<Self>, effect:swarm_engine::AuxiliaryEffect },
    Method(&'static str),
    Refused(&'static str),
    /// Provider-telemetry store failure (OTLP ingest), cause retained.
    Telemetry(Box<swarm_engine::TelemetryStoreError>),
    /// OTLP body not decodable as the expected signal; cause retained.
    TelemetryInput(swarm_engine::TelemetryInputError),
    /// Typed `SWARM-APEX-HAMADA-R1` relay, revocation, or metrics failure.
    #[cfg(target_os = "linux")]
    LateDecision(Box<swarm_engine::LateDecisionError>),
    /// The SWL_ catalogue compiled into this binary is invalid: a server fault,
    /// never an empty catalogue nor a fault of the reader. Cause retained.
    SwlCatalogue(Box<swarm_engine::SwlCatalogueError>),
    /// Structured 409 Conflict JSON body (e.g. durable R4 revocation conflict)
    /// preserved alongside the typed conflict code without mutating mandate state.
    #[cfg(target_os = "linux")]
    ConflictDocument {
        code: &'static str,
        body: Vec<u8>,
    },
}
impl HttpServiceError {
    /// Fixed reason from the authenticated security observation producer.
    /// Only the direct Trust command refusal is projected. Authorization,
    /// decoder, storage and compound failures retain their existing output.
    fn security_schema_reason(&self) -> Option<&'static str> {
        let Self::Root { operation: "trust-command", cause } = self else {
            return None;
        };
        match cause.as_ref() {
            RootStoreError::Trust(error) if matches!(
                error.as_ref(), swarm_engine::TrustError::Invalid("security-schema-unsupported")
            ) => Some("security-schema-unsupported"),
            _ => None,
        }
    }

    /// Fixed reasons for the direct BLP preparation request refusal. Retain the
    /// distinction between decoding and field validation without rendering
    /// request fields, decoder details, or unrelated/compound errors.
    fn preparation_check_reason(&self) -> Option<&'static str> {
        let Self::Root { operation: "trust-command", cause } = self else {
            return None;
        };
        match cause.as_ref() {
            RootStoreError::Preparation(error) if error.code() == "blp-preparation-check-invalid" => {
                Some("blp-preparation-request-decode")
            }
            RootStoreError::Refused("blp-preparation-check-invalid") => {
                Some("blp-preparation-request-fields")
            }
            _ => None,
        }
    }

    /// Fixed public reason from strict checkpoint verification. Used by the
    /// HTTP reply and native observer without exposing the underlying error text.
    fn checkpoint_reason(&self) -> Option<&'static str> {
        match self {
            Self::Root { operation: "trust-verify-checkpoint", cause } => {
                cause.trust_failure().map(swarm_engine::TrustError::reason)
            }
            _ => None,
        }
    }

    /// Collect typed auxiliary effects through all primary and cleanup branches.
    /// No message parsing, mutation or inferred rollback; pending transport
    /// outcomes have their own accessor and must also be retained by their owner.
    pub fn auxiliary_effects(&self)->Vec<swarm_engine::AuxiliaryEffect> {
        let mut result=swarm_engine::auxiliary_effects(self);
        if let Self::AuxiliaryState{effect,..}=self{swarm_engine::extend_auxiliary_effects(&mut result,[effect.clone()]);}
        match self {
            Self::Close{primary,cleanup}=>{if let Some(primary)=primary {swarm_engine::extend_auxiliary_effects(&mut result,primary.auxiliary_effects())}swarm_engine::extend_auxiliary_effects(&mut result,swarm_engine::auxiliary_effects(cleanup.as_ref()));},
            Self::ProviderProbe{primary,..}|Self::PreparationRecorded{primary,..}|Self::Recorded{primary,..}|Self::ResponseEncoding{primary,..}|Self::AuxiliaryState{primary,..}|Self::SessionState{primary}|Self::ConfigurationState{primary}|Self::ConfigurationRecorded{primary,..}=>swarm_engine::extend_auxiliary_effects(&mut result,primary.auxiliary_effects()),
            _=>(),
        }result
    }
    /// Possible provider contact retained through primary/cleanup wrappers.
    /// False means no retained witness, never proof of remote rollback.
    pub fn provider_probe(&self)->Option<&std::sync::Arc<ProviderProbeReceipt>> {match self {
        Self::ProviderProbe{receipt,..}=>Some(receipt),
        Self::Close{primary,..}=>primary.as_deref().and_then(Self::provider_probe),
        Self::ResponseEncoding{primary,..}|Self::AuxiliaryState{primary,..}|Self::Recorded{primary,..}|Self::ConfigurationState{primary}|Self::ConfigurationRecorded{primary,..}|Self::SessionState{primary}|Self::PreparationRecorded{primary,..}=>primary.provider_probe(),_=>None,
    }}
    /// Retain trust outcomes through primary/secondary Root close and response
    /// encoding errors. None is unknown, never proof of rollback or retry safety.
    pub fn trust_publication(&self)->Option<&'static str>{match self{
      Self::EnrollmentSource{primary,..}=>primary.as_deref().and_then(Self::trust_publication),
      #[cfg(target_os = "linux")]
      Self::GitCallSource{primary,..}=>primary.as_deref().and_then(Self::trust_publication),
      Self::Root{cause,..}=>cause.trust_publication(),
      Self::Close{primary,cleanup}=>primary.as_deref().and_then(Self::trust_publication).or_else(||cleanup.trust_publication()),
      Self::ResponseEncoding{primary,..}|Self::AuxiliaryState{primary,..}|Self::Recorded{primary,..}|Self::ConfigurationState{primary}|Self::ConfigurationRecorded{primary,..}|Self::SessionState{primary}=>primary.trust_publication(),_=>None,
    }}

    /// Stable family only; it grants neither retry nor any business authority.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EnrollmentSource { .. } => "web-trust-enrollment-source",
            #[cfg(target_os = "linux")]
            Self::GitCallSource { .. } => "web-paea-git-call-source",
            Self::ProviderProbe { primary, .. } => primary.code(),
            Self::ConfigurationState { .. } | Self::ConfigurationRecorded { .. } => {
                "web-configuration-state-preserved"
            }
            Self::LoginEncoding(_) => "web-login-form-utf8-invalid",
            Self::HeaderEncoding(_) => "web-response-header-invalid",
            Self::Session(e) => e.code(),
            Self::SessionState { .. } => "web-session-state-preserved",
            Self::Access(e) => e.code(),
            Self::Input(e) => e.code(),
            Self::Protection(e) => e.code(),
            Self::Projection(_) | Self::Json(_) => "web-document-invalid",
            Self::ResponseJson(_) => "web-response-encoding",
            Self::SwlCatalogue(e) => e.code(),
            Self::Model(_) => "web-model-encoding",
            Self::Request(_) => "web-request-encoding",
            Self::Root { cause, .. } => cause.code(),
            Self::Close { .. } => "web-root-close",
            Self::Recorded { .. } => "work-state-preserved",
            Self::PreparationRecorded { .. } => "preparation-state-preserved",
            Self::AuxiliaryState {primary,..} => primary.code(),
            Self::ResponseEncoding { .. } => "web-response-encoding",
            Self::Method(_) => "web-method-refused",
            Self::Refused(code) => code,
            Self::Telemetry(e) => e.code(),
            Self::TelemetryInput(e) => e.code(),
            #[cfg(target_os = "linux")]
            Self::LateDecision(e) => e.code(),
            #[cfg(target_os = "linux")]
            Self::ConflictDocument { code, .. } => code,
        }
    }
    /// Whether a failed startup retained a successfully read/published session,
    /// or publication became visible with uncertain directory durability. False
    /// does not establish file absence/rollback; no secret is exposed or removed.
    pub fn session_state_may_be_recorded(&self) -> bool {
        match self {
            Self::Session(e) => e.publication_uncertain(),
            Self::SessionState { .. } => true,
            Self::Close { primary, .. } => primary
                .as_deref()
                .is_some_and(Self::session_state_may_be_recorded),
            Self::Recorded { primary, .. }
            | Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. }
            | Self::ConfigurationState { primary }
            | Self::ConfigurationRecorded { primary, .. } => {
                primary.session_state_may_be_recorded()
            }
            _ => false,
        }
    }
    /// Observe known/replayed settings or visible publication with uncertain
    /// durability, including secondary Root-close causes. False is unknown or
    /// no known publication, never proof that data is absent or rolled back.
    pub fn configuration_may_be_recorded(&self) -> bool {
        match self {
            Self::ConfigurationState { .. } | Self::ConfigurationRecorded { .. } => true,
            Self::Root { cause, .. } => cause.configuration_may_be_recorded(),
            Self::Close { primary, cleanup } => {
                primary
                    .as_deref()
                    .is_some_and(Self::configuration_may_be_recorded)
                    || cleanup.configuration_may_be_recorded()
            }
            Self::Recorded { primary, .. }
            | Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. }
            | Self::SessionState { primary } => primary.configuration_may_be_recorded(),
            _ => false,
        }
    }
    /// Exact entry only when Root returned a validated document before a later
    /// HTTP-layer failure. None retains unknown precision; no JSON parsing or
    /// concurrent readback is used to manufacture a revision for uncertain IO.
    pub fn recorded_configuration(&self) -> Option<&RecordedConfiguration> {
        match self {
            Self::ConfigurationRecorded { configuration, .. } => Some(configuration),
            Self::Close { primary, .. } => {
                primary.as_deref().and_then(Self::recorded_configuration)
            }
            Self::Recorded { primary, .. }
            | Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. }
            | Self::SessionState { primary }
            | Self::ConfigurationState { primary } => primary.recorded_configuration(),
            _ => None,
        }
    }
    /// Known preparation receipt through original/cleanup errors, independently
    /// of Work/configuration. None is unknown, never a rollback guarantee.
    pub fn recorded_preparation(&self) -> Option<(&str, i64)> {
        match self {
            Self::PreparationRecorded { id, revision, .. } => Some((id, *revision)),
            Self::Root { cause, .. } => cause.recorded_preparation(),
            Self::Close { primary, cleanup } => primary
                .as_deref()
                .and_then(Self::recorded_preparation)
                .or_else(|| cleanup.recorded_preparation()),
            Self::Recorded { primary, .. } | Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. }
            | Self::SessionState { primary }
            | Self::ConfigurationState { primary }
            | Self::ConfigurationRecorded { primary, .. } => primary.recorded_preparation(),
            _ => None,
        }
    }
    /// Observe known Work state only; None does not prove rollback after an
    /// uncertain commit. No reread, refund, mutation or automatic retry occurs.
    pub fn recorded_work(&self) -> Option<(&str, i64)> {
        match self {
            Self::Recorded { work, revision, .. } => Some((work, *revision)),
            Self::Root { cause, .. } => cause.recorded_work(),
            Self::Close { primary, cleanup } => primary
                .as_deref()
                .and_then(Self::recorded_work)
                .or_else(|| cleanup.recorded_work()),
            Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. }
            | Self::SessionState { primary }
            | Self::ConfigurationState { primary }
            | Self::ConfigurationRecorded { primary, .. } => primary.recorded_work(),
            _ => None,
        }
    }
    /// Distinguish protocol refusals, stale conflicts and late server failure;
    /// an HTTP response never changes the underlying Root result into success.
    /// Classify known contract refusals without converting internal faults into
    /// client errors. A known/uncertain publication dominates with500; quota
    /// revision/owners use409, invalid proposals400 and unsupported windows501.
    /// No retry, rollback or authentication decision is inferred from this code.
    fn status(&self) -> StatusCode {
        if let Self::Root{operation,cause}=self {if let Some(status)=graph_batch::status(operation,cause){return status}}
        #[cfg(target_os = "linux")]
        if let Self::Root{operation,cause}=self {if let Some(status)=late_decision::root_status(operation,cause){return status}}
        if self.trust_publication().is_some(){return StatusCode::INTERNAL_SERVER_ERROR;}
        if let Self::Root{operation,cause}=self {if cause.trust_publication().is_some()||matches!(cause.as_ref(),RootStoreError::Cleanup{..}){return StatusCode::INTERNAL_SERVER_ERROR;}
        if let Some(e)=cause.trust_failure(){return match e{swarm_engine::TrustError::Authorization|swarm_engine::TrustError::Data(_)=>StatusCode::FORBIDDEN,swarm_engine::TrustError::IdempotencyConflictHttp422 if matches!(*operation,"trust-keyed-request"|"trust-enrollment-keyed-request")=>StatusCode::UNPROCESSABLE_ENTITY,swarm_engine::TrustError::Conflict(_)|swarm_engine::TrustError::IdempotencyConflictHttp422|swarm_engine::TrustError::Integrity(_)=>StatusCode::CONFLICT,swarm_engine::TrustError::Unsupported(_)=>StatusCode::NOT_IMPLEMENTED,_=>StatusCode::BAD_REQUEST};}}

        if self.recorded_preparation().is_some() || self.recorded_work().is_some() || self.configuration_may_be_recorded() {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        match self {
            Self::EnrollmentSource { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            #[cfg(target_os = "linux")]
            Self::GitCallSource { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            Self::ProviderProbe {..}=>StatusCode::INTERNAL_SERVER_ERROR,
            Self::ConfigurationState { .. }
            | Self::ConfigurationRecorded { .. }
            | Self::Session(_)
            | Self::SessionState { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Access(_) => StatusCode::FORBIDDEN,
            Self::Input(e) if e.failure == swarm_engine::CommandInputFailure::TooLarge => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            Self::Method(_) => StatusCode::METHOD_NOT_ALLOWED,
            Self::Refused(code) if otel::status(code).is_some() => {
                otel::status(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
            }
            Self::Telemetry(e) => {
                otel::status(e.code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
            }
            Self::TelemetryInput(_) => StatusCode::BAD_REQUEST,
            #[cfg(target_os = "linux")]
            Self::LateDecision(e) => late_decision::relay_status(e),
            #[cfg(target_os = "linux")]
            Self::ConflictDocument { .. } => StatusCode::CONFLICT,
            Self::Protection(_) => StatusCode::BAD_REQUEST,
            Self::Refused(
                "web-login-template-invalid"
                | "web-native-template-invalid"
                | "live-nonce-unavailable"
                | "live-clock-invalid",
            ) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Refused("web-root-binding-changed" | "budget-revision-conflict" | "preparation-stale-plan" | "preparation-already-released") => StatusCode::CONFLICT,
            // BLP reader-frontier guard codes (BLP-RET-05, BF-16a dialogue,
            // BF-16b show/history): a refused classified projection is a
            // caller authorization state, never a bad request — the reconcile,
            // dialogue, show, history and release-review routes' reader
            // refusals rely on this mapping to stay an observable 403
            // instead of a silent empty success.
            Self::Refused(
                "paea-reader-authentication-required"
                | "paea-reader-policy-required"
                | "paea-reader-policy-stale"
                | "paea-reader-attribution-required"
                | "paea-reader-attribution-mismatch"
                | "paea-reader-access-denied"
                | "blp-dialogue-authentication-required"
                | "blp-dialogue-policy-required"
                | "blp-dialogue-policy-stale"
                | "blp-dialogue-access-denied",
            ) => StatusCode::FORBIDDEN,
            Self::Refused("web-route-unported" | "live-agent-unknown" | "live-run-unknown" | "live-task-unknown") => StatusCode::NOT_FOUND,
            Self::Refused(
                "web-operation-unported" | "preparation-release-scope-unported"
                | "web-mutation-transport-pending"
                | "live-events-transport-required",
            ) => {
                StatusCode::NOT_IMPLEMENTED
            }
            Self::Root { operation, cause } => match cause.code() {
                "blp-preparation-quarantined" if *operation=="preparation-call" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::FORBIDDEN,
                // Only these typed Trust diagnostic refusals are caller states.
                // Corrupt provenance, storage and wrapped cleanup stay server errors.
                "blp-access-denied" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::FORBIDDEN,
                "blp-policy-required"|"blp-policy-stale"|"blp-classification-required"|"blp-preparation-provenance-required"|"preparation-integrity-producer-not-attested"|"preparation-integrity-engine-bytes-unavailable"|"preparation-integrity-settings-unavailable"|"preparation-integrity-project-context-unavailable"|"blp-preparation-parent-mismatch"|"preparation-revision-conflict"|"blp-admission-event-conflict"|"blp-admission-policy-changed"|"blp-admission-v2-custody-required"
                    if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "preparation-send-invalid" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Preparation(_))=>StatusCode::BAD_REQUEST,
                "preparation-send-invalid"|"preparation-message-over-limit"|"preparation-context-over-limit"
                    if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::BAD_REQUEST,
                "preparation-capability-stale"|"preparation-method-unavailable"|"preparation-stale-method"|"preparation-turn-active"|"preparation-call-disabled"
                    if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "blp-preparation-check-invalid" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Preparation(_))=>StatusCode::BAD_REQUEST,
                "blp-admission-invalid"|"blp-preparation-check-invalid"|"blp-preparation-attribute-invalid"|"blp-classification-invalid" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::BAD_REQUEST,
                "blp-transport-invalid"|"blp-destination-invalid"|"blp-destination-echo-mismatch" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::BAD_REQUEST,
                "blp-destination-not-attributed" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_FOUND,
                "blp-transport-connection-changed"|"blp-transport-provider-source-changed"|"blp-transport-settings-changed" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "blp-admission-not-found"|"preparation-turn-not-found"|"blp-preparation-source-not-found" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_FOUND,
                "blp-preparation-platform-unsupported" if *operation=="trust-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_IMPLEMENTED,
                "workflow-architecture-stale" | "workflow-architecture-insufficient"
                    if *operation == "workflow-architecture" && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::CONFLICT,
                "project-profile-conflict" if matches!(*operation,"project-profile-preview"|"project-profile-write") && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "project-profile-choice-unknown" if *operation=="project-profile-write" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_FOUND,
                // The versioned-memory guard is ported (project_memory_source.rs),
                // so the dedicated unported-memory 501 mapping is retired: caller
                // input failures are 400 through caller_invalid, SQL/inventory
                // failures keep their server-error default, and a refusal for the
                // managed canonical guide source is the typed caller refusal
                // project-source-memory-managed (also 400 here).
                _ if observer::caller_status(operation,cause.as_ref()).is_some()=>observer::caller_status(operation,cause.as_ref()).unwrap(),
                _ if project_profile::caller_invalid(operation,cause.as_ref())=>StatusCode::BAD_REQUEST,
                // MemoryError family through Mutation(WorkEngineError::Memory(e)):
                // caller states only; SQL/row/identity corruption stays server error.
                _ if project_memory::memory_caller_status(operation,cause.as_ref()).is_some()
                    => project_memory::memory_caller_status(operation,cause.as_ref()).unwrap(),
                // Extractive-summary admission and before-start refusals (Launch):
                // caller/state conflicts; storage, commit and cleanup stay server errors.
                "agent-launch-summary-branch-unported"
                | "agent-launch-summary-selection-incomplete"
                | "agent-launch-summary-context-hash-required"
                    if matches!(cause.as_ref(),RootStoreError::Launch(e) if matches!(e.as_ref(),swarm_engine::AgentLaunchError::Refused(_)))=>StatusCode::BAD_REQUEST,
                "agent-launch-summary-sources-changed"
                    if matches!(cause.as_ref(),RootStoreError::Launch(e) if matches!(e.as_ref(),swarm_engine::AgentLaunchError::Refused(_)))=>StatusCode::CONFLICT,
                "agent-launch-summary-selection-invalid"
                    if matches!(cause.as_ref(),RootStoreError::Launch(error) if matches!(error.as_ref(),swarm_engine::AgentLaunchError::Cause{..}))=>StatusCode::BAD_REQUEST,
                // Before-start receipt refusals surface from the supervision
                // startup writer as Launch errors (record_permission returns
                // AgentLaunchError; agent_supervision wraps it in Launch), so
                // the guard matches Launch, not the Agent store family. Both
                // are state conflicts the caller resolves by re-examination.
                "agent-execution-summary-sources-changed-before-start"
                | "agent-execution-summary-sources-stale"
                    if matches!(cause.as_ref(),RootStoreError::Launch(_))=>StatusCode::CONFLICT,
                "settings-context-policy-not-configured" if matches!(*operation,"project-profile-read"|"preparation-call"|"project-profile-catalog"|"project-profile-preview"|"project-profile-write") && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "settings-revision-conflict"
                | "settings-event-conflict"
                | "settings-preview-stale-or-missing"
                | "admin-budget-revision-conflict"
                | "admin-budget-event-conflict"
                | "admin-budget-preview-stale"
                | "admin-budget-exhausted"
                | "revision_conflict"
                | "preview_stale"
                | "event_conflict"
                | "active_scope_conflict"
                | "draft_conflict"
                | "already_applied"
                | "quota-revision-conflict"
                | "quota-planner-owner-active"
                | "quota-reviewer-running" => StatusCode::CONFLICT,
                "quota-client-window-unported" => StatusCode::NOT_IMPLEMENTED,
                "quota-request-invalid"
                | "quota-reason-outside-policy"
                | "quota-below-consumption"
                | "quota-below-hierarchy"
                | "quota-child-exceeds-parent"
                | "quota-judge-below-consumption"
                | "quota-judge-required"
                | "quota-planning-required"
                | "quota-reviewer-below-consumption"
                | "quota-reviewer-budget-required"
                | "quota-reviewer-context-invalid"
                | "quota-reviewer-required"
                | "quota-scope-below-consumption"
                | "quota-scope-missing"
                | "quota-review-timeout-invalid"
                | "quota-review-timeout-unrepresentable" => StatusCode::BAD_REQUEST,
                // Only typed caller budget validation is a 400; stored corrupt
                // policy, SQL/cleanup and clock/runtime failures remain server errors.
                "budget-invalid" if matches!(*operation,"budget-input"|"budget-apply")
                    && matches!(cause.as_ref(),RootStoreError::Mutation(swarm_engine::WorkEngineError::Budget(
                        swarm_engine::BudgetError::Decode(_) | swarm_engine::BudgetError::Date(_) | swarm_engine::BudgetError::Refused(_)))) => StatusCode::BAD_REQUEST,
                "settings-preparation-calls-not-configured" if *operation=="preparation-call" && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "preparation-provider-adapter-unported" if *operation=="preparation-call"=>StatusCode::NOT_IMPLEMENTED,
                "preparation-call-disabled" if *operation=="preparation-call"=>StatusCode::FORBIDDEN,
                "blp-admission-v2-custody-required" if *operation=="preparation-call" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "preparation-turn-not-found" if *operation=="preparation-call"=>StatusCode::NOT_FOUND,
                "preparation-send-invalid"|"preparation-stop-invalid"|"preparation-message-over-limit"|"preparation-context-over-limit" if *operation=="preparation-call"=>StatusCode::BAD_REQUEST,
                "preparation-event-conflict"|"preparation-revision-conflict"|"preparation-capability-stale"|"preparation-turn-active"|"preparation-turn-limit"|"preparation-budget-exhausted"|"work-budget-exhausted" if *operation=="preparation-call"=>StatusCode::CONFLICT,
                "settings-preparation-plan-not-configured" if *operation=="preparation-read" && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "settings-preparation-templates-not-configured" if *operation=="preparation-read" && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "preparation-template-not-found" if *operation=="preparation-read" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_FOUND,
                "settings-preparation-sources-not-configured" if matches!(*operation,"preparation-read"|"preparation-command") && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "preparation-stale-source"|"preparation-source-duplicate-path" if *operation=="preparation-command" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "preparation-source-range"|"preparation-source-start-beyond-file"|"preparation-source-path-refused"|"preparation-source-type-refused"|"preparation-source-scope-refused"|"preparation-source-not-regular"|"preparation-source-file-over-limit"|"preparation-source-excerpt-over-limit"|"preparation-source-binary"|"preparation-source-utf8"|"preparation-source-secret"|"preparation-source-count-over-limit"|"preparation-source-total-over-limit"|"preparation-source-query-over-limit"|"preparation-source-absent"
                    if matches!(*operation,"preparation-read"|"preparation-command") && matches!(cause.as_ref(),RootStoreError::Refused(_)|RootStoreError::Preparation(_))=>StatusCode::BAD_REQUEST,
                "preparation-dialogue-active-unported" if matches!(*operation,"preparation-read"|"preparation-call") && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::NOT_IMPLEMENTED,
                // BLP-RET-05 / BF-16a dialogue frontier: the dialogue route's real
                // adapter (service/preparations.rs `encode`) forwards the engine
                // read as Root{operation:"preparation-read"}, so the four typed
                // reader refusals are classified HERE, on the exact bare Refused
                // variant. A Cleanup wrapper keeps its own "root-cleanup" family
                // and stays a server error: a close/rollback failure must never be
                // reclassified as a caller authorization state, and its refused
                // primary remains inspectable through the typed causes.
                "blp-dialogue-authentication-required"|"blp-dialogue-policy-required"|"blp-dialogue-policy-stale"|"blp-dialogue-access-denied"
                    if *operation=="preparation-read" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::FORBIDDEN,
                // BF-16c send/stop frontiers: the same four typed reader
                // refusals arrive here under operation "preparation-call" (the
                // send/stop route's adapter). Same exact-bare-Refused rule as
                // the dialogue arm above: a Cleanup wrapper stays a server
                // error, never a caller authorization state.
                "blp-dialogue-authentication-required"|"blp-dialogue-policy-required"|"blp-dialogue-policy-stale"|"blp-dialogue-access-denied"
                    if *operation=="preparation-call" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::FORBIDDEN,
                "preparation-organization-mode-unported" | "preparation-organization-worker-role-required" | "preparation-release-scope-unported" => StatusCode::NOT_IMPLEMENTED,
                // Only the typed invalidated status observation is a conflict.
                // Independent close and storage errors keep their own status.
                "mission-status-observation-changed" if *operation == "read"
                    && matches!(cause.as_ref(), RootStoreError::MissionStatusChanged { .. }) => StatusCode::CONFLICT,
                // Declared port boundary of the planning-tree status read, not a server fault.
                "mission-status-planning-unported" if *operation == "read" && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::NOT_IMPLEMENTED,
                "command_not_ported" if *operation == "resume-read" && matches!(cause.as_ref(), RootStoreError::Projection(_)) => StatusCode::NOT_IMPLEMENTED,
                "provider-configuration-preview-required" if *operation == "provider-policy-apply"
                    && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::CONFLICT,
                "provider-policy-provider-missing" | "provider-policy-default-invalid"
                    if matches!(*operation, "provider-policy-preview" | "provider-policy-apply")
                    && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::BAD_REQUEST,
                _ if *operation == "provider-policy-input"
                    && matches!(cause.as_ref(), RootStoreError::Providers(_)) => StatusCode::BAD_REQUEST,
                _ if provider_policies::caller_policy_refusal(operation, cause.as_ref()) => StatusCode::BAD_REQUEST,
                "provider-wait-event-conflict" if *operation=="provider-wait-change" && matches!(cause.as_ref(),RootStoreError::Refused(_)) => StatusCode::CONFLICT,
                "run-limits-preview-required"|"run-limits-event-conflict" if operation.starts_with("run-limits-")=>StatusCode::CONFLICT,
                "log-read-policy-preview-stale"|"log-read-policy-event-conflict" if operation.starts_with("log-read-policy-")=>StatusCode::CONFLICT,
                "visit-revision-conflict" if *operation=="visit-mark"&&matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "visit-input-invalid"|"visit-revision-invalid" if *operation=="visit-input"&&matches!(cause.as_ref(),RootStoreError::Launch(_))=>StatusCode::BAD_REQUEST,
                "log-query-work-mismatch" if *operation=="log-query-read"=>StatusCode::FORBIDDEN,
                "agent-missing" if *operation=="log-query-read"=>StatusCode::NOT_FOUND,
                "activity-read-policy-preview-stale"|"activity-read-policy-event-conflict" if operation.starts_with("activity-policy-")=>StatusCode::CONFLICT,
                "graph-performance-policy-preview-stale"|"graph-performance-policy-event-conflict" if operation.starts_with("graph-performance-")=>StatusCode::CONFLICT,
                "web-request-policy-preview-stale"|"web-request-policy-event-conflict" if operation.starts_with("web-requests-")=>StatusCode::CONFLICT,
                "run-limits-history-revision-not-found" if operation.starts_with("run-limits-")=>StatusCode::NOT_FOUND,
                "settings-runtime-policy-not-configured" if operation.starts_with("run-limits-")=>StatusCode::NOT_IMPLEMENTED,
                _ if run_limits_admin::caller_refusal(operation,cause.as_ref())=>StatusCode::BAD_REQUEST,
                _ if provider_wait::caller_refusal(operation,cause.as_ref()) || web_request_policy::caller_refusal(operation,cause.as_ref()) || graph_performance::caller_refusal(operation,cause.as_ref()) || activity_policy::caller_refusal(operation,cause.as_ref()) || log_read_policy::caller_refusal(operation,cause.as_ref()) => StatusCode::BAD_REQUEST,
                "api-connection-disabled"|"api-connection-probe-preview-refused" if *operation=="api-connection-probe"=>StatusCode::BAD_REQUEST,
                "settings-preparation-calls-not-configured" if *operation=="api-connection-probe"=>StatusCode::NOT_IMPLEMENTED,
                _ if api_connections::caller_refusal(operation,cause.as_ref()) => StatusCode::BAD_REQUEST,
                _ if *operation == "provider-model-read" && provider_models::selection_refusal(cause.as_ref()) => StatusCode::BAD_REQUEST,
                "provider-policy-api-unported" | "agent-api-provider-execution-unported" if *operation == "provider-model-read"
                    && matches!(cause.as_ref(), RootStoreError::Launch(e) if matches!(e.as_ref(),swarm_engine::AgentLaunchError::Refused(_))) => StatusCode::NOT_IMPLEMENTED,
                "pricing-version-unknown" if *operation == "pricing-quote" => StatusCode::NOT_FOUND,
                _ if matches!(*operation,"pricing-input" | "pricing-quote-input" | "pricing-quote")
                    && matches!(cause.as_ref(), RootStoreError::Pricing(swarm_engine::PricingError::Decode(_) | swarm_engine::PricingError::Date(_) | swarm_engine::PricingError::Refused(_))) => StatusCode::BAD_REQUEST,
                // Only explicit caller-selection refusals become 4xx here;
                // corrupt sources, IO, close and rollback failures stay server errors.
                "agent-provider-not-configured" | "agent-workspace-outside-project-or-not-directory"
                    if *operation=="preparation-command" && matches!(cause.as_ref(), RootStoreError::Launch(error) if matches!(error.as_ref(),swarm_engine::AgentLaunchError::Refused(_))) => StatusCode::BAD_REQUEST,
                "agent-model-policy-hash-changed"
                    if *operation=="preparation-command" && matches!(cause.as_ref(), RootStoreError::Launch(error) if matches!(error.as_ref(),swarm_engine::AgentLaunchError::Refused(_))) => StatusCode::CONFLICT,
                "preparation-budget-invalid" | "preparation-organization-task-budget" | "preparation-request-invalid" | "preparation-method-unavailable" | "preparation-invalid-plan" => StatusCode::BAD_REQUEST,
                "preparation-event-conflict" | "preparation-revision-conflict" | "preparation-work-revision-conflict" | "preparation-revision-agent-active" | "planning-closure-review-active"
                | "preparation-revision-scope-held" | "preparation-revision-scope-branching"
                | "preparation-revision-task-running" | "preparation-revision-retires-requirement"
                | "preparation-revision-controls-sense" | "preparation-revision-controls-criteria"
                | "preparation-revision-criteria-shrink" | "preparation-revision-task-id-collide"
                | "preparation-revision-new-task-unauthorized" | "preparation-revision-retired-dependency"
                | "preparation-revision-requirement-limit"
                | "preparation-organization-already-configured" | "preparation-organization-contract-changed" | "preparation-organization-history-present" | "preparation-organization-target-invalid" | "preparation-already-released" | "preparation-stale-document" | "preparation-stale-brief" | "preparation-stale-method" | "preparation-stale-plan" => StatusCode::CONFLICT,
                "preparation-write-disabled" => StatusCode::FORBIDDEN,
                "task-review-file-not-declared" | "task-review-file-unavailable" if *operation == "task-review-files-read"
                    && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::NOT_FOUND,
                "review-revision-conflict" | "task-review-file-digest-changed" if *operation == "task-review-files-read"
                    && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::CONFLICT,
                "task-review-revision-changed" | "task-review-submission-required" | "task-review-human-policy-required"
                    if *operation == "task-review-preview" && matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::CONFLICT,
                _ if *operation == "task-review-preview" && matches!(cause.as_ref(),
                    RootStoreError::Mutation(swarm_engine::WorkEngineError::Lifecycle(
                        swarm_engine::TaskLifecycleError::Refused(_)
                        | swarm_engine::TaskLifecycleError::Gate(swarm_engine::GateContractError::Refused(_))
                    ))) => StatusCode::CONFLICT,
                "task-actions-task-missing" if matches!(*operation, "task-actions-read" | "task-review-preview") &&
                    matches!(cause.as_ref(), RootStoreError::Refused(_)) => StatusCode::NOT_FOUND,
                "preparation-not-found" | "work-missing" | "unknown_work" | "unknown_task" => StatusCode::NOT_FOUND,
                "authorization_required" => StatusCode::FORBIDDEN,
                // Read-only PA-09 reconciliation: the typed separation refusal
                // (shared service/ledger root) is a caller conflict, never a
                // silent success; corrupt/uninitialized states stay in the
                // report body and IO/close failures remain server errors.
                "paea-effect-reconcile-separate-ledger-required" if *operation=="reconcile" && matches!(cause.as_ref(),RootStoreError::Refused(_))=>StatusCode::CONFLICT,
                "settings-paea-ledger-root-not-configured" | "settings-paea-ledger-root-invalid" if *operation=="settings-ledger-root" && matches!(cause.as_ref(),RootStoreError::Settings(_))=>StatusCode::NOT_IMPLEMENTED,
                "admin-budget-input-invalid"|"admin-budget-policy-invalid"|"admin-budget-intent-invalid"=>StatusCode::BAD_REQUEST,
                "storage_unavailable" => StatusCode::INSUFFICIENT_STORAGE,
                _ if matches!(*operation, "mutate" | "settings-preview" | "settings-apply" | "mission-input")
                    && !matches!(
                        cause.as_ref(),
                        RootStoreError::Storage(_)
                            | RootStoreError::Runtime(_)
                            | RootStoreError::Encode(_)
                    ) =>
                {
                    StatusCode::BAD_REQUEST
                }
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            },
            Self::ResponseJson(_) | Self::HeaderEncoding(_)
            | Self::SwlCatalogue(_)
            | Self::Model(_)
            | Self::Request(_)
            | Self::Close { .. }
            | Self::Recorded { .. }
            | Self::ResponseEncoding { .. } | Self::AuxiliaryState { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        }
    }
}
impl fmt::Display for HttpServiceError {
    /// Only the stable family is public, never Root paths/SQL/body/header text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl fmt::Debug for HttpServiceError {
    /// The same redaction applies to debug logs and transport diagnostics.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl Error for HttpServiceError {
    /// Preserve primary typed causes. Compound variants retain secondary close/
    /// encoding causes in their fields for the owning transport's diagnostics.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ProviderProbe { primary, .. } => Some(primary.as_ref()),
            Self::EnrollmentSource { primary, cause } => primary.as_deref().map(|e|e as &(dyn Error+'static)).or(Some(cause.as_ref())),
            #[cfg(target_os = "linux")]
            Self::GitCallSource { primary, cause } => primary.as_deref().map(|e|e as &(dyn Error+'static)).or(Some(cause.as_ref())),
            Self::ConfigurationState { primary } | Self::ConfigurationRecorded { primary, .. } => {
                Some(primary.as_ref())
            }
            Self::PreparationRecorded { primary, .. } => Some(primary.as_ref()),
            Self::Session(e) => Some(e),
            Self::SessionState { primary } => Some(primary.as_ref()),
            Self::Access(e) => Some(e),
            Self::Input(e) => Some(e),
            Self::Protection(e) => Some(e),
            Self::Projection(e) => Some(e),
            Self::Json(e) | Self::ResponseJson(e) => Some(e),
            Self::SwlCatalogue(e) => Some(e.as_ref()),
            Self::LoginEncoding(e) => Some(e),
            Self::HeaderEncoding(e) => Some(e),
            Self::Model(e) => Some(e),
            Self::Request(e) => Some(e),
            Self::Root { cause, .. } => Some(cause.as_ref()),
            Self::Telemetry(e) => Some(e.as_ref()),
            Self::TelemetryInput(e) => Some(e),
            #[cfg(target_os = "linux")]
            Self::LateDecision(e) => Some(e.as_ref()),
            Self::Close {
                primary: Some(primary),
                ..
            } => Some(primary.as_ref()),
            Self::Close { cleanup, .. } => Some(cleanup.as_ref()),
            Self::Recorded { primary, .. } | Self::ResponseEncoding { primary, .. } | Self::AuxiliaryState { primary, .. } => {
                Some(primary.as_ref())
            }
            _ => None,
        }
    }
}
/// Complete typed HTTP reply plus original action failure. A successfully built
/// 4xx/5xx response is still a refused/failed operation; consumers must retain
/// failure/known state and deliver/flush the response. Known state survives even
/// when delivery fails; no network delivery is established here. Debug/Serialize absent.
#[must_use = "Deliver the response and preserve diagnostics; Work/settings may already be recorded"]
pub struct HttpReply {
    pub response: Response<Vec<u8>>,
    pub failure: Option<HttpServiceError>,
    /// Known Work from this operation/replay, retained independently of body/HEAD.
    /// Consumers must carry it into late transmission errors; None is not rollback.
    pub recorded_work: Option<(String, i64)>,
    /// Known/replayed or visibly uncertain settings publication, not new bytes or
    /// durable success. Carry into late write/flush failure without reparsing JSON.
    pub configuration_may_be_recorded: bool,
    /// Exact known apply/replay entry independent of response bytes. None is not
    /// rollback and does not supply metadata absent from underlying Root errors.
    pub recorded_configuration: Option<RecordedConfiguration>,
}
impl HttpReply {
    /// Retained auxiliary observations from trusted response/typed failure,
    /// never reconstructed from JSON or evidence of client receipt/permission.
    pub fn auxiliary_effects(&self)->Vec<swarm_engine::AuxiliaryEffect>{
        let mut result=self.response.extensions().get::<observation::AuxiliaryEffects>().map_or_else(Vec::new,|v|v.0.clone());
        if let Some(error)=&self.failure{swarm_engine::extend_auxiliary_effects(&mut result,error.auxiliary_effects())}result
    }
    /// Borrow ancillary read diagnostics already represented in a successful DTO.
    /// No HTTP failure/commit/permission is inferred. The actual owner must retain
    /// these typed causes if later response/observer output fails; raw messages
    /// may be private. NativeJobOutcome::from_reply transfers them automatically.
    pub fn observation_causes(&self) -> &[std::sync::Arc<RootStoreError>] {
        self.response.extensions().get::<observation::ObservationCauses>()
            .map_or(&[], |causes| causes.0.as_slice())
    }
}
/// Internal encoded route result and known effects. Plain data has no claimed
/// operation effect; it never establishes rollback after an unknown failure.
struct RouteBody {
    task_review_timing: Option<observation::TaskReviewTiming>,
    auxiliary_effects: Vec<swarm_engine::AuxiliaryEffect>,
    provider_probe: Option<std::sync::Arc<ProviderProbeReceipt>>,
    trust_publication:Option<&'static str>,
    preparation_receipt: Option<(String,i64)>,
    observation_causes: Vec<RootStoreError>,
    bytes: Vec<u8>,
    recorded_work: Option<(String, i64)>,
    configuration_recorded: bool,
    recorded_configuration: Option<RecordedConfiguration>,
}
impl RouteBody {
    /// Wrap successful observational bytes without inventing a recorded mutation.
    fn plain(bytes: Vec<u8>) -> Self {
        Self {
            task_review_timing: None,
            auxiliary_effects:Vec::new(),
            bytes,
            provider_probe:None,
            trust_publication:None,
            preparation_receipt:None,
            observation_causes: Vec::new(),
            recorded_work: None,
            configuration_recorded: false,
            recorded_configuration: None,
        }
    }
}
/// Implementation profiles describe adapters, never operator policy or business
/// authority. The HTTP1 adapter requires an explicit owner observer before writes.
#[derive(Clone, Copy)]
enum DispatchProfile {
    Typed,
    ObservedHttp1,
}
impl DispatchProfile {
    /// Exact implemented capability DTO. Framing remains the shared native limit;
    /// an advertised method is not authenticated agent identity or peer delivery.
    fn capabilities(self) -> serde_json::Value {
        #[cfg(target_os = "linux")]
        let late_decision_caps: Vec<&'static str> = late_decision::capabilities().to_vec();
        #[cfg(not(target_os = "linux"))]
        let late_decision_caps: Vec<&'static str> = Vec::new();
        match self {
            Self::Typed => {
                serde_json::json!({"schema_version":1,"profile":"rust-native-in-construction","actions":["task","task-add"],"graph_batch":["preview","apply","undo-last-batch"],"trust":{"biba":"strict-with-named-endorsement-v1","scope":"trust-actions-only","simulation":true},"planning":planning::capabilities(),"planning_history":["show"],"lifecycle_inventory":["list"],"late_decision":late_decision_caps,"mission":mission::capabilities(),"settings":["describe","show","preview","apply"],"provider_policies":["show","preview","apply"],"provider_resolution":["show"],"provider_admin":["show"],"api_connections":["show","preview","apply","test"],"provider_wait":["show","history","preview","apply"],"web_requests":["show","history","preview","apply","script"],"graph_performance":["show","history","preview","apply"],"exchanges":["list"],"logs":["query"],"runtime_health":["show"],"session_visit":["show","mark"],"log_read_policy":["show","history","preview","apply"],"activity":["show"],"activity_policy":["show","history","preview","apply"],"run_limits":["show","history","effective","preview","apply","rollback-preview","rollback"],"preparations":["list","methods","show","history","create","save","method","adopt-brief","validate-plan","answer-questions","create-missions", "revise-missions", "configure-team", "release-plan", "budget", "files", "source", "source-add", "source-remove", "templates", "template-check"],"admin_advice_budget":if cfg!(target_os="linux"){vec!["show","preview","apply"]}else{vec![]},"command_input_transport":swarm_engine::CommandInputTransport::current()})
            }
            Self::ObservedHttp1 => {
                serde_json::json!({"schema_version":1,"profile":"rust-native-http1-observed","actions":["task","task-add"],"graph_batch":["preview","apply","undo-last-batch"],"trust":{"biba":"strict-with-named-endorsement-v1","scope":"trust-actions-only","simulation":true},"planning":planning::capabilities(),"planning_history":["show"],"lifecycle_inventory":["list"],"late_decision":late_decision_caps,"mission":mission::capabilities(),"settings":["describe","show","preview","apply"],"provider_policies":["show","preview","apply"],"provider_resolution":["show"],"provider_admin":["show"],"api_connections":["show","preview","apply","test"],"provider_wait":["show","history","preview","apply"],"web_requests":["show","history","preview","apply","script"],"graph_performance":["show","history","preview","apply"],"exchanges":["list"],"logs":["query"],"runtime_health":["show"],"session_visit":["show","mark"],"log_read_policy":["show","history","preview","apply"],"activity":["show"],"activity_policy":["show","history","preview","apply"],"run_limits":["show","history","effective","preview","apply","rollback-preview","rollback"],"preparations":["list","methods","show","history","create","save","method","adopt-brief","validate-plan","answer-questions","create-missions", "revise-missions", "configure-team", "release-plan", "budget", "files", "source", "source-add", "source-remove", "templates", "template-check"],"admin_advice_budget":if cfg!(target_os="linux"){vec!["show","preview","apply"]}else{vec![]},"command_input_transport":swarm_engine::CommandInputTransport::current()})
            }
        }
    }
}
/// Inject the real access-gate mode (read at server start) into the existing
/// capability document under the single new key `access.mode`: "owner-key"
/// when no authority daemon routes are served, "authority" when assertion-
/// gated administration is offered. Read-only disclosure for the embedded
/// cockpit: it grants no right, exposes no key material, freshness window,
/// nonce or ledger record, and the daemon keeps authorizing every route
/// independently. Both dispatch profiles keep their exact existing keys;
/// only `access` is added. Pure function: no IO, no request data, no fallback.
fn capabilities_document(profile: DispatchProfile, access: &AccessGate) -> serde_json::Value {
    let mut document = profile.capabilities();
    document["access"] = serde_json::json!({"mode": match access {
        AccessGate::OwnerKey => "owner-key",
        AccessGate::Authority { .. } => "authority",
    }});
    document
}
/// Trusted service configuration: private Root path and bound-address capability.
/// Request data cannot replace either. No Root is initialized implicitly; each
/// supported operation opens/checks/closes the configured Root through its API,
/// and compares it with an owned startup descriptor binding.
/// Persisted session and local browser bootstrap are available. The separate HTTP1
/// adapter owns its listener loop; bearer expiry/rotation, worker launch and full
/// cockpit are not supplied by this dispatcher.
pub struct NativeHttpService {
    trust_enrollment: Option<TrustEnrollmentSource>,
    #[cfg(target_os = "linux")]
    paea_git_call: Option<PaeaGitCallAuthority>,
    root: PathBuf,
    authority: LocalWebAuthority,
    binding: RootBinding,
    cookie_max_age_seconds: Option<i64>,
    /// v52 access gate read at start (owner key or authority assertions).
    access: AccessGate,
    probe_shutdown: std::sync::atomic::AtomicBool,
    task_review_reader: swarm_engine::TaskReviewFileReader,
}
/// Read-only identity/readiness probes of the local launcher (`swarm.sh
/// status|restart`): GET/HEAD of the compiled version and native capabilities
/// only. In `authority` mode these alone still accept the owner key; they
/// expose no project data and change nothing.
fn launcher_probe<B>(request: &Request<B>) -> bool {
    matches!(*request.method(), Method::GET | Method::HEAD)
        && matches!(request.uri().path(), "/api/v1/native-version" | "/api/v1/native-capabilities")
        && request.uri().query().is_none()
}
/// Who may pass protected routes, fixed at server start from v52 settings.
/// `Authority` keeps the replay memory for its freshness window.
/// B8 attribution of one daemon-authenticated write (request extension).
#[derive(Clone)]
struct Attributed {
    subject: String,
    nonce: String,
    method: String,
    path: String,
}
enum AccessGate {
    OwnerKey,
    Authority {
        key: swarm_authority::assertion::VerifyingKey,
        max_age_seconds: i64,
        nonces: std::sync::Mutex<swarm_authority::assertion::WindowNonces>,
        /// EP-06 witness and B8 attribution ledger (Root, operator UID).
        records: crate::authority_ledger::AuthorityRecords,
    },
}
impl NativeHttpService {
    /// Trusted typed bootstrap of one exact prepared/provisioned intent. No
    /// request selects its declaration or pin. Failed setup also closes source;
    /// ordinary session/CSRF and current account/Biba guards remain independent.
    pub fn open_enrolled(root_path: &Path, authority: LocalWebAuthority, source: TrustEnrollmentSource) -> Result<Self, HttpServiceError> {
        match Self::open_source(root_path,authority,Some(&source)) {
            Ok(mut service)=> {service.trust_enrollment=Some(source);Ok(service)},
            Err(primary)=>match source.close() {
                Ok(())=>Err(primary),
                Err(cause)=>Err(HttpServiceError::EnrollmentSource{primary:Some(Box::new(primary)),cause:Box::new(cause)}),
            },
        }
    }
    /// Trusted typed bootstrap of one exact prepared/provisioned PAEA Git call.
    /// Both root paths are trusted startup inputs supplied by the owner, never
    /// request data. Both prepared witnesses are checked against the actually
    /// opened service Root at bind (the project Root is rechecked at
    /// consumption against its own prepared witness); failed setup also closes
    /// the authority. Ordinary session/CSRF and the engine-side binding recheck
    /// under the held authority remain independent guards.
    #[cfg(target_os = "linux")]
    pub fn open_git_call(
        root_path: &Path,
        authority: LocalWebAuthority,
        source: PaeaGitCallAuthority,
    ) -> Result<Self, HttpServiceError> {
        Self::open_git_call_with_approval(root_path, authority, source, None)
    }
    /// Same trusted bootstrap with one optional prepared approval command
    /// (frozen operation + exact bytes bound to the project root) attached to
    /// the held authority before any session publication. On any refusal the
    /// supplied authority — approval witness included — is closed explicitly.
    /// The approval binds nothing new: the request must still match the exact
    /// frozen bytes under the held enrolled authority at consumption.
    #[cfg(target_os = "linux")]
    pub fn open_git_call_with_approval(
        root_path: &Path,
        authority: LocalWebAuthority,
        mut source: PaeaGitCallAuthority,
        approval: Option<super::PaeaGitCallApprovalSource>,
    ) -> Result<Self, HttpServiceError> {
        let approval_result = match approval {
            Some(approval) => source.bind_approval(approval).err(),
            None => None,
        };
        if let Some(cause) = approval_result {
            // The bind refused: close the supplied authority (approval witness
            // included) and retain both independent causes typed.
            return match source.close() {
                Ok(()) => Err(root("paea-git-call-approval-bind", cause)),
                Err(cleanup) => Err(HttpServiceError::GitCallSource {
                    primary: Some(Box::new(root("paea-git-call-approval-bind", cause))),
                    cause: Box::new(cleanup),
                }),
            };
        }
        match Self::open_checked_source(root_path, authority, None, Some(&source)) {
            Ok(mut service) => {
                service.paea_git_call = Some(source);
                Ok(service)
            }
            Err(primary) => match source.close() {
                Ok(()) => Err(primary),
                Err(cause) => Err(HttpServiceError::GitCallSource {
                    primary: Some(Box::new(primary)),
                    cause: Box::new(cause),
                }),
            },
        }
    }
    /// Bootstrap the native service and persisted private session from one trusted
    /// writable Root and the real bound loopback listener. NOREPLACE publication
    /// reuses Go-compatible complete bytes; invalid state refuses without repair.
    /// Binds the datastore before closing startup Root; all failures retain typed
    /// causes and checked binding/store cleanup. A successfully read/published
    /// credential survives later failure, marked explicitly without exposing it.
    /// No accept loop, expiry/rotation or business authority follows. Public local
    /// login uses the same saved cookie policy; full cockpit routes remain unported.
    pub fn open_local(
        root_path: &Path,
        listener: &std::net::TcpListener,
    ) -> Result<Self, HttpServiceError> {
        let store = RootStore::open(root_path, true).map_err(|cause| root("open", cause))?;
        let cookie_max_age_seconds = match Self::cookie_age(&store) {
            Ok(age) => age,
            Err(error) => return close(Err(error), store.close()),
        };
        Self::from_open_store(root_path, store, listener, cookie_max_age_seconds)
    }
    /// Consume the already-open trusted Root supplying listener policy. Session,
    /// binding and checked store close share that descriptor; no second path open
    /// can substitute a different Root between policy read and credential setup.
    /// Cookie age is supplied from the same validated policy/revision snapshot
    /// as the caller transport; never re-read newer settings during construction.
    fn from_open_store(
        root_path: &Path,
        store: RootStore,
        listener: &std::net::TcpListener,
        cookie_max_age_seconds: Option<i64>,
    ) -> Result<Self, HttpServiceError> {
        // v52 access gate from the same open Root as the transport policy
        // (production `swarm-rust web` and `open_local` both pass here).
        let access = match Self::access_gate(&store) {
            Ok(access) => access,
            Err(error) => return close(Err(error), store.close()),
        };
        let prepared = match store.web_session(listener) {
            Err(error) => Err(HttpServiceError::Session(error)),
            Ok(session) => LocalWebAuthority::from_session(listener, &session)
                .map_err(HttpServiceError::Access)
                .and_then(|authority| {
                    store
                        .bind_root()
                        .map(|binding| (authority, binding))
                        .map_err(|cause| root("bind", cause))
                })
                .map_err(|primary| HttpServiceError::SessionState {
                    primary: Box::new(primary),
                }),
        };
        match (prepared, store.close()) {
            (Ok((authority, binding)), Ok(())) => Ok(Self {
                trust_enrollment: None,
                #[cfg(target_os = "linux")]
                paea_git_call: None,
                root: root_path.to_path_buf(),
                authority,
                binding,
                cookie_max_age_seconds,
                access,
                probe_shutdown:std::sync::atomic::AtomicBool::new(false),
                task_review_reader: swarm_engine::TaskReviewFileReader::default(),
            }),
            (Err(primary), cleanup) => close(Err(primary), cleanup),
            (Ok((_, binding)), Err(cause)) => {
                close(Err(root("bootstrap-close", cause)), binding.close()).map_err(|primary| {
                    HttpServiceError::SessionState {
                        primary: Box::new(primary),
                    }
                })
            }
        }
    }
    /// Bootstrap trusted service configuration by checking Root once and retaining
    /// an owned datastore descriptor binding, then explicitly closing that store.
    /// Root path/authority never come from request fields. Subsequent protected
    /// operations recheck binding before business reads/mutations; constructor IO
    /// is trusted startup, not an unauthenticated request. Preserve setup/close
    /// errors and release a created binding if later startup cleanup fails.
    /// Caller owes persisted credential/session policy, actual bounded transport
    /// and explicit service close; this is not OS/project-file confinement.
    pub fn open(root_path: &Path, authority: LocalWebAuthority) -> Result<Self, HttpServiceError> {
        Self::open_source(root_path,authority,None)
    }
    /// Bind the same opened descriptor checked against the prepared owner;
    /// source selection never comes from HTTP or an inferred principal.
    fn open_source(root_path:&Path,authority:LocalWebAuthority,source:Option<&TrustEnrollmentSource>)->Result<Self,HttpServiceError>{
        Self::open_checked_source(root_path,authority,source,None)
    }
    /// Same bootstrap with the optional prepared Git-call witness check: the
    /// service Root is opened read-only and retained, the project Root is
    /// opened read-only from the trusted startup path, and both prepared
    /// witnesses are compared before any session publication. Consumption
    /// rechecks both witnesses on writable opens under the held authority.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn open_checked_source(root_path:&Path,authority:LocalWebAuthority,source:Option<&TrustEnrollmentSource>,git_call:Option<&PaeaGitCallAuthority>)->Result<Self,HttpServiceError>{
        let store = RootStore::open(root_path, false).map_err(|cause| root("open", cause))?;
        if let Some(source)=source { if let Err(error)=source.check_root(&store) { return close(Err(root("trust-enrollment-root",error)),store.close()); } }
        #[cfg(target_os = "linux")]
        if let Some(git_call)=git_call {
            let project = match RootStore::open(git_call.project_path(), false).map_err(|cause| root("paea-git-call-project-open", cause)) {
                Ok(project) => project,
                Err(error) => return close(Err(error),store.close()),
            };
            let result = git_call
                .check_roots(&store, &project)
                .map_err(|cause| root("paea-git-call-root", cause));
            if let Err(error) = close(result, project.close()) {
                return close(Err(error),store.close());
            }
        }
        let cookie_max_age_seconds = match Self::cookie_age(&store) {
            Ok(age) => age,
            Err(error) => return close(Err(error), store.close()),
        };
        let access = match Self::access_gate(&store) {
            Ok(access) => access,
            Err(error) => return close(Err(error), store.close()),
        };
        match store.bind_root() {
            Err(cause) => close(Err(root("bind", cause)), store.close()),
            Ok(binding) => match store.close() {
                Ok(()) => Ok(Self {
                    trust_enrollment: None,
                    #[cfg(target_os = "linux")]
                    paea_git_call: None,
                    root: root_path.to_path_buf(),
                    authority,
                    binding,
                    cookie_max_age_seconds,
                    access,
                    probe_shutdown:std::sync::atomic::AtomicBool::new(false),
                    task_review_reader: swarm_engine::TaskReviewFileReader::default(),
                }),
                Err(cause) => close(Err(root("bootstrap-close", cause)), binding.close()),
            },
        }
    }
    /// Snapshot saved v20 cookie policy through authoritative settings validation.
    /// No fallback/legacy file read, mutation, expiry/revocation or runtime hot reload.
    /// The older Go web-session.json still requires migration/arbitration before cutover.
    /// Read the saved v52 access policy. A Root that predates v52 keeps the
    /// historical owner-key behaviour (absence is not a new policy); a present
    /// but invalid group refuses server start. No hot reload.
    fn access_gate(store: &RootStore) -> Result<AccessGate, HttpServiceError> {
        let values = store.settings().map_err(|cause| root("settings", cause))?.values;
        match values.web_access_policy() {
            Ok(policy) => match policy.mode {
                swarm_engine::WebAccessMode::OwnerKey => Ok(AccessGate::OwnerKey),
                swarm_engine::WebAccessMode::Authority { public_key } => Ok(AccessGate::Authority {
                    key: swarm_authority::assertion::VerifyingKey::from_bytes(&public_key)
                        .map_err(|_| HttpServiceError::Refused("web-access-key-invalid"))?,
                    max_age_seconds: policy.assertion_max_age_seconds,
                    nonces: std::sync::Mutex::new(Default::default()),
                    records: Default::default(),
                }),
            },
            Err(e) if e.reason() == "settings-web-access-not-configured" => Ok(AccessGate::OwnerKey),
            Err(e) => Err(root("settings", RootStoreError::Settings(e))),
        }
    }
    /// Authorize a protected request whose body is already read. Owner-key
    /// mode: the existing cookie/Origin/CSRF head checks. Authority mode:
    /// exact Host, then the daemon assertion bound to method, path+query and
    /// body, fresh and single-use; the owner cookie is accepted only for the
    /// launcher's read-only probes ([`launcher_probe`]).
    fn authorize_request(&self, request: &Request<Vec<u8>>) -> Result<WebPrincipal, WebAccessError> {
        match &self.access {
            AccessGate::OwnerKey => self.authority.authorize(request),
            AccessGate::Authority { key, max_age_seconds, nonces, records } => {
                self.authority.authorize_host(request)?;
                if launcher_probe(request) && request.headers().get(swarm_authority::assertion::HEADER).is_none() {
                    // Local launcher identity/readiness probes keep the owner
                    // key (unreadable by confined agents); nothing else does.
                    return self.authority.authorize(request);
                }
                let header = request
                    .headers()
                    .get(swarm_authority::assertion::HEADER)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(WebAccessError::Refused("web-assertion-required"))?;
                let path = request.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/");
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .map_err(|_| WebAccessError::Refused("web-assertion-clock"))?;
                let mut memory = nonces.lock().map_err(|_| WebAccessError::Refused("web-assertion-state"))?;
                memory.prune(now, *max_age_seconds);
                let claims = swarm_authority::assertion::verify(
                    key, header, request.method().as_str(), path, request.body(), now, *max_age_seconds, &mut *memory,
                )
                .map_err(WebAccessError::Refused)?;
                drop(memory);
                records.check(&self.root, &claims.witness, claims.issued_at, now).map_err(WebAccessError::Refused)?;
                Ok(WebPrincipal::authority(&claims.subject, &claims.nonce))
            }
        }
    }
    fn cookie_age(store: &RootStore) -> Result<Option<i64>, HttpServiceError> {
        let document = store.settings().map_err(|cause| root("settings", cause))?;
        document
            .values
            .web_transport_policy()
            .map(|p| p.cookie_max_age_seconds)
            .map_err(|cause| root("settings", RootStoreError::Settings(cause)))
    }
    /// Exact local browser resources contain no datastore operation (a ticket
    /// sign-in consumes Root state and is excluded). The caller
    /// must additionally check an empty incoming body and authorize before using
    /// cancellable lane waiting; POST/API/unknown routes never gain this behavior.
    fn browser_resource<B>(&self, request: &Request<B>) -> bool {
        matches!(*request.method(), Method::GET | Method::HEAD)
            && !login::ticket_request(request)
            && (login::public(request) || native_admin::resource(request) || live::resource(request))
    }
    /// Like Go's public landing, a GET/HEAD / without a usable session renders
    /// login only. Malformed/ambiguous headers and other access failures keep
    /// their typed refusal; no API/private asset receives this exception.
    /// Owner-key mode only: in `authority` mode the daemon owns sign-in and
    /// `/` is an ordinary assertion-checked page (the owner key page would
    /// otherwise be shown to a signed-in daemon user).
    fn root_login<B>(&self, request: &Request<B>) -> bool {
        matches!(self.access, AccessGate::OwnerKey)
            && request.uri().path() == "/"
            && matches!(*request.method(), Method::GET | Method::HEAD)
            && matches!(
                self.authority.authorize(request),
                Err(WebAccessError::Refused("web-session-required"))
            )
    }
    /// Gate the exact public bootstrap allowlist by Host and login POST Origin;
    /// every other route keeps the scoped session/CSRF contract before body/Root IO.
    fn authorize_head<B>(&self, request: &Request<B>) -> Result<(), WebAccessError> {
        if otel::owns(request.uri().path()) {
            // Machine exporters: Host + header checks, token verified in the job.
            self.authority.authorize_host(request)?;
            return otel::authorize_head(request);
        }
        if login::public(request) || self.root_login(request) {
            self.authority.authorize_login(request)
        } else if matches!(self.access, AccessGate::Authority { .. }) {
            // Body not read yet: Host and assertion presence only; the full
            // signature/binding check runs in authorize_request.
            self.authority.authorize_host(request)?;
            if launcher_probe(request) && request.headers().get(swarm_authority::assertion::HEADER).is_none() {
                return self.authority.authorize(request).map(drop);
            }
            request
                .headers()
                .get(swarm_authority::assertion::HEADER)
                .map(drop)
                .ok_or(WebAccessError::Refused("web-assertion-required"))
        } else {
            self.authority.authorize(request).map(drop)
        }
    }
    /// Explicitly close the datastore binding after the owner has drained all
    /// requests. Errors remain typed; Drop alone does not prove checked release.
    /// No project data, credential or agent is removed/stopped.
    pub fn close(self) -> Result<(), HttpServiceError> {
        #[cfg(target_os = "linux")]
        let git_call = self
            .paea_git_call
            .map(PaeaGitCallAuthority::close)
            .transpose()
            .err()
            .map(|cause| {
                HttpServiceError::GitCallSource {
                    primary: None,
                    cause: Box::new(cause),
                }
            });
        #[cfg(not(target_os = "linux"))]
        let git_call: Option<HttpServiceError> = None;
        let source = self
            .trust_enrollment
            .map(TrustEnrollmentSource::close)
            .transpose()
            .err()
            .map(|cause| {
                HttpServiceError::EnrollmentSource {
                    primary: None,
                    cause: Box::new(cause),
                }
            });
        // Independent source close failures pair without losing either cause;
        // the enrollment error stays the typed cause of the joined wrapper.
        let source = match (git_call, source) {
            (None, None) => Ok(()),
            (Some(git), None) => Err(git),
            (None, Some(enrollment)) => Err(enrollment),
            (Some(git), Some(enrollment)) => Err(HttpServiceError::EnrollmentSource {
                primary: Some(Box::new(git)),
                cause: match enrollment {
                    HttpServiceError::EnrollmentSource { cause, .. } => cause,
                    _ => unreachable!("constructed above"),
                },
            }),
        };
        let binding = self.binding.close();
        match (source, binding) {
            (Ok(()), Ok(())) => Ok(()),
            (Ok(()), Err(cleanup)) => Err(root("binding-close", cleanup)),
            // The joined source failure stays typed (enrollment or git-call
            // wrapper); a failed binding close pairs as the retained cleanup.
            (Err(primary), Ok(())) => Err(primary),
            (Err(primary), Err(cleanup)) => Err(HttpServiceError::Close {
                primary: Some(Box::new(primary)),
                cleanup: Box::new(cleanup),
            }),
        }
    }
    /// Gate every protected route before body decode/per-request Root open, then dispatch the
    /// supported Go /works list and /action kind=task subset. Unsupported routes/
    /// methods/actions fail visibly; business transitions remain Root-owned.
    /// JSON framing uses the existing native command transport bound, disclosed
    /// by /native-capabilities; no extra hidden64KiB or timeout/retry is invented.
    /// Return response plus typed failure and independently retained known state;
    /// the transport must carry that state after a failed write/flush. Serialization of an error response
    /// itself returns a compound Err, never an empty successful fallback.
    /// HEAD keeps status/headers but omits body. This handles typed requests only,
    /// not TCP parsing/draining, credential creation, expiry or output flushing.
    pub fn handle(&self, request: Request<Vec<u8>>) -> Result<HttpReply, HttpServiceError> {
        self.handle_profile(request, DispatchProfile::Typed, &||false)
    }
    /// Dispatch the observed HTTP1 profile. The owning transport must retain every
    /// Root job/result and observe its effects before handing off response bytes.
    /// This method alone supplies no observation, peer receipt or business rights.
    fn handle_observed_transport(
        &self,
        request: Request<Vec<u8>>,
        peer_closed: &(dyn Fn()->bool+Sync),
    ) -> Result<HttpReply, HttpServiceError> {
        self.handle_profile(request, DispatchProfile::ObservedHttp1, peer_closed)
    }
    /// Shared public-bootstrap/protected authorization and response/error/state encoding.
    /// The finite public allowlist grants no API access. Profile changes capability
    /// reporting only after protected access; it grants no business rights.
    fn handle_profile(
        &self,
        request: Request<Vec<u8>>,
        profile: DispatchProfile,
        peer_closed: &(dyn Fn()->bool+Sync),
    ) -> Result<HttpReply, HttpServiceError> {
        let head = request.method() == Method::HEAD;
        if login::public(&request) || self.root_login(&request) {
            return self
                .authorize_head(&request)
                .map_err(HttpServiceError::Access)
                .and_then(|()| self.public_reply(&request))
                .or_else(|error| error_reply(error, head));
        }
        if otel::owns(request.uri().path()) {
            return self
                .authority
                .authorize_host(&request)
                .and_then(|()| otel::authorize_head(&request))
                .map_err(HttpServiceError::Access)
                .and_then(|()| self.otel_ingest(&request))
                .map(|body| HttpReply {
                    response: response(StatusCode::OK, body.bytes, head, None),
                    failure: None,
                    recorded_work: None,
                    configuration_may_be_recorded: false,
                    recorded_configuration: None,
                })
                .or_else(|error| error_reply(error, head));
        }
        if request.uri().path() == "/api/v1/logout" {
            // Protected like any API mutation (cookie + Origin + CSRF); only
            // clears this browser's cookies, never the persisted owner key.
            return self
                .authorize_request(&request)
                .map_err(HttpServiceError::Access)
                .and_then(|_principal| self.logout_reply(&request))
                .or_else(|error| error_reply(error, head));
        }
        if live::owns(request.uri().path()) {
            return self
                .authorize_request(&request)
                .map_err(HttpServiceError::Access)
                .and_then(|_principal| live::reply(&request))
                .or_else(|error| error_reply(error, head));
        }
        if native_admin::owns(request.uri().path()) {
            return self
                .authorize_request(&request)
                .map_err(HttpServiceError::Access)
                .and_then(|_principal| native_admin::reply(&request))
                .or_else(|error| error_reply(error, head));
        }
        let mut request = request;
        let result = self
            .authorize_request(&request)
            .map_err(HttpServiceError::Access)
            .and_then(|principal| {
                // B8: attribute a daemon-authenticated write before it runs.
                if let Some(entry) = self.attribution(&request, &principal) {
                    self.attribute(&entry, "intent", None).map_err(HttpServiceError::Refused)?;
                    request.extensions_mut().insert(entry);
                }
                // Attribution for route handlers; grants no right beyond the checks above.
                request.extensions_mut().insert(principal);
                self.route(&request, profile, peer_closed)
            });
        let entry = request.extensions().get::<Attributed>().cloned();
        let reply = self.reply_of(result, &request, head);
        if let (Some(entry), Ok(r)) = (entry, &reply) {
            if self.attribute(&entry, "outcome", Some(r.response.status().as_u16())).is_err() {
                eprintln!("{}", serde_json::json!({"schema_version": 1, "warning": "web-attribution-unavailable", "path": entry.path}));
            }
        }
        reply
    }
    /// Attribution entry for an authority-mode request that is not GET/HEAD.
    fn attribution<B>(&self, request: &Request<B>, principal: &WebPrincipal) -> Option<Attributed> {
        let nonce = principal.assertion()?;
        if matches!(*request.method(), Method::GET | Method::HEAD) {
            return None;
        }
        Some(Attributed { subject: principal.subject().into(), nonce: nonce.into(), method: request.method().as_str().into(), path: request.uri().path().into() })
    }
    fn attribute(&self, e: &Attributed, event: &str, status: Option<u16>) -> Result<(), &'static str> {
        let AccessGate::Authority { records, .. } = &self.access else { return Ok(()) };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        records.record(&self.root, event, &e.subject, &e.nonce, &e.method, &e.path, status, now)
    }
    /// Build the HTTP reply of a protected route result (unchanged behavior).
    fn reply_of(&self, result: Result<RouteBody, HttpServiceError>, request: &Request<Vec<u8>>, head: bool) -> Result<HttpReply, HttpServiceError> {
        match result {
            Ok(body) => {
                let mut response = response(StatusCode::OK, body.bytes, head, None);
                if let Some(timing) = body.task_review_timing {
                    response.extensions_mut().insert(timing);
                }
                // Fixed protocol route only, after protected Root success. Errors remain JSON.
                if request.uri().path()=="/api/v1/web-requests/script.js"{response.headers_mut().insert(CONTENT_TYPE,HeaderValue::from_static("application/javascript; charset=utf-8"));}
                if !body.auxiliary_effects.is_empty(){response.extensions_mut().insert(observation::AuxiliaryEffects(body.auxiliary_effects));}
                if let Some(receipt)=body.provider_probe {response.extensions_mut().insert(receipt);}
                if let Some(publication)=body.trust_publication{response.extensions_mut().insert(observation::TrustPublication(publication));}
                if !body.observation_causes.is_empty() {
                    response.extensions_mut().insert(observation::ObservationCauses(
                        body.observation_causes.into_iter().map(std::sync::Arc::new).collect()
                    ));
                }
                if let Some(receipt)=body.preparation_receipt { response.extensions_mut().insert(observation::PreparationReceipt(receipt)); }
                Ok(HttpReply { response, failure: None, recorded_work: body.recorded_work,
                    configuration_may_be_recorded: body.configuration_recorded,
                    recorded_configuration: body.recorded_configuration })
            },
            Err(error) => error_reply(error, head),
        }
    }
    /// Exact limited route dispatch; no client path becomes a file/Root or shell
    /// command. GET/HEAD remain observational; POST action/settings apply can mutate.
    /// Native version returns compiled identity and embedded release notes only;
    /// malformed declarations preserve typed causes without borrowing live Git.
    /// The native capability document adds the started access-gate mode
    /// (`access.mode`, right-free disclosure); every other capability key and
    /// both dispatch profiles stay unchanged. Shared session/Host admission
    /// still precedes this read-only route.
    fn route(
        &self,
        request: &Request<Vec<u8>>,
        profile: DispatchProfile,
        peer_closed: &(dyn Fn()->bool+Sync),
    ) -> Result<RouteBody, HttpServiceError> {
        match request.uri().path() {
            "/api/v1/providers/connections/test"=>self.api_connection_probe(request,peer_closed),
            "/api/v1/native-version" => {
                if request.method() != Method::GET && request.method() != Method::HEAD {
                    return Err(HttpServiceError::Method("GET, HEAD"));
                }
                // Compiled declarations and embedded notes; no source HEAD is borrowed.
                let binary = swarm_engine::binary_version().map_err(|cause| root(
                    "version", swarm_engine::RootStoreError::Runtime(swarm_engine::RuntimeError::new(
                        swarm_engine::RuntimeOperation::Platform, cause))))?;
                let history: serde_json::Value = serde_json::from_slice(include_bytes!("../../../../version_history.json"))
                    .map_err(HttpServiceError::Json)?;
                serde_json::to_vec(&serde_json::json!({"schema_version":1,"binary":binary,"history":history}))
                    .map(RouteBody::plain).map_err(HttpServiceError::ResponseJson)
            }
            "/api/v1/native-session" => {
                if request.method() != Method::GET && request.method() != Method::HEAD {
                    return Err(HttpServiceError::Method("GET, HEAD"));
                }
                serde_json::to_vec(&serde_json::json!({"schema_version":1,"csrf_token":self.authority.csrf_token(),"csrf_format":"hmac-sha256-v1","legacy_csrf_header":true,"host":self.authority.host()})).map(RouteBody::plain).map_err(HttpServiceError::ResponseJson)
            }
            "/api/v1/native-capabilities" => {
                if request.method() != Method::GET && request.method() != Method::HEAD {
                    return Err(HttpServiceError::Method("GET, HEAD"));
                }
                serde_json::to_vec(&capabilities_document(profile, &self.access))
                    .map(RouteBody::plain)
                    .map_err(HttpServiceError::ResponseJson)
            }
            "/api/v1/run-limits"|"/api/v1/run-limits/effective"|"/api/v1/run-limits/preview"|"/api/v1/run-limits/apply"|"/api/v1/run-limits/rollback"|"/api/v1/run-limits/rollback/preview"=>self.run_limits_admin(request),
            "/api/v1/project-profile"=>self.project_profile_status(request),
            "/api/v1/project-memory"=>self.project_memory(request),
            "/api/v1/project-profile/catalog"|"/api/v1/project-profile/preview"|"/api/v1/project-profile/apply"|"/api/v1/project-profile/select"=>self.project_profile_configuration(request),
            "/api/v1/preparations/command" => self.preparation_command(request),
            "/api/v1/preparations/send"|"/api/v1/preparations/stop"|"/api/v1/preparations/capabilities"=>self.preparation_calls(request),
            "/api/v1/preparations/template-check"=>self.preparation_template_check(request),
            "/api/v1/preparations" | "/api/v1/preparations/methods" | "/api/v1/preparations/show" | "/api/v1/preparations/history" | "/api/v1/preparations/release-review" | "/api/v1/preparations/budget" | "/api/v1/preparations/files" | "/api/v1/preparations/source" | "/api/v1/preparations/templates" | "/api/v1/preparations/dialogue" => self.preparations(request),
            "/api/v1/works" => {
                if request.method() != Method::GET && request.method() != Method::HEAD {
                    return Err(HttpServiceError::Method("GET, HEAD"));
                }
                self.list().map(RouteBody::plain)
            }
            "/api/v1/live/overview" => self.live_overview(request),
            "/api/v1/live/agent" => self.live_agent(request),
            "/api/v1/live/run" => self.live_run(request),
            "/api/v1/live/annotations" => self.live_annotations(request),
            "/api/v1/live/dataset" => self.live_dataset(request),
            "/api/v1/live/scenario" => self.live_scenario(request),
            "/api/v1/live/fingerprint" => self.live_fingerprint(request),
            "/api/v1/live/alerts" => self.live_alerts(request),
            "/api/v1/live/alerts/evaluate" => self.live_alerts_evaluate(request),
            // Streams exist only on the owned HTTP/1 transport; a typed/in-process
            // call or a refused shape gets an explicit code, never an empty stream.
            "/api/v1/live/events" => {
                if request.method() != Method::GET {
                    return Err(HttpServiceError::Method("GET"));
                }
                if request.uri().query().is_some_and(|q| !q.is_empty()) {
                    return Err(HttpServiceError::Refused("live-query-invalid"));
                }
                Err(HttpServiceError::Refused("live-events-transport-required"))
            }
            "/api/v1/planning-history"=>self.planning_history(request),
            "/api/v1/lifecycle/missions"=>self.lifecycle_inventory(request),
            "/api/v1/planning" => self.planning(request),
            "/api/v1/mission" => self.mission(request),
            "/api/v1/pricing" => self.pricing_route(if request.method() == Method::POST { pricing::PricingOperation::Save } else { pricing::PricingOperation::Show }, request),
            "/api/v1/pricing/estimate" => self.pricing_route(pricing::PricingOperation::Estimate, request),
            "/api/v1/providers/policies" => self.provider_policies(request),
            "/api/v1/providers/resolve" => self.provider_model(request),
            "/api/v1/providers/admin" => self.provider_admin(request),
            "/api/v1/visit"=>self.session_visit(request,true),
            "/api/v1/visit-state"=>self.session_visit(request,false),
            "/api/v1/runtime-health"=>self.runtime_health(request),
            "/api/v1/logs"=>self.log_query(request),
            "/api/v1/log-read-policy"|"/api/v1/log-read-policy/preview"|"/api/v1/log-read-policy/apply"=>self.log_read_policy(request),
            "/api/v1/activity"=>self.activity(request),
            "/api/v1/activity-policy"|"/api/v1/activity-policy/preview"|"/api/v1/activity-policy/apply"=>self.activity_read_policy(request),
            "/api/v1/exchanges"=>self.exchanges(request),
            "/api/v1/graph-performance"|"/api/v1/graph-performance/preview"|"/api/v1/graph-performance/apply"=>self.graph_performance_policy(request),
            "/api/v1/web-requests"|"/api/v1/web-requests/preview"|"/api/v1/web-requests/apply"|"/api/v1/web-requests/script.js"=>self.web_request_policy(request),
            "/api/v1/provider-wait" | "/api/v1/provider-wait/preview" | "/api/v1/provider-wait/apply" => self.provider_wait(request),
            "/api/v1/providers/connections" => self.api_connections(request),
            "/api/v1/work-resume" => self.work_resume(work_resume::Operation::Calculated, request),
            "/api/v1/work-recorded-resume" => self.work_resume(work_resume::Operation::Recorded, request),
            "/api/v1/agent-transcript" => self.agent_transcript(request),
            "/api/v1/agent-logs" => self.agent_logs(request),
            "/api/v1/agent-logs/task-actions" => self.task_actions(request),
            #[cfg(target_os = "linux")]
            "/api/v1/task-corrections" => self.task_corrections(request),
            #[cfg(target_os = "linux")]
            "/api/v1/agent-logs/task-review-files" => self.task_review_files(request),
            #[cfg(target_os = "linux")]
            "/api/v1/agent-logs/orchestration-signals" => self.orchestration_signals(request),
            "/api/v1/planning/workflow-architecture" => self.workflow_architecture(request),
            "/api/v1/cockpit-read" => self.cockpit_read(request),
            // The second path sits below `/api/v1/logs`: same right as the logs.
            "/api/v1/observer" | "/api/v1/logs/observer" => self.observer(request),
            "/api/v1/observer/advice" | "/api/v1/logs/observer/advice" => self.observer_advice(request, peer_closed),
            "/api/v1/observer/feedback" | "/api/v1/logs/observer/feedback" => self.observer_feedback(request),
            "/api/v1/observer/knowledge" => self.observer_knowledge(request),
            "/api/v1/swl-catalogue" => swl::catalogue(request),
            "/api/v1/work-budget" => self.work_budget_route(work_budget::Operation::Show,request),
            "/api/v1/work-budget/preview" => self.work_budget_route(work_budget::Operation::Preview,request),
            "/api/v1/work-budget/apply" => self.work_budget_route(work_budget::Operation::Apply,request),
            "/api/v1/action" => {
                if matches!(*request.method(), Method::GET | Method::HEAD) {
                    return self.task_human_review_preview(request);
                }
                if request.method() != Method::POST {
                    return Err(HttpServiceError::Method("GET, HEAD, POST"));
                }
                let action = task_action(request.body())?;
                self.task(action)
            }
            "/api/v1/graph-batch/preview"|"/api/v1/graph-batch/apply"=>self.graph_batch(request),
            #[cfg(target_os = "linux")]
            "/api/v1/admin-advice-budget"=>self.admin_budget(admin_budget::Operation::Show,request),
            #[cfg(target_os = "linux")]
            "/api/v1/admin-advice-budget/preview"=>self.admin_budget(admin_budget::Operation::Preview,request),
            #[cfg(target_os = "linux")]
            "/api/v1/admin-advice-budget/apply"=>self.admin_budget(admin_budget::Operation::Apply,request),
            #[cfg(target_os = "linux")]
            "/api/v1/planning/reviewer-model/preview" => self.reviewer_model(false, request),
            #[cfg(target_os = "linux")]
            "/api/v1/planning/reviewer-model/apply" => self.reviewer_model(true, request),
            #[cfg(target_os = "linux")]
            "/api/v1/quotas" => self.quotas(quotas::Operation::Show,request),
            #[cfg(target_os = "linux")]
            "/api/v1/quotas/preview" => self.quotas(quotas::Operation::Preview,request),
            #[cfg(target_os = "linux")]
            "/api/v1/quotas/apply" => self.quotas(quotas::Operation::Apply,request),
            #[cfg(target_os = "linux")]
            "/api/v1/late-decision/superseded"
            | "/api/v1/late-decision/superseded/read"
            | "/api/v1/late-decision/superseded/handoff"
            | "/api/v1/late-decision/direct"
            | "/api/v1/late-decision/direct/events"
            | "/api/v1/late-decision/direct/read"
            | "/api/v1/late-decision/direct/handoff"
            | "/api/v1/late-decision/scope"
            | "/api/v1/late-decision/metrics"
            | "/api/v1/late-decision/revocation"
            | "/api/v1/late-decision/revocation/apply"
            | "/api/v1/late-decision/spiffe/status" => self.late_decision(request),
            "/api/v1/trust-actions" => self.trust_actions(request),
            #[cfg(target_os = "linux")]
            "/api/v1/paea/git-call" => self.paea_git_call(request),
            #[cfg(target_os = "linux")]
            "/api/v1/paea/git-call/preview" => self.paea_git_call_preview(request),
            #[cfg(target_os = "linux")]
            "/api/v1/paea/git-call/approval" => self.paea_git_call_approval(request),
            #[cfg(target_os = "linux")]
            "/api/v1/paea/git-call/approval/presentation" => {
                self.paea_git_call_approval_presentation(request)
            }
            #[cfg(target_os = "linux")]
            "/api/v1/protection/linux-prerequisites" => paea::linux_prerequisites(request),
            "/api/v1/paea/reconcile-effects" => self.reconcile_effects(request),
            "/api/v1/protection/receipt-report" => paea::receipt_report(request),
            "/api/v1/protection/resolve-payment" => paea::resolve_payment(request),
            "/api/v1/protection/compare" => paea::compare(request),
            "/api/v1/protection/inspect" => paea::inspect(request),
            "/api/v1/protection/check-approval" => paea::check_approval(request),
            "/api/v1/native-settings" => self.engine_settings(SettingsOperation::Show, request),
            "/api/v1/native-settings/describe" => {
                self.engine_settings(SettingsOperation::Describe, request)
            }
            "/api/v1/native-settings/preview" => {
                self.engine_settings(SettingsOperation::Preview, request)
            }
            "/api/v1/native-settings/apply" => {
                self.engine_settings(SettingsOperation::Apply, request)
            }
            _ => Err(HttpServiceError::Refused("web-route-unported")),
        }
    }
    /// Read the full actual Work list under Root ownership/schema checks; a
    /// failed read/close cannot be converted to an empty list. No SQL mutation.
    fn list(&self) -> Result<Vec<u8>, HttpServiceError> {
        let store = RootStore::open(&self.root, false).map_err(|cause| root("open", cause))?;
        let result = self
            .check_binding(&store)
            .and_then(|()| store.list_works().map_err(|cause| root("read", cause)))
            .and_then(|works| swarm_engine::encode_model(&works).map_err(HttpServiceError::Model));
        close(result, store.close())
    }
    /// Refuse a different opened datastore before business reads/mutations.
    /// The retained FD prevents inode reuse; it does not lock relative project
    /// files or defend against arbitrary same-UID filesystem/database writes.
    fn check_binding(&self, store: &RootStore) -> Result<(), HttpServiceError> {
        if !self
            .binding
            .matches(store)
            .map_err(|cause| root("binding", cause))?
        {
            return Err(HttpServiceError::Refused("web-root-binding-changed"));
        }
        Ok(())
    }
    /// Apply server-derived outer fields through Root's common external boundary;
    /// Only task.update/task.add are selected by the validated outer vocabulary;
    /// no Request origin can impersonate engine/conductor authority. Known Work
    /// survives encoding/close failure; Root late-release metadata also propagates.
    fn task(&self, mut action: TaskAction) -> Result<RouteBody, HttpServiceError> {
        // Fixed operation vocabulary, never a caller-selected engine command.
        let kind = match action.kind.as_str() {
            "task" => "task.update",
            "task-add" => "task.add",
            _ => return Err(HttpServiceError::Refused("web-operation-unported")),
        };
        action.request.schema_version = 1;
        action.request.event_id = action.event_id;
        action.request.expected_revision = action.expected_revision;
        action.request.id = action.task;
        action.request.origin.clear();
        let raw =
            swarm_engine::encode_request(&action.request).map_err(HttpServiceError::Request)?;
        let mut store = RootStore::open(&self.root, true).map_err(|cause| root("open", cause))?;
        let mut recorded = None;
        let result = (|| {
            self.check_binding(&store)?;
            let outcome = store
                .execute_external(&action.work, kind, &raw, &mut SystemEnvironment)
                .map_err(|cause| root("mutate", cause))?;
            let work = outcome.result.work;
            recorded = Some((work.id.clone(), work.revision));
            swarm_engine::encode_model(&work)
                .map(|bytes| RouteBody { task_review_timing:None, auxiliary_effects:Vec::new(), provider_probe:None, trust_publication:None, preparation_receipt:None, observation_causes: Vec::new(),
                    bytes,
                    recorded_work: recorded.clone(),
                    configuration_recorded: false,
                    recorded_configuration: None,
                })
                .map_err(HttpServiceError::Model)
        })();
        let result = close(result, store.close());
        match (result, recorded) {
            (Err(primary), Some((work, revision))) => Err(HttpServiceError::Recorded {
                primary: Box::new(primary),
                work,
                revision,
            }),
            (result, _) => result,
        }
    }
}
/// Build an explicit failed HTTP reply while preserving original/secondary
/// causes and known recorded Work metadata. Failed JSON encoding returns compound
/// Err; it never manufactures empty success or rolls back a known transaction.
fn error_reply(error: HttpServiceError, head: bool) -> Result<HttpReply, HttpServiceError> {
    #[cfg(target_os = "linux")]
    if let HttpServiceError::ConflictDocument { body, .. } = &error {
        let response = response(StatusCode::CONFLICT, body.clone(), head, None);
        return Ok(HttpReply {
            response,
            failure: Some(error),
            recorded_work: None,
            configuration_may_be_recorded: false,
            recorded_configuration: None,
        });
    }
    let mut document = serde_json::json!({"schema_version":1,"error":error.code(),"failure":{"code":error.code()}});
    #[cfg(target_os = "linux")]
    if let Some(effect) = paea_git_call::error_observation(&error) { document["paea_git_effect"] = effect; }
    if let Some(probe)=error.provider_probe(){document["provider_contact_may_have_occurred"]=probe.contact_may_have_occurred.into();}
    #[cfg(target_os="linux")]
    if let Some(reason)=project_profile::public_reason(&error){document["failure"]["reason"]=reason.into();}
    if let Some(reason) = graph_batch::public_reason(&error)
        .or_else(|| task_actions::public_reason(&error))
        .or_else(|| project_memory::derivation_reason(&error))
    {
        document["failure"]["reason"]=reason.into();
    }
    if let Some(reason) = error.checkpoint_reason()
        .or_else(|| error.preparation_check_reason())
        .or_else(|| error.security_schema_reason())
    {
        document["failure"]["reason"] = reason.into();
    }
    if let Some((work, revision)) = error.recorded_work() {
        document["recorded_work"] = serde_json::json!({"id":work,"revision":revision});
    }
    if let Some(publication)=error.trust_publication(){document["trust_publication"]=publication.into();document["trust_state_may_be_recorded"]=true.into();}
    let configuration_may_be_recorded = error.configuration_may_be_recorded();
    if configuration_may_be_recorded {
        document["configuration_may_be_recorded"] = true.into();
    }
    let recorded_work = error
        .recorded_work()
        .map(|(id, revision)| (id.to_owned(), revision));
    let preparation_receipt=error.recorded_preparation().map(|(id,revision)|(id.to_owned(),revision));
    if let Some((id,revision))=&preparation_receipt {document["recorded_preparation"]=serde_json::json!({"id":id,"revision":revision});}
    let recorded_configuration = error.recorded_configuration().cloned();
    if let Some(configuration) = &recorded_configuration {
        match serde_json::to_value(configuration) {
            Ok(value) => document["recorded_configuration"] = value,
            Err(cause) => {
                return Err(HttpServiceError::ResponseEncoding {
                    primary: Box::new(error),
                    cause,
                })
            }
        }
    }
    let auxiliary=error.auxiliary_effects();
    if !auxiliary.is_empty(){document["auxiliary_effects"]=match serde_json::to_value(auxiliary){Ok(value)=>value,Err(cause)=>return Err(HttpServiceError::ResponseEncoding {primary:Box::new(error),cause})};}
    let body = match serde_json::to_vec(&document) {
        Ok(body) => body,
        Err(cause) => {
            return Err(HttpServiceError::ResponseEncoding {
                primary: Box::new(error),
                cause,
            })
        }
    };
    let allow = match &error {
        HttpServiceError::Method(allow) => Some(*allow),
        _ => None,
    };
    let mut response=response(error.status(),body,head,allow);
    if let Some(code) = swarm_authority::diag::engine_code(error.code()) {
        response.headers_mut().insert(swarm_authority::diag::ENGINE_CODE_HEADER, HeaderValue::from_static(code));
    }
    if let Some(receipt)=preparation_receipt {response.extensions_mut().insert(observation::PreparationReceipt(receipt));}
    Ok(HttpReply {
        response,
        failure: Some(error),
        recorded_work,
        configuration_may_be_recorded,
        recorded_configuration,
    })
}
/// Existing Go task-action outer fields only. A partial native adapter refuses
/// unsupported fields/operations, never silently ignores an execution request.
#[derive(Default, Deserialize)]
#[serde(default)]
struct TaskAction {
    kind: String,
    work: String,
    task: String,
    event_id: String,
    expected_revision: i64,
    request: swarm_engine::Request,
}
/// Decode the common Go null/case/merge shape using the actual generated Request
/// descriptor. Require task/event/work identities and positive revision before
/// Root open; current business/revision/origin rules remain authoritative there.
/// `task` updates and `task-add` creates via the same admission and publication
/// path. Nested schema/event/revision/id/origin never override the outer fields.
fn task_action(raw: &[u8]) -> Result<TaskAction, HttpServiceError> {
    swarm_engine::check_command_input_size(raw).map_err(HttpServiceError::Input)?;
    const FIELDS: Fields = &[
        ("kind", Kind::String),
        ("work", Kind::String),
        ("task", Kind::String),
        ("event_id", Kind::String),
        ("expected_revision", Kind::Int64),
        ("request", Kind::Object(swarm_engine::request_fields())),
    ];
    let value = projection::project(raw, FIELDS, true).map_err(HttpServiceError::Projection)?;
    let action: TaskAction = serde_json::from_value(value).map_err(HttpServiceError::Json)?;
    if !matches!(action.kind.as_str(), "task" | "task-add") {
        return Err(HttpServiceError::Refused("web-operation-unported"));
    }
    if [&action.work, &action.task, &action.event_id]
        .iter()
        .any(|s| !swarm_identity_contract::name(s.as_bytes()))
        || action.expected_revision < 1
    {
        return Err(HttpServiceError::Refused("web-action-invalid"));
    }
    Ok(action)
}
/// Retain the exact Root operation/cause; static operation data is diagnostic,
/// never client-granted permission or an implicit retry decision.
fn root(operation: &'static str, cause: RootStoreError) -> HttpServiceError {
    HttpServiceError::Root {
        operation,
        cause: Box::new(cause),
    }
}
/// Extract the optional reader Bearer credential of a served PAEA read
/// projection (BLP-RET-05). `None` means "no Authorization header at all" =
/// bare session, which the engine guard treats as never-authorization. The
/// header shape is controlled like the POST approval route: more than one
/// Authorization header, a non-Bearer scheme or an empty token refuses typed
/// BEFORE any Root open — a malformed credential is never silently downgraded
/// to a bare session, so no credential oracle and no fallback path exists.
/// Input: the request; output `Ok(Some(token))` for exactly one
/// `Authorization: Bearer <non-empty>` header, `Ok(None)` without any
/// Authorization header; errors: `HttpServiceError::Refused` with a stable
/// code for any other shape. No store is touched, no credential is echoed.
fn reader_bearer_token(r: &Request<Vec<u8>>) -> Result<Option<String>, HttpServiceError> {
    let mut values = r.headers().get_all(http::header::AUTHORIZATION).iter();
    let first = match values.next() {
        None => return Ok(None),
        Some(value) => value,
    };
    if values.next().is_some() {
        return Err(HttpServiceError::Refused("trust-authentication-header"));
    }
    let encoded = first
        .to_str()
        .map_err(|_| HttpServiceError::Refused("paea-reader-credential"))?
        .strip_prefix("Bearer ")
        .ok_or(HttpServiceError::Refused("paea-reader-credential"))?;
    if encoded.is_empty() {
        return Err(HttpServiceError::Refused("paea-reader-credential"));
    }
    Ok(Some(encoded.to_owned()))
}
/// Join primary result and explicit Root close, retaining both failures. No
/// successful empty body, rollback or retry is inferred from a cleanup failure.
fn close<T>(
    result: Result<T, HttpServiceError>,
    cleanup: Result<(), RootStoreError>,
) -> Result<T, HttpServiceError> {
    match (result, cleanup) {
        (Ok(v), Ok(())) => Ok(v),
        (Err(e), Ok(())) => Err(e),
        (Ok(_), Err(cleanup)) => Err(HttpServiceError::Close {
            primary: None,
            cleanup: Box::new(cleanup),
        }),
        (Err(primary), Err(cleanup)) => Err(HttpServiceError::Close {
            primary: Some(Box::new(primary)),
            cleanup: Box::new(cleanup),
        }),
    }
}
/// Fixed protocol/security response headers; these are not operator execution
/// policies. HTTP error bodies remain JSON/no-store and HEAD emits no content.
fn response(
    status: StatusCode,
    body: Vec<u8>,
    head: bool,
    allow: Option<&'static str>,
) -> Response<Vec<u8>> {
    let mut r = Response::new(if head { vec![] } else { body });
    *r.status_mut() = status;
    for (name,value) in [(CONTENT_TYPE,"application/json; charset=utf-8"),(CACHE_CONTROL,"no-store"),(http::header::X_CONTENT_TYPE_OPTIONS,"nosniff"),(http::header::REFERRER_POLICY,"no-referrer"),(http::header::CONTENT_SECURITY_POLICY,"default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'")]{r.headers_mut().insert(name,HeaderValue::from_static(value));}
    if let Some(allow) = allow {
        r.headers_mut()
            .insert(ALLOW, HeaderValue::from_static(allow));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The native-capabilities document discloses the real started access-gate
    /// mode ("owner-key" or "authority") and nothing else about the gate: no
    /// key material, freshness window, nonce or ledger record appears, and the
    /// added `access` key is the only difference from the plain capability DTO
    /// on both dispatch profiles. Read-only information: it grants no right and
    /// the daemon keeps authorizing each route, so an embedded consumer may
    /// gate its authority probes on this field alone.
    #[test]
    fn capabilities_document_discloses_access_mode_without_gate_secrets() {
        let owner_key = AccessGate::OwnerKey;
        let authority = AccessGate::Authority {
            key: swarm_authority::assertion::SigningKey::from_seeds(&[7u8; 32], &[107u8; 32]).verifying_key(),
            max_age_seconds: 120,
            nonces: std::sync::Mutex::new(Default::default()),
            records: Default::default(),
        };
        for (access, mode) in [(&owner_key, "owner-key"), (&authority, "authority")] {
            for profile in [DispatchProfile::Typed, DispatchProfile::ObservedHttp1] {
                let document = capabilities_document(profile, access);
                assert_eq!(document["access"], serde_json::json!({"mode": mode}));
                assert_eq!(document["access"].as_object().unwrap().len(), 1);
                let plain = profile.capabilities();
                let plain = plain.as_object().unwrap();
                let document = document.as_object().unwrap();
                assert_eq!(document.len(), plain.len() + 1, "only access is added");
                for (key, value) in plain {
                    assert_eq!(document.get(key), Some(value), "{key} changed");
                }
            }
        }
    }
    /// Explicit quarantine is a typed policy refusal; cleanup or another
    /// operation context must not be disguised as a caller authorization error.
    #[test]
    fn preparation_quarantine_status_keeps_cleanup_failures_server_errors() {
        assert_eq!(root("preparation-call",RootStoreError::Refused("blp-preparation-quarantined")).status(),StatusCode::FORBIDDEN);
        assert_eq!(root("other-operation",RootStoreError::Refused("blp-preparation-quarantined")).status(),StatusCode::INTERNAL_SERVER_ERROR);
        let wrapped=RootStoreError::Cleanup {
            primary:Some(Box::new(RootStoreError::Refused("blp-preparation-quarantined"))),
            cleanup:Box::new(RootStoreError::Refused("fixture-release-failed")),
        };
        assert_eq!(root("preparation-call",wrapped).status(),StatusCode::INTERNAL_SERVER_ERROR);
    }
    /// Diagnostic business refusals are exact typed client states; corrupt
    /// native provenance and late cleanup remain server failures. A matching
    /// code from another operation never inherits this diagnostic's mapping.
    #[test]
    fn blp_preparation_status_preserves_refusal_and_internal_failures() {
        for (code,status) in [
            ("blp-access-denied",StatusCode::FORBIDDEN),
            ("blp-policy-required",StatusCode::CONFLICT),
            ("blp-policy-stale",StatusCode::CONFLICT),
            ("blp-admission-v2-custody-required",StatusCode::CONFLICT),
            ("blp-classification-required",StatusCode::CONFLICT),
            ("blp-preparation-provenance-required",StatusCode::CONFLICT),
            ("preparation-integrity-producer-not-attested",StatusCode::CONFLICT),
            ("preparation-integrity-engine-bytes-unavailable",StatusCode::CONFLICT),
            ("preparation-integrity-settings-unavailable",StatusCode::CONFLICT),
            ("preparation-integrity-project-context-unavailable",StatusCode::CONFLICT),
            ("blp-preparation-parent-mismatch",StatusCode::CONFLICT),
            ("blp-preparation-check-invalid",StatusCode::BAD_REQUEST),
            ("blp-preparation-attribute-invalid",StatusCode::BAD_REQUEST),
            ("blp-classification-invalid",StatusCode::BAD_REQUEST),
            ("blp-preparation-source-not-found",StatusCode::NOT_FOUND),
            ("preparation-revision-conflict",StatusCode::CONFLICT),
            ("preparation-turn-not-found",StatusCode::NOT_FOUND),
            ("blp-preparation-platform-unsupported",StatusCode::NOT_IMPLEMENTED),
            ("blp-transport-invalid",StatusCode::BAD_REQUEST),
            ("blp-destination-invalid",StatusCode::BAD_REQUEST),
            ("blp-destination-echo-mismatch",StatusCode::BAD_REQUEST),
            ("blp-destination-not-attributed",StatusCode::NOT_FOUND),
            ("blp-transport-connection-changed",StatusCode::CONFLICT),
            ("blp-transport-provider-source-changed",StatusCode::CONFLICT),
            ("blp-transport-settings-changed",StatusCode::CONFLICT),
            ("preparation-prompt-provenance-invalid",StatusCode::INTERNAL_SERVER_ERROR),
            ("preparation-root-instance-changed",StatusCode::INTERNAL_SERVER_ERROR),
        ] {
            let error=root("trust-command",RootStoreError::Refused(code));
            assert_eq!(error.status(),status,"{code}");assert_eq!(error.code(),code);
        }
        assert_eq!(root("other-operation",RootStoreError::Refused("blp-access-denied")).status(),StatusCode::INTERNAL_SERVER_ERROR);
        let error=root("trust-command",RootStoreError::Cleanup {
            primary:Some(Box::new(RootStoreError::Refused("blp-access-denied"))),
            cleanup:Box::new(RootStoreError::Refused("fixture-close-failed")),
        });
        assert_eq!(error.status(),StatusCode::INTERNAL_SERVER_ERROR);
    }
    /// A real malformed Trust diagnostic preserves its decoder cause and maps
    /// to a client error through the same adapter as the bearer HTTP route.
    /// The isolated Root has no provider and the diagnostic cannot publish.
    #[cfg(target_os = "linux")]
    #[test]
    fn malformed_engine_source_index_is_a_typed_bad_request() {
        let fixture = swarm_engine::fixture_root("blp-source-index-");
        let store = RootStore::initialize(&fixture, &mut SystemEnvironment).unwrap();
        let token = "fixture-admin-token";
        store.trust_as_principal("config-apply", br#"{
            "schema_version":1,"event_id":"init","expected_revision":0,"reason":"owned fixture",
            "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,
                      "evidence_retention_days":365,"require_separation":true},
            "identities":[
                {"subject":"admin","integrity":3,"roles":["admin"],"token":"fixture-admin-token"},
                {"subject":"worker","integrity":1,"roles":["requester"],"token":"fixture-worker-token"},
                {"subject":"approver","integrity":2,"roles":["approver"],"token":"fixture-approver-token"}
            ]
        }"#, "").unwrap_or_else(|error| panic!("fixture configuration: {error:?}"));
        let well_formed = br#"{"schema_version":1,"expected_revision":1,
            "preparation_id":"preparation","turn_id":"turn","engine_source_index":0}"#;
        let missing_policy = store.trust_as_principal("blp-preparation-check", well_formed, token).err().unwrap();
        assert_eq!(missing_policy.code(), "blp-policy-required");
        let request = br#"{"schema_version":1,"expected_revision":1,
            "preparation_id":"preparation","turn_id":"fixture-private-turn","engine_source_index":-1}"#;
        let invalid_fields = br#"{"schema_version":0,"expected_revision":1,
            "preparation_id":"preparation","turn_id":"fixture-private-turn"}"#;
        for (request, decode, reason) in [
            (request.as_slice(), true, "blp-preparation-request-decode"),
            (invalid_fields.as_slice(), false, "blp-preparation-request-fields"),
        ] {
            let failure = store.trust_as_principal("blp-preparation-check", request, token).err().unwrap();
            assert_eq!(matches!(&failure, RootStoreError::Preparation(_)), decode);
            if decode {
                let cause = std::error::Error::source(&failure).unwrap();
                assert!(cause.source().is_some(), "decoder cause must remain available");
            }
            let reply = error_reply(root("trust-command", failure), false).unwrap();
            let (outcome, response) = NativeJobOutcome::from_reply(reply);
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert_eq!(outcome.failure.as_ref().unwrap().code(), "blp-preparation-check-invalid");
            let body: serde_json::Value = serde_json::from_slice(response.body()).unwrap();
            let record = serde_json::to_value(outcome.record()).unwrap();
            assert_eq!(body["failure"]["code"], "blp-preparation-check-invalid");
            assert_eq!(body["failure"]["reason"], reason);
            assert_eq!(record["error_reason"], reason);
            assert!(!body.to_string().contains("fixture-private-turn"));
            assert!(!record.to_string().contains("fixture-private-turn"));
        }
        let unrelated = root("other-operation", RootStoreError::Refused("blp-preparation-check-invalid"));
        assert_eq!(unrelated.preparation_check_reason(), None);
        let cleanup = root("trust-command", RootStoreError::Cleanup {
            primary: Some(Box::new(RootStoreError::Refused("blp-preparation-check-invalid"))),
            cleanup: Box::new(RootStoreError::Refused("fixture-close-failed")),
        });
        assert_eq!(cleanup.preparation_check_reason(), None);
        store.close().unwrap();
    }
    /// Quota validation refusals are client/state/capability responses. Corrupt
    /// history, encoding, clock and settings failures stay server errors; no
    /// prefix-based catch-all may hide an internal fault as invalid client data.
    #[test]
    fn quota_status_preserves_client_conflict_and_internal_failures() {
        for (code,status) in [
            ("quota-request-invalid",StatusCode::BAD_REQUEST),
            ("quota-reason-outside-policy",StatusCode::BAD_REQUEST),
            ("quota-below-consumption",StatusCode::BAD_REQUEST),
            ("quota-review-timeout-invalid",StatusCode::BAD_REQUEST),
            ("quota-review-timeout-unrepresentable",StatusCode::BAD_REQUEST),
            ("quota-planner-owner-active",StatusCode::CONFLICT),
            ("quota-reviewer-running",StatusCode::CONFLICT),
            ("quota-revision-conflict",StatusCode::CONFLICT),
            ("quota-client-window-unported",StatusCode::NOT_IMPLEMENTED),
            ("quota-hierarchy-invalid",StatusCode::INTERNAL_SERVER_ERROR),
            ("quota-consumption-invalid",StatusCode::INTERNAL_SERVER_ERROR),
            ("quota-request-encoding",StatusCode::INTERNAL_SERVER_ERROR),
            ("quota-time-invalid",StatusCode::INTERNAL_SERVER_ERROR),
            ("settings-quota-reason-not-configured",StatusCode::INTERNAL_SERVER_ERROR),
        ] {
            let error=root("quotas-preview",RootStoreError::Launch(Box::new(swarm_engine::AgentLaunchError::Refused(code))));
            assert_eq!(error.status(),status,"{code}");
        }
    }
    /// Keyed Trust request conflict maps to 422 only when the locked engine
    /// observed `http_idempotency.conflict_status == 422`; headerless requests
    /// stay 409, and Cleanup / TrustPublished wrappers stay 500 without losing
    /// either cause.
    #[test]
    fn trust_http_idempotency_status_maps_keyed_422_headerless_409_and_cleanup_500() {
        let keyed = root(
            "trust-keyed-request",
            RootStoreError::Trust(Box::new(swarm_engine::TrustError::IdempotencyConflictHttp422)),
        );
        assert_eq!(keyed.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(keyed.code(), "idempotency_conflict");

        let keyed_enrollment = root(
            "trust-enrollment-keyed-request",
            RootStoreError::Trust(Box::new(swarm_engine::TrustError::IdempotencyConflictHttp422)),
        );
        assert_eq!(keyed_enrollment.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(keyed_enrollment.code(), "idempotency_conflict");

        let headerless = root(
            "trust-command",
            RootStoreError::Trust(Box::new(swarm_engine::TrustError::IdempotencyConflictHttp422)),
        );
        assert_eq!(headerless.status(), StatusCode::CONFLICT);
        assert_eq!(headerless.code(), "idempotency_conflict");

        let cleanup = root(
            "trust-keyed-request",
            RootStoreError::Cleanup {
                primary: Some(Box::new(RootStoreError::Trust(Box::new(
                    swarm_engine::TrustError::IdempotencyConflictHttp422,
                )))),
                cleanup: Box::new(RootStoreError::Refused("fixture-lock-release-failed")),
            },
        );
        assert_eq!(cleanup.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let published = root(
            "trust-keyed-request",
            RootStoreError::TrustPublished {
                primary: Box::new(RootStoreError::Trust(Box::new(
                    swarm_engine::TrustError::IdempotencyConflictHttp422,
                ))),
                publication: "recorded",
            },
        );
        assert_eq!(published.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    /// Extractive-summary refusal codes keep their typed caller states: an
    /// admission refusal invalidates the confirmed request (400), changed
    /// sources and the before-start receipt state conflicts need a re-examined
    /// decision (409), and an invalid extractive selection stays caller data
    /// (400). Storage, commit, cleanup and the Agent store family never inherit
    /// these mappings, and a matching code from another operation stays a
    /// server failure — no prefix catch-all disguises an internal fault.
    #[test]
    fn summary_status_preserves_typed_refusals_and_server_failures() {
        // Admission side, produced by attach_summary_selection in
        // RootStoreError::Launch(Refused) / Launch(Cause) during prepare.
        let launch_refused = |code: &'static str| {
            root("trust-command",RootStoreError::Launch(Box::new(swarm_engine::AgentLaunchError::Refused(code))))
        };
        assert_eq!(launch_refused("agent-launch-summary-branch-unported").status(),StatusCode::BAD_REQUEST);
        assert_eq!(launch_refused("agent-launch-summary-selection-incomplete").status(),StatusCode::BAD_REQUEST);
        assert_eq!(launch_refused("agent-launch-summary-context-hash-required").status(),StatusCode::BAD_REQUEST);
        assert_eq!(launch_refused("agent-launch-summary-sources-changed").status(),StatusCode::CONFLICT);
        let selection_invalid=root("trust-command",RootStoreError::Launch(Box::new(
            swarm_engine::AgentLaunchError::Cause {
                code:"agent-launch-summary-selection-invalid",
                cause:Box::new(std::io::Error::other("fixture")),
            })));
        assert_eq!(selection_invalid.status(),StatusCode::BAD_REQUEST);
        // Before-start side, produced by checked_memory_summary_receipt in
        // record_permission and wrapped Launch by the supervision writer.
        assert_eq!(launch_refused("agent-execution-summary-sources-changed-before-start").status(),StatusCode::CONFLICT);
        let sources_stale=root("trust-command",RootStoreError::Launch(Box::new(
            swarm_engine::AgentLaunchError::Cause {
                code:"agent-execution-summary-sources-stale",
                cause:Box::new(std::io::Error::other("fixture")),
            })));
        assert_eq!(sources_stale.status(),StatusCode::CONFLICT);
        // A matching code on another operation stays a server failure only when
        // it is not Launch-carried: the admission arms guard the variant, not
        // the operation (no web operation reaches them today — quota precedent).
        assert_eq!(root("other-operation",RootStoreError::Refused("agent-launch-summary-branch-unported")).status(),
            StatusCode::INTERNAL_SERVER_ERROR);
        // Storage-side launch variants and the Agent store family keep server
        // defaults: no summary code may be synthesized from a non-Refused,
        // non-Cause variant.
        let storage=root("trust-command",RootStoreError::Launch(Box::new(
            swarm_engine::AgentLaunchError::Cleanup {
                primary:Box::new(swarm_engine::AgentLaunchError::Refused("agent-launch-summary-sources-changed")),
                cleanup:Box::new(swarm_engine::AgentLaunchError::Refused("fixture-close-failed")),
            })));
        assert_eq!(storage.status(),StatusCode::INTERNAL_SERVER_ERROR);
        let agent_store=root("trust-command",RootStoreError::Agent(
            swarm_engine::AgentStoreError::Refused("agent-launch-summary-sources-changed")));
        assert_eq!(agent_store.status(),StatusCode::INTERNAL_SERVER_ERROR);
        // Cleanup-wrapped primary keeps the server default.
        let wrapped=root("trust-command",RootStoreError::Cleanup {
            primary:Some(Box::new(RootStoreError::Launch(Box::new(
                swarm_engine::AgentLaunchError::Refused("agent-launch-summary-sources-changed"))))),
            cleanup:Box::new(RootStoreError::Refused("fixture-close-failed")),
        });
        assert_eq!(wrapped.status(),StatusCode::INTERNAL_SERVER_ERROR);
    }

    /// Exercise the authenticated readonly producer and both safe error projections.
    #[cfg(target_os = "linux")]
    #[test]
    fn security_observation_schema_reason_is_scoped_and_preserves_authorization() {
        let fixture = swarm_engine::fixture_root("security-observation-schema-");
        let store = RootStore::initialize(&fixture, &mut SystemEnvironment).unwrap();
        store.trust_as_principal("config-apply", br#"{
            "schema_version":1,"event_id":"init","expected_revision":0,"reason":"owned fixture",
            "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,
                      "evidence_retention_days":365,"require_separation":true},
            "identities":[
                {"subject":"admin","integrity":3,"roles":["admin"],"token":"fixture-admin-token"},
                {"subject":"worker","integrity":1,"roles":["requester"],"token":"fixture-worker-token"},
                {"subject":"approver","integrity":2,"roles":["approver"],"token":"fixture-approver-token"}
            ]
        }"#, "").unwrap();
        let state = fixture.join(".swarm/trust-actions.json");
        let before = std::fs::read(&state).unwrap();
        let reason = "security-schema-unsupported";
        for (operation, raw, token, status, code, expected) in [
            ("trust-command", r#"{"schema_version":2}"#, "fixture-admin-token",
                StatusCode::BAD_REQUEST, "format", Some(reason)),
            ("trust-command", r#"{"schema_version":2}"#, "fixture-worker-token",
                StatusCode::FORBIDDEN, "authorization_required", None),
            ("trust-command", r#"{"schema_version":"fixture-private-value"}"#, "fixture-admin-token",
                StatusCode::BAD_REQUEST, "format", None),
            ("other-operation", r#"{"schema_version":2}"#, "fixture-admin-token",
                StatusCode::BAD_REQUEST, "format", None),
        ] {
            let failure = store.trust_as_principal("security-show", raw.as_bytes(), token).err().unwrap();
            let reply = error_reply(root(operation, failure), false).unwrap();
            let (outcome, response) = NativeJobOutcome::from_reply(reply);
            assert_eq!(response.status(), status);
            let http: serde_json::Value = serde_json::from_slice(response.body()).unwrap();
            let log = serde_json::to_value(outcome.record()).unwrap();
            assert_eq!(http["failure"]["code"], code);
            assert_eq!(log["error"], code);
            assert_eq!(http["failure"].get("reason").and_then(serde_json::Value::as_str), expected);
            assert_eq!(log.get("error_reason").and_then(serde_json::Value::as_str), expected);
            for redacted in [token, "fixture-private-value"] {
                assert!(!http.to_string().contains(redacted));
                assert!(!log.to_string().contains(redacted));
            }
        }
        store.close().unwrap();
        assert_eq!(std::fs::read(state).unwrap(), before);
    }

    /// Exercise the response encoder and observer projection for typed derivation
    /// refusals, checking that an unrelated operation or cleanup reveals no detail.
    #[test]
    fn memory_derivation_reports_only_allowed_reasons_to_http_and_observer() {
        let refusal = |operation, reason| root(operation, RootStoreError::Mutation(
            swarm_engine::WorkEngineError::Memory(swarm_engine::MemoryError::Refused(reason)),
        ));
        let preview = "project-memory-preview";
        let mutate = "project-memory-mutate";
        let cycle = "project-memory-derivation-cycle";
        let duplicate = "project-memory-derivation-duplicate";
        let cases = [
            (refusal(preview, cycle), StatusCode::BAD_REQUEST, Some(cycle)),
            (refusal(mutate, duplicate), StatusCode::BAD_REQUEST, Some(duplicate)),
            (refusal(mutate, "fixture-private-reason"), StatusCode::BAD_REQUEST, None),
            (refusal("other-operation", cycle), StatusCode::INTERNAL_SERVER_ERROR, None),
            (root(mutate, RootStoreError::Cleanup {
                primary: Some(Box::new(RootStoreError::Mutation(swarm_engine::WorkEngineError::Memory(
                    swarm_engine::MemoryError::Refused(cycle),
                )))),
                cleanup: Box::new(RootStoreError::Refused("fixture-close-failed")),
            }), StatusCode::INTERNAL_SERVER_ERROR, None),
        ];
        for (error, status, reason) in cases {
            let code = error.code();
            let reply = error_reply(error, false).unwrap();
            let (outcome, response) = NativeJobOutcome::from_reply(reply);
            assert_eq!(response.status(), status);
            assert_eq!(outcome.failure.as_ref().unwrap().code(), code);
            let http: serde_json::Value = serde_json::from_slice(response.body()).unwrap();
            let log = serde_json::to_value(outcome.record()).unwrap();
            assert_eq!(http["failure"]["code"], code);
            assert_eq!(log["error"], code);
            assert_eq!(http["failure"].get("reason").and_then(serde_json::Value::as_str), reason);
            assert_eq!(log.get("error_reason").and_then(serde_json::Value::as_str), reason);
            assert!(!log.to_string().contains("fixture-private-reason"));
        }
    }

    /// The observer and HTTP share the fixed reason for strict checkpoints,
    /// while raw parser errors and other Trust operations stay outside it.
    #[test]
    fn strict_checkpoint_safe_reason_matches_http_and_owner_record() {
        let cases = [
            ("trust-verify-checkpoint",
             swarm_engine::TrustError::Integrity("trust-public-checkpoint-required"),
             StatusCode::CONFLICT, Some("trust-public-checkpoint-required")),
            ("trust-verify",
             swarm_engine::TrustError::Integrity("trust-public-checkpoint-required"),
             StatusCode::CONFLICT, None),
            ("trust-verify-checkpoint",
             swarm_engine::TrustError::Json(serde_json::from_str::<bool>(
                 "\"fixture-private-checkpoint\"").unwrap_err()),
             StatusCode::BAD_REQUEST, Some("document Actions de confiance invalide")),
        ];
        for (operation, error, status, reason) in cases {
            let code = error.code();
            let reply = error_reply(root(operation, RootStoreError::Trust(Box::new(error))), false).unwrap();
            let (outcome, response) = NativeJobOutcome::from_reply(reply);
            assert_eq!(response.status(), status);
            assert_eq!(outcome.failure.as_ref().unwrap().code(), code);
            let http: serde_json::Value = serde_json::from_slice(response.body()).unwrap();
            let record = serde_json::to_value(outcome.record()).unwrap();
            assert_eq!(http["failure"]["code"], code);
            assert_eq!(record["error"], code);
            assert_eq!(http["failure"].get("reason").and_then(serde_json::Value::as_str), reason);
            assert_eq!(record.get("error_reason").and_then(serde_json::Value::as_str), reason);
            assert!(!http.to_string().contains("fixture-private-checkpoint"));
            assert!(!record.to_string().contains("fixture-private-checkpoint"));
        }
    }

    /// Memory caller states on the four project-memory operations keep their
    /// typed client mappings: caller-invalid refusals are 400, revision
    /// conflicts 409, unknown work 404. SQL, row incoherence and identity
    /// mismatch stay server errors, and no other operation inherits the
    /// memory mapping even with the identical code.
    #[test]
    fn memory_status_preserves_caller_states_and_server_failures() {
        use swarm_engine::MemoryError;
        let memory = |error: MemoryError| root("project-memory-mutate",
            RootStoreError::Mutation(swarm_engine::WorkEngineError::Memory(error)));
        assert_eq!(memory(MemoryError::Refused("project-memory-refused")).status(),StatusCode::BAD_REQUEST);
        assert_eq!(memory(MemoryError::RevisionConflict("revision-conflict")).status(),StatusCode::CONFLICT);
        assert_eq!(memory(MemoryError::Missing).status(),StatusCode::NOT_FOUND);
        for (label,error) in [
            ("row-incoherent",MemoryError::Row(swarm_engine::WorkError::Incoherent)),
            ("project-memory-storage",MemoryError::Row(swarm_engine::WorkError::Identity)),
        ] {
            assert_eq!(memory(error).status(),StatusCode::INTERNAL_SERVER_ERROR,"{label}");
        }
        // Identical caller code on a non-memory operation stays server error.
        let other=root("other-operation",RootStoreError::Mutation(
            swarm_engine::WorkEngineError::Memory(MemoryError::Refused("project-memory-refused"))));
        assert_eq!(other.status(),StatusCode::INTERNAL_SERVER_ERROR);
        // Cleanup-wrapped memory primary keeps the server default.
        let wrapped=root("project-memory-mutate",RootStoreError::Cleanup {
            primary:Some(Box::new(RootStoreError::Mutation(swarm_engine::WorkEngineError::Memory(
                MemoryError::Refused("project-memory-refused"))))),
            cleanup:Box::new(RootStoreError::Refused("fixture-close-failed")),
        });
        assert_eq!(wrapped.status(),StatusCode::INTERNAL_SERVER_ERROR);
    }

    /// Reproduce a saved settings update between server-policy read and service
    /// construction. The cookie must use the same validated snapshot as transport,
    /// not silently re-read a later revision. No scheduling delay or provider used.
    #[test]
    fn native_cookie_policy_keeps_the_server_snapshot_when_saved_values_change() {
        use std::{fs, net::TcpListener, os::unix::fs::PermissionsExt};
        let root = swarm_engine::fixture_root("cookie-snapshot98-");
        let store = RootStore::initialize(&root, &mut SystemEnvironment).unwrap();
        let document = store.settings().unwrap();
        let policy = document.values.web_transport_policy().unwrap();
        let mut values = document.values;
        values.web_cookie_max_age_seconds = Some(swarm_engine::SettingCap(Some(
            swarm_engine::SettingCount(7200),
        )));
        let mut change = swarm_engine::EngineSettingsChange {
            schema_version: document.schema_version,
            event_id: "concurrent-cookie-change".into(),
            expected_revision: document.revision,
            values,
            reason: "Snapshot regression fixture".into(),
            preview_token: String::new(),
        };
        change.preview_token = store.preview_settings(&change).unwrap().preview_token;
        store
            .apply_settings(&change, &mut SystemEnvironment)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = NativeHttpService::from_open_store(
            &root,
            store,
            &listener,
            policy.cookie_max_age_seconds,
        )
        .unwrap();
        assert_eq!(
            service.cookie_max_age_seconds,
            policy.cookie_max_age_seconds
        );
        service.close().unwrap();
        let restarted = NativeHttpService::open_local(&root, &listener).unwrap();
        assert_eq!(restarted.cookie_max_age_seconds, Some(7200));
        restarted.close().unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    /// Typed classification from the retained pre93 counterexample; internal
    /// runtime failure is server-side, not a caller refusal. No OS fault implied.
    #[test]
    fn root_runtime_failure_is_server_error() {
        let witness = root(
            "mutate",
            RootStoreError::Refused("fixture-business-refusal"),
        );
        assert_eq!(witness.status(), StatusCode::BAD_REQUEST);
        let error = root(
            "mutate",
            RootStoreError::Runtime(swarm_engine::RuntimeError::new(
                swarm_engine::RuntimeOperation::Entropy,
                std::io::Error::other("fixture runtime unavailable"),
            )),
        );
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(error.source().is_some());
    }
    /// Known publication, visible uncertain publication and secondary cleanup
    /// survive HTTP JSON plus independent metadata. This is a typed aggregation
    /// model, not an actual OS close fault or network transmission proof.
    #[test]
    fn settings_recorded_state_survives_http_close_json_and_delivery_metadata() {
        let witness = error_reply(
            root(
                "settings-apply",
                RootStoreError::Refused("fixture-before-write"),
            ),
            false,
        )
        .unwrap();
        assert!(!witness.configuration_may_be_recorded);
        for primary in [
            HttpServiceError::ConfigurationState {
                primary: Box::new(root(
                    "settings-apply",
                    RootStoreError::Refused("fixture-after-save"),
                )),
            },
            root(
                "settings-apply",
                RootStoreError::Published {
                    primary: Box::new(RootStoreError::Refused(
                        "fixture-visible-durability-unknown",
                    )),
                },
            ),
        ] {
            let error = close::<Vec<u8>>(
                Err(primary),
                Err(RootStoreError::Refused("fixture-extra-close")),
            )
            .unwrap_err();
            assert!(error.configuration_may_be_recorded());
            let reply = error_reply(error, false).unwrap();
            assert_eq!(reply.response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            assert!(reply.configuration_may_be_recorded);
            assert!(reply.recorded_work.is_none());
            let body: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
            assert_eq!(body["configuration_may_be_recorded"], true);
            let error = reply.failure.unwrap();
            assert!(error.source().is_some());
            match error {
                HttpServiceError::Close {
                    primary: Some(primary),
                    cleanup,
                } => {
                    assert!(primary.configuration_may_be_recorded());
                    assert_eq!(cleanup.code(), "fixture-extra-close");
                }
                _ => panic!("lost original causes"),
            }
        }
        let reply = error_reply(
            HttpServiceError::Close {
                primary: None,
                cleanup: Box::new(RootStoreError::Published {
                    primary: Box::new(RootStoreError::Refused("fixture-secondary-visible")),
                }),
            },
            true,
        )
        .unwrap();
        assert!(reply.configuration_may_be_recorded);
        assert!(reply.response.body().is_empty());
        assert_eq!(reply.response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    /// Startup aggregation model, not an injected OS failure: both primary and
    /// cleanup causes remain available, with known session state and safe JSON.
    #[test]
    fn persisted_session_marker_survives_startup_close_and_error_rendering() {
        let witness = HttpServiceError::Refused("fixture-before-session");
        assert!(!witness.session_state_may_be_recorded());
        let primary = HttpServiceError::SessionState {
            primary: Box::new(root("bind", RootStoreError::Refused("fixture-bind"))),
        };
        let error = close::<Vec<u8>>(Err(primary), Err(RootStoreError::Refused("fixture-close")))
            .unwrap_err();
        assert!(error.session_state_may_be_recorded());
        assert!(error.source().unwrap().source().is_some());
        let reply = error_reply(error, false).unwrap();
        assert_eq!(reply.response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(reply
            .failure
            .as_ref()
            .unwrap()
            .session_state_may_be_recorded());
        assert!(
            serde_json::from_slice::<serde_json::Value>(reply.response.body())
                .unwrap()
                .get("recorded_work")
                .is_none()
        );
        match reply.failure.unwrap() {
            HttpServiceError::Close {
                primary: Some(primary),
                cleanup,
            } => {
                assert_eq!(primary.code(), "web-session-state-preserved");
                assert_eq!(cleanup.code(), "fixture-close");
            }
            _ => panic!("lost startup causes"),
        }
    }
    /// Aggregation model only: Root/second-close failure remains HTTP500 with
    /// known Work metadata and both typed causes, never an actual OS-fault claim.
    #[test]
    fn root_recorded_state_survives_http_close_and_json_response() {
        let recorded = RootStoreError::WorkRecorded {
            primary: Box::new(RootStoreError::Refused("fixture-release")),
            work: "w-fixture".into(),
            revision: 3,
        };
        let error = close::<Vec<u8>>(
            Err(root("mutate", recorded)),
            Err(RootStoreError::Refused("fixture-extra-close")),
        )
        .unwrap_err();
        assert_eq!(error.recorded_work(), Some(("w-fixture", 3)));
        let reply = error_reply(error, false).unwrap();
        assert_eq!(reply.response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(reply.recorded_work, Some(("w-fixture".into(), 3)));
        assert!(!reply.configuration_may_be_recorded);
        let value: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
        assert_eq!(value["recorded_work"]["id"], "w-fixture");
        assert_eq!(value["recorded_work"]["revision"], 3);
        match reply.failure.unwrap() {
            HttpServiceError::Close {
                primary: Some(primary),
                cleanup,
            } => {
                assert_eq!(primary.code(), "work-state-preserved");
                assert_eq!(cleanup.code(), "fixture-extra-close");
                assert!(primary.source().is_some());
            }
            _ => panic!("lost compound error"),
        }
        let reply = error_reply(HttpServiceError::Refused("fixture-before-commit"), false).unwrap();
        let value: serde_json::Value = serde_json::from_slice(reply.response.body()).unwrap();
        assert!(value.get("recorded_work").is_none());
    }
}

mod preparations;

#[cfg(target_os="linux")]
mod project_memory;

#[cfg(target_os="linux")]
mod project_profile;
