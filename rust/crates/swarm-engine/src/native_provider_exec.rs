//! Shared helper-side exec transport. It supplies no identity or permission.
#![cfg(target_os = "linux")]
#[path = "native_provider_biba.rs"]
mod biba;
pub(crate) use biba::{deny_internet, output_workspace, OutputRole};
pub(crate) use biba::{prepare as prepare_boundary, prepare_readonly_inputs as prepare_boundary_inputs, enforce as enforce_boundary, close as close_boundary};
use crate::{root_store::finished as finish, AgentLaunchError, Provider, RootStoreError as E};
use std::{
    collections::BTreeSet,
    convert::Infallible,
    error::Error,
    ffi::CString,
    fs::File,
    io::{Seek, SeekFrom, Write},
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
};

/// Retain the existing worker transport diagnostic family without exposing
/// caller paths, arguments, prompt or environment values in rendered failures.
fn caused(code: &'static str, error: impl Error + Send + Sync + 'static) -> E {
    E::Launch(Box::new(AgentLaunchError::caused(code, error)))
}

/// Engine-created C-string vectors and immutable anonymous stdin. Construction
/// performs no exec and grants no capability. Only a separately verified private
/// gate may consume it, after Root closure and fresh identity/policy checks.
pub(crate) struct PreparedExec {
    input: File,
    path: CString,
    args: Vec<CString>,
    environment: Vec<CString>,
    workspace: PathBuf,
    workspace_identity: Option<(u64, u64)>,
    /// Frozen engine-side decision read under the launching gate's own store;
    /// never a caller-supplied flag. true poses a cumulative kernel refusal of
    /// Internet sockets at the shared exec point, after the Biba profile.
    internet_denied: bool,
}
impl PreparedExec {
    /// Wrap the frozen backend argv in this very Swarm executable, after all
    /// telemetry arguments have been added. Biba still applies before exec;
    /// the backend descendant inherits it and the ordinary stdio only. This
    /// transport selection grants no Root access or action authority. Explicit
    /// close preserves preparation causes; no PATH/shell fallback is introduced.
    pub(crate) fn with_native_proxy(mut self) -> Result<Self, E> {
        let result = (|| {
            let image = std::env::current_exe().map_err(|e|caused("native-proxy-image",e))?;
            let image = CString::new(image.as_os_str().as_bytes())
                .map_err(|e|caused("native-proxy-image",e))?;
            let mut args = vec![image.clone(), CString::new("_native_provider_proxy").expect("literal")];
            args.extend(self.args.iter().cloned());
            self.path = image; self.args = args; Ok(())
        })();
        match result { Ok(()) => Ok(self), Err(e) => finish(Err(e),self.close()) }
    }
    /// Encode exact CLI arguments, observe only the supplied validated environment
    /// names, and seal complete prompt bytes in a CLOEXEC memfd. Requires absolute
    /// image/workspace paths; duplicate/invalid environment names and embedded NUL
    /// refuse before allocating stdin. Missing allowed variables remain absent.
    /// This checks transport shape, not executable ownership, effective isolation,
    /// model capability, provider health, pricing or authorization. Callers must
    /// establish and freshly recheck those contracts separately. No policy cap,
    /// timeout, shell/PATH fallback or inferred default is introduced.
    /// Codec/kernel/write/seek/seal/close causes survive; failed preparation closes
    /// its owned descriptor. The legacy memfd label is a technical identifier.
    pub(crate) fn prepare(
        provider: &Provider,
        environment_names: &[String],
        workspace: &Path,
        prompt: &[u8],
    ) -> Result<Self, E> {
        use rustix::fs::{fcntl_add_seals, memfd_create, MemfdFlags, SealFlags};
        if !Path::new(&provider.command).is_absolute() || !workspace.is_absolute() {
            return Err(E::Refused("agent-execution-absolute-path-required"));
        }
        let cstring = |bytes: &[u8]| {
            CString::new(bytes).map_err(|e| caused("agent-execution-argument-invalid", e))
        };
        let path = cstring(provider.command.as_bytes())?;
        cstring(workspace.as_os_str().as_bytes())?;
        let mut args = vec![path.clone()];
        for arg in provider.args.as_deref().unwrap_or_default() {
            args.push(cstring(arg.as_bytes())?);
        }
        let mut names = BTreeSet::new();
        let mut environment = Vec::new();
        for name in environment_names {
            if !crate::agent_launch_policy::environment_name(name) || !names.insert(name) {
                return Err(E::Refused("agent-execution-environment-invalid"));
            }
            if let Some(value) = std::env::var_os(name) {
                let mut entry = name.as_bytes().to_vec();
                entry.push(b'=');
                entry.extend_from_slice(value.as_os_str().as_bytes());
                environment.push(cstring(&entry)?);
            }
        }
        let fd = memfd_create(
            "swarm-agent-input",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| caused("agent-execution-input-create", e))?;
        // A helper can intentionally close stdin before transport preparation.
        // Keep the owned memfd outside stdio so attach/close cannot close fd0.
        let fd = if fd.as_raw_fd() < 3 {
            let high = rustix::io::fcntl_dupfd_cloexec(&fd, 3)
                .map_err(|e| caused("agent-execution-input-relocate", e));
            finish(high, nix::unistd::close(fd)
                .map_err(|e| caused("agent-execution-input-close", e)))?
        } else { fd };
        let mut input = File::from(fd);
        let fill = (|| {
            input
                .write_all(prompt)
                .map_err(|e| caused("agent-execution-input-write", e))?;
            input
                .seek(SeekFrom::Start(0))
                .map_err(|e| caused("agent-execution-input-rewind", e))?;
            fcntl_add_seals(
                &input,
                SealFlags::SEAL | SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE,
            )
            .map_err(|e| caused("agent-execution-input-seal", e))?;
            Ok(())
        })();
        if let Err(error) = fill {
            return finish(
                Err(error),
                nix::unistd::close(input).map_err(|e| caused("agent-execution-input-close", e)),
            );
        }
        Ok(Self {
            input,
            path,
            args,
            environment,
            workspace: workspace.to_owned(),
            workspace_identity: None,
            internet_denied: false,
        })
    }

    /// Attach the private gate's current workspace observation, never a caller
    /// authority tuple. The consuming Linux profile compares its pinned inode
    /// before granting output access. Missing/mismatched observations refuse.
    pub(crate) fn with_workspace_identity(mut self, identity: (u64, u64)) -> Self {
        self.workspace_identity = Some(identity);
        self
    }

    /// Freeze the current operator network policy read by the launching gate
    /// under its own store reservations. The value is engine-observed, never
    /// accepted from JSON; consumers must call this before any exec transport
    /// use, mirroring `with_workspace_identity`. No kernel effect until exec.
    pub(crate) fn with_internet_denied(mut self, denied: bool) -> Self {
        self.internet_denied = denied;
        self
    }

    /// Set the reviewer's runtime temporary directory to its existing I0
    /// workspace. Only this fixed engine variable replaces an ambient value.
    /// The exec gate still rechecks the directory witness and poses the same
    /// boundary. No directory is created and no credential path is changed.
    pub(crate) fn with_workspace_tmpdir(mut self) -> Result<Self, E> {
        let mut value = b"TMPDIR=".to_vec();
        value.extend_from_slice(self.workspace.as_os_str().as_bytes());
        let entry = match CString::new(value) {
            Ok(entry) => entry,
            Err(error) => return finish(Err(caused("agent-execution-workspace-tmpdir", error)), self.close()),
        };
        self.environment.retain(|entry| !entry.as_bytes().starts_with(b"TMPDIR="));
        self.environment.push(entry);
        Ok(self)
    }

    /// Append engine-computed variables (LIVE-UX-03 telemetry exporter) after all
    /// gate/freshness checks. Names must be valid environment names and must not
    /// already be present: an inherited variable is never overridden
    /// (`agent-execution-environment-conflict`), and duplicates refuse. Values
    /// may hold a per-attempt secret; they are only kept for `execve`. On
    /// refusal the prepared stdin descriptor is closed and the cause returned.
    pub(crate) fn add_environment(mut self, entries: Vec<(String, String)>) -> Result<Self, E> {
        let check = (|| {
            for (name, value) in &entries {
                let prefix = format!("{name}=");
                if !crate::agent_launch_policy::environment_name(name)
                    || self.environment.iter().any(|e| e.as_bytes().starts_with(prefix.as_bytes()))
                {
                    return Err(E::Refused("agent-execution-environment-conflict"));
                }
                self.environment.push(
                    CString::new(format!("{name}={value}")).map_err(|e| caused("agent-execution-argument-invalid", e))?,
                );
            }
            Ok(())
        })();
        match check {
            Ok(()) => Ok(self),
            Err(error) => finish(Err(error), self.close()),
        }
    }

    /// Insert engine-computed arguments right after the program name (LIVE-UX-03
    /// Codex telemetry: global `-c otel.…` overrides, which Codex accepts before
    /// its subcommand), after all gate/freshness checks. They must hold no
    /// secret (argv is visible to other local processes); embedded NUL refuses
    /// (`agent-execution-argument-invalid`) and closes the prepared stdin.
    pub(crate) fn add_leading_arguments(mut self, entries: Vec<String>) -> Result<Self, E> {
        let encoded = entries
            .iter()
            .map(|a| CString::new(a.as_bytes()).map_err(|e| caused("agent-execution-argument-invalid", e)))
            .collect::<Result<Vec<_>, _>>();
        match encoded {
            Ok(encoded) => {
                self.args.splice(1..1, encoded);
                Ok(self)
            }
            Err(error) => finish(Err(error), self.close()),
        }
    }

    /// Explicitly close immutable stdin after a later gate/freshness refusal.
    /// No exec/release occurs; caller must retain any accompanying primary cause.
    pub(crate) fn close(self) -> Result<(), E> {
        nix::unistd::close(self.input).map_err(|e| caused("agent-execution-input-close", e))
    }

    /// Replace an already authorized private helper with the exact absolute image,
    /// argv and observed environment. Requires an independently checked committed
    /// gate, current identity/policy/source receipts and closed Root. This function
    /// cannot establish those preconditions itself and is never a public JSON API.
    /// Require the validated Root and an attributed isolated I0 workspace. Prepare
    /// and enforce the mandatory Linux boundary; no unconfined fallback exists.
    /// Changes cwd and fd0 only in the consuming helper, then calls execve directly
    /// without ENOEXEC shell fallback or PATH search. Successful exec never returns.
    /// All returning paths preserve setup/close/kernel failures; cwd/fd0 changes
    /// are not restored because the refusing helper must exit. It accepts no task.
    pub(crate) fn execute(self, root: &Path) -> Result<Infallible, E> {
        let Some(identity) = self.workspace_identity else {
            return finish(Err(E::Refused("agent-execution-workspace-witness-required")), self.close());
        };
        let sandbox = match biba::prepare(root, &self.workspace, identity) {
            Ok(sandbox) => sandbox,
            Err(error) => return finish(Err(error), self.close()),
        };
        let setup = rustix::stdio::dup2_stdin(&self.input)
            .map_err(|e| caused("agent-execution-input-attach", e));
        let attached = finish(
            setup,
            nix::unistd::close(self.input).map_err(|e| caused("agent-execution-input-close", e)),
        );
        if let Err(error) = attached {
            return finish(Err(error), biba::close(sandbox));
        }
        biba::enforce(sandbox)?;
        // Operator network policy rides the same additive, deny-only path:
        // posed after the profile, before execve; failure refuses without
        // fallback and the helper exits (its stdin and ruleset die with it).
        if self.internet_denied {
            biba::deny_internet().map_err(|error| caused("agent-execution-internet-deny", error))?;
        }
        nix::unistd::execve(&self.path, &self.args, &self.environment)
            .map_err(|e| caused("agent-provider-exec", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    use std::{fs, os::unix::fs::MetadataExt, process::Command};

    const SWL_HELPER: &str = "native_provider_exec::tests::swl_gw_exec_helper";
    const SWL_MODE: &str = "SWARM_SWL_GW_EXEC_MODE";
    const SWL_REFUSAL: &str = "agent-execution-workspace-witness-required";

    // Run identical exclusive creates in both modes. Only an open failure with
    // EACCES is a denial. Write, close, readback and child failures stay fatal.
    const SWL_PROVIDER: &str = r#"
import errno, os, sys

def create(path):
    try:
        stream = open(path, 'xb')
    except OSError as error:
        if error.errno != errno.EACCES:
            raise
        return error.errno
    with stream:
        stream.write(b'swl')
    with open(path, 'rb') as check:
        assert check.read() == b'swl'
    return 0

assert create(os.path.join(sys.argv[1], 'before')) == 0
assert os.path.samefile('.', sys.argv[1])
provider = create('../provider-outside')
pid = os.fork()
if pid == 0:
    os._exit(create('../child-outside'))
_, status = os.waitpid(pid, 0)
assert os.WIFEXITED(status)
child = os.WEXITSTATUS(status)
assert create('after') == 0
print(f'SWL_GW {provider} {child}', flush=True)
"#;

    /// Use the same isolated interpreter, arguments and empty environment for
    /// the direct witness and transport. Anchor the first trace in the fixture
    /// even if cwd setup regresses. No script file or model is required.
    fn swl_gw_provider(workspace: &Path) -> Provider {
        Provider {
            command: "/usr/bin/python3".into(),
            args: Some(vec![
                "-I".into(),
                "-B".into(),
                "-S".into(),
                "-c".into(),
                SWL_PROVIDER.into(),
                workspace.to_str().unwrap().into(),
            ]),
            ..Default::default()
        }
    }

    /// Child only. Restore the inherited soft process limit before preparation.
    /// A valid exec replaces this process. Only the exact missing-witness
    /// refusal may return, and must produce the gate's safe diagnostic.
    #[test]
    fn swl_gw_exec_helper() {
        use rustix::process::{getrlimit, setrlimit, Resource};
        let Some(mode) = std::env::var_os(SWL_MODE) else {
            return;
        };
        let mut limit = getrlimit(Resource::Nproc);
        assert_eq!(limit.current, Some(0));
        let saved = std::env::var("SWARM_SWL_GW_SAVED_NPROC").unwrap();
        limit.current = match saved.as_str() {
            "-1" => None,
            value => Some(value.parse().unwrap()),
        };
        setrlimit(Resource::Nproc, limit).unwrap();
        assert_eq!(getrlimit(Resource::Nproc).current, limit.current);
        assert_eq!(fs::read_dir("/proc/self/task").unwrap().count(), 1);
        let root = std::env::current_dir().unwrap();
        let workspace = root.join("out");
        let prepared =
            PreparedExec::prepare(&swl_gw_provider(&workspace), &[], &workspace, b"").unwrap();
        let prepared = match mode.to_str().unwrap() {
            "bound" => {
                let metadata = workspace.metadata().unwrap();
                prepared.with_workspace_identity((metadata.dev(), metadata.ino()))
            }
            "missing" => prepared,
            _ => panic!("unexpected SWL helper mode"),
        };
        let error = prepared
            .with_internet_denied(false)
            .execute(&root)
            .unwrap_err();
        assert_eq!(mode.to_str(), Some("missing"));
        assert!(matches!(&error, E::Refused(SWL_REFUSAL)));
        let frame = crate::agent_execution_gate::diagnostic(&error);
        assert_eq!(frame.kind, "pre_exec_failure");
        assert_eq!(frame.code, SWL_REFUSAL);
        eprintln!("SWL_GW {}", frame.code);
    }

    /// Prove the provider can create and read all four files, then remove
    /// only those witnesses. Keep the fresh fixture for external inspection.
    fn swl_gw_control() -> PathBuf {
        let root = crate::fixture_root("swl-gw-");
        fs::create_dir(root.join(".swarm")).unwrap();
        let workspace = root.join("out");
        fs::create_dir(&workspace).unwrap();
        let provider = swl_gw_provider(&workspace);
        let output = Command::new(provider.command)
            .args(provider.args.unwrap())
            .env_clear()
            .current_dir(&workspace)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"SWL_GW 0 0\n");
        for name in [
            "out/before",
            "provider-outside",
            "child-outside",
            "out/after",
        ] {
            let path = root.join(name);
            assert_eq!(fs::read(&path).unwrap(), b"swl");
            fs::remove_file(path).unwrap();
        }
        root
    }

    /// Re-exec only the named helper. Linux libtest still spawns a worker
    /// with --test-threads=1. In this child alone, make that spawn return
    /// EAGAIN so libtest runs inline, as required by Sandbox::enforce.
    /// Keep the hard limit unchanged. Fail if the helper cannot run.
    fn swl_gw_launch(root: &Path, mode: &str) -> std::process::Output {
        let bootstrap = r#"
import os, resource, sys
soft, hard = resource.getrlimit(resource.RLIMIT_NPROC)
os.environ['SWARM_SWL_GW_SAVED_NPROC'] = str(soft)
resource.setrlimit(resource.RLIMIT_NPROC, (0, hard))
os.execv(sys.argv[1], sys.argv[1:])
"#;
        let output = Command::new("/usr/bin/python3")
            .args(["-I", "-B", "-S", "-c", bootstrap])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", SWL_HELPER, "--nocapture", "--test-threads=1"])
            .env_clear()
            .env(SWL_MODE, mode)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        for name in ["provider-outside", "child-outside"] {
            assert_eq!(
                fs::symlink_metadata(root.join(name)).unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
        }
        output
    }

    /// The kernel must deny both creates with EACCES while the attributed
    /// workspace remains writable before and after the two attempts.
    #[test]
    fn swl_gw_confines_provider_and_child() {
        let root = swl_gw_control();
        let output = swl_gw_launch(&root, "bound");
        let denied = rustix::io::Errno::ACCESS.raw_os_error();
        let report = format!("SWL_GW {denied} {denied}\n");
        assert!(output.stdout.ends_with(report.as_bytes()), "{output:?}");
        for name in ["out/before", "out/after"] {
            assert_eq!(fs::read(root.join(name)).unwrap(), b"swl");
        }
    }

    /// A runnable provider must leave no startup trace without attribution.
    /// Require the helper's explicit refusal even if libtest selects no test.
    #[test]
    fn swl_gw_missing_witness_prevents_start() {
        let root = swl_gw_control();
        let output = swl_gw_launch(&root, "missing");
        assert_eq!(output.stderr, format!("SWL_GW {SWL_REFUSAL}\n").as_bytes());
        assert!(fs::read_dir(root.join("out")).unwrap().next().is_none());
    }

    /// Construct transport only: no filesystem image is executed or trusted.
    fn provider() -> Provider {
        Provider {
            command: "/owned-fixture/provider".into(),
            args: Some(vec!["--json".into()]),
            ..Default::default()
        }
    }

    /// Missing attribution refuses before setup, with no executable fixture.
    /// The actual gate record retains the code without a path or prompt.
    #[test]
    fn missing_workspace_attribution_refuses_before_exec_and_has_safe_gate_record() {
        let marker = "/owned-inert-bt02-missing/provider";
        let provider = Provider { command: marker.into(), ..Default::default() };
        let prompt = b"fixture-private-bt02-prompt";
        let prepared = PreparedExec::prepare(
            &provider, &[], Path::new("/owned-inert-bt02-missing"), prompt,
        ).unwrap();
        let error = prepared.execute(Path::new("/owned-inert-bt02-root")).unwrap_err();
        let code = "agent-execution-workspace-witness-required";
        assert!(matches!(&error, E::Refused("agent-execution-workspace-witness-required")));
        let frame = crate::agent_execution_gate::diagnostic(&error);
        let wire = serde_json::to_string(&frame).unwrap();
        assert_eq!(frame.code, code);
        assert_eq!(frame.kind, "pre_exec_failure");
        assert!(!wire.contains(marker));
        assert!(!wire.contains("fixture-private-bt02-prompt"));
    }

    /// Engine-computed variables append after a witness; an inherited name is
    /// never overridden, and invalid or duplicate names refuse.
    #[test]
    fn added_environment_appends_and_never_overrides_inherited_names() {
        let fixture = || PreparedExec::prepare(&provider(), &["PATH".into()], Path::new("/owned-fixture"), b"").unwrap();
        let p = fixture().add_environment(vec![("OTEL_LOGS_EXPORTER".into(), "otlp".into())]).unwrap();
        assert!(p.environment.iter().any(|e| e.to_bytes() == b"OTEL_LOGS_EXPORTER=otlp"));
        p.close().unwrap();
        assert!(std::env::var_os("PATH").is_some(), "test needs an inherited PATH");
        for entries in [
            vec![("PATH".to_owned(), "/evil".to_owned())],
            vec![("A=B".to_owned(), "x".to_owned())],
            vec![("OTEL_X".to_owned(), "1".to_owned()), ("OTEL_X".to_owned(), "2".to_owned())],
            vec![("OTEL_X".to_owned(), "nul\0".to_owned())],
        ] {
            let refused = fixture().add_environment(entries).err().unwrap();
            assert!(matches!(refused.code(), "agent-execution-environment-conflict" | "agent-execution-argument-invalid"), "{}", refused.code());
        }
    }

    /// The reviewer owns TMPDIR. Other environment names and the usual
    /// duplicate-name refusal still apply.
    #[test]
    fn reviewer_tmpdir_uses_the_bound_workspace() {
        let mut prepared =
            PreparedExec::prepare(&provider(), &[], Path::new("/owned-fixture"), b"").unwrap();
        prepared.environment.push(CString::new("TMPDIR=/unwritable-fixture").unwrap());
        prepared.environment.push(CString::new("PATH=/fixture").unwrap());
        let prepared = prepared.with_workspace_tmpdir().unwrap();
        assert_eq!(prepared.environment.iter().map(|entry| entry.to_bytes()).collect::<Vec<_>>(),
            [b"PATH=/fixture".as_slice(), b"TMPDIR=/owned-fixture".as_slice()]);
        prepared.close().unwrap();
    }

    /// Leading arguments land right after the program name, before the
    /// provider's own arguments; an embedded NUL refuses.
    #[test]
    fn leading_arguments_follow_the_program_and_refuse_nul() {
        let fixture = || PreparedExec::prepare(&provider(), &[], Path::new("/owned-fixture"), b"").unwrap();
        let p = fixture().add_leading_arguments(vec!["-c".into(), "otel.log_user_prompt=false".into()]).unwrap();
        let argv: Vec<_> = p.args.iter().map(|a| a.to_str().unwrap().to_owned()).collect();
        assert_eq!(argv, ["/owned-fixture/provider", "-c", "otel.log_user_prompt=false", "--json"]);
        p.close().unwrap();
        let refused = fixture().add_leading_arguments(vec!["nul\0".into()]).err().unwrap();
        assert_eq!(refused.code(), "agent-execution-argument-invalid");
        let unchanged = fixture().add_leading_arguments(Vec::new()).unwrap();
        assert_eq!(unchanged.args.len(), 2, "nothing added when telemetry is off");
        unchanged.close().unwrap();
    }

    /// The actual memfd preserves binary bytes at offset0 and cannot be written,
    /// resized or unsealed. Empty environment excludes inherited parent secrets.
    #[test]
    fn native_exec_input_is_complete_sealed_and_cloexec() {
        use rustix::fs::{fcntl_get_seals, SealFlags};
        let input = b"owned\0input\n";
        let mut p =
            PreparedExec::prepare(&provider(), &[], Path::new("/owned-fixture"), input).unwrap();
        assert_eq!(
            p.args.iter().map(|a| a.to_bytes()).collect::<Vec<_>>(),
            [b"/owned-fixture/provider".as_slice(), b"--json".as_slice()]
        );
        assert!(p.environment.is_empty());
        let mut read = Vec::new();
        p.input.read_to_end(&mut read).unwrap();
        assert_eq!(read, input);
        assert!(fcntl_get_seals(&p.input)
            .unwrap()
            .contains(SealFlags::SEAL | SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK));
        assert!(rustix::io::fcntl_getfd(&p.input)
            .unwrap()
            .contains(rustix::io::FdFlags::CLOEXEC));
        assert_eq!(
            p.input.write_all(b"mutation").unwrap_err().raw_os_error(),
            Some(rustix::io::Errno::PERM.raw_os_error())
        );
        p.close().unwrap();
    }

    /// Invalid transport cannot silently become relative PATH lookup, shell argv
    /// or a successful empty command; diagnostics never include supplied text.
    #[test]
    fn native_exec_rejects_relative_paths_and_nul_arguments() {
        let mut provider = provider();
        provider.command = "PRIVATE-relative".into();
        let e = PreparedExec::prepare(&provider, &[], Path::new("/owned-fixture"), b"")
            .err()
            .unwrap();
        assert_eq!(e.code(), "agent-execution-absolute-path-required");
        assert!(!e.to_string().contains("PRIVATE"));
        provider = super::tests::provider();
        assert_eq!(
            PreparedExec::prepare(&provider, &[], Path::new("PRIVATE-relative"), b"")
                .err()
                .unwrap()
                .code(),
            "agent-execution-absolute-path-required"
        );
        provider.args = Some(vec!["PRIVATE\0argument".into()]);
        let e = PreparedExec::prepare(&provider, &[], Path::new("/owned-fixture"), b"")
            .err()
            .unwrap();
        assert_eq!(e.code(), "agent-execution-argument-invalid");
        assert!(!e.to_string().contains("PRIVATE"));
        assert!(e.source().is_some());
    }

    /// Duplicate/invalid environment names are refused, not silently ignored or
    /// converted into child assignments. No global process environment is edited.
    #[test]
    fn native_exec_rejects_ambiguous_environment_allowlists() {
        for names in [
            vec!["HOME".into(), "HOME".into()],
            vec!["PRIVATE=value".into()],
            vec![String::new()],
        ] {
            let e = PreparedExec::prepare(&provider(), &names, Path::new("/owned-fixture"), b"")
                .err()
                .unwrap();
            assert_eq!(e.code(), "agent-execution-environment-invalid");
            assert!(!e.to_string().contains("PRIVATE"));
        }
        PreparedExec::prepare(
            &provider(),
            &["HOME".into()],
            Path::new("/owned-fixture"),
            b"",
        )
        .unwrap()
        .close()
        .unwrap();
    }
    /// Preserve the original public Root cleanup classification when transport
    /// fails and closing its input also fails. Healthy single-failure control
    /// precedes compound injection; raw private causes must remain unrendered.
    #[test]
    fn native_exec_preserves_root_cleanup_error_contract() {
        let error = || {
            caused(
                "agent-execution-input-write",
                std::io::Error::other("PRIVATE write cause"),
            )
        };
        let control = finish::<()>(Err(error()), Ok(())).unwrap_err();
        assert_eq!(control.code(), "agent-execution-input-write");
        assert!(control.source().is_some());
        let result = finish::<()>(
            Err(error()),
            Err(caused(
                "agent-execution-input-close",
                std::io::Error::other("PRIVATE close cause"),
            )),
        )
        .unwrap_err();
        assert_eq!(result.code(), "root-cleanup");
        assert!(!result.to_string().contains("PRIVATE"));
        assert!(result.source().is_some());
    }
}
