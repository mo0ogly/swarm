//! Lot 53 (P03): `task validation-diagnostics` on stored control results.
//! The binary is run as a separate process on a fixture Root under the
//! repository fixture area, never `/tmp`. Stored results are injected into the
//! Work row by the fixture; no control is configured to run and none must run.
#![cfg(target_os = "linux")]
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use swarm_engine::{RootStore, SystemEnvironment};

/// Private marker stored in every injected control; no output may repeat it.
const PRIVATE: &str = "lot53-private-control-detail";

/// Select the binary under test: the Cargo-built one, or a designated
/// delivered binary (`SWARM_PAEA_DELIVERED_BIN`) whose SHA-256 must equal the
/// mandatory `SWARM_PAEA_DELIVERED_BIN_SHA256` at every spawn. Test-environment
/// selection only; it does not establish how that file was built or installed.
fn binary() -> Command {
    match std::env::var_os("SWARM_PAEA_DELIVERED_BIN") {
        None => Command::new(env!("CARGO_BIN_EXE_swarm-rust")),
        Some(path) => {
            let expected = std::env::var("SWARM_PAEA_DELIVERED_BIN_SHA256")
                .expect("SWARM_PAEA_DELIVERED_BIN_SHA256 must accompany SWARM_PAEA_DELIVERED_BIN");
            let actual = format!("{:x}", Sha256::digest(fs::read(&path).expect("designated delivered binary readable")));
            assert_eq!(actual, expected, "designated delivered binary hash mismatch: {path:?}");
            println!("delivered-binary-witness path={} sha256={actual}", path.to_string_lossy());
            Command::new(path)
        }
    }
}

/// Run the read once. The reader credential variable is removed so the read
/// is the ordinary bare Root read on every machine.
fn diagnostics(root: &Path, work: &str, json: bool) -> Output {
    let mut command = binary();
    command.args(["task", "validation-diagnostics", work, "--root"]).arg(root);
    if json {
        command.arg("--json");
    }
    command.env("LANG", "en_US.UTF-8").env_remove("SWARM_TRUST_TOKEN").output().unwrap()
}

fn request(event: &str, revision: i64, mut fields: Value) -> Vec<u8> {
    fields["schema_version"] = 1.into();
    fields["event_id"] = event.into();
    fields["expected_revision"] = revision.into();
    serde_json::to_vec(&fields).unwrap()
}

/// One stored control result. Its command would create `marker` if anything
/// executed it; identifiers and output carry the private marker.
fn control(name: &str, executed: bool, passed: bool, environment_failure: bool, started_at: &str, marker: &Path) -> Value {
    json!({
        "id": format!("{PRIVATE}-{name}"),
        "command": ["/usr/bin/touch", marker.join(name)],
        "executed": executed, "passed": passed, "environment_failure": environment_failure,
        "exit_code": if passed { 0 } else { 7 },
        "output_sha256": "", "summary": PRIVATE, "review_output": PRIVATE,
        "started_at": started_at, "finished_at": started_at,
    })
}

/// Assert a refused or unavailable read: failure exit, no stdout byte (so no
/// zero counters that could read as "nothing failed"), and a diagnostic.
fn assert_no_summary(output: &Output, case: &str) {
    assert_ne!(output.status.code(), Some(0), "{case}: exit 0");
    assert!(output.stdout.is_empty(), "{case}: wrote a summary: {:?}", String::from_utf8_lossy(&output.stdout));
    assert!(!output.stderr.is_empty(), "{case}: no diagnostic");
    assert!(!String::from_utf8_lossy(&output.stderr).contains(PRIVATE), "{case}: diagnostic disclosed stored detail");
}

/// The read reports each stored state separately and executes nothing.
///
/// A Work with two tasks: one without any stored validation, one whose stored
/// record holds a passed, a failed, an environment-failure, a not-executed
/// and an undeterminable control. Before injection the summary is all zeros:
/// a control without result is not counted as passed. After injection each
/// state has its own counter. No stored command runs (no marker file), no
/// output repeats stored identifiers, commands or diagnostics, and the
/// database bytes are identical before and after the reads. A missing Work,
/// a directory without Root and an unreadable database each fail with empty
/// stdout instead of a zero summary.
///
/// Scope: fixture Root built by this workspace's engine, stored results
/// injected by SQL, bare local reader. This command has no reader identity
/// control; the access refusal exercised here is the operating-system one.
/// Not a qualification of an installed instance.
#[test]
fn stored_control_states_are_reported_separately_without_execution() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!(
        "lot53-validation-diagnostics-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let markers = root.join("markers");
    fs::DirBuilder::new().mode(0o700).create(&markers).unwrap();
    let mut env = SystemEnvironment;
    let mut store = RootStore::initialize(&root, &mut env).unwrap();
    let work = store
        .execute_external("", "work.create", &request("lot53-work", 0, json!({
            "title": "Lot 53 fixture", "objective": "Observe stored results", "scope": "Owned data only", "criteria": ["Read only"]})), &mut env)
        .unwrap().result.work;
    let work = store
        .execute_external(&work.id, "task.add", &request("lot53-task-plain", work.revision, json!({
            "id": "plain", "title": "No stored validation", "deliverable": "report.md", "criteria": ["Proof"]})), &mut env)
        .unwrap().result.work;
    let work = store
        .execute_external(&work.id, "task.add", &request("lot53-task-checked", work.revision, json!({
            "id": "checked", "title": "Stored validation", "deliverable": "report.md", "criteria": ["Proof"]})), &mut env)
        .unwrap().result.work;
    store.close().unwrap();
    let database = root.join(".swarm/state.db");

    // Control absent: nothing recorded, nothing counted as passed.
    let empty = diagnostics(&root, &work.id, true);
    assert_eq!(empty.status.code(), Some(0), "{}", String::from_utf8_lossy(&empty.stderr));
    assert_eq!(
        serde_json::from_slice::<Value>(&empty.stdout).unwrap(),
        json!({"schema_version":1,"passed":0,"failed":0,"environment_failure":0,"not_executed":0,"unknown":0})
    );

    // Explicit fixture injection of stored results into the Work row. The
    // engine's own plan projection is registered so the Work triggers keep
    // the identity plan head consistent with the injected body.
    let db = Connection::open(&database).unwrap();
    swarm_engine::register_identity_plan_projection(&db).unwrap();
    let raw: Vec<u8> = db.query_row("SELECT CAST(body AS BLOB) FROM works WHERE id=?", [&work.id], |r| r.get(0)).unwrap();
    let mut body: Value = serde_json::from_slice(&raw).unwrap();
    let task = body["tasks"].as_array_mut().unwrap().iter_mut().find(|t| t["id"] == "checked").unwrap();
    task["automatic_validation"] = json!({
        "attempt_id": "lot53-attempt", "revision": 1, "candidate_sha": "", "producer_agent_id": "",
        "controller": "lot53-fixture", "policy_digest": "", "receipt": "", "state": "recorded", "reason": "", "at": "2026-12-07T00:00:00Z",
        "controls": [
            control("passed", true, true, false, "2026-12-07T00:00:01Z", &markers),
            control("failed", true, false, false, "2026-12-07T00:00:02Z", &markers),
            control("environment", false, false, true, "2026-12-07T00:00:03Z", &markers),
            control("not-executed", false, false, false, "2026-12-07T00:00:04Z", &markers),
            control("undeterminable", false, false, false, "", &markers),
        ],
    });
    assert_eq!(db.execute("UPDATE works SET body=? WHERE id=?", params![serde_json::to_vec(&body).unwrap(), work.id]).unwrap(), 1);
    drop(db);
    let before = fs::read(&database).unwrap();

    let summary = diagnostics(&root, &work.id, true);
    assert_eq!(summary.status.code(), Some(0), "{}", String::from_utf8_lossy(&summary.stderr));
    assert!(summary.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&summary.stdout).unwrap(),
        json!({"schema_version":1,"passed":1,"failed":1,"environment_failure":1,"not_executed":1,"unknown":1})
    );
    let text = diagnostics(&root, &work.id, false);
    assert_eq!(text.status.code(), Some(0));
    let line = String::from_utf8(text.stdout).unwrap();
    assert_eq!(line.lines().count(), 1);
    assert_eq!(line.matches('1').count(), 5, "{line}");
    for output in [&summary.stdout, line.as_bytes()] {
        let rendered = String::from_utf8_lossy(output);
        assert!(!rendered.contains(PRIVATE) && !rendered.contains("touch") && !rendered.contains("markers"), "{rendered}");
    }
    assert_eq!(fs::read_dir(&markers).unwrap().count(), 0, "a stored control command was executed");
    assert_eq!(fs::read(&database).unwrap(), before, "the read changed the database");

    assert_no_summary(&diagnostics(&root, "lot53-missing", true), "missing Work");
    let no_root = root.join("not-a-root");
    fs::DirBuilder::new().mode(0o700).create(&no_root).unwrap();
    assert_no_summary(&diagnostics(&no_root, &work.id, true), "directory without Root");
    fs::set_permissions(&database, fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = diagnostics(&root, &work.id, true);
    fs::set_permissions(&database, fs::Permissions::from_mode(0o600)).unwrap();
    assert_no_summary(&unreadable, "unreadable database");
    assert_eq!(fs::read_dir(&markers).unwrap().count(), 0);
    assert_eq!(fs::read(&database).unwrap(), before, "a refused read changed the database");

    fs::remove_dir_all(&root).ok();
}
