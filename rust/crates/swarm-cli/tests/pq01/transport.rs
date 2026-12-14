//! Real process handshakes with isolated Roots. No caller-selected HTTP authority.
use super::super::{http, Owned};
use super::*;
use authority::{control::parent::Parent, trust_action::Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::process::{ChildStdout, Stdio};

struct Client {
    proc: Owned,
    out: BufReader<ChildStdout>,
    request: Request,
}
impl Client {
    /// Prepare one genuine command, retaining its physical nonce until EOF.
    fn prepare(root: &Path, source: &Path, input: &Path, serve: bool) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_swarm-rust"));
        cmd.arg("--root")
            .arg(root)
            .args([
                "--json",
                "trust",
                if serve {
                    "enrollment-serve"
                } else {
                    "enrollment-call"
                },
                "mandate-create",
            ])
            .arg(source);
        if serve {
            cmd.arg("127.0.0.1:0");
        }
        let mut proc = Owned(
            cmd.arg("--input")
                .arg(input)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut out = BufReader::new(proc.0.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).expect("prepared event");
        assert_eq!(v["event"], "trust-enrollment-prepared");
        assert_eq!(v["authority"], false);
        let request = Request::new(
            v["root_digest"].as_str().unwrap(),
            Operation::MandateCreate,
            v["request_digest"].as_str().unwrap(),
        )
        .unwrap();
        Self { proc, out, request }
    }
    /// Write the private frame, then close stdin. The password stays off argv.
    fn send(&mut self, frame: &str, call: bool) {
        let mut pipe = self.proc.0.stdin.take().unwrap();
        pipe.write_all(frame.as_bytes()).unwrap();
        if call {
            pipe.write_all(b"STARTUP_FIXTURE_PASSWORD").unwrap();
        }
    }
    /// Verify terminal exit and diagnostics without logging sensitive responses.
    fn finish(mut self, expected: &str) {
        let mut out = String::new();
        self.out.read_to_string(&mut out).unwrap();
        let status = self.proc.0.wait().unwrap();
        let mut err = String::new();
        self.proc
            .0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        for s in [&out, &err] {
            safe(s);
        }
        if expected == "recorded" {
            assert!(status.success());
            let v: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(v["publication"], "recorded");
        } else {
            assert!(!status.success() && out.is_empty());
            assert!(err.contains(expected), "unexpected CLI refusal class");
            assert!(!err.contains("result_json"));
        }
        println!("TRANSPORT_CLI {expected} exit={}", status.code().unwrap());
    }
}
/// Test-only diagnostic guard. Never print the examined body.
fn safe(s: &str) {
    for marker in [
        "STARTUP_FIXTURE_PASSWORD",
        "DIRECT_FIXTURE_TOKEN",
        "parent.sqlite",
        "head.json",
        "private-parent",
        "swarm-trust-source-v2",
    ] {
        assert!(!s.contains(marker), "private diagnostic");
    }
}
/// Issue an HTTP request with genuine session and CSRF. A forged parent
/// header must never supply authority or override the protected checkpoint.
fn post(
    addr: &str,
    cookie: &str,
    csrf: &str,
    raw: &[u8],
    auth: Option<&str>,
    status: u16,
    code: &str,
) {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
    let mut sock = std::net::TcpStream::connect(addr).unwrap();
    let credential = match auth {
        Some("Enrollment") => format!(
            "Authorization: Enrollment {}\r\n",
            B64.encode(b"STARTUP_FIXTURE_PASSWORD")
        ),
        Some("Bearer") => "Authorization: Bearer DIRECT_FIXTURE_TOKEN\r\n".to_owned(),
        None => String::new(),
        _ => panic!("unknown test credential"),
    };
    let req=format!("POST /api/v1/trust-actions?action=mandate-create HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nOrigin: http://{addr}\r\nCookie: {cookie}\r\nX-Swarm-CSRF: {csrf}\r\nX-Swarm-Parent-Head: 1\r\n{credential}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",raw.len());
    sock.write_all(req.as_bytes()).unwrap();
    sock.write_all(raw).unwrap();
    let mut s = String::new();
    sock.read_to_string(&mut s).unwrap();
    safe(&s);
    let (header, body) = s.split_once("\r\n\r\n").unwrap();
    let observed: u16 = header.split_whitespace().nth(1).unwrap().parse().unwrap();
    println!("TRANSPORT_HTTP {observed}");
    assert_eq!(observed, status);
    let v: Value = serde_json::from_str(body).unwrap();
    if status == 200 {
        assert_eq!(v["object_id"], "mandate");
        assert_eq!(v["content_redacted"], true);
    } else {
        assert!(v.get("object_id").is_none() && v.get("result_json").is_none());
        assert_eq!(v["error"], code);
    }
}
/// Bind the prepared server and obtain a real session without submitting a mutation.
fn connect(server: &mut Client, web: &Path, frame: &str) -> (String, String, String) {
    server.send(&frame, false);
    let mut line = String::new();
    server.out.read_line(&mut line).unwrap();
    let bound: Value = serde_json::from_str(&line).expect("loopback bind");
    assert_eq!(bound["event"], "trust-enrollment-bound");
    let addr = bound["address"].as_str().unwrap();
    assert!(addr.starts_with("127.0.0.1:"));
    let digest = format!("{:x}", Sha256::digest(addr.as_bytes()));
    let session = fs::read_to_string(
        web.join(".swarm")
            .join(format!("web-session-{}", &digest[..16])),
    )
    .unwrap();
    let cookie = format!("swarm_session_{}={session}", &digest[..12]);
    let sess = http(addr, &cookie, "/api/v1/native-session", None, "");
    let csrf = sess["csrf_token"].as_str().unwrap();
    (addr.to_owned(), cookie, csrf.to_owned())
}
/// Drain this fixture and count recorded and replayed jobs independently.
fn shutdown(server: &mut Client, count: usize) {
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(server.proc.0.id() as i32).unwrap(),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let mut logs = String::new();
    server.out.read_to_string(&mut logs).unwrap();
    assert!(server.proc.0.wait().unwrap().success());
    safe(&logs);
    let mut err = String::new();
    server
        .proc
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    safe(&err);
    let jobs = logs
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    for label in ["recorded", "replayed"] {
        assert_eq!(
            jobs.iter()
                .filter(|v| v["trust_publication"] == label)
                .count(),
            count
        );
    }
}
/// Replace only a disposable fixture checkpoint. Failure aborts the case.
fn checkpoint(dir: &Path, head: &Head) {
    let staged = dir.join("new");
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&staged)
        .unwrap();
    serde_json::to_writer(&mut file, head).unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::rename(staged, dir.join("head.json")).unwrap();
    fs::File::open(dir).unwrap().sync_all().unwrap();
}
/// Bind all fresh CLI/HTTP permissions into one unchanged business grant.
/// Withdraw the parent only. Reconcile one inert receipt after cold restore.
#[test]
#[ignore = "explicit trusted SWARM2 fixture storage and loopback only"]
fn delegated_transports() {
    let area = PathBuf::from(std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA").unwrap());
    assert!(area.is_absolute() && area.read_dir().unwrap().next().is_none());
    let scratch = tempfile::Builder::new()
        .prefix("transport-")
        .tempdir_in(&area)
        .unwrap()
        .keep();
    fs::set_permissions(&scratch, fs::Permissions::from_mode(0o700)).unwrap();
    let dir = scratch.join("private-parent");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let key = SigningKey::from_bytes(&[19; 32]);
    let pin = key.verifying_key().to_bytes();
    let ctx = Context::new();
    let path = dir.join("parent.sqlite");
    let writer = Journal::open(&ctx, &path, &pin, [23; 32]).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let (original, source, work) = root_in(&scratch);
    let original = original.keep();
    let raw = command();
    let input = scratch.join("input");
    fs::write(&input, &raw).unwrap();
    let plan = scope(&original, &work);
    let initial = source
        .trust_enrollment_request(Operation::MandateCreate, &raw)
        .unwrap();
    let principal = swarm_identity_contract::Principal {
        id: "operator".into(),
        kind: "human".into(),
        issuer: "https://fixture.invalid".into(),
        subject: "stable-person".into(),
    };
    let terms = Parent::intent(initial.request(), &principal, &plan, &"0b".repeat(32), 1).unwrap();
    initial.close().unwrap();
    source.close().unwrap();
    let genesis = Head::default();
    let p1 = writer
        .apply(
            &ctx,
            &genesis,
            &sign_change(&key, [23; 32], &genesis, "enroll", "parent", &terms).unwrap(),
        )
        .unwrap();
    checkpoint(&dir, &p1);
    let parent = Parent::open(&ctx, &path, pin, [23; 32], "parent", 1).unwrap();
    let archive = scratch.join("s0");
    snapshot(&[
        "capture",
        "--fixture-root",
        original.to_str().unwrap(),
        "--output",
        archive.to_str().unwrap(),
    ]);
    let manifest = fs::read(archive.join("manifest.json")).unwrap();
    let web = scratch.join("web");
    let cli = scratch.join("cli");
    let fresh = scratch.join("fresh");
    let new_web = scratch.join("new-web");
    for root in [&web, &cli, &fresh, &new_web] {
        restore(&archive, &manifest, root);
    }
    let untouched = state(&fresh);
    let declaration = scratch.join("source.json");
    let mut server = Client::prepare(&web, &declaration, &input, true);
    let mut new_server = Client::prepare(&new_web, &declaration, &input, true);
    let mut commands = Vec::new();
    for root in [&cli, &fresh, &fresh, &fresh, &fresh, &cli, &fresh] {
        commands.push(Client::prepare(root, &declaration, &input, false));
    }
    let rights = std::iter::once(&server)
        .chain(std::iter::once(&new_server))
        .chain(commands.iter())
        .map(|c| parent.permission(&c.request))
        .collect::<Vec<_>>();
    parent.close().unwrap();
    let mut f = fixture::Fixture::build_for_trust_actions(rights.clone(), plan.clone(), 1);
    f.retain_directory();
    fs::copy(&f.path, &declaration).unwrap();
    fs::set_permissions(&declaration, fs::Permissions::from_mode(0o600)).unwrap();
    let proj = [23u8; 32];
    let cfg = json!({"directory":dir,"key":pin,"project":proj,"id":"parent","generation":1});
    let frame = format!("swarm-trust-source-v2\n{}\n{cfg}\n", f.pin);
    let direct = format!("swarm-trust-source-v1\n{}\n", f.pin);
    let mut commands = commands.into_iter();
    let mut call = |packet: &str, expected: &str| {
        let mut child = commands.next().unwrap();
        child.send(packet, true);
        child.finish(expected);
    };
    call(&frame, "recorded");
    let committed = state(&cli);
    assert_ne!(committed, untouched);
    let (addr, cookie, csrf) = connect(&mut server, &web, &frame);
    let addr = addr.as_str();
    let csrf = csrf.as_str();
    let (other, second_cookie, second_csrf) = connect(&mut new_server, &new_web, &frame);
    let send =
        |status, code: &str| post(addr, &cookie, csrf, &raw, Some("Enrollment"), status, code);
    send(200, "");
    let recorded = state(&web);
    assert_ne!(recorded, untouched);
    for bytes in [&committed, &recorded] {
        let st: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(st["mandates"].as_object().unwrap().len(), 1);
        assert_eq!(
            st["evidence"].as_array().unwrap().last().unwrap()["identity_context"]["principal_id"],
            "operator"
        );
    }
    let effects = scratch.join("receiver.sqlite");
    let receipt = receiver(&effects, &work, &terms, true).unwrap();
    println!("TRANSPORT_VALID cli_and_http_recorded");
    for auth in [Some("Bearer"), None] {
        post(
            addr,
            &cookie,
            csrf,
            &raw,
            auth,
            400,
            "trust-enrollment-required",
        );
        assert_eq!(state(&web), recorded);
    }
    println!("TRANSPORT_NO_FALLBACK bearer_and_absent_refused");
    call(&direct, "authorization_required");
    fs::rename(dir.join("head.json"), dir.join("held")).unwrap();
    call(&frame, "trust-enrollment-authority");
    send(500, "trust-enrollment-authority");
    assert_eq!(state(&fresh), untouched);
    assert_eq!(state(&web), recorded);
    checkpoint(&dir, &p1);
    send(200, "");
    assert_eq!(state(&web), recorded);
    println!("TRANSPORT_RECOVERED missing_head_denied then_replayed");
    let revoke = sign_change(&key, [23; 32], &p1, "revoke", "parent", &[]).unwrap();
    let p2 = writer.apply(&ctx, &p1, &revoke).unwrap();
    call(&frame, "trust-enrollment-authority");
    send(500, "trust-enrollment-authority");
    checkpoint(&dir, &p2);
    call(&frame, "authorization_required");
    call(&frame, "authorization_required");
    send(403, "authorization_required");
    assert_eq!(state(&new_web), untouched);
    post(
        &other,
        &second_cookie,
        &second_csrf,
        &raw,
        Some("Enrollment"),
        403,
        "authorization_required",
    );
    assert_eq!(state(&new_web), untouched);
    println!("TRANSPORT_NEW_HTTP first_post_denied");
    call(&frame, "authorization_required");
    assert_eq!(commands.len(), 0);
    assert_eq!(state(&cli), committed);
    assert_eq!(state(&fresh), untouched);
    assert_eq!(state(&web), recorded);
    println!("TRANSPORT_PARENT_ONLY stale_denied fresh_and_replay_denied");
    shutdown(&mut server, 1);
    shutdown(&mut new_server, 0);
    let h = &f.doc.control.authority_head;
    f.business
        .with_active(&ctx, h, "business-grant", |r| {
            let doc = authority::decode(&r.body).unwrap();
            assert!(rights.iter().all(|p| doc.permissions.contains(p)));
            Ok(())
        })
        .unwrap();
    let recovery = scratch.join("recovery");
    restore(&archive, &manifest, &recovery);
    assert_eq!(scope(&recovery, &work), plan);
    assert_eq!(state(&recovery), untouched);
    observe(&writer, &path, &p2, &[]);
    observe(
        &f.business,
        Path::new(&f.doc.control.journal_path),
        h,
        &["business-grant"],
    );
    let db =
        Connection::open_with_flags(&effects, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let n: i64 = db
        .query_row("SELECT count(*) FROM effects", [], |row| row.get(0))
        .unwrap();
    let id: i64 = db
        .query_row(
            "SELECT id FROM effects WHERE intent=?1 AND terms=?2",
            rusqlite::params![work, terms],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!((id, format!("{:x}", Sha256::digest(&terms))), receipt);
    db.close().unwrap();
    writer.close().unwrap();
    f.close();
    println!(
        "TRANSPORT_RESTORED business_active receipt={} no_redelivery",
        id
    );
}
