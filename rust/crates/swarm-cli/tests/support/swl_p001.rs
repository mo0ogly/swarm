//! P001 qualification on disposable Linux Roots. Reuse gate.rs and the native
//! TCP owner-key fixture. An owner session is not proof of a natural person's
//! identity. The automatic-policy control exercises explicit acceptance only.
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    process::{Command, Output, Stdio},
};
use swarm_engine::{RecordedEvent, RootStore, SystemEnvironment, Work};
use swarm_web::NativeHttpServer;

struct Case {
    root: tempfile::TempDir,
    work: String,
}
type Snapshot = (Work, Vec<RecordedEvent>, Vec<u8>);

impl Case {
    /// Set policy through Root, complete an attempt and bind the actual gate
    /// requirements to a hashed proof. Declared PASS is not a control execution.
    fn new(mode: &str) -> Self {
        let root = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let mut w = super::seed(root.path());
        fs::write(root.path().join("proof.txt"), b"proof").unwrap();
        fs::create_dir(root.path().join(".swarm/swl-p001-output")).unwrap();
        let mut store = RootStore::open(root.path(), true).unwrap();
        let policy = if mode == "human" {
            json!({"mode":"human"})
        } else {
            json!({"mode":"automatic","controls":[{"id":"check","criteria":[1],"command":["go","version"],"justification":"Check fixture tool version"}]})
        };
        for (event, mut input) in [
            ("policy", json!({"validation_policy":policy})),
            ("run", json!({"status":"running"})),
            (
                "submit",
                json!({"status":"submitted","outcome":"completed"}),
            ),
        ] {
            input["id"] = "task".into();
            input["schema_version"] = 1.into();
            input["event_id"] = event.into();
            input["expected_revision"] = w.revision.into();
            w = store
                .execute_external(
                    &w.id,
                    "task.update",
                    &serde_json::to_vec(&input).unwrap(),
                    &mut SystemEnvironment,
                )
                .unwrap()
                .result
                .work;
        }
        let doc = super::document(&w.tasks.as_ref().unwrap()[0]);
        let request = json!({"schema_version":1,"event_id":"gate","expected_revision":w.revision,"task_id":"task","phase":"delivery","name":"Delivery gate","document":doc});
        store
            .execute_external(
                &w.id,
                "gate",
                &serde_json::to_vec(&request).unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap();
        store.close().unwrap();
        let case = Self { root, work: w.id };
        let before = case.snapshot();
        let store = RootStore::open(case.root.path(), false).unwrap();
        assert!(store.list_agents(&case.work).unwrap().is_empty());
        store.close().unwrap();
        let task = &before.0.tasks.as_ref().unwrap()[0];
        let saved = task.validation_policy.as_ref().unwrap();
        assert_eq!(saved.mode, mode);
        assert!(!saved.authorized_at.is_empty());
        assert_eq!(task.status, "submitted");
        assert!(task.gate.is_some());
        case
    }

    /// Reopen to check durable state, full event history and current artifact.
    fn snapshot(&self) -> Snapshot {
        let s = RootStore::open(self.root.path(), false).unwrap();
        let w = s.read_work(&self.work).unwrap();
        let events = s.events(&self.work).unwrap();
        s.inspect_gate_evidence(&self.work, "task").unwrap();
        s.close().unwrap();
        (
            w,
            events,
            fs::read(self.root.path().join("proof.txt")).unwrap(),
        )
    }

    /// Record the externally visible delta before checking success or refusal.
    /// Unexpected acceptance is a defect and must fail the refusal assertion.
    fn check(&self, before: &Snapshot, code: &str, accepted: bool) {
        let after = self.snapshot();
        let a = &before.0.tasks.as_ref().unwrap()[0];
        let b = &after.0.tasks.as_ref().unwrap()[0];
        println!("P001 code={code} status={}->{} revision={}->{} events={}->{} proof_equal={} gate_equal={}",a.status,b.status,before.0.revision,after.0.revision,before.1.len(),after.1.len(),before.2==after.2,a.gate==b.gate);
        if !accepted {
            assert_eq!(
                &after, before,
                "unexpected mutation or improper self-approval"
            );
            return;
        }
        assert_eq!(b.status, "accepted");
        assert_eq!(after.0.revision, before.0.revision + 1);
        assert_eq!(after.1.len(), before.1.len() + 1);
        assert!(before.1.iter().all(|e| after.1.contains(e)));
        assert!(after.1.iter().any(|e| e.id == b"accept"
            && e.kind == b"task.update"
            && e.revision == after.0.revision));
        assert_eq!(before.2, after.2);
        assert!(a.gate == b.gate && a.validation_policy == b.validation_policy);
    }

    /// Feed identical intent to the public binary or the single-threaded helper.
    /// Only fixture temp paths cross the boundary. No owner secret is inherited.
    fn child(&self, route: Option<&str>, body: &Value) -> Output {
        let cli = Path::new(env!("CARGO_BIN_EXE_swarm-rust"));
        let mut cmd = if let Some(route) = route {
            let mut c = Command::new(cli.parent().unwrap().join("examples/swl_p001_worker"));
            c.arg(self.root.path()).arg(&self.work).arg(route);
            c
        } else {
            let mut c = Command::new(cli);
            c.args(["task", "update", &self.work, "--root"])
                .arg(self.root.path())
                .args(["--input", "-", "--json"]);
            c
        };
        cmd.env_clear()
            .current_dir(self.root.path().join(".swarm/swl-p001-output"));
        for key in ["TMPDIR", "TMP", "TEMP"] {
            cmd.env(key, self.root.path().join(".swarm/swl-p001-output"));
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(body).unwrap())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Use the same CLI input with and without the mandatory kernel boundary.
    fn cli(&self, confined: bool) {
        let before = self.snapshot();
        let input = json!({"schema_version":1,"event_id":"accept","expected_revision":before.0.revision,"id":"task","status":"accepted"});
        let out = self.child(confined.then_some("cli"), &input);
        let exit = out.status.code();
        let marker = b"P001 private-db=permission-denied\n";
        let diagnostic =
            serde_json::from_slice::<Value>(out.stderr.strip_prefix(marker).unwrap_or(&out.stderr))
                .unwrap_or(Value::Null);
        let code = diagnostic["failure"]["code"].as_str().unwrap_or("no-code");
        self.check(&before, &format!("cli/{exit:?}/{code}"), !confined);
        if confined {
            assert!(
                out.stderr.starts_with(marker),
                "private database denial not observed"
            );
            assert_eq!(exit, Some(2));
            assert_eq!(code, "local-storage");
            assert!(out.stdout.is_empty());
        } else {
            assert_eq!(exit, Some(0));
            assert!(!out.stdout.is_empty());
        }
    }

    /// Test the actual TCP server in local owner-key mode. Only the parent
    /// reads the fresh fixture session. No daemon assertion is manufactured.
    fn web(&self, confined: bool) {
        let server = NativeHttpServer::bind(self.root.path(), None).unwrap();
        let address = server.local_addr().unwrap();
        assert!(address.ip().is_loopback());
        let before = self.snapshot();
        let body = json!({"kind":"task","work":self.work,"task":"task","event_id":"accept","expected_revision":before.0.revision,"request":{"status":"accepted"}});
        let (stop, rx) = tokio::sync::oneshot::channel();
        let handle = std::thread::spawn(move || {
            server.serve_until(
                async {
                    let _ = rx.await;
                },
                &mut |_: &swarm_web::NativeJobOutcome| Ok(()),
            )
        });
        let mut denied = false;
        let response = if confined {
            let out = self.child(Some(&address.to_string()), &body);
            denied = out
                .stderr
                .starts_with(b"P001 private-db=permission-denied\n");
            if !out.status.success() {
                self.check(&before, "http/helper-failed", false);
                panic!("Biba HTTP helper failed: {:?}", out.status.code());
            }
            String::from_utf8(out.stdout).unwrap()
        } else {
            let key = fs::read_to_string(
                fs::read_dir(self.root.path().join(".swarm"))
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .find(|p| {
                        p.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("web-session-")
                    })
                    .unwrap(),
            )
            .unwrap();
            let mut socket = TcpStream::connect(address).unwrap();
            let raw = body.to_string();
            write!(socket,"POST /api/v1/action HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nCookie: swarm_session={key}\r\nX-Swarm-CSRF: {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",raw.len()).unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).unwrap();
            response
        };
        stop.send(()).unwrap();
        let report = handle.join().unwrap().unwrap();
        let (head, raw) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap();
        // A refusal before admission is plain text holding only its code. Any
        // other body keeps its form, so the durable state is compared first.
        let plain = head
            .to_ascii_lowercase()
            .contains("content-type: text/plain");
        let reply: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        let code = match reply["failure"]["code"].as_str() {
            Some(code) => code,
            None if plain => raw.trim(),
            None => "no-code",
        };
        self.check(&before, &format!("http/{status}/{code}"), !confined);
        if confined {
            assert!(denied, "private database denial not observed");
            assert_eq!(status, "403");
            // The client only learns a redacted code. The exact cause stays in
            // the server report.
            assert_eq!(code, "web-access-refused");
            let cause = report.first_request_failure.unwrap();
            assert_eq!(cause.code(), "web-session-required");
        } else {
            assert_eq!(status, "200");
            assert_eq!(reply["tasks"][0]["status"], "accepted");
        }
    }

    /// Seed only the active-agent index on a private fixture, never works.
    /// This checks the activity guard independently of the OS or HTTP identity.
    fn active(&self) {
        let mut agent = swarm_engine::Agent::default();
        agent.id = "worker".into();
        agent.work_id = self.work.clone();
        agent.task_id = "task".into();
        agent.status = "running".into();
        agent.workspace = self
            .root
            .path()
            .join(".swarm/swl-p001-output")
            .to_str()
            .unwrap()
            .into();
        let db = rusqlite::Connection::open(self.root.path().join(".swarm/state.db")).unwrap();
        let inserted=db.execute("INSERT INTO agents(id,work_id,task_id,cwd,status,body,request) VALUES('worker',?,'task',?,'running',?,?)",rusqlite::params![self.work,agent.workspace,swarm_engine::encode_model(&agent).unwrap(),b"{}".as_slice()]).unwrap();
        assert_eq!(inserted, 1);
        db.close().unwrap();
    }
}

/// Owner-key authorization with a human policy and no active agent.
#[test]
fn swl_p001_owner_session_accepts_human() {
    Case::new("human").web(false);
}

/// Defect if a confined child self-approves. Check CLI witness first and
/// isolate the no-active-agent case from a second fixture with a running row.
#[test]
#[ignore = "requires the single-threaded helper built by the P001 recipe"]
fn swl_p001_cli_rejects_confined_self_approval() {
    for active in [false, true] {
        Case::new("human").cli(false);
        let case = Case::new("human");
        println!("P001 active={active}");
        if active {
            case.active();
        }
        case.cli(true);
    }
}

/// Defect if the confined child self-approves over TCP without a session.
#[test]
#[ignore = "requires the single-threaded helper built by the P001 recipe"]
fn swl_p001_api_rejects_confined_self_approval() {
    for active in [false, true] {
        Case::new("human").web(false);
        let case = Case::new("human");
        println!("P001 active={active}");
        if active {
            case.active();
        }
        case.web(true);
    }
}

/// A caller with Root access encounters an activity guard, not an identity check.
#[test]
fn swl_p001_active_agent_is_not_identity() {
    Case::new("human").cli(false);
    let case = Case::new("human");
    case.active();
    let before = case.snapshot();
    let mut store = RootStore::open(case.root.path(), true).unwrap();
    let input = json!({"schema_version":1,"event_id":"accept","expected_revision":before.0.revision,"id":"task","status":"accepted"});
    let result = store.execute_external(
        &case.work,
        "task.update",
        &serde_json::to_vec(&input).unwrap(),
        &mut SystemEnvironment,
    );
    store.close().unwrap();
    let code = result
        .as_ref()
        .err()
        .map(|e| e.code())
        .unwrap_or("unexpected-success");
    case.check(&before, code, false);
    assert_eq!(code, "active_agent");
    match result {
        Err(swarm_engine::RootStoreError::Mutation(swarm_engine::WorkEngineError::Guard(e))) => {
            assert_eq!(e.reason(), "task-active-agents")
        }
        _ => panic!("missing task activity guard"),
    }
}

/// Non-regression for a saved automatic policy with an explicit authorized
/// decision. This does not claim autonomous publication or an executed control.
#[test]
fn swl_p001_automatic_policy_owner_acceptance() {
    Case::new("automatic").web(false);
}
