//! End-to-end deterministic qualification for APEX H05-Geoffrey-Swarm-R3:
//! real `swarm-rust` CLI product surface (`swarm-rust trust effect-bridge
//! commit|reconcile|recover-post-sync`) governed fail-closed by persisted
//! `http_egress` policy, plus direct closure of R2 r2 P3 notes (`EgressPortDenied`
//! and `require_idempotency_key_echo` on post-Gap-2 recovery).
//!
//! Scope limit: isolated loopback HTTP/1 simulation only; no live provider,
//! external internet egress, OS confinement against same-UID writers, or
//! Swarm-Lite (`H05-Geoffrey-Lite-R1`) behavior is claimed here.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};
use swarm_web::trust_http_connector::{
    BridgeError, BridgeOutcome, RemoteEffectOutcome, TrustLoopbackEffectBridge,
};

const ADMIN: &str = "h05-r3-admin-token-0001";
const REQUESTER: &str = "h05-r3-requester-token-1";
const APPROVER: &str = "h05-r3-approver-token-1";
const EFFECT: &str = "h05-r3-effect-secret-token-98765";

static PROCESS_ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    prev_tmpdir: Option<std::ffi::OsString>,
    prev_token: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn enter(token: &str) -> Self {
        let prev_tmpdir = std::env::var_os("TMPDIR");
        let prev_token = std::env::var_os("SWARM_TRUST_TOKEN");
        std::env::set_var("SWARM_TRUST_TOKEN", token);
        Self {
            prev_tmpdir,
            prev_token,
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev_tmpdir {
            Some(v) => std::env::set_var("TMPDIR", v),
            None => std::env::remove_var("TMPDIR"),
        }
        match &self.prev_token {
            Some(v) => std::env::set_var("SWARM_TRUST_TOKEN", v),
            None => std::env::remove_var("SWARM_TRUST_TOKEN"),
        }
    }
}

#[derive(Clone)]
enum EchoMode {
    Exact,
    Omit,
    Wrong(String),
}

#[derive(Clone)]
enum PostBehavior {
    Normal,
    CommitThenDrop,
}

#[derive(Clone)]
enum GetBehavior {
    Normal,
    Status(u16),
}

struct PeerState {
    post_count: usize,
    get_count: usize,
    receipts: BTreeMap<String, (String, String)>,
    post_behavior: PostBehavior,
    get_behavior: GetBehavior,
    echo_mode: EchoMode,
    next_post_receipt_id: Option<String>,
    on_post: Option<Box<dyn FnOnce() + Send>>,
}

impl Default for PeerState {
    fn default() -> Self {
        Self {
            post_count: 0,
            get_count: 0,
            receipts: BTreeMap::new(),
            post_behavior: PostBehavior::Normal,
            get_behavior: GetBehavior::Normal,
            echo_mode: EchoMode::Exact,
            next_post_receipt_id: None,
            on_post: None,
        }
    }
}

struct LoopbackPeer {
    addr: SocketAddr,
    state: Arc<Mutex<PeerState>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackPeer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(PeerState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let state_bg = Arc::clone(&state);
        let stop_bg = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => handle_peer_conn(stream, &state_bg),
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn counts(&self) -> (usize, usize) {
        let st = self.state.lock().unwrap();
        (st.post_count, st.get_count)
    }
}

impl Drop for LoopbackPeer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_http1_request(stream: &mut TcpStream) -> Option<(String, String, Option<String>, Vec<u8>)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let head = std::str::from_utf8(&buf[..header_end]).ok()?.to_owned();
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut content_len = 0usize;
    let mut idempotency_key = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_len = vt.parse().ok()?;
            } else if kl == "idempotency-key" {
                idempotency_key = Some(vt.trim_matches('"').to_owned());
            }
        }
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_len);
    Some((method, path, idempotency_key, body))
}

fn echo_header_line(mode: &EchoMode, key: &str) -> String {
    match mode {
        EchoMode::Exact => format!("Idempotency-Key: \"{key}\"\r\n"),
        EchoMode::Omit => String::new(),
        EchoMode::Wrong(other) => format!("Idempotency-Key: \"{other}\"\r\n"),
    }
}

fn send_http1_json(stream: &mut TcpStream, status: u16, extra_headers: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Content",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn handle_peer_conn(mut stream: TcpStream, state: &Arc<Mutex<PeerState>>) {
    let Some((method, path, key_hdr, body)) = read_http1_request(&mut stream) else {
        return;
    };
    if method == "POST" && path == "/effects" {
        let key = key_hdr.unwrap_or_default();
        let parsed: Value = serde_json::from_slice(&body).unwrap_or_default();
        let digest = parsed["action_digest"].as_str().unwrap_or("").to_owned();
        let (callback, post_behavior, echo_mode, receipt_id, replayed) = {
            let mut st = state.lock().unwrap();
            st.post_count += 1;
            let cb = st.on_post.take();
            let pb = st.post_behavior.clone();
            let em = st.echo_mode.clone();
            if let Some((existing_rcpt, existing_digest)) = st.receipts.get(&key).cloned() {
                if existing_digest != digest {
                    drop(st);
                    send_http1_json(&mut stream, 422, "", b"{\"error\":\"mismatch\"}");
                    return;
                }
                (cb, pb, em, existing_rcpt, true)
            } else {
                let rcpt = st
                    .next_post_receipt_id
                    .take()
                    .unwrap_or_else(|| format!("rcpt-r3-{}", st.post_count));
                st.receipts.insert(key.clone(), (rcpt.clone(), digest.clone()));
                (cb, pb, em, rcpt, false)
            }
        };
        if let Some(cb) = callback {
            cb();
        }
        if matches!(post_behavior, PostBehavior::CommitThenDrop) {
            return;
        }
        let payload = serde_json::to_vec(&json!({
            "idempotency_key": key,
            "receipt_id": receipt_id,
            "action_digest": digest,
            "replayed": replayed,
        }))
        .unwrap();
        let status = if replayed { 200 } else { 201 };
        let hdrs = echo_header_line(&echo_mode, &key);
        send_http1_json(&mut stream, status, &hdrs, &payload);
    } else if method == "GET" && path.starts_with("/receipts/") {
        let key = path.trim_start_matches("/receipts/").to_owned();
        let (get_behavior, echo_mode, found) = {
            let mut st = state.lock().unwrap();
            st.get_count += 1;
            (
                st.get_behavior.clone(),
                st.echo_mode.clone(),
                st.receipts.get(&key).cloned(),
            )
        };
        match get_behavior {
            GetBehavior::Status(code) => {
                send_http1_json(&mut stream, code, "", b"{\"error\":\"override\"}");
            }
            GetBehavior::Normal => match found {
                Some((rcpt, digest)) => {
                    let payload = serde_json::to_vec(&json!({
                        "idempotency_key": key,
                        "receipt_id": rcpt,
                        "action_digest": digest,
                        "replayed": true,
                    }))
                    .unwrap();
                    let hdrs = echo_header_line(&echo_mode, &key);
                    send_http1_json(&mut stream, 200, &hdrs, &payload);
                }
                None => {
                    let hdrs = echo_header_line(&echo_mode, &key);
                    send_http1_json(&mut stream, 404, &hdrs, b"{\"error\":\"not-found\"}")
                }
            },
        }
    } else {
        send_http1_json(&mut stream, 404, "", b"{\"error\":\"route\"}");
    }
}

fn swarm_bin() -> &'static str {
    env!("CARGO_BIN_EXE_swarm-rust")
}

fn run_cli(
    root: &Path,
    args: &[&str],
    token: Option<&str>,
    input_json: Option<&Value>,
) -> (i32, String, String) {
    let mut cmd = Command::new(swarm_bin());
    cmd.args(args);
    cmd.arg("--root").arg(root);
    let _tmp_input = if let Some(val) = input_json {
        let file = tempfile::NamedTempFile::new_in(root).unwrap();
        std::fs::write(file.path(), serde_json::to_vec(val).unwrap()).unwrap();
        cmd.arg("--input").arg(file.path());
        Some(file)
    } else {
        None
    };
    cmd.env_remove("SWARM_TRUST_TOKEN");
    if let Some(tok) = token {
        cmd.env("SWARM_TRUST_TOKEN", tok);
    }
    let output = cmd.output().unwrap();
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        !stdout.contains(EFFECT) && !stderr.contains(EFFECT),
        "SWARM_TRUST_TOKEN leaked in CLI output!\nstdout={stdout}\nstderr={stderr}"
    );
    (code, stdout, stderr)
}

fn base_identities() -> Value {
    json!([
        {"subject": "admin", "roles": ["admin"], "integrity": 3, "token": ADMIN},
        {"subject": "requester", "roles": ["requester"], "integrity": 1, "token": REQUESTER},
        {"subject": "approver", "roles": ["approver"], "integrity": 2, "token": APPROVER},
        {"subject": "effect-actor", "roles": ["effect"], "integrity": 2, "token": EFFECT}
    ])
}

fn base_policy() -> Value {
    json!({
        "mandate_ttl_seconds": 3600,
        "unknown_reconcile_seconds": 0,
        "evidence_retention_days": 365,
        "require_separation": true
    })
}

fn setup_root_with_config(http_egress: Option<Value>) -> tempfile::TempDir {
    let dir = {
        let _guard = PROCESS_ENV_LOCK.lock().unwrap();
        tempfile::tempdir().unwrap()
    };
    let (code, _out, err) = run_cli(dir.path(), &["init", "--json"], None, None);
    assert_eq!(code, 0, "init failed: {err}");
    let mut cfg = json!({
        "schema_version": 1,
        "event_id": "cfg-init-1",
        "expected_revision": 0,
        "reason": "Bootstrap H05-R3 test root",
        "policy": base_policy(),
        "delegation": { "max_depth": 2 },
        "identities": base_identities()
    });
    if let Some(egress) = http_egress {
        cfg["http_egress"] = egress;
    }
    let (code, _out, err) = run_cli(dir.path(), &["trust", "config-apply"], None, Some(&cfg));
    assert_eq!(code, 0, "config-apply failed: {err}");
    dir
}

fn update_http_egress(root: &Path, event_id: &str, expected_revision: i64, http_egress: Value) {
    let cfg = json!({
        "schema_version": 1,
        "event_id": event_id,
        "expected_revision": expected_revision,
        "reason": "Update http_egress policy",
        "policy": base_policy(),
        "delegation": { "max_depth": 2 },
        "http_egress": http_egress,
        "identities": base_identities()
    });
    let (code, _out, err) = run_cli(root, &["trust", "config-apply"], Some(ADMIN), Some(&cfg));
    assert_eq!(code, 0, "config-apply egress failed: {err}");
}

fn create_approved_action(
    root: &Path,
    mandate_id: &str,
    suffix: &str,
    idempotency_key: &str,
    resource: &str,
    amount_minor: i64,
    beneficiary: &str,
) -> (String, String) {
    let (code, _out, err) = run_cli(
        root,
        &["trust", "mandate-create"],
        Some(ADMIN),
        Some(&json!({
            "schema_version": 1,
            "event_id": format!("ev-m-{mandate_id}"),
            "mandate_id": mandate_id,
            "subject": "requester",
            "actions": ["settle"],
            "resource": resource,
            "max_amount_minor": amount_minor * 2,
            "currency": "EUR",
            "beneficiary": beneficiary
        })),
    );
    assert_eq!(code, 0, "mandate-create failed: {err}");
    let (code, out, err) = run_cli(
        root,
        &["trust", "request"],
        Some(REQUESTER),
        Some(&json!({
            "schema_version": 1,
            "event_id": format!("ev-req-{suffix}"),
            "mandate_id": mandate_id,
            "resource": resource,
            "amount_minor": amount_minor,
            "currency": "EUR",
            "beneficiary": beneficiary,
            "idempotency_key": idempotency_key
        })),
    );
    assert_eq!(code, 0, "request failed: {err}");
    let req_doc: Value = serde_json::from_str(&out).unwrap();
    let action_id = req_doc["id"].as_str().unwrap().to_owned();
    let digest = req_doc["content_digest"].as_str().unwrap().to_owned();
    let (code, _out, err) = run_cli(
        root,
        &["trust", "approve"],
        Some(APPROVER),
        Some(&json!({
            "schema_version": 1,
            "event_id": format!("ev-app-{suffix}"),
            "action_id": action_id,
            "mandate_id": mandate_id,
            "content_digest": digest,
            "resource": resource,
            "amount_minor": amount_minor,
            "currency": "EUR",
            "beneficiary": beneficiary
        })),
    );
    assert_eq!(code, 0, "approve failed: {err}");
    (action_id, digest)
}

fn trust_show(root: &Path) -> Value {
    let (code, out, err) = run_cli(root, &["trust", "show"], Some(ADMIN), None);
    assert_eq!(code, 0, "trust show failed: {err}");
    serde_json::from_str(&out).unwrap()
}

#[test]
fn h05_r3_01_cli_effect_bridge_enforces_http_egress_strict_input_revision_and_revocation_while_c_commits() {
    let peer = LoopbackPeer::start();
    let peer_addr_str = peer.addr.to_string();
    let other_port = if peer.addr.port() == 65535 {
        65534
    } else {
        peer.addr.port() + 1
    };

    // Start with NO http_egress configured (revision 1).
    let dir = setup_root_with_config(None);
    let (act_b, _) = create_approved_action(
        dir.path(),
        "m-b",
        "b",
        "key-b",
        "acct-b",
        1000,
        "benef-b",
    );
    let (_act_c, _) = create_approved_action(
        dir.path(),
        "m-c",
        "c",
        "key-c",
        "acct-c",
        2000,
        "benef-c",
    );

    // 1. Non-loopback address refused pre-Root/pre-socket.
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", "192.0.2.1:8080", "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-nonloop", "action_id": &act_b})),
    );
    assert_eq!(code, 2, "expected exit 2 on non-loopback: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-connector-non-loopback-refused");
    assert_eq!(peer.counts(), (0, 0));

    // 2. Free-text "reason" field refused strictly pre-Root/pre-socket (deny_unknown_fields).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-reason",
            "action_id": &act_b,
            "reason": "urgent override keep writing"
        })),
    );
    assert_eq!(code, 2);
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-input-invalid");
    assert_eq!(peer.counts(), (0, 0));

    // 3. Absent http_egress fails closed pre-socket (exit 4, 0 TCP).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-noegress", "action_id": &act_b})),
    );
    assert_eq!(code, 4, "expected exit 4 when egress absent: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-egress-disabled");
    assert_eq!(peer.counts(), (0, 0));

    // 4. Enable http_egress ONLY for other_port (revision 2) -> EgressPortDenied (exit 4, 0 TCP).
    update_http_egress(
        dir.path(),
        "cfg-egress-other",
        1,
        json!({
            "enabled": true,
            "allowed_loopback_ports": [other_port],
            "io_timeout_ms": 2000,
            "require_idempotency_key_echo": true
        }),
    );
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-wrongport", "action_id": &act_b})),
    );
    assert_eq!(code, 4, "expected exit 4 on unlisted port: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-egress-port-denied");
    assert_eq!(peer.counts(), (0, 0));

    // 5. Enable http_egress for peer_port (revision 3) and issue fresh rev-3 mandates/actions.
    update_http_egress(
        dir.path(),
        "cfg-egress-peer",
        2,
        json!({
            "enabled": true,
            "allowed_loopback_ports": [peer.addr.port()],
            "io_timeout_ms": 2000,
            "require_idempotency_key_echo": true
        }),
    );
    let (act_b3, _) = create_approved_action(
        dir.path(),
        "m-b3",
        "b3",
        "key-b3",
        "acct-b",
        1000,
        "benef-b",
    );
    let (act_c3, _) = create_approved_action(
        dir.path(),
        "m-c3",
        "c3",
        "key-c3",
        "acct-c",
        2000,
        "benef-c",
    );

    // 6. Missing SWARM_TRUST_TOKEN refuses pre-socket (exit 4, 0 TCP).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        None,
        Some(&json!({"schema_version": 1, "event_id": "ev-notok", "action_id": &act_b3})),
    );
    assert_eq!(code, 4);
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-credential-required");
    assert_eq!(peer.counts(), (0, 0));

    // 7. Stale expected_revision (2 instead of current 3) refuses pre-socket (exit 3, 0 TCP).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-stalerev",
            "action_id": &act_b3,
            "expected_revision": 2
        })),
    );
    assert_eq!(code, 3, "expected exit 3 on revision mismatch: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-revision-changed");
    assert_eq!(err_doc["trust_effect_bridge"]["expected_revision"], 2);
    assert_eq!(err_doc["trust_effect_bridge"]["actual_revision"], 3);
    assert_eq!(peer.counts(), (0, 0));

    // 8. Revoke m-b3 -> CLI commit for B refuses pre-socket (exit 3, 0 TCP), while C commits at rev 3.
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "mandate-revoke"],
        Some(ADMIN),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-rev-b3",
            "mandate_id": "m-b3",
            "reason": "withdrawn before write"
        })),
    );
    assert_eq!(code, 0, "mandate-revoke failed: {err}");

    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-commit-b3",
            "action_id": &act_b3,
            "expected_revision": 3
        })),
    );
    assert_eq!(code, 3, "expected exit 3 on revoked B: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-mandate-unavailable");
    assert_eq!(peer.counts(), (0, 0));

    // Authorized independent task C commits cleanly through the real CLI binary!
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-commit-c3",
            "action_id": &act_c3,
            "expected_revision": 3
        })),
    );
    assert_eq!(code, 0, "commit C failed: {err}");
    let out_doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out_doc["outcome"], "committed");
    assert_eq!(out_doc["action_id"], act_c3);
    assert_eq!(out_doc["trust_mutated"], true);
    assert_eq!(peer.counts(), (1, 0));

    let show = trust_show(dir.path());
    assert_eq!(show["actions"][&act_b3]["state"], "approved");
    assert_eq!(show["actions"][&act_c3]["state"], "committed");
    assert_eq!(show["ledger"].as_array().unwrap().len(), 1);
    assert_eq!(show["ledger"][0]["idempotency_key"], "key-c3");
}

#[test]
fn h05_r3_02_cli_effect_bridge_tcp_drop_records_unknown_and_reconciles_with_echo_guard() {
    let peer = LoopbackPeer::start();
    let peer_addr_str = peer.addr.to_string();
    {
        let mut st = peer.state.lock().unwrap();
        st.post_behavior = PostBehavior::CommitThenDrop;
        st.echo_mode = EchoMode::Omit;
        st.next_post_receipt_id = Some("rcpt-drop-r3".to_owned());
    }

    let dir = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [peer.addr.port()],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_drop, _) = create_approved_action(
        dir.path(),
        "m-drop",
        "drop",
        "key-drop",
        "acct-drop",
        500,
        "benef-drop",
    );

    // 1. Commit hits TCP drop after peer commits -> CLI records durable unknown.
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "commit", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-drop-1", "action_id": &act_drop})),
    );
    assert_eq!(code, 0, "commit drop failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "unknown_recorded");
    assert_eq!(doc["trust_mutated"], true);
    assert_eq!(peer.counts(), (1, 0));
    assert_eq!(trust_show(dir.path())["actions"][&act_drop]["state"], "unknown");

    // 2. Stale expected_revision on reconcile refuses pre-socket (exit 3, 0 extra TCP),
    // while expected_revision on recover-post-sync is rejected pre-Root (exit 2).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "reconcile", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-rec-stale-rev",
            "action_id": &act_drop,
            "expected_revision": 99
        })),
    );
    assert_eq!(code, 3, "expected exit 3 on reconcile stale revision: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-revision-changed");
    assert_eq!(err_doc["trust_effect_bridge"]["expected_revision"], 99);
    assert_eq!(err_doc["trust_effect_bridge"]["actual_revision"], 1);
    assert_eq!(peer.counts(), (1, 0));

    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-recover-bad-rev",
            "action_id": &act_drop,
            "expected_revision": 1
        })),
    );
    assert_eq!(code, 2);
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-input-invalid");
    assert_eq!(peer.counts(), (1, 0));

    // 3. Reconcile while peer omits Idempotency-Key echo -> still_unknown (0 Trust mutation).
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "reconcile", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-rec-1", "action_id": &act_drop, "expected_revision": 1})),
    );
    assert_eq!(code, 0, "reconcile missing echo failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "still_unknown");
    assert_eq!(doc["reason"], "remote-idempotency-header-missing");
    assert_eq!(doc["trust_mutated"], false);
    assert_eq!(peer.counts(), (1, 1));
    assert_eq!(trust_show(dir.path())["actions"][&act_drop]["state"], "unknown");

    // 4. Peer echoes exact Idempotency-Key -> reconcile at revision 1 succeeds (0 second POST).
    peer.state.lock().unwrap().echo_mode = EchoMode::Exact;
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "reconcile", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-rec-2", "action_id": &act_drop, "expected_revision": 1})),
    );
    assert_eq!(code, 0, "reconcile exact echo failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "reconciled");
    assert_eq!(doc["remote_receipt_id"], "rcpt-drop-r3");
    assert_eq!(doc["trust_mutated"], true);
    assert_eq!(peer.counts(), (1, 2));
    assert_eq!(trust_show(dir.path())["actions"][&act_drop]["state"], "reconciled");
}

#[test]
fn h05_r3_03_cli_effect_bridge_recover_post_sync_handles_revoked_transient_and_404_without_second_post() {
    // Sub-case A: Real concurrent mandate-revoke wins Gap 2 -> CLI recover-post-sync surfaces PostRemoteMandateRevoked.
    let peer_a = LoopbackPeer::start();
    let peer_a_addr = peer_a.addr.to_string();
    let dir_a = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [peer_a.addr.port()],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_gap2, _) = create_approved_action(
        dir_a.path(),
        "m-gap2",
        "gap2",
        "key-gap2",
        "acct-gap2",
        1500,
        "benef-gap2",
    );

    let (rev_spawned_tx, rev_spawned_rx) = mpsc::channel();
    let rev_completed = Arc::new(AtomicBool::new(false));
    let rev_completed_bg = Arc::clone(&rev_completed);
    let rev_completed_cb = Arc::clone(&rev_completed);
    let root_a_bg = dir_a.path().to_path_buf();
    let rev_handle = Arc::new(Mutex::new(None));
    let rev_handle_cb = Arc::clone(&rev_handle);
    {
        let mut st = peer_a.state.lock().unwrap();
        st.next_post_receipt_id = Some("rcpt-r3-gap2".to_owned());
        st.on_post = Some(Box::new(move || {
            let h = thread::spawn(move || {
                let _ = rev_spawned_tx.send(());
                let (code, _out, err) = run_cli(
                    &root_a_bg,
                    &["trust", "mandate-revoke"],
                    Some(ADMIN),
                    Some(&json!({
                        "schema_version": 1,
                        "event_id": "ev-gap2-revoke",
                        "mandate_id": "m-gap2",
                        "reason": "concurrent post-unlock revoke"
                    })),
                );
                assert_eq!(code, 0, "concurrent mandate-revoke failed: {err}");
                rev_completed_bg.store(true, Ordering::SeqCst);
            });
            *rev_handle_cb.lock().unwrap() = Some(h);
            rev_spawned_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            // Give the revoke process time to block on LOCK_EX while our shared lock is still held.
            thread::sleep(Duration::from_millis(80));
            assert!(
                !rev_completed_cb.load(Ordering::SeqCst),
                "mandate-revoke must stay blocked on LOCK_EX while reserve_trust(false) is held"
            );
        }));
    }

    let bridge_a = TrustLoopbackEffectBridge::for_policy_peer(peer_a.addr).unwrap();
    let race_err = bridge_a
        .commit_approved_at_revision_on_root(dir_a.path(), EFFECT, "ev-gap2-commit", &act_gap2, Some(1))
        .unwrap_err();
    if let Some(h) = rev_handle.lock().unwrap().take() {
        h.join().unwrap();
    }
    assert!(rev_completed.load(Ordering::SeqCst));
    match race_err {
        BridgeError::TrustSyncFailedAfterRemote {
            remote_outcome: RemoteEffectOutcome::Committed { receipt_id, .. },
            trust_code,
        } => {
            assert_eq!(receipt_id, "rcpt-r3-gap2");
            assert_eq!(trust_code, "trust-bridge-trust-denied");
        }
        other => panic!("expected TrustSyncFailedAfterRemote(trust-bridge-trust-denied), got {other:?}"),
    }
    assert_eq!(peer_a.counts(), (1, 0));

    // Now run the REAL CLI binary `swarm-rust trust effect-bridge recover-post-sync`.
    let (code, _out, err) = run_cli(
        dir_a.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_a_addr, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-gap2-recover", "action_id": &act_gap2})),
    );
    assert_eq!(code, 3, "expected exit 3 on PostRemoteMandateRevoked: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(
        err_doc["failure"]["code"],
        "trust-bridge-post-remote-mandate-revoked"
    );
    assert_eq!(
        err_doc["trust_effect_bridge"]["remote_outcome"]["kind"],
        "committed"
    );
    assert_eq!(
        err_doc["trust_effect_bridge"]["remote_outcome"]["receipt_id"],
        "rcpt-r3-gap2"
    );
    assert_eq!(err_doc["trust_effect_bridge"]["trust_mutated"], false);
    assert!(!err_doc["trust_effect_bridge"]["mandate_unavailable_reason"]
        .as_str()
        .unwrap_or("")
        .is_empty());
    assert_eq!(peer_a.counts(), (1, 1), "must issue 0 second POST /effects");
    let show_a = trust_show(dir_a.path());
    assert_eq!(show_a["actions"][&act_gap2]["state"], "approved");
    assert_eq!(show_a["ledger"].as_array().unwrap().len(), 0);

    // Sub-case B: Transient Gap 2 outage (.initializing) with active mandate -> CLI recovers approved -> committed.
    let peer_b = LoopbackPeer::start();
    let peer_b_addr = peer_b.addr.to_string();
    let dir_b = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [peer_b.addr.port()],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_trans, _) = create_approved_action(
        dir_b.path(),
        "m-trans",
        "trans",
        "key-trans",
        "acct-trans",
        800,
        "benef-trans",
    );
    let init_marker = dir_b.path().join(".swarm/trust-actions.json.initializing");
    let marker_cb = init_marker.clone();
    {
        let mut st = peer_b.state.lock().unwrap();
        st.next_post_receipt_id = Some("rcpt-r3-trans".to_owned());
        st.on_post = Some(Box::new(move || {
            std::fs::write(&marker_cb, b"outage").unwrap();
        }));
    }
    let bridge_b = TrustLoopbackEffectBridge::for_policy_peer(peer_b.addr).unwrap();
    let trans_err = bridge_b
        .commit_approved_at_revision_on_root(dir_b.path(), EFFECT, "ev-trans-1", &act_trans, Some(1))
        .unwrap_err();
    assert!(
        matches!(
            trans_err,
            BridgeError::TrustSyncFailedAfterRemote {
                remote_outcome: RemoteEffectOutcome::Committed { .. },
                ..
            }
        ),
        "expected transient TrustSyncFailedAfterRemote, got {trans_err:?}"
    );
    std::fs::remove_file(&init_marker).unwrap();
    assert_eq!(peer_b.counts(), (1, 0));

    let (code, out, err) = run_cli(
        dir_b.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_b_addr, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-trans-rec", "action_id": &act_trans})),
    );
    assert_eq!(code, 0, "recover-post-sync transient failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "committed");
    assert_eq!(doc["remote_receipt_id"], "rcpt-r3-trans");
    assert_eq!(doc["replayed"], true);
    assert_eq!(peer_b.counts(), (1, 1), "must issue 0 second POST /effects");
    let show_b = trust_show(dir_b.path());
    assert_eq!(show_b["actions"][&act_trans]["state"], "committed");
    assert_eq!(show_b["ledger"].as_array().unwrap().len(), 1);

    // Second recover-post-sync on already committed action refuses pre-socket (exit 3, 0 extra TCP).
    let (code, _out, err) = run_cli(
        dir_b.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_b_addr, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-trans-rec-2", "action_id": &act_trans})),
    );
    assert_eq!(code, 3);
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-action-state-invalid");
    assert_eq!(peer_b.counts(), (1, 1));

    // Sub-case C: 404 remote-receipt-absent and 503 on approved action -> still_unknown, 0 Trust mutation, 0 POST.
    let peer_c = LoopbackPeer::start();
    let peer_c_addr = peer_c.addr.to_string();
    let dir_c = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [peer_c.addr.port()],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_404, _) = create_approved_action(
        dir_c.path(),
        "m-404",
        "404",
        "key-404",
        "acct-404",
        300,
        "benef-404",
    );
    let (code, out, err) = run_cli(
        dir_c.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_c_addr, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-404-rec", "action_id": &act_404})),
    );
    assert_eq!(code, 0, "recover-post-sync 404 failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "still_unknown");
    assert_eq!(doc["reason"], "remote-receipt-absent");
    assert_eq!(doc["trust_mutated"], false);
    assert_eq!(peer_c.counts(), (0, 1));

    peer_c.state.lock().unwrap().get_behavior = GetBehavior::Status(503);
    let (code, out, err) = run_cli(
        dir_c.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_c_addr, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-503-rec", "action_id": &act_404})),
    );
    assert_eq!(code, 0, "recover-post-sync 503 failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "still_unknown");
    assert_eq!(doc["trust_mutated"], false);
    assert_eq!(peer_c.counts(), (0, 2));
    assert_eq!(trust_show(dir_c.path())["actions"][&act_404]["state"], "approved");
}

#[test]
fn h05_r3_04_recovery_directly_enforces_egress_port_allowlist_and_idempotency_key_echo() {
    let peer = LoopbackPeer::start();
    let peer_addr_str = peer.addr.to_string();
    let other_port = if peer.addr.port() == 65535 {
        65534
    } else {
        peer.addr.port() + 1
    };

    // Start with http_egress enabled ONLY for other_port.
    let dir = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [other_port],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_p3, digest) = create_approved_action(
        dir.path(),
        "m-p3",
        "p3",
        "key-p3",
        "acct-p3",
        450,
        "benef-p3",
    );
    {
        let mut st = peer.state.lock().unwrap();
        st.receipts
            .insert("key-p3".to_owned(), ("rcpt-p3-echo".to_owned(), digest));
        st.echo_mode = EchoMode::Omit;
    }

    // 1. Direct EgressPortDenied on recover_approved_after_sync_failure_on_root (0 TCP).
    let bridge = TrustLoopbackEffectBridge::for_policy_peer(peer.addr).unwrap();
    assert_eq!(
        bridge.recover_approved_after_sync_failure_on_root(
            dir.path(),
            EFFECT,
            "ev-p3-port-api",
            &act_p3
        ),
        Err(BridgeError::EgressPortDenied)
    );
    // And via real CLI binary (exit 4, 0 TCP).
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-p3-port-cli", "action_id": &act_p3})),
    );
    assert_eq!(code, 4, "expected exit 4 on recover EgressPortDenied: {err}");
    let err_doc: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-egress-port-denied");
    assert_eq!(peer.counts(), (0, 0));

    // 2. Allow peer.addr.port() with require_idempotency_key_echo = true (revision 2)
    // and create a fresh rev-2 approved action so the mandate matches current config_revision.
    update_http_egress(
        dir.path(),
        "cfg-p3-allow-peer",
        1,
        json!({
            "enabled": true,
            "allowed_loopback_ports": [peer.addr.port()],
            "io_timeout_ms": 2000,
            "require_idempotency_key_echo": true
        }),
    );
    let (act_p3_echo, digest_echo) = create_approved_action(
        dir.path(),
        "m-p3-echo",
        "p3-echo",
        "key-p3-echo",
        "acct-p3",
        450,
        "benef-p3",
    );
    peer.state.lock().unwrap().receipts.insert(
        "key-p3-echo".to_owned(),
        ("rcpt-p3-echo".to_owned(), digest_echo),
    );

    // 2a. Missing echoed Idempotency-Key header -> StillUnknown (0 Trust mutation).
    assert_eq!(
        bridge.recover_approved_after_sync_failure_on_root(
            dir.path(),
            EFFECT,
            "ev-p3-echo-missing",
            &act_p3_echo
        ),
        Ok(BridgeOutcome::StillUnknown {
            action_id: act_p3_echo.clone(),
            reason: "remote-idempotency-header-missing",
            trust_mutated: false,
        })
    );
    assert_eq!(peer.counts(), (0, 1));
    assert_eq!(
        trust_show(dir.path())["actions"][&act_p3_echo]["state"],
        "approved"
    );

    // 2b. Divergent echoed Idempotency-Key header -> StillUnknown (0 Trust mutation).
    peer.state.lock().unwrap().echo_mode = EchoMode::Wrong("key-other".to_owned());
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-p3-echo-wrong", "action_id": &act_p3_echo})),
    );
    assert_eq!(code, 0, "recover echo mismatch failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "still_unknown");
    assert_eq!(doc["reason"], "remote-idempotency-header-mismatch");
    assert_eq!(doc["trust_mutated"], false);
    assert_eq!(peer.counts(), (0, 2));
    assert_eq!(
        trust_show(dir.path())["actions"][&act_p3_echo]["state"],
        "approved"
    );

    // 2c. Exact echoed Idempotency-Key header -> Committed (replayed: true, 0 POST /effects).
    peer.state.lock().unwrap().echo_mode = EchoMode::Exact;
    let (code, out, err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_addr_str, "--json"],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-p3-echo-ok", "action_id": &act_p3_echo})),
    );
    assert_eq!(code, 0, "recover echo exact failed: {err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["outcome"], "committed");
    assert_eq!(doc["remote_receipt_id"], "rcpt-p3-echo");
    assert_eq!(doc["replayed"], true);
    assert_eq!(peer.counts(), (0, 3));
    assert_eq!(
        trust_show(dir.path())["actions"][&act_p3_echo]["state"],
        "committed"
    );
}

struct FailingWriter {
    errno: Option<i32>,
    kind: std::io::ErrorKind,
}

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(match self.errno {
            Some(code) => std::io::Error::from_raw_os_error(code),
            None => std::io::Error::new(self.kind, "simulated stdout failure"),
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn h05_r3_05_output_failure_wrapped_error_and_text_mode_preserve_bridge_observation() {
    let peer = LoopbackPeer::start();
    let peer_addr_str = peer.addr.to_string();
    let dir = setup_root_with_config(Some(json!({
        "enabled": true,
        "allowed_loopback_ports": [peer.addr.port()],
        "io_timeout_ms": 2000,
        "require_idempotency_key_echo": true
    })));
    let (act_pipe, _) = create_approved_action(
        dir.path(),
        "m-out-1",
        "out-1",
        "key-out-1",
        "acct-out",
        500,
        "benef-out",
    );
    let (act_enospc, _) = create_approved_action(
        dir.path(),
        "m-out-2",
        "out-2",
        "key-out-2",
        "acct-out",
        600,
        "benef-out",
    );
    let (act_text_rev, digest_rev) = create_approved_action(
        dir.path(),
        "m-text-rev",
        "text-rev",
        "key-text-rev",
        "acct-out",
        700,
        "benef-out",
    );
    {
        let mut st = peer.state.lock().unwrap();
        st.next_post_receipt_id = Some("rcpt-out-pipe".to_owned());
        st.receipts.insert(
            "key-text-rev".to_owned(),
            ("rcpt-text-rev".to_owned(), digest_rev),
        );
    }

    // 1. Failing stdout (BrokenPipe) after committed bridge outcome in JSON mode:
    // MUST preserve remote receipt, trust_publication, trust_state_may_be_recorded, and io-kind.
    let in_pipe = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::fs::write(
        in_pipe.path(),
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "ev-out-pipe",
            "action_id": &act_pipe,
            "expected_revision": 1
        }))
        .unwrap(),
    )
    .unwrap();
    let mut err_buf = Vec::new();
    let args: Vec<String> = vec![
        "trust".into(),
        "effect-bridge".into(),
        "commit".into(),
        peer_addr_str.clone(),
        "--root".into(),
        dir.path().to_string_lossy().into_owned(),
        "--input".into(),
        in_pipe.path().to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let mut sink_pipe = FailingWriter {
        errno: None,
        kind: std::io::ErrorKind::BrokenPipe,
    };
    let outcome_pipe = {
        let _lock = PROCESS_ENV_LOCK.lock().unwrap();
        let _env = EnvGuard::enter(EFFECT);
        swarm_cli::run_detailed(&args, "en", &mut sink_pipe, &mut err_buf)
    };
    assert_eq!(outcome_pipe.code, 2);
    let err_str = String::from_utf8(err_buf).unwrap();
    assert!(!err_str.contains(EFFECT));
    let err_doc: Value = serde_json::from_str(&err_str).unwrap();
    assert_eq!(err_doc["failure"]["code"], "trust-bridge-output-failed");
    assert_eq!(err_doc["trust_publication"], "committed");
    assert_eq!(err_doc["trust_state_may_be_recorded"], true);
    assert_eq!(err_doc["trust_effect_bridge"]["outcome"], "committed");
    assert_eq!(
        err_doc["trust_effect_bridge"]["remote_receipt_id"],
        "rcpt-out-pipe"
    );
    assert_eq!(err_doc["trust_effect_bridge"]["output_failed"], true);
    let causes: Vec<&str> = err_doc["failure"]["causes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        causes.iter().any(|c| *c == "io-kind:BrokenPipe"),
        "expected io-kind:BrokenPipe in causes: {causes:?}"
    );
    assert_eq!(
        trust_show(dir.path())["actions"][&act_pipe]["state"],
        "committed"
    );

    // 2. Failing stdout (ENOSPC / errno 28) in TEXT mode (without --json):
    // MUST classify storage_unavailable and preserve receipt + trust_publication + trust_state_may_be_recorded=true.
    peer.state.lock().unwrap().next_post_receipt_id = Some("rcpt-out-enospc".to_owned());
    let in_enospc = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::fs::write(
        in_enospc.path(),
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "ev-out-enospc",
            "action_id": &act_enospc,
            "expected_revision": 1
        }))
        .unwrap(),
    )
    .unwrap();
    let mut err_buf2 = Vec::new();
    let args2: Vec<String> = vec![
        "trust".into(),
        "effect-bridge".into(),
        "commit".into(),
        peer_addr_str.clone(),
        "--root".into(),
        dir.path().to_string_lossy().into_owned(),
        "--input".into(),
        in_enospc.path().to_string_lossy().into_owned(),
    ];
    let mut sink_enospc = FailingWriter {
        errno: Some(28),
        kind: std::io::ErrorKind::StorageFull,
    };
    let outcome_enospc = {
        let _lock = PROCESS_ENV_LOCK.lock().unwrap();
        let _env = EnvGuard::enter(EFFECT);
        swarm_cli::run_detailed(&args2, "en", &mut sink_enospc, &mut err_buf2)
    };
    assert_eq!(outcome_enospc.code, 2);
    assert_eq!(
        outcome_enospc.error.as_ref().unwrap().code(),
        "storage_unavailable"
    );
    let text_err = String::from_utf8(err_buf2).unwrap();
    assert!(!text_err.contains(EFFECT));
    assert!(
        text_err.contains("storage_unavailable")
            && text_err.contains("receipt_id=rcpt-out-enospc")
            && text_err.contains("trust_publication=committed")
            && text_err.contains("trust_state_may_be_recorded=true"),
        "text mode output failure must retain receipt & publication: {text_err}"
    );

    // 3. Text-mode (without --json) on PostRemoteMandateRevoked retains remote_outcome & receipt_id.
    let (code, _out, err) = run_cli(
        dir.path(),
        &["trust", "mandate-revoke"],
        Some(ADMIN),
        Some(&json!({
            "schema_version": 1,
            "event_id": "ev-rev-text",
            "mandate_id": "m-text-rev",
            "reason": "revoked for text-mode check"
        })),
    );
    assert_eq!(code, 0, "mandate-revoke failed: {err}");
    let (code, _out, text_rev_err) = run_cli(
        dir.path(),
        &["trust", "effect-bridge", "recover-post-sync", &peer_addr_str],
        Some(EFFECT),
        Some(&json!({"schema_version": 1, "event_id": "ev-text-rec", "action_id": &act_text_rev})),
    );
    assert_eq!(code, 3, "expected exit 3 on text-mode PostRemoteMandateRevoked: {text_rev_err}");
    assert!(
        text_rev_err.contains("trust-bridge-post-remote-mandate-revoked")
            && text_rev_err.contains("remote_outcome=committed(receipt_id=rcpt-text-rev")
            && text_rev_err.contains("trust_mutated=false"),
        "text mode PostRemoteMandateRevoked must retain remote receipt: {text_rev_err}"
    );
}
