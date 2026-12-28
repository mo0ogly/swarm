//! Private initial-root publisher for v5 hybrid declarations (`HybridServiceArtifact`).
//!
//! Strictly separate from classical v3 (`provisioning::service_installation`):
//! never writes `bootstrap-v3.json` or `personal-authority.seed`, never falls
//! back to v3, never carries the operator business key or installation proof,
//! and never creates or adopts `enrollment-parent/journal.sqlite` (which belongs
//! to an independent enrollment-parent authority).
//!
//! Creates/resumes/recovers a descriptor-owned private directory tree (`0700`
//! dirs, `0600` regular files, `O_NOFOLLOW`, `flock`, `fsync` before atomic
//! `RENAME_NOREPLACE`), initializes the v1 business journal and v2 hybrid WAL
//! personal journal at H0 via `CurrentJournal::create_staged_initial`, and
//! verifies control, v5 declaration, two protected seeds and v2 WAL history
//! before publishing. Creates no OS account, listener, CLI wiring or PRE-02
//! operational governance authority.

use super::hybrid_v4::{self, HybridServiceArtifact};
use crate::{
    authenticated_startup::hybrid::declaration::HybridStartupInputs,
    protected_signer, startup,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rustix::fs::{self as unix, AtFlags, FileType, Mode as FileMode, OFlags, RenameFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    error::Error as StdError,
    ffi::OsStr,
    fmt,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use subtle::ConstantTimeEq;
use swarm_enrollment_bootstrap::{self as bootstrap, HybridHead};
use swarm_enrollment_config::{
    self as config,
    store::{
        self,
        documents::{Documents, DurableReadError, Publication, WriteError},
    },
};
use swarm_enrollment_state::{self as state, current, CurrentJournal, Head, Journal};
use swarm_wire_json as wire;

/// Seven sibling child roots under the service root. `enrollment-parent` is
/// created empty as a `0700` mount point for the independently owned parent
/// journal; this service installer never creates or adopts its SQLite file.
const CHILDREN: [&str; 7] = [
    "identity",
    "business",
    "enrollment-parent",
    "personal",
    "configuration",
    "configuration-witness",
    "personal-witness",
];

/// Distinct v5 stage suffix so v5 staging never collides with v3 `.paea-stage-v1`.
const STAGE_SUFFIX: &str = ".paea-stage-v5";

/// Explicit caller-selected lifecycle mode; never falls back silently from Create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Create,
    ResumeStage,
    RecoverPublished,
}

/// Observed journal progress; error or cancellation never implies rollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalProgress {
    NotAttempted,
    Unknown,
    Acknowledged,
    Observed,
}

/// Separate publication observations across every durable stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Publication,
    pub intent: Publication,
    pub business: JournalProgress,
    pub personal: JournalProgress,
    pub published: Publication,
}

impl Default for Progress {
    /// No IO acknowledgement is invented prior to the corresponding operation.
    fn default() -> Self {
        Self {
            stage: Publication::NotAttempted,
            intent: Publication::NotAttempted,
            business: JournalProgress::NotAttempted,
            personal: JournalProgress::NotAttempted,
            published: Publication::NotAttempted,
        }
    }
}

/// Caller-owned cancellation across filesystem, document and journal kernels.
#[derive(Clone, Default)]
pub struct Context {
    cancelled: Arc<AtomicBool>,
    files: store::Context,
    journal: state::Context,
}

impl fmt::Debug for Context {
    /// Fixed redacted diagnostic label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridServiceInstallationContext { .. }")
    }
}

impl Context {
    /// Create an uncanceled context without IO or timers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark every nested kernel canceled; already acknowledged effects survive.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.files.cancel();
        self.journal.cancel();
    }

    /// Cooperative gate between filesystem/journal stages.
    fn check(&self) -> Result<(), Error> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(Error::Canceled)
        } else {
            Ok(())
        }
    }
}

/// Technical syscall phase only; never formats paths or OS diagnostic strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoPhase {
    Open,
    Read,
    Stat,
    Create,
    Sync,
    Close,
    Rename,
    ReadDirectory,
}

/// Closed v5 private file roles inside `<root>` and `<root>/identity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivateDocument {
    Intent,
    DeclarationV5,
    ControlV2,
    StagingDeclarationV5,
    StagingControlV2,
    PersonalEdSeed,
    PersonalMlSeed,
}

impl PrivateDocument {
    /// Closed protocol filename, never an arbitrary caller path.
    fn name(self) -> &'static str {
        match self {
            Self::Intent => "service-installation-v5.intent",
            Self::DeclarationV5 => "bootstrap-v5.json",
            Self::ControlV2 => "bootstrap-control-v2.json",
            Self::StagingDeclarationV5 => "staging-v5.json",
            Self::StagingControlV2 => "staging-control-v2.json",
            Self::PersonalEdSeed => "personal-ed25519.seed",
            Self::PersonalMlSeed => "personal-mldsa65.seed",
        }
    }
}

/// Typed primary refusal plus independent cleanup chain (`Joined`). Ordinary
/// `Display`/`Debug` never disclose paths, keys, seeds, pins or raw OS text.
pub enum Error {
    Binding,
    Frame(serde_json::Error),
    Encoding(base64::DecodeError),
    Project(std::num::ParseIntError),
    Document {
        document: PrivateDocument,
        cause: Box<Error>,
    },
    Exists,
    Conflict,
    Canceled,
    Artifact(super::Error),
    Storage(config::Error),
    Write(WriteError),
    DurableRead(DurableReadError),
    Bootstrap(bootstrap::Error),
    State(state::Error),
    Startup(startup::Error),
    Declaration(crate::authenticated_startup::Error),
    Signing(protected_signer::Error),
    Io {
        phase: IoPhase,
        cause: std::io::Error,
    },
    Joined {
        cause: Box<Error>,
        cleanup: Box<Error>,
    },
}

impl Error {
    /// Stable redacted category code preserving the primary refusal class.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Binding => "binding",
            Self::Frame(_) => "intent-frame",
            Self::Encoding(_) => "key-encoding",
            Self::Project(_) => "project-encoding",
            Self::Document { cause, .. } => cause.code(),
            Self::Exists => "exists",
            Self::Conflict => "conflict",
            Self::Canceled => "canceled",
            Self::Artifact(e) => e.code(),
            Self::Storage(e) => e.code(),
            Self::Write(e) => e.cause.code(),
            Self::DurableRead(e) => e.cause.code(),
            Self::Bootstrap(e) => e.code(),
            Self::State(e) => e.code(),
            Self::Startup(e) => e.code(),
            Self::Declaration(_) => "hybrid-declaration",
            Self::Signing(_) => "hybrid-signing",
            Self::Io { phase, .. } => match phase {
                IoPhase::Open => "io-open",
                IoPhase::Read => "io-read",
                IoPhase::Stat => "io-stat",
                IoPhase::Create => "io-create",
                IoPhase::Sync => "io-sync",
                IoPhase::Close => "io-close",
                IoPhase::Rename => "io-rename",
                IoPhase::ReadDirectory => "io-read-directory",
            },
            Self::Joined { cause, .. } => cause.code(),
        }
    }
}

impl fmt::Display for Error {
    /// Fixed redacted diagnostic class only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "hybrid service installation: {}", self.code())
    }
}

impl fmt::Debug for Error {
    /// Same redaction as Display.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for Error {
    /// Preserve the primary typed cause; inspect `Joined.cleanup` separately.
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Frame(e) => Some(e),
            Self::Encoding(e) => Some(e),
            Self::Project(e) => Some(e),
            Self::Document { cause, .. } => Some(cause.as_ref()),
            Self::Artifact(e) => Some(e),
            Self::Storage(e) => Some(e),
            Self::Write(e) => Some(e),
            Self::DurableRead(e) => Some(e),
            Self::Bootstrap(e) => Some(e),
            Self::State(e) => Some(e),
            Self::Startup(e) => Some(e),
            Self::Declaration(e) => Some(e),
            Self::Signing(e) => Some(e),
            Self::Io { cause, .. } => Some(cause),
            Self::Joined { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}

/// Complete failure outcome retaining every already-observed publication phase.
pub struct Failure {
    pub cause: Error,
    pub progress: Progress,
}

impl fmt::Display for Failure {
    /// Fixed category and phase summary; never leaks paths or private bytes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.cause)
    }
}

impl fmt::Debug for Failure {
    /// Redacted summary preserving `cause` category and `progress` phases.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridServiceInstallationFailure")
            .field("cause", &self.cause.code())
            .field("progress", &self.progress)
            .finish()
    }
}

impl StdError for Failure {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// Receipt returned only after durable publication or verified published recovery.
/// Carries the exact paths and independent SHA-256 pins required by
/// `load_hybrid_startup`. Debug is redacted.
pub struct InstalledHybrid {
    pub bootstrap_v5_path: String,
    pub bootstrap_v5_pin: String,
    pub control_v2_path: String,
    pub control_v2_pin: String,
    pub personal_ed_seed_path: String,
    pub personal_ml_seed_path: String,
    pub enrollment_parent_journal_path: String,
    pub progress: Progress,
}

impl fmt::Debug for InstalledHybrid {
    /// Omit private paths and pins from routine diagnostics.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridServiceInstallation { <private> }")
    }
}

/// Closed v5 staging intent persisted durably before child creation or writes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentV4 {
    schema_version: i64,
    artifact_pin: String,
    root_directory: String,
    service_uid: u32,
    controller_uid: u32,
    business_public_key: String,
    enrollment_parent_public_key: String,
    personal_authority_public_key: String,
    personal_issuer_public_key: String,
    personal_bootstrap_head: HybridHead,
}

/// Combine primary result and secondary cleanup without discarding either cause.
fn combined<T>(r: Result<T, Error>, c: Result<(), Error>) -> Result<T, Error> {
    match (r, c) {
        (r, Ok(())) => r,
        (Ok(_), Err(e)) => Err(e),
        (Err(cause), Err(cleanup)) => Err(Error::Joined {
            cause: Box::new(cause),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Retain syscall error under its fixed phase without formatting raw OS text.
fn io(phase: IoPhase, cause: impl Into<std::io::Error>) -> Error {
    Error::Io {
        phase,
        cause: cause.into(),
    }
}

/// Canonical lowercase hex SHA-256 of exact bytes.
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Decode a validated canonical base64url dual-signature public key.
fn paired_key(encoded: &str) -> Result<[u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES], Error> {
    URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(Error::Encoding)?
        .try_into()
        .map_err(|_| Error::Binding)
}

/// Decode a validated 64-hex lowercase SHA-256 project digest.
fn project32(digest_hex: &str) -> Result<[u8; 32], Error> {
    let mut out = [0u8; 32];
    if !swarm_identity_contract::digest(digest_hex.as_bytes()) {
        return Err(Error::Binding);
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&digest_hex[2 * i..2 * i + 2], 16).map_err(Error::Project)?;
    }
    Ok(out)
}

/// Encode the closed v5 installation intent binding all pinned identities.
fn encode_intent(a: &HybridServiceArtifact, pin: &str) -> Result<Vec<u8>, Error> {
    let d = a.document();
    wire::encode(&IntentV4 {
        schema_version: 5,
        artifact_pin: pin.to_owned(),
        root_directory: a.root_directory().to_owned(),
        service_uid: d.control.installation.service_uid,
        controller_uid: d.control.installation.controller_uid,
        business_public_key: d.control.installation.pins.public_key.clone(),
        enrollment_parent_public_key: d.enrollment_parent.authority_public_key.clone(),
        personal_authority_public_key: d.personal.authority_public_key.clone(),
        personal_issuer_public_key: d.personal.issuer_public_key.clone(),
        personal_bootstrap_head: d.personal.bootstrap_head.clone(),
    })
    .map_err(Error::Frame)
}

/// Create an absent private file or verify/fsync exact existing bytes.
fn exact(
    r: &store::documents::Reservation<'_>,
    document: PrivateDocument,
    raw: &[u8],
    allow_create: bool,
    phase: &mut Publication,
) -> Result<(), Error> {
    let name = document.name();
    let result = match r.read_private_durable(name, &hash(raw)) {
        Ok(_) => {
            *phase = Publication::Durable;
            Ok(())
        }
        Err(e) if allow_create && matches!(e.cause, config::Error::NotConfigured) => {
            match r.create(name, raw) {
                Ok(p) => {
                    *phase = p;
                    Ok(())
                }
                Err(e) => {
                    *phase = e.publication;
                    Err(Error::Write(e))
                }
            }
        }
        Err(e) => {
            if e.durability == store::documents::ReadDurability::DirectoryAcknowledged {
                *phase = Publication::Durable;
            }
            Err(Error::DurableRead(e))
        }
    };
    result.map_err(|cause| Error::Document {
        document,
        cause: Box::new(cause),
    })
}

/// Close one file descriptor once preserving its OS error.
fn close_fd(file: File) -> Result<(), Error> {
    nix::unistd::close(file)
        .map_err(|e| io(IoPhase::Close, std::io::Error::from_raw_os_error(e as i32)))
}

/// Close every retained descriptor in reverse order without dropping causes.
fn close_all(files: Vec<File>) -> Result<(), Error> {
    let mut result = Ok(());
    for f in files.into_iter().rev() {
        result = combined(result, close_fd(f));
    }
    result
}

/// Require a regular, single-link, `0600` file owned by `uid`.
fn check_private_file(f: &File, uid: u32) -> Result<(), Error> {
    let s = unix::fstat(f).map_err(|e| io(IoPhase::Stat, e))?;
    if FileType::from_raw_mode(s.st_mode) != FileType::RegularFile
        || s.st_mode & 0o7777 != 0o600
        || s.st_uid != uid
        || s.st_nlink != 1
    {
        Err(Error::Binding)
    } else {
        Ok(())
    }
}

/// Verify held file matches the current directory entry (dev + ino + `0600`).
fn check_named_file(dir: &File, name: &OsStr, file: &File, uid: u32) -> Result<(), Error> {
    check_private_file(file, uid)?;
    let a = unix::fstat(file).map_err(|e| io(IoPhase::Stat, e))?;
    let b = unix::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|e| io(IoPhase::Stat, e))?;
    if a.st_dev != b.st_dev || a.st_ino != b.st_ino {
        Err(Error::Binding)
    } else {
        Ok(())
    }
}

/// Verify held directory descriptor matches current entry (dev + ino + `0700`).
fn check_directory(parent: &File, name: &OsStr, held: &File, uid: u32) -> Result<(), Error> {
    let a = unix::fstat(held).map_err(|e| io(IoPhase::Stat, e))?;
    let b =
        unix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|e| io(IoPhase::Stat, e))?;
    if a.st_dev != b.st_dev
        || a.st_ino != b.st_ino
        || a.st_uid != uid
        || a.st_mode & 0o7777 != 0o700
        || FileType::from_raw_mode(a.st_mode) != FileType::Directory
    {
        Err(Error::Binding)
    } else {
        Ok(())
    }
}

/// Open one child directory with `O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC`.
fn open_dir(parent: &File, name: &str) -> Result<File, Error> {
    unix::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        FileMode::empty(),
    )
    .map(File::from)
    .map_err(|e| io(IoPhase::Open, e))
}

/// Require an absent directory entry; any other stat error fails explicitly.
fn require_absent(parent: &File, name: &str) -> Result<(), Error> {
    match unix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        Ok(_) => Err(Error::Exists),
        Err(e) => Err(io(IoPhase::Stat, e)),
    }
}

/// Descriptor-owned v5 private directory tree (`parent`, `stage/root`, 7 children).
struct Tree {
    files: Vec<File>,
    names: Vec<String>,
    parent_path: PathBuf,
    path: PathBuf,
    final_name: String,
    owner: u32,
}

impl Tree {
    /// List immediate child names directly from a held directory descriptor.
    fn entries(dir: &File) -> Result<Vec<std::ffi::OsString>, Error> {
        use std::os::fd::AsRawFd;
        std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|e| io(IoPhase::ReadDirectory, e))?
            .map(|e| {
                e.map(|v| v.file_name())
                    .map_err(|e| io(IoPhase::ReadDirectory, e))
            })
            .collect()
    }

    /// Exclusively create `.paea-stage-v5`, reopen an existing stage, or inspect
    /// the published final root. Always closes acquired FDs on refusal.
    fn open(
        ctx: &Context,
        root: &str,
        uid: u32,
        mode: Mode,
        progress: &mut Progress,
    ) -> Result<Self, Error> {
        ctx.check()?;
        let path = Path::new(root);
        let parent_path = path.parent().ok_or(Error::Binding)?.to_path_buf();
        let final_name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or(Error::Binding)?
            .to_owned();
        let name = if mode == Mode::RecoverPublished {
            final_name.clone()
        } else {
            format!("{final_name}{STAGE_SUFFIX}")
        };
        let parent = store::open_private_directory(&parent_path, uid).map_err(Error::Storage)?;
        let mut files = vec![parent];
        let mut locked = false;
        let result = (|| {
            ctx.check()?;
            if mode != Mode::RecoverPublished {
                require_absent(&files[0], &final_name)?;
            }
            if mode == Mode::Create {
                progress.stage = Publication::Unknown;
                match unix::mkdirat(&files[0], name.as_str(), FileMode::from_raw_mode(0o700)) {
                    Ok(()) => progress.stage = Publication::Visible,
                    Err(rustix::io::Errno::EXIST) => {
                        progress.stage = Publication::NotAttempted;
                        return Err(Error::Exists);
                    }
                    Err(e) => return Err(io(IoPhase::Create, e)),
                }
            }
            files.push(open_dir(&files[0], &name)?);
            match unix::flock(&files[1], unix::FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => locked = true,
                Err(rustix::io::Errno::WOULDBLOCK) => {
                    return Err(Error::Storage(config::Error::Busy));
                }
                Err(e) => return Err(io(IoPhase::Open, e)),
            }
            check_directory(&files[0], OsStr::new(&name), &files[1], uid)?;
            if mode != Mode::Create {
                progress.stage = Publication::Visible;
            }
            Ok(())
        })();
        if let Err(cause) = result {
            let close_res = if locked {
                let unlock = unix::flock(&files[1], unix::FlockOperation::Unlock)
                    .map_err(|e| io(IoPhase::Close, e));
                combined(unlock, close_all(files))
            } else {
                close_all(files)
            };
            return Err(combined::<()>(Err(cause), close_res).unwrap_err());
        }
        let open_path = parent_path.join(&name);
        Ok(Self {
            files,
            names: vec![name],
            parent_path,
            path: open_path,
            final_name,
            owner: uid,
        })
    }

    /// Re-verify every held directory descriptor against its current path name
    /// and confirm all held FDs denote distinct `(st_dev, st_ino)` objects.
    fn check(&self, ctx: &Context) -> Result<(), Error> {
        ctx.check()?;
        let current =
            store::open_private_directory(&self.parent_path, self.owner).map_err(Error::Storage)?;
        let result = (|| {
            let a = unix::fstat(&self.files[0]).map_err(|e| io(IoPhase::Stat, e))?;
            let b = unix::fstat(&current).map_err(|e| io(IoPhase::Stat, e))?;
            if a.st_dev != b.st_dev || a.st_ino != b.st_ino {
                return Err(Error::Binding);
            }
            check_directory(
                &self.files[0],
                OsStr::new(&self.names[0]),
                &self.files[1],
                self.owner,
            )?;
            for (i, name) in self.names.iter().enumerate().skip(1) {
                check_directory(
                    &self.files[1],
                    OsStr::new(name),
                    &self.files[i + 1],
                    self.owner,
                )?;
            }
            let mut seen = Vec::new();
            for file in &self.files {
                let s = unix::fstat(file).map_err(|e| io(IoPhase::Stat, e))?;
                if seen.contains(&(s.st_dev, s.st_ino)) {
                    return Err(Error::Binding);
                }
                seen.push((s.st_dev, s.st_ino));
            }
            Ok(())
        })();
        combined(result, close_fd(current))
    }

    /// Confirm that root contains only allowed v5 children, intent and lock.
    fn root_inventory(&self) -> Result<(), Error> {
        for n in Self::entries(&self.files[1])? {
            if !CHILDREN.iter().any(|c| n == OsStr::new(c))
                && n != OsStr::new(PrivateDocument::Intent.name())
                && n != OsStr::new("private-documents.lock")
            {
                return Err(Error::Binding);
            }
        }
        Ok(())
    }

    /// True only when an existing pre-intent stage contains zero data files.
    fn empty_stage(&self) -> Result<bool, Error> {
        for name in Self::entries(&self.files[1])? {
            if name == OsStr::new("private-documents.lock") {
                continue;
            }
            let Some(child) = CHILDREN.iter().find(|c| name == OsStr::new(c)) else {
                return Ok(false);
            };
            let f = open_dir(&self.files[1], child)?;
            let result = check_directory(&self.files[1], OsStr::new(child), &f, self.owner)
                .and_then(|()| Self::entries(&f).map(|e| e.is_empty()));
            if !combined(result, close_fd(f))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Fsync stage and parent after durable intent creation.
    fn acknowledge_stage(&self, ctx: &Context, progress: &mut Progress) -> Result<(), Error> {
        self.check(ctx)?;
        self.files[1].sync_all().map_err(|e| io(IoPhase::Sync, e))?;
        self.files[0].sync_all().map_err(|e| io(IoPhase::Sync, e))?;
        progress.stage = Publication::Durable;
        self.check(ctx)
    }

    /// Create or open all seven `0700` child directories and retain their FDs.
    fn children(&mut self, ctx: &Context, mode: Mode) -> Result<(), Error> {
        self.check(ctx)?;
        for child in CHILDREN {
            ctx.check()?;
            if mode != Mode::RecoverPublished {
                match unix::mkdirat(&self.files[1], child, FileMode::from_raw_mode(0o700)) {
                    Ok(()) => (),
                    Err(rustix::io::Errno::EXIST) if mode == Mode::ResumeStage => (),
                    Err(e) => return Err(io(IoPhase::Create, e)),
                }
            }
            self.files.push(open_dir(&self.files[1], child)?);
            self.names.push(child.into());
            check_directory(
                &self.files[1],
                OsStr::new(child),
                self.files.last().ok_or(Error::Binding)?,
                self.owner,
            )?;
        }
        self.check(ctx)
    }

    /// Deterministic staging root path for verifying immutable staging declarations.
    fn original_stage(&self) -> PathBuf {
        self.parent_path
            .join(format!("{}{STAGE_SUFFIX}", self.final_name))
    }

    /// Borrow one retained child directory descriptor by fixed name.
    fn child(&self, name: &str) -> Result<&File, Error> {
        let idx = CHILDREN
            .iter()
            .position(|c| *c == name)
            .ok_or(Error::Binding)?;
        self.files.get(idx + 2).ok_or(Error::Binding)
    }

    /// Open/check/close one regular `0600` file, optionally creating it via `O_EXCL`.
    fn checked_file(&self, dir: &File, name: &OsStr, create: bool) -> Result<(), Error> {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let f = if create {
            match unix::openat(
                dir,
                name,
                OFlags::RDWR
                    | OFlags::CREATE
                    | OFlags::EXCL
                    | OFlags::NOFOLLOW
                    | OFlags::CLOEXEC
                    | OFlags::NONBLOCK,
                FileMode::from_raw_mode(0o600),
            ) {
                Ok(f) => f,
                Err(rustix::io::Errno::EXIST) => unix::openat(dir, name, flags, FileMode::empty())
                    .map_err(|e| io(IoPhase::Open, e))?,
                Err(e) => return Err(io(IoPhase::Create, e)),
            }
        } else {
            unix::openat(dir, name, flags, FileMode::empty()).map_err(|e| io(IoPhase::Open, e))?
        };
        let f = File::from(f);
        let result = check_named_file(dir, name, &f, self.owner);
        combined(result, close_fd(f))
    }

    /// Enforce closed file inventory across all seven child directories.
    /// During staging (`Create`/`ResumeStage`), `enrollment-parent/` must stay
    /// empty; during `RecoverPublished`, an independently installed `0600`
    /// `journal.sqlite` (+ WAL/SHM sidecars) is permitted without mutation.
    fn inventory(&self, mode: Mode) -> Result<(), Error> {
        self.root_inventory()?;
        for child in CHILDREN {
            let allowed: &[&str] = match child {
                "identity" => &[
                    PrivateDocument::DeclarationV5.name(),
                    PrivateDocument::ControlV2.name(),
                    PrivateDocument::StagingDeclarationV5.name(),
                    PrivateDocument::StagingControlV2.name(),
                    PrivateDocument::PersonalEdSeed.name(),
                    PrivateDocument::PersonalMlSeed.name(),
                    "private-documents.lock",
                ],
                "business" | "personal" => {
                    &["journal.sqlite", "journal.sqlite-wal", "journal.sqlite-shm"]
                }
                "enrollment-parent" => {
                    if mode == Mode::RecoverPublished {
                        &["journal.sqlite", "journal.sqlite-wal", "journal.sqlite-shm"]
                    } else {
                        &[]
                    }
                }
                "personal-witness" => {
                    if mode == Mode::RecoverPublished {
                        &["personal-pending-v2.bin", "private-documents.lock"]
                    } else {
                        &[]
                    }
                }
                _ => &["config.lock"],
            };
            let dir = self.child(child)?;
            for n in Self::entries(dir)? {
                if !allowed.iter().any(|a| n == OsStr::new(a)) {
                    return Err(Error::Binding);
                }
                self.checked_file(dir, &n, false)?;
            }
        }
        Ok(())
    }

    /// Prepare `business/journal.sqlite` (`0600`) and verify no unsafe object
    /// sits in `business/` before SQLite opens it.
    fn prepare_business_journal(&self, ctx: &Context, mode: Mode) -> Result<(), Error> {
        self.check(ctx)?;
        self.inventory(mode)?;
        let biz_dir = self.child("business")?;
        self.checked_file(biz_dir, OsStr::new("journal.sqlite"), mode != Mode::RecoverPublished)?;
        for name in ["journal.sqlite-wal", "journal.sqlite-shm"] {
            match unix::statat(biz_dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                Err(rustix::io::Errno::NOENT) => (),
                Err(e) => return Err(io(IoPhase::Stat, e)),
                Ok(_) => self.checked_file(biz_dir, OsStr::new(name), false)?,
            }
        }
        self.check(ctx)
    }

    /// Descriptor-bound pre-open check of `personal/` and any existing
    /// `journal.sqlite{,-wal,-shm}` before invoking `CurrentJournal::create_staged_initial`.
    /// Requires `journal.sqlite` absent on `Create`, and regular `0600` owned
    /// by euid on `ResumeStage`.
    fn prepare_personal_journal(&self, ctx: &Context, mode: Mode) -> Result<(), Error> {
        self.check(ctx)?;
        self.inventory(mode)?;
        let p_dir = self.child("personal")?;
        if mode == Mode::Create {
            require_absent(p_dir, "journal.sqlite")?;
            require_absent(p_dir, "journal.sqlite-wal")?;
            require_absent(p_dir, "journal.sqlite-shm")?;
        } else {
            for name in ["journal.sqlite", "journal.sqlite-wal", "journal.sqlite-shm"] {
                match unix::statat(p_dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                    Err(rustix::io::Errno::NOENT) => (),
                    Err(e) => return Err(io(IoPhase::Stat, e)),
                    Ok(_) => self.checked_file(p_dir, OsStr::new(name), false)?,
                }
            }
        }
        self.check(ctx)
    }

    /// Re-verify both `business/journal.sqlite` and `personal/journal.sqlite`
    /// (+ any WAL/SHM sidecars) as `0600` regular single-link files owned by euid.
    fn verify_journals(&self, ctx: &Context, mode: Mode) -> Result<(), Error> {
        self.check(ctx)?;
        self.inventory(mode)?;
        for child in ["business", "personal"] {
            let dir = self.child(child)?;
            self.checked_file(dir, OsStr::new("journal.sqlite"), false)?;
            for name in ["journal.sqlite-wal", "journal.sqlite-shm"] {
                match unix::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                    Err(rustix::io::Errno::NOENT) => (),
                    Err(e) => return Err(io(IoPhase::Stat, e)),
                    Ok(_) => self.checked_file(dir, OsStr::new(name), false)?,
                }
            }
        }
        self.check(ctx)
    }

    /// Fsync every verified regular file, then every child directory and root.
    fn sync(&self, ctx: &Context, mode: Mode) -> Result<(), Error> {
        self.check(ctx)?;
        self.inventory(mode)?;
        for child in CHILDREN {
            let dir = self.child(child)?;
            for name in Self::entries(dir)? {
                ctx.check()?;
                let f = unix::openat(
                    dir,
                    name.as_os_str(),
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                    FileMode::empty(),
                )
                .map(File::from)
                .map_err(|e| io(IoPhase::Open, e))?;
                let result = check_named_file(dir, name.as_os_str(), &f, self.owner)
                    .and_then(|()| f.sync_all().map_err(|e| io(IoPhase::Sync, e)))
                    .and_then(|()| check_named_file(dir, name.as_os_str(), &f, self.owner));
                combined(result, close_fd(f))?;
            }
            dir.sync_all().map_err(|e| io(IoPhase::Sync, e))?;
        }
        self.files[1].sync_all().map_err(|e| io(IoPhase::Sync, e))?;
        self.check(ctx)
    }

    /// Atomically publish `.paea-stage-v5` to final root via `RENAME_NOREPLACE`.
    fn publish(&mut self, ctx: &Context, progress: &mut Progress) -> Result<(), Error> {
        self.check(ctx)?;
        progress.published = Publication::Unknown;
        match unix::renameat_with(
            &self.files[0],
            self.names[0].as_str(),
            &self.files[0],
            self.final_name.as_str(),
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => (),
            Err(rustix::io::Errno::EXIST) => {
                progress.published = Publication::NotAttempted;
                return Err(Error::Exists);
            }
            Err(e) => return Err(io(IoPhase::Rename, e)),
        }
        self.names[0] = self.final_name.clone();
        self.path = self.parent_path.join(&self.final_name);
        progress.published = Publication::Visible;
        self.check(ctx)
    }

    /// Fsync parent directory to acknowledge durable publication (and stage).
    fn acknowledge_published(&self, ctx: &Context, progress: &mut Progress) -> Result<(), Error> {
        self.check(ctx)?;
        self.files[0].sync_all().map_err(|e| io(IoPhase::Sync, e))?;
        progress.stage = Publication::Durable;
        progress.published = Publication::Durable;
        self.check(ctx)
    }

    /// Release `flock` and close every retained descriptor preserving errors.
    fn close(self) -> Result<(), Error> {
        let released = unix::flock(&self.files[1], unix::FlockOperation::Unlock)
            .map_err(|e| io(IoPhase::Close, e));
        combined(released, close_all(self.files))
    }
}

/// Persist or verify `service-installation-v5.intent` durably in stage/root.
fn persist_intent(
    ctx: &Context,
    tree: &Tree,
    a: &HybridServiceArtifact,
    pin: &str,
    mode: Mode,
    progress: &mut Progress,
) -> Result<(), Error> {
    let raw = encode_intent(a, pin)?;
    let allow_create = match mode {
        Mode::Create => true,
        Mode::ResumeStage => tree.empty_stage()?,
        Mode::RecoverPublished => false,
    };
    let docs = Documents::open(&tree.path, tree.owner).map_err(Error::Storage)?;
    let res = (|| {
        let r = docs.reserve(&ctx.files).map_err(Error::Storage)?;
        let inner = exact(&r, PrivateDocument::Intent, &raw, allow_create, &mut progress.intent);
        combined(inner, r.finish().map_err(Error::Storage))
    })();
    combined(res, docs.close().map_err(Error::Storage))?;
    if mode == Mode::RecoverPublished {
        progress.published = Publication::Visible;
    }
    Ok(())
}

/// Persist or verify all six v5 private files inside `identity/` via `Documents`.
/// All canonical encodings run before opening `Documents` so every post-open
/// exit path closes the directory handle and retains close errors.
fn persist_identity_documents(
    ctx: &Context,
    tree: &Tree,
    a: &HybridServiceArtifact,
    mode: Mode,
) -> Result<(String, String), Error> {
    let final_raw =
        bootstrap::encode_hybrid_authenticated(a.document()).map_err(Error::Bootstrap)?;
    let final_control =
        bootstrap::encode_control_paired(&a.document().control).map_err(Error::Bootstrap)?;
    let final_v5_pin = hash(&final_raw);
    let final_ctrl_pin = hash(&final_control);
    let staged = hybrid_v4::stage_declaration(a.document(), &tree.original_stage())
        .map_err(Error::Artifact)?;
    let stage_raw = bootstrap::encode_hybrid_authenticated(&staged).map_err(Error::Bootstrap)?;
    let stage_control =
        bootstrap::encode_control_paired(&staged.control).map_err(Error::Bootstrap)?;

    let docs = Documents::open(&tree.path.join("identity"), tree.owner).map_err(Error::Storage)?;
    let res = (|| {
        let r = docs.reserve(&ctx.files).map_err(Error::Storage)?;
        let inner = (|| {
            for (doc_role, bytes) in [
                (PrivateDocument::DeclarationV5, final_raw.as_slice()),
                (PrivateDocument::ControlV2, final_control.as_slice()),
                (PrivateDocument::StagingDeclarationV5, stage_raw.as_slice()),
                (PrivateDocument::StagingControlV2, stage_control.as_slice()),
                (PrivateDocument::PersonalEdSeed, a.personal_ed_seed().as_slice()),
                (PrivateDocument::PersonalMlSeed, a.personal_ml_seed().as_slice()),
            ] {
                ctx.check()?;
                let mut phase = Publication::NotAttempted;
                exact(&r, doc_role, bytes, mode != Mode::RecoverPublished, &mut phase)?;
            }
            Ok(())
        })();
        combined(inner, r.finish().map_err(Error::Storage))
    })();
    combined(res, docs.close().map_err(Error::Storage))?;
    Ok((final_v5_pin, final_ctrl_pin))
}

/// Apply `business_initial` to the v1 business journal at genesis `Head::default()`.
fn apply_business_initial(
    ctx: &Context,
    path: &Path,
    key: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES],
    project: [u8; 32],
    raw: &[u8],
    expected: &Head,
    progress: &mut JournalProgress,
) -> Result<(), Error> {
    ctx.check()?;
    let journal = Journal::open_paired(&ctx.journal, path, &key, project).map_err(Error::State)?;
    *progress = JournalProgress::Unknown;
    let res = journal
        .apply(&ctx.journal, &Head::default(), raw)
        .map_err(Error::State)
        .and_then(|h| {
            if &h == expected {
                *progress = JournalProgress::Acknowledged;
                Ok(())
            } else {
                Err(Error::Conflict)
            }
        });
    combined(res, journal.close().map_err(Error::State))
}

/// Verify control v2 + v1 business journal, canonical v5 declaration bytes,
/// both protected hybrid seed files, and v2 hybrid WAL journal at H0.
fn verify_installed(
    ctx: &Context,
    tree: &Tree,
    a: &HybridServiceArtifact,
    published: bool,
) -> Result<(), Error> {
    tree.check(ctx)?;
    let prefix = if published { "bootstrap" } else { "staging" };
    let d = if published {
        a.document().clone()
    } else {
        hybrid_v4::stage_declaration(a.document(), &tree.path).map_err(Error::Artifact)?
    };
    let control_raw = bootstrap::encode_control_paired(&d.control).map_err(Error::Bootstrap)?;
    let control_path = tree.path.join(format!("identity/{prefix}-control-v2.json"));
    startup::check_paired(
        &ctx.journal,
        control_path.to_str().ok_or(Error::Binding)?,
        &hash(&control_raw),
    )
    .map_err(Error::Startup)?;

    let decl_raw = bootstrap::encode_hybrid_authenticated(&d).map_err(Error::Bootstrap)?;
    let decl_name = format!("{prefix}-v5.json");
    let id_dir = tree.child("identity")?;
    let decl_fd = unix::openat(
        id_dir,
        decl_name.as_str(),
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        FileMode::empty(),
    )
    .map(File::from)
    .map_err(|e| io(IoPhase::Open, e))?;
    let mut read_decl = Vec::new();
    let read_res = check_named_file(id_dir, OsStr::new(&decl_name), &decl_fd, tree.owner)
        .and_then(|()| {
            (&decl_fd)
                .read_to_end(&mut read_decl)
                .map(|_| ())
                .map_err(|e| io(IoPhase::Read, e))
        })
        .and_then(|()| check_named_file(id_dir, OsStr::new(&decl_name), &decl_fd, tree.owner));
    combined(read_res, close_fd(decl_fd))?;
    if !bool::from(hash(&read_decl).as_bytes().ct_eq(hash(&decl_raw).as_bytes())) {
        return Err(Error::Conflict);
    }
    let decoded = bootstrap::decode_hybrid_authenticated(&read_decl).map_err(Error::Bootstrap)?;
    if decoded != d {
        return Err(Error::Conflict);
    }
    let inputs = HybridStartupInputs::from_document(&decoded).map_err(Error::Declaration)?;

    let ed_seed_path = tree.path.join("identity/personal-ed25519.seed");
    let ml_seed_path = tree.path.join("identity/personal-mldsa65.seed");
    let signer = protected_signer::load_hybrid(
        &ed_seed_path,
        &ml_seed_path,
        inputs.personal_authority().public_bytes(),
    )
    .map_err(Error::Signing)?;
    drop(signer);

    let personal_path = tree.path.join("personal/journal.sqlite");
    let mut cj = CurrentJournal::open(
        &ctx.journal,
        &personal_path,
        inputs.personal_authority().clone(),
        inputs.personal_project(),
    )
    .map_err(Error::State)?;
    let confirmed = cj
        .confirm(
            &ctx.journal,
            &current::Head::genesis(),
            &[a.personal_initial()],
        )
        .map_err(Error::State)
        .and_then(|head| {
            if &head == inputs.bootstrap_head() {
                Ok(())
            } else {
                Err(Error::Conflict)
            }
        });
    combined(confirmed, cj.close().map_err(Error::State))?;
    tree.check(ctx)
}

/// Publish or explicitly recover a protected v5 hybrid service root from an
/// independently pinned `HybridServiceArtifact`.
///
/// Preconditions: caller supplies `expected_pin` from an independent channel
/// and runs under the declared `service_uid`. Never modifies classical v3,
/// never creates or adopts `enrollment-parent/journal.sqlite`, never silently
/// retries or deletes partial stages, and retains every observed publication
/// phase and cleanup error in `Failure`.
pub fn install(
    ctx: &Context,
    artifact: &HybridServiceArtifact,
    expected_pin: &str,
    mode: Mode,
) -> Result<InstalledHybrid, Failure> {
    let mut progress = Progress::default();
    let precheck = (|| -> Result<HybridStartupInputs, Error> {
        ctx.check()?;
        let actual_pin = artifact.pin().map_err(Error::Artifact)?;
        if !swarm_identity_contract::digest(expected_pin.as_bytes())
            || !bool::from(actual_pin.as_bytes().ct_eq(expected_pin.as_bytes()))
        {
            return Err(Error::Bootstrap(bootstrap::Error::Pin));
        }
        let doc = artifact.document();
        if rustix::process::geteuid().as_raw() != doc.control.installation.service_uid {
            return Err(Error::Binding);
        }
        HybridStartupInputs::from_document(doc).map_err(Error::Declaration)
    })();
    let inputs = match precheck {
        Ok(i) => i,
        Err(cause) => return Err(Failure { cause, progress }),
    };

    let mut tree = match Tree::open(
        ctx,
        artifact.root_directory(),
        inputs.service_uid(),
        mode,
        &mut progress,
    ) {
        Ok(t) => t,
        Err(cause) => return Err(Failure { cause, progress }),
    };

    let body = (|| -> Result<(String, String), Error> {
        tree.check(ctx)?;
        tree.root_inventory()?;
        persist_intent(ctx, &tree, artifact, expected_pin, mode, &mut progress)?;
        if mode != Mode::RecoverPublished {
            tree.acknowledge_stage(ctx, &mut progress)?;
        }
        tree.children(ctx, mode)?;
        let pins = persist_identity_documents(ctx, &tree, artifact, mode)?;

        if mode != Mode::RecoverPublished {
            tree.prepare_business_journal(ctx, mode)?;
            let doc = artifact.document();
            apply_business_initial(
                ctx,
                &tree.path.join("business/journal.sqlite"),
                paired_key(&doc.control.installation.pins.public_key)?,
                project32(&doc.control.project_context_digest)?,
                artifact.business_initial(),
                &doc.control.authority_head,
                &mut progress.business,
            )?;
            ctx.check()?;
            tree.prepare_personal_journal(ctx, mode)?;

            progress.personal = JournalProgress::Unknown;
            CurrentJournal::create_staged_initial(
                &ctx.journal,
                &tree.path.join("personal/journal.sqlite"),
                inputs.personal_authority().clone(),
                inputs.personal_project(),
                artifact.personal_initial(),
                inputs.bootstrap_head(),
                mode == Mode::ResumeStage,
            )
            .map_err(Error::State)?;
            progress.personal = JournalProgress::Acknowledged;
            tree.verify_journals(ctx, mode)?;
        } else {
            tree.verify_journals(ctx, mode)?;
        }

        verify_installed(ctx, &tree, artifact, mode == Mode::RecoverPublished)?;
        if mode == Mode::RecoverPublished {
            progress.business = JournalProgress::Observed;
            progress.personal = JournalProgress::Observed;
        }
        tree.sync(ctx, mode)?;
        if mode != Mode::RecoverPublished {
            tree.check(ctx)?;
            tree.publish(ctx, &mut progress)?;
        }
        tree.acknowledge_published(ctx, &mut progress)?;
        Ok(pins)
    })();

    let final_root = tree.path.clone();
    let close_res = tree.close();
    match combined(body, close_res) {
        Ok((bootstrap_v5_pin, control_v2_pin)) => Ok(InstalledHybrid {
            bootstrap_v5_path: final_root
                .join("identity/bootstrap-v5.json")
                .to_string_lossy()
                .into_owned(),
            bootstrap_v5_pin,
            control_v2_path: final_root
                .join("identity/bootstrap-control-v2.json")
                .to_string_lossy()
                .into_owned(),
            control_v2_pin,
            personal_ed_seed_path: final_root
                .join("identity/personal-ed25519.seed")
                .to_string_lossy()
                .into_owned(),
            personal_ml_seed_path: final_root
                .join("identity/personal-mldsa65.seed")
                .to_string_lossy()
                .into_owned(),
            enrollment_parent_journal_path: final_root
                .join("enrollment-parent/journal.sqlite")
                .to_string_lossy()
                .into_owned(),
            progress,
        }),
        Err(cause) => Err(Failure { cause, progress }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        authenticated_startup::hybrid::{
            commitment::{observation, Batch, DOMAIN, RECEIPT_DOMAIN},
            coordinator::HybridEnrollmentCoordinator,
            declaration::load_hybrid_startup,
        },
        credentials, personal,
        provisioning::{
            hybrid_v4::{prepare_hybrid, HybridRequest, HybridServiceArtifact},
            Request,
        },
    };

    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use swarm_enrollment_config::AuthorityPin;
    use swarm_hybrid_signature::SigningKey as HybridSigningKey;

    fn private_tempdir() -> tempfile::TempDir {
        let base = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = tempfile::tempdir_in(base).unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    fn build_request(root_dir: &Path, uid: u32, parent_pub: &str, issuer_pub: &str, parent_head: Head) -> HybridRequest {
        let mut base: Request = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/paea_provisioning_request.json"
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
            enrollment_grant_id: "enroll-grant-v5".into(),
            enrollment_grant_generation: 1,
            enrollment_parent_expected_head: parent_head,
            issuer_public_key: issuer_pub.into(),
        }
    }

    #[test]
    fn hybrid_v5_service_installation_publishes_recovers_and_runs_full_c07_chain() {
        let uid = rustix::process::geteuid().as_raw();
        let area = private_tempdir();
        let service_root = area.path().join("service-v5");

        // Independent enrollment-parent key & issuer key (never carried in service artifact).
        let parent_key =
            swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x71u8; 32]);
        let parent_pub_bytes = parent_key.verifying_key().to_bytes();
        let parent_pub = URL_SAFE_NO_PAD.encode(&parent_pub_bytes);
        let parent_project = project32(&"2".repeat(64)).unwrap();

        let issuer_key = HybridSigningKey::from_seeds(&[0x81u8; 32], &[0x82u8; 32]);
        let issuer_pub = URL_SAFE_NO_PAD.encode(issuer_key.verifying_key().to_bytes());

        // Placeholder expected parent head for initial provisioning (we will seed the exact live grant
        // once we know H0 and the batch commitment C, then prepare a request pinned to that exact head!).
        // First build a request with a placeholder parent head to verify pre-IO refusals & staging.
        let placeholder_head = Head {
            sequence: 1,
            digest: "c".repeat(64),
        };
        let req0 = build_request(&service_root, uid, &parent_pub, &issuer_pub, placeholder_head);
        let prepared0 = prepare_hybrid(&req0).unwrap();
        let artifact0 = HybridServiceArtifact::from_prepared(&prepared0).unwrap();
        let pin0 = artifact0.pin().unwrap();

        // 1. Pre-IO refusals: wrong pin, canceled context, wrong euid.
        let ctx = Context::new();
        let wrong_pin = "0".repeat(64);
        let err_pin = install(&ctx, &artifact0, &wrong_pin, Mode::Create).unwrap_err();
        assert_eq!(err_pin.cause.code(), "pin");
        assert_eq!(err_pin.progress.stage, Publication::NotAttempted);
        assert!(!service_root.exists());

        let canceled = Context::new();
        canceled.cancel();
        let err_cancel = install(&canceled, &artifact0, &pin0, Mode::Create).unwrap_err();
        assert_eq!(err_cancel.cause.code(), "canceled");
        assert_eq!(err_cancel.progress.stage, Publication::NotAttempted);
        assert!(!service_root.exists());

        // 2. Valid Create on `service_root`: publishes v5 root cleanly without touching v3 or parent DB.
        let installed = install(&ctx, &artifact0, &pin0, Mode::Create).unwrap();
        assert_eq!(installed.progress.stage, Publication::Durable);
        assert_eq!(installed.progress.intent, Publication::Durable);
        assert_eq!(installed.progress.business, JournalProgress::Acknowledged);
        assert_eq!(installed.progress.personal, JournalProgress::Acknowledged);
        assert_eq!(installed.progress.published, Publication::Durable);
        assert!(!format!("{installed:?}").contains("service-v5"));
        assert!(!format!("{installed:?}").contains(&installed.bootstrap_v5_pin));

        // Zero classical v3 files exist; v3 decoder refuses bootstrap-v5.json.
        assert!(!service_root.join("identity/bootstrap-v3.json").exists());
        assert!(!service_root.join("identity/personal-authority.seed").exists());
        assert!(service_root.join("enrollment-parent").is_dir());
        assert!(!Path::new(&installed.enrollment_parent_journal_path).exists());
        let raw_v5 = std::fs::read(&installed.bootstrap_v5_path).unwrap();
        assert!(bootstrap::decode_authenticated(&raw_v5).is_err());
        assert_eq!(
            std::fs::metadata(&installed.personal_ed_seed_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&installed.personal_ml_seed_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o600
        );

        // 3. Second Create on existing published root refuses Exists without mutation.
        let err_dup = install(&ctx, &artifact0, &pin0, Mode::Create).unwrap_err();
        assert_eq!(err_dup.cause.code(), "exists");

        // 4. RecoverPublished succeeds and observes business/personal journals; wrong pin refuses.
        let recovered = install(&ctx, &artifact0, &pin0, Mode::RecoverPublished).unwrap();
        assert_eq!(recovered.progress.business, JournalProgress::Observed);
        assert_eq!(recovered.progress.personal, JournalProgress::Observed);
        assert_eq!(recovered.progress.published, Publication::Durable);
        assert_eq!(recovered.bootstrap_v5_pin, installed.bootstrap_v5_pin);
        assert!(install(&ctx, &artifact0, &wrong_pin, Mode::RecoverPublished).is_err());

        // 5. ResumeStage: pre-created stage with durable intent completes cleanly; mismatched intent refuses.
        let resume_root = area.path().join("service-v5-resume");
        let req_res = build_request(
            &resume_root,
            uid,
            &parent_pub,
            &issuer_pub,
            Head {
                sequence: 1,
                digest: "d".repeat(64),
            },
        );
        let prep_res = prepare_hybrid(&req_res).unwrap();
        let art_res = HybridServiceArtifact::from_prepared(&prep_res).unwrap();
        let pin_res = art_res.pin().unwrap();
        let stage_dir = area.path().join(format!("service-v5-resume{STAGE_SUFFIX}"));
        std::fs::create_dir(&stage_dir).unwrap();
        std::fs::set_permissions(&stage_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Write exact durable intent into stage_dir (simulating crash right after intent).
        let intent_bytes = encode_intent(&art_res, &pin_res).unwrap();
        let stage_docs = Documents::open(&stage_dir, uid).unwrap();
        let stage_files_ctx = store::Context::new();
        let r = stage_docs.reserve(&stage_files_ctx).unwrap();
        r.create(PrivateDocument::Intent.name(), &intent_bytes).unwrap();
        r.finish().unwrap();
        stage_docs.close().unwrap();

        // Mismatched artifact targeting the SAME resume_root refuses ResumeStage without modifying stage.
        let prep_other = prepare_hybrid(&req_res).unwrap();
        let art_other = HybridServiceArtifact::from_prepared(&prep_other).unwrap();
        let pin_other = art_other.pin().unwrap();
        let err_mismatch = install(&ctx, &art_other, &pin_other, Mode::ResumeStage).unwrap_err();
        assert!(matches!(
            err_mismatch.cause,
            Error::Document {
                document: PrivateDocument::Intent,
                ..
            }
        ));
        assert_eq!(err_mismatch.progress.stage, Publication::Visible);
        assert!(err_mismatch.progress.published != Publication::Durable);

        // Pre-populate personal/journal.sqlite at H0 in the stage so ResumeStage exercises
        // `CurrentJournal::create_staged_initial(..., allow_existing_resume = true)` over an
        // already-created v2 WAL (plus direct refusals of Exists and tampered frame).
        let stage_personal_dir = stage_dir.join("personal");
        std::fs::create_dir(&stage_personal_dir).unwrap();
        std::fs::set_permissions(&stage_personal_dir, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let stage_personal_db = stage_personal_dir.join("journal.sqlite");
        let res_inputs = HybridStartupInputs::from_document(art_res.document()).unwrap();
        let state_ctx_res = state::Context::new();
        // Tampered initial frame refuses CurrentWire before touching disk.
        let mut tampered_init = art_res.personal_initial().to_vec();
        let last_idx = tampered_init.len() - 2;
        tampered_init[last_idx] ^= 1;
        assert!(matches!(
            CurrentJournal::create_staged_initial(
                &state_ctx_res,
                &stage_personal_db,
                res_inputs.personal_authority().clone(),
                res_inputs.personal_project(),
                &tampered_init,
                res_inputs.bootstrap_head(),
                false,
            ),
            Err(state::Error::CurrentWire(_))
        ));
        assert!(!stage_personal_db.exists());
        // Valid first creation succeeds; second call with allow_existing_resume=false refuses Exists.
        CurrentJournal::create_staged_initial(
            &state_ctx_res,
            &stage_personal_db,
            res_inputs.personal_authority().clone(),
            res_inputs.personal_project(),
            art_res.personal_initial(),
            res_inputs.bootstrap_head(),
            false,
        )
        .unwrap();
        assert!(matches!(
            CurrentJournal::create_staged_initial(
                &state_ctx_res,
                &stage_personal_db,
                res_inputs.personal_authority().clone(),
                res_inputs.personal_project(),
                art_res.personal_initial(),
                res_inputs.bootstrap_head(),
                false,
            ),
            Err(state::Error::Exists)
        ));

        // Non-empty `enrollment-parent/` in stage refuses Binding before publication.
        let stage_ep_dir = stage_dir.join("enrollment-parent");
        std::fs::create_dir(&stage_ep_dir).unwrap();
        std::fs::set_permissions(&stage_ep_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let rogue_ep = stage_ep_dir.join("journal.sqlite");
        std::fs::write(&rogue_ep, b"rogue").unwrap();
        std::fs::set_permissions(&rogue_ep, std::fs::Permissions::from_mode(0o600)).unwrap();
        let err_rogue_ep = install(&ctx, &art_res, &pin_res, Mode::ResumeStage).unwrap_err();
        assert_eq!(err_rogue_ep.cause.code(), "binding");
        std::fs::remove_file(&rogue_ep).unwrap();

        // Concurrent flock contention on stage refuses Storage(Busy) ("busy").
        let held_stage = open_dir(
            &File::open(area.path()).unwrap(),
            &format!("service-v5-resume{STAGE_SUFFIX}"),
        )
        .unwrap();
        unix::flock(&held_stage, unix::FlockOperation::NonBlockingLockExclusive).unwrap();
        let err_busy = install(&ctx, &art_res, &pin_res, Mode::ResumeStage).unwrap_err();
        assert_eq!(err_busy.cause.code(), "busy");
        unix::flock(&held_stage, unix::FlockOperation::Unlock).unwrap();
        close_fd(held_stage).unwrap();

        // Matching artifact completes ResumeStage (exercising allow_existing_resume = true) and publishes.
        let resumed = install(&ctx, &art_res, &pin_res, Mode::ResumeStage).unwrap();
        assert_eq!(resumed.progress.stage, Publication::Durable);
        assert_eq!(resumed.progress.personal, JournalProgress::Acknowledged);
        assert_eq!(resumed.progress.published, Publication::Durable);
        assert!(resume_root.join("personal/journal.sqlite").is_file());

        // RecoverPublished failing after intent verification preserves published == Publication::Visible.
        let bad_seed_path = resume_root.join("identity/personal-ed25519.seed");
        std::fs::write(&bad_seed_path, [0xAAu8; 32]).unwrap();
        std::fs::set_permissions(&bad_seed_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let err_rec_fail = install(&ctx, &art_res, &pin_res, Mode::RecoverPublished).unwrap_err();
        assert_eq!(err_rec_fail.progress.published, Publication::Visible);

        // Wrong service_uid refuses Binding before touching disk.
        let wrong_uid_root = area.path().join("service-v5-wrong-uid");
        let req_uid = build_request(
            &wrong_uid_root,
            uid.saturating_add(1000),
            &parent_pub,
            &issuer_pub,
            Head {
                sequence: 1,
                digest: "c".repeat(64),
            },
        );
        let prep_uid = prepare_hybrid(&req_uid).unwrap();
        let art_uid = HybridServiceArtifact::from_prepared(&prep_uid).unwrap();
        let pin_uid = art_uid.pin().unwrap();
        let err_uid = install(&ctx, &art_uid, &pin_uid, Mode::Create).unwrap_err();
        assert_eq!(err_uid.cause.code(), "binding");
        assert!(!wrong_uid_root.exists());

        // 6. FULL END-TO-END CHAIN (zero journal-test-fixtures!):
        //    prepare_hybrid -> HybridServiceArtifact -> install(Create) -> independent enrollment-parent
        //    grant -> load_hybrid_startup -> HybridEnrollmentCoordinator::open -> enroll_once -> H2 ->
        //    reopen -> recover_committed -> one-shot issue_observation + verify_observation!
        let e2e_root = area.path().join("service-v5-e2e");
        let bootstrap_record = personal::Bootstrap {
            schema_version: 1,
            installation_digest: req0.base.installation_digest.clone(),
            principal: req0.base.grant.principal.clone(),
            generation: req0.base.personal_generation,
            parameters: req0.base.parameters,
            proof_commitment: "e".repeat(64),
        };
        // First prepare material with placeholder head, compute exact commitment C for the real H0,
        // sign the real independent enrollment-parent grant to obtain the real parent_live Head,
        // then build the final v5 artifact bound to that exact parent_live Head!
        let account_record = credentials::Record {
            schema_version: 1,
            algorithm: "argon2id-v19".into(),
            installation_digest: bootstrap_record.installation_digest.clone(),
            principal: bootstrap_record.principal.clone(),
            generation: bootstrap_record.generation,
            parameters: bootstrap_record.parameters,
            salt: URL_SAFE_NO_PAD.encode([9u8; 32]),
            derived: URL_SAFE_NO_PAD.encode([10u8; 32]),
        };
        let account_body = credentials::encode(&account_record).unwrap();
        let lot = "lot-e2e-v5";

        // Prepare e2e material using real OS entropy, then re-pin parent_expected_head to the
        // exact independently signed parent grant frame matching this material's personal key & H0!
        let tmp_req = build_request(
            &e2e_root,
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
        let personal_auth_e2e = current::Authority::new(
            &AuthorityPin::parse(&prep_tmp.declaration().unwrap().personal.authority_public_key)
                .unwrap(),
        )
        .unwrap();
        let personal_project_e2e = project32(&tmp_req.base.personal_project_context_digest).unwrap();
        let h0_e2e = prep_tmp
            .declaration()
            .unwrap()
            .personal
            .bootstrap_head
            .to_current_head()
            .unwrap();
        let actual_bootstrap = personal::decode_bootstrap(
            current::verify_change(
                prep_tmp.personal_initial(),
                &personal_auth_e2e,
                personal_project_e2e,
                &current::Head::genesis(),
            )
            .unwrap()
            .body(),
        )
        .unwrap();
        let batch_e2e = Batch {
            project: personal_project_e2e,
            authority: &personal_auth_e2e,
            grant: &tmp_req.enrollment_grant_id,
            generation: tmp_req.enrollment_grant_generation,
            lot,
            base: &h0_e2e,
            bootstrap: &actual_bootstrap,
        };
        let commitment_c = batch_e2e.commit(&account_body).unwrap();
        let approval_e2e = issuer_key.sign(DOMAIN, &commitment_c).unwrap().to_bytes();

        // Sign the independent enrollment-parent grant frame (pure, before creating disk DB).
        let parent_grant_frame = state::sign_change_paired(
            &parent_key,
            parent_project,
            &Head::default(),
            "enroll",
            &tmp_req.enrollment_grant_id,
            &commitment_c,
        )
        .unwrap();
        let parent_live_head = Head {
            sequence: 1,
            digest: hash(&parent_grant_frame),
        };

        // Reconstruct final operator package with exact live parent head (keeping same 128B secrets).
        let final_req = build_request(
            &e2e_root,
            uid,
            &parent_pub,
            &issuer_pub,
            parent_live_head.clone(),
        );
        let final_req_bytes = hybrid_v4::encode_hybrid_request(&final_req).unwrap();
        let mut final_pkg = Vec::new();
        let hdr_len = b"swarm-initial-provisioning-v5\n".len() + 4 * 32;
        final_pkg.extend_from_slice(&raw_pkg[..hdr_len]);
        final_pkg.extend_from_slice(&final_req_bytes);
        let prep_e2e = hybrid_v4::PreparedHybrid::decode_private(&final_pkg).unwrap();
        let art_e2e = HybridServiceArtifact::from_prepared(&prep_e2e).unwrap();
        let pin_e2e = art_e2e.pin().unwrap();

        // Install v5 root on disk via hybrid_service_installation::install!
        let inst_e2e = install(&ctx, &art_e2e, &pin_e2e, Mode::Create).unwrap();

        // Independently create the enrollment-parent journal at `inst_e2e.enrollment_parent_journal_path`.
        let state_ctx = state::Context::new();
        let parent_path = PathBuf::from(&inst_e2e.enrollment_parent_journal_path);
        let parent_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&parent_path)
            .unwrap();
        drop(parent_file);
        let parent_writer =
            Journal::open_paired(&state_ctx, &parent_path, &parent_pub_bytes, parent_project)
                .unwrap();
        let applied_parent = parent_writer
            .apply(&state_ctx, &Head::default(), &parent_grant_frame)
            .unwrap();
        assert_eq!(applied_parent, parent_live_head);

        // Load published v5 root through the real startup loader & coordinator!
        let startup = load_hybrid_startup(
            &inst_e2e.bootstrap_v5_path,
            &inst_e2e.bootstrap_v5_pin,
            Path::new(&inst_e2e.personal_ed_seed_path),
            Path::new(&inst_e2e.personal_ml_seed_path),
        )
        .unwrap();
        let coord = HybridEnrollmentCoordinator::open(&state_ctx, startup, None).unwrap();
        let files_ctx = store::Context::new();
        let receipt = coord
            .enroll_once(
                &files_ctx,
                &state_ctx,
                &actual_bootstrap,
                lot,
                &account_body,
                &approval_e2e,
            )
            .unwrap();
        assert_eq!(receipt.head.sequence(), 3);
        coord.close().unwrap();

        // Full reopen -> recover_committed -> one-shot observer receipt verification!
        let startup2 = load_hybrid_startup(
            &inst_e2e.bootstrap_v5_path,
            &inst_e2e.bootstrap_v5_pin,
            Path::new(&inst_e2e.personal_ed_seed_path),
            Path::new(&inst_e2e.personal_ml_seed_path),
        )
        .unwrap();
        let coord2 = HybridEnrollmentCoordinator::open(&state_ctx, startup2, None).unwrap();
        assert_eq!(
            coord2
                .recover_committed(&files_ctx, &state_ctx, &actual_bootstrap, lot)
                .unwrap(),
            receipt.head
        );

        let observer_key = HybridSigningKey::from_seeds(&[0x91u8; 32], &[0x92u8; 32]);
        let observer_pub = URL_SAFE_NO_PAD.encode(observer_key.verifying_key().to_bytes());
        let observer_auth =
            current::Authority::new(&AuthorityPin::parse(&observer_pub).unwrap()).unwrap();
        let (mut challenge, nonce) = coord2
            .issue_observation(&files_ctx, &state_ctx, &actual_bootstrap, lot, &observer_auth)
            .unwrap();
        let witness_sig = observer_key
            .sign(RECEIPT_DOMAIN, &observation(&nonce, &commitment_c, &receipt.head))
            .unwrap()
            .to_bytes();
        assert_eq!(
            coord2
                .verify_observation(
                    &files_ctx,
                    &state_ctx,
                    &actual_bootstrap,
                    lot,
                    &mut challenge,
                    &witness_sig,
                )
                .unwrap(),
            receipt.head
        );
        coord2.close().unwrap();
        parent_writer.close().unwrap();
    }
}
