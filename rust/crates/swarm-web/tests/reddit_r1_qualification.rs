//! Deterministic Swarm-side technical qualification for the six scenarios
//! arbitrated in `REDDIT-SWARM-QUALIF R1` (`Swarm.md`, 23 December 2026):
//! H01b, P1-07, H05, H06/D01, P0-02/H04, and COUVERTURE.
//!
//! Uses only isolated temporary Roots under `swarm_engine::fixture_area()`,
//! the local simulated ledger, and a loopback-only HTTP/1 peer. No live
//! provider, remote internet endpoint, or OS power-loss interruption is claimed.

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_web::{
    trust_http_connector::{LoopbackEffectClient, RemoteEffectOutcome},
    HttpReply, LocalWebAuthority, NativeHttpService,
};

const SESSION: &str = "session-0123456789abcdef01234567";
const REQUESTER: &str = "r1-requester-token-1";
const APPROVER: &str = "r1-approver-token-1";
const ADMIN: &str = "r1-admin-token-0001";

fn post(
    service: &NativeHttpService,
    listener: &TcpListener,
    op: &str,
    raw: &[u8],
    token: &str,
    headers: &[&str],
) -> HttpReply {
    let authority = LocalWebAuthority::from_listener(listener, SESSION).unwrap();
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/trust-actions?action={op}"))
        .header(HOST, authority.host())
        .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
        .header(ORIGIN, format!("http://{}", authority.host()))
        .header("x-swarm-csrf", SESSION);
    if !token.is_empty() {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    for header in headers {
        request = request.header("idempotency-key", *header);
    }
    service.handle(request.body(raw.to_vec()).unwrap()).unwrap()
}

fn call(
    service: &NativeHttpService,
    listener: &TcpListener,
    op: &str,
    body: &Value,
    token: &str,
) -> Value {
    let reply = post(
        service,
        listener,
        op,
        &serde_json::to_vec(body).unwrap(),
        token,
        &[],
    );
    assert_eq!(reply.response.status(), StatusCode::OK);
    serde_json::from_slice(reply.response.body()).unwrap()
}

fn cmd(event: &str, mut body: Value) -> Value {
    body["schema_version"] = 1.into();
    body["event_id"] = event.into();
    body
}

fn journal(root: &Path) -> Vec<u8> {
    std::fs::read(root.join(".swarm/trust-actions.json")).unwrap()
}

fn config_payload(event: &str, expected_revision: i64) -> Value {
    cmd(
        event,
        json!({
            "expected_revision": expected_revision,
            "reason": "REDDIT-SWARM-QUALIF R1 synthetic fixture",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "delegation": {
                "max_depth": 2
            },
            "identities": [
                {"subject": "requester", "token": REQUESTER, "integrity": 1, "roles": ["requester"]},
                {"subject": "approver", "token": APPROVER, "integrity": 2, "roles": ["approver"]},
                {"subject": "admin", "token": ADMIN, "integrity": 3, "roles": ["admin", "effect"]}
            ]
        }),
    )
}

fn bootstrap_root(root: &Path, listener: &TcpListener) -> NativeHttpService {
    RootStore::initialize(root, &mut SystemEnvironment)
        .unwrap()
        .close()
        .unwrap();
    let service = NativeHttpService::open(
        root,
        LocalWebAuthority::from_listener(listener, SESSION).unwrap(),
    )
    .unwrap();
    call(
        &service,
        listener,
        "config-apply",
        &config_payload("cfg-init", 0),
        "",
    );
    let mandate = cmd(
        "m-parent",
        json!({
            "mandate_id": "m-parent",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/r1",
            "max_amount_minor": 1000,
            "currency": "EUR",
            "beneficiary": "supplier-r1"
        }),
    );
    let created = call(&service, listener, "mandate-create", &mandate, ADMIN);
    assert_eq!(created["state"], "admitted");
    service
}

/// H01b-Reddit-R1: observed original bytes vs mediated operator summary,
/// provenance (`original_digest`, `originals_missing`), and Biba read redaction.
#[test]
fn reddit_r1_h01b_observed_original_vs_mediated_summary() {
    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("reddit-r1-h01b-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = bootstrap_root(dir.path(), &listener);

    // I3 admin creating a mandate receives only the closed redacted status ack (Biba no-read-down).
    let ack = call(
        &service,
        &listener,
        "mandate-create",
        &cmd(
            "m-second",
            json!({
                "mandate_id": "m-second",
                "subject": "requester",
                "actions": ["settle"],
                "resource": "invoice/r1-b",
                "max_amount_minor": 500,
                "currency": "EUR",
                "beneficiary": "supplier-r1-b"
            }),
        ),
        ADMIN,
    );
    assert_eq!(ack["kind"], "trust-status-ack-v1");
    assert_eq!(ack["content_redacted"], true);
    assert!(ack.get("beneficiary").is_none());

    let intent = cmd(
        "req-h01b",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 250,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "r1-h01b-key"
        }),
    );
    let raw_original = serde_json::to_vec(&intent).unwrap();
    let created = post(
        &service,
        &listener,
        "request",
        &raw_original,
        REQUESTER,
        &["\"r1-h01b-key\""],
    );
    assert_eq!(created.response.status(), StatusCode::OK);
    let action: Value = serde_json::from_slice(created.response.body()).unwrap();
    let action_id = action["id"].as_str().unwrap();

    // Exact original bytes are preserved bit-for-bit on read-original (I1).
    let read_orig = post(
        &service,
        &listener,
        "read-original",
        &serde_json::to_vec(&cmd("read-orig-1", json!({"action_id": action_id}))).unwrap(),
        REQUESTER,
        &[],
    );
    assert_eq!(read_orig.response.status(), StatusCode::OK);
    assert_eq!(read_orig.response.body(), &raw_original);

    // I3 admin cannot read I1 originals (Biba no-read-down -> HTTP 403).
    let admin_read = post(
        &service,
        &listener,
        "read-original",
        &serde_json::to_vec(&cmd("read-orig-admin", json!({"action_id": action_id}))).unwrap(),
        ADMIN,
        &[],
    );
    assert_eq!(admin_read.response.status(), StatusCode::FORBIDDEN);

    // Operator show view keeps explicit provenance count and limits.
    let view = call(&service, &listener, "show", &json!({}), "");
    assert_eq!(view["originals_missing"], 0);
    assert_eq!(view["simulation"], true);
    assert!(!view["limits"].as_array().unwrap().is_empty());

    service.close().unwrap();
}

/// P1-07-Reddit-R1: contract compatibility, unknown-field refusal, recipient
/// mismatch denial, and delegated mandate non-widening invariant.
#[test]
fn reddit_r1_p1_07_contract_recipient_and_delegation_narrowing() {
    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("reddit-r1-p107-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = bootstrap_root(dir.path(), &listener);
    let before = journal(dir.path());

    // 1. Unknown contract field refuses HTTP 400 without mutating state.
    let unknown_field = cmd(
        "bad-contract",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 100,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "r1-p107-unknown",
            "unrecognized_extension": true
        }),
    );
    let refused = post(
        &service,
        &listener,
        "request",
        &serde_json::to_vec(&unknown_field).unwrap(),
        REQUESTER,
        &[],
    );
    assert_eq!(refused.response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(journal(dir.path()), before);

    // 2. Wrong recipient/beneficiary is denied cleanly with business_mutated=false.
    let wrong_recipient = cmd(
        "wrong-beneficiary",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 100,
            "currency": "EUR",
            "beneficiary": "other-supplier",
            "idempotency_key": "r1-p107-wrong"
        }),
    );
    let denied = call(&service, &listener, "request", &wrong_recipient, REQUESTER);
    assert_eq!(denied["state"], "denied");
    assert_eq!(denied["business_mutated"], false);

    // 3. Delegated child mandate widening parent max_amount_minor (1500 > 1000) is denied.
    let wider_child = cmd(
        "m-child-wide",
        json!({
            "mandate_id": "m-child-wide",
            "parent_mandate_id": "m-parent",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/r1",
            "max_amount_minor": 1500,
            "currency": "EUR",
            "beneficiary": "supplier-r1"
        }),
    );
    let child_denied = call(&service, &listener, "mandate-create", &wider_child, ADMIN);
    assert_eq!(child_denied["state"], "denied");
    assert_eq!(child_denied["business_mutated"], false);

    // 4. Narrower child mandate (500 <= 1000) is admitted.
    let narrow_child = cmd(
        "m-child-ok",
        json!({
            "mandate_id": "m-child-ok",
            "parent_mandate_id": "m-parent",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/r1",
            "max_amount_minor": 500,
            "currency": "EUR",
            "beneficiary": "supplier-r1"
        }),
    );
    let child_ok = call(&service, &listener, "mandate-create", &narrow_child, ADMIN);
    assert_eq!(child_ok["state"], "admitted");

    service.close().unwrap();
}

/// H05-Reddit-R1: version-decision-effect binding — stale expected_revision,
/// event_conflict on altered payload, and policy renewal invalidating old mandates.
#[test]
fn reddit_r1_h05_version_decision_effect_binding() {
    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("reddit-r1-h05-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = bootstrap_root(dir.path(), &listener);

    let intent = cmd(
        "req-h05",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 300,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "r1-h05-key"
        }),
    );
    let action = call(&service, &listener, "request", &intent, REQUESTER);
    assert_eq!(action["state"], "pending_approval");
    let before = journal(dir.path());

    // Same event_id with altered amount -> HTTP 409 event_conflict, zero mutation.
    let mut altered_event = intent.clone();
    altered_event["amount_minor"] = 301.into();
    let conflict = post(
        &service,
        &listener,
        "request",
        &serde_json::to_vec(&altered_event).unwrap(),
        REQUESTER,
        &[],
    );
    assert_eq!(conflict.response.status(), StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(conflict.response.body()).unwrap()["failure"]["code"],
        "event_conflict"
    );
    assert_eq!(journal(dir.path()), before);

    // Stale expected_revision (0 instead of 1) on config-apply -> HTTP 409, zero mutation.
    let stale_cfg = post(
        &service,
        &listener,
        "config-apply",
        &serde_json::to_vec(&config_payload("cfg-stale", 0)).unwrap(),
        ADMIN,
        &[],
    );
    assert_eq!(stale_cfg.response.status(), StatusCode::CONFLICT);
    assert_eq!(journal(dir.path()), before);

    // Renew policy revision 1 -> 2; subsequent request under rev-1 mandate is denied.
    call(
        &service,
        &listener,
        "config-apply",
        &config_payload("cfg-renew", 1),
        ADMIN,
    );
    let view = call(&service, &listener, "show", &json!({}), "");
    assert_eq!(view["revision"], 2);
    let mut post_renew = intent.clone();
    post_renew["event_id"] = "req-h05-after-renew".into();
    post_renew["idempotency_key"] = "r1-h05-key-2".into();
    let denied = call(&service, &listener, "request", &post_renew, REQUESTER);
    assert_eq!(denied["state"], "denied");
    assert!(call(&service, &listener, "show", &json!({}), "")["ledger"]
        .as_array()
        .unwrap()
        .is_empty());

    service.close().unwrap();
}

/// H06/D01: strict authority separation (requester/approver/effect) and
/// independent Root isolation for identical business keys.
#[test]
fn reddit_r1_h06_d01_authority_separation_and_root_isolation() {
    let area = swarm_engine::fixture_area();
    let root_a = tempfile::Builder::new()
        .prefix("reddit-r1-h06-a-")
        .tempdir_in(&area)
        .unwrap();
    let root_b = tempfile::Builder::new()
        .prefix("reddit-r1-h06-b-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let svc_a = bootstrap_root(root_a.path(), &listener);
    let svc_b = bootstrap_root(root_b.path(), &listener);

    let intent_a = cmd(
        "req-h06",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 400,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "shared-key-r1"
        }),
    );
    let action_a = call(&svc_a, &listener, "request", &intent_a, REQUESTER);
    let id_a = action_a["id"].as_str().unwrap();

    // Requester cannot self-approve.
    let self_approve = call(
        &svc_a,
        &listener,
        "approve",
        &cmd(
            "self-approve",
            json!({
                "action_id": id_a,
                "mandate_id": "m-parent",
                "content_digest": action_a["content_digest"],
                "resource": "invoice/r1",
                "amount_minor": 400,
                "currency": "EUR",
                "beneficiary": "supplier-r1"
            }),
        ),
        REQUESTER,
    );
    assert_eq!(self_approve["state"], "denied");

    // Separate approver succeeds, but neither requester nor approver can commit.
    let approved = call(
        &svc_a,
        &listener,
        "approve",
        &cmd(
            "approve-ok",
            json!({
                "action_id": id_a,
                "mandate_id": "m-parent",
                "content_digest": action_a["content_digest"],
                "resource": "invoice/r1",
                "amount_minor": 400,
                "currency": "EUR",
                "beneficiary": "supplier-r1"
            }),
        ),
        APPROVER,
    );
    assert_eq!(approved["state"], "approved");
    for (ev, tok) in [("commit-req", REQUESTER), ("commit-app", APPROVER)] {
        let denied = call(
            &svc_a,
            &listener,
            "commit",
            &cmd(ev, json!({"action_id": id_a})),
            tok,
        );
        assert_eq!(denied["state"], "denied");
    }
    assert!(call(&svc_a, &listener, "show", &json!({}), "")["ledger"]
        .as_array()
        .unwrap()
        .is_empty());

    // Independent Root B accepts the same idempotency_key with a different amount without affecting Root A.
    let snap_a = journal(root_a.path());
    let mut intent_b = intent_a;
    intent_b["amount_minor"] = 750.into();
    let action_b = call(&svc_b, &listener, "request", &intent_b, REQUESTER);
    assert_eq!(action_b["state"], "pending_approval");
    assert_ne!(action_b["id"], action_a["id"]);
    assert_eq!(journal(root_a.path()), snap_a);

    svc_a.close().unwrap();
    svc_b.close().unwrap();
}

/// P0-02-reprise/H04: uncertain commit outcome (`unknown`), idempotent retries,
/// close+reopen durable reconciliation, and loopback TCP drop recovery.
#[test]
fn reddit_r1_p0_02_h04_unknown_outcome_reopen_and_reconciliation() {
    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("reddit-r1-p002-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = bootstrap_root(dir.path(), &listener);

    let intent = cmd(
        "req-p002",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 600,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "r1-p002-key"
        }),
    );
    let action = call(&service, &listener, "request", &intent, REQUESTER);
    let action_id = action["id"].as_str().unwrap().to_string();
    let digest = action["content_digest"].as_str().unwrap().to_string();
    assert_eq!(
        call(
            &service,
            &listener,
            "approve",
            &cmd(
                "approve-p002",
                json!({
                    "action_id": action_id,
                    "mandate_id": "m-parent",
                    "content_digest": digest,
                    "resource": "invoice/r1",
                    "amount_minor": 600,
                    "currency": "EUR",
                    "beneficiary": "supplier-r1"
                }),
            ),
            APPROVER,
        )["state"],
        "approved"
    );

    // Lost response -> unknown; exact and fresh-event retries keep 1 ledger entry.
    let commit_cmd = cmd(
        "commit-p002",
        json!({"action_id": action_id, "lose_response": true}),
    );
    assert_eq!(
        call(&service, &listener, "commit", &commit_cmd, ADMIN)["state"],
        "unknown"
    );
    let snap = journal(dir.path());
    assert_eq!(
        call(&service, &listener, "commit", &commit_cmd, ADMIN)["state"],
        "unknown"
    );
    assert_eq!(journal(dir.path()), snap);
    assert_eq!(
        call(
            &service,
            &listener,
            "commit",
            &cmd(
                "commit-p002-retry",
                json!({"action_id": action_id, "lose_response": true})
            ),
            ADMIN,
        )["state"],
        "unknown"
    );

    // Close and reopen Root, then reconcile durably.
    service.close().unwrap();
    let reopened = NativeHttpService::open(
        dir.path(),
        LocalWebAuthority::from_listener(&listener, SESSION).unwrap(),
    )
    .unwrap();
    assert_eq!(
        call(
            &reopened,
            &listener,
            "reconcile",
            &cmd("reconcile-p002", json!({"action_id": action_id})),
            ADMIN,
        )["state"],
        "reconciled"
    );
    let view = call(&reopened, &listener, "show", &json!({}), "");
    assert_eq!(view["ledger"].as_array().unwrap().len(), 1);
    assert_eq!(
        view["effect_receipts"]["r1-p002-key"]["result"]["state"],
        "reconciled"
    );
    reopened.close().unwrap();

    // Loopback HTTP/1 connector drop after remote commit -> OutcomeUnknown -> GET reconcile.
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_addr = peer.local_addr().unwrap();
    peer.set_nonblocking(true).unwrap();
    let committed_once = Arc::new(Mutex::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let peer_flag = Arc::clone(&committed_once);
    let peer_stop = Arc::clone(&stop);
    let peer_digest = digest.clone();
    let thread = std::thread::spawn(move || {
        while !peer_stop.load(Ordering::Relaxed) {
            match peer.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if text.starts_with("POST /effects ") {
                        *peer_flag.lock().unwrap() = true;
                        // Drop socket without response after durable commit.
                    } else if text.starts_with("GET /receipts/r1-p002-key ")
                        && *peer_flag.lock().unwrap()
                    {
                        let body = serde_json::to_vec(&json!({
                            "idempotency_key": "r1-p002-key",
                            "receipt_id": "rcpt-p002",
                            "action_digest": peer_digest,
                            "replayed": true
                        }))
                        .unwrap();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&body);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let client = LoopbackEffectClient::new(peer_addr, Duration::from_secs(2)).unwrap();
    let drop_res = client
        .commit("r1-p002-key", &digest, br#"{"amount_minor":600}"#)
        .unwrap();
    assert!(matches!(
        drop_res,
        RemoteEffectOutcome::OutcomeUnknown { .. }
    ));
    let rec_res = client.reconcile("r1-p002-key", &digest).unwrap();
    assert_eq!(
        rec_res,
        RemoteEffectOutcome::Committed {
            receipt_id: "rcpt-p002".into(),
            action_digest: digest,
            replayed: true,
        }
    );
    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(peer_addr);
    thread.join().unwrap();
}

/// COUVERTURE-Reddit-R1: authoritative transaction audit keeps explicit
/// simulation/checkpoint/immutability/acceptance limits false rather than
/// inflating unproven coverage.
#[test]
fn reddit_r1_couverture_authoritative_audit_and_explicit_limits() {
    let area = swarm_engine::fixture_area();
    let dir = tempfile::Builder::new()
        .prefix("reddit-r1-cov-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = bootstrap_root(dir.path(), &listener);

    let intent = cmd(
        "req-cov",
        json!({
            "mandate_id": "m-parent",
            "resource": "invoice/r1",
            "amount_minor": 150,
            "currency": "EUR",
            "beneficiary": "supplier-r1",
            "idempotency_key": "r1-cov-key"
        }),
    );
    let action = call(&service, &listener, "request", &intent, REQUESTER);
    let action_id = action["id"].as_str().unwrap();
    call(
        &service,
        &listener,
        "approve",
        &cmd(
            "approve-cov",
            json!({
                "action_id": action_id,
                "mandate_id": "m-parent",
                "content_digest": action["content_digest"],
                "resource": "invoice/r1",
                "amount_minor": 150,
                "currency": "EUR",
                "beneficiary": "supplier-r1"
            }),
        ),
        APPROVER,
    );
    assert_eq!(
        call(
            &service,
            &listener,
            "commit",
            &cmd("commit-cov", json!({"action_id": action_id})),
            ADMIN
        )["state"],
        "committed"
    );

    let audit = call(
        &service,
        &listener,
        "audit-transaction",
        &json!({"action_id": action_id}),
        ADMIN,
    );
    assert_eq!(audit["kind"], "trust-transaction-audit-v1");
    assert_eq!(audit["chain_verified"], true);
    assert_eq!(audit["transaction_verified"], true);
    assert_eq!(audit["complete"], true);
    assert!(audit["missing_evidence"].as_array().unwrap().is_empty());
    // Explicit honest limits must remain visible and false/simulation.
    assert_eq!(audit["simulation"], true);
    assert_eq!(audit["external_checkpoint_verified"], false);
    assert_eq!(audit["physical_immutability_verified"], false);
    assert_eq!(audit["independent_acceptance"], false);

    service.close().unwrap();
}
