//! CLI preparation selection and owned subprocess lifecycle; no Work dispatch.
use super::*;
use crate::{ModelRoute, Provider};
use std::{
    collections::BTreeSet,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

/// Private claim result; neither branch is serializable or a public execution API.
/// Admission has already moved its reservation to estimated before construction.
pub enum PreparationWorkerRequest {
    Api(PreparationApiRequest),
    Cli(PreparationCliRequest),
}
/// Saved limits for the already registered CLI worker. Command/prompt are reread
/// only behind its anonymous helper gate; these values grant no new authority.
pub struct PreparationCliRequest {
    pub response_max_bytes: Option<usize>,
    pub event_max_bytes: Option<usize>,
    pub timeout_seconds: u64,
    pub observation_ms: u64,
}
pub(super) enum Selected {
    Api(crate::provider_connection_catalogue::ConnectionState),
    Cli {
        provider: Provider,
        route: Option<ModelRoute>,
        environment: Vec<String>,
    },
}
impl Selected {
    /// Return the requested persisted route, never authenticated vendor identity.
    pub(super) fn route(&self, digest: &str) -> Option<ModelRoute> {
        match self {
            Self::Api(p) => Some(ModelRoute {
                model: p.model.clone(),
                policy_hash: digest.into(),
                reason: "configured-api-fixed-model".into(),
                ..Default::default()
            }),
            Self::Cli { route, .. } => route.clone(),
        }
    }
}
/// Existing preparation adapter contract: harness/custom/probed adapters remain
/// unsupported. This filter grants neither account access nor effective isolation.
pub(super) fn eligible(p: &Provider) -> bool {
    p.api_connection_id.is_empty()
        && !p.preflight_required
        && p.preflight_args.as_ref().is_none_or(Vec::is_empty)
        && matches!(
            Path::new(&p.command).file_name().and_then(|s| s.to_str()),
            Some("claude" | "codex")
        )
}
impl RootStore {
    /// Observe configured provider, route, executable bytes and allowed environment.
    /// The combined digest is freshness only. No contact, execution or model probe;
    /// CLI needs the saved unverified-context grant and cannot bypass preflight.
    pub(super) fn preparation_selected_provider(
        &self,
        name: &str,
        settings: &EngineSettingsValues,
    ) -> Result<(Selected, String), E> {
        self.preparation_selected_provider_level(name, settings, "")
    }
    /// Select the requested persisted CLI level with unchanged routing rules,
    /// announcements, environment/executable/source checks and execution grant.
    /// Empty/auto normalize to legacy empty; API stays fixed-model. No fallback,
    /// child, model contact, financial mutation or new permission occurs.
    pub(super) fn preparation_selected_provider_level(
        &self,
        name: &str,
        settings: &EngineSettingsValues,
        level: &str,
    ) -> Result<(Selected, String), E> {
        let level = requested_level(level)?;
        if name.starts_with("api-") {
            if !level.is_empty() {
                return Err(E::Refused("preparation-send-invalid"));
            }
            let (p, d) = self.preparation_api_provider(name, settings)?;
            return Ok((Selected::Api(p), d));
        }
        let policy = settings.agent_launch_policy().map_err(E::Settings)?;
        if !policy.allow_unverified {
            return Err(E::Refused("agent-provider-verified-context-required"));
        }
        let raw = self
            .directory
            .read_capped("providers.json", policy.provider_bytes)
            .map_err(E::Storage)?;
        let api = match self
            .directory
            .read_capped("ai-connections.json", policy.provider_bytes)
        {
            Ok(raw) => Some(raw),
            Err(error) if super::super::absent(&error) => None,
            Err(error) => return Err(E::Storage(error)),
        };
        let catalogue =
            crate::decode_providers(&raw).map_err(|e| cause("preparation-provider-invalid", e))?;
        if catalogue.schema_version != 1 {
            return Err(E::Refused("preparation-provider-schema-invalid"));
        }
        crate::provider_connection_catalogue::guard(api.as_deref(), &catalogue, "")
            .map_err(|e| E::Launch(Box::new(e)))?;
        let original = catalogue
            .providers
            .as_ref()
            .and_then(|p| p.get(name))
            .ok_or(E::Refused("preparation-provider-not-configured"))?;
        if !eligible(original) {
            return Err(E::Refused("preparation-provider-adapter-unported"));
        }
        let assistant = crate::prepare_assistant_provider(original)
            .map_err(|e| cause("preparation-cli-adapter", e))?;
        let requested = crate::Launch {
            provider: name.into(),
            level: level.into(),
            ..Default::default()
        };
        let routed = crate::provider_model_route::resolve_configuration_metadata_for_purpose(
            &assistant,
            &requested,
            settings,
            &policy,
            "preparation",
        )
        .map_err(|e| E::Launch(Box::new(e)))?;
        let provider = routed.provider().clone();
        let executable = crate::agent_launch_preflight::executable(Path::new(&provider.command))
            .map_err(|e| E::Launch(Box::new(e)))?;
        let mut environment = Vec::new();
        let mut seen = BTreeSet::new();
        let mut observed = Vec::new();
        for name in policy
            .environment
            .iter()
            .chain(provider.env_allow.as_deref().unwrap_or_default())
        {
            if !crate::agent_launch_policy::environment_name(name) {
                return Err(E::Refused("preparation-cli-environment-invalid"));
            }
            if seen.insert(name.clone()) {
                use std::os::unix::ffi::OsStrExt;
                environment.push(name.clone());
                observed.push((name, std::env::var_os(name).map(|v| hash(v.as_bytes()))));
            }
        }
        let effective = crate::encode_model(&(provider.clone(), routed.route(), routed.scope()))
            .map_err(|e| cause("preparation-cli-provider-encode", e))?;
        let observed = crate::encode_model(&observed)
            .map_err(|e| cause("preparation-cli-environment-encode", e))?;
        let api_digest = crate::encode_model(&api.as_deref().map(hash))
            .map_err(|e| cause("preparation-cli-source-encode", e))?;
        let digest = hash(
            &[
                hash(&raw).as_bytes(),
                b"\0",
                &api_digest,
                b"\0",
                executable.as_bytes(),
                b"\0",
                &effective,
                b"\0",
                &observed,
            ]
            .concat(),
        );
        Ok((
            Selected::Cli {
                provider,
                route: routed.route().cloned(),
                environment,
            },
            digest,
        ))
    }
}

/// Project only expected per-mode routing refusals. Stable machine reason codes
/// from typed settings selection are protocol, not rendered error text. Other
/// settings/IO/codec/cleanup failures propagate rather than successful emptiness.
fn mode_refusal(error: &E) -> Option<&'static str> {
    match error {
        E::Refused(code) => Some(*code),
        E::Launch(error) => match error.as_ref() {
            crate::AgentLaunchError::Refused(code) => Some(*code),
            crate::AgentLaunchError::Cause { code, cause }
                if matches!(
                    cause.downcast_ref::<crate::EngineSettingsError>(),
                    Some(crate::EngineSettingsError::Refused(
                        "settings-model-automatic-level-denied"
                            | "settings-model-restricted-level-denied"
                    ))
                ) =>
            {
                Some(code)
            }
            _ => None,
        },
        _ => None,
    }
}
impl RootStore {
    /// Observe automatic and all v1 policy modes without executing a provider.
    /// Each fresh digest/model is derived from the same selected route; unavailable
    /// auto never selects another mode. Settings supply every restriction; mode
    /// names are the existing policy-v1 vocabulary, not an operator ceiling.
    /// Read errors retain causes. This creates no admission, reservation or retry.
    pub(super) fn preparation_cli_capability(
        &self,
        name: &str,
        settings: &crate::EngineSettingsDocument,
    ) -> Result<
        (
            Option<PreparationApiCapability>,
            Option<PreparationUnavailableProvider>,
        ),
        E,
    > {
        let settings_digest = &settings
            .history
            .last()
            .ok_or(E::Refused("preparation-settings-history-missing"))?
            .digest;
        let mut levels = Vec::new();
        for (request, label) in [
            ("", "auto"),
            ("simple", "simple"),
            ("standard", "standard"),
            ("exigeant", "exigeant"),
        ] {
            let selection = if request.is_empty() {
                self.preparation_selected_provider(name, &settings.values)
            } else {
                self.preparation_selected_provider_level(name, &settings.values, request)
            };
            match selection {
                Ok((selected, source)) => {
                    let digest = hash(format!("{}\0{}", source, settings_digest).as_bytes());
                    let route = selected
                        .route(&digest)
                        .ok_or(E::Refused("preparation-cli-model-route-required"))?;
                    levels.push(PreparationLevelCapability {
                        level: label.into(),
                        available: true,
                        model: route.model,
                        policy_hash: route.policy_hash,
                        digest,
                        reason: String::new(),
                    });
                }
                Err(error) => {
                    let Some(code) = mode_refusal(&error) else {
                        return Err(error);
                    };
                    levels.push(PreparationLevelCapability {
                        level: label.into(),
                        available: false,
                        model: String::new(),
                        policy_hash: String::new(),
                        digest: String::new(),
                        reason: code.into(),
                    });
                }
            }
        }
        // The automatic observation is first by protocol, not chosen by success.
        let auto = levels
            .first()
            .ok_or(E::Refused("preparation-cli-capability-empty"))?;
        if !levels.iter().any(|l| l.available) {
            return Ok((
                None,
                Some(PreparationUnavailableProvider {
                    name: name.into(),
                    reason: auto.reason.clone(),
                }),
            ));
        }
        let capability = PreparationApiCapability {
            name: name.into(),
            model: auto.model.clone(),
            digest: auto.digest.clone(),
            levels: Some(levels),
        };
        Ok((Some(capability), None))
    }
}

/// Streaming sink preserves parser causes for the owned process controller.
struct Output(crate::PreparationCliOutput);
impl Write for Output {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.push(b).map_err(io::Error::other)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
/// Private pre-exec failure received on the engine-only CLOEXEC channel, never
/// on provider stdout/stderr. Preserve the redacted frame and typed OS cause.
struct HelperFailure {
    frame: crate::agent_execution_gate::GateFailure,
    io: Option<io::Error>,
}
impl std::fmt::Display for HelperFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "preparation-cli-helper: {}", self.frame.code)
    }
}
impl std::fmt::Debug for HelperFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for HelperFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.io
            .as_ref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}
/// Promote only fixed workspace and authorization codes from the already validated
/// private helper frame. Other failures keep the existing generic code. The
/// typed frame and OS cause remain chained for diagnosis in all cases.
fn helper_failure(frame: crate::agent_execution_gate::GateFailure) -> E {
    let code = match frame.code.as_str() {
        "agent-execution-workspace-witness-required" => {
            "agent-execution-workspace-witness-required"
        }
        "preparation-cli-workspace-witness-invalid" => "preparation-cli-workspace-witness-invalid",
        "preparation-cli-workspace-identity-changed" => "preparation-cli-workspace-identity-changed",
        "blp-cli-destination-unverified" => "blp-cli-destination-unverified",
        "blp-access-denied" => "blp-access-denied",
        "blp-admission-recovery-required" => "blp-admission-recovery-required",
        "preparation-original-intent-required" => "preparation-original-intent-required",
        "blp-preparation-provenance-required" => "blp-preparation-provenance-required",
        _ => "preparation-cli-helper",
    };
    let io = frame.io_errno.map(io::Error::from_raw_os_error);
    cause(code, HelperFailure { frame, io })
}

/// First byte is the internal workspace observation format version. Two big
/// endian u64 fields carry the device and inode of the retained directory.
const WORKSPACE_WITNESS_VERSION: u8 = 1;
const WORKSPACE_WITNESS_SIZE: usize = 1 + 8 + 8;

/// Encode an engine-owned observation for the helper's private channel.
/// The bytes carry no permission and do not replace the registration check.
fn workspace_witness(identity: (u64, u64)) -> [u8; WORKSPACE_WITNESS_SIZE] {
    let mut bytes = [0; WORKSPACE_WITNESS_SIZE];
    bytes[0] = WORKSPACE_WITNESS_VERSION;
    bytes[1..9].copy_from_slice(&identity.0.to_be_bytes());
    bytes[9..].copy_from_slice(&identity.1.to_be_bytes());
    bytes
}

/// Decode the fixed workspace observation and require the expected boundary.
/// EOF before the first byte reports missing attribution. Nonempty short input,
/// an unknown version or trailing bytes refuse as malformed before preparation.
/// OS read failures keep their cause and no workspace is inferred from incomplete data.
fn read_workspace_witness(mut source: impl Read) -> Result<(u64, u64), E> {
    let mut bytes = [0; WORKSPACE_WITNESS_SIZE];
    match source.read_exact(&mut bytes[..1]) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            return Err(E::Refused("agent-execution-workspace-witness-required"));
        }
        Err(error) => return Err(cause("preparation-cli-workspace-witness-read", error)),
    }
    source.read_exact(&mut bytes[1..]).map_err(|error| {
        let code = if error.kind() == io::ErrorKind::UnexpectedEof {
            "preparation-cli-workspace-witness-invalid"
        } else {
            "preparation-cli-workspace-witness-read"
        };
        cause(code, error)
    })?;
    let mut excess = [0; 1];
    if bytes[0] != WORKSPACE_WITNESS_VERSION
        || source.read(&mut excess).map_err(|error| {
            cause("preparation-cli-workspace-witness-read", error)
        })? != 0
    {
        return Err(E::Refused("preparation-cli-workspace-witness-invalid"));
    }
    let (_, values) = bytes.split_at(1);
    let (device, inode) = values.split_at(8);
    let invalid = |_| E::Refused("preparation-cli-workspace-witness-invalid");
    Ok((
        u64::from_be_bytes(device.try_into().map_err(invalid)?),
        u64::from_be_bytes(inode.try_into().map_err(invalid)?),
    ))
}

/// Retain the checked private directory through subprocess cleanup. Identity
/// or ownership failure keeps its source and any independent descriptor close error.
fn retain_workspace(workspace: &Path) -> Result<(crate::local_storage::LocalDirectory, (u64, u64)), E> {
    let directory = crate::local_storage::LocalDirectory::open(workspace).map_err(E::Storage)?;
    match directory.identity() {
        Ok(identity) => Ok((directory, identity)),
        Err(error) => finished(Err(E::Storage(error)), directory.close().map_err(E::Storage)),
    }
}

/// Remove only a workspace that still names the retained directory. This check
/// bounds cleanup in the engine-owned private tree. It does not guard concurrent
/// pathname changes by arbitrary processes sharing the engine UID.
fn remove_attributed_workspace(workspace: &Path, expected: (u64, u64)) -> Result<(), E> {
    use std::os::unix::fs::MetadataExt;
    let observed = std::fs::symlink_metadata(workspace)
        .map_err(|error| cause("preparation-cli-workspace-cleanup-observation", error))?;
    if !observed.is_dir() || (observed.dev(), observed.ino()) != expected {
        return Err(E::Refused("preparation-cli-workspace-cleanup-instance-changed"));
    }
    std::fs::remove_dir_all(workspace)
        .map_err(|error| cause("preparation-cli-workspace-remove", error))
}

struct Control<'a> {
    root: &'a RootStore,
    id: &'a str,
    gate: Option<std::os::unix::net::UnixStream>,
    token: &'a str,
    workspace_identity: (u64, u64),
    next: Instant,
    period: Duration,
}
impl crate::validation_run::OwnedProcessControl for Control<'_> {
    /// Check the registered parent immediately before releasing the private gate.
    fn started(&mut self, _pid: u32) -> io::Result<()> {
        if !self
            .root
            .preparation_worker_continue(self.id)
            .map_err(io::Error::other)?
        {
            return Err(io::Error::other("preparation-call-interrupted"));
        }
        let gate = self
            .gate
            .as_mut()
            .ok_or_else(|| io::Error::other("preparation-cli-gate-missing"))?;
        gate.write_all(self.token.as_bytes())?;
        gate.write_all(&workspace_witness(self.workspace_identity))?;
        gate.shutdown(std::net::Shutdown::Write)?;
        Ok(())
    }

    fn next_wake(&self) -> Option<Instant> {
        Some(self.next)
    }
    /// Cancellation/current-source errors enter the shared owned cleanup path.
    fn observe(&mut self) -> io::Result<Option<rustix::process::Signal>> {
        if Instant::now() >= self.next {
            if !self
                .root
                .preparation_worker_continue(self.id)
                .map_err(io::Error::other)?
            {
                return Err(io::Error::other("preparation-call-interrupted"));
            }
            self.next = Instant::now()
                .checked_add(self.period)
                .ok_or_else(|| io::Error::other("preparation-call-observation-representation"))?;
        }
        Ok(None)
    }
}
/// Resolve the engine-owned private CLI workspace path inside the canonical
/// Root, never under `.swarm` or the system temporary directory. The directory
/// layout keeps the workspace outside both Biba overlap guards:
/// `root.starts_with(workspace)` is false (workspace is deeper), and
/// `root/.swarm.starts_with(workspace)` is false (sibling subtree). The name is
/// random; no existing entry is ever inspected or reused by this constructor.
fn workspace_path(root: &Path, name: String) -> PathBuf {
    root.join("preparation-cli").join(name)
}
impl RootStore {
    /// Run only an already claimed turn behind a second private helper gate.
    /// Reuses pidfd/owned-group cleanup: leader remains unreaped until group kill.
    /// Saved timeout/observation/output limits are rederived from the native turn;
    /// request values are not authority. No retry/refund or Work task dispatch.
    /// Stream/controller/close/wait failures retain their original typed causes.
    /// A current quarantine reservation covers this whole controlled operation;
    /// enabling quarantine waits for it, and no classified-send right is inferred.
    /// Revalidate the sender before workspace creation. Classified requests
    /// and protected history refuse until a CLI recipient can be attributed.
    pub fn preparation_worker_run_cli(
        &self,
        id: &str,
        token: &str,
    ) -> Result<(String, Option<crate::Usage>), E> {
        self.with_preparation_egress(|| self.preparation_worker_run_cli_unquarantined(id, token))
    }
    /// Run the registered CLI provider under the caller's held quarantine
    /// reservation. Existing process, stdin, stop and cleanup checks apply;
    /// no unconfined fallback, label or inherited BLP authority is introduced.
    fn preparation_worker_run_cli_unquarantined(
        &self,
        id: &str,
        token: &str,
    ) -> Result<(String, Option<crate::Usage>), E> {
        if !self.preparation_worker_continue(id)? {
            return Err(E::Refused("preparation-call-interrupted"));
        }
        let (t, n) = super::super::material_path::with_material_read(self, || {
            registered_turn(self, id, token)
        })?;
        let policy = n.policy.clone();
        let custody = TurnCustody::from_record(t, n);
        super::super::preparation_transport::cli_gate(self, &custody)?;
        drop(custody);
        let now = Instant::now();
        let deadline = if policy.timeout == 0 {
            None
        } else {
            Some(
                now.checked_add(Duration::from_secs(policy.timeout))
                    .ok_or(E::Refused("preparation-call-deadline-representation"))?,
            )
        };
        use std::os::unix::fs::DirBuilderExt;
        let name = crate::generate_identifier("swarm-preparation-cli-").map_err(E::Runtime)?;
        let workspace = workspace_path(&self.root, name);
        let root_text = self
            .root
            .to_str()
            .ok_or(E::Refused("preparation-cli-root-utf8"))?;
        let workspace_text = workspace
            .to_str()
            .ok_or(E::Refused("preparation-cli-workspace-utf8"))?;
        let (parent, child) = std::os::unix::net::UnixStream::pair()
            .map_err(|e| cause("preparation-cli-gate-create", e))?;
        // Parent and child are both 0700 engine-owned directories inside the Root
        // (never under .swarm). The child is removed on known cleanup; a retained
        // failure keeps its witness across reboots, per the /tmp interdiction.
        let created = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&workspace);
        if let Err(error) = created {
            return finished(
                finished(
                    Err(cause("preparation-cli-workspace-create", error)),
                    nix::unistd::close(parent).map_err(|e| cause("preparation-cli-gate-close", e)),
                ),
                nix::unistd::close(child).map_err(|e| cause("preparation-cli-gate-close", e)),
            );
        }
        let (workspace_binding, workspace_identity) = match retain_workspace(&workspace) {
            Ok(binding) => binding,
            Err(error) => {
                return finished(
                    finished(
                        Err(error),
                        nix::unistd::close(parent).map_err(|e| cause("preparation-cli-gate-close", e)),
                    ),
                    nix::unistd::close(child).map_err(|e| cause("preparation-cli-gate-close", e)),
                );
            }
        };
        let mut command = Command::new("/proc/self/exe");
        command.args(["--root", root_text, "_prepare_cli_exec", id, workspace_text]);
        let mut control = Control {
            root: self,
            id,
            gate: Some(parent),
            token,
            workspace_identity,
            next: now,
            period: Duration::from_millis(policy.observation),
        };
        let mut output = Output(crate::PreparationCliOutput::new(
            policy.response,
            policy.event,
        ));
        let mut stderr = io::sink();
        let run = crate::validation_run::run_controlled_command(
            command,
            std::os::fd::OwnedFd::from(child).into(),
            deadline,
            &mut output,
            Some(&mut stderr),
            Some(&mut control),
        );
        let helper = if let Some(mut gate) = control.gate.take() {
            use std::io::Read;
            let mut bytes = Vec::new();
            let read = gate
                .read_to_end(&mut bytes)
                .map_err(|e| cause("preparation-cli-helper-read", e));
            let closed =
                nix::unistd::close(gate).map_err(|e| cause("preparation-cli-gate-close", e));
            finished(read, closed).and_then(|_| {
                if bytes.is_empty() {
                    return Ok(());
                }
                let frame: crate::agent_execution_gate::GateFailure =
                    serde_json::from_slice(&bytes)
                        .map_err(|e| cause("preparation-cli-helper-frame", e))?;
                if frame.schema_version != 1 || frame.kind != "pre_exec_failure" {
                    return Err(E::Refused("preparation-cli-helper-frame-invalid"));
                }
                Err(helper_failure(frame))
            })
        } else {
            Err(E::Refused("preparation-cli-gate-missing"))
        };
        // Preserve an unresolved owned process and its workspace on cleanup error;
        // remove after known cleanup; unknown ownership/reap keeps the directory.
        // A removed last child leaves the empty private parent in place.
        let cleaned = if run.is_ok()
            || run.as_ref().is_err_and(|e| {
                e.unresolved_process_id().is_none() && e.ownership_lost_process_id().is_none()
            }) {
            remove_attributed_workspace(&workspace, workspace_identity)
        } else {
            Ok(())
        };
        let run = finished(
            finished(
                finished(run.map_err(|e| cause("preparation-cli-process", e)), helper),
                cleaned,
            ),
            workspace_binding.close().map_err(E::Storage),
        )?;
        if run.timed_out {
            return Err(E::Refused("preparation-call-timeout"));
        }
        if !run.usage.status.success() {
            return Err(E::Refused("preparation-cli-exit-failed"));
        }
        if !self.preparation_worker_continue(id)? {
            return Err(E::Refused("preparation-call-interrupted"));
        }
        output
            .0
            .finish()
            .map_err(|e| cause("preparation-cli-output", e))
    }
    /// Consume a private gate in the helper whose actual parent is the registered
    /// worker. Recheck Root/settings/provider bytes immediately before direct exec.
    /// Sender and provenance checks precede stdin preparation. Protected CLI
    /// data refuses without a bound recipient. Provider stdin is sealed, argv/environment explicit; cwd is an owned private
    /// temporary directory. This proves requested flags, not effective confinement.
    /// Successful exec never returns; caller must exit on error. No raw PID adoption.
    fn preparation_cli_prepare(
        &self,
        id: &str,
        token: &str,
        workspace: &Path,
        expected_workspace: (u64, u64),
    ) -> Result<crate::native_provider_exec::PreparedExec, E> {
        crate::supervisor_identity::arm_parent_death_signal()
            .map_err(|e| cause("preparation-cli-parent-death", e))?;
        let parent = u32::try_from(nix::unistd::getppid().as_raw())
            .map_err(|e| cause("preparation-cli-parent", e))?;
        let observed =
            crate::observe_linux_process(parent).map_err(|e| cause("preparation-cli-parent", e))?;
        let identity = crate::SupervisorIdentity::current()
            .map_err(|e| cause("preparation-cli-identity", e))?;
        let (t, n) = turn(&self.db, id)?;
        if t.status != "running"
            || t.supervisor_pid != i64::from(parent)
            || t.supervisor_stamp != observed.process_stamp()
            || t.host != identity.host()
            || token != hash(n.nonce.as_bytes())
        {
            return Err(E::Refused("preparation-worker-registration-mismatch"));
        }
        let settings = self.read_settings()?;
        self.preparation_call_current(&t, &n, &settings)?;
        let p = stored(&self.db, &t.preparation_id)?;
        if p.revision != t.revision || p.method_hash != t.method_hash {
            return Err(E::Refused("preparation-call-stale"));
        }
        let (selected, digest) = self.preparation_selected_provider_level(
            &t.provider,
            &settings.values,
            &n.request_level,
        )?;
        if digest != n.provider_source {
            return Err(E::Refused("preparation-provider-source-changed"));
        }
        let Selected::Cli {
            provider,
            environment,
            ..
        } = selected
        else {
            return Err(E::Refused("preparation-cli-adapter-required"));
        };
        use std::os::unix::fs::MetadataExt;
        let observed = std::fs::symlink_metadata(workspace)
            .map_err(|e| cause("preparation-cli-workspace-observation", e))?;
        if !observed.is_dir() || observed.uid() != rustix::process::geteuid().as_raw()
            || observed.mode() & 0o077 != 0 {
            return Err(E::Refused("preparation-cli-workspace-not-private"));
        }
        if (observed.dev(), observed.ino()) != expected_workspace {
            return Err(E::Refused("preparation-cli-workspace-identity-changed"));
        }
        let internet_denied = self.provider_internet_denied_snapshot()?;
        // Bind the last check to the verified parent's exact row, not to
        // the helper PID. No prompt bytes enter PreparedExec on refusal.
        let custody = TurnCustody::from_record(t, n);
        super::super::preparation_transport::cli_gate(self, &custody)?;
        let t = &custody.turn;
        let prepared = crate::native_provider_exec::PreparedExec::prepare(
            &provider,
            &environment,
            workspace,
            t.prompt.as_bytes(),
        )?
        .with_workspace_identity(expected_workspace)
        // Frozen engine-read operator policy: this helper's own store snapshot
        // decides the additive kernel refusal the exec point will pose.
        .with_internet_denied(internet_denied);
        // One final freshness observation; pathname executable replacement remains
        // the same unverified-host limitation as the existing native exec transport.
        let result = self
            .preparation_selected_provider_level(&t.provider, &settings.values, &custody.request_level)
            .and_then(|(_, d)| {
                if d == digest {
                    Ok(())
                } else {
                    Err(E::Refused("preparation-provider-source-changed"))
                }
            });
        if let Err(e) = result {
            return finished(Err(e), prepared.close());
        }
        Ok(prepared)
    }
}

/// Consume the owned helper's private gate and close Root before direct provider
/// exec. Parent/kernel/token/source checks remain internal; argv carries no prompt.
/// Returns only on refusal/setup/close/exec failure, retaining all cleanup causes.
/// The owned channel supplies the registration material and workspace observation
/// without buffered reads splitting the frame. The workspace is still checked
/// against the actual directory and the shared I0 Linux boundary.
/// Unsafe workspace/backend failure refuses before provider exec, without fallback.
pub fn execute_preparation_cli_gate(
    root: &Path,
    id: &str,
    workspace: &Path,
) -> Result<std::convert::Infallible, E> {
    let fd = match rustix::io::fcntl_dupfd_cloexec(std::io::stdin(), 3) {
        Ok(fd) => fd,
        Err(error) => {
            return finished(
                Err(cause("preparation-cli-helper-channel", error)),
                nix::unistd::close(0).map_err(|e| cause("preparation-cli-gate-close", e)),
            )
        }
    };
    let input_closed = nix::unistd::close(0).map_err(|e| cause("preparation-cli-gate-close", e));
    let mut channel = std::os::unix::net::UnixStream::from(fd);
    let result = (|| {
        input_closed?;
        channel
            .peer_addr()
            .map_err(|e| cause("preparation-cli-helper-channel-kind", e))?;
        let mut token = [0; 64];
        channel
            .read_exact(&mut token)
            .map_err(|error| cause("preparation-cli-gate-read", error))?;
        let token = std::str::from_utf8(&token)
            .map_err(|error| cause("preparation-cli-gate-invalid", error))?;
        let expected = read_workspace_witness(&mut channel)?;
        let store = RootStore::open(root, false)?;
        let prepared = store.preparation_cli_prepare(id, token, workspace, expected);
        match (prepared, store.close()) {
            // Shared exec requires the I0 boundary; failure never falls back to raw exec.
            (Ok(prepared), Ok(())) => prepared.execute(root),
            (Err(primary), closed) => finished(Err(primary), closed),
            (Ok(prepared), Err(primary)) => finished(Err(primary), prepared.close()),
        }
    })();
    match result {
        Ok(never) => match never {},
        Err(primary) => {
            let frame = crate::agent_execution_gate::diagnostic(&primary);
            let sent = serde_json::to_vec(&frame)
                .map_err(|e| cause("preparation-cli-helper-frame", e))
                .and_then(|raw| {
                    channel
                        .write_all(&raw)
                        .map_err(|e| cause("preparation-cli-helper-frame-write", e))
                });
            let closed = nix::unistd::close(channel)
                .map_err(|e| cause("preparation-cli-helper-channel-close", e));
            finished(finished(Err(primary), sent), closed)
        }
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;
    /// The parent projects only recognized workspace and authorization codes from its typed
    /// helper diagnostics, while preserving the original cause of other failures.
    #[test]
    fn preparation_cli_parent_projects_workspace_helper_diagnostic() {
        for (helper_code, public_code) in [
            (
                "agent-execution-workspace-witness-required",
                "agent-execution-workspace-witness-required",
            ),
            ("preparation-cli-workspace-witness-invalid", "preparation-cli-workspace-witness-invalid"),
            ("preparation-cli-workspace-identity-changed", "preparation-cli-workspace-identity-changed"),
            ("blp-cli-destination-unverified", "blp-cli-destination-unverified"),
            ("blp-access-denied", "blp-access-denied"),
            ("blp-admission-recovery-required", "blp-admission-recovery-required"),
            ("preparation-original-intent-required", "preparation-original-intent-required"),
            ("blp-preparation-provenance-required", "blp-preparation-provenance-required"),
            ("preparation-cli-exit-failed", "preparation-cli-helper"),
        ] {
            let frame = crate::agent_execution_gate::diagnostic(&E::Refused(helper_code));
            let error = helper_failure(frame);
            assert_eq!(error.code(), public_code);
            assert!(std::error::Error::source(&error).is_some());
        }
    }

    /// Keep a normal workspace descriptor through cleanup and refuse removal
    /// when the supplied observation belongs to another owned directory.
    #[test]
    fn preparation_cli_cleanup_respects_retained_workspace_identity() {
        use std::os::unix::fs::DirBuilderExt;

        let fixture = tempfile::tempdir().unwrap();
        let workspace = fixture.path().join("workspace");
        let other = fixture.path().join("other");
        for path in [&workspace, &other] {
            std::fs::DirBuilder::new().mode(0o700).create(path).unwrap();
        }
        let (retained, expected) = retain_workspace(&workspace).unwrap();
        let (other_retained, distinct) = retain_workspace(&other).unwrap();
        assert_ne!(expected, distinct);
        let refused = remove_attributed_workspace(&workspace, distinct).unwrap_err();
        assert_eq!(refused.code(), "preparation-cli-workspace-cleanup-instance-changed");
        assert!(workspace.is_dir());
        remove_attributed_workspace(&workspace, expected).unwrap();
        assert!(!workspace.exists());
        assert!(other.is_dir());
        retained.close().unwrap();
        other_retained.close().unwrap();
    }

    /// The actual witness codec round-trips the engine observation and retains
    /// a distinct typed refusal when the format is incomplete or unsupported.
    #[test]
    fn preparation_cli_workspace_witness_codec_refuses_invalid_format() {
        let identity = (17, u64::MAX - 1);
        let bytes = workspace_witness(identity);
        assert_eq!(read_workspace_witness(&bytes[..]).unwrap(), identity);
        let missing = read_workspace_witness(&[][..]).unwrap_err();
        assert_eq!(missing.code(), "agent-execution-workspace-witness-required");
        assert!(std::error::Error::source(&missing).is_none());
        for len in 1..bytes.len() {
            let truncated = read_workspace_witness(&bytes[..len]).unwrap_err();
            assert_eq!(truncated.code(), "preparation-cli-workspace-witness-invalid");
        }

        let mut wrong_version = bytes;
        wrong_version[0] = WORKSPACE_WITNESS_VERSION + 1;
        let mut excess = bytes.to_vec();
        excess.push(0);
        for invalid in [&wrong_version[..], &excess[..]] {
            let error = read_workspace_witness(invalid).unwrap_err();
            assert_eq!(error.code(), "preparation-cli-workspace-witness-invalid");
        }
    }

    /// Channel that delivers `prefix`, then fails with a raw OS error instead
    /// of reporting end of file.
    struct BrokenChannel<'a> {
        prefix: &'a [u8],
        errno: i32,
    }
    impl Read for BrokenChannel<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.prefix.is_empty() || buffer.is_empty() {
                return Err(io::Error::from_raw_os_error(self.errno));
            }
            let count = self.prefix.len().min(buffer.len());
            buffer[..count].copy_from_slice(&self.prefix[..count]);
            self.prefix = &self.prefix[count..];
            Ok(count)
        }
    }

    /// Lot 54. A channel that breaks is never reported as a missing
    /// attribution. Whether the read fails before the first byte, inside the
    /// frame or after a complete frame, the refusal is the read code with the
    /// original OS error as source, no workspace identity is returned, and
    /// the helper frame and its parent projection keep the errno. A source
    /// that ends without a byte stays the distinct missing-attribution
    /// refusal, with no OS cause.
    ///
    /// Scope: the codec and the diagnostic projection, on an in-memory
    /// reader. The helper subprocess and its real channel are not exercised.
    #[test]
    fn preparation_cli_workspace_witness_keeps_channel_failure_distinct_from_absence() {
        let errno = nix::errno::Errno::EIO as i32;
        let frame = workspace_witness((17, 23));
        for delivered in 0..=frame.len() {
            let error = read_workspace_witness(BrokenChannel {
                prefix: &frame[..delivered],
                errno,
            })
            .unwrap_err();
            assert_eq!(error.code(), "preparation-cli-workspace-witness-read", "after {delivered} bytes");
            // The typed wrapper sits between the refusal and the OS error:
            // follow the source chain down to it.
            let mut source = std::error::Error::source(&error);
            let mut found = None;
            while let Some(link) = source {
                found = found.or(link.downcast_ref::<io::Error>());
                source = link.source();
            }
            let found = found.unwrap_or_else(|| panic!("channel cause lost after {delivered} bytes"));
            assert_eq!(found.raw_os_error(), Some(errno));
            let helper = crate::agent_execution_gate::diagnostic(&error);
            assert_eq!(helper.code, "preparation-cli-workspace-witness-read");
            assert_eq!(helper.io_errno, Some(errno));
            let projected = helper_failure(helper);
            assert_eq!(projected.code(), "preparation-cli-helper");
            assert_eq!(
                crate::agent_execution_gate::diagnostic(&projected).io_errno,
                Some(errno),
                "parent projection lost the channel errno after {delivered} bytes"
            );
        }
        let absent = read_workspace_witness(&[][..]).unwrap_err();
        assert_eq!(absent.code(), "agent-execution-workspace-witness-required");
        assert!(std::error::Error::source(&absent).is_none());
        assert_eq!(crate::agent_execution_gate::diagnostic(&absent).io_errno, None);
    }

    #[test]
    fn workspace_path_stays_inside_root_outside_private_scope_and_tmp() {
        // Operator interdiction + Biba overlap guards: the CLI preparation
        // workspace must resolve inside the canonical Root, outside `.swarm`
        // (sibling subtree) and never under the system temporary directory.
        // Pure path composition; no allocation, root or process is touched.
        let root = Path::new("/owned/project-root");
        let workspace = workspace_path(
            root,
            "swarm-preparation-cli-0123456789abcdef01234567".to_string(),
        );
        assert!(workspace.starts_with(root));
        assert!(!workspace.starts_with(&root.join(".swarm")));
        assert!(!root.join(".swarm").starts_with(&workspace));
        assert!(!workspace.starts_with(std::env::temp_dir()));
        assert!(!std::env::temp_dir().starts_with(&workspace));
        assert_eq!(
            workspace,
            Path::new("/owned/project-root/preparation-cli/swarm-preparation-cli-0123456789abcdef01234567")
        );
    }
    #[test]
    fn only_typed_selection_refusals_become_unavailable_modes() {
        let expected = E::Launch(Box::new(crate::AgentLaunchError::caused(
            "settings-model-automatic-level-denied",
            crate::EngineSettingsError::Refused("settings-model-automatic-level-denied"),
        )));
        assert_eq!(
            mode_refusal(&expected),
            Some("settings-model-automatic-level-denied")
        );
        let io = E::Launch(Box::new(crate::AgentLaunchError::caused(
            "settings-model-automatic-level-denied",
            std::io::Error::other("same wording is not a selection refusal"),
        )));
        assert!(mode_refusal(&io).is_none());
        let invalid = E::Launch(Box::new(crate::AgentLaunchError::caused(
            "settings-invalid",
            crate::EngineSettingsError::Refused("settings-invalid"),
        )));
        assert!(mode_refusal(&invalid).is_none());
    }
}
