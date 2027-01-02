//! `swarm-rust observer` through the real binary on an owned project.
#![cfg(target_os = "linux")]
use serde_json::{json, Value};
use std::{fs, path::Path, process::{Command, Output}};
use swarm_engine::{RootStore, SystemEnvironment};

fn call(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_swarm-rust")).args(args).arg("--root").arg(root).output().unwrap()
}
fn json_of(output: &Output) -> Value {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}
fn sheet<'a>(report: &'a Value, subject: &str) -> &'a Value {
    report["sheets"].as_array().unwrap().iter().find(|s| s["id"] == subject).unwrap_or_else(|| panic!("no sheet {subject}: {report}"))
}

/// Two tasks, the second waiting for the first; the first has a stopped agent
/// whose log quotes a real refusal code. Rows are seeded: no provider runs.
fn fixture() -> (tempfile::TempDir, String) {
    let root = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    assert!(Command::new("git").args(["init", "--quiet"]).arg(root.path()).status().unwrap().success());
    let mut store = RootStore::initialize(root.path(), &mut SystemEnvironment).unwrap();
    let mut apply = |work: &str, kind: &str, request: Value| {
        store.execute_external(work, kind, request.to_string().as_bytes(), &mut SystemEnvironment).unwrap().result.work
    };
    let work = apply("", "work.create", json!({"schema_version":1,"event_id":"create","expected_revision":0,"title":"Facture","objective":"o","scope":"s","criteria":["c"]}));
    let first = apply(&work.id, "task.add", json!({"schema_version":1,"event_id":"a","expected_revision":work.revision,"id":"T1","title":"Un","deliverable":"d","criteria":["c"]}));
    apply(&work.id, "task.add", json!({"schema_version":1,"event_id":"b","expected_revision":first.revision,"id":"T2","title":"Deux","deliverable":"d","criteria":["c"],"depends":["T1"]}));
    store.close().unwrap();
    let agent = json!({"id":"ag1","work_id":work.id,"task_id":"T1","attempt_id":"at1","provider":"fixture","status":"failed","prompt":"PRIVATE-PROMPT","command":"PRIVATE-COMMAND"}).to_string();
    let db = rusqlite::Connection::open(root.path().join(".swarm/state.db")).unwrap();
    db.execute("INSERT INTO agents(id,work_id,task_id,cwd,status,body,request) VALUES('ag1',?1,'T1','/fixture','failed',?2,?2)", rusqlite::params![work.id, agent.as_bytes()]).unwrap();
    for (kind, message) in [("command", "start"), ("lifecycle", "refused: agent-execution-context-stale")] {
        db.execute("INSERT INTO agent_logs(agent_id,at,kind,message) VALUES('ag1','2026-12-30T10:00:00Z',?1,?2)", [kind, message]).unwrap();
    }
    db.close().unwrap();
    (root, work.id)
}
/// Logical content of the tables a diagnosis could touch.
fn rows(root: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(root.join(".swarm/state.db")).unwrap();
    let mut out = Vec::new();
    for (table, columns) in [("works", "id||'|'||hex(body)"), ("agents", "id||'|'||status||'|'||hex(body)"), ("events", "id||'|'||kind"), ("agent_logs", "seq||'|'||message")] {
        let mut statement = db.prepare(&format!("SELECT '{table}|'||{columns} FROM {table} ORDER BY rowid")).unwrap();
        out.extend(statement.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap));
    }
    out
}

#[test]
fn diagnose_explains_task_and_agent_without_changing_the_project() {
    let (root, work) = fixture();
    let before = rows(root.path());
    assert!(before.len() >= 7, "the witness must read real rows: {before:?}");
    let output = call(root.path(), &["observer", "diagnose", &work, "--json"]);
    let report = json_of(&output);
    assert_eq!((&report["schema_version"], &report["work_id"], &report["scenarios"]), (&json!(1), &json!(work), &Value::Null));
    assert_eq!(report["sheets"][0]["subject"], "mission");
    let waiting = sheet(&report, "T2");
    assert_eq!(waiting["verdict"], "normal_wait", "{waiting}");
    let agent = sheet(&report, "ag1");
    let code = &agent["codes"][0];
    assert_eq!((&code["code"], &code["catalogued"]), (&json!("agent-execution-context-stale"), &json!(true)), "{agent}");
    assert!(code["places"][0].as_str().unwrap().starts_with("swarm-engine/src/"));
    assert_eq!(agent["logs"]["rows"], 2);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("PRIVATE"), "prompt and command stay private");
    let text = call(root.path(), &["observer", "dossier", &work, "ag1", "--lang", "en"]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("To verify in the code") && text.contains("`rust/crates/swarm-engine/src/"), "{text}");
    assert!(call(root.path(), &["observer", "diagnose", &work]).status.success());
    assert_eq!(rows(root.path()), before);
}

/// Only the recent page of a long log is analysed, and the sheet says so.
#[test]
fn a_long_log_is_announced_as_partly_read() {
    let (root, work) = fixture();
    let partly = |report: &Value| sheet(report, "ag1")["limits"].to_string().contains("Journal lu en partie");
    let short = json_of(&call(root.path(), &["observer", "diagnose", &work, "--json"]));
    assert!(!partly(&short), "a complete log is not partial");
    let db = rusqlite::Connection::open(root.path().join(".swarm/state.db")).unwrap();
    for n in 0..400 {
        db.execute("INSERT INTO agent_logs(agent_id,at,kind,message) VALUES('ag1','2026-12-30T10:01:00Z','output',?1)", [format!("line {n}")]).unwrap();
    }
    db.close().unwrap();
    let long = json_of(&call(root.path(), &["observer", "diagnose", &work, "--json"]));
    assert!(partly(&long), "{}", sheet(&long, "ag1")["limits"]);
}

#[test]
fn unknown_subject_work_and_options_are_refused_without_output() {
    let (root, work) = fixture();
    for args in [&["observer", "diagnose", &work, "T9"][..], &["observer", "diagnose", "absent"], &["observer", "dossier", &work],
        &["observer", "unblock", &work], &["observer", "diagnose", &work, "--task", "T1"], &["observer", "scenarios", "import"]] {
        let refused = call(root.path(), args);
        assert!(!refused.status.success() && refused.stdout.is_empty(), "{args:?}");
    }
}

fn scenarios(ids: &[&str]) -> String {
    let all: Vec<_> = ids.iter().map(|id| json!({"id":id,"series":"case","parent":null,"family":"Continuité, tâches indépendantes, relances et remplacement","state":null,
        "title":{"fr":format!("Cas {id}"),"en":null},"rule":null,"defect":null,"limits":null,"anomalies":[],"modules":[]})).collect();
    json!({"schema":"swarm-scenarios","schema_version":1,"source":"fixture","revision":"a".repeat(64),"scenarios":all}).to_string()
}

/// The same binary follows the document; a refused one changes nothing.
#[test]
fn imported_scenarios_are_counted_and_a_refused_document_keeps_the_previous_one() {
    let (root, work) = fixture();
    let file = root.path().join("scenarios.json");
    let import = |raw: &str| {
        fs::write(&file, raw).unwrap();
        call(root.path(), &["observer", "scenarios", "import", "--input", file.to_str().unwrap()])
    };
    let show = || json_of(&call(root.path(), &["observer", "scenarios", "show", "--json"]))["imported"].clone();
    assert_eq!(show(), Value::Null);
    for ids in [&["H01"][..], &["H01", "NEW"]] {
        assert_eq!(json_of(&import(&scenarios(ids)))["imported"]["total"], ids.len());
        assert_eq!(show()["total"], ids.len());
    }
    let kept = show();
    let refused = import(&scenarios(&["H01", "H01"]));
    assert!(!refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("scenario-id-duplicate-or-empty"));
    assert_eq!(show(), kept);
    let report = json_of(&call(root.path(), &["observer", "diagnose", &work, "--json"]));
    assert_eq!(report["scenarios"]["total"], 2);
    let links = sheet(&report, "ag1")["scenarios"].as_array().unwrap().clone();
    assert!(links.iter().any(|l| l["id"] == "NEW" && l["relation"] == "same_theme"), "{links:?}");
}

#[test]
fn a_code_is_explained_without_a_project() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_swarm-rust")).arg("observer").args(args).output().unwrap();
    let known = json_of(&run(&["explain", "cockpit-planning-projection-unported", "--json"]));
    assert_eq!((&known["verdict"], &known["family"]["id"]), (&json!("probable_defect"), &json!("interface")));
    let unknown = json_of(&run(&["explain", "cockpit-invented-by-a-model", "--json"]));
    assert_eq!((&unknown["catalogued"], &unknown["verdict"]), (&json!(false), &json!("not_established")));
    assert!(String::from_utf8(run(&["--help"]).stdout).unwrap().contains("observer explain CODE"));
}

/// Rating, decision, use, withdrawal: the loop through the real binary. The
/// mechanism and codes come from the sheet; the mission rows never change.
#[test]
fn a_lesson_serves_the_next_reader_once_an_administrator_accepts_it() {
    let (root, work) = fixture();
    let before = rows(root.path());
    let file = root.path().join("input.json");
    let send = |words: &[&str], body: &Value| {
        fs::write(&file, body.to_string()).unwrap();
        call(root.path(), &[words, &["--input", file.to_str().unwrap()]].concat())
    };
    let lessons = || {
        let report = json_of(&call(root.path(), &["observer", "diagnose", &work, "--json"]));
        sheet(&report, "ag1")["lessons"].clone()
    };
    let feedback = json!({"schema_version":1,"event_id":"f1","work":work,"kind":"agent","subject":"ag1","language":"fr","rating":"wrong",
        "model":null,"question":"","answer":"","comment":"Trop vague","lesson":"Relire la tâche puis relancer."});
    let recorded = json_of(&send(&["observer", "feedback"], &feedback))["recorded"].clone();
    assert_eq!((&recorded["id"], &recorded["status"]), (&json!("L1"), &json!("pending")));
    assert_eq!(recorded["situation"]["codes"], json!(["agent-execution-context-stale"]));
    // The same gesture is recorded once, and nothing is used before a decision.
    json_of(&send(&["observer", "feedback"], &feedback));
    assert_eq!(lessons(), json!([]));
    let decide = |revision: i64, status: &str| json!({"action":"decide","schema_version":1,"expected_revision":revision,"id":"L1","status":status,
        "lesson":"Relire la tâche, puis relancer.","reason":"Vérifié"});
    let shown = json_of(&send(&["observer", "knowledge", "apply"], &decide(1, "accepted")));
    assert_eq!((&shown["knowledge"]["revision"], &shown["insights"]["accepted"]), (&json!(2), &json!(1)));
    assert_eq!((&lessons()[0]["text"], &lessons()[0]["same_code"]), (&json!("Relire la tâche, puis relancer."), &json!(true)));
    let dossier = call(root.path(), &["observer", "dossier", &work, "ag1"]);
    assert!(String::from_utf8_lossy(&dossier.stdout).contains("L1 : Relire la tâche, puis relancer."));
    // Stale revision, absent connection and unknown keys change nothing.
    let saved = fs::read(root.path().join(".swarm/observer-knowledge.json")).unwrap();
    let model = json!({"action":"set_model","schema_version":1,"expected_revision":2,"model":{"connection":"api-absent","model":null}});
    let mut extra = decide(2, "withdrawn");
    extra["prompt"] = json!("x");
    for body in [decide(1, "withdrawn"), model, extra] {
        assert!(!send(&["observer", "knowledge", "apply"], &body).status.success(), "{body}");
    }
    let mut unknown = feedback.clone();
    (unknown["event_id"], unknown["subject"]) = (json!("f2"), json!("absent"));
    assert!(!send(&["observer", "feedback"], &unknown).status.success());
    assert_eq!(fs::read(root.path().join(".swarm/observer-knowledge.json")).unwrap(), saved);
    json_of(&send(&["observer", "knowledge", "apply"], &decide(2, "withdrawn")));
    assert_eq!(lessons(), json!([]));
    assert_eq!(rows(root.path()), before);
}
