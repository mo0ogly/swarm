//! Exercise the real isolated Lite interfaces. No agent, network or product database.
use serde_json::{json, Value};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::TempDir;
const BIN: &str = env!("CARGO_BIN_EXE_swarm-lite-handoff");
struct Case {
    _tmp: TempDir,
    root: PathBuf,
    repo: PathBuf,
    source: Value,
    key: String,
}
fn ok(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn refused(out: Output, msg: &str) {
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains(msg), "{err}");
}
impl Case {
    fn put(&self, file: &str, v: &Value) {
        fs::write(self.root.join(file), v.to_string()).unwrap()
    }
    fn action(&self, op: &str) -> Command {
        let mut c = Command::new(BIN);
        c.arg(op)
            .arg(&self.root)
            .arg(&self.repo)
            .args([self.key.as_str(), if op == "plan" { "-" } else { "7" }]);
        c
    }
    fn call(&self, op: &str) -> Output {
        self.action(op).output().unwrap()
    }
    fn lite(&self, args: &[&str]) -> Value {
        ok(Command::new("python3")
            .current_dir(&self.repo)
            .args(["-B", "-m", "swarm_lite.controller", "--db"])
            .arg(self.root.join("lite.sqlite3"))
            .args(args)
            .output()
            .unwrap())
    }
    fn new() -> Self {
        Self::with_thread("fixture-thread")
    }
    fn with_thread(thread: &str) -> Self {
        let tmp = tempfile::tempdir_in(env::var("PQ02_TEST_ROOT").unwrap()).unwrap();
        let root = tmp.path().join("private");
        let project = tmp.path().join("project");
        use std::os::unix::fs::DirBuilderExt;
        for d in [&root, &project] {
            fs::DirBuilder::new().mode(0o700).create(d).unwrap()
        }
        let source = json!({"schema":1,"task":"review","attempt":"a2","thread":thread,"project":project,"revision":7,"producer":"author","coordinator":"owner","reviewer":"reader","report_sha256":"a".repeat(64),"objective":"Read supplied evidence","expected_delivery":"Report","authorized":true,"ready":true,"read_only":true});
        let mut c = Self {
            _tmp: tmp,
            root,
            repo: env::var("LITE").unwrap().into(),
            source,
            key: "-".into(),
        };
        c.put("source.json", &c.source);
        let plan = ok(c.call("plan"));
        c.key = plan["tasks"][0]["id"].as_str().unwrap().into();
        c.put("plan.json", &plan);
        c.lite(&["init", c.root.join("plan.json").to_str().unwrap()]);
        c
    }
    fn approve(&self) {
        self.lite(&["approve", &self.key, "--revision", "7", "--by", "owner"]);
    }
}
#[test]
fn concurrent_claim_and_reopen() {
    let c = Case::new();
    refused(c.call("claim"), "unauthorized");
    c.approve();
    let a = c
        .action("claim")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let b = c.call("claim");
    let a = a.wait_with_output().unwrap();
    assert_ne!(a.status.success(), b.status.success());
    let v = ok(if a.status.success() { a } else { b });
    assert_eq!(v, ok(c.call("prepare")));
    assert!(!v.to_string().contains("token"));
    assert_eq!(v["envelope"]["task"], c.key);
    assert_eq!(v["thread"], c.source["thread"]);
    refused(c.call("claim"), "unexpected Lite state");
}
#[test]
fn current_source_at_action() {
    let c = Case::new();
    c.approve();
    for (k, v) in [
        ("thread", json!("other")),
        ("attempt", json!("a3")),
        ("revision", json!(8)),
        ("ready", json!(false)),
        ("authorized", json!(false)),
        ("read_only", json!(false)),
        ("reviewer", json!("owner")),
    ] {
        let mut s = c.source.clone();
        s[k] = v;
        c.put("source.json", &s);
        assert!(!c.call("claim").status.success(), "{k}");
    }
    assert_eq!(c.lite(&["status"])["tasks"][0]["state"], "ready");
    c.put("source.json", &c.source);
    ok(c.call("claim"));
}
#[test]
fn artifact_requires_independent_decision_and_unique_receipt() {
    let c = Case::new();
    c.approve();
    ok(c.call("claim"));
    let file = c.root.join("review.txt");
    fs::write(&file, "Read record and checked provenance").unwrap();
    let r = ok(Command::new(BIN)
        .args(["result", &c.key, "7"])
        .arg(&file)
        .output()
        .unwrap());
    c.put("result.json", &r);
    let mut stale = r.clone();
    stale["revision"] = json!(6);
    c.put("result.json", &stale);
    refused(c.call("inspect"), "wrong artifact");
    c.put("result.json", &r);
    let inspected = ok(c.call("inspect"));
    assert_eq!(inspected["artifact"], fs::read_to_string(&file).unwrap());
    assert_eq!(inspected["receipt"], r);
    refused(c.call("accept"), "No such file");
    let mut d =
        json!({"coordinator":"reader","reviewer":"reader","thread":"fixture-thread","receipt":r});
    c.put("decision.json", &d);
    refused(c.call("accept"), "decision mismatch");
    d["coordinator"] = json!("owner");
    c.put("decision.json", &d);
    fs::write(&file, "modified").unwrap();
    refused(c.call("accept"), "wrong artifact");
    fs::write(&file, "Read record and checked provenance").unwrap();
    let mut s = c.source.clone();
    s["revision"] = json!(8);
    c.put("source.json", &s);
    refused(c.call("accept"), "stale event");
    c.put("source.json", &c.source);
    let receipt = ok(c.call("accept"));
    assert_eq!(receipt["verified"], r);
    assert_eq!(receipt["swarm_closed"], false);
    refused(c.call("accept"), "unexpected Lite state");
    assert_eq!(ok(c.call("verify")), receipt);
    let rows = c.lite(&["status"]);
    assert_eq!(rows["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(rows["tasks"][0]["receipt"], r["deliverable"]);
    println!(
        "Isolated controller readback {}",
        json!({"source":c.source,"inspection":inspected,"status":rows,"verification":receipt})
    );
    fs::write(&file, "changed after receipt").unwrap();
    refused(c.call("verify"), "wrong artifact");
}
/// The real trigger executes a local argv recorder, never a native conversation.
#[test]
fn ready_event_real_trigger_once_no_native_claim() {
    let c = Case::new();
    c.approve();
    let project = PathBuf::from(c.source["project"].as_str().unwrap());
    let mut cfg = json!({"project":project,"session":"wrong","argv":["python3","-IB","-c","import sys;open('observed','a').write(sys.argv[1]+' '+sys.argv[2]+'\\n')","{session}"]});
    c.put("resume.json", &cfg);
    refused(c.call("ready"), "wrong trigger scope");
    cfg["session"] = c.source["thread"].clone();
    c.put("resume.json", &cfg);
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        c.root.join("resume.json"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    refused(c.call("ready"), "exit status: 3");
    let rec = Command::new("python3")
        .arg("-IB")
        .arg(c.repo.join("integrations/continuity-lab/reprise.py"))
        .current_dir(&project)
        .env("SWARM_LITE_LAB_DIR", &c.root)
        .args([
            "record",
            "--session",
            "fixture-thread",
            "--task",
            &c.key,
            "--revision",
            "7",
            "--state",
            "ready",
            "--evidence",
            "fixture",
        ])
        .output()
        .unwrap();
    assert!(
        rec.status.success(),
        "{}",
        String::from_utf8_lossy(&rec.stderr)
    );
    assert_eq!(ok(c.call("ready"))["same_thread_effect"], "unverified");
    refused(c.call("ready"), "exit status: 4");
    let observed = fs::read_to_string(project.join("observed")).unwrap();
    assert_eq!(observed.lines().count(), 1);
    assert!(
        observed.starts_with("fixture-thread ")
            && observed.contains(&c.key)
            && observed.contains("révision 7")
    );
    println!("Real trigger, argv recorder only: {observed}");
}
/// An interrupted claim must remain blocked, even across a new CLI process.
#[test]
fn uncertain_claim_and_busy_publisher_are_not_replayed() {
    let c = Case::new();
    c.approve();
    let lock = fs::File::open(&c.root).unwrap();
    lock.lock().unwrap();
    refused(c.call("claim"), "coordinator busy");
    drop(lock);
    ok(c.call("claim"));
    let marked=ok(Command::new("python3").args(["-IB","-c",r#"import sys,pathlib
sys.path.insert(0,sys.argv[1])
from swarm_lite.controller import main
root=pathlib.Path(sys.argv[2])
sys.argv=['controller','--db',str(root/'lite.sqlite3'),'unknown',sys.argv[3],'--revision','7','--token',(root/'claim').read_text(),'--reason','fixture interrupted']
sys.exit(main())"#]).arg(&c.repo).arg(&c.root).arg(&c.key).output().unwrap());
    assert_eq!(marked["state"], "unknown");
    for action in ["claim", "prepare", "ready"] {
        refused(c.call(action), "unexpected Lite state")
    }
    assert_eq!(c.lite(&["status"])["tasks"][0]["state"], "unknown");
}

/// Even an approved Lite task with an active observation must never reserve or launch.
#[test]
fn active_observation_refuses_native_dispatch() {
    let c = Case::new();
    c.approve();
    c.put("stop.json",&json!({"schema":1,"task":c.key,"revision":7,"thread":c.source["thread"],"turn":"00000000-0000-0000-0000-000000000001","status":"active","coordinator":"owner","client":"/absent/codex","client_sha256":"a".repeat(64)}));
    refused(c.call("codex"), "missing matching idle observation");
    assert!(!c.root.join("codex.json").exists());
    assert!(!c.root.join("claim").exists());
    assert!(!c.root.join("swarm-lite-lab.sqlite3").exists());
    assert_eq!(c.lite(&["status"])["tasks"][0]["state"], "ready");
}

/// Fire actually captures stdout and discards stderr. Check the real callback
/// failure channel in a private lab without starting a Codex client.
#[test]
fn fire_preserves_redacted_callback_failure() {
    let c = Case::new();
    let lab = c.repo.join("integrations/continuity-lab");
    let project = PathBuf::from(c.source["project"].as_str().unwrap());
    let invoke = |script: &str| {
        let mut cmd = Command::new("python3");
        cmd.arg("-IB")
            .arg(lab.join(script))
            .current_dir(&project)
            .env("SWARM_LITE_LAB_DIR", &c.root);
        cmd
    };
    let rec = invoke("reprise.py")
        .args([
            "record",
            "--session",
            "failure-fixture",
            "--task",
            &c.key,
            "--revision",
            "7",
            "--state",
            "ready",
            "--evidence",
            "fixture",
        ])
        .output()
        .unwrap();
    assert!(rec.status.success());
    c.put("failure.json",&json!({"project":project,"session":"failure-fixture","argv":[BIN,"codex-client","private-test-value","{session}"]}));
    use std::os::unix::fs::PermissionsExt;
    let cfg = c.root.join("failure.json");
    fs::set_permissions(&cfg, fs::Permissions::from_mode(0o600)).unwrap();
    let v = ok(invoke("resume_trigger.py")
        .args(["fire", "--config"])
        .arg(&cfg)
        .args(["--task", &c.key, "--revision", "7"])
        .output()
        .unwrap());
    assert_eq!(v["exit_code"], 1);
    let wire = v["stdout"].as_str().unwrap();
    let parsed: Value = serde_json::from_str(wire).unwrap();
    assert_eq!(parsed["stage"], "setup");
    assert!(!wire.contains("private-test-value"));
    assert_eq!(
        c.lite(&["status"])["tasks"][0]["state"],
        "awaiting_approval"
    );
}

/// Resolve a real fixture file, never execute it, and reject a missing or relative pin.
#[test]
fn desktop_identity_is_explicit_and_never_uses_path() {
    let tmp = tempfile::tempdir_in(env::var("PQ02_TEST_ROOT").unwrap()).unwrap();
    let client = tmp.path().join("codex");
    fs::write(&client, b"abc").unwrap();
    let identity = ok(Command::new(BIN)
        .arg("desktop-identity")
        .env("CODEX_APP_RUNTIME_CLI_PATH", &client)
        .output()
        .unwrap());
    assert_eq!(identity["client_origin"], "desktop");
    assert_eq!(identity["client"], client.to_str().unwrap());
    assert_eq!(
        identity["client_sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    refused(
        Command::new(BIN)
            .arg("desktop-identity")
            .env_remove("CODEX_APP_RUNTIME_CLI_PATH")
            .output()
            .unwrap(),
        "Desktop client unavailable",
    );
    refused(
        Command::new(BIN)
            .arg("desktop-identity")
            .env("CODEX_APP_RUNTIME_CLI_PATH", "codex")
            .output()
            .unwrap(),
        "absolute Desktop path required",
    );
}

/// Synthetic reconciled exit with real Lite claim. No native client or message is launched.
#[test]
fn public_handoff_requires_reconciliation_and_is_single_use() {
    use sha2::{Digest, Sha256};
    let c = Case::with_thread("00000000-0000-0000-0000-000000000002");
    c.approve();
    let envelope = ok(c.call("claim"));
    let turn = "00000000-0000-0000-0000-000000000001";
    let client = c.root.join("codex");
    fs::write(&client, b"fixture").unwrap();
    let stop = json!({"schema":1,"task":c.key,"revision":7,"thread":c.source["thread"],"turn":turn,"status":"idle","coordinator":"owner","client":client,"client_sha256":"a".repeat(64)});
    c.put("stop.json", &stop);
    let stamp = format!("{:x}", Sha256::digest(stop.to_string()));
    let failure = json!({"schema":1,"task":c.key,"revision":7,"stop_sha256":stamp,"failure":{"stage":"client_exit","code":1,"hint":"other","signal":null,"os_error":null}});
    c.put("client-exit.json", &failure);
    let approval = json!({"schema":1,"task":c.key,"revision":7,"thread":c.source["thread"],"turn":turn,"coordinator":"owner","attempt":"a2","no_effect":true,"authorized":true});
    let home = c.root.join("home");
    let scripts = home.join(".codex/skills/reprise-mandat/scripts");
    fs::create_dir_all(&scripts).unwrap();
    let script = scripts.join("reprise.py");
    let view = json!({"register":"present","ready":[{"task":"review","revision":7,"available":false}],"plan_check":{"checks":[{"task":"review","revision":7,"check":"review_ready"}]}});
    let run = || {
        c.action("public-handoff")
            .env("HOME", &home)
            .output()
            .unwrap()
    };
    fs::write(&script, format!("print('{view}')")).unwrap();
    c.put("recovery.json", &approval);
    for (field, wrong) in [
        ("thread", json!(turn)),
        ("turn", json!(c.source["thread"])),
        ("attempt", json!("a3")),
        ("authorized", json!(false)),
        ("no_effect", json!(false)),
    ] {
        let mut bad = approval.clone();
        bad[field] = wrong;
        c.put("recovery.json", &bad);
        refused(run(), "public reconciliation mismatch");
    }
    c.put("recovery.json", &approval);
    fs::write(&script, "print('{}')").unwrap();
    refused(run(), "missing readiness");
    fs::write(&script, format!("print('{view}')")).unwrap();
    let mut bad = failure.clone();
    bad["failure"]["stage"] = json!("witness");
    c.put("client-exit.json", &bad);
    refused(run(), "unconfirmed client exit");
    c.put("client-exit.json", &failure);
    c.put("result.json", &json!({}));
    refused(run(), "possible effect");
    fs::remove_file(c.root.join("result.json")).unwrap();
    assert!(!c.root.join("public-reserved.json").exists());
    assert_eq!(ok(run()), envelope);
    refused(run(), "already reserved");
    assert_eq!(c.lite(&["status"])["tasks"][0]["state"], "claimed");
}
