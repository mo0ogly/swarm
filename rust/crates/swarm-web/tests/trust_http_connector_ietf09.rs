//! Loopback HTTP/1 IETF HTTPAPI -09 connector witness: outbound
//! `Idempotency-Key` emission, exact replay, 422 payload mismatch, 409
//! in-flight concurrency, TCP response drop -> `OutcomeUnknown`, and
//! idempotent `GET /receipts/{key}` reconciliation with a single ledger entry.

use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use swarm_web::trust_http_connector::{
    parse_idempotency_key_header, ConnectorContractError, LoopbackEffectClient, RemoteEffectOutcome,
};

#[derive(Default)]
struct SimulatedIetf09Ledger {
    /// Durable remote effects keyed by Idempotency-Key: (payload_bytes, receipt_id, action_digest).
    entries: BTreeMap<String, (Vec<u8>, String, String)>,
    /// Keys currently marked in-flight to simulate IETF -09 HTTP 409 concurrency.
    in_flight: BTreeSet<String>,
    /// Keys whose POST should commit durably then drop the TCP stream before replying.
    drop_after_commit: BTreeSet<String>,
    /// Keys whose POST should return HTTP 422 FingerprintMismatch without recording.
    force_422: BTreeSet<String>,
    /// Keys whose GET /receipts/{key} temporarily hides the receipt with HTTP 404.
    hide_receipt: BTreeSet<String>,
    /// Observed total HTTP requests received by this peer.
    total_requests: usize,
}

fn read_http1_request(
    stream: &mut TcpStream,
) -> Option<(String, String, Vec<(String, String)>, Vec<u8>)> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let head_end;
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            head_end = pos;
            break;
        }
    }
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let val = value.trim().to_string();
            if lower == "content-length" {
                content_length = val.parse().ok()?;
            }
            headers.push((lower, val));
        }
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Some((method, path, headers, body))
}

fn write_json(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) {
    let raw = serde_json::to_vec(body).unwrap();
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        raw.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&raw);
    let _ = stream.flush();
}

fn handle_client(mut stream: TcpStream, state: &Arc<Mutex<SimulatedIetf09Ledger>>) {
    let Some((method, path, headers, body)) = read_http1_request(&mut stream) else {
        return;
    };
    state.lock().unwrap().total_requests += 1;
    if method == "GET" && path.starts_with("/receipts/") {
        let key = &path["/receipts/".len()..];
        if key == "unexpected-422-key" {
            write_json(
                &mut stream,
                422,
                "Unprocessable Content",
                &json!({"error": "unexpected-on-get"}),
            );
            return;
        }
        let guard = state.lock().unwrap();
        if guard.hide_receipt.contains(key) {
            write_json(
                &mut stream,
                404,
                "Not Found",
                &json!({"error": "transient"}),
            );
            return;
        }
        if let Some((_, receipt_id, action_digest)) = guard.entries.get(key) {
            write_json(
                &mut stream,
                200,
                "OK",
                &json!({
                    "idempotency_key": key,
                    "receipt_id": receipt_id,
                    "action_digest": action_digest,
                    "replayed": true
                }),
            );
        } else {
            write_json(&mut stream, 404, "Not Found", &json!({"error": "absent"}));
        }
        return;
    }
    if method != "POST" || path != "/effects" {
        write_json(&mut stream, 404, "Not Found", &json!({"error": "route"}));
        return;
    }
    let idem_headers: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| k == "idempotency-key")
        .map(|(_, v)| v.as_str())
        .collect();
    if idem_headers.len() != 1 {
        write_json(&mut stream, 400, "Bad Request", &json!({"error": "header"}));
        return;
    }
    let Ok(key) = parse_idempotency_key_header(idem_headers[0]) else {
        write_json(&mut stream, 400, "Bad Request", &json!({"error": "syntax"}));
        return;
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&body) else {
        write_json(&mut stream, 400, "Bad Request", &json!({"error": "json"}));
        return;
    };
    let digest = doc["action_digest"].as_str().unwrap_or("").to_string();
    let mut guard = state.lock().unwrap();
    if guard.force_422.contains(key) {
        write_json(
            &mut stream,
            422,
            "Unprocessable Content",
            &json!({"error": "idempotency-fingerprint-mismatch"}),
        );
        return;
    }
    if guard.in_flight.contains(key) {
        write_json(
            &mut stream,
            409,
            "Conflict",
            &json!({"error": "idempotency-in-flight"}),
        );
        return;
    }
    if let Some((prior_body, receipt_id, prior_digest)) = guard.entries.get(key) {
        if prior_body == &body {
            write_json(
                &mut stream,
                200,
                "OK",
                &json!({
                    "idempotency_key": key,
                    "receipt_id": receipt_id,
                    "action_digest": prior_digest,
                    "replayed": true
                }),
            );
        } else {
            write_json(
                &mut stream,
                422,
                "Unprocessable Content",
                &json!({"error": "idempotency-fingerprint-mismatch"}),
            );
        }
        return;
    }
    let receipt_id = format!("rcpt-{}", guard.entries.len() + 1);
    guard
        .entries
        .insert(key.to_string(), (body, receipt_id.clone(), digest.clone()));
    if guard.drop_after_commit.remove(key) {
        // Drop TCP connection without sending any HTTP response after durable write.
        return;
    }
    write_json(
        &mut stream,
        201,
        "Created",
        &json!({
            "idempotency_key": key,
            "receipt_id": receipt_id,
            "action_digest": digest,
            "replayed": false
        }),
    );
}

#[test]
fn loopback_ietf09_connector_commit_replay_422_409_drop_and_reconcile() {
    let remote = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)), 443);
    assert_eq!(
        LoopbackEffectClient::new(remote, Duration::from_secs(2))
            .err()
            .unwrap(),
        ConnectorContractError::NonLoopbackAddress
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let state = Arc::new(Mutex::new(SimulatedIetf09Ledger::default()));
    {
        let mut guard = state.lock().unwrap();
        guard.in_flight.insert("inflight-key".into());
        guard.drop_after_commit.insert("drop-key".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let server_state = Arc::clone(&state);
    let server_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !server_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    handle_client(stream, &server_state);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let client = LoopbackEffectClient::new(address, Duration::from_secs(2)).unwrap();
    let digest_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let digest_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let payload_a = serde_json::to_vec(&json!({
        "action_digest": digest_a,
        "amount_minor": 450,
        "currency": "EUR",
        "beneficiary": "supplier-one"
    }))
    .unwrap();
    let payload_altered = serde_json::to_vec(&json!({
        "action_digest": digest_a,
        "amount_minor": 451,
        "currency": "EUR",
        "beneficiary": "supplier-one"
    }))
    .unwrap();
    let payload_drop = serde_json::to_vec(&json!({
        "action_digest": digest_b,
        "amount_minor": 700,
        "currency": "EUR",
        "beneficiary": "supplier-two"
    }))
    .unwrap();

    // 1. Fresh commit -> 201 Created -> Committed { replayed: false }.
    let first = client
        .commit("intent-wire-1", digest_a, &payload_a)
        .unwrap();
    assert_eq!(
        first,
        RemoteEffectOutcome::Committed {
            receipt_id: "rcpt-1".into(),
            action_digest: digest_a.into(),
            replayed: false,
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 1);

    // 2. Exact retry -> 200 OK -> Committed { replayed: true }, still 1 entry.
    let replayed = client
        .commit("intent-wire-1", digest_a, &payload_a)
        .unwrap();
    assert_eq!(
        replayed,
        RemoteEffectOutcome::Committed {
            receipt_id: "rcpt-1".into(),
            action_digest: digest_a.into(),
            replayed: true,
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 1);

    // 3. Same key with altered amount -> HTTP 422 -> FingerprintMismatch, still 1 entry.
    let mismatch = client
        .commit("intent-wire-1", digest_a, &payload_altered)
        .unwrap();
    assert_eq!(mismatch, RemoteEffectOutcome::FingerprintMismatch);
    assert_eq!(state.lock().unwrap().entries.len(), 1);

    // 4. Concurrent in-flight key -> HTTP 409 -> InFlightConcurrent, still 1 entry.
    let concurrent = client.commit("inflight-key", digest_a, &payload_a).unwrap();
    assert_eq!(concurrent, RemoteEffectOutcome::InFlightConcurrent);
    assert_eq!(state.lock().unwrap().entries.len(), 1);

    // 5. TCP drop right after durable remote commit -> OutcomeUnknown (never rollback!).
    let dropped = client.commit("drop-key", digest_b, &payload_drop).unwrap();
    assert_eq!(
        dropped,
        RemoteEffectOutcome::OutcomeUnknown {
            reason: "http1-response-truncated",
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 2);

    // 6. Idempotent GET /receipts/drop-key reconciliation recovers durable receipt.
    let reconciled = client.reconcile("drop-key", digest_b).unwrap();
    assert_eq!(
        reconciled,
        RemoteEffectOutcome::Committed {
            receipt_id: "rcpt-2".into(),
            action_digest: digest_b.into(),
            replayed: true,
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 2);

    // 7. Reconciling an absent key stays OutcomeUnknown (never empty success).
    let absent = client.reconcile("never-sent", digest_b).unwrap();
    assert_eq!(
        absent,
        RemoteEffectOutcome::OutcomeUnknown {
            reason: "remote-receipt-absent",
        }
    );

    // 8. An unexpected 422 on read-only GET /receipts/{key} MUST stay OutcomeUnknown,
    // never FingerprintMismatch (which would falsely imply no remote commit occurred).
    let unexpected = client.reconcile("unexpected-422-key", digest_b).unwrap();
    assert_eq!(
        unexpected,
        RemoteEffectOutcome::OutcomeUnknown {
            reason: "remote-reconcile-status-unexpected",
        }
    );

    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(address);
    handle.join().unwrap();
}

/// End-to-end qualification of `TrustLoopbackEffectBridge` coordinating real
/// protected `NativeHttpService` Trust transitions with a loopback IETF -09 peer:
/// non-loopback refusal, pre-socket `pending_approval` refusal, non-mutating
/// `422` refusal, TCP drop -> durable `unknown` -> Root close/reopen ->
/// transient `404` -> verified `GET /receipts/{key}` -> Trust `reconciled`
/// (single ledger entry, complete audit chain), and direct `201` commit.
#[cfg(target_os = "linux")]
#[test]
fn trust_loopback_effect_bridge_commit_drop_reopen_reconcile_and_refusals() {
    use http::{
        header::{COOKIE, HOST, ORIGIN},
        Request, StatusCode,
    };
    use swarm_engine::{RootStore, SystemEnvironment};
    use swarm_web::{
        trust_http_connector::{BridgeError, BridgeOutcome, TrustLoopbackEffectBridge},
        LocalWebAuthority, NativeHttpService,
    };

    const SESSION: &str = "session-0123456789abcdef01234567";
    const REQUESTER: &str = "bridge-requester-token-1";
    const APPROVER: &str = "bridge-approver-token-1";
    const ADMIN: &str = "bridge-admin-token-0001";

    // 1. Non-loopback peer refuses before any Trust Root or TCP socket exists.
    let remote = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)), 443);
    assert_eq!(
        TrustLoopbackEffectBridge::new(remote, Duration::from_secs(2))
            .err()
            .unwrap(),
        BridgeError::Contract(ConnectorContractError::NonLoopbackAddress)
    );

    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("trust-bridge-e2e-")
        .tempdir_in(&area)
        .unwrap();
    let web_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    RootStore::initialize(dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let service = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
    )
    .unwrap();

    let trust_call = |svc: &NativeHttpService, op: &str, body: &Value, token: &str| -> Value {
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/trust-actions?action={op}"))
            .header(HOST, authority.host())
            .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .header(ORIGIN, format!("http://{}", authority.host()))
            .header("x-swarm-csrf", authority.csrf_token());
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let reply = svc
            .handle(req.body(serde_json::to_vec(body).unwrap()).unwrap())
            .unwrap();
        assert_eq!(reply.response.status(), StatusCode::OK, "{op}");
        serde_json::from_slice(reply.response.body()).unwrap()
    };

    trust_call(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-bridge",
            "expected_revision": 0,
            "reason": "Bridge E2E synthetic fixture",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "identities": [
                {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
                {"subject": "approver", "token": APPROVER, "integrity": 2, "roles": ["approver"]},
                {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]}
            ]
        }),
        "",
    );
    assert_eq!(
        trust_call(
            &service,
            "mandate-create",
            &json!({
                "schema_version": 1,
                "event_id": "m-bridge",
                "mandate_id": "m-bridge",
                "subject": "requester",
                "actions": ["settle"],
                "resource": "invoice/bridge",
                "max_amount_minor": 1000,
                "currency": "EUR",
                "beneficiary": "supplier-bridge"
            }),
            ADMIN,
        )["state"],
        "admitted"
    );

    // Start isolated loopback IETF -09 peer.
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_addr = peer.local_addr().unwrap();
    peer.set_nonblocking(true).unwrap();
    let state = Arc::new(Mutex::new(SimulatedIetf09Ledger::default()));
    {
        let mut guard = state.lock().unwrap();
        guard.force_422.insert("bridge-key-drop".into());
        guard.drop_after_commit.insert("bridge-key-drop".into());
        guard.hide_receipt.insert("bridge-key-drop".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let peer_state = Arc::clone(&state);
    let peer_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !peer_stop.load(Ordering::Relaxed) {
            match peer.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    handle_client(stream, &peer_state);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let bridge = TrustLoopbackEffectBridge::new(peer_addr, Duration::from_secs(2)).unwrap();

    // 2. Unapproved action (`pending_approval`) refuses BEFORE any TCP contact.
    let act1 = trust_call(
        &service,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-bridge-1",
            "mandate_id": "m-bridge",
            "resource": "invoice/bridge",
            "amount_minor": 420,
            "currency": "EUR",
            "beneficiary": "supplier-bridge",
            "idempotency_key": "bridge-key-drop"
        }),
        REQUESTER,
    );
    let act1_id = act1["id"].as_str().unwrap().to_string();
    let act1_digest = act1["content_digest"].as_str().unwrap().to_string();
    let journal_before = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    assert_eq!(
        bridge
            .commit_approved(
                &service,
                &authority,
                SESSION,
                ADMIN,
                "ev-unapproved",
                &act1_id
            )
            .unwrap_err(),
        BridgeError::ActionStateInvalid {
            expected: "approved"
        }
    );
    assert_eq!(state.lock().unwrap().total_requests, 0);
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        journal_before
    );

    // Approve action 1.
    assert_eq!(
        trust_call(
            &service,
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": "app-bridge-1",
                "action_id": act1_id,
                "mandate_id": "m-bridge",
                "content_digest": act1_digest,
                "resource": "invoice/bridge",
                "amount_minor": 420,
                "currency": "EUR",
                "beneficiary": "supplier-bridge"
            }),
            APPROVER,
        )["state"],
        "approved"
    );

    // 3. Unauthorized effect_token (unknown, requester, approver) refuses BEFORE any TCP contact.
    let snap_approved = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    for (ev, bad_token) in [
        ("ev-bad-unknown", "not-a-valid-token-at-all"),
        ("ev-bad-req", REQUESTER),
        ("ev-bad-app", APPROVER),
    ] {
        let err = bridge
            .commit_approved(&service, &authority, SESSION, bad_token, ev, &act1_id)
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::EffectUnauthorized { .. }),
            "{err:?}"
        );
    }
    assert_eq!(state.lock().unwrap().total_requests, 0);
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_approved
    );

    // 4. Peer returns 422 FingerprintMismatch -> Trust NOT mutated, action remains `approved`.
    assert_eq!(
        bridge
            .commit_approved(&service, &authority, SESSION, ADMIN, "ev-422", &act1_id)
            .unwrap(),
        BridgeOutcome::RemoteRefused {
            action_id: act1_id.clone(),
            kind: "fingerprint-mismatch-422",
            trust_mutated: false,
        }
    );
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_approved
    );

    // 4. Clear forced 422; peer commits durably then drops TCP -> Bridge records durable `unknown`.
    state.lock().unwrap().force_422.remove("bridge-key-drop");
    assert_eq!(
        bridge
            .commit_approved(&service, &authority, SESSION, ADMIN, "ev-drop", &act1_id)
            .unwrap(),
        BridgeOutcome::UnknownRecorded {
            action_id: act1_id.clone(),
            action_digest: act1_digest.clone(),
            reason: "http1-response-truncated",
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 1);

    // 5. Close and reopen Root, verify transient 404 keeps `unknown` untouched, then reconcile.
    service.close().unwrap();
    let reopened = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
    )
    .unwrap();
    let snap_unknown = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    assert_eq!(
        bridge
            .reconcile_unknown(
                &reopened,
                &authority,
                SESSION,
                ADMIN,
                "ev-rec-404",
                &act1_id
            )
            .unwrap(),
        BridgeOutcome::StillUnknown {
            action_id: act1_id.clone(),
            reason: "remote-receipt-absent",
            trust_mutated: false,
        }
    );
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_unknown
    );

    // Reveal remote receipt -> Bridge reconciles Trust `unknown -> reconciled`.
    state.lock().unwrap().hide_receipt.remove("bridge-key-drop");
    assert_eq!(
        bridge
            .reconcile_unknown(&reopened, &authority, SESSION, ADMIN, "ev-rec-ok", &act1_id)
            .unwrap(),
        BridgeOutcome::Reconciled {
            action_id: act1_id.clone(),
            remote_receipt_id: "rcpt-1".into(),
            action_digest: act1_digest,
        }
    );
    let audit = trust_call(
        &reopened,
        "audit-transaction",
        &json!({"action_id": act1_id}),
        ADMIN,
    );
    assert_eq!(audit["chain_verified"], true);
    assert_eq!(audit["transaction_verified"], true);
    assert_eq!(audit["complete"], true);
    assert_eq!(audit["simulation"], true);

    // 6. Happy-path direct 201 commit on action 2 (`approved -> committed`).
    let act2 = trust_call(
        &reopened,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-bridge-2",
            "mandate_id": "m-bridge",
            "resource": "invoice/bridge",
            "amount_minor": 180,
            "currency": "EUR",
            "beneficiary": "supplier-bridge",
            "idempotency_key": "bridge-key-ok"
        }),
        REQUESTER,
    );
    let act2_id = act2["id"].as_str().unwrap().to_string();
    let act2_digest = act2["content_digest"].as_str().unwrap().to_string();
    assert_eq!(
        trust_call(
            &reopened,
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": "app-bridge-2",
                "action_id": act2_id,
                "mandate_id": "m-bridge",
                "content_digest": act2_digest,
                "resource": "invoice/bridge",
                "amount_minor": 180,
                "currency": "EUR",
                "beneficiary": "supplier-bridge"
            }),
            APPROVER,
        )["state"],
        "approved"
    );
    assert_eq!(
        bridge
            .commit_approved(&reopened, &authority, SESSION, ADMIN, "ev-ok-2", &act2_id)
            .unwrap(),
        BridgeOutcome::Committed {
            action_id: act2_id,
            remote_receipt_id: "rcpt-2".into(),
            action_digest: act2_digest,
            replayed: false,
        }
    );
    assert_eq!(state.lock().unwrap().entries.len(), 2);

    // 7. Revoked mandate refuses BEFORE any TCP contact even while action state is `approved`.
    let act3 = trust_call(
        &reopened,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-bridge-3",
            "mandate_id": "m-bridge",
            "resource": "invoice/bridge",
            "amount_minor": 90,
            "currency": "EUR",
            "beneficiary": "supplier-bridge",
            "idempotency_key": "bridge-key-revoked"
        }),
        REQUESTER,
    );
    let act3_id = act3["id"].as_str().unwrap().to_string();
    let act3_digest = act3["content_digest"].as_str().unwrap().to_string();
    assert_eq!(
        trust_call(
            &reopened,
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": "app-bridge-3",
                "action_id": act3_id,
                "mandate_id": "m-bridge",
                "content_digest": act3_digest,
                "resource": "invoice/bridge",
                "amount_minor": 90,
                "currency": "EUR",
                "beneficiary": "supplier-bridge"
            }),
            APPROVER,
        )["state"],
        "approved"
    );
    assert_eq!(
        trust_call(
            &reopened,
            "mandate-revoke",
            &json!({
                "schema_version": 1,
                "event_id": "revoke-m-bridge",
                "mandate_id": "m-bridge",
                "reason": "Revoke before bridge commit"
            }),
            ADMIN,
        )["state"],
        "revoked"
    );
    let req_count_before_revoked = state.lock().unwrap().total_requests;
    let snap_revoked = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    let revoked_err = bridge
        .commit_approved(
            &reopened,
            &authority,
            SESSION,
            ADMIN,
            "ev-revoked",
            &act3_id,
        )
        .unwrap_err();
    assert!(
        matches!(revoked_err, BridgeError::MandateUnavailable { .. }),
        "{revoked_err:?}"
    );
    assert_eq!(
        state.lock().unwrap().total_requests,
        req_count_before_revoked
    );
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_revoked
    );

    reopened.close().unwrap();
    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(peer_addr);
    handle.join().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn trust_loopback_effect_bridge_preflight_guards_409_and_sync_failure() {
    use http::{header, Request};
    use swarm_engine::{RootStore, SystemEnvironment};
    use swarm_web::{
        trust_http_connector::{BridgeError, BridgeOutcome, TrustLoopbackEffectBridge},
        LocalWebAuthority, NativeHttpService,
    };

    const SESSION: &str = "session-fedcba9876543210fedcba98";
    const ADMIN: &str = "admin-bridge-guard-01";
    const REQUESTER: &str = "req-bridge-guard-012";
    const APPROVER_EFFECT: &str = "app-eff-bridge-guard1";
    const EFFECT_ONLY: &str = "eff-only-bridge-guard";

    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("trust-bridge-guards-")
        .tempdir_in(&area)
        .unwrap();
    let web_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    RootStore::initialize(dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let service = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
    )
    .unwrap();

    let trust_call = |svc: &NativeHttpService, op: &str, body: &Value, token: &str| -> Value {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/trust-actions?action={op}"))
            .header(header::HOST, authority.host())
            .header(header::COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .header(header::ORIGIN, format!("http://{}", authority.host()))
            .header("x-swarm-csrf", authority.csrf_token())
            .header("authorization", format!("Bearer {token}"))
            .body(serde_json::to_vec(body).unwrap())
            .unwrap();
        let reply = svc.handle(req).unwrap();
        assert_eq!(
            reply.response.status().as_u16(),
            200,
            "{op}: {}",
            String::from_utf8_lossy(reply.response.body())
        );
        serde_json::from_slice(reply.response.body()).unwrap()
    };

    // Configure role_separation forbidding approver == effect on the same principal.
    trust_call(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-guard-1",
            "expected_revision": 0,
            "reason": "Bridge preflight guard fixture",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 3600,
                "evidence_retention_days": 30,
                "require_separation": true
            },
            "role_separation": {
                "enabled": true,
                "incompatible_roles": [["approver", "effect"]],
                "principals": {
                    "admin": "p-admin",
                    "requester": "p-req",
                    "approver-effect": "p-dual",
                    "effect-only": "p-effect"
                }
            },
            "identities": [
                {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]},
                {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
                {"subject": "approver-effect", "token": APPROVER_EFFECT, "integrity": 2, "roles": ["approver", "effect"]},
                {"subject": "effect-only", "token": EFFECT_ONLY, "integrity": 2, "roles": ["effect"]}
            ]
        }),
        "",
    );
    trust_call(
        &service,
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "m-guard-1",
            "mandate_id": "m-guard",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/guard",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier-guard"
        }),
        ADMIN,
    );

    let act1 = trust_call(
        &service,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-guard-1",
            "mandate_id": "m-guard",
            "resource": "invoice/guard",
            "amount_minor": 200,
            "currency": "EUR",
            "beneficiary": "supplier-guard",
            "idempotency_key": "guard-inflight-key"
        }),
        REQUESTER,
    );
    let act1_id = act1["id"].as_str().unwrap().to_string();
    let act1_digest = act1["content_digest"].as_str().unwrap().to_string();
    assert_eq!(
        trust_call(
            &service,
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": "app-guard-1",
                "action_id": act1_id,
                "mandate_id": "m-guard",
                "content_digest": act1_digest,
                "resource": "invoice/guard",
                "amount_minor": 200,
                "currency": "EUR",
                "beneficiary": "supplier-guard"
            }),
            APPROVER_EFFECT,
        )["state"],
        "approved"
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let state = Arc::new(Mutex::new(SimulatedIetf09Ledger::default()));
    state
        .lock()
        .unwrap()
        .in_flight
        .insert("guard-inflight-key".into());
    let stop = Arc::new(AtomicBool::new(false));
    let server_state = Arc::clone(&state);
    let server_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !server_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    handle_client(stream, &server_state);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let bridge = TrustLoopbackEffectBridge::new(peer_addr, Duration::from_secs(2)).unwrap();

    // 1. Pre-socket role separation guard: approver-effect holds `effect` role
    //    at I2, but approved act1 so role_separation MUST refuse at 0 TCP calls.
    let snap_before = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    let sep_err = bridge
        .commit_approved(
            &service,
            &authority,
            SESSION,
            APPROVER_EFFECT,
            "ev-sep-blocked",
            &act1_id,
        )
        .unwrap_err();
    assert_eq!(sep_err, BridgeError::RoleSeparationConflict);
    assert_eq!(state.lock().unwrap().total_requests, 0);
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_before
    );

    // 2. Pre-socket event_id reuse guard: already-used event_id refuses at 0 TCP calls.
    let dup_ev_err = bridge
        .commit_approved(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "app-guard-1",
            &act1_id,
        )
        .unwrap_err();
    assert_eq!(dup_ev_err, BridgeError::EventAlreadyUsed);
    assert_eq!(state.lock().unwrap().total_requests, 0);

    // 3. 409 InFlightConcurrent -> Trust durably records `unknown` (`UnknownRecorded`).
    let inflight = bridge
        .commit_approved(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "ev-inflight-1",
            &act1_id,
        )
        .unwrap();
    assert_eq!(
        inflight,
        BridgeOutcome::UnknownRecorded {
            action_id: act1_id.clone(),
            action_digest: act1_digest.clone(),
            reason: "remote-in-flight-409",
        }
    );
    assert_eq!(state.lock().unwrap().total_requests, 1);

    // 4. Pre-socket unknown_reconcile_seconds cooldown guard: reconcile refuses at 0 extra TCP calls.
    let cooldown_err = bridge
        .reconcile_unknown(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "ev-rec-early",
            &act1_id,
        )
        .unwrap_err();
    assert_eq!(cooldown_err, BridgeError::ReconcileNotReady);
    assert_eq!(state.lock().unwrap().total_requests, 1);

    // 5. Lower unknown_reconcile_seconds to 0, confirm peer commits, then reconcile_unknown -> Reconciled.
    let current_rev = {
        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/trust-actions")
            .header(header::HOST, authority.host())
            .header(header::COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .body(Vec::new())
            .unwrap();
        let reply = service.handle(req).unwrap();
        serde_json::from_slice::<Value>(reply.response.body()).unwrap()["revision"]
            .as_i64()
            .unwrap()
    };
    trust_call(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-guard-2",
            "expected_revision": current_rev,
            "reason": "Allow immediate reconciliation after cooldown test",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 30,
                "require_separation": true
            },
            "role_separation": {
                "enabled": true,
                "incompatible_roles": [["approver", "effect"]],
                "principals": {
                    "admin": "p-admin",
                    "requester": "p-req",
                    "approver-effect": "p-dual",
                    "effect-only": "p-effect"
                }
            },
            "identities": [
                {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]},
                {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
                {"subject": "approver-effect", "token": APPROVER_EFFECT, "integrity": 2, "roles": ["approver", "effect"]},
                {"subject": "effect-only", "token": EFFECT_ONLY, "integrity": 2, "roles": ["effect"]}
            ]
        }),
        ADMIN,
    );
    {
        let mut guard = state.lock().unwrap();
        guard.in_flight.remove("guard-inflight-key");
        guard.entries.insert(
            "guard-inflight-key".into(),
            (Vec::new(), "rcpt-inflight-1".into(), act1_digest.clone()),
        );
    }
    let reconciled = bridge
        .reconcile_unknown(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "ev-rec-ok",
            &act1_id,
        )
        .unwrap();
    assert_eq!(
        reconciled,
        BridgeOutcome::Reconciled {
            action_id: act1_id,
            remote_receipt_id: "rcpt-inflight-1".into(),
            action_digest: act1_digest,
        }
    );

    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(peer_addr);
    handle.join().unwrap();

    // 6. Post-remote Trust sync failure MUST retain the observed RemoteEffectOutcome
    //    via BridgeError::TrustSyncFailedAfterRemote (never mistaken for non-mutating refusal).
    //    Also exercises echoed Idempotency-Key response header matching on 201 Created.
    let m2_act = {
        trust_call(
            &service,
            "mandate-create",
            &json!({
                "schema_version": 1,
                "event_id": "m-guard-2",
                "mandate_id": "m-guard-2",
                "subject": "requester",
                "actions": ["settle"],
                "resource": "invoice/guard-2",
                "max_amount_minor": 1000,
                "currency": "EUR",
                "beneficiary": "supplier-guard"
            }),
            ADMIN,
        );
        let a = trust_call(
            &service,
            "request",
            &json!({
                "schema_version": 1,
                "event_id": "req-guard-2",
                "mandate_id": "m-guard-2",
                "resource": "invoice/guard-2",
                "amount_minor": 150,
                "currency": "EUR",
                "beneficiary": "supplier-guard",
                "idempotency_key": "guard-sync-fail-key"
            }),
            REQUESTER,
        );
        let aid = a["id"].as_str().unwrap().to_string();
        let adig = a["content_digest"].as_str().unwrap().to_string();
        assert_eq!(
            trust_call(
                &service,
                "approve",
                &json!({
                    "schema_version": 1,
                    "event_id": "app-guard-2",
                    "action_id": aid,
                    "mandate_id": "m-guard-2",
                    "content_digest": adig,
                    "resource": "invoice/guard-2",
                    "amount_minor": 150,
                    "currency": "EUR",
                    "beneficiary": "supplier-guard"
                }),
                APPROVER_EFFECT,
            )["state"],
            "approved"
        );
        (aid, adig)
    };
    let (act2_id, act2_digest) = m2_act;

    // Peer commits remotely and injects a deterministic post-remote Trust write
    // refusal (`trust-actions.json.initializing` marker, which does not block the
    // held shared `reserve_trust(false)` preflight/sink lock — avoiding circular
    // wait with H05's held shared reservation while deterministically failing the
    // subsequent exclusive `POST ?action=commit`).
    let sync_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let sync_addr = sync_listener.local_addr().unwrap();
    let init_marker = dir.path().join(".swarm/trust-actions.json.initializing");
    let init_marker_peer = init_marker.clone();
    let digest_for_peer = act2_digest.clone();
    let peer_thread = std::thread::spawn(move || {
        let (mut stream, _) = sync_listener.accept().unwrap();
        let _ = read_http1_request(&mut stream);
        std::fs::write(&init_marker_peer, b"pending").unwrap();

        let raw = serde_json::to_vec(&json!({
            "idempotency_key": "guard-sync-fail-key",
            "receipt_id": "rcpt-sync-fail",
            "action_digest": digest_for_peer,
            "replayed": false
        }))
        .unwrap();
        let head = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nIdempotency-Key: \"guard-sync-fail-key\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            raw.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&raw);
        let _ = stream.flush();
    });

    let sync_bridge = TrustLoopbackEffectBridge::new(sync_addr, Duration::from_secs(2)).unwrap();
    let sync_err = sync_bridge
        .commit_approved(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "ev-sync-fail",
            &act2_id,
        )
        .unwrap_err();
    peer_thread.join().unwrap();
    let _ = std::fs::remove_file(&init_marker);
    assert_eq!(
        sync_err,
        BridgeError::TrustSyncFailedAfterRemote {
            remote_outcome: RemoteEffectOutcome::Committed {
                receipt_id: "rcpt-sync-fail".into(),
                action_digest: act2_digest,
                replayed: false,
            },
            trust_code: "trust-bridge-trust-http-refused".into(),
        }
    );

    // 7. Echoed Idempotency-Key header mismatch on 201 Created -> OutcomeUnknown (never Committed).
    let bad_echo_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bad_echo_addr = bad_echo_listener.local_addr().unwrap();
    let bad_echo_digest = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    let bad_echo_thread = std::thread::spawn(move || {
        let (mut stream, _) = bad_echo_listener.accept().unwrap();
        let _ = read_http1_request(&mut stream);
        let raw = serde_json::to_vec(&json!({
            "idempotency_key": "echo-key-expected",
            "receipt_id": "rcpt-bad-echo",
            "action_digest": bad_echo_digest,
            "replayed": false
        }))
        .unwrap();
        let head = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nIdempotency-Key: \"echo-key-wrong\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            raw.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&raw);
        let _ = stream.flush();
    });
    let echo_client = LoopbackEffectClient::new(bad_echo_addr, Duration::from_secs(2)).unwrap();
    let echo_outcome = echo_client
        .commit("echo-key-expected", bad_echo_digest, b"{}")
        .unwrap();
    bad_echo_thread.join().unwrap();
    assert_eq!(
        echo_outcome,
        RemoteEffectOutcome::OutcomeUnknown {
            reason: "remote-idempotency-header-mismatch",
        }
    );

    // 8. Pre-socket data_policy refusal returns BridgeError::DataPolicyDenied at 0 TCP calls.
    //    Reuses the approved action created before data_policy was enabled, then enables a
    //    restrictive data_policy so data_policy::action_admission refuses with E::Data(_).
    let dp_rev = {
        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/trust-actions")
            .header(header::HOST, authority.host())
            .header(header::COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .body(Vec::new())
            .unwrap();
        let reply = service.handle(req).unwrap();
        serde_json::from_slice::<Value>(reply.response.body()).unwrap()["revision"]
            .as_i64()
            .unwrap()
    };
    trust_call(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-guard-dp",
            "expected_revision": dp_rev,
            "reason": "Enable restrictive data_policy to verify pre-socket DataPolicyDenied",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 30,
                "require_separation": true
            },
            "data_policy": {
                "enabled": true,
                "resources": [],
                "classifications": ["public"],
                "destinations": ["local-ledger"],
                "providers": ["swarm"],
                "tools": ["simulated-settlement"]
            },
            "identities": [
                {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]},
                {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
                {"subject": "approver-effect", "token": APPROVER_EFFECT, "integrity": 2, "roles": ["approver", "effect"]},
                {"subject": "effect-only", "token": EFFECT_ONLY, "integrity": 2, "roles": ["effect"]}
            ]
        }),
        ADMIN,
    );
    let dp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dp_addr = dp_listener.local_addr().unwrap();
    dp_listener.set_nonblocking(true).unwrap();
    let dp_bridge = TrustLoopbackEffectBridge::new(dp_addr, Duration::from_secs(2)).unwrap();
    let dp_err = dp_bridge
        .commit_approved(
            &service,
            &authority,
            SESSION,
            EFFECT_ONLY,
            "ev-dp-blocked",
            &act2_id,
        )
        .unwrap_err();
    assert_eq!(dp_err, BridgeError::DataPolicyDenied);
    assert!(
        matches!(dp_listener.accept(), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "DataPolicyDenied must refuse before opening any TCP socket"
    );

    service.close().unwrap();
}

/// End-to-end qualification of persisted `http_egress` operator policy:
/// preview (non-mutating), invalid-input refusals without mutation, close/reopen
/// persistence, fail-closed `for_policy_peer` on absent/disabled policy, loopback
/// port allowlist refusal on BOTH `for_policy_peer` and `new`, strict
/// `require_idempotency_key_echo` enforcement (`UnknownRecorded` on omitted echo,
/// `Reconciled`/`Committed` on matching echo), and kill-switch disabling reconcile.
#[cfg(target_os = "linux")]
#[test]
fn trust_http_egress_policy_persisted_reopen_allowlist_timeout_and_echo_enforcement() {
    use http::{header, Request};
    use swarm_engine::{RootStore, SystemEnvironment};
    use swarm_web::{
        trust_http_connector::{BridgeError, BridgeOutcome, TrustLoopbackEffectBridge},
        LocalWebAuthority, NativeHttpService,
    };

    const SESSION: &str = "session-112233445566778899aabbcc";
    const ADMIN: &str = "admin-egress-policy-01";
    const REQUESTER: &str = "req-egress-policy-001";
    const APPROVER: &str = "app-egress-policy-001";
    const EFFECT: &str = "eff-egress-policy-001";

    // Non-loopback refuses immediately in for_policy_peer before any Root or socket.
    let remote = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)), 443);
    assert_eq!(
        TrustLoopbackEffectBridge::for_policy_peer(remote)
            .err()
            .unwrap(),
        BridgeError::Contract(ConnectorContractError::NonLoopbackAddress)
    );

    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("trust-http-egress-")
        .tempdir_in(&area)
        .unwrap();
    let web_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    RootStore::initialize(dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let service = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
    )
    .unwrap();

    let trust_raw =
        |svc: &NativeHttpService, op: &str, body: &Value, token: &str| -> (u16, Value) {
            let mut builder = Request::builder()
                .method("POST")
                .uri(format!("/api/v1/trust-actions?action={op}"))
                .header(header::HOST, authority.host())
                .header(header::COOKIE, format!("{}={SESSION}", authority.cookie_name()))
                .header(header::ORIGIN, format!("http://{}", authority.host()))
                .header("x-swarm-csrf", authority.csrf_token());
            if !token.is_empty() {
                builder = builder.header("authorization", format!("Bearer {token}"));
            }
            let req = builder.body(serde_json::to_vec(body).unwrap()).unwrap();
            let reply = svc.handle(req).unwrap();
            (
                reply.response.status().as_u16(),
                serde_json::from_slice(reply.response.body()).unwrap(),
            )
        };

    let base_identities = json!([
        {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]},
        {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
        {"subject": "approver", "token": APPROVER, "integrity": 2, "roles": ["approver"]},
        {"subject": "effect", "token": EFFECT, "integrity": 2, "roles": ["effect"]}
    ]);
    let base_policy = json!({
        "mandate_ttl_seconds": 3600,
        "unknown_reconcile_seconds": 0,
        "evidence_retention_days": 30,
        "require_separation": true
    });

    // 1. Initial configuration WITHOUT http_egress preserves legacy omission.
    let (st, _) = trust_raw(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-egress-0",
            "expected_revision": 0,
            "reason": "Initial Trust setup without http_egress",
            "policy": base_policy,
            "identities": base_identities
        }),
        "",
    );
    assert_eq!(st, 200);

    // Prepare mandate + approved action 1.
    let (st, _) = trust_raw(
        &service,
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "m-egress-1",
            "mandate_id": "m-egress",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/egress",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier-egress"
        }),
        ADMIN,
    );
    assert_eq!(st, 200);
    let (st, act1) = trust_raw(
        &service,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-egress-1",
            "mandate_id": "m-egress",
            "resource": "invoice/egress",
            "amount_minor": 250,
            "currency": "EUR",
            "beneficiary": "supplier-egress",
            "idempotency_key": "egress-key-1"
        }),
        REQUESTER,
    );
    assert_eq!(st, 200);
    let act1_id = act1["id"].as_str().unwrap().to_string();
    let act1_digest = act1["content_digest"].as_str().unwrap().to_string();
    let (st, app1) = trust_raw(
        &service,
        "approve",
        &json!({
            "schema_version": 1,
            "event_id": "app-egress-1",
            "action_id": act1_id,
            "mandate_id": "m-egress",
            "content_digest": act1_digest,
            "resource": "invoice/egress",
            "amount_minor": 250,
            "currency": "EUR",
            "beneficiary": "supplier-egress"
        }),
        APPROVER,
    );
    assert_eq!(st, 200);
    assert_eq!(app1["state"], "approved");

    // 2. Policy-governed bridge fails closed (EgressDisabled, 0 TCP calls) when http_egress is absent.
    let peer_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_addr = peer_listener.local_addr().unwrap();
    let peer_port = peer_addr.port();
    peer_listener.set_nonblocking(true).unwrap();

    let policy_bridge = TrustLoopbackEffectBridge::for_policy_peer(peer_addr).unwrap();
    assert_eq!(
        policy_bridge
            .commit_approved(&service, &authority, SESSION, EFFECT, "ev-unconfigured", &act1_id)
            .unwrap_err(),
        BridgeError::EgressDisabled
    );
    assert!(matches!(
        peer_listener.accept(),
        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock
    ));

    // 3. Invalid http_egress configurations MUST refuse 400 without mutating trust-actions.json.
    let snap_before_invalid = std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap();
    let invalid_blocks = [
        json!(null),
        json!({"enabled": true, "allowed_loopback_ports": [], "io_timeout_ms": 2000, "require_idempotency_key_echo": false}),
        json!({"enabled": true, "allowed_loopback_ports": [peer_port], "io_timeout_ms": 0, "require_idempotency_key_echo": false}),
        json!({"enabled": false, "allowed_loopback_ports": [0], "io_timeout_ms": 0, "require_idempotency_key_echo": false}),
        json!({"enabled": false, "allowed_loopback_ports": [peer_port, peer_port], "io_timeout_ms": 0, "require_idempotency_key_echo": false}),
        json!({"enabled": false, "allowed_loopback_ports": [peer_port], "io_timeout_ms": 300001, "require_idempotency_key_echo": false}),
        json!({"enabled": false, "allowed_loopback_ports": [peer_port], "io_timeout_ms": 1000, "require_idempotency_key_echo": false, "extra": true}),
    ];
    for (idx, block) in invalid_blocks.iter().enumerate() {
        let (bad_st, _) = trust_raw(
            &service,
            "config-apply",
            &json!({
                "schema_version": 1,
                "event_id": format!("cfg-egress-bad-{idx}"),
                "expected_revision": 1,
                "reason": "Invalid http_egress regression check",
                "policy": base_policy,
                "http_egress": block,
                "identities": base_identities
            }),
            ADMIN,
        );
        assert_eq!(bad_st, 400, "invalid http_egress #{idx} must refuse 400");
    }
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_before_invalid
    );

    // 4. config-preview projects http_egress without mutating state.
    let other_port = if peer_port == 65535 { 65534 } else { peer_port + 1 };
    let (prev_st, prev_doc) = trust_raw(
        &service,
        "config-preview",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-egress-preview-1",
            "expected_revision": 1,
            "reason": "Preview loopback egress allowlist without peer port",
            "policy": base_policy,
            "http_egress": {
                "enabled": true,
                "allowed_loopback_ports": [other_port],
                "io_timeout_ms": 2000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        ADMIN,
    );
    assert_eq!(prev_st, 200);
    assert_eq!(prev_doc["applied"], false);
    assert_eq!(prev_doc["http_egress"]["enabled"], true);
    assert_eq!(prev_doc["http_egress"]["allowed_loopback_ports"], json!([other_port]));
    assert_eq!(
        std::fs::read(dir.path().join(".swarm/trust-actions.json")).unwrap(),
        snap_before_invalid
    );

    // 5. Persist http_egress with enabled=true on [other_port], close & reopen Root ->
    //    BOTH for_policy_peer AND new() refuse peer_port with EgressPortDenied at 0 TCP calls.
    let (st, _) = trust_raw(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-egress-apply-other-port",
            "expected_revision": 1,
            "reason": "Enable loopback egress on other_port only",
            "policy": base_policy,
            "http_egress": {
                "enabled": true,
                "allowed_loopback_ports": [other_port],
                "io_timeout_ms": 2000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        ADMIN,
    );
    assert_eq!(st, 200);
    service.close().unwrap();

    let reopened = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
    )
    .unwrap();
    // Verify show projection retains http_egress and policy_bounds.http_egress after reopen.
    let show_req = Request::builder()
        .method("GET")
        .uri("/api/v1/trust-actions")
        .header(header::HOST, authority.host())
        .header(header::COOKIE, format!("{}={SESSION}", authority.cookie_name()))
        .body(Vec::new())
        .unwrap();
    let show_doc: Value =
        serde_json::from_slice(reopened.handle(show_req).unwrap().response.body()).unwrap();
    assert_eq!(show_doc["http_egress"]["enabled"], true);
    assert_eq!(show_doc["http_egress"]["allowed_loopback_ports"], json!([other_port]));
    assert_eq!(show_doc["http_egress"]["io_timeout_ms"], 2000);
    assert_eq!(show_doc["http_egress"]["require_idempotency_key_echo"], true);
    assert_eq!(show_doc["policy_bounds"]["http_egress"]["loopback_only"], true);
    assert_eq!(show_doc["policy_bounds"]["http_egress"]["max_allowed_ports"], 64);

    // Re-create mandate + action on current revision 2 (policy revision changed).
    let (st, _) = trust_raw(
        &reopened,
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "m-egress-2",
            "mandate_id": "m-egress-2",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/egress",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier-egress"
        }),
        ADMIN,
    );
    assert_eq!(st, 200);
    let (st, act2) = trust_raw(
        &reopened,
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-egress-2",
            "mandate_id": "m-egress-2",
            "resource": "invoice/egress",
            "amount_minor": 300,
            "currency": "EUR",
            "beneficiary": "supplier-egress",
            "idempotency_key": "egress-key-2"
        }),
        REQUESTER,
    );
    assert_eq!(st, 200);
    let act2_id = act2["id"].as_str().unwrap().to_string();
    let act2_digest = act2["content_digest"].as_str().unwrap().to_string();
    let (st, _) = trust_raw(
        &reopened,
        "approve",
        &json!({
            "schema_version": 1,
            "event_id": "app-egress-2",
            "action_id": act2_id,
            "mandate_id": "m-egress-2",
            "content_digest": act2_digest,
            "resource": "invoice/egress",
            "amount_minor": 300,
            "currency": "EUR",
            "beneficiary": "supplier-egress"
        }),
        APPROVER,
    );
    assert_eq!(st, 200);

    assert_eq!(
        policy_bridge
            .commit_approved(&reopened, &authority, SESSION, EFFECT, "ev-port-denied-1", &act2_id)
            .unwrap_err(),
        BridgeError::EgressPortDenied
    );
    let explicit_bridge = TrustLoopbackEffectBridge::new(peer_addr, Duration::from_secs(2)).unwrap();
    assert_eq!(
        explicit_bridge
            .commit_approved(&reopened, &authority, SESSION, EFFECT, "ev-port-denied-2", &act2_id)
            .unwrap_err(),
        BridgeError::EgressPortDenied
    );
    assert!(matches!(
        peer_listener.accept(),
        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock
    ));

    // 6. Admit peer_port with require_idempotency_key_echo = true; test missing echo ->
    //    UnknownRecorded -> matching echo GET /receipts/{key} -> Reconciled, then matching
    //    echo POST /effects -> Committed using persisted io_timeout_ms!
    let (st, _) = trust_raw(
        &reopened,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-egress-apply-peer-port",
            "expected_revision": 2,
            "reason": "Admit peer_port with strict Idempotency-Key echo requirement",
            "policy": base_policy,
            "http_egress": {
                "enabled": true,
                "allowed_loopback_ports": [peer_port],
                "io_timeout_ms": 2000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        ADMIN,
    );
    assert_eq!(st, 200);

    // Create fresh mandate + 2 approved actions under revision 3.
    let (st, _) = trust_raw(
        &reopened,
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "m-egress-3",
            "mandate_id": "m-egress-3",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/egress",
            "max_amount_minor": 2000,
            "currency": "EUR",
            "beneficiary": "supplier-egress"
        }),
        ADMIN,
    );
    assert_eq!(st, 200);
    let make_approved = |svc: &NativeHttpService, suffix: &str, amount: i64| -> (String, String) {
        let (s1, a) = trust_raw(
            svc,
            "request",
            &json!({
                "schema_version": 1,
                "event_id": format!("req-egress-{suffix}"),
                "mandate_id": "m-egress-3",
                "resource": "invoice/egress",
                "amount_minor": amount,
                "currency": "EUR",
                "beneficiary": "supplier-egress",
                "idempotency_key": format!("egress-key-{suffix}")
            }),
            REQUESTER,
        );
        assert_eq!(s1, 200);
        let id = a["id"].as_str().unwrap().to_string();
        let dig = a["content_digest"].as_str().unwrap().to_string();
        let (s2, ap) = trust_raw(
            svc,
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": format!("app-egress-{suffix}"),
                "action_id": id,
                "mandate_id": "m-egress-3",
                "content_digest": dig,
                "resource": "invoice/egress",
                "amount_minor": amount,
                "currency": "EUR",
                "beneficiary": "supplier-egress"
            }),
            APPROVER,
        );
        assert_eq!(s2, 200);
        assert_eq!(ap["state"], "approved");
        (id, dig)
    };
    let (act3_id, act3_digest) = make_approved(&reopened, "3a", 400);
    let (act4_id, act4_digest) = make_approved(&reopened, "3b", 450);

    // Spawn a minimal loopback peer handling 3 requests:
    //   req 1 (POST egress-key-3a): 201 Created WITHOUT echoed Idempotency-Key -> UnknownRecorded
    //   req 2 (GET /receipts/egress-key-3a): 200 OK WITH echoed Idempotency-Key -> Reconciled
    //   req 3 (POST egress-key-3b): 201 Created WITH echoed Idempotency-Key -> Committed
    let d3 = act3_digest.clone();
    let d4 = act4_digest.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let peer_handle = std::thread::spawn(move || {
        let mut req_no = 0usize;
        while !stop_srv.load(Ordering::Relaxed) {
            match peer_listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if read_http1_request(&mut stream).is_none() {
                        continue;
                    }
                    req_no += 1;
                    match req_no {
                        1 => {
                            let raw = serde_json::to_vec(&json!({
                                "idempotency_key": "egress-key-3a",
                                "receipt_id": "rcpt-egress-3a",
                                "action_digest": d3,
                                "replayed": false
                            }))
                            .unwrap();
                            let head = format!(
                                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                raw.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(&raw);
                        }
                        2 => {
                            let raw = serde_json::to_vec(&json!({
                                "idempotency_key": "egress-key-3a",
                                "receipt_id": "rcpt-egress-3a",
                                "action_digest": d3,
                                "replayed": true
                            }))
                            .unwrap();
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nIdempotency-Key: \"egress-key-3a\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                raw.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(&raw);
                        }
                        3 => {
                            let raw = serde_json::to_vec(&json!({
                                "idempotency_key": "egress-key-3b",
                                "receipt_id": "rcpt-egress-3b",
                                "action_digest": d4,
                                "replayed": false
                            }))
                            .unwrap();
                            let head = format!(
                                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nIdempotency-Key: \"egress-key-3b\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                raw.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(&raw);
                        }
                        _ => {}
                    }
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        req_no
    });

    assert_eq!(
        policy_bridge
            .commit_approved(&reopened, &authority, SESSION, EFFECT, "ev-3a-no-echo", &act3_id)
            .unwrap(),
        BridgeOutcome::UnknownRecorded {
            action_id: act3_id.clone(),
            action_digest: act3_digest.clone(),
            reason: "remote-idempotency-header-missing",
        }
    );
    assert_eq!(
        policy_bridge
            .reconcile_unknown(&reopened, &authority, SESSION, EFFECT, "ev-3a-rec-echo", &act3_id)
            .unwrap(),
        BridgeOutcome::Reconciled {
            action_id: act3_id,
            remote_receipt_id: "rcpt-egress-3a".into(),
            action_digest: act3_digest,
        }
    );
    assert_eq!(
        policy_bridge
            .commit_approved(&reopened, &authority, SESSION, EFFECT, "ev-3b-with-echo", &act4_id)
            .unwrap(),
        BridgeOutcome::Committed {
            action_id: act4_id,
            remote_receipt_id: "rcpt-egress-3b".into(),
            action_digest: act4_digest,
            replayed: false,
        }
    );

    // 7. Disabling http_egress acts as a fail-closed kill switch (0 extra TCP calls).
    let (act5_id, _) = make_approved(&reopened, "3c", 100);
    let (st, _) = trust_raw(
        &reopened,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-egress-killswitch",
            "expected_revision": 3,
            "reason": "Disable http_egress while retaining allowlist and timeout",
            "policy": base_policy,
            "http_egress": {
                "enabled": false,
                "allowed_loopback_ports": [peer_port],
                "io_timeout_ms": 2000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        ADMIN,
    );
    assert_eq!(st, 200);
    assert_eq!(
        policy_bridge
            .commit_approved(&reopened, &authority, SESSION, EFFECT, "ev-3c-killed", &act5_id)
            .unwrap_err(),
        BridgeError::EgressDisabled
    );

    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(peer_addr);
    let served_requests = peer_handle.join().unwrap();
    assert_eq!(served_requests, 3);
    reopened.close().unwrap();
}

/// Held-lock `reconcile_unknown` / `reconcile_unknown_at_revision` witness:
/// 1. Unauthenticated caller refuses `EffectUnauthorized` before `revision`
///    check (0 TCP requests, never leaks current revision).
/// 2. Stale `expected_revision` refuses `RevisionChanged` with 0 TCP requests.
/// 3. While `GET /receipts/{key}` is in flight on the loopback peer, Trust's
///    shared reservation (`reserve_trust(false)`) is genuinely held: a
///    concurrent exclusive `config-apply` disabling `http_egress` blocks until
///    the reconcile TCP exchange completes, while a concurrent shared `show`
///    progresses without waiting.
/// 4. Once `config-apply` finishes and disables `http_egress`, any subsequent
///    `reconcile_unknown` fails closed with `EgressDisabled` (0 TCP requests).
/// 5. Re-enabling `http_egress` allows `reconcile_unknown_at_revision` at the
///    exact new revision to transition `unknown -> reconciled`.
#[cfg(target_os = "linux")]
#[test]
fn trust_reconcile_unknown_holds_shared_lock_enforces_revision_and_egress_policy() {
    use http::{
        header::{COOKIE, HOST, ORIGIN},
        Request, StatusCode,
    };
    use std::sync::mpsc;
    use swarm_engine::{RootStore, SystemEnvironment};
    use swarm_web::{
        trust_http_connector::{BridgeError, BridgeOutcome, TrustLoopbackEffectBridge},
        LocalWebAuthority, NativeHttpService,
    };

    const SESSION: &str = "session-fedcba9876543210fedcba98";
    const REQUESTER: &str = "reclock-requester-token-1";
    const APPROVER: &str = "reclock-approver-token-1";
    const EFFECT: &str = "reclock-effect-token-0001";
    const ADMIN: &str = "reclock-admin-token-00001";

    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("trust-reconcile-lock-")
        .tempdir_in(&area)
        .unwrap();
    let web_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    RootStore::initialize(dir.path(), &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let service = Arc::new(
        NativeHttpService::open(
            dir.path(),
            LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap(),
        )
        .unwrap(),
    );

    let peer_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_addr = peer_listener.local_addr().unwrap();
    let peer_port = peer_addr.port();

    let base_policy = json!({
        "mandate_ttl_seconds": 3600,
        "unknown_reconcile_seconds": 0,
        "evidence_retention_days": 365,
        "require_separation": true
    });
    let base_identities = json!([
        {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
        {"subject": "approver", "token": APPROVER, "integrity": 2, "roles": ["approver"]},
        {"subject": "executor", "token": EFFECT, "integrity": 2, "roles": ["effect"]},
        {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin"]}
    ]);

    let post_trust = |svc: &NativeHttpService, op: &str, body: &Value, token: &str| -> Value {
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/trust-actions?action={op}"))
            .header(HOST, authority.host())
            .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .header(ORIGIN, format!("http://{}", authority.host()))
            .header("x-swarm-csrf", authority.csrf_token());
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let reply = svc
            .handle(req.body(serde_json::to_vec(body).unwrap()).unwrap())
            .unwrap();
        assert_eq!(reply.response.status(), StatusCode::OK, "{op}");
        serde_json::from_slice(reply.response.body()).unwrap()
    };

    post_trust(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-reclock-1",
            "expected_revision": 0,
            "reason": "Enable loopback http_egress for reconcile lock test",
            "policy": base_policy,
            "http_egress": {
                "enabled": true,
                "allowed_loopback_ports": [peer_port],
                "io_timeout_ms": 5000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        "",
    );
    assert_eq!(
        post_trust(
            &service,
            "mandate-create",
            &json!({
                "schema_version": 1,
                "event_id": "m-reclock",
                "mandate_id": "m-reclock",
                "subject": "requester",
                "actions": ["settle"],
                "resource": "invoice/reclock",
                "max_amount_minor": 5000,
                "currency": "EUR",
                "beneficiary": "supplier-reclock"
            }),
            ADMIN,
        )["state"],
        "admitted"
    );

    // Create two actions in state `unknown` (via commit lose_response: true).
    let make_unknown = |suffix: &str| -> (String, String) {
        let req = post_trust(
            &service,
            "request",
            &json!({
                "schema_version": 1,
                "event_id": format!("req-reclock-{suffix}"),
                "mandate_id": "m-reclock",
                "resource": "invoice/reclock",
                "amount_minor": 250,
                "currency": "EUR",
                "beneficiary": "supplier-reclock",
                "idempotency_key": format!("reclock-key-{suffix}")
            }),
            REQUESTER,
        );
        let id = req["id"].as_str().unwrap().to_string();
        let digest = req["content_digest"].as_str().unwrap().to_string();
        assert_eq!(
            post_trust(
                &service,
                "approve",
                &json!({
                    "schema_version": 1,
                    "event_id": format!("app-reclock-{suffix}"),
                    "action_id": id,
                    "mandate_id": "m-reclock",
                    "content_digest": digest,
                    "resource": "invoice/reclock",
                    "amount_minor": 250,
                    "currency": "EUR",
                    "beneficiary": "supplier-reclock"
                }),
                APPROVER,
            )["state"],
            "approved"
        );
        assert_eq!(
            post_trust(
                &service,
                "commit",
                &json!({
                    "schema_version": 1,
                    "event_id": format!("com-reclock-{suffix}"),
                    "action_id": id,
                    "lose_response": true
                }),
                EFFECT,
            )["state"],
            "unknown"
        );
        (id, digest)
    };
    let (act1_id, _act1_digest) = make_unknown("1");
    let (act2_id, act2_digest) = make_unknown("2");

    let bridge = TrustLoopbackEffectBridge::for_policy_peer(peer_addr).unwrap();

    // 1. Auth-before-revision guard: bad token with wrong expected_revision MUST
    // return EffectUnauthorized, never RevisionChanged (0 TCP calls).
    let unauth_err = bridge
        .reconcile_unknown_at_revision(
            &service,
            &authority,
            SESSION,
            "bad-effect-token",
            "ev-reclock-unauth",
            &act1_id,
            999,
        )
        .unwrap_err();
    assert!(
        matches!(unauth_err, BridgeError::EffectUnauthorized { .. }),
        "{unauth_err:?}"
    );

    // 2. Stale expected_revision refuses RevisionChanged with 0 TCP calls.
    assert_eq!(
        bridge
            .reconcile_unknown_at_revision(
                &service,
                &authority,
                SESSION,
                EFFECT,
                "ev-reclock-stale",
                &act1_id,
                99,
            )
            .unwrap_err(),
        BridgeError::RevisionChanged {
            expected: 99,
            actual: 1,
        }
    );

    // 3. Synchronized loopback peer:
    //   req 1 (GET /receipts/reclock-key-1): signals `entered_tx`, waits on
    //         `release_rx`, then replies 404 (so action 1 stays `unknown` without
    //         needing a follow-up exclusive write while we observe the lock!).
    //   req 2 (GET /receipts/reclock-key-2): replies 200 OK with echoed header.
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let d2 = act2_digest.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    peer_listener.set_nonblocking(true).unwrap();
    let peer_handle = std::thread::spawn(move || {
        let mut req_no = 0usize;
        while !stop_srv.load(Ordering::Relaxed) {
            match peer_listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if read_http1_request(&mut stream).is_none() {
                        continue;
                    }
                    req_no += 1;
                    match req_no {
                        1 => {
                            let _ = entered_tx.send(());
                            let _ = release_rx.recv_timeout(Duration::from_secs(5));
                            let raw = b"{\"error\":\"transient-still-unknown\"}";
                            let head = format!(
                                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nIdempotency-Key: \"reclock-key-1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                raw.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(raw);
                        }
                        2 => {
                            let raw = serde_json::to_vec(&json!({
                                "idempotency_key": "reclock-key-2",
                                "receipt_id": "rcpt-reclock-2",
                                "action_digest": d2,
                                "replayed": true
                            }))
                            .unwrap();
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nIdempotency-Key: \"reclock-key-2\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                raw.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(&raw);
                        }
                        _ => {}
                    }
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        req_no
    });

    // Launch reconcile_unknown on action 1 in a background thread; wait until
    // the peer has accepted GET /receipts/reclock-key-1 (inside held shared lock).
    let svc_rec = Arc::clone(&service);
    let auth_rec = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    let act1_clone = act1_id.clone();
    let rec_thread = std::thread::spawn(move || {
        let b = TrustLoopbackEffectBridge::for_policy_peer(peer_addr).unwrap();
        b.reconcile_unknown_at_revision(
            &svc_rec,
            &auth_rec,
            SESSION,
            EFFECT,
            "ev-reclock-inflight",
            &act1_clone,
            1,
        )
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("reconcile GET should reach loopback peer");

    // While reconcile holds reserve_trust(false), a concurrent read-only GET show
    // MUST succeed without blocking.
    let show_req = Request::builder()
        .method("GET")
        .uri("/api/v1/trust-actions")
        .header(HOST, authority.host())
        .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
        .body(Vec::new())
        .unwrap();
    let show_reply = service.handle(show_req).unwrap();
    assert_eq!(show_reply.response.status(), StatusCode::OK);

    // Meanwhile, a concurrent exclusive config-apply disabling http_egress MUST
    // block until reconcile releases reserve_trust(false).
    let (cfg_done_tx, cfg_done_rx) = mpsc::channel::<StatusCode>();
    let svc_cfg = Arc::clone(&service);
    let auth_cfg = LocalWebAuthority::from_listener(&web_listener, SESSION).unwrap();
    let disable_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "event_id": "cfg-reclock-disable",
        "expected_revision": 1,
        "reason": "Disable http_egress concurrently during reconcile",
        "policy": base_policy,
        "http_egress": {
            "enabled": false,
            "allowed_loopback_ports": [peer_port],
            "io_timeout_ms": 5000,
            "require_idempotency_key_echo": true
        },
        "identities": base_identities
    }))
    .unwrap();
    let cfg_thread = std::thread::spawn(move || {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/trust-actions?action=config-apply")
            .header(HOST, auth_cfg.host())
            .header(COOKIE, format!("{}={SESSION}", auth_cfg.cookie_name()))
            .header(ORIGIN, format!("http://{}", auth_cfg.host()))
            .header("x-swarm-csrf", auth_cfg.csrf_token())
            .header("authorization", format!("Bearer {ADMIN}"))
            .body(disable_body)
            .unwrap();
        let reply = svc_cfg.handle(req).unwrap();
        let _ = cfg_done_tx.send(reply.response.status());
    });

    // Exclusive writer must NOT complete while reconcile holds the shared lock.
    assert!(
        cfg_done_rx.recv_timeout(Duration::from_millis(120)).is_err(),
        "exclusive config-apply must block while reconcile_unknown holds reserve_trust(false)"
    );

    // Release the peer -> reconcile completes as StillUnknown, releasing lock -> config-apply completes.
    release_tx.send(()).unwrap();
    assert_eq!(
        rec_thread.join().unwrap().unwrap(),
        BridgeOutcome::StillUnknown {
            action_id: act1_id.clone(),
            reason: "remote-receipt-absent",
            trust_mutated: false,
        }
    );
    assert_eq!(
        cfg_done_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        StatusCode::OK
    );
    cfg_thread.join().unwrap();

    // 4. Now http_egress is disabled at revision 2 -> reconcile_unknown refuses
    // EgressDisabled with 0 extra TCP calls.
    assert_eq!(
        bridge
            .reconcile_unknown_at_revision(
                &service,
                &authority,
                SESSION,
                EFFECT,
                "ev-reclock-disabled",
                &act2_id,
                2,
            )
            .unwrap_err(),
        BridgeError::EgressDisabled
    );

    // 5. Re-enable http_egress (revision 3) -> reconcile_unknown_at_revision(3)
    // transitions action 2 from `unknown` to `reconciled`.
    post_trust(
        &service,
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-reclock-reenable",
            "expected_revision": 2,
            "reason": "Re-enable http_egress for reconcile completion",
            "policy": base_policy,
            "http_egress": {
                "enabled": true,
                "allowed_loopback_ports": [peer_port],
                "io_timeout_ms": 5000,
                "require_idempotency_key_echo": true
            },
            "identities": base_identities
        }),
        ADMIN,
    );
    assert_eq!(
        bridge
            .reconcile_unknown_at_revision(
                &service,
                &authority,
                SESSION,
                EFFECT,
                "ev-reclock-complete",
                &act2_id,
                3,
            )
            .unwrap(),
        BridgeOutcome::Reconciled {
            action_id: act2_id,
            remote_receipt_id: "rcpt-reclock-2".into(),
            action_digest: act2_digest,
        }
    );

    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(peer_addr);
    assert_eq!(peer_handle.join().unwrap(), 2);
}
