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
