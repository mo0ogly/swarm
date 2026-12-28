//! Held operator method sources and observed runtimes, separate from candidate I0.
//! Pending materialization is not authority: readers require its actual canonical
//! operator event in the opened datastore and the current control declaration.
use crate::{
    agent_launch_error::finish, local_storage::LocalDirectory, AgentLaunchError as E,
    EngineSettingsDocument, ValidationControl,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error as _,
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};
fn cause(stage: &'static str, e: impl std::error::Error + Send + Sync + 'static) -> E {
    E::caused(stage, e)
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(v: &impl Serialize) -> Result<String, E> {
    crate::encode_model(v)
        .map(|b| hash(&b))
        .map_err(|e| cause("method-encode", e))
}
/// Only clean missing originals permit initial publication; cleanup/uncertain
/// publication failures are never treated as absence.
fn absent(e: &crate::local_storage::LocalStorageError) -> bool {
    e.cleanup.is_none()
        && e.source()
            .and_then(|e| e.downcast_ref::<rustix::io::Errno>())
            .is_some_and(|e| *e == rustix::io::Errno::NOENT)
}
fn close(file: File) -> Result<(), E> {
    nix::unistd::close(file).map_err(|e| cause("method-file-close", e))
}
/// Transfer one owned directory level with checked parent/child close failures.
/// Caller chooses only validated internal component names. Creation may persist
/// even on failure; no filesystem rollback or authority is implied.
fn next(parent: LocalDirectory, name: &str, create: bool) -> Result<LocalDirectory, E> {
    let child = parent
        .child(name, create)
        .map_err(|e| cause("method-directory", e));
    let closed = parent
        .close()
        .map_err(|e| cause("method-directory-close", e));
    match (child, closed) {
        (Ok(c), Ok(())) => Ok(c),
        (Err(e), c) => finish(Err(e), c),
        (Ok(c), Err(e)) => finish(
            Err(e),
            c.close().map_err(|e| cause("method-directory-close", e)),
        ),
    }
}
/// Open an internal method leaf using owned .swarm descriptors and hashed work/
/// event coordinates. Caller owns the returned directory and checked close;
/// create may persist inert parents on failure, never an authority grant.
fn directory(
    state: &LocalDirectory,
    work: &str,
    event: &str,
    key: &str,
    create: bool,
) -> Result<LocalDirectory, E> {
    let p = state
        .child("validation-methods", create)
        .map_err(|e| cause("method-directory", e))?;
    let p = next(p, &hash(work.as_bytes()), create)?;
    let p = next(p, &hash(event.as_bytes()), create)?;
    next(p, key, create)
}
/// Open a readonly CLOEXEC descriptor without following its final component.
/// Trusted descriptor directories use /proc/self/fd/N/. so the final component
/// is a directory, not the magic alias. Callers validate type/containment and
/// explicitly close the returned File; errors preserve their original IO cause.
fn file_open(path: &Path) -> Result<File, E> {
    OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| cause("method-path-open", e))
}

/// Observed root content/identity, not an authority declaration from the caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObservedPath {
    pub path: String,
    pub device: u64,
    pub inode: u64,
    pub directory: bool,
    pub sha256: String,
}
/// Walk approved code/config roots without following interior symlinks. Literal
/// links enter the inventory; their outside targets need separate read grants.
/// No candidate code is inferred as a dependency. IO/type changes refuse.
fn tree(path: &Path, entries: &mut BTreeMap<String, String>, prefix: &str) -> Result<(), E> {
    let metadata = fs::symlink_metadata(path).map_err(|e| cause("method-runtime-stat", e))?;
    if metadata.is_symlink() {
        let target = fs::read_link(path).map_err(|e| cause("method-runtime-link", e))?;
        entries.insert(
            prefix.into(),
            format!(
                "link:{}",
                target
                    .into_os_string()
                    .into_string()
                    .map_err(|_| E::Refused("method-runtime-link-utf8"))?
            ),
        );
        return Ok(());
    }
    if metadata.is_file() {
        if metadata.nlink() != 1 {
            return Err(E::Refused("method-runtime-hardlink"));
        }
        let mut f = file_open(path)?;
        let result = (|| {
            let observed = f.metadata().map_err(|e| cause("method-runtime-stat", e))?;
            if observed.dev() != metadata.dev() || observed.ino() != metadata.ino() {
                return Err(E::Refused("method-runtime-replaced"));
            }
            let mut h = Sha256::new();
            // IO batch size only; source content is streamed without a policy cap.
            let mut buffer = [0u8; 65536];
            loop {
                let n = f
                    .read(&mut buffer)
                    .map_err(|e| cause("method-runtime-read", e))?;
                if n == 0 {
                    break;
                }
                h.update(&buffer[..n]);
            }
            let after = f.metadata().map_err(|e| cause("method-runtime-stat", e))?;
            if (
                observed.dev(),
                observed.ino(),
                observed.len(),
                observed.mtime(),
                observed.mtime_nsec(),
                observed.ctime(),
                observed.ctime_nsec(),
            ) != (
                after.dev(),
                after.ino(),
                after.len(),
                after.mtime(),
                after.mtime_nsec(),
                after.ctime(),
                after.ctime_nsec(),
            ) || after.nlink() != 1
            {
                return Err(E::Refused("method-runtime-changed-during-read"));
            }
            entries.insert(prefix.into(), format!("file:{:x}", h.finalize()));
            Ok(())
        })();
        return finish(result, close(f));
    }
    if !metadata.is_dir() {
        return Err(E::Refused("method-runtime-special-file"));
    }
    entries.insert(prefix.into(), "directory".into());
    let mut children = fs::read_dir(path)
        .map_err(|e| cause("method-runtime-directory", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| cause("method-runtime-directory", e))?;
    children.sort_by_key(|e| e.file_name());
    for child in children {
        let name = child
            .file_name()
            .into_string()
            .map_err(|_| E::Refused("method-runtime-path-utf8"))?;
        tree(&child.path(), entries, &format!("{prefix}/{name}"))?;
    }
    Ok(())
}
/// Observe a declared runtime root and retain its exact opened inode. Content
/// reads are sequential, not an atomic host snapshot. Interior symlink targets
/// are not followed; aliases/special files/refused reads preserve their causes.
/// A caller must close the successful File and compare again before acceptance.
fn observe(path: &Path) -> Result<(ObservedPath, File), E> {
    let path = path
        .canonicalize()
        .map_err(|e| cause("method-runtime-canonical", e))?;
    let f = file_open(&path)?;
    let result = (|| {
        let s = f.metadata().map_err(|e| cause("method-runtime-stat", e))?;
        if !s.is_file() && !s.is_dir() {
            return Err(E::Refused("method-runtime-special-file"));
        }
        let mut entries = BTreeMap::new();
        tree(&path, &mut entries, "")?;
        let again = fs::metadata(&path).map_err(|e| cause("method-runtime-stat", e))?;
        if (s.dev(), s.ino()) != (again.dev(), again.ino()) {
            return Err(E::Refused("method-runtime-replaced"));
        }
        Ok(ObservedPath {
            path: path
                .to_str()
                .ok_or(E::Refused("method-runtime-path-utf8"))?
                .into(),
            device: s.dev(),
            inode: s.ino(),
            directory: s.is_dir(),
            sha256: digest(&entries)?,
        })
    })();
    match result {
        Ok(r) => Ok((r, f)),
        Err(e) => finish(Err(e), close(f)),
    }
}

/// Exact operator-selected control content; IDs/criteria can be remapped by the
/// existing planner, while executable arguments, method, cwd and data inputs may
/// not change. Neither its hash nor the operator stamp creates authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    pub method: crate::ValidationMethod,
    pub command: Vec<String>,
    pub dir: String,
    pub inputs: Vec<String>,
}
fn definition(c: &ValidationControl) -> Result<Definition, E> {
    Ok(Definition {
        method: c.method.clone().ok_or(E::Refused("method-required"))?,
        command: c
            .command
            .clone()
            .ok_or(E::Refused("method-command-required"))?,
        dir: c.dir.clone(),
        inputs: c.inputs.clone().unwrap_or_default(),
    })
}
/// Versioned private source original. Environment values remain private; review
/// material exposes only configuration/names and a content binding, not secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub schema_version: u32,
    pub work: String,
    pub event: String,
    pub key: String,
    pub definition: Definition,
    pub environment: BTreeMap<String, Option<String>>,
    pub executable: ObservedPath,
    pub roots: Vec<ObservedPath>,
    pub internet_denied: bool,
}

/// Freeze an operator declaration under current persisted program/env policy.
/// Resolves the logical program only once through explicitly declared PATH,
/// observes readonly roots outside Root and preserves declared environment
/// absence/values privately. No policy/global default or inferred dependency is
/// added. Pending observations are not committed operator authority.
fn snapshot(
    root: &Path,
    control: &ValidationControl,
    settings: &EngineSettingsDocument,
) -> Result<
    (
        Definition,
        BTreeMap<String, Option<String>>,
        ObservedPath,
        Vec<ObservedPath>,
    ),
    E,
> {
    let definition = definition(control)?;
    definition.method.validate().map_err(E::Refused)?;
    if !definition.method.supported() {
        return Err(E::Refused("policy-method-consumer-unavailable"));
    }
    let limits = settings
        .values
        .mutation_limits()
        .map_err(|e| cause("method-settings", e))?;
    crate::normalize_validation_policy(
        crate::ValidationPolicy {
            mode: "automatic".into(),
            controls: Some(vec![control.clone()]),
            ..Default::default()
        },
        &limits.policy,
    )
    .map_err(|e| cause("method-policy", e))?;
    let runtime = definition
        .method
        .runtime
        .as_ref()
        .ok_or(E::Refused("method-runtime-required"))?;
    let allow = settings
        .values
        .agent_launch_policy()
        .map_err(|e| cause("method-settings", e))?
        .environment;
    let mut environment = BTreeMap::new();
    for name in &runtime.environment {
        if !allow.contains(name) {
            return Err(E::Refused("method-environment-not-allowed"));
        }
        let value = std::env::var_os(name)
            .map(|v| {
                v.into_string()
                    .map_err(|_| E::Refused("method-environment-not-utf8"))
            })
            .transpose()?;
        environment.insert(name.clone(), value);
    }
    let path = environment
        .get("PATH")
        .and_then(|v| v.as_deref())
        .ok_or(E::Refused("method-path-explicitly-required"))?;
    let program = definition
        .command
        .first()
        .ok_or(E::Refused("method-command-required"))?;
    if Path::new(program).components().count() != 1 {
        return Err(E::Refused("method-program-name-required"));
    }
    let executable = std::env::split_paths(path)
        .map(|p| p.join(program))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or(E::Refused("method-program-unavailable"))?;
    let root = root.canonicalize().map_err(|e| cause("method-root", e))?;
    let mut roots = Vec::new();
    let mut seen = BTreeSet::new();
    for p in &runtime.read_paths {
        let (s, f) = observe(Path::new(p))?;
        let valid = !(Path::new(&s.path).starts_with(&root) || root.starts_with(&s.path));
        let unique = seen.insert(s.path.clone());
        close(f)?;
        if !valid || !unique {
            return Err(E::Refused("method-runtime-overlap-or-alias"));
        }
        roots.push(s);
    }
    let (executable, f) = observe(&executable)?;
    let included = roots.iter().any(|r| {
        r.path == executable.path
            || (r.directory && Path::new(&executable.path).starts_with(&r.path))
    });
    close(f)?;
    if !included {
        return Err(E::Refused("method-program-not-declared"));
    }
    Ok((definition, environment, executable, roots))
}
/// Publish exact declared UTF-8 source files without overwriting originals.
/// Recovers matching partial publication; a mismatch/refusal retains all bytes
/// and every close cause. No candidate file is read as an authority source.
fn write_sources(dir: &LocalDirectory, files: &BTreeMap<String, String>) -> Result<(), E> {
    for (name, text) in files {
        let mut parts = name.split('/').collect::<Vec<_>>();
        let leaf = parts.pop().ok_or(E::Refused("method-source-name"))?;
        let mut at = dir
            .child("source", true)
            .map_err(|e| cause("method-source-directory", e))?;
        for part in parts {
            at = next(at, part, true)?;
        }
        let result = match at.read(leaf) {
            Ok(raw) if raw == text.as_bytes() => Ok(()),
            Ok(_) => Err(E::Refused("method-source-changed")),
            Err(e) if absent(&e) => at
                .publish_new_with_fault(
                    leaf,
                    text.as_bytes(),
                    crate::local_storage::AtomicStorageFault::None,
                )
                .map_err(|e| cause("method-source-publish", e)),
            Err(e) => Err(cause("method-source-read", e)),
        };
        finish(
            result,
            at.close().map_err(|e| cause("method-source-close", e)),
        )?;
    }
    Ok(())
}

/// Materialize pending originals before the public operator mutation. A pending
/// file grants nothing until its event commits in the same opened Root. Failed
/// validation can leave inert originals; no overwrite, rollback claim or retry is
/// fabricated. Current program/env policy remains authoritative.
pub(crate) fn prepare(
    root: &Path,
    state: &LocalDirectory,
    work: &str,
    event: &str,
    controls: Vec<ValidationControl>,
    settings: &EngineSettingsDocument,
    db: &rusqlite::Connection,
    network: impl FnOnce() -> Result<bool, E>,
) -> Result<(), E> {
    if !controls.iter().any(|c| c.method.is_some()) {
        return Ok(());
    }
    // Exact replay remains historical and must not refreeze a runtime or write
    // another artifact. The mutation engine still checks the original request.
    let recorded = crate::agent_launch::query(
        db,
        "SELECT 1 FROM main.events WHERE id=?",
        [&event],
        |rows| Ok(rows.next()?.is_some()),
    )?;
    if recorded {
        return Ok(());
    }
    let internet_denied = network()?;
    for c in controls.into_iter().filter(|c| c.method.is_some()) {
        let (definition, environment, executable, roots) = snapshot(root, &c, settings)?;
        let key = digest(&definition)?;
        let record = Record {
            schema_version: 2,
            work: work.into(),
            event: event.into(),
            key: key.clone(),
            definition,
            environment,
            executable,
            roots,
            internet_denied,
        };
        let dir = directory(state, work, &event, &key, true)?;
        let result = (|| {
            write_sources(&dir, &record.definition.method.files)?;
            let bytes = crate::encode_model(&record).map_err(|e| cause("method-encode", e))?;
            match dir.read("method.json") {
                Ok(old) if old == bytes => Ok(()),
                Ok(_) => Err(E::Refused("method-original-changed")),
                Err(e) if absent(&e) => dir
                    .publish_new_with_fault(
                        "method.json",
                        &bytes,
                        crate::local_storage::AtomicStorageFault::None,
                    )
                    .map_err(|e| cause("method-original-publish", e)),
                Err(e) => Err(cause("method-original-read", e)),
            }
        })();
        finish(
            result,
            dir.close().map_err(|e| cause("method-directory-close", e)),
        )?;
    }
    Ok(())
}

/// Select the latest actual operator source event matching the current task's
/// effective method. A pending record, actor string, supplied event or method hash
/// is insufficient. Statement/finalization failures are preserved by query.
fn origin(
    db: &rusqlite::Connection,
    work: &str,
    task: &crate::Task,
    key: &str,
) -> Result<String, E> {
    crate::agent_launch::query(db,"SELECT id,kind,request,revision FROM main.events WHERE work_id=? AND kind IN ('planning.enable','task.add','task.update') ORDER BY revision DESC",[work],|rows|{
  while let Some(row)=rows.next()?{let event:String=row.get(0)?;let kind:String=row.get(1)?;let raw:Vec<u8>=row.get(2)?;let revision:i64=row.get(3)?;
   let(event_id,expected,controls)=if kind=="planning.enable"{let r=crate::decode_planning_request(&raw).map_err(|e|cause("method-origin-request",e))?;let requirements=task.requirements.as_deref().unwrap_or_default();let controls=r.checks.into_iter().flat_map(|m|m.into_iter()).filter(|(name,_)|requirements.contains(name)).flat_map(|(_,v)|v).flatten().collect::<Vec<_>>();(r.event_id,r.expected_revision,controls)}
   else{let r=crate::decode_external_request(&raw).map_err(|e|cause("method-origin-request",e))?;if r.id!=task.id{continue;}(r.event_id,r.expected_revision,r.validation_policy.into_iter().flat_map(|p|p.controls).flatten().collect())};
   if event_id!=event||expected.checked_add(1)!=Some(revision){return Err(E::Refused("method-origin-inconsistent"));}
   for c in controls.into_iter().filter(|c|c.method.is_some()){if digest(&definition(&c)?)?==key{return Ok(event);}}
  }Err(E::Refused("method-operator-origin-required"))
 })
}

/// Owned readonly grants. Execute is permitted only for approved runtime code;
/// candidate data never receives execute rights through this constructor.
pub(crate) struct Grant {
    pub file: File,
    pub execute: bool,
    pub content: bool,
}
/// Full versioned execution-source preimage. It stays in private job custody;
/// only its digest may enter public control observations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub record: Record,
    pub directory: (u64, u64),
    pub source: (u64, u64),
    pub identities: Vec<(u64, u64, u64)>,
}
/// Holds actual method directory and runtime/data descriptors through gate/exec.
/// Returning this object grants no launch permission. `close` is mandatory on all
/// returned paths; kernel CLOEXEC consumes the private descriptors on exec.
#[must_use]
pub(crate) struct HeldMethod {
    pub record: Record,
    directory: LocalDirectory,
    source: LocalDirectory,
    pub grants: Vec<Grant>,
}
impl HeldMethod {
    /// Bind observed physical grants alongside the retained private original.
    /// Reads descriptor metadata only; source/runtime reobservation is verify's
    /// separate responsibility. It grants no execution or freshness lease.
    /// This is an observation, not a launch permit or public secret disclosure.
    pub(crate) fn binding(&self) -> Result<Binding, E> {
        let mut identities = Vec::new();
        for grant in &self.grants {
            let m = grant
                .file
                .metadata()
                .map_err(|e| cause("method-grant-stat", e))?;
            identities.push((m.dev(), m.ino(), m.len()));
        }
        Ok(Binding {
            record: self.record.clone(),
            directory: self
                .directory
                .identity()
                .map_err(|e| cause("method-source-stat", e))?,
            source: self
                .source
                .identity()
                .map_err(|e| cause("method-source-stat", e))?,
            identities,
        })
    }
    /// Recheck the retained exact source and declared runtime before a gate or
    /// freshness comparison. Refuses missing/replaced/aliased files and read or
    /// close failures; it never updates the original or inherits ambient values.
    pub(crate) fn verify(&self) -> Result<(), E> {
        let raw = self
            .directory
            .read("method.json")
            .map_err(|e| cause("method-original-read", e))?;
        if raw != crate::encode_model(&self.record).map_err(|e| cause("method-encode", e))? {
            return Err(E::Refused("method-original-changed"));
        }
        for (name, text) in &self.record.definition.method.files {
            let path = self.source.process_path().join(name);
            let mut f = file_open(&path)?;
            let result = (|| {
                let m = f.metadata().map_err(|e| cause("method-source-stat", e))?;
                if !m.is_file() || m.nlink() != 1 {
                    return Err(E::Refused("method-source-regular-unaliased-required"));
                }
                let mut bytes = Vec::new();
                f.read_to_end(&mut bytes)
                    .map_err(|e| cause("method-source-read", e))?;
                if bytes != text.as_bytes() {
                    return Err(E::Refused("method-source-changed"));
                }
                Ok(())
            })();
            finish(result, close(f))?;
        }
        for expected in self
            .record
            .roots
            .iter()
            .chain(std::iter::once(&self.record.executable))
        {
            let (actual, file) = observe(Path::new(&expected.path))?;
            let result = if &actual == expected {
                Ok(())
            } else {
                Err(E::Refused("method-runtime-changed"))
            };
            finish(result, close(file))?;
        }
        Ok(())
    }
    /// Create a native-owned output leaf distinct from code and candidate inputs.
    /// The step identity is engine-generated and does not choose a host path. An
    /// existing leaf is validated by owned descriptors; outputs are never deleted.
    pub(crate) fn output(&self, state: &LocalDirectory, step: &str) -> Result<LocalDirectory, E> {
        if !swarm_identity_contract::name(step.as_bytes()) {
            return Err(E::Refused("method-output-step-invalid"));
        }
        let p = state
            .child("validation-method-output", true)
            .map_err(|e| cause("method-output-directory", e))?;
        next(p, &hash(step.as_bytes()), true)
    }
    /// Produce the exact held interpreter command, explicit args/environment and
    /// data-only cwd. No PATH lookup, shell, inherited environment or candidate entry
    /// substitution remains at this boundary. This does not launch the command.
    pub(crate) fn command(&self, cwd: &Path, output: &Path) -> Result<std::process::Command, E> {
        self.verify()?;
        let source = self
            .source
            .process_path()
            .canonicalize()
            .map_err(|e| cause("method-source-path", e))?;
        let mut c = std::process::Command::new(&self.record.executable.path);
        c.env_clear();
        for (name, value) in &self.record.environment {
            if let Some(value) = value {
                c.env(name, value);
            }
        }
        for arg in self.record.definition.command.iter().skip(1) {
            if let Some(name) = arg.strip_prefix("@method/") {
                if !self.record.definition.method.files.contains_key(name) {
                    return Err(E::Refused("method-argument-source-invalid"));
                }
                c.arg(source.join(name));
            } else if let Some(name) = arg.strip_prefix("@output/") {
                if name
                    .split('/')
                    .any(|p| p.is_empty() || p == "." || p == "..")
                    || name.contains('\0')
                {
                    return Err(E::Refused("method-output-argument-invalid"));
                }
                c.arg(output.join(name));
            } else {
                c.arg(arg);
            }
        }
        c.current_dir(cwd);
        Ok(c)
    }
    /// Release all descriptors, preserving each independent close cause. Source
    /// files/directories and outputs remain retained; no cleanup deletes evidence.
    pub(crate) fn close(self) -> Result<(), E> {
        let mut result = Ok(());
        for grant in self.grants {
            result = finish(result, close(grant.file));
        }
        result = finish(
            result,
            self.source
                .close()
                .map_err(|e| cause("method-directory-close", e)),
        );
        finish(
            result,
            self.directory
                .close()
                .map_err(|e| cause("method-directory-close", e)),
        )
    }
}

/// Acquire the current operator original and its complete readonly execution
/// closure for one managed slot. Validates current program/environment policy,
/// committed origin, method/config bytes, runtime and actual candidate input
/// containment. Candidate imports/plugins outside the declared inputs get no
/// grants; code intentionally interpreting data is outside semantic assurance.
/// Returns owned custody, never a job permission. Failure closes every acquired
/// resource and preserves causes; no fallback to legacy execution is possible.
pub(crate) fn acquire(
    root: &Path,
    state: &LocalDirectory,
    db: &rusqlite::Connection,
    work: &crate::Work,
    task: &str,
    control: &ValidationControl,
    workspace: &Path,
    settings: &EngineSettingsDocument,
    internet_denied: bool,
) -> Result<Option<HeldMethod>, E> {
    if control.method.is_none() {
        return Ok(None);
    }
    let definition = definition(control)?;
    let key = digest(&definition)?;
    let task = work
        .tasks
        .iter()
        .flatten()
        .find(|t| t.id == task)
        .ok_or(E::Refused("method-task-required"))?;
    let event = origin(db, &work.id, task, &key)?;
    let directory = directory(state, &work.id, &event, &key, false)?;
    let prepared = (|| {
        let raw = directory
            .read("method.json")
            .map_err(|e| cause("method-original-read", e))?;
        let record: Record =
            serde_json::from_slice(&raw).map_err(|e| cause("method-original-decode", e))?;
        if record.schema_version != 2
            || record.work != work.id
            || record.event != event
            || record.key != key
            || record.definition != definition
            || record.internet_denied != internet_denied
        {
            return Err(E::Refused("method-original-binding-invalid"));
        }
        let allowed = settings
            .values
            .agent_launch_policy()
            .map_err(|e| cause("method-settings", e))?
            .environment;
        if record.environment.keys().any(|k| !allowed.contains(k)) {
            return Err(E::Refused("method-environment-not-allowed"));
        }
        let limits = settings
            .values
            .mutation_limits()
            .map_err(|e| cause("method-settings", e))?;
        crate::normalize_validation_policy(
            crate::ValidationPolicy {
                mode: "automatic".into(),
                controls: Some(vec![control.clone()]),
                ..Default::default()
            },
            &limits.policy,
        )
        .map_err(|e| cause("method-policy", e))?;
        directory
            .child("source", false)
            .map(|source| (record, source))
            .map_err(|e| cause("method-source-directory", e))
    })();
    let (record, source) = match prepared {
        Ok(v) => v,
        Err(e) => {
            return finish(
                Err(e),
                directory
                    .close()
                    .map_err(|e| cause("method-directory-close", e)),
            )
        }
    };
    let mut held = HeldMethod {
        record,
        directory,
        source,
        grants: Vec::new(),
    };
    let result = (|| {
        held.verify()?;
        let base = workspace
            .canonicalize()
            .map_err(|e| cause("method-input-base", e))?;
        let root = root.canonicalize().map_err(|e| cause("method-root", e))?;
        for runtime in &held.record.roots {
            let path = Path::new(&runtime.path);
            if path.starts_with(&base)
                || base.starts_with(path)
                || path.starts_with(&root)
                || root.starts_with(path)
            {
                return Err(E::Refused("method-runtime-candidate-overlap"));
            }
        }
        let source = file_open(&held.source.process_path().join("."))?;
        held.grants.push(Grant {
            file: source,
            execute: false,
            content: false,
        });
        // Source files are granted by pinned inode, never by a writable/broad
        // ancestor. A replacement path cannot silently select another entry.
        for name in held.record.definition.method.files.keys() {
            let file = file_open(&held.source.process_path().join(name))?;
            held.grants.push(Grant {
                file,
                execute: false,
                content: true,
            });
        }
        for r in &held.record.roots {
            let (observed, file) = observe(Path::new(&r.path))?;
            if &observed != r {
                return finish(Err(E::Refused("method-runtime-changed")), close(file));
            }
            held.grants.push(Grant {
                file,
                execute: true,
                content: true,
            });
        }
        let base = workspace
            .canonicalize()
            .map_err(|e| cause("method-input-base", e))?;
        let cwd = crate::local_directory(workspace, &control.dir)
            .map_err(|e| cause("method-data-cwd", e))?;
        held.grants.push(Grant {
            file: file_open(&cwd)?,
            execute: false,
            content: false,
        });
        for name in control.inputs.iter().flatten() {
            let selected = workspace.join(name);
            let actual = selected
                .canonicalize()
                .map_err(|e| cause("method-input-canonical", e))?;
            if !actual.starts_with(&base)
                || selected
                    .symlink_metadata()
                    .map_err(|e| cause("method-input-stat", e))?
                    .file_type()
                    .is_symlink()
            {
                return Err(E::Refused("method-input-outside-or-link"));
            }
            let file = file_open(&actual)?;
            let valid = file
                .metadata()
                .map(|m| m.is_file())
                .map_err(|e| cause("method-input-stat", e));
            match valid {
                Ok(true) => {}
                Ok(false) => {
                    return finish(
                        Err(E::Refused("method-input-regular-required")),
                        close(file),
                    )
                }
                Err(error) => return finish(Err(error), close(file)),
            }
            held.grants.push(Grant {
                file,
                execute: false,
                content: true,
            });
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(Some(held)),
        Err(e) => finish(Err(e), held.close()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Observe real files, deny hardlink aliases and changed bytes, then recover
    /// on restoration. This is storage coverage, not kernel/Root authority proof.
    #[test]
    fn held_method_runtime_observation_refuses_alias_and_detects_change() {
        let root = crate::fixture_root("held-method-runtime-");
        let path = root.join("runtime");
        fs::write(&path, b"original").unwrap();
        let (first, file) = observe(&path).unwrap();
        close(file).unwrap();
        fs::write(&path, b"modified").unwrap();
        let (changed, file) = observe(&path).unwrap();
        close(file).unwrap();
        assert_ne!(first, changed);
        fs::write(&path, b"original").unwrap();
        let (restored, file) = observe(&path).unwrap();
        close(file).unwrap();
        assert_eq!(first, restored);
        let alias = root.join("alias");
        fs::hard_link(&path, &alias).unwrap();
        assert!(observe(&path).is_err());
        fs::remove_file(&alias).unwrap();
        let (restored, file) = observe(&path).unwrap();
        close(file).unwrap();
        assert_eq!(first, restored);
    }
    /// A descriptor alias is an owned transport, not an untrusted source link.
    /// Preserve NOFOLLOW on the final component while opening its directory via
    /// dot; arbitrary final symlinks still refuse, and checked closes retain IO.
    #[test]
    fn held_method_owned_directory_alias_opens_without_following_source_links() {
        let root = crate::fixture_root("held-method-fd-");
        let directory = LocalDirectory::open_owned(&root).unwrap();
        assert!(file_open(&directory.process_path()).is_err());
        let file = file_open(&directory.process_path().join(".")).unwrap();
        close(file).unwrap();
        let target = root.join("target");
        fs::write(&target, b"source").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(file_open(&link).is_err());
        directory.close().unwrap();
    }
}
