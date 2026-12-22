//! Two-phase real CLI fixture, no real account/provider or production root.
#![cfg(target_os = "linux")]
#[path = "../../swarm-enrollment-authority/tests/common/authenticated_fixture.rs"]
mod fixture;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
};
use swarm_engine::{RootStore, SystemEnvironment};
#[path = "common/trust_scope.rs"]
mod trust_scope;
use trust_scope::scope;
/// Build a real native plan and map one enrolled human to the administered I3 role.
fn root() -> (tempfile::TempDir, RootStore, String) {
    use std::os::unix::fs::PermissionsExt;
    // The CLI child re-reads the operator declaration through
    // load_authenticated → open_private_directory, which refuses
    // group/other-writable ancestors: the checkout is 775, so the fully
    // private operator fallback area is required here.
    let directory = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut root = RootStore::initialize(directory.path(), &mut SystemEnvironment).unwrap();
    let work=root.execute_external("","work.create",br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Identity plan","objective":"Bound action","scope":"Fixture only","criteria":["Exact authority"]}"#,&mut SystemEnvironment).unwrap().result.work.id;
    let config = json!({"schema_version":1,"event_id":"config","expected_revision":0,"reason":"Real held enrollment fixture","policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,"evidence_retention_days":365,"require_separation":true},"identities":[{"subject":"requester","token":"fixture-requester-token","integrity":1,"roles":["requester"]},{"subject":"approver","token":"fixture-approver-token","integrity":2,"roles":["approver"]},{"subject":"executor","token":"fixture-executor-token","integrity":2,"roles":["effect"]},{"subject":"admin","integrity":3,"roles":["admin"],"enrollment_principal":{"principal_id":"operator","principal_kind":"human","issuer":"https://fixture.invalid","subject":"stable-person"}}]});
    root.trust("config-apply", &serde_json::to_vec(&config).unwrap(), "")
        .unwrap();
    (directory, root, work)
}
fn command() -> Vec<u8> {
    serde_json::to_vec(&json!({"schema_version":1,"event_id":"mandate","mandate_id":"mandate","subject":"requester","actions":["settle"],"resource":"audit/enrollment","max_amount_minor":1000,"currency":"EUR","beneficiary":"supplier"})).unwrap()
}
fn state(directory: &std::path::Path) -> Vec<u8> {
    std::fs::read(directory.join(".swarm/trust-actions.json")).unwrap()
}

/// Run one genuine provisioning handshake. The fixed source path is local
/// command input; its pin arrives independently on private stdin after prepare.
fn invoke(
    directory: &std::path::Path,
    work: &str,
    raw: &[u8],
    bad_pin: bool,
) -> (std::process::ExitStatus, String) {
    let source_dir = directory.join("operator-source");
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::set_permissions(&source_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = source_dir.join("declaration.json");
    let input = directory.join("request.json");
    std::fs::write(&input, raw).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .args([
            "--root",
            directory.to_str().unwrap(),
            "--json",
            "trust",
            "enrollment-call",
            "mandate-create",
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
    stdout.read_line(&mut first).unwrap();
    let prepared: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(prepared["event"], "trust-enrollment-prepared");
    assert_eq!(prepared["authority"], false);
    assert_eq!(prepared["restart_reusable"], false);
    let permission = serde_json::from_value(prepared["permission"].clone()).unwrap();
    let fixture = fixture::Fixture::build_for_trust(permission, scope(directory, work), 1);
    std::fs::copy(&fixture.path, &declaration).unwrap();
    std::fs::set_permissions(&declaration, std::fs::Permissions::from_mode(0o600)).unwrap();
    let pin = if bad_pin {
        "00".repeat(32)
    } else {
        fixture.pin.clone()
    };
    let mut packet = format!("swarm-trust-source-v1\n{pin}\n").into_bytes();
    packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("STARTUP_FIXTURE_PASSWORD"));
    fixture.close();
    (output.status, rest)
}
/// Native CLI reaches current identity then Biba; wrong pin refuses without
/// business mutation, valid pin recovers and attributes exactly one mandate.
#[test]
fn enrollment_call_provisions_exact_permission_and_refuses_bad_pin() {
    let (directory, root, work) = root();
    root.close().unwrap();
    let before = state(directory.path());
    let raw = command();
    let (status, _) = invoke(directory.path(), &work, &raw, true);
    assert!(!status.success());
    assert_eq!(state(directory.path()), before);
    let (status, rest) = invoke(directory.path(), &work, &raw, false);
    assert!(status.success(), "{rest}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "trust-enrollment-result");
    assert_eq!(reply["publication"], "recorded");
    let stored: Value = serde_json::from_slice(&state(directory.path())).unwrap();
    assert_eq!(
        stored["evidence"].as_array().unwrap().last().unwrap()["identity_context"]["principal_id"],
        "operator"
    );
}

/// Own the child even when fixture assertions unwind. Emergency cleanup only
/// kills this spawned child; normal path sends SIGINT and verifies its exit.
struct Owned(std::process::Child);
impl Drop for Owned {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
/// Actual HTTP1 request with connection-close and original UTF-8 body. No timer,
/// provider or retry; the owned server must finish the complete response.
fn http(address: &str, cookie: &str, path: &str, body: Option<&str>, csrf: &str) -> Value {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use std::net::TcpStream;
    let mut socket = TcpStream::connect(address).unwrap();
    let request=match body {None=>format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"),Some(raw)=>format!("POST {path} HTTP/1.1\r\nHost: {address}\r\nCookie: {cookie}\r\nOrigin: http://{address}\r\nX-Swarm-CSRF: {csrf}\r\nAuthorization: Enrollment {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",URL_SAFE_NO_PAD.encode(b"STARTUP_FIXTURE_PASSWORD"),raw.len())};
    socket.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200"), "HTTP refused");
    serde_json::from_str(body).unwrap()
}
/// The real server accepts its possessed source and exact action, then drains
/// on SIGINT. Optional browser verification is reported separately when selected.
#[test]
fn enrollment_server_binds_owned_source_and_drains() {
    use sha2::{Digest, Sha256};
    let (directory, root, work) = root();
    root.close().unwrap();
    let raw = command();
    let source_dir = directory.path().join("server-source");
    std::fs::create_dir(&source_dir).unwrap();
    std::fs::set_permissions(&source_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = source_dir.join("declaration.json");
    let input = directory.path().join("request.json");
    std::fs::write(&input, &raw).unwrap();
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
            .args([
                "--root",
                directory.path().to_str().unwrap(),
                "--json",
                "trust",
                "enrollment-serve",
                "mandate-create",
                declaration.to_str().unwrap(),
                "127.0.0.1:0",
                "--input",
                input.to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    println!(
        "owned enrollment server pid={} start={}",
        owned.0.id(),
        std::fs::read_to_string(format!("/proc/{}/stat", owned.0.id()))
            .unwrap()
            .split_whitespace()
            .nth(21)
            .unwrap()
    );
    let mut stdout = BufReader::new(owned.0.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let prepared: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(prepared["event"], "trust-enrollment-prepared");
    let fixture = fixture::Fixture::build_for_trust(
        serde_json::from_value(prepared["permission"].clone()).unwrap(),
        scope(directory.path(), &work),
        1,
    );
    std::fs::copy(&fixture.path, &declaration).unwrap();
    std::fs::set_permissions(&declaration, std::fs::Permissions::from_mode(0o600)).unwrap();
    owned
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(format!("swarm-trust-source-v1\n{}\n", fixture.pin).as_bytes())
        .unwrap();
    line.clear();
    stdout.read_line(&mut line).unwrap();
    let bound: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(bound["event"], "trust-enrollment-bound");
    assert_eq!(bound["mission_conductor"], false);
    let address = bound["address"].as_str().unwrap().to_string();
    let drain = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for line in stdout.lines() {
            lines.push(serde_json::from_str::<Value>(&line.unwrap()).unwrap());
        }
        lines
    });
    let digest = format!("{:x}", Sha256::digest(address.as_bytes()));
    let key = std::fs::read_to_string(
        directory
            .path()
            .join(".swarm")
            .join(format!("web-session-{}", &digest[..16])),
    )
    .unwrap();
    let cookie = format!("swarm_session_{}={key}", &digest[..12]);
    let session = http(&address, &cookie, "/api/v1/native-session", None, "");
    let csrf = session["csrf_token"].as_str().unwrap();
    assert_eq!(csrf.len(), 64);
    let show = http(&address, &cookie, "/api/v1/trust-actions", None, "");
    assert_eq!(
        show["identity_authentication"]["held_enrollment"]["http_available"],
        true
    );
    let result = http(
        &address,
        &cookie,
        "/api/v1/trust-actions?action=mandate-create",
        Some(std::str::from_utf8(&raw).unwrap()),
        csrf,
    );
    assert_eq!(result["object_id"], "mandate");assert_eq!(result["content_redacted"],true);
    if let Ok(output) = std::env::var("SWARM_BIBA_BROWSER_OUTPUT") {
        let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        let mut node = Command::new("node")
            .arg(repository.join("tests/rust_trust_enrolled_ui.cjs"))
            .current_dir(repository)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let config = json!({"base_url":format!("http://{address}"),"cookie":cookie,"raw":std::str::from_utf8(&raw).unwrap(),"password":"STARTUP_FIXTURE_PASSWORD","output":output});
        node.stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&config).unwrap())
            .unwrap();
        let browser = node.wait_with_output().unwrap();
        print!("{}", String::from_utf8_lossy(&browser.stdout));
        assert!(
            browser.status.success(),
            "browser failed; inspect retained named checks"
        );
    }
    let stored: Value = serde_json::from_slice(&state(directory.path())).unwrap();
    assert_eq!(stored["mandates"].as_object().unwrap().len(), 1);
    assert_eq!(
        stored["evidence"].as_array().unwrap().last().unwrap()["identity_context"]["principal_id"],
        "operator"
    );
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(owned.0.id() as i32).unwrap(),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let status = owned.0.wait().unwrap();
    assert!(status.success());
    let observations = drain.join().unwrap();
    assert!(!observations.is_empty());
    assert!(observations
        .iter()
        .any(|v| v["trust_publication"] == "recorded"));
    fixture.close();
}
