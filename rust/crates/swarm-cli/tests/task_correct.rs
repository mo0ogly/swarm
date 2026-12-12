#![cfg(target_os = "linux")]
//! Real CLI path of `swarm-rust task correct` / `task correct-withdraw` on an
//! isolated Root: argument mapping to the engine kinds, refusal without effect,
//! and the register state the engine records. No provider is started.
use swarm_engine::{RootStore, SystemEnvironment};

/// Fresh Work with one task whose latest attempt is `a-previous`. No public
/// command creates an attempt without a provider launch, so the attempt is
/// written into the Work body, as the engine launch tests do. The raw fixture
/// connection registers the real engine projection; body triggers stay active.
fn fixture() -> (tempfile::TempDir, String, i64) {
    let root = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let mut s = RootStore::initialize(root.path(), &mut SystemEnvironment).unwrap();
    let work = s.execute_external("", "work.create", br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Title","objective":"Goal","scope":"Fixture","criteria":["Proof"]}"#, &mut SystemEnvironment).unwrap().result.work.id;
    let revision = s.execute_external(&work, "task.add", br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Task","deliverable":"Report","criteria":["Proof"]}"#, &mut SystemEnvironment).unwrap().result.work.revision;
    s.close().unwrap();
    let db = rusqlite::Connection::open(root.path().join(".swarm/state.db")).unwrap();
    swarm_engine::register_identity_plan_projection(&db).unwrap();
    let raw: Vec<u8> = db.query_row("SELECT body FROM works WHERE id=?", [&work], |r| r.get(0)).unwrap();
    let mut w = swarm_engine::decode_work(&raw).unwrap();
    w.tasks.as_mut().unwrap()[0].attempts = Some(vec![swarm_engine::Attempt {
        id: "a-previous".into(),
        status: "interrupted".into(),
        ..Default::default()
    }]);
    db.execute(
        "UPDATE works SET body=? WHERE id=?",
        rusqlite::params![swarm_engine::encode_model(&w).unwrap(), work],
    )
    .unwrap();
    db.close().unwrap();
    (root, work, revision)
}

/// Run one CLI subcommand with a JSON input file; returns the exit code.
fn cli(root: &std::path::Path, action: &str, work: &str, body: serde_json::Value) -> u8 {
    let input = root.join(format!("{action}.json"));
    std::fs::write(&input, serde_json::to_vec(&body).unwrap()).unwrap();
    let args = vec![
        "task".into(),
        action.into(),
        work.into(),
        "--root".into(),
        root.to_str().unwrap().into(),
        "--input".into(),
        input.to_str().unwrap().into(),
        "--json".into(),
    ];
    let (mut out, mut err) = (vec![], vec![]);
    swarm_cli::run_detailed(&args, "en", &mut out, &mut err).code
}

/// Rows of the register for the fixture task, oldest first.
fn rows(root: &std::path::Path) -> Vec<(String, String, String, i64)> {
    let db = rusqlite::Connection::open(root.join(".swarm/state.db")).unwrap();
    let exists: i64 = db
        .query_row("SELECT count(*) FROM sqlite_schema WHERE name='operator_corrections'", [], |r| r.get(0))
        .unwrap();
    if exists == 0 {
        return vec![];
    }
    let mut stmt = db
        .prepare("SELECT id,attempt_id,state,sequence FROM operator_corrections ORDER BY rowid")
        .unwrap();
    let out = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    out
}

/// CR-T4: the CLI records against the latest attempt, refuses an invalid
/// request without writing anything, and withdraws at the observed sequence.
#[test]
fn task_correct_cli_records_refuses_and_withdraws() {
    let (root, work, revision) = fixture();
    let invalid = serde_json::json!({"schema_version":1,"event_id":"c-bad","expected_revision":revision,"task_id":"task","text":"   "});
    assert_ne!(cli(root.path(), "correct", &work, invalid), 0);
    assert!(rows(root.path()).is_empty(), "refused request wrote the register");
    let record = serde_json::json!({"schema_version":1,"event_id":"c-1","expected_revision":revision,"task_id":"task","text":"Use the staging bucket"});
    assert_eq!(cli(root.path(), "correct", &work, record), 0);
    let recorded = rows(root.path());
    assert_eq!(recorded.len(), 1);
    assert_eq!((recorded[0].1.as_str(), recorded[0].2.as_str(), recorded[0].3), ("a-previous", "recorded", 1));
    let withdraw = serde_json::json!({"schema_version":1,"event_id":"w-1","expected_revision":revision + 1,"task_id":"task","correction_id":recorded[0].0,"expected_sequence":1});
    assert_eq!(cli(root.path(), "correct-withdraw", &work, withdraw), 0);
    assert_eq!(rows(root.path())[0].2, "withdrawn");
}
