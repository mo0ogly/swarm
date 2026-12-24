//! Explicit v4 hybrid lifecycle and service-installation CLI adapter.
//!
//! Strictly separate from classical v1/v3 (`identity_personal`, `identity_service`):
//! never falls back to v3, never reads or writes v3 files, never creates an OS
//! account, listener or PRE-02 operational approval, and retains full typed
//! error/cleanup/output chains through `error_links`.
use super::{json_bytes, Arguments, CliError};
use serde::Serialize;
use std::{
    error::Error as StdError,
    fmt,
    io::{self, Write},
    path::Path,
};
use swarm_enrollment_authority::{
    authenticated_startup::{
        self as startup,
        hybrid::{
            coordinator::{
                CloseError, EnrollError, HybridEnrollmentCoordinator, JournalOutcome, OpenError,
                Progress as CoordProgress, RecoverError,
            },
            declaration::load_hybrid_startup,
        },
    },
    personal,
    provisioning::{
        self,
        hybrid_service_installation as core_install,
        hybrid_v4::HybridServiceArtifact,
    },
};
use swarm_enrollment_config::{
    self as config,
    store::{
        self,
        documents::{Documents, DurableReadError, Publication, ReadDurability, ReadValidation},
    },
};

/// Closed v4 hybrid CLI command vocabulary; never implies execution rights.
#[derive(Clone, Copy)]
enum Action {
    ServiceInstall,
    ServiceResume,
    ServiceReconcile,
    PersonalRecover,
    PersonalResume,
}

impl Action {
    /// Stable public command name.
    fn name(self) -> &'static str {
        match self {
            Self::ServiceInstall => "hybrid-service-install",
            Self::ServiceResume => "hybrid-service-resume",
            Self::ServiceReconcile => "hybrid-service-reconcile",
            Self::PersonalRecover => "hybrid-personal-recover",
            Self::PersonalResume => "hybrid-personal-resume",
        }
    }

    /// Map service actions to explicit installer modes without fallback.
    fn install_mode(self) -> Option<core_install::Mode> {
        match self {
            Self::ServiceInstall => Some(core_install::Mode::Create),
            Self::ServiceResume => Some(core_install::Mode::ResumeStage),
            Self::ServiceReconcile => Some(core_install::Mode::RecoverPublished),
            Self::PersonalRecover | Self::PersonalResume => None,
        }
    }
}

/// Independent input read observations surviving late decode/close failures.
#[derive(Clone, Copy)]
pub struct InputProgress {
    pub validation: ReadValidation,
    pub durability: ReadDurability,
    pub decoded: bool,
}

impl Default for InputProgress {
    fn default() -> Self {
        Self {
            validation: ReadValidation::NotAttempted,
            durability: ReadDurability::NotAcknowledged,
            decoded: false,
        }
    }
}

/// Private input cause tree preserving primary and independent cleanup branches.
pub enum InputCause {
    Path,
    Pin,
    Storage(config::Error),
    Read(DurableReadError),
    Artifact(provisioning::Error),
    Bootstrap(personal::Error),
    Joined {
        cause: Box<InputCause>,
        cleanup: Box<InputCause>,
    },
}

impl InputCause {
    fn code(&self) -> &'static str {
        match self {
            Self::Path => "hybrid-input-path",
            Self::Pin => "hybrid-input-pin",
            Self::Storage(e) => e.code(),
            Self::Read(e) => e.cause.code(),
            Self::Artifact(e) => e.code(),
            Self::Bootstrap(e) => e.code(),
            Self::Joined { cause, .. } => cause.code(),
        }
    }
}

impl fmt::Display for InputCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "hybrid input: {}", self.code())
    }
}

impl fmt::Debug for InputCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for InputCause {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Storage(e) => Some(e),
            Self::Read(e) => Some(e),
            Self::Artifact(e) => Some(e),
            Self::Bootstrap(e) => Some(e),
            Self::Joined { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}

/// Complete private input refusal retaining read observations.
pub struct InputFailure {
    pub progress: InputProgress,
    pub cause: InputCause,
}

impl fmt::Display for InputFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.cause)
    }
}

impl fmt::Debug for InputFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for InputFailure {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// Output write phase retained on stdout encode/write/flush refusal.
#[derive(Clone, Copy, Debug)]
pub enum OutputPhase {
    Encode,
    Write,
    Flush,
}

/// Trusted operator startup paths/pins emitted only on successful service install.
/// Redacted in `Debug`.
#[derive(Clone, Serialize)]
struct HybridStartupReceipt {
    bootstrap_v4_path: String,
    bootstrap_v4_pin: String,
    control_v2_path: String,
    control_v2_pin: String,
    personal_ed_seed_path: String,
    personal_ml_seed_path: String,
    enrollment_parent_journal_path: String,
}

/// Closed JSON report for `hybrid-service-{install,resume,reconcile}`.
#[derive(Clone, Serialize)]
pub struct ServiceReport {
    schema_version: i64,
    protocol: &'static str,
    operation: &'static str,
    operation_result: &'static str,
    stage: &'static str,
    intent: &'static str,
    business_journal: &'static str,
    personal_journal: &'static str,
    publication: &'static str,
    startup: Option<HybridStartupReceipt>,
    human_presence_verified: bool,
    service_started: bool,
    confinement_verified: bool,
}

impl fmt::Debug for ServiceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridServiceReport { <private> }")
    }
}

/// Closed JSON report for `hybrid-personal-{recover,resume}`. Never prints
/// private paths, keys, seeds, pins or head digests (only public sequence).
#[derive(Clone, Serialize)]
pub struct PersonalReport {
    schema_version: i64,
    protocol: &'static str,
    operation: &'static str,
    operation_result: &'static str,
    intent_publication: &'static str,
    journal: &'static str,
    sequence: Option<i64>,
    close: &'static str,
    human_presence_verified: bool,
    service_started: bool,
    confinement_verified: bool,
}

impl fmt::Debug for PersonalReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridPersonalReport { <private> }")
    }
}

/// Closed report union retained on late output failures.
#[derive(Clone)]
pub enum Report {
    Service(ServiceReport),
    Personal(PersonalReport),
}

impl fmt::Debug for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridReport { <private> }")
    }
}

/// Typed v4 CLI error preserving operation, close and output causes separately.
pub enum Error {
    Input(InputFailure),
    Install(core_install::Failure),
    Startup(startup::Error),
    Open(OpenError),
    Recover {
        cause: Box<RecoverError>,
        close: Option<CloseError>,
    },
    Resume {
        cause: Box<EnrollError>,
        close: Option<CloseError>,
    },
    Close(CloseError),
    Output {
        cause: io::Error,
        phase: OutputPhase,
        failure: Option<Box<Error>>,
        report: Report,
    },
}

impl Error {
    /// Stable safe failure category retaining primary cause through output errors.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Input(e) => e.cause.code(),
            Self::Install(e) => e.cause.code(),
            Self::Startup(e) => e.code(),
            Self::Open(_) => "hybrid-coordinator-open",
            Self::Recover { .. } => "hybrid-personal-recover",
            Self::Resume { .. } => "hybrid-personal-resume",
            Self::Close(_) => "hybrid-coordinator-close",
            Self::Output { failure, phase, .. } => {
                if let Some(f) = failure {
                    f.code()
                } else {
                    match phase {
                        OutputPhase::Encode => "output-encode",
                        OutputPhase::Write => "output-write",
                        OutputPhase::Flush => "output-flush",
                    }
                }
            }
        }
    }

    /// Safe fixed observation summary without private paths, pins or digests.
    pub fn observation(&self) -> &'static str {
        match self {
            Self::Input(_) => "private input read/decode refused",
            Self::Install(_) => "hybrid v4 service installation phases retained",
            Self::Startup(_) => "v4 hybrid startup declaration/seed binding refused",
            Self::Open(_) => "hybrid coordinator open refused with explicit cleanup",
            Self::Recover { close, .. } => {
                if close.is_some() {
                    "hybrid recovery and coordinator close both reported errors"
                } else {
                    "hybrid recovery refused; coordinator closed"
                }
            }
            Self::Resume { close, .. } => {
                if close.is_some() {
                    "hybrid resume and coordinator close both reported errors"
                } else {
                    "hybrid resume refused; coordinator closed"
                }
            }
            Self::Close(_) => "hybrid coordinator close failed after operation",
            Self::Output { .. } => "stdout delivery failed after retaining operation report",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "hybrid cli: {}", self.code())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Input(e) => Some(e),
            Self::Install(e) => Some(e),
            Self::Startup(e) => Some(e),
            Self::Open(e) => Some(e),
            Self::Recover { cause, .. } => Some(cause.as_ref()),
            Self::Resume { cause, .. } => Some(cause.as_ref()),
            Self::Close(e) => Some(e),
            Self::Output { cause, .. } => Some(cause),
        }
    }
}

/// Traverse every secondary cleanup, close and nested failure node for safe CLI diagnostics.
pub(crate) fn error_links<'a>(
    e: &'a (dyn StdError + 'static),
) -> (Vec<String>, Vec<&'a (dyn StdError + 'static)>) {
    let mut labels = Vec::new();
    let mut children: Vec<&'a (dyn StdError + 'static)> = Vec::new();
    if let Some(err) = e.downcast_ref::<Error>() {
        labels.push(err.code().into());
        match err {
            Error::Recover { cause, close } => {
                children.push(cause.as_ref());
                if let Some(c) = close {
                    children.push(c);
                }
            }
            Error::Resume { cause, close } => {
                children.push(cause.as_ref());
                if let Some(c) = close {
                    children.push(c);
                }
            }
            Error::Output {
                cause,
                phase,
                failure,
                ..
            } => {
                labels.push(match phase {
                    OutputPhase::Encode => "output-encode".into(),
                    OutputPhase::Write => "output-write".into(),
                    OutputPhase::Flush => "output-flush".into(),
                });
                children.push(cause);
                if let Some(f) = failure {
                    children.push(f.as_ref());
                }
            }
            _ => (),
        }
    }
    if let Some(ic) = e.downcast_ref::<InputCause>() {
        labels.push(ic.code().into());
        if let InputCause::Joined { cause, cleanup } = ic {
            children.push(cause.as_ref());
            children.push(cleanup.as_ref());
        }
    }
    if let Some(inst) = e.downcast_ref::<core_install::Error>() {
        labels.push(inst.code().into());
        if let core_install::Error::Joined { cause, cleanup } = inst {
            children.push(cause.as_ref());
            children.push(cleanup.as_ref());
        }
    }
    if let Some(open) = e.downcast_ref::<OpenError>() {
        if let Some(pc) = &open.parent_close {
            children.push(pc);
        }
        if let Some(dc) = &open.documents_close {
            children.push(dc);
        }
    }
    if let Some(close) = e.downcast_ref::<CloseError>() {
        if let Some(pj) = &close.personal_journal {
            children.push(pj);
        }
        if let Some(docs) = &close.documents {
            children.push(docs);
        }
        if let Some(parent) = &close.parent {
            children.push(parent);
        }
    }
    if let Some(enroll) = e.downcast_ref::<EnrollError>() {
        if let Some(fc) = &enroll.file_cleanup {
            children.push(fc);
        }
        if let Some(rc) = &enroll.reservation_cleanup {
            children.push(rc);
        }
    }
    if let Some(rec) = e.downcast_ref::<RecoverError>() {
        if let Some(c) = &rec.cleanup {
            children.push(c);
        }
    }
    (labels, children)
}

fn input_combined<T>(r: Result<T, InputCause>, c: Result<(), InputCause>) -> Result<T, InputCause> {
    match (r, c) {
        (r, Ok(())) => r,
        (Ok(_), Err(e)) => Err(e),
        (Err(cause), Err(cleanup)) => Err(InputCause::Joined {
            cause: Box::new(cause),
            cleanup: Box::new(cleanup),
        }),
    }
}

fn publication(p: Publication) -> &'static str {
    match p {
        Publication::NotAttempted => "not_attempted",
        Publication::Unknown => "unknown",
        Publication::Visible => "visible",
        Publication::Durable => "durable",
    }
}

fn install_journal(j: core_install::JournalProgress) -> &'static str {
    match j {
        core_install::JournalProgress::NotAttempted => "not_attempted",
        core_install::JournalProgress::Unknown => "unknown",
        core_install::JournalProgress::Acknowledged => "acknowledged",
        core_install::JournalProgress::Observed => "observed",
    }
}

fn coord_journal(j: &JournalOutcome) -> (&'static str, Option<i64>) {
    match j {
        JournalOutcome::NotAttempted => ("not_attempted", None),
        JournalOutcome::Unknown => ("unknown", None),
        JournalOutcome::Acknowledged(h) => ("acknowledged", Some(h.sequence())),
    }
}

/// Load a `0600` private v4 service artifact under its independent SHA-256 pin
/// through `Documents` (`0700` parent, current euid, `O_NOFOLLOW`, `fsync`).
fn load_artifact(path: &Path, pin: &str) -> Result<HybridServiceArtifact, InputFailure> {
    let fail = |cause| InputFailure {
        progress: InputProgress::default(),
        cause,
    };
    if !swarm_identity_contract::digest(pin.as_bytes()) {
        return Err(fail(InputCause::Pin));
    }
    if !path.is_absolute() {
        return Err(fail(InputCause::Path));
    }
    let parent = path.parent().ok_or_else(|| fail(InputCause::Path))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| fail(InputCause::Path))?;
    let docs = Documents::open(parent, rustix::process::geteuid().as_raw())
        .map_err(|e| fail(InputCause::Storage(e)))?;
    let mut progress = InputProgress::default();
    let ctx = store::Context::new();
    let result = (|| {
        let r = docs.reserve(&ctx).map_err(InputCause::Storage)?;
        let inner = (|| {
            let raw = match r.read_private_durable(name, pin) {
                Ok(raw) => {
                    progress.validation = ReadValidation::PinMatched;
                    progress.durability = ReadDurability::DirectoryAcknowledged;
                    raw
                }
                Err(e) => {
                    progress.validation = e.validation;
                    progress.durability = e.durability;
                    return Err(InputCause::Read(e));
                }
            };
            let artifact = HybridServiceArtifact::decode_private(raw.as_bytes(), pin)
                .map_err(InputCause::Artifact)?;
            progress.decoded = true;
            drop(raw);
            Ok(artifact)
        })();
        input_combined(inner, r.finish().map_err(InputCause::Storage))
    })();
    input_combined(result, docs.close().map_err(InputCause::Storage))
        .map_err(|cause| InputFailure { progress, cause })
}

/// Load a canonical `personal::Bootstrap` JSON file (`0600`, `0700` parent)
/// through `Documents` without following symlinks.
fn load_bootstrap(path: &Path) -> Result<personal::Bootstrap, InputFailure> {
    let fail = |cause| InputFailure {
        progress: InputProgress::default(),
        cause,
    };
    if !path.is_absolute() {
        return Err(fail(InputCause::Path));
    }
    let parent = path.parent().ok_or_else(|| fail(InputCause::Path))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| fail(InputCause::Path))?;
    let docs = Documents::open(parent, rustix::process::geteuid().as_raw())
        .map_err(|e| fail(InputCause::Storage(e)))?;
    let mut progress = InputProgress::default();
    let ctx = store::Context::new();
    let result = (|| {
        let r = docs.reserve(&ctx).map_err(InputCause::Storage)?;
        let inner = (|| {
            let raw = match r.read_trusted_private_durable(name) {
                Ok(raw) => {
                    progress.validation = ReadValidation::BytesRead;
                    progress.durability = ReadDurability::DirectoryAcknowledged;
                    raw
                }
                Err(e) => {
                    progress.validation = e.validation;
                    progress.durability = e.durability;
                    return Err(InputCause::Read(e));
                }
            };
            let decoded =
                personal::decode_bootstrap(raw.as_bytes()).map_err(InputCause::Bootstrap)?;
            progress.decoded = true;
            drop(raw);
            Ok(decoded)
        })();
        input_combined(inner, r.finish().map_err(InputCause::Storage))
    })();
    input_combined(result, docs.close().map_err(InputCause::Storage))
        .map_err(|cause| InputFailure { progress, cause })
}

/// Validate closed CLI argument shape before any disk IO.
fn validated_action(a: &Arguments) -> Result<Action, CliError> {
    if a.input.is_empty()
        || a.input == "-"
        || a.root != "."
        || a.server
        || !a.output.is_empty()
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    match a.pos.get(1).map(String::as_str) {
        Some("hybrid-service-install") if a.pos.len() == 3 => Ok(Action::ServiceInstall),
        Some("hybrid-service-resume") if a.pos.len() == 3 => Ok(Action::ServiceResume),
        Some("hybrid-service-reconcile") if a.pos.len() == 3 => Ok(Action::ServiceReconcile),
        Some("hybrid-personal-recover") if a.pos.len() == 7 => Ok(Action::PersonalRecover),
        Some("hybrid-personal-resume") if a.pos.len() == 7 => Ok(Action::PersonalResume),
        _ => Err(CliError::Usage),
    }
}

fn emit_report(report: Report, failure: Option<Error>, out: &mut dyn Write) -> Result<u8, Error> {
    let encoded = match &report {
        Report::Service(r) => json_bytes(r),
        Report::Personal(r) => json_bytes(r),
    };
    let bytes = match encoded {
        Ok(b) => b,
        Err(cause) => {
            return Err(Error::Output {
                cause,
                phase: OutputPhase::Encode,
                failure: failure.map(Box::new),
                report,
            });
        }
    };
    if let Err(cause) = out.write_all(&bytes) {
        return Err(Error::Output {
            cause,
            phase: OutputPhase::Write,
            failure: failure.map(Box::new),
            report,
        });
    }
    if let Err(cause) = out.flush() {
        return Err(Error::Output {
            cause,
            phase: OutputPhase::Flush,
            failure: failure.map(Box::new),
            report,
        });
    }
    match failure {
        Some(err) => Err(err),
        None => Ok(0),
    }
}

fn run_service(
    a: &Arguments,
    action: Action,
    mode: core_install::Mode,
    out: &mut dyn Write,
) -> Result<u8, Error> {
    let pin = &a.pos[2];
    let artifact = load_artifact(Path::new(&a.input), pin).map_err(Error::Input)?;
    let ctx = core_install::Context::new();
    let install_result = core_install::install(&ctx, &artifact, pin, mode);
    drop(artifact);
    match install_result {
        Ok(installed) => {
            let report = ServiceReport {
                schema_version: 4,
                protocol: "swarm-hybrid-service-installation-cli-v4",
                operation: action.name(),
                operation_result: "completed",
                stage: publication(installed.progress.stage),
                intent: publication(installed.progress.intent),
                business_journal: install_journal(installed.progress.business),
                personal_journal: install_journal(installed.progress.personal),
                publication: publication(installed.progress.published),
                startup: Some(HybridStartupReceipt {
                    bootstrap_v4_path: installed.bootstrap_v4_path,
                    bootstrap_v4_pin: installed.bootstrap_v4_pin,
                    control_v2_path: installed.control_v2_path,
                    control_v2_pin: installed.control_v2_pin,
                    personal_ed_seed_path: installed.personal_ed_seed_path,
                    personal_ml_seed_path: installed.personal_ml_seed_path,
                    enrollment_parent_journal_path: installed.enrollment_parent_journal_path,
                }),
                human_presence_verified: false,
                service_started: false,
                confinement_verified: false,
            };
            emit_report(Report::Service(report), None, out)
        }
        Err(failure) => {
            let report = ServiceReport {
                schema_version: 4,
                protocol: "swarm-hybrid-service-installation-cli-v4",
                operation: action.name(),
                operation_result: "failed",
                stage: publication(failure.progress.stage),
                intent: publication(failure.progress.intent),
                business_journal: install_journal(failure.progress.business),
                personal_journal: install_journal(failure.progress.personal),
                publication: publication(failure.progress.published),
                startup: None,
                human_presence_verified: false,
                service_started: false,
                confinement_verified: false,
            };
            emit_report(Report::Service(report), Some(Error::Install(failure)), out)
        }
    }
}

fn run_personal(a: &Arguments, action: Action, out: &mut dyn Write) -> Result<u8, Error> {
    let pin = &a.pos[2];
    let ed_seed = Path::new(&a.pos[3]);
    let ml_seed = Path::new(&a.pos[4]);
    let bootstrap_path = Path::new(&a.pos[5]);
    let lot = &a.pos[6];

    let bootstrap = load_bootstrap(bootstrap_path).map_err(Error::Input)?;
    let startup = load_hybrid_startup(&a.input, pin, ed_seed, ml_seed).map_err(Error::Startup)?;
    let state_ctx = swarm_enrollment_state::Context::new();
    let files_ctx = store::Context::new();
    let coord =
        HybridEnrollmentCoordinator::open(&state_ctx, startup, None).map_err(Error::Open)?;

    match action {
        Action::PersonalRecover => {
            let outcome = coord.recover_committed(&files_ctx, &state_ctx, &bootstrap, lot);
            let close_res = coord.close();
            let close_label = if close_res.is_ok() { "ok" } else { "failed" };
            let (report, err) = match (outcome, close_res) {
                (Ok(head), Ok(())) => (
                    PersonalReport {
                        schema_version: 4,
                        protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                        operation: action.name(),
                        operation_result: "completed",
                        intent_publication: "durable",
                        journal: "observed",
                        sequence: Some(head.sequence()),
                        close: close_label,
                        human_presence_verified: false,
                        service_started: false,
                        confinement_verified: false,
                    },
                    None,
                ),
                (Ok(head), Err(close_err)) => (
                    PersonalReport {
                        schema_version: 4,
                        protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                        operation: action.name(),
                        operation_result: "completed",
                        intent_publication: "durable",
                        journal: "observed",
                        sequence: Some(head.sequence()),
                        close: close_label,
                        human_presence_verified: false,
                        service_started: false,
                        confinement_verified: false,
                    },
                    Some(Error::Close(close_err)),
                ),
                (Err(rec_err), close_r) => (
                    PersonalReport {
                        schema_version: 4,
                        protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                        operation: action.name(),
                        operation_result: "failed",
                        intent_publication: "not_reported",
                        journal: "not_reported",
                        sequence: None,
                        close: close_label,
                        human_presence_verified: false,
                        service_started: false,
                        confinement_verified: false,
                    },
                    Some(Error::Recover {
                        cause: Box::new(rec_err),
                        close: close_r.err(),
                    }),
                ),
            };
            emit_report(Report::Personal(report), err, out)
        }
        Action::PersonalResume => {
            let outcome = coord.resume_pending(&files_ctx, &state_ctx, &bootstrap, lot);
            let close_res = coord.close();
            let close_label = if close_res.is_ok() { "ok" } else { "failed" };
            let (report, err) = match (outcome, close_res) {
                (Ok(receipt), Ok(())) => {
                    let (j_label, seq) = coord_journal(&receipt.progress.journal);
                    (
                        PersonalReport {
                            schema_version: 4,
                            protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                            operation: action.name(),
                            operation_result: "completed",
                            intent_publication: publication(receipt.progress.intent),
                            journal: j_label,
                            sequence: seq,
                            close: close_label,
                            human_presence_verified: false,
                            service_started: false,
                            confinement_verified: false,
                        },
                        None,
                    )
                }
                (Ok(receipt), Err(close_err)) => {
                    let (j_label, seq) = coord_journal(&receipt.progress.journal);
                    (
                        PersonalReport {
                            schema_version: 4,
                            protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                            operation: action.name(),
                            operation_result: "completed",
                            intent_publication: publication(receipt.progress.intent),
                            journal: j_label,
                            sequence: seq,
                            close: close_label,
                            human_presence_verified: false,
                            service_started: false,
                            confinement_verified: false,
                        },
                        Some(Error::Close(close_err)),
                    )
                }
                (Err(enr_err), close_r) => {
                    let p: &CoordProgress = &enr_err.progress;
                    let (j_label, seq) = coord_journal(&p.journal);
                    (
                        PersonalReport {
                            schema_version: 4,
                            protocol: "swarm-hybrid-personal-lifecycle-cli-v4",
                            operation: action.name(),
                            operation_result: "failed",
                            intent_publication: publication(p.intent),
                            journal: j_label,
                            sequence: seq,
                            close: close_label,
                            human_presence_verified: false,
                            service_started: false,
                            confinement_verified: false,
                        },
                        Some(Error::Resume {
                            cause: Box::new(enr_err),
                            close: close_r.err(),
                        }),
                    )
                }
            };
            emit_report(Report::Personal(report), err, out)
        }
        _ => unreachable!(),
    }
}

/// Dispatch one explicit v4 hybrid CLI command without classical v3 fallback.
pub(crate) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let action = validated_action(a)?;
    let res = match action.install_mode() {
        Some(mode) => run_service(a, action, mode, out),
        None => run_personal(a, action, out),
    };
    res.map_err(|cause| CliError::HybridLifecycle {
        cause: Box::new(cause),
        english: a.language == "en",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ed25519_dalek::SigningKey as EdSigningKey;
    use sha2::{Digest, Sha256};
    use std::{
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
        path::PathBuf,
    };
    use swarm_enrollment_authority::{
        authenticated_startup::hybrid::commitment::{Batch, DOMAIN},
        credentials,
        provisioning::{
            hybrid_v4::{self, prepare_hybrid, HybridRequest, HybridServiceArtifact},
            Request,
        },
    };
    use swarm_enrollment_config::AuthorityPin;
    use swarm_enrollment_state::{current, Head, Journal};
    use swarm_hybrid_signature::SigningKey as HybridSigningKey;

    fn private_tempdir() -> tempfile::TempDir {
        let base = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = tempfile::tempdir_in(base).unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn project32(hex: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    fn build_request(
        root_dir: &Path,
        uid: u32,
        parent_pub: &str,
        issuer_pub: &str,
        parent_head: Head,
    ) -> HybridRequest {
        let mut base: Request = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/paea_provisioning_request.json"
        ))
        .unwrap();
        base.root_directory = root_dir.to_str().unwrap().into();
        base.service_uid = uid;
        base.controller_uid = uid.saturating_add(1);
        HybridRequest {
            schema_version: 2,
            base,
            enrollment_parent_public_key: parent_pub.into(),
            enrollment_parent_project_context_digest: "2".repeat(64),
            enrollment_grant_id: "enroll-grant-cli-v4".into(),
            enrollment_grant_generation: 1,
            enrollment_parent_expected_head: parent_head,
            issuer_public_key: issuer_pub.into(),
        }
    }

    #[test]
    fn hybrid_v4_cli_installs_reconciles_resumes_from_h0_and_recovers_without_v3_fallback() {
        let uid = rustix::process::geteuid().as_raw();
        let area = private_tempdir();
        let handoff_dir = area.path().join("handoff");
        std::fs::create_dir(&handoff_dir).unwrap();
        std::fs::set_permissions(&handoff_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

        let service_root = area.path().join("cli-service-v4");
        let parent_key = EdSigningKey::from_bytes(&[0x71u8; 32]);
        let parent_pub_bytes = parent_key.verifying_key().to_bytes();
        let parent_pub = URL_SAFE_NO_PAD.encode(parent_pub_bytes);
        let parent_project = project32(&"2".repeat(64));

        let issuer_key = HybridSigningKey::from_seeds(&[0x81u8; 32], &[0x82u8; 32]);
        let issuer_pub = URL_SAFE_NO_PAD.encode(issuer_key.verifying_key().to_bytes());

        let lot = "lot-cli-v4";
        let tmp_req = build_request(
            &service_root,
            uid,
            &parent_pub,
            &issuer_pub,
            Head {
                sequence: 1,
                digest: "f".repeat(64),
            },
        );
        let prep_tmp = prepare_hybrid(&tmp_req).unwrap();
        let raw_pkg = prep_tmp.encode_private().unwrap();
        let personal_auth = current::Authority::new(
            &AuthorityPin::parse(&prep_tmp.declaration().unwrap().personal.authority_public_key)
                .unwrap(),
        )
        .unwrap();
        let personal_project = project32(&tmp_req.base.personal_project_context_digest);
        let h0 = prep_tmp
            .declaration()
            .unwrap()
            .personal
            .bootstrap_head
            .to_current_head()
            .unwrap();
        let actual_bootstrap = personal::decode_bootstrap(
            current::verify_change(
                prep_tmp.personal_initial(),
                &personal_auth,
                personal_project,
                &current::Head::genesis(),
            )
            .unwrap()
            .body(),
        )
        .unwrap();
        let account_body = credentials::encode(&credentials::Record {
            schema_version: 1,
            algorithm: "argon2id-v19".into(),
            installation_digest: actual_bootstrap.installation_digest.clone(),
            principal: actual_bootstrap.principal.clone(),
            generation: actual_bootstrap.generation,
            parameters: actual_bootstrap.parameters,
            salt: URL_SAFE_NO_PAD.encode([11u8; 32]),
            derived: URL_SAFE_NO_PAD.encode([12u8; 32]),
        })
        .unwrap();
        let batch = Batch {
            project: personal_project,
            authority: &personal_auth,
            grant: &tmp_req.enrollment_grant_id,
            generation: tmp_req.enrollment_grant_generation,
            lot,
            base: &h0,
            bootstrap: &actual_bootstrap,
        };
        let commitment_c = batch.commit(&account_body).unwrap();
        let approval = issuer_key.sign(DOMAIN, &commitment_c).unwrap().to_bytes();
        let parent_grant_frame = swarm_enrollment_state::sign_change(
            &parent_key,
            parent_project,
            &Head::default(),
            "enroll",
            &tmp_req.enrollment_grant_id,
            &commitment_c,
        )
        .unwrap();
        let parent_live = Head {
            sequence: 1,
            digest: sha256_hex(&parent_grant_frame),
        };

        let final_req = build_request(&service_root, uid, &parent_pub, &issuer_pub, parent_live.clone());
        let final_req_bytes = hybrid_v4::encode_hybrid_request(&final_req).unwrap();
        let hdr_len = b"swarm-initial-provisioning-v4\n".len() + 4 * 32;
        let mut final_pkg = Vec::new();
        final_pkg.extend_from_slice(&raw_pkg[..hdr_len]);
        final_pkg.extend_from_slice(&final_req_bytes);
        let prep = hybrid_v4::PreparedHybrid::decode_private(&final_pkg).unwrap();
        let artifact = HybridServiceArtifact::from_prepared(&prep).unwrap();
        let artifact_bytes = artifact.encode_private().unwrap();
        let artifact_pin = artifact.pin().unwrap();

        let artifact_path = handoff_dir.join("service-v4.artifact");
        std::fs::write(&artifact_path, artifact_bytes.as_slice()).unwrap();
        std::fs::set_permissions(&artifact_path, std::fs::Permissions::from_mode(0o600)).unwrap();

        let run_cli = |argv: &[&str]| -> (u8, Vec<u8>, Vec<u8>) {
            let owned: Vec<String> = argv.iter().map(|s| (*s).to_owned()).collect();
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run(&owned, "en", &mut out, &mut err);
            (code, out, err)
        };

        // 1. Refusal before disk IO: wrong pin on `hybrid-service-install`.
        let wrong_pin = "0".repeat(64);
        let (code_bad, _out_bad, err_bad) = run_cli(&[
            "identity",
            "hybrid-service-install",
            &wrong_pin,
            "--input",
            artifact_path.to_str().unwrap(),
            "--json",
        ]);
        assert_ne!(code_bad, 0);
        assert!(!service_root.exists());
        let err_bad_str = String::from_utf8_lossy(&err_bad);
        assert!(!err_bad_str.contains("cli-service-v4"));
        assert!(!err_bad_str.contains(&artifact_pin));

        // 2. Valid `hybrid-service-install` through real CLI dispatcher.
        let (code_inst, out_inst, _err_inst) = run_cli(&[
            "identity",
            "hybrid-service-install",
            &artifact_pin,
            "--input",
            artifact_path.to_str().unwrap(),
            "--json",
        ]);
        assert_eq!(code_inst, 0);
        let v_inst: serde_json::Value = serde_json::from_slice(&out_inst).unwrap();
        assert_eq!(v_inst["protocol"], "swarm-hybrid-service-installation-cli-v4");
        assert_eq!(v_inst["operation"], "hybrid-service-install");
        assert_eq!(v_inst["operation_result"], "completed");
        assert_eq!(v_inst["publication"], "durable");
        assert_eq!(v_inst["human_presence_verified"], false);
        assert_eq!(v_inst["service_started"], false);
        let boot_v4_path = v_inst["startup"]["bootstrap_v4_path"].as_str().unwrap().to_owned();
        let boot_v4_pin = v_inst["startup"]["bootstrap_v4_pin"].as_str().unwrap().to_owned();
        let ed_path = v_inst["startup"]["personal_ed_seed_path"].as_str().unwrap().to_owned();
        let ml_path = v_inst["startup"]["personal_ml_seed_path"].as_str().unwrap().to_owned();
        let parent_path = PathBuf::from(
            v_inst["startup"]["enrollment_parent_journal_path"]
                .as_str()
                .unwrap(),
        );

        // 3. Valid `hybrid-service-reconcile` observes published root cleanly.
        let (code_rec, out_rec, _err_rec) = run_cli(&[
            "identity",
            "hybrid-service-reconcile",
            &artifact_pin,
            "--input",
            artifact_path.to_str().unwrap(),
            "--json",
        ]);
        assert_eq!(code_rec, 0);
        let v_rec: serde_json::Value = serde_json::from_slice(&out_rec).unwrap();
        assert_eq!(v_rec["business_journal"], "observed");
        assert_eq!(v_rec["personal_journal"], "observed");
        assert_eq!(v_rec["publication"], "durable");

        // 4. Independently seed `enrollment-parent/journal.sqlite` and trigger a Busy enroll_once
        //    so `personal-pending-v2.bin` is Durable while WAL stays at H0.
        let state_ctx = swarm_enrollment_state::Context::new();
        let pf = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&parent_path)
            .unwrap();
        drop(pf);
        let parent_writer =
            Journal::open(&state_ctx, &parent_path, &parent_pub_bytes, parent_project).unwrap();
        assert_eq!(
            parent_writer
                .apply(&state_ctx, &Head::default(), &parent_grant_frame)
                .unwrap(),
            parent_live
        );

        let startup_loaded =
            load_hybrid_startup(&boot_v4_path, &boot_v4_pin, Path::new(&ed_path), Path::new(&ml_path))
                .unwrap();
        let child_db = startup_loaded.inputs().personal_journal_path().to_path_buf();
        let coord = HybridEnrollmentCoordinator::open(&state_ctx, startup_loaded, None).unwrap();
        let blocker = rusqlite::Connection::open(&child_db).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let busy_err = coord
            .enroll_once(
                &store::Context::new(),
                &state_ctx,
                &actual_bootstrap,
                lot,
                &account_body,
                &approval,
            )
            .unwrap_err();
        assert_eq!(busy_err.progress.intent, Publication::Durable);
        assert_eq!(busy_err.progress.journal, JournalOutcome::Unknown);
        blocker.execute_batch("ROLLBACK").unwrap();
        blocker.close().unwrap();
        coord.close().unwrap();

        // Save canonical bootstrap file `0600` inside handoff_dir for CLI input.
        let boot_file = handoff_dir.join("bootstrap-v4.json");
        std::fs::write(&boot_file, personal::encode_bootstrap(&actual_bootstrap).unwrap()).unwrap();
        std::fs::set_permissions(&boot_file, std::fs::Permissions::from_mode(0o600)).unwrap();

        // 5. Real CLI `hybrid-personal-resume` applies saved pending-v2 pair from H0 -> H2!
        let (code_res, out_res, _err_res) = run_cli(&[
            "identity",
            "hybrid-personal-resume",
            &boot_v4_pin,
            &ed_path,
            &ml_path,
            boot_file.to_str().unwrap(),
            lot,
            "--input",
            &boot_v4_path,
            "--json",
        ]);
        assert_eq!(code_res, 0);
        let v_res: serde_json::Value = serde_json::from_slice(&out_res).unwrap();
        assert_eq!(v_res["protocol"], "swarm-hybrid-personal-lifecycle-cli-v4");
        assert_eq!(v_res["operation"], "hybrid-personal-resume");
        assert_eq!(v_res["operation_result"], "completed");
        assert_eq!(v_res["intent_publication"], "durable");
        assert_eq!(v_res["journal"], "acknowledged");
        assert_eq!(v_res["sequence"], 3);
        assert_eq!(v_res["close"], "ok");

        // 6. Real CLI `hybrid-personal-recover` confirms committed H2 read-only!
        let (code_prec, out_prec, _err_prec) = run_cli(&[
            "identity",
            "hybrid-personal-recover",
            &boot_v4_pin,
            &ed_path,
            &ml_path,
            boot_file.to_str().unwrap(),
            lot,
            "--input",
            &boot_v4_path,
            "--json",
        ]);
        assert_eq!(code_prec, 0);
        let v_prec: serde_json::Value = serde_json::from_slice(&out_prec).unwrap();
        assert_eq!(v_prec["operation"], "hybrid-personal-recover");
        assert_eq!(v_prec["operation_result"], "completed");
        assert_eq!(v_prec["journal"], "observed");
        assert_eq!(v_prec["sequence"], 3);
        assert_eq!(v_prec["close"], "ok");

        // 7. Strict v3/v4 cross-rejection: classical control-v2 file passed as --input refuses.
        let ctrl_path = v_inst["startup"]["control_v2_path"].as_str().unwrap();
        let ctrl_pin = v_inst["startup"]["control_v2_pin"].as_str().unwrap();
        let (code_v3, _out_v3, err_v3) = run_cli(&[
            "identity",
            "hybrid-personal-recover",
            ctrl_pin,
            &ed_path,
            &ml_path,
            boot_file.to_str().unwrap(),
            lot,
            "--input",
            ctrl_path,
            "--json",
        ]);
        assert_ne!(code_v3, 0);
        assert!(!String::from_utf8_lossy(&err_v3).contains(ctrl_pin));

        parent_writer.close().unwrap();

        // 8. `hybrid-service-resume` completes an existing `.paea-stage-v4` root via CLI.
        let resume_root = area.path().join("cli-service-v4-resume");
        let req_res = build_request(
            &resume_root,
            uid,
            &parent_pub,
            &issuer_pub,
            Head {
                sequence: 1,
                digest: "e".repeat(64),
            },
        );
        let prep_res = prepare_hybrid(&req_res).unwrap();
        let art_res = HybridServiceArtifact::from_prepared(&prep_res).unwrap();
        let art_res_bytes = art_res.encode_private().unwrap();
        let art_res_pin = art_res.pin().unwrap();
        let art_res_path = handoff_dir.join("service-v4-resume.artifact");
        std::fs::write(&art_res_path, art_res_bytes.as_slice()).unwrap();
        std::fs::set_permissions(&art_res_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let stage_dir = area.path().join("cli-service-v4-resume.paea-stage-v4");
        std::fs::create_dir(&stage_dir).unwrap();
        std::fs::set_permissions(&stage_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (code_sres, out_sres, _err_sres) = run_cli(&[
            "identity",
            "hybrid-service-resume",
            &art_res_pin,
            "--input",
            art_res_path.to_str().unwrap(),
            "--json",
        ]);
        assert_eq!(code_sres, 0);
        let v_sres: serde_json::Value = serde_json::from_slice(&out_sres).unwrap();
        assert_eq!(v_sres["operation"], "hybrid-service-resume");
        assert_eq!(v_sres["publication"], "durable");

        // 9. Failing stdout write retains primary + OutputPhase label in `error_links`,
        //    and `error_links` traverses all secondary cleanup/close fields.
        struct BrokenWrite;
        impl Write for BrokenWrite {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "synthetic broken stdout"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let parsed_rec = crate::parse(
            &[
                "identity",
                "hybrid-service-reconcile",
                &artifact_pin,
                "--input",
                artifact_path.to_str().unwrap(),
                "--json",
            ]
            .map(str::to_owned),
            "en",
        )
        .unwrap();
        let mut broken = BrokenWrite;
        let out_err = execute(&parsed_rec, &mut broken).unwrap_err();
        let (labels_out, _) = error_links(out_err.source().unwrap());
        assert!(labels_out.iter().any(|l| l == "output-write"));

        let open_multi = OpenError {
            cause: swarm_enrollment_authority::authenticated_startup::hybrid::coordinator::OpenCause::Journal(
                swarm_enrollment_state::Error::Closed,
            ),
            parent_close: Some(swarm_enrollment_state::Error::Busy),
            documents_close: Some(config::Error::Busy),
        };
        assert_eq!(error_links(&open_multi).1.len(), 2);

        let close_multi = CloseError {
            personal_journal: Some(swarm_enrollment_state::Error::Closed),
            documents: Some(config::Error::Busy),
            parent: Some(swarm_enrollment_state::Error::Busy),
        };
        assert_eq!(error_links(&close_multi).1.len(), 3);

        let enroll_multi = EnrollError {
            progress: CoordProgress::default(),
            cause: swarm_enrollment_authority::authenticated_startup::hybrid::coordinator::EnrollCause::Journal(
                swarm_enrollment_state::Error::Busy,
            ),
            file_cleanup: Some(config::Error::Busy),
            reservation_cleanup: Some(swarm_enrollment_state::Error::Canceled),
        };
        assert_eq!(error_links(&enroll_multi).1.len(), 2);

        let rec_multi = RecoverError {
            cause: swarm_enrollment_authority::authenticated_startup::hybrid::commitment::Error::Context,
            cleanup: Some(config::Error::Busy),
        };
        assert_eq!(error_links(&rec_multi).1.len(), 1);

        // Unpinned bootstrap decode failure reports BytesRead (never PinMatched).
        let bad_boot_file = handoff_dir.join("bad-bootstrap.json");
        std::fs::write(&bad_boot_file, b"{}").unwrap();
        std::fs::set_permissions(&bad_boot_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let boot_err = load_bootstrap(&bad_boot_file).unwrap_err();
        assert_eq!(boot_err.progress.validation, ReadValidation::BytesRead);
    }
}
