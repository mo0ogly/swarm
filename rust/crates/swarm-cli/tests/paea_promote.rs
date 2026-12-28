//! Two-phase real CLI fixture for the guarded PAEA Git promote call: real
//! signed current authority, actual provisioned declaration, qualified transfer
//! through the delivered public CLI `paea transfer-call` (importing the
//! candidate) and one OLD-fenced reference commit or explicit reconciliation
//! on the retained owned source fixture. Fictitious effects
//! only; no protected daemon, UID separation, human presence or accepted
//! service is claimed. The service/child/pin inputs mirror the engine promote
//! harness exactly. The chain tests exercise the same candidate through the
//! guarded CLI promotions, replay and public read-only reconciliation, either
//! through the cargo-launched binary (`CARGO_BIN_EXE_swarm-rust`, default) or —
//! in an explicit test environment only — through one exact externally
//! designated delivered binary (`SWARM_PAEA_DELIVERED_BIN` bound to its
//! expected SHA-256, see `delivered_binary`); no product setting is added.
#![cfg(target_os = "linux")]
#[path = "../../swarm-enrollment-authority/tests/common/authenticated_fixture.rs"]
mod fixture;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_identity_contract::Scope;

const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Run-unique suffix for fixture Trust event and mandate identifiers: the
/// process id plus a per-invocation sequence. The process id alone is NOT
/// run-unique inside one multi-test suite process (every test shares it), so
/// a second config-apply or agreement seeding replayed a retained event under
/// the same id with a different fingerprint (`expected_revision` is part of
/// the digest) and refused with `event_conflict` — the reproduced six-test
/// suite regression. The per-call sequence makes every apply and seeding
/// within one process unique; the process id keeps reruns on a retained root
/// unique across processes. No per-test exception: every identifier flows
/// through this one helper.
fn run_nonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst))
}

/// Exclusive in-process guard over the shared retained source fixture. The
/// actual `SWARM_PAEA_SOURCE_FIXTURE` root is a single physical directory (its
/// inode-bound copy is invalid), so every test of this harness serializes its
/// whole ownership of the project root — from `owned()` acquisition through the
/// final witnesses — instead of running against the other tests' Trust
/// `config-apply` windows and revision reads. The guard is harness-local only:
/// it adds no product lock, no `--test-threads` requirement and does not
/// serialize tests of other binaries or other workspaces.
fn shared_project_root_guard() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::{Mutex, OnceLock};
    static GUARD: OnceLock<Mutex<()>> = OnceLock::new();
    let mutex = GUARD.get_or_init(|| Mutex::new(()));
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sensitivity guard of the exclusion itself, run with the other tests:
/// concurrent acquisitions of the shared-root guard must never both proceed.
/// Without the guard this test is the reproduced race witness — two threads
/// mutating the shared fixture Trust state inside each other's windows — and
/// with it, exactly one holder advances at a time. It needs no fixture root
/// and stays cheap, so it runs in the plain (non-ignored) default lot.
/// Failure mode: a panicked holder poisons the mutex, explicitly reported as
/// `shared-project-root-guard-poisoned` instead of silently proceeding.
#[test]
fn shared_project_root_guard_admits_one_holder_at_a_time() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    let in_critical = Arc::new(AtomicUsize::new(0));
    let overlapping = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let in_critical = in_critical.clone();
        let overlapping = overlapping.clone();
        handles.push(std::thread::spawn(move || {
            for _ in 0..25 {
                let _guard = shared_project_root_guard();
                if in_critical.fetch_add(1, Ordering::SeqCst) != 0 {
                    overlapping.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_micros(200));
                in_critical.fetch_sub(1, Ordering::SeqCst);
            }
        }));
    }
    for handle in handles {
        handle.join().unwrap_or_else(|_| {
            panic!("shared-project-root-guard-poisoned")
        });
    }
    assert_eq!(
        overlapping.load(Ordering::SeqCst),
        0,
        "two threads held the shared project root guard at once"
    );
}

/// A designated delivered binary whose actual SHA-256 differs from the
/// mandatory witness refuses the chain before any spawn: the explicit
/// test-environment selection is bound to its declared bytes, so a silently
/// swapped or rebuilt file can never pass. Cheap, fixture-free guard over the
/// refusal branch itself (run with the plain tests, no fixture root): it
/// creates a one-byte scratch file, sets `SWARM_PAEA_DELIVERED_BIN` to it with
/// a mismatching `SWARM_PAEA_DELIVERED_BIN_SHA256`, and expects the panic
/// `designated delivered binary hash mismatch`. Process environment restored
/// afterwards; nothing else is touched.
#[test]
fn delivered_binary_refuses_wrong_sha256_witness() {
    use std::sync::Mutex;
    static ENV_LOCK: Mutex<()> = Mutex::new(());
    let _env = ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let file = dir.path().join("swarm-mismatch");
    fs::write(&file, b"not-the-delivered-elf").unwrap();
    // SAFETY of the env twins: tests of this binary run single-threaded per
    // test binary under the recipe's `--exact` filter; the local mutex
    // additionally serializes any concurrent plain-lot execution within this
    // harness, and the previous value is always restored below.
    let previous = std::env::var_os("SWARM_PAEA_DELIVERED_BIN");
    let previous_sha = std::env::var_os("SWARM_PAEA_DELIVERED_BIN_SHA256");
    std::env::set_var("SWARM_PAEA_DELIVERED_BIN", &file);
    std::env::set_var("SWARM_PAEA_DELIVERED_BIN_SHA256", "00".repeat(32));
    let panic = std::panic::catch_unwind(|| delivered_binary());
    match previous {
        Some(value) => std::env::set_var("SWARM_PAEA_DELIVERED_BIN", value),
        None => std::env::remove_var("SWARM_PAEA_DELIVERED_BIN"),
    }
    match previous_sha {
        Some(value) => std::env::set_var("SWARM_PAEA_DELIVERED_BIN_SHA256", value),
        None => std::env::remove_var("SWARM_PAEA_DELIVERED_BIN_SHA256"),
    }
    let message = panic
        .err()
        .map(|value| {
            value
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| value.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default()
        })
        .expect("mismatching designated binary must refuse");
    assert!(
        message.contains("designated delivered binary hash mismatch"),
        "unexpected panic message: {message}"
    );
}

/// Fresh native service storage; never open a user mission as a fixture.
fn service() -> (tempfile::TempDir, RootStore) {
    // The CLI child reads the operator declaration through
    // authenticated_startup::open → open_private_directory, which refuses
    // group/other-writable ancestors (checkout is 775): the private fallback
    // area is required here.
    let dir = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let root = RootStore::initialize(dir.path(), &mut SystemEnvironment).unwrap();
    (dir, root)
}

/// CLI binary exercised by the composed chain test. By default every spawn
/// still targets the cargo-launched `CARGO_BIN_EXE_swarm-rust`; the default is
/// never inferred from a search path or replaced by any ambient build. When an
/// explicit test environment designates a delivered production binary via
/// `SWARM_PAEA_DELIVERED_BIN`, that exact file is used instead and its actual
/// SHA-256 must equal the mandatory `SWARM_PAEA_DELIVERED_BIN_SHA256` witness
/// at every spawn: a silently swapped or rebuilt binary refuses the chain.
/// Test-environment selection only: no product setting, no build-profile
/// qualification and no claim that the designated file was produced by a
/// particular compilation or delivery are made here — declared-input recipes
/// and the separately retained profile evidence prove that linkage.
fn delivered_binary() -> Command {
    match std::env::var_os("SWARM_PAEA_DELIVERED_BIN") {
        None => Command::new(env!("CARGO_BIN_EXE_swarm-rust")),
        Some(path) => {
            use sha2::Digest;
            let expected = std::env::var("SWARM_PAEA_DELIVERED_BIN_SHA256").expect(
                "SWARM_PAEA_DELIVERED_BIN_SHA256 must accompany SWARM_PAEA_DELIVERED_BIN",
            );
            let raw = fs::read(&path).expect("designated delivered binary readable");
            let actual = format!("{:x}", sha2::Sha256::digest(&raw));
            assert_eq!(
                actual, expected,
                "designated delivered binary hash mismatch: {path:?}"
            );
            println!(
                "delivered-binary-witness path={} sha256={actual}",
                path.to_string_lossy()
            );
            Command::new(path)
        }
    }
}

/// Explicit actual first-publication project, writable: the same retained
/// SWARM_PAEA_SOURCE_FIXTURE the engine harnesses use, never a copy.
fn project() -> (PathBuf, RootStore, String, String) {
    let proof = PathBuf::from(
        std::env::var_os("SWARM_PAEA_SOURCE_FIXTURE").expect("explicit new source fixture"),
    );
    let value: Value =
        serde_json::from_slice(&fs::read(proof.join("result.json")).unwrap()).unwrap();
    assert_eq!(value["status"], "PASS");
    assert_eq!(value["task_accepted"], true);
    assert_eq!(value["paid_provider"], false);
    let path = PathBuf::from(value["root"].as_str().unwrap());
    let root = RootStore::open(&path, true).unwrap();
    let work = value["work"].as_str().unwrap().to_owned();
    let current = root.current_managed_git_publication(&work).unwrap();
    (path, root, work, current.candidate_commit)
}

/// Read only a fixture plan, finalizing the independent connection before use.
fn scope(dir: &Path, work: &str) -> Scope {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let version: i64 = db
        .query_row(
            "SELECT projection_version FROM agent_identity_plan_heads WHERE work_id=?",
            [work],
            |r| r.get(0),
        )
        .unwrap();
    let projection = match version {
        1 => swarm_engine::IdentityPlanProjection::V1,
        2 => swarm_engine::IdentityPlanProjection::V2,
        _ => panic!("unknown fixture projection"),
    };
    let stamp = swarm_engine::read_identity_plan_stamp(&db, work, projection).unwrap();
    db.close().unwrap();
    Scope {
        work_id: stamp.work_id,
        plan_version: stamp.generation,
        plan_digest: stamp.digest,
    }
}

/// Read the current Trust revision from the fixture's own bounded state file.
fn current_trust_revision(root: &Path) -> i64 {
    let state: Value =
        serde_json::from_slice(&fs::read(root.join(".swarm/trust-actions.json")).unwrap())
            .unwrap();
    state["revision"].as_i64().expect("fixture Trust revision")
}

/// Actual project Trust configuration with an explicit effect role. The fixed
/// `expected_revision:0` shares the first-application idempotency of the
/// engine transfer-call harness: on an unconfigured fixture root (no
/// `trust-actions.json` yet) the apply creates the state; on a retained
/// root already at revision N the exact same event replay is accepted without
/// advancing further, so reruns never mutate the fixture Trust revision.
/// Real Trust agreement chain (mandate-create → request → approve) for one
/// exact promotion resource, with the seeded OLD OID as the recipe beneficiary
/// — the same producer chain the captured-agreement guard consults. All
/// event/mandate identifiers derive from the resource plus the run nonce, so
/// chains in one run and reruns on the retained root never collide with prior
/// evidence. Returns the approved action reply.
fn seed_agreement(project: &RootStore, old: &str, resource: &str) -> Value {
    let nonce = run_nonce();
    // Identifier grammar (`name`) excludes '/': derive run-unique ids from a
    // sanitized prefix, never from the full resource string.
    let tag: String = resource
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    let event = move |name: &str| format!("{name}-{nonce}-{tag}");
    let mandate_id = event("mandate");
    let trust_as = |op: &str, value: Value, token: &str| -> Value {
        serde_json::from_slice(
            &project
                .trust(op, &serde_json::to_vec(&value).unwrap(), token)
                .unwrap_or_else(|e| panic!("{op} refused: {}", e.code()))
                .bytes,
        )
        .unwrap()
    };
    trust_as(
        "mandate-create",
        json!({
            "schema_version":1,
            "event_id":event("mandate-create"),
            "mandate_id":mandate_id,
            "subject":"requester",
            "actions":["settle"],
            "resource":resource,
            "max_amount_minor":1,
            "currency":"OID",
            "beneficiary":old,
        }),
        "fixture-agreement-admin-token",
    );
    let action = trust_as(
        "request",
        json!({
            "schema_version":1,
            "event_id":event("request"),
            "mandate_id":mandate_id,
            "resource":resource,
            "amount_minor":1,
            "currency":"OID",
            "beneficiary":old,
            "idempotency_key":event("key"),
        }),
        "fixture-requester-token",
    );
    assert_eq!(action["state"], "pending_approval");
    let approved = trust_as(
        "approve",
        json!({
            "schema_version":1,
            "event_id":event("approve"),
            "action_id":action["id"],
            "mandate_id":mandate_id,
            "content_digest":action["content_digest"],
            "resource":resource,
            "amount_minor":1,
            "currency":"OID",
            "beneficiary":old,
        }),
        "fixture-approver-token",
    );
    assert_eq!(approved["state"], "approved");
    approved
}

fn effect_config(project_path: &Path) -> Vec<u8> {
    // Idempotent on both regimes (same contract as the engine promote-call
    // harness): a fresh root (no state file) applies at expected revision 0
    // with a stable event id; a retained root already configured applies a
    // run-unique event at its actual current revision, so reruns never replay
    // a conflicting fingerprint nor advance the fixture revision.
    let fresh = !project_path.join(".swarm/trust-actions.json").exists();
    let (event_id, expected) = if fresh {
        ("promote-cli-effect-config".to_owned(), 0)
    } else {
        (
            format!("promote-cli-effect-config-{}", run_nonce()),
            current_trust_revision(project_path),
        )
    };
    serde_json::to_vec(&json!({
        "schema_version":1,
        "event_id":event_id,
        "expected_revision":expected,
        "reason":"Explicit fixture effect role for Git promotion CLI",
        "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,"evidence_retention_days":365,"require_separation":false},
        "identities":[
            {"subject":"enrolled-effect","integrity":3,"roles":["admin","effect"],"enrollment_principal":{"principal_id":"operator","principal_kind":"human","issuer":"https://fixture.invalid","subject":"stable-person"}},
            {"subject":"requester","token":"fixture-requester-token","integrity":1,"roles":["requester"]},
            {"subject":"approver","token":"fixture-approver-token","integrity":2,"roles":["approver"]},
            {"subject":"agreement-admin","token":"fixture-agreement-admin-token","integrity":3,"roles":["admin"]}
        ]
    }))
    .unwrap()
}

/// Owned private bare child, hardened like the engine's own job checks: the
/// directory must exist, be owned and mode 0700 before `git init` so the
/// custody metadata checks see a private directory, not a shared one.
fn bare(root: &Path, child: &str) {
    let path = root.join(".swarm").join(child);
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            git.env_remove(key);
        }
    }
    let result = git
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "init.templateDir=", "init", "--bare"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(result.status.success());
}

/// Seed the destination's promotion target with a real OLD object so the v1
/// proposal grammar accepts the fixture commit call.
fn seed_old(root: &Path, child: &str, ref_name: &str) -> String {
    let path = root.join(".swarm").join(child);
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            git.env_remove(key);
        }
    }
    git.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@invalid");
    let commit = git
        .args(["--git-dir", path.to_str().unwrap(), "commit-tree"])
        .arg("4b825dc642cb6eb9a060e54bf8d69288fbee4904")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin
                .as_mut()
                .expect("piped stdin")
                .write_all(b"fixture old\n")?;
            c.wait_with_output()
        })
        .unwrap();
    assert!(commit.status.success());
    let oid = String::from_utf8(commit.stdout).unwrap().trim().to_owned();
    let update = Command::new("git")
        .args(["--git-dir", path.to_str().unwrap(), "update-ref", ref_name, &oid])
        .output()
        .unwrap();
    assert!(update.status.success());
    oid
}

/// Full owned fixture set for one CLI promotion run: the actual native project
/// (writable, Trust applied, plan scope read), a fresh service (intents +
/// promotions journals + provisioned declaration + bare child holding the OLD
/// reference), the qualified transfer already consumed (candidate imported,
/// no ref effect) and the JSON document for the requested operation. All
/// owners must be explicitly closed by the caller.
struct Owned {
    project_path: PathBuf,
    project: RootStore,
    _service_dir: tempfile::TempDir,
    service: RootStore,
    work: String,
    candidate: String,
    /// Seeded OLD OID (the agreement beneficiary and fencing reference).
    old: String,
    /// Provisioned repository binding id, for rebuilding the exact agreement
    /// resource `fixture-project/{repository_id}/refs/heads/release/{candidate}`.
    repository_id: String,
    trust_revision: i64,
    scope: Scope,
    document: Vec<u8>,
}

fn owned(operation: &str) -> Owned {
    let (project_path, project, work, candidate) = project();
    project
        .trust("config-apply", &effect_config(&project_path), "")
        .unwrap_or_else(|e| panic!("explicit fixture config refused: {}", e.code()));
    // The applied configuration advanced the Trust revision; the signed grant
    // and attributed context must both bind the actual post-configuration one.
    let trust_revision = current_trust_revision(&project_path);
    let fixture_scope = scope(&project_path, &work);
    let (service_dir, service) = service();
    service
        .paea_initialize_git_intents("fixture-project", PIN)
        .unwrap();
    service
        .paea_initialize_git_promotions("fixture-project", PIN)
        .unwrap();
    bare(service_dir.path(), "bare");
    let binding = service
        .paea_provision_git_repository(&project, &work, "bare", PIN)
        .unwrap();
    let repository_id = binding.repository_id().to_owned();
    drop(binding);
    let old = seed_old(service_dir.path(), "bare", "refs/heads/release");
    // The commit path revalidates the captured agreement at last use; every
    // commit expectation in this harness seeds a fresh compliant one for the
    // exact promotion resource (seeded OLD OID = recipe beneficiary).
    let agreement_resource = format!(
        "fixture-project/{repository_id}/refs/heads/release/{candidate}"
    );
    seed_agreement(&project, &old, &agreement_resource);
    let proposal = serde_json::to_vec(&json!({
        "proposal":{"schema_version":1,"request_id":"promote-cli-fixture","action":{"kind":"repository.promote","repository_id":repository_id,"target_ref":"refs/heads/release","expected_old_oid":old,"candidate_oid":candidate}},
        "context":{"project_id":"fixture-project","principal_id":"operator","instance_id":"fixture-instance","mandate_id":"fixture-mandate","mandate_revision":1,"policy_revision":trust_revision,"policy_digest":"aa".repeat(32),"tool_manifest_digest":"bb".repeat(32),"sources":[{"source_id":"fixture-source","version":"1","digest":"cc".repeat(32),"integrity":2,"confidentiality_labels":[]}]}
    }))
    .unwrap();
    // Real business order: the qualified transfer imports the exact candidate
    // pack before any promotion, or Git refuses the ref write with a
    // nonexistent object. The transfer runs through the delivered public CLI
    // two-phase `paea transfer-call` operation on the one designated binary
    // (see `delivered_binary`, re-hashed at each spawn) with the exact
    // permission-provisioning and fixture-enrollment pattern of the transfer
    // harness (`tests/paea_transfer.rs`), never through a direct engine
    // library call. The receipt names the exact imported candidate.
    let receipt = invoke_transfer_via_delivered_cli(
        &project_path,
        service_dir.path(),
        &work,
        &fixture_scope,
        trust_revision,
        &proposal,
    );
    assert_eq!(receipt["schema_version"], 2);
    assert_eq!(receipt["candidate"], candidate);
    assert!(receipt.get("pack_sha256").is_none());
    assert!(receipt["pack_bytes"].as_u64().unwrap() > 0);
    let decoded =
        swarm_engine::decode_paea_git_transfer_receipt(&serde_json::to_vec(&receipt).unwrap())
            .unwrap();
    assert_eq!(decoded.schema_version, 2);
    assert_eq!(decoded.surface, swarm_engine::PaeaGitTransferReceiptSurface::Cli);
    assert_eq!(decoded.pack_digest.hex().len(), 128);
    Owned {
        project_path,
        project,
        _service_dir: service_dir,
        service,
        work,
        old: old.clone(),
        repository_id,
        candidate,
        trust_revision,
        scope: fixture_scope,
        document: proposal,
    }
}

/// Full two-phase invocation with real out-of-band provisioning: the prepared
/// event names the exact permission, the fixture mints it into a declaration,
/// then the frame answers with the fixture pin. `bad_frame` replaces the frame
/// with a wrong header. The provisioned grant binds the preparation-time Trust
/// revision and nothing mutates the current state inside the window.
fn invoke_with_provisioning(
    owned: &Owned,
    operation: &str,
    bad_frame: bool,
) -> (std::process::ExitStatus, String, String) {
    invoke_between(owned, operation, bad_frame, owned.trust_revision, &|| {})
}

/// Same real two-phase invocation with the provisioning window explicitly
/// open: `between` runs after the public prepared event and before the private
/// frame, while the CLI process holds both prepared physical witnesses and no
/// reservation, mirroring an out-of-band change of the current authority. The
/// provisioned grant binds the explicitly supplied current Trust revision, not
/// the preparation-time one; no other parameter changes.
fn invoke_between(
    owned: &Owned,
    operation: &str,
    bad_frame: bool,
    revision: i64,
    between: &dyn Fn(),
) -> (std::process::ExitStatus, String, String) {
    invoke_with(owned, operation, bad_frame, revision, between, delivered_binary())
}

/// `delivered_chain` variant: the two-phase invocation runs on an explicit CLI
/// binary selected by `delivered_binary()`, so transfer preparation frames and
/// both guarded promotion calls exercise one externally designated executable
/// instead of the cargo-launched one. Re-verification of the binary hash at
/// each preparation spawn keeps the whole window bound to the same bytes.
///
/// `delivered_transfer` variant: the same two-phase consumption shape, run
/// against the transfer operation's prepared event and grammar instead of the
/// promotion one (event name, operation label and stdio shape differ); used by
/// `owned()` so the composed chain's transfer step exercises the exact public
/// CLI `paea transfer-call` contract on the designated binary.
fn invoke_with(
    owned: &Owned,
    operation: &str,
    bad_frame: bool,
    revision: i64,
    between: &dyn Fn(),
    mut command: Command,
) -> (std::process::ExitStatus, String, String) {
    let service_dir = owned._service_dir.path();
    let input = service_dir.join("promote-request.json");
    fs::write(&input, &owned.document).unwrap();
    let declaration_dir = service_dir.join("operator-declaration");
    fs::create_dir_all(&declaration_dir).unwrap();
    fs::set_permissions(&declaration_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = declaration_dir.join("declaration.json");
    let mut child = command
        .args([
            "--root",
            service_dir.to_str().unwrap(),
            "--json",
            "paea",
            "promote-call",
            operation,
            service_dir.to_str().unwrap(),
            owned.project_path.to_str().unwrap(),
            &owned.work,
            "bare",
            PIN,
            declaration.to_str().unwrap(),
            "--input",
            input.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    let read = stdout.read_line(&mut first).unwrap();
    if read == 0 {
        let output = child.wait_with_output().unwrap();
        return (
            output.status,
            String::new(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        );
    }
    let prepared: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(prepared["event"], "paea-promote-prepared");
    assert_eq!(prepared["authority"], false);
    assert_eq!(prepared["restart_reusable"], false);
    assert_eq!(prepared["operation"], operation);
    let permission: swarm_identity_contract::Permission =
        serde_json::from_value(prepared["permission"].clone()).unwrap();
    between();
    let f = fixture::Fixture::build_for_trust(permission, owned.scope.clone(), revision);
    if !bad_frame {
        fs::copy(&f.path, &declaration).unwrap();
        fs::set_permissions(&declaration, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let packet = if bad_frame {
        b"wrong-header\n".to_vec()
    } else {
        let mut packet = format!("swarm-trust-source-v1\n{}\n", f.pin).into_bytes();
        packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
        packet
    };
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!String::from_utf8_lossy(&output.stderr)
        .contains("STARTUP_FIXTURE_PASSWORD"));
    f.close();
    (
        output.status,
        rest,
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// Run the qualified transfer of the composed chain through the delivered
/// public CLI `paea transfer-call` two-phase operation on the one designated
/// binary (`delivered_binary()`, whose SHA-256 is re-proven at this spawn),
/// reusing the exact permission-provisioning and fixture-enrollment pattern of
/// the transfer harness (`tests/paea_transfer.rs::invoke_with_provisioning`):
/// the prepared `paea-transfer-prepared` event names the exact permission, the
/// fixture mints it into a declaration, then the frame answers with the
/// fixture pin and password. Inputs: the owned project path (already opened
/// writable and Trust-configured by `owned()`), the fresh service root path
/// (already initialized and provisioned), the retained fixture work id, the
/// fixture plan scope and the current Trust revision to bind the grant to, and
/// the exact promotion request document whose `{proposal, context}` form feeds
/// the transfer's strict input grammar. Output: the parsed
/// `paea-transfer-result` v2 receipt (schema_version, candidate, pack_bytes, pack_digest). No
/// library transfer call happens here; every refusal propagates as a panic
/// with the CLI stderr so a blocked chain cannot silently fall back.
///
/// Returns the parsed receipt; panics on any CLI refusal (checked exits and
/// event/field assertions), so callers see the exact stderr cause.
fn invoke_transfer_via_delivered_cli(
    project_path: &Path,
    service_dir: &Path,
    work: &str,
    fixture_scope: &Scope,
    trust_revision: i64,
    document: &[u8],
) -> Value {
    let input = service_dir.join("transfer-request.json");
    fs::write(&input, document).unwrap();
    let declaration_dir = service_dir.join("operator-declaration");
    fs::create_dir_all(&declaration_dir).unwrap();
    fs::set_permissions(&declaration_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = declaration_dir.join("declaration.json");
    let mut child = delivered_binary()
        .args([
            "--root",
            service_dir.to_str().unwrap(),
            "--json",
            "paea",
            "transfer-call",
            service_dir.to_str().unwrap(),
            project_path.to_str().unwrap(),
            work,
            "bare",
            PIN,
            "transfer-pack",
            declaration.to_str().unwrap(),
            "--input",
            input.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    let read = stdout.read_line(&mut first).unwrap();
    if read == 0 {
        let output = child.wait_with_output().unwrap();
        panic!(
            "delivered CLI transfer preparation produced no event: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let prepared: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(prepared["event"], "paea-transfer-prepared");
    assert_eq!(prepared["authority"], false);
    assert_eq!(prepared["restart_reusable"], false);
    assert_eq!(prepared["operation"], "reconcile");
    let permission: swarm_identity_contract::Permission =
        serde_json::from_value(prepared["permission"].clone()).unwrap();
    let f = fixture::Fixture::build_for_trust(permission, fixture_scope.clone(), trust_revision);
    fs::copy(&f.path, &declaration).unwrap();
    fs::set_permissions(&declaration, fs::Permissions::from_mode(0o600)).unwrap();
    let mut packet = format!("swarm-trust-source-v1\n{}\n", f.pin).into_bytes();
    packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!rest.contains("STARTUP_FIXTURE_PASSWORD"));
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(!stderr.contains("STARTUP_FIXTURE_PASSWORD"));
    f.close();
    assert!(
        output.status.success(),
        "delivered CLI transfer refused: {stderr}"
    );
    serde_json::from_str(rest.trim()).unwrap()
}

/// Real authority consumes one exact commit through the CLI: the durable
/// intent is reserved, the reference is created at the candidate under OLD
/// fencing and the effect row is recorded. No frame secret ever escapes.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn promote_call_cli_commits_once_and_records_effect() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "paea-promote-result");
    assert_eq!(reply["outcome"], "recorded");
    assert_eq!(reply["replayed"], false);
    assert_eq!(reply["target_ref"], "refs/heads/release");
    assert_eq!(reply["new_oid"], owned.candidate);
    // The actual bare reference now names the candidate.
    let refs = Command::new("git")
        .args([
            "--git-dir",
            owned._service_dir.path().join(".swarm/bare").to_str().unwrap(),
            "rev-parse",
            "--verify",
            "refs/heads/release",
        ])
        .output()
        .unwrap();
    assert!(refs.status.success());
    assert_eq!(
        String::from_utf8(refs.stdout).unwrap().trim(),
        owned.candidate
    );
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// Reconciliation before any commit reports the current direct ref and no
/// journaled effect through the CLI. The reference stays at its seeded OID.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn promote_call_cli_reconciles_before_commit_reports_not_committed() {
    let _root = shared_project_root_guard();
    let owned = owned("reconcile");
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "reconcile", false);
    assert!(status.success(), "stderr: {stderr}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "paea-promote-result");
    assert_eq!(reply["outcome"], "reconciled");
    assert_eq!(reply["target_ref"], "refs/heads/release");
    assert_eq!(reply.get("recorded_effect"), Some(&Value::Null));
    assert!(reply["intent_id"].as_str().unwrap().len() == 64);
    // Reconciliation reports the real direct ref without changing it.
    let refs = Command::new("git")
        .args([
            "--git-dir",
            owned._service_dir.path().join(".swarm/bare").to_str().unwrap(),
            "rev-parse",
            "--verify",
            "refs/heads/release",
        ])
        .output()
        .unwrap();
    assert!(refs.status.success());
    let current_oid = String::from_utf8(refs.stdout).unwrap();
    assert_eq!(reply["observed_oid"].as_str(), Some(current_oid.trim()));
    assert_eq!(current_oid.trim(), owned.old);
    assert_ne!(current_oid.trim(), owned.candidate);
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// One composed real chain on the same owned roots and candidate: the
/// qualified transfer imports the exact candidate, the guarded CLI promotion
/// commits it under OLD fencing, an identical CLI promotion call replays the
/// same durable intent without a second publication, and the public read-only
/// `reconcile-effects` CLI on a separate fresh ledger reports exactly one
/// verified Git effect bound to that intent. Test-environment composition
/// only: the agent identity is the existing explicitly simulated fixture, no
/// UID separation, human presence or accepted service is proven.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn promote_call_cli_chain_transfer_promote_replay_reconcile_once() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    // --- Step 1: guarded CLI promotion commits the transferred candidate. ---
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let first: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(first["event"], "paea-promote-result");
    assert_eq!(first["outcome"], "recorded");
    assert_eq!(first["replayed"], false);
    assert_eq!(first["target_ref"], "refs/heads/release");
    assert_eq!(first["new_oid"], owned.candidate);
    let first_intent = first["intent_id"].as_str().unwrap().to_owned();
    assert_eq!(first_intent.len(), 64);
    let first_digest = first["action_digest"].as_str().unwrap().to_owned();
    // The actual bare reference now names the exact transferred candidate.
    let observed = |dir: &Path| {
        let refs = Command::new("git")
            .args([
                "--git-dir",
                dir.join(".swarm/bare").to_str().unwrap(),
                "rev-parse",
                "--verify",
                "refs/heads/release",
            ])
            .output()
            .unwrap();
        assert!(refs.status.success());
        String::from_utf8(refs.stdout).unwrap().trim().to_owned()
    };
    assert_eq!(observed(owned._service_dir.path()), owned.candidate);
    // --- Step 2: identical CLI promotion replays one durable intent. ---
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let replay: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(replay["event"], "paea-promote-result");
    assert_eq!(replay["outcome"], "recorded");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["intent_id"], first["intent_id"]);
    assert_eq!(replay["action_digest"], first["action_digest"]);
    assert_eq!(replay["new_oid"], owned.candidate);
    // The reference never moved: no second publication occurred.
    assert_eq!(observed(owned._service_dir.path()), owned.candidate);
    // --- Step 3: public read-only CLI reconciliation on a separate ledger. ---
    // Declaration-bearing ledger: private fallback area (see `service`).
    let ledger_dir = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    fs::set_permissions(ledger_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    RootStore::initialize(ledger_dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let report_raw = Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .args([
            "paea",
            "reconcile-effects",
            ledger_dir.path().to_str().unwrap(),
            "--json",
            "--root",
            owned._service_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        report_raw.status.success(),
        "{}",
        String::from_utf8_lossy(&report_raw.stderr)
    );
    assert!(report_raw.stderr.is_empty());
    let report: Value = serde_json::from_slice(&report_raw.stdout).unwrap();
    assert_eq!(report["schema_version"], 1);
    // The fresh separate ledger has no settlement journal: explicit state.
    assert_eq!(report["settlement"]["state"], "uninitialized");
    // The Git journal holds exactly one effect, the verified chain effect.
    assert_eq!(report["git"]["state"], "consistent");
    assert_eq!(report["git"]["effectCount"], 1);
    assert_eq!(report["git"]["findings"][0]["intent_id"], first_intent);
    assert_eq!(report["git"]["findings"][0]["action_digest"], first_digest);
    assert_eq!(
        report["git"]["findings"][0]["verified"],
        true,
        "unexpected refusals: {:?}",
        report["git"]["findings"][0]["refusals"]
    );
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// One composed real chain through one externally designated delivered binary
/// (see `delivered_binary`): the qualified transfer importing the exact
/// candidate through the public CLI `paea transfer-call` two-phase operation
/// (see `invoke_transfer_via_delivered_cli`), the guarded CLI
/// promotion committing it under OLD fencing, an identical promotion call
/// replaying the same durable intent without a second publication, and the
/// public read-only `reconcile-effects` CLI on a separate fresh ledger
/// reporting exactly one verified Git effect. Every process spawn of this
/// chain — the transfer, both promotion
/// preparations and the reconciliation — targets the one designated binary,
/// whose SHA-256 is re-proven at each spawn. Test-environment composition
/// only: the agent identity is the existing explicitly simulated fixture, no
/// UID separation, human presence, accepted service or delivery provenance is
/// proven here; without `SWARM_PAEA_DELIVERED_BIN` the chain runs on the
/// cargo-launched binary exactly as before.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn delivered_chain_transfer_promote_replay_reconcile_once() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    // --- Step 1: guarded CLI promotion commits the transferred candidate. ---
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let first: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(first["event"], "paea-promote-result");
    assert_eq!(first["outcome"], "recorded");
    assert_eq!(first["replayed"], false);
    assert_eq!(first["target_ref"], "refs/heads/release");
    assert_eq!(first["new_oid"], owned.candidate);
    let first_intent = first["intent_id"].as_str().unwrap().to_owned();
    assert_eq!(first_intent.len(), 64);
    let first_digest = first["action_digest"].as_str().unwrap().to_owned();
    let observed = |dir: &Path| {
        let refs = Command::new("git")
            .args([
                "--git-dir",
                dir.join(".swarm/bare").to_str().unwrap(),
                "rev-parse",
                "--verify",
                "refs/heads/release",
            ])
            .output()
            .unwrap();
        assert!(refs.status.success());
        String::from_utf8(refs.stdout).unwrap().trim().to_owned()
    };
    assert_eq!(observed(owned._service_dir.path()), owned.candidate);
    // --- Step 2: identical CLI promotion replays one durable intent. ---
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let replay: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(replay["event"], "paea-promote-result");
    assert_eq!(replay["outcome"], "recorded");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["intent_id"], first["intent_id"]);
    assert_eq!(replay["action_digest"], first["action_digest"]);
    assert_eq!(replay["new_oid"], owned.candidate);
    assert_eq!(observed(owned._service_dir.path()), owned.candidate);
    // --- Step 3: public read-only CLI reconciliation on a separate ledger. ---
    // Declaration-bearing ledger: private fallback area (see `service`).
    let ledger_dir = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    fs::set_permissions(ledger_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    RootStore::initialize(ledger_dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let mut command = delivered_binary();
    let report_raw = command
        .args([
            "paea",
            "reconcile-effects",
            ledger_dir.path().to_str().unwrap(),
            "--json",
            "--root",
            owned._service_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        report_raw.status.success(),
        "{}",
        String::from_utf8_lossy(&report_raw.stderr)
    );
    assert!(report_raw.stderr.is_empty());
    let report: Value = serde_json::from_slice(&report_raw.stdout).unwrap();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["settlement"]["state"], "uninitialized");
    assert_eq!(report["git"]["state"], "consistent");
    assert_eq!(report["git"]["effectCount"], 1);
    assert_eq!(report["git"]["findings"][0]["intent_id"], first_intent);
    assert_eq!(report["git"]["findings"][0]["action_digest"], first_digest);
    assert_eq!(
        report["git"]["findings"][0]["verified"],
        true,
        "unexpected refusals: {:?}",
        report["git"]["findings"][0]["refusals"]
    );
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// A wrong frame refuses without any preparation consumption and without any
/// business mutation; the roots stay independently closed and Trust state is
/// unchanged.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn promote_call_cli_refuses_bad_frame_without_consumption() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    let before = fs::read(owned.project_path.join(".swarm/trust-actions.json")).unwrap();
    let (status, rest, stderr) = invoke_with_provisioning(&owned, "commit", true);
    assert!(!status.success());
    assert!(rest.is_empty(), "unexpected stdout: {rest}");
    assert!(
        stderr.contains("paea-promote-call-frame"),
        "stderr: {stderr}"
    );
    let after = fs::read(owned.project_path.join(".swarm/trust-actions.json")).unwrap();
    assert_eq!(before, after);
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// One real revocation window between the guarded CLI preparation and its
/// consumption: after the public prepared event (witnesses held, no
/// reservation), the operator performs the supported public Trust
/// configuration change `config-apply` on the project through the library,
/// disabling the effect identity; this advances the current Trust revision.
/// The still-signed grant then refuses twice under current storage state —
/// `paea-git-promote-trust-revision` for the preparation-time revision and,
/// with a revision-matched grant, `paea-git-promote-effect-role` for the
/// disabled effect identity — with no Git process, no reference change and no
/// durable effect line. After the public restore configuration the explicitly
/// re-provisioned current grant consumes the same prepared call exactly once:
/// `recorded`, replayed=false, the reference at the candidate and exactly one
/// durable effect. Authority stays the explicit simulated fixture; no UID
/// separation, human presence or accepted service is proven.
#[test]
#[ignore = "requires explicit retained native source fixture"]
fn promote_call_cli_revoked_current_authority_refuses_without_effect_then_recovers() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    // Evidence witnesses taken before any revocation window.
    let trust_state = |root: &Path| {
        let value: Value =
            serde_json::from_slice(&fs::read(root.join(".swarm/trust-actions.json")).unwrap())
                .unwrap();
        value["revision"].as_i64().unwrap()
    };
    let read_ref = |owned: &Owned| -> String {
        let refs = Command::new("git")
            .args([
                "--git-dir",
                owned
                    ._service_dir
                    .path()
                    .join(".swarm/bare")
                    .to_str()
                    .unwrap(),
                "rev-parse",
                "--verify",
                "refs/heads/release",
            ])
            .output()
            .unwrap();
        assert!(refs.status.success());
        String::from_utf8(refs.stdout).unwrap().trim().to_owned()
    };
    // Before promotion the reference holds the seeded OLD object, not the
    // candidate; every refusal witness compares against this observed start.
    let old_ref = read_ref(&owned);
    assert_ne!(old_ref, owned.candidate);
    let assert_ref = |owned: &Owned, expected: &str| assert_eq!(read_ref(owned), expected);
    let effects = |service_dir: &Path| -> i64 {
        let db = rusqlite::Connection::open_with_flags(
            service_dir.join(".swarm/state.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let n = db
            .query_row(
                "SELECT count(*) FROM paea_git_promote_effects",
                [],
                |r| r.get(0),
            )
            .unwrap();
        db.close().unwrap();
        n
    };
    let effects_before = effects(&owned._service_dir.path());
    assert_eq!(effects_before, 0);
    // Snapshot the configured identity set so the revocation disables the
    // effect mapping and the restore applies the identical set enabled again,
    // both through the same supported public configuration operation.
    let view: Value = serde_json::from_slice(
        &owned.project.trust("show", b"{}", "").unwrap().bytes,
    )
    .unwrap();
    let mut identities = view["identities"].clone();
    for id in identities.as_array_mut().unwrap() {
        if id["enrollment_principal"].is_null() {
            id["token"] = format!("fixture-{}-token", id["subject"].as_str().unwrap()).into();
        }
    }
    let restored = identities.clone();
    for id in identities.as_array_mut().unwrap() {
        if id["subject"] == "enrolled-effect" {
            id["disabled"] = true.into();
        }
    }
    let revision_before = current_trust_revision(&owned.project_path);
    // The event id binds the revision it applies to, matching the established
    // transfer-harness pattern: each run on the retained root creates fresh
    // events, never a conflicting replay of an older retained fingerprint.
    let change = |event: &str, revision: i64, ids: &Value| {
        serde_json::to_vec(&json!({
            "schema_version":1,
            "event_id":format!("{event}-{revision}"),
            "expected_revision":revision,
            "reason":"Explicit fixture current-authority change",
            "policy":view["policy"],
            "identities":ids
        }))
        .unwrap()
    };
    // --- Window 1: revocation between preparation and consumption. ---
    let (status, rest, stderr) = invoke_between(&owned, "commit", false, owned.trust_revision, &|| {
        let applied: Value = serde_json::from_slice(
            &owned
                .project
                .trust(
                    "config-apply",
                    &change("promote-cli-revoke-effect", revision_before, &identities),
                    "",
                )
                .unwrap()
                .bytes,
        )
        .unwrap();
        assert_eq!(applied["revision"], revision_before + 1);
    });
    assert!(!status.success());
    assert!(rest.is_empty(), "unexpected stdout: {rest}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["failure"]["code"], "paea-git-promote-action");
    assert!(
        error["failure"]["causes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|cause| cause == "paea-git-promote-trust-revision"),
        "unexpected causes: {:?}",
        error["failure"]["causes"]
    );
    // Refusal left no current change beyond the explicit revocation itself.
    assert_eq!(current_trust_revision(&owned.project_path), revision_before + 1);
    assert_eq!(read_ref(&owned), old_ref);
    assert_eq!(effects(&owned._service_dir.path()), effects_before);
    // --- Window 2: same revoked current state with a revision-matched grant. ---
    let revoked_revision = revision_before + 1;
    let (status, rest, stderr) =
        invoke_between(&owned, "commit", false, revoked_revision, &|| {});
    assert!(!status.success());
    assert!(rest.is_empty(), "unexpected stdout: {rest}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["failure"]["code"], "paea-git-promote-action");
    assert!(
        error["failure"]["causes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|cause| cause == "paea-git-promote-effect-role"),
        "unexpected causes: {:?}",
        error["failure"]["causes"]
    );
    assert_eq!(current_trust_revision(&owned.project_path), revoked_revision);
    assert_eq!(read_ref(&owned), old_ref);
    assert_eq!(effects(&owned._service_dir.path()), effects_before);
    // --- Legitimate recovery: public restore, then one exact consumption. ---
    let applied: Value = serde_json::from_slice(
        &owned
            .project
            .trust(
                "config-apply",
                &change("promote-cli-restore-effect", revoked_revision, &restored),
                "",
            )
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(applied["revision"], revoked_revision + 1);
    let restored_revision = current_trust_revision(&owned.project_path);
    // Last-use agreement freshness: the agreement seeded by owned() binds
    // revision_before and is void at the current restored revision after the
    // two public revision changes. The legitimate recovery commit therefore
    // consumes a freshly linked agreement for the exact promotion resource,
    // produced by the same real mandate/request/approve chain — never a
    // bypass of the paea-git-promote-agreement-stale guard.
    let recovery_resource = format!(
        "fixture-project/{}/refs/heads/release/{}",
        owned.repository_id, owned.candidate
    );
    seed_agreement(&owned.project, &owned.old, &recovery_resource);
    let (status, rest, stderr) =
        invoke_between(&owned, "commit", false, restored_revision, &|| {});
    assert!(status.success(), "stderr: {stderr}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "paea-promote-result");
    assert_eq!(reply["outcome"], "recorded");
    assert_eq!(reply["replayed"], false);
    assert_eq!(reply["target_ref"], "refs/heads/release");
    assert_eq!(reply["new_oid"], owned.candidate);
    assert_eq!(reply["intent_id"].as_str().unwrap().len(), 64);
    assert_eq!(current_trust_revision(&owned.project_path), restored_revision);
    assert_eq!(effects(&owned._service_dir.path()), effects_before + 1);
    assert_eq!(read_ref(&owned), owned.candidate);
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}

/// Fictitious payment document for the composed second-domain settlement
/// invocation: the retained canonical example, unchanged producer bytes.
fn payment_document() -> Vec<u8> {
    let raw: &[u8] = include_bytes!("../../../../web/paea-examples/v1/payment-document.json");
    raw.to_vec()
}

/// Read the single durable settlement effect's exact columns through a
/// separately opened read-only DB; producer bytes, never a harness-invented
/// shape. `None` proves the row is absent rather than assuming it.
fn settlement_effect(
    ledger_dir: &Path,
) -> Option<(String, String, String, String)> {
    let db = rusqlite::Connection::open_with_flags(
        ledger_dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let row = db
        .query_row(
            "SELECT intent_id,invoice_id,action_digest,receipt FROM paea_settlement_effects",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();
    db.close().unwrap();
    row
}

/// Count the ledger's durable settlement effect rows through a separately
/// opened read-only DB. Errors refuse the check instead of becoming a count.
fn settlement_effect_count(ledger_dir: &Path) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        ledger_dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let n = db
        .query_row("SELECT count(*) FROM paea_settlement_effects", [], |r| {
            r.get(0)
        })
        .unwrap();
    db.close().unwrap();
    n
}

/// Count the service's durable Git promotion effect rows through a separately
/// opened read-only DB. Errors refuse the check instead of becoming a count.
fn git_effect_count(service_dir: &Path) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        service_dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let n = db
        .query_row("SELECT count(*) FROM paea_git_promote_effects", [], |r| {
            r.get(0)
        })
        .unwrap();
    db.close().unwrap();
    n
}

/// Full two-phase settlement invocation with the provisioning window open: the
/// same project/Trust roots as the Git promotion harness, its own fresh
/// provisioned ledger, the preparation-time `revision` in the signed grant,
/// and the explicit `between` window after the public prepared event. Outputs:
/// exit status, stdout after the prepared event, stderr. Motif of
/// `tests/paea_settlement_delivered.rs::invoke_between` on this harness's roots.
fn invoke_settlement_between(
    owned: &Owned,
    ledger_dir: &Path,
    document: &[u8],
    revision: i64,
    between: &dyn Fn(),
) -> (std::process::ExitStatus, String, String) {
    let project_dir = owned.project_path.clone();
    let input = ledger_dir.join("settlement-request.json");
    fs::write(&input, document).unwrap();
    let declaration_dir = ledger_dir.join("operator-declaration");
    fs::create_dir_all(&declaration_dir).unwrap();
    fs::set_permissions(&declaration_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = declaration_dir.join("declaration.json");
    let args = [
        "--json",
        "paea",
        "settlement-call",
        "commit",
        project_dir.to_str().unwrap(),
        ledger_dir.to_str().unwrap(),
        declaration.to_str().unwrap(),
        "--input",
        input.to_str().unwrap(),
    ];
    println!("composed-settlement-argv {}", args.join(" "));
    let mut child = delivered_binary()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    let read = stdout.read_line(&mut first).unwrap();
    if read == 0 {
        let output = child.wait_with_output().unwrap();
        return (
            output.status,
            String::new(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        );
    }
    let prepared: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(prepared["event"], "paea-settlement-prepared");
    assert_eq!(prepared["service"], "payment.settle");
    assert_eq!(prepared["operation"], "commit");
    assert_eq!(prepared["authority"], false);
    assert_eq!(prepared["restart_reusable"], false);
    let permission: swarm_identity_contract::Permission =
        serde_json::from_value(prepared["permission"].clone()).unwrap();
    between();
    let f = fixture::Fixture::build_for_trust(permission, owned.scope.clone(), revision);
    fs::copy(&f.path, &declaration).unwrap();
    fs::set_permissions(&declaration, fs::Permissions::from_mode(0o600)).unwrap();
    let mut packet = format!("swarm-trust-source-v1\n{}\n", f.pin).into_bytes();
    packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!String::from_utf8_lossy(&output.stderr)
        .contains("STARTUP_FIXTURE_PASSWORD"));
    f.close();
    (
        output.status,
        rest,
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// One composed two-domain decision-order scenario over the SAME project Trust
/// authority, without any agent clock: a legitimate Git promotion preparation
/// and a legitimate settlement preparation both hold live prepared witnesses
/// at the SAME current Trust revision, then the supported public Trust change
/// `config-apply` advances the current revision while both windows are open.
/// The stale Git preparation is consumed first and must refuse through the
/// exact `paea-git-promote-trust-revision` recheck BEFORE any publication: no
/// Git reference change, no durable Git effect. The stale settlement
/// preparation is then consumed and must refuse through the exact
/// `paea-settlement-trust-revision` recheck BEFORE any ledger effect. After
/// the public restore configuration, fresh legitimate preparations consume
/// exactly once per domain: the Git reference moves to the exact candidate
/// under OLD fencing with exactly one durable Git effect, and the ledger
/// records exactly one durable settlement effect bound to the provisioned
/// debt terms; the public read-only `paea reconcile-effects` CLI on the
/// service root then reports BOTH journals consistent with exactly one
/// verified finding each, bound to the recorded intents. The decision order is
/// logical, not temporal: each refusal's exact cause is decided by the current
/// storage state at its own consumption, and no cross-service atomicity or
/// global ordering between the two domains is claimed or exercised. The
/// pre-existing single-domain witnesses are
/// `promote_call_cli_revoked_current_authority_refuses_without_effect_then_recovers`
/// (Git) and
/// `delivered_settlement_revoked_current_authority_refuses_without_effect_then_recovers`
/// (settlement), run by their own recipes. Fixture authority only, same-UID,
/// fictitious SQLite and fixture Git: no UID separation, human presence, real
/// payment, accepted service or delivery provenance is proven here; without
/// `SWARM_PAEA_DELIVERED_BIN` every spawn runs the cargo-launched binary.
#[test]
#[ignore = "guarded full-root composed two-domain scenario; run explicitly via its recipe"]
fn composed_git_settlement_stale_preparations_refuse_then_fresh_recover() {
    let _root = shared_project_root_guard();
    let owned = owned("commit");
    // Declaration-bearing ledger: private fallback area (see `service`).
    let ledger_dir = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    fs::set_permissions(ledger_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let ledger = RootStore::initialize(ledger_dir.path(), &mut SystemEnvironment).unwrap();
    let document = payment_document();
    let (proposal, context) = {
        let doc = swarm_protection_contract::decode_document(&document).unwrap();
        (doc.proposal, doc.context)
    };
    // Documented fixture provisioning path only: the fictitious ledger is
    // provisioned for the document's declared project BEFORE any CLI call.
    ledger
        .paea_initialize_settlement(
            &context.project_id,
            &"0b".repeat(32),
            std::slice::from_ref(&proposal),
        )
        .unwrap();
    let revision_before = current_trust_revision(&owned.project_path);
    assert_eq!(git_effect_count(owned._service_dir.path()), 0);
    assert_eq!(settlement_effect_count(ledger_dir.path()), 0);
    let read_ref = || -> String {
        let refs = Command::new("git")
            .args([
                "--git-dir",
                owned
                    ._service_dir
                    .path()
                    .join(".swarm/bare")
                    .to_str()
                    .unwrap(),
                "rev-parse",
                "--verify",
                "refs/heads/release",
            ])
            .output()
            .unwrap();
        assert!(refs.status.success());
        String::from_utf8(refs.stdout).unwrap().trim().to_owned()
    };
    let old_ref = read_ref();
    assert_ne!(old_ref, owned.candidate);

    // --- Two live legitimate preparations at the SAME current revision. ---
    // Git promotion preparation first: its prepared event is read and held
    // (live child, own declaration path, no frame answered yet).
    let input = owned._service_dir.path().join("promote-request.json");
    fs::write(&input, &owned.document).unwrap();
    let declaration_dir = owned._service_dir.path().join("operator-declaration");
    fs::create_dir_all(&declaration_dir).unwrap();
    fs::set_permissions(&declaration_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let git_declaration = declaration_dir.join("declaration.json");
    let mut git_child = delivered_binary()
        .args([
            "--root",
            owned._service_dir.path().to_str().unwrap(),
            "--json",
            "paea",
            "promote-call",
            "commit",
            owned._service_dir.path().to_str().unwrap(),
            owned.project_path.to_str().unwrap(),
            &owned.work,
            "bare",
            PIN,
            git_declaration.to_str().unwrap(),
            "--input",
            input.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut git_stdout = BufReader::new(git_child.stdout.take().unwrap());
    let mut git_first = String::new();
    let git_read = git_stdout.read_line(&mut git_first).unwrap();
    if git_read == 0 {
        let output = git_child.wait_with_output().unwrap();
        panic!(
            "composed Git preparation produced no event: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let git_prepared: Value = serde_json::from_str(&git_first).unwrap();
    assert_eq!(git_prepared["event"], "paea-promote-prepared");
    assert_eq!(git_prepared["operation"], "commit");
    assert_eq!(git_prepared["authority"], false);
    assert_eq!(git_prepared["restart_reusable"], false);
    let git_permission: swarm_identity_contract::Permission =
        serde_json::from_value(git_prepared["permission"].clone()).unwrap();

    // Settlement preparation second, same current revision, no Trust change in
    // between: both live preparations now hold witnesses at revision_before.
    // The settlement child is spawned and its prepared event read directly so
    // BOTH preparations are simultaneously live before the authority change.
    let settlement_input = ledger_dir.path().join("settlement-request.json");
    fs::write(&settlement_input, &document).unwrap();
    let settlement_declaration_dir = ledger_dir.path().join("operator-declaration");
    fs::create_dir_all(&settlement_declaration_dir).unwrap();
    fs::set_permissions(&settlement_declaration_dir, fs::Permissions::from_mode(0o700))
        .unwrap();
    let settlement_declaration = settlement_declaration_dir.join("declaration.json");
    let settlement_args = [
        "--json",
        "paea",
        "settlement-call",
        "commit",
        owned.project_path.to_str().unwrap(),
        ledger_dir.path().to_str().unwrap(),
        settlement_declaration.to_str().unwrap(),
        "--input",
        settlement_input.to_str().unwrap(),
    ];
    println!("composed-settlement-argv {}", settlement_args.join(" "));
    let mut settlement_child = delivered_binary()
        .args(&settlement_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut settlement_stdout = BufReader::new(settlement_child.stdout.take().unwrap());
    let mut settlement_first = String::new();
    let settlement_read = settlement_stdout.read_line(&mut settlement_first).unwrap();
    if settlement_read == 0 {
        let output = settlement_child.wait_with_output().unwrap();
        panic!(
            "composed settlement preparation produced no event: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let settlement_prepared: Value = serde_json::from_str(&settlement_first).unwrap();
    assert_eq!(settlement_prepared["event"], "paea-settlement-prepared");
    assert_eq!(settlement_prepared["service"], "payment.settle");
    assert_eq!(settlement_prepared["operation"], "commit");
    assert_eq!(settlement_prepared["authority"], false);
    assert_eq!(settlement_prepared["restart_reusable"], false);
    let settlement_permission: swarm_identity_contract::Permission =
        serde_json::from_value(settlement_prepared["permission"].clone()).unwrap();
    // Both live preparations exist at the same current revision; neither
    // ledger nor Git has any durable effect yet.
    assert_eq!(git_effect_count(owned._service_dir.path()), 0);
    assert_eq!(settlement_effect_count(ledger_dir.path()), 0);

    // Provision each preparation's own exact current grant BEFORE the change:
    // the v3 declarations reference the fixtures' own layout directories, so
    // each fixture stays owned until its CLI process has exited.
    let git_fixture = fixture::Fixture::build_for_trust(
        git_permission,
        owned.scope.clone(),
        revision_before,
    );
    fs::copy(&git_fixture.path, &git_declaration).unwrap();
    fs::set_permissions(&git_declaration, fs::Permissions::from_mode(0o600)).unwrap();
    let mut git_packet = format!("swarm-trust-source-v1\n{}\n", git_fixture.pin).into_bytes();
    git_packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
    let settlement_fixture = fixture::Fixture::build_for_trust(
        settlement_permission,
        owned.scope.clone(),
        revision_before,
    );
    fs::copy(&settlement_fixture.path, &settlement_declaration).unwrap();
    fs::set_permissions(&settlement_declaration, fs::Permissions::from_mode(0o600)).unwrap();
    let mut settlement_packet =
        format!("swarm-trust-source-v1\n{}\n", settlement_fixture.pin).into_bytes();
    settlement_packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");

    // --- The supported public Trust change advances the current revision. ---
    let view: Value = serde_json::from_slice(
        &owned.project.trust("show", b"{}", "").unwrap().bytes,
    )
    .unwrap();
    let mut identities = view["identities"].clone();
    for id in identities.as_array_mut().unwrap() {
        if id["enrollment_principal"].is_null() {
            id["token"] = format!("fixture-{}-token", id["subject"].as_str().unwrap()).into();
        }
    }
    let restored = identities.clone();
    for id in identities.as_array_mut().unwrap() {
        if id["subject"] == "enrolled-effect" {
            id["disabled"] = true.into();
        }
    }
    let change = |event: &str, revision: i64, ids: &Value| {
        serde_json::to_vec(&json!({
            "schema_version":1,
            "event_id":format!("{event}-{revision}"),
            "expected_revision":revision,
            "reason":"Explicit fixture composed two-domain order change",
            "policy":view["policy"],
            "identities":ids
        }))
        .unwrap()
    };
    let applied: Value = serde_json::from_slice(
        &owned
            .project
            .trust(
                "config-apply",
                &change("composed-git-settlement-revoke", revision_before, &identities),
                "",
            )
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(applied["revision"], revision_before + 1);
    let revoked_revision = revision_before + 1;

    // --- Window 1: the stale Git preparation refuses before any publication. ---
    git_child
        .stdin
        .take()
        .unwrap()
        .write_all(&git_packet)
        .unwrap();
    let mut git_rest = String::new();
    git_stdout.read_to_string(&mut git_rest).unwrap();
    let git_output = git_child.wait_with_output().unwrap();
    let git_stderr = String::from_utf8_lossy(&git_output.stderr).to_string();
    assert!(!git_rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!git_stderr.contains("STARTUP_FIXTURE_PASSWORD"));
    drop(git_fixture);
    assert!(!git_output.status.success());
    assert!(git_rest.is_empty(), "unexpected stdout: {git_rest}");
    let git_error: Value = serde_json::from_str(git_stderr.trim()).unwrap();
    println!("composed-git-refusal {}", serde_json::to_string(&git_error).unwrap());
    assert_eq!(git_error["failure"]["code"], "paea-git-promote-action");
    assert!(
        git_error["failure"]["causes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|cause| cause == "paea-git-promote-trust-revision"),
        "unexpected causes: {:?}",
        git_error["failure"]["causes"]
    );
    // The refusal left no Git publication and no durable Git effect; the
    // reference still names the seeded OLD object.
    assert_eq!(current_trust_revision(&owned.project_path), revoked_revision);
    assert_eq!(read_ref(), old_ref);
    assert_eq!(git_effect_count(owned._service_dir.path()), 0);

    // --- Window 2: the stale settlement preparation refuses before any effect. ---
    settlement_child
        .stdin
        .take()
        .unwrap()
        .write_all(&settlement_packet)
        .unwrap();
    let mut settlement_rest = String::new();
    settlement_stdout.read_to_string(&mut settlement_rest).unwrap();
    let settlement_output = settlement_child.wait_with_output().unwrap();
    let settlement_stderr = String::from_utf8_lossy(&settlement_output.stderr).to_string();
    assert!(!settlement_rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!settlement_stderr.contains("STARTUP_FIXTURE_PASSWORD"));
    drop(settlement_fixture);
    assert!(!settlement_output.status.success());
    assert!(
        settlement_rest.is_empty(),
        "unexpected stdout: {settlement_rest}"
    );
    let settlement_error: Value = serde_json::from_str(settlement_stderr.trim()).unwrap();
    println!(
        "composed-settlement-refusal {}",
        serde_json::to_string(&settlement_error).unwrap()
    );
    assert_eq!(
        settlement_error["failure"]["code"],
        "paea-settlement-trust-revision"
    );
    // The refusal left no durable ledger effect and no debt mutation.
    assert_eq!(current_trust_revision(&owned.project_path), revoked_revision);
    assert_eq!(settlement_effect_count(ledger_dir.path()), 0);

    // --- Public restore, then fresh legitimate preparations consume exactly
    // once per domain. ---
    let applied: Value = serde_json::from_slice(
        &owned
            .project
            .trust(
                "config-apply",
                &change("composed-git-settlement-restore", revoked_revision, &restored),
                "",
            )
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(applied["revision"], revoked_revision + 1);
    let restored_revision = current_trust_revision(&owned.project_path);
    // The last-use agreement guard (paea-git-promote-agreement-stale) requires
    // a durable approval whose recorded policy revision equals the CURRENT
    // state revision at the exact commit consumption. The agreement seeded by
    // owned() binds revision_before and is void after the two public revision
    // changes, so the fresh legitimate commit needs a freshly linked agreement
    // at the restored revision — the same real mandate/request/approve producer
    // chain on the exact promotion resource, never a guard bypass or a
    // per-test exception.
    let fresh_agreement_resource = format!(
        "fixture-project/{}/refs/heads/release/{}",
        owned.repository_id, owned.candidate
    );
    seed_agreement(&owned.project, &owned.old, &fresh_agreement_resource);
    // Fresh Git preparation at the restored revision, consumed immediately.
    let (git_status, git_rest2, git_stderr2) =
        invoke_between(&owned, "commit", false, restored_revision, &|| {});
    assert!(git_status.success(), "stderr: {git_stderr2}");
    let git_reply: Value = serde_json::from_str(git_rest2.trim()).unwrap();
    assert_eq!(git_reply["event"], "paea-promote-result");
    assert_eq!(git_reply["outcome"], "recorded");
    assert_eq!(git_reply["replayed"], false);
    assert_eq!(git_reply["target_ref"], "refs/heads/release");
    assert_eq!(git_reply["new_oid"], owned.candidate);
    let git_intent = git_reply["intent_id"].as_str().unwrap().to_owned();
    let git_digest = git_reply["action_digest"].as_str().unwrap().to_owned();
    assert_eq!(git_intent.len(), 64);
    // The actual bare reference now names the exact candidate: exactly one
    // publication happened, with exactly one durable Git effect.
    assert_eq!(read_ref(), owned.candidate);
    assert_eq!(git_effect_count(owned._service_dir.path()), 1);

    // Fresh settlement preparation at the restored revision, consumed once.
    let (settlement_status, settlement_rest2, settlement_stderr2) = invoke_settlement_between(
        &owned,
        ledger_dir.path(),
        &document,
        restored_revision,
        &|| {},
    );
    assert!(settlement_status.success(), "stderr: {settlement_stderr2}");
    let settlement_reply: Value = serde_json::from_str(settlement_rest2.trim()).unwrap();
    assert_eq!(settlement_reply["event"], "paea-settlement-result");
    assert_eq!(settlement_reply["outcome"], "recorded");
    assert_eq!(settlement_reply["replayed"], false);
    assert_eq!(settlement_reply["invoice_id"], "invoice-17");
    assert_eq!(settlement_reply["trust_revision"], restored_revision);
    let settlement_intent = settlement_reply["intent_id"].as_str().unwrap().to_owned();
    let settlement_digest = settlement_reply["action_digest"].as_str().unwrap().to_owned();
    // Exactly one durable ledger effect; the provisioned debt terms unchanged.
    assert_eq!(settlement_effect_count(ledger_dir.path()), 1);
    let (row_intent, row_invoice, row_digest, raw_receipt) =
        settlement_effect(ledger_dir.path()).unwrap();
    assert_eq!(row_intent, settlement_intent);
    assert_eq!(row_invoice, "invoice-17");
    assert_eq!(row_digest, settlement_digest);
    let receipt: Value = serde_json::from_str(&raw_receipt).unwrap();
    assert_eq!(receipt["invoice_id"], "invoice-17");
    assert_eq!(receipt["trust_revision"], restored_revision);

    // --- Public read-only reconciliation reports BOTH journals consistent. ---
    let mut command = delivered_binary();
    let report_raw = command
        .args([
            "paea",
            "reconcile-effects",
            ledger_dir.path().to_str().unwrap(),
            "--json",
            "--root",
            owned._service_dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        report_raw.status.success(),
        "{}",
        String::from_utf8_lossy(&report_raw.stderr)
    );
    assert!(report_raw.stderr.is_empty());
    let report: Value = serde_json::from_slice(&report_raw.stdout).unwrap();
    assert_eq!(report["schema_version"], 1);
    // The ledger root's settlement journal: exactly one verified effect.
    assert_eq!(report["settlement"]["state"], "consistent");
    assert_eq!(report["settlement"]["effectCount"], 1);
    assert_eq!(
        report["settlement"]["findings"][0]["intent_id"],
        settlement_intent
    );
    assert_eq!(
        report["settlement"]["findings"][0]["action_digest"],
        settlement_digest
    );
    assert_eq!(
        report["settlement"]["findings"][0]["verified"],
        true,
        "unexpected refusals: {:?}",
        report["settlement"]["findings"][0]["refusals"]
    );
    // The service root's Git journal: exactly one verified effect.
    assert_eq!(report["git"]["state"], "consistent");
    assert_eq!(report["git"]["effectCount"], 1);
    assert_eq!(report["git"]["findings"][0]["intent_id"], git_intent);
    assert_eq!(report["git"]["findings"][0]["action_digest"], git_digest);
    assert_eq!(
        report["git"]["findings"][0]["verified"],
        true,
        "unexpected refusals: {:?}",
        report["git"]["findings"][0]["refusals"]
    );
    ledger.close().unwrap();
    owned.service.close().unwrap();
    owned.project.close().unwrap();
}
