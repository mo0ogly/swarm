//! Operator closure journeys on an owned fixture Root. Storage doubles only:
//! no provider, process or live mission database is involved.
use super::*;
use crate::{RootStore, SystemEnvironment};
use std::path::PathBuf;

/// Where the recorded supervisor ran, relative to the current host.
#[derive(Clone, Copy, PartialEq)]
enum Boot {
    Previous,
    Same,
    ForeignHost,
}
/// What the original journal recorded.
#[derive(Clone, Copy)]
struct Original {
    failed: bool,
    incomplete: bool,
    reaped: bool,
    /// False models a registration failure: the Agent is still `starting`,
    /// has no child and no execution snapshot.
    registered: bool,
}
const FAILED_INCOMPLETE: Original = Original { failed: true, incomplete: true, reaped: true, registered: true };
const FAILED_UNREGISTERED: Original = Original { failed: true, incomplete: false, reaped: true, registered: false };

struct Fixture {
    root: PathBuf,
    work: String,
    journal: Journal,
}
impl Fixture {
    /// Initialize a native Root through public commands, then seed one running
    /// manual worker whose supervisor host follows `boot`, and publish its
    /// original completion journal. `origin` is the recorded Agent origin.
    fn new(boot: Boot, original: Original, origin: &str) -> Self {
        Self::build(boot, original, origin, false)
    }
    /// Same seed; with `managed`, the Work also carries a managed repository
    /// and the worker its original copy attribution (proof file, SQL row,
    /// canonical request, copy path as workspace). No copy or Git state
    /// exists: only attribution and SQL checks can pass, as after execution.
    fn build(boot: Boot, original: Original, origin: &str, managed: bool) -> Self {
        let root = crate::fixture_root("closure-fixture-");
        let mut store = RootStore::initialize(&root, &mut SystemEnvironment).unwrap();
        let work = store.execute_external("", "work.create", br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Closure","objective":"Storage contract","scope":"Fixture","criteria":["Proof"]}"#, &mut SystemEnvironment).unwrap().result.work.id;
        store.execute_external(&work, "task.add", br#"{"schema_version":1,"event_id":"add","expected_revision":1,"id":"task","title":"Closure","deliverable":"Report","criteria":["Proof"]}"#, &mut SystemEnvironment).unwrap();
        let settings = store.settings().unwrap();
        store.close().unwrap();
        let db = rusqlite::Connection::open(root.join(".swarm/state.db")).unwrap();
        crate::register_identity_plan_projection(&db).unwrap();
        let mut recorded = crate::read_recorded_work(&db, &work).unwrap();
        let task = &mut recorded.tasks.as_mut().unwrap()[0];
        task.status = "running".into();
        task.attempts = Some(vec![crate::Attempt {
            id: "attempt".into(),
            status: "running".into(),
            started: "2026-11-29T00:00:00Z".into(),
            ended: String::new(),
        }]);
        let storage = crate::canonical_project_root(&root).unwrap().join(".swarm/managed").join(&work);
        let (request, proof, copy, base) = crate::managed_repository::fixture_manual_worker(&work, storage.to_str().unwrap(), "task", "session");
        if managed {
            recorded.planning = Some(Box::new(crate::PlanningState {
                repository: Some(Box::new(crate::ManagedRepository { storage: storage.to_str().unwrap().into(), ..Default::default() })),
                ..Default::default()
            }));
        }
        let (workspace, request) = if managed { (copy.clone(), request) } else { (root.to_str().unwrap().to_owned(), b"{}".to_vec()) };
        db.execute("UPDATE works SET body=? WHERE id=?", rusqlite::params![crate::encode_model(&recorded).unwrap(), work]).unwrap();
        let current = crate::SupervisorIdentity::current().unwrap();
        let (name, now, namespace) = host_parts(current.host()).unwrap();
        let host = match boot {
            Boot::Previous => format!("{name}:boot-before-restart:{namespace}"),
            Boot::Same => format!("{name}:{now}:{namespace}"),
            Boot::ForeignHost => format!("{name}-elsewhere:boot-before-restart:{namespace}"),
        };
        let prompt = "Controlled closure fixture";
        let mut seed = serde_json::json!({
            "id":"session","work_id":work,"task_id":"task","attempt_id":"attempt","workspace":workspace,
            "status":"running","role":"worker","origin":origin,
            "supervisor_pid":4242,"supervisor_identity":"1000","child_pid":4243,"child_identity":"1001",
            "host":host,"started":"2026-11-29T00:00:00Z","heartbeat":"2026-11-29T00:01:00Z","prompt":prompt,
            "native_execution":{"schema_version":1,"settings_revision":settings.revision,"work_revision":2,
                "context_sha256":crate::provider_configuration::configuration_digest(prompt.as_bytes()),
                "phase":"permission_recorded","policy":settings.values.agent_execution_policy().unwrap()}
        });
        if !original.registered {
            let fields = seed.as_object_mut().unwrap();
            fields.insert("status".into(), "starting".into());
            for absent in ["native_execution", "child_pid", "child_identity"] {
                fields.remove(absent);
            }
        }
        let agent = crate::decode_agent(&serde_json::to_vec(&seed).unwrap()).unwrap();
        db.execute("INSERT INTO agents(id,work_id,task_id,cwd,status,body,request) VALUES('session',?,'task',?,?,?,?)",
            rusqlite::params![work, workspace, agent.status, crate::encode_model(&agent).unwrap(), request]).unwrap();
        if managed {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            db.execute("INSERT INTO managed_attempts(agent_id,work_id,task_id,base_commit,path,state) VALUES('session',?,'task',?,?,'ready')",
                rusqlite::params![work, base, copy]).unwrap();
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&storage).unwrap();
            for (name, bytes) in [("operation.lock", &b""[..]), ("native-worker-session.json", &proof[..])] {
                use std::io::Write;
                std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(storage.join(name)).unwrap().write_all(bytes).unwrap();
            }
        }
        db.close().unwrap();
        let process_error = if original.registered { "process-control" } else { "process-registration" };
        let details = crate::model_wire::persisted_raw(&serde_json::json!({
            "schema_version":1,"kernel_reaped":original.reaped,"workspace_release_confirmed":!original.incomplete,
            "recovery_required":original.incomplete,"output_complete":!original.incomplete && original.registered,
            "gate_release_attempted":true,"provider_may_have_started":true,"private_gate_eof":true,
            "private_gate_invalid":false,"pre_exec_failure":null,"process_error":process_error
        })).unwrap();
        let facts = CompletionFacts { usage: None, reported_model: None, raw: crate::model_wire::persisted_raw(&serde_json::json!({"schema_version":1})).unwrap() };
        let directory = LocalDirectory::open(&root.join(".swarm")).unwrap();
        let reserved = None;
        let progress = crate::AgentProgress::default();
        persist(&directory, &agent, &store::Completion {
            exit_code: None, failed: original.failed, interrupted: false, stop_kind: None,
            reserved: &reserved, may_have_started: true, progress: &progress,
            details: &details, public_reply: "", facts: &facts,
        }, original.incomplete).unwrap();
        let (journal, _) = read_journal(&directory, "session").unwrap();
        directory.close().unwrap();
        Self { root, work, journal }
    }
    fn db(&self) -> rusqlite::Connection {
        let db = rusqlite::Connection::open(self.root.join(".swarm/state.db")).unwrap();
        crate::register_identity_plan_projection(&db).unwrap();
        db
    }
    /// Everything a refusal must leave untouched.
    fn state(&self) -> (crate::Agent, crate::Work, i64, i64) {
        let db = self.db();
        let state = (
            crate::read_agent(&db, "session").unwrap(),
            crate::read_recorded_work(&db, &self.work).unwrap(),
            db.query_row("SELECT count(*) FROM agent_logs", [], |r| r.get(0)).unwrap(),
            db.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).unwrap(),
        );
        db.close().unwrap();
        state
    }
    fn digest(&self) -> String {
        format!("{:x}", Sha256::digest(std::fs::read(self.root.join(".swarm").join(name("session"))).unwrap()))
    }
    fn request(&self, agent: &str, digest: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"schema_version":1,"agent_id":agent,"receipt_sha256":digest})).unwrap()
    }
    fn close(&self, raw: &[u8]) -> Result<crate::AgentClosureOutcome, RootStoreError> {
        let mut store = RootStore::open(&self.root, true).unwrap();
        let result = store.close_abandoned_agent("session", raw, &mut SystemEnvironment);
        store.close().unwrap();
        result
    }
    fn rehearse(&self, raw: &[u8]) -> Result<crate::AgentClosureOutcome, RootStoreError> {
        let mut store = RootStore::open(&self.root, true).unwrap();
        let result = store.rehearse_abandoned_agent_closure("session", raw, &mut SystemEnvironment);
        store.close().unwrap();
        result
    }
    fn preview(&self) -> Result<crate::AgentClosurePreview, RootStoreError> {
        let mut store = RootStore::open(&self.root, false).unwrap();
        let result = store.preview_agent_closure("session");
        store.close().unwrap();
        result
    }
    /// Rewrite the stored row as store::quarantine would have left it.
    fn quarantine_row(&self, activity: &str) {
        let db = self.db();
        let mut agent = crate::read_agent(&db, "session").unwrap();
        agent.status = "stopping".into();
        agent.heartbeat = "2026-11-29T00:02:00Z".into();
        agent.activity = activity.into();
        agent.progress = self.journal.progress.clone();
        agent.native_execution_result = Some(self.journal.details.clone());
        agent.native_task_actions = None;
        self.journal.facts.apply(&mut agent);
        db.execute("UPDATE agents SET status='stopping',body=? WHERE id='session'", [crate::encode_model(&agent).unwrap()]).unwrap();
        db.close().unwrap();
    }
}
impl Drop for Fixture {
    /// Retain a failed fixture for diagnosis; remove only this owned root on success.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

/// Valid witness: a running Agent with a failed, incomplete original from an
/// earlier boot is previewed, closed once and replayed without a second write.
#[test]
fn operator_closure_settles_failed_original_once() {
    let f = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    let before = f.state();
    // Reproducer of the blocked mission: the supported reconcile refuses.
    let mut store = RootStore::open(&f.root, true).unwrap();
    assert_eq!(store.reconcile_agent("session", &mut SystemEnvironment).err().unwrap().code(), "agent-completion-output-recovery-required");
    store.close().unwrap();
    let preview = f.preview().unwrap();
    assert_eq!(f.state(), before, "preview writes nothing");
    assert_eq!(preview.receipt_sha256, f.digest());
    assert_eq!((preview.status.as_str(), preview.outcome, preview.owner_proof, preview.incomplete_output), ("running", "failed", PREVIOUS_BOOT, true));
    let journal_bytes = std::fs::read(f.root.join(".swarm").join(name("session"))).unwrap();
    let outcome = f.close(&f.request("session", &preview.receipt_sha256)).unwrap();
    assert!(!outcome.replayed);
    assert_eq!(outcome.agent.status, "failed");
    assert_eq!(outcome.agent.activity, store::OPERATOR_CLOSURE_ACTIVITY);
    assert_eq!(outcome.agent.native_execution_result.as_ref(), Some(&f.journal.details), "original failure kept");
    assert!(!outcome.agent.ended.is_empty());
    let after = f.state();
    assert_eq!(after.0, outcome.agent);
    let task = &after.1.tasks.as_ref().unwrap()[0];
    assert_eq!(task.status, "blocked", "task is not accepted");
    assert_eq!(after.1.revision, before.1.revision + 1);
    assert_eq!(after.3, before.3 + 1, "one Work event");
    let db = f.db();
    let logs: Vec<(String, String)> = db.prepare("SELECT kind,message FROM agent_logs WHERE agent_id='session' ORDER BY seq").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
    db.close().unwrap();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0], ("lifecycle".into(), store::OPERATOR_CLOSURE_ACTIVITY.into()));
    assert_eq!(logs[1].0, "incident");
    assert!(logs[1].1.starts_with(&format!("closure=operator proof=previous-boot receipt_sha256={} operator=", preview.receipt_sha256)), "{}", logs[1].1);
    assert_eq!(std::fs::read(f.root.join(".swarm").join(name("session"))).unwrap(), journal_bytes, "original journal untouched");
    // Replay: same request, no write.
    let replay = f.close(&f.request("session", &preview.receipt_sha256)).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.agent, outcome.agent);
    assert_eq!(f.state(), after);
    // A terminal Agent is no longer previewable as a closure subject.
    assert_eq!(f.preview().unwrap_err().code(), "agent-closure-active-agent-required");
}

/// The quarantined projection (`stopping`, original result already attached)
/// closes like the running original; any other `stopping` row refuses.
#[test]
fn operator_closure_binds_exact_quarantine_projection() {
    let f = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    f.quarantine_row("Texte modifié hors moteur");
    let before = f.state();
    assert_eq!(f.close(&f.request("session", &f.digest())).err().unwrap().code(), "agent-completion-current-state-changed");
    assert_eq!(f.state(), before);
    f.quarantine_row(store::QUARANTINE_ACTIVITY);
    assert_eq!(f.preview().unwrap().status, "stopping");
    let outcome = f.close(&f.request("session", &f.digest())).unwrap();
    assert_eq!(outcome.agent.status, "failed");
    assert_eq!(f.state().1.tasks.as_ref().unwrap()[0].status, "blocked");
}

/// Each refusal keeps Agent, Work, logs and events exactly as they were.
#[test]
fn operator_closure_refusals_have_no_effect() {
    let success = Original { failed: false, incomplete: false, reaped: true, registered: true };
    let unreaped = Original { failed: true, incomplete: true, reaped: false, registered: true };
    for (boot, original, origin, code) in [
        (Boot::Same, FAILED_INCOMPLETE, "operateur", "agent-closure-owner-same-boot"),
        (Boot::ForeignHost, FAILED_INCOMPLETE, "operateur", "agent-closure-owner-host-foreign"),
        (Boot::Previous, success, "operateur", "agent-closure-failed-original-required"),
        (Boot::Previous, unreaped, "operateur", "agent-closure-reap-not-confirmed"),
        (Boot::Previous, FAILED_INCOMPLETE, "conducteur", "agent-closure-manual-worker-required"),
    ] {
        let f = Fixture::new(boot, original, origin);
        let before = f.state();
        assert_eq!(f.preview().unwrap_err().code(), code);
        assert_eq!(f.close(&f.request("session", &f.digest())).err().unwrap().code(), code);
        assert_eq!(f.state(), before, "{code}");
    }
    let f = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    let before = f.state();
    for (raw, code) in [
        (f.request("session", &"0".repeat(64)), "agent-closure-receipt-mismatch"),
        (f.request("other", &f.digest()), "agent-closure-request-agent-mismatch"),
        (br#"{"schema_version":1,"agent_id":"session"}"#.to_vec(), "agent-closure-request-invalid"),
    ] {
        assert_eq!(f.close(&raw).err().unwrap().code(), code);
        assert_eq!(f.state(), before, "{code}");
    }
    // A read-only Root refuses before any decode.
    let mut store = RootStore::open(&f.root, false).unwrap();
    assert_eq!(store.close_abandoned_agent("session", &f.request("session", &f.digest()), &mut SystemEnvironment).err().unwrap().code(), "root-read-only");
    store.close().unwrap();
    // A row changed after the original (new heartbeat) is not that original.
    let db = f.db();
    db.execute("UPDATE agents SET body=json_set(CAST(body AS TEXT),'$.heartbeat','2026-11-29T00:09:00Z') WHERE id='session'", []).unwrap();
    db.close().unwrap();
    let before = f.state();
    assert_eq!(f.close(&f.request("session", &f.digest())).err().unwrap().code(), "agent-completion-current-state-changed");
    assert_eq!(f.state(), before);
    // The valid witness still works on a pristine fixture with these inputs.
    let witness = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    assert!(!witness.close(&witness.request("session", &witness.digest())).unwrap().replayed);
}

/// Managed repository: the preview runs the closure's after-execution worker
/// check. Witness first (the check passes on intact attribution), then each
/// fault refuses preview and closure with the same producer code and no effect,
/// and the witness passes again once the fault is undone.
#[test]
fn operator_closure_preview_runs_managed_worker_check() {
    let f = Fixture::build(Boot::Previous, FAILED_INCOMPLETE, "operateur", true);
    let storage = f.root.join(".swarm/managed").join(&f.work);
    let witness = || {
        let root = RootStore::open(&f.root, false).unwrap();
        let settings = root.settings().unwrap();
        root.close().unwrap();
        let db = f.db();
        let agent = crate::read_agent(&db, "session").unwrap();
        let result = store::settlement_inputs(&f.root, &db, &agent, &settings).map(|(provenance, work)| {
            assert!(provenance.is_none());
            work.planning.as_deref().is_some_and(|p| p.repository.is_some())
        });
        db.close().unwrap();
        result
    };
    assert!(witness().unwrap(), "managed check passes on intact attribution");
    let before = f.state();
    let refused = |code: &str| {
        assert_eq!(witness().err().unwrap().code(), code);
        assert_eq!(f.preview().unwrap_err().code(), code, "preview predicts the closure refusal");
        assert_eq!(f.close(&f.request("session", &f.digest())).err().unwrap().code(), code);
        assert_eq!(f.state(), before, "{code}");
    };
    // SQL attribution no longer the original.
    let db = f.db();
    db.execute("UPDATE managed_attempts SET base_commit=? WHERE agent_id='session'", ["b".repeat(40)]).unwrap();
    db.close().unwrap();
    refused("managed-worker-row-mismatch");
    let db = f.db();
    db.execute("UPDATE managed_attempts SET base_commit=? WHERE agent_id='session'", ["a".repeat(40)]).unwrap();
    db.close().unwrap();
    assert!(witness().unwrap());
    // Private attribution file missing.
    std::fs::rename(storage.join("native-worker-session.json"), storage.join("moved.json")).unwrap();
    refused("managed-worker-proof-read");
    std::fs::rename(storage.join("moved.json"), storage.join("native-worker-session.json")).unwrap();
    assert!(witness().unwrap());
    assert_eq!(f.state(), before);
}

/// The listing reports each recorded-active Agent with its preview result:
/// eligible with the digest for a previous-boot failed original, refused with
/// the producer code for a same-boot owner, and nothing once the Agent is
/// terminal. It writes nothing.
#[test]
fn operator_closure_candidates_list_active_agents() {
    let list = |f: &Fixture| {
        let mut store = RootStore::open(&f.root, false).unwrap();
        let result = store.list_closure_candidates().unwrap();
        store.close().unwrap();
        result
    };
    let f = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    let before = f.state();
    assert_eq!(list(&f), vec![crate::AgentClosureCandidate {
        agent_id: "session".into(), work_id: f.work.clone(), task_id: "task".into(), status: "running".into(),
        closure: "eligible", refusal: None, receipt_sha256: Some(f.digest()), repository_check: Some("not-managed"),
    }]);
    assert_eq!(f.state(), before, "listing writes nothing");
    f.close(&f.request("session", &f.digest())).unwrap();
    assert!(list(&f).is_empty(), "a terminal Agent is not a candidate");
    let live = Fixture::new(Boot::Same, FAILED_INCOMPLETE, "operateur");
    let before = live.state();
    let listed = list(&live);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].closure, listed[0].refusal, listed[0].receipt_sha256.as_deref()), ("refused", Some("agent-closure-owner-same-boot"), None));
    assert_eq!(live.state(), before);
}

/// Reproducer of the refused live closure of 2026-12-10: an Agent that failed
/// at registration is still `starting` and has no execution snapshot, hence no
/// frozen log cap. Its closure must settle like any other failed original, and
/// write its two log rows under the current saved cap.
#[test]
fn operator_closure_settles_unregistered_starting_agent() {
    let f = Fixture::new(Boot::Previous, FAILED_UNREGISTERED, "operateur");
    let before = f.state();
    assert_eq!(before.0.status, "starting");
    assert!(before.0.native_execution.is_none());
    let preview = f.preview().unwrap();
    assert_eq!((preview.status.as_str(), preview.outcome), ("starting", "failed"));
    let outcome = f.close(&f.request("session", &preview.receipt_sha256)).unwrap();
    assert!(!outcome.replayed);
    assert_eq!(outcome.agent.status, "failed");
    assert_eq!(outcome.agent.native_execution_result.as_ref(), Some(&f.journal.details));
    let after = f.state();
    assert_eq!(after.1.tasks.as_ref().unwrap()[0].status, "blocked");
    assert_eq!(after.2, before.2 + 2, "lifecycle and incident rows");
    assert!(f.close(&f.request("session", &preview.receipt_sha256)).unwrap().replayed);
    assert_eq!(f.state(), after);
}

/// The rehearsal runs the whole closure and rolls it back: it returns the
/// terminal Agent the closure would record and leaves Agent, Work, logs and
/// events untouched, for every seeded shape. It refuses with the closure's own
/// code, and the real closure still settles afterwards.
#[test]
fn operator_closure_rehearsal_runs_everything_and_persists_nothing() {
    for original in [FAILED_INCOMPLETE, FAILED_UNREGISTERED] {
        let f = Fixture::new(Boot::Previous, original, "operateur");
        let before = f.state();
        let request = f.request("session", &f.digest());
        let rehearsed = f.rehearse(&request).unwrap();
        assert!(!rehearsed.replayed);
        assert_eq!(rehearsed.agent.status, "failed");
        assert_eq!(rehearsed.agent.activity, store::OPERATOR_CLOSURE_ACTIVITY);
        assert_eq!(f.state(), before, "rehearsal persists nothing");
        assert_eq!(f.rehearse(&f.request("session", &"0".repeat(64))).err().unwrap().code(), "agent-closure-receipt-mismatch");
        assert_eq!(f.state(), before);
        let closed = f.close(&request).unwrap();
        assert_eq!(closed.agent.status, rehearsed.agent.status);
        let after = f.state();
        assert!(f.rehearse(&request).unwrap().replayed, "a recorded closure rehearses as a replay");
        assert_eq!(f.state(), after);
    }
    // A read-only Root cannot rehearse: the rehearsal takes the write lock.
    let f = Fixture::new(Boot::Previous, FAILED_INCOMPLETE, "operateur");
    let mut store = RootStore::open(&f.root, false).unwrap();
    assert_eq!(store.rehearse_abandoned_agent_closure("session", &f.request("session", &f.digest()), &mut SystemEnvironment).err().unwrap().code(), "root-read-only");
    store.close().unwrap();
}

/// Regression for the independent review of 2026-12-10: an operator-closed
/// Agent must be readable as a failed terminal attempt by the planner context,
/// retry and attachment readers, which all go through `observe_terminal`.
/// Before the closure the reader refuses; after it, it returns the closed
/// Agent with incomplete output; without the bound incident row it refuses.
#[test]
fn operator_closure_leaves_agent_observable_as_failed_attempt() {
    let observe = |f: &Fixture| {
        let db = f.db();
        let directory = LocalDirectory::open(&f.root.join(".swarm")).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        let result = observe_terminal(&tx, &directory, "session")
            .map(|o| (o.agent, o.receipt_sha256, o.output_complete, o.provider_may_have_started));
        tx.rollback().unwrap();
        directory.close().unwrap();
        db.close().unwrap();
        result
    };
    for original in [FAILED_INCOMPLETE, FAILED_UNREGISTERED] {
        let f = Fixture::new(Boot::Previous, original, "operateur");
        assert!(observe(&f).is_err(), "an active Agent is not a terminal attempt");
        let closed = f.close(&f.request("session", &f.digest())).unwrap();
        let (agent, digest, complete, started) = observe(&f).unwrap();
        assert_eq!(agent, closed.agent);
        assert_eq!(digest, f.digest());
        assert!(!complete, "an operator closure never reports complete output here");
        assert!(started);
        // The bound incident row is the durable closure record.
        let db = f.db();
        db.execute("UPDATE agent_logs SET message='closure=operator proof=previous-boot receipt_sha256=0 operator=x' WHERE agent_id='session' AND kind='incident'", []).unwrap();
        db.close().unwrap();
        assert_eq!(observe(&f).err().unwrap().code(), "agent-closure-record-required");
    }
}
