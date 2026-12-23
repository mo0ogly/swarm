//! Protected native Trust HTTP regression, with two isolated Roots and only
//! the existing synthetic ledger connector. No remote request is sent.

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_web::{HttpReply, LocalWebAuthority, NativeHttpServer, NativeHttpService};

const SESSION: &str = "session-0123456789abcdef01234567";
const REQUESTER: &str = "fixture-requester-token";
const APPROVER: &str = "fixture-approver-token";
const ADMIN: &str = "fixture-admin-token";
const HEADER: &str = "\"http-intent-1\"";

/// Submit exact bytes with independently chosen session, actor and header
/// fields through the native public handler; no listener request is sent.
fn post(
    service: &NativeHttpService,
    listener: &TcpListener,
    op: &str,
    raw: &[u8],
    token: &str,
    headers: &[&str],
    csrf: bool,
) -> HttpReply {
    let authority = LocalWebAuthority::from_listener(listener, SESSION).unwrap();
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/trust-actions?action={op}"))
        .header(HOST, authority.host())
        .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
        .header(ORIGIN, format!("http://{}", authority.host()));
    if csrf {
        request = request.header("x-swarm-csrf", SESSION);
    }
    if !token.is_empty() {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    for header in headers {
        request = request.header("idempotency-key", *header);
    }
    service.handle(request.body(raw.to_vec()).unwrap()).unwrap()
}

/// Submit a protected GET request to `/api/v1/trust-actions` with optional
/// idempotency headers, proving non-POST operations refuse the header too.
fn get_trust(service: &NativeHttpService, listener: &TcpListener, headers: &[&str]) -> HttpReply {
    let authority = LocalWebAuthority::from_listener(listener, SESSION).unwrap();
    let mut request = Request::builder()
        .method("GET")
        .uri("/api/v1/trust-actions")
        .header(HOST, authority.host())
        .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()));
    for header in headers {
        request = request.header("idempotency-key", *header);
    }
    service.handle(request.body(Vec::new()).unwrap()).unwrap()
}

/// Check HTTP success and decode its actual body. State assertions remain
/// with the calling scenario because business denial can also be HTTP 200.
fn success(reply: HttpReply) -> Value {
    assert_eq!(reply.response.status(), StatusCode::OK);
    serde_json::from_slice(reply.response.body()).unwrap()
}

/// Build an ordinary Trust command with its required event envelope.
fn command(event: &str, mut body: Value) -> Value {
    body["schema_version"] = 1.into();
    body["event_id"] = event.into();
    body
}

/// Send a JSON command without an HTTP idempotency header; these are the
/// existing historical operations, including effect and reconciliation.
fn call(
    service: &NativeHttpService,
    listener: &TcpListener,
    op: &str,
    body: &Value,
    token: &str,
) -> Value {
    success(post(
        service,
        listener,
        op,
        &serde_json::to_vec(body).unwrap(),
        token,
        &[],
        true,
    ))
}

/// Read only the fixture's own persisted business journal for exact mutation
/// checks. Errors fail the test and the journal is never patched or printed.
fn journal(root: &Path) -> Vec<u8> {
    std::fs::read(root.join(".swarm/trust-actions.json")).unwrap()
}

/// Build explicit fixture policy inputs for initial bootstrap and renewal.
/// Only the supplied event and expected revision vary; no state is edited here.
fn configuration(event: &str, expected_revision: i64) -> Value {
    command(
        event,
        json!({
            "expected_revision":expected_revision, "reason":"Private synthetic HTTP fixture",
            "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,
                      "evidence_retention_days":365,"require_separation":true},
            "identities":[{"subject":"requester","token":REQUESTER,"integrity":1,"roles":["requester"]},
                {"subject":"approver","token":APPROVER,"integrity":2,"roles":["approver"]},
                {"subject":"admin","token":ADMIN,"integrity":3,"roles":["admin","effect"]}]
        }),
    )
}

/// Initialize a new inert Root and administer fixture identities/mandates via
/// public Trust HTTP operations. The two valid destinations share one key
/// domain in this Root; neither refers to a real supplier.
fn initialize(root: &Path, listener: &TcpListener) -> NativeHttpService {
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
        &configuration("config", 0),
        "",
    );
    for (mandate, resource, beneficiary) in [
        ("m-one", "invoice/one", "supplier-one"),
        ("m-two", "invoice/two", "supplier-two"),
    ] {
        let body = command(
            mandate,
            json!({"mandate_id":mandate,"subject":"requester",
            "actions":["settle"],"resource":resource,"max_amount_minor":1000,
            "currency":"EUR","beneficiary":beneficiary}),
        );
        let reply = call(&service, listener, "mandate-create", &body, ADMIN);
        assert_eq!(reply["state"], "admitted");
    }
    service
}

/// Validate key binding before the original reaches the engine, then prove
/// one durable simulated effect, historical replay and receipt reconciliation.
/// Fixtures live under the configured Admin `runtime_temporary_directory`
/// (`swarm_engine::fixture_area()`); external volume/reserve admission stays
/// centralized in `recipe.py` / `build_entry.py`. Never use a live Root.
#[test]
fn trust_http_idempotency_protected_effect_and_reconciliation() {
    let area = swarm_engine::fixture_area();
    let first = tempfile::Builder::new()
        .prefix("trust-http-one-")
        .tempdir_in(&area)
        .unwrap();
    let second = tempfile::Builder::new()
        .prefix("trust-http-two-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = initialize(first.path(), &listener);
    let separate = initialize(second.path(), &listener);
    let intent = command(
        "request-one",
        json!({"mandate_id":"m-one","resource":"invoice/one",
        "amount_minor":450,"currency":"EUR","beneficiary":"supplier-one","idempotency_key":"http-intent-1"}),
    );
    let original = serde_json::to_vec(&intent).unwrap();
    let initial = success(post(
        &service,
        &listener,
        "request",
        &original,
        REQUESTER,
        &[HEADER],
        true,
    ));
    assert_eq!(initial["state"], "pending_approval");
    let action_id = initial["id"].as_str().unwrap();
    assert_eq!(initial["idempotency_key"], "http-intent-1");
    assert_eq!(initial["beneficiary"], "supplier-one");
    let before = journal(first.path());
    assert_eq!(
        success(post(
            &service,
            &listener,
            "request",
            &original,
            REQUESTER,
            &[HEADER],
            true
        )),
        initial
    );
    assert_eq!(journal(first.path()), before);

    // Same exact control would be accepted. Vary only the transport binding.
    let too_long = format!("\"{}\"", "a".repeat(101));
    for (headers, expected_code) in [
        (vec!["http-intent-1"], "trust-idempotency-header-invalid"),
        (vec!["\"\""], "trust-idempotency-header-invalid"),
        (vec!["\""], "trust-idempotency-header-invalid"),
        (vec![too_long.as_str()], "trust-idempotency-header-invalid"),
        (
            vec!["\"http-intent-2\""],
            "trust-idempotency-header-mismatch",
        ),
        (vec![HEADER, HEADER], "trust-idempotency-header-duplicate"),
        (
            vec!["\"http-intent-1\", \"http-intent-1\""],
            "trust-idempotency-header-invalid",
        ),
        (
            vec!["\"http-intent-1\";p=1"],
            "trust-idempotency-header-invalid",
        ),
    ] {
        let refused = post(
            &service, &listener, "request", &original, REQUESTER, &headers, true,
        );
        assert_eq!(refused.response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            refused.failure.as_ref().expect("typed failure").code(),
            expected_code
        );
        let text = String::from_utf8_lossy(refused.response.body());
        assert!(!text.contains("http-intent-1"));
        assert!(!text.contains("http-intent-2"));
        assert!(!text.contains("p=1"));
        let doc: Value = serde_json::from_slice(refused.response.body()).unwrap();
        assert_eq!(doc["failure"]["code"], expected_code);
        assert_eq!(journal(first.path()), before);
    }
    let duplicate = format!(
        "{},\"idempotency_key\":\"http-intent-1\"}}",
        std::str::from_utf8(&original)
            .unwrap()
            .strip_suffix('}')
            .unwrap()
    );
    let missing_key =
        serde_json::to_vec(&command("missing-key", json!({"mandate_id":"m-one"}))).unwrap();
    for bad_body in [duplicate.as_bytes(), missing_key.as_slice()] {
        let refused = post(
            &service,
            &listener,
            "request",
            bad_body,
            REQUESTER,
            &[HEADER],
            true,
        );
        assert_eq!(refused.response.status(), StatusCode::BAD_REQUEST);
        let failure = refused.failure.as_ref().expect("typed json failure");
        assert_eq!(failure.code(), "web-document-invalid");
        assert!(failure.source().is_some());
        let doc: Value = serde_json::from_slice(refused.response.body()).unwrap();
        assert_eq!(doc["failure"]["code"], "web-document-invalid");
        assert_eq!(journal(first.path()), before);
    }
    assert_eq!(
        post(
            &service,
            &listener,
            "request",
            &original,
            REQUESTER,
            &[HEADER],
            false
        )
        .response
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &service,
            &listener,
            "request",
            &original,
            "unknown-fixture-token",
            &[HEADER],
            true
        )
        .response
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(journal(first.path()), before);
    let get_refused = get_trust(&service, &listener, &[HEADER]);
    assert_eq!(get_refused.response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        get_refused.failure.as_ref().expect("typed failure").code(),
        "trust-idempotency-header-operation"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(get_refused.response.body()).unwrap()["failure"]["code"],
        "trust-idempotency-header-operation"
    );
    assert_eq!(journal(first.path()), before);
    let unauthorized_operation =
        serde_json::to_vec(&command("header-commit", json!({"action_id":action_id}))).unwrap();
    let commit_refused = post(
        &service,
        &listener,
        "commit",
        &unauthorized_operation,
        ADMIN,
        &[HEADER],
        true,
    );
    assert_eq!(commit_refused.response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        commit_refused
            .failure
            .as_ref()
            .expect("typed failure")
            .code(),
        "trust-idempotency-header-operation"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(commit_refused.response.body()).unwrap()["failure"]["code"],
        "trust-idempotency-header-operation"
    );
    assert_eq!(journal(first.path()), before);

    // Historical body-only replay and a fresh event for the same intent both
    // address the same action, even though the latter may record another event.
    assert_eq!(
        call(&service, &listener, "request", &intent, REQUESTER),
        initial
    );
    let mut retry = intent.clone();
    retry["event_id"] = "request-retry".into();
    assert_eq!(
        success(post(
            &service,
            &listener,
            "request",
            &serde_json::to_vec(&retry).unwrap(),
            REQUESTER,
            &[HEADER],
            true
        ))["id"],
        action_id
    );
    let before = journal(first.path());
    let mut changed_revision = intent.clone();
    changed_revision["expected_revision"] = 2.into();
    let mut changed_amount = retry.clone();
    changed_amount["event_id"] = "changed-amount".into();
    changed_amount["amount_minor"] = 451.into();
    let mut changed_target = retry.clone();
    changed_target["event_id"] = "changed-target".into();
    changed_target["mandate_id"] = "m-two".into();
    changed_target["resource"] = "invoice/two".into();
    changed_target["beneficiary"] = "supplier-two".into();
    for (body, code) in [
        (&changed_revision, "event_conflict"),
        (&changed_amount, "idempotency_conflict"),
        (&changed_target, "idempotency_conflict"),
    ] {
        let refused = post(
            &service,
            &listener,
            "request",
            &serde_json::to_vec(body).unwrap(),
            REQUESTER,
            &[HEADER],
            true,
        );
        assert_eq!(refused.response.status(), StatusCode::CONFLICT);
        assert_eq!(
            serde_json::from_slice::<Value>(refused.response.body()).unwrap()["failure"]["code"],
            code
        );
        assert_eq!(journal(first.path()), before);
    }
    let independent = success(post(
        &separate,
        &listener,
        "request",
        &serde_json::to_vec(&changed_target).unwrap(),
        REQUESTER,
        &[HEADER],
        true,
    ));
    assert_eq!(independent["state"], "pending_approval");
    assert_ne!(independent["id"], action_id);
    assert_eq!(journal(first.path()), before);
    let isolated = journal(second.path());

    let action = call(
        &service,
        &listener,
        "read-object",
        &command("read", json!({"action_id":action_id})),
        APPROVER,
    );
    assert_eq!(action["amount_minor"], 450);
    let read = command("read-original", json!({"action_id":action_id}));
    let exact = post(
        &service,
        &listener,
        "read-original",
        &serde_json::to_vec(&read).unwrap(),
        REQUESTER,
        &[],
        true,
    );
    assert_eq!(exact.response.status(), StatusCode::OK);
    assert_eq!(exact.response.body(), &original);
    let before_approval = command("premature-commit", json!({"action_id":action_id}));
    assert_eq!(
        call(&service, &listener, "commit", &before_approval, ADMIN)["state"],
        "denied"
    );
    assert!(call(&service, &listener, "show", &json!({}), "")["ledger"]
        .as_array()
        .unwrap()
        .is_empty());
    let agreement = command(
        "approve",
        json!({"action_id":action_id,"mandate_id":"m-one",
        "content_digest":action["content_digest"],"resource":"invoice/one","amount_minor":450,
        "currency":"EUR","beneficiary":"supplier-one"}),
    );
    assert_eq!(
        call(&service, &listener, "approve", &agreement, APPROVER)["state"],
        "approved"
    );
    let wrong_actor = command("unauthorized-commit", json!({"action_id":action_id}));
    assert_eq!(
        call(&service, &listener, "commit", &wrong_actor, REQUESTER)["state"],
        "denied"
    );
    assert!(call(&service, &listener, "show", &json!({}), "")["ledger"]
        .as_array()
        .unwrap()
        .is_empty());
    let commit = command(
        "commit",
        json!({"action_id":action_id, "lose_response":true}),
    );
    assert_eq!(
        call(&service, &listener, "commit", &commit, ADMIN)["state"],
        "unknown"
    );
    let unknown = journal(first.path());
    assert_eq!(
        call(&service, &listener, "commit", &commit, ADMIN)["state"],
        "unknown"
    );
    assert_eq!(journal(first.path()), unknown);
    let commit_retry = command(
        "commit-retry",
        json!({"action_id":action_id, "lose_response":true}),
    );
    assert_eq!(
        call(&service, &listener, "commit", &commit_retry, ADMIN)["state"],
        "unknown"
    );
    assert_eq!(
        call(&service, &listener, "show", &json!({}), "")["ledger"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let reconcile_with_header = post(
        &service,
        &listener,
        "reconcile",
        &serde_json::to_vec(&command("reconcile-header", json!({"action_id":action_id}))).unwrap(),
        ADMIN,
        &[HEADER],
        true,
    );
    assert_eq!(
        reconcile_with_header.response.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        reconcile_with_header
            .failure
            .as_ref()
            .expect("typed failure")
            .code(),
        "trust-idempotency-header-operation"
    );
    service.close().unwrap();
    let service = NativeHttpService::open(
        first.path(),
        LocalWebAuthority::from_listener(&listener, SESSION).unwrap(),
    )
    .unwrap();
    assert_eq!(
        call(
            &service,
            &listener,
            "reconcile",
            &command("reconcile", json!({"action_id":action_id})),
            ADMIN
        )["state"],
        "reconciled"
    );
    let view = call(&service, &listener, "show", &json!({}), "");
    let ledger = view["ledger"].as_array().unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0]["action_id"], action_id);
    assert_eq!(ledger[0]["resource"], "invoice/one");
    assert_eq!(ledger[0]["beneficiary"], "supplier-one");
    assert_eq!(ledger[0]["idempotency_key"], "http-intent-1");
    assert_eq!(ledger[0]["simulation"], true);
    let receipt = &view["effect_receipts"]["http-intent-1"];
    assert_eq!(receipt["action_id"], action_id);
    assert_eq!(receipt["content_digest"], action["content_digest"]);
    assert_eq!(receipt["result"]["state"], "reconciled");
    assert_eq!(receipt["intent"]["connector_id"], "local-ledger-simulation");
    assert_eq!(receipt["intent"]["resource"], "invoice/one");
    // Renew the actual policy revision. A fresh request using the old mandate
    // is denied even with the correctly bound header; the existing effect and
    // historical receipt remain the same.
    call(
        &service,
        &listener,
        "config-apply",
        &configuration("renew-policy", 1),
        ADMIN,
    );
    let after_renewal = call(&service, &listener, "show", &json!({}), "");
    assert_eq!(after_renewal["revision"], 2);
    let mut stale = intent.clone();
    stale["event_id"] = "request-after-renewal".into();
    assert_eq!(
        success(post(
            &service,
            &listener,
            "request",
            &serde_json::to_vec(&stale).unwrap(),
            REQUESTER,
            &[HEADER],
            true
        ))["state"],
        "denied"
    );
    let final_view = call(&service, &listener, "show", &json!({}), "");
    assert_eq!(final_view["ledger"], view["ledger"]);
    assert_eq!(final_view["effect_receipts"], view["effect_receipts"]);
    assert_eq!(journal(second.path()), isolated);
    service.close().unwrap();
    separate.close().unwrap();
}

/// Exchange one raw HTTP/1.1 request over loopback TCP with Connection: close.
fn exchange_http1(address: std::net::SocketAddr, request: String) -> (String, Value) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("HTTP/1 response framing");
    let status = head.lines().next().unwrap_or("").to_string();
    let doc: Value = serde_json::from_str(body).expect("JSON HTTP/1 body");
    (status, doc)
}

/// Exercise real HTTP/1 TCP wire framing through `NativeHttpServer`: OWS
/// trimming around a valid quoted `Idempotency-Key`, exact wire replay,
/// duplicate wire header refusal, and GET-with-header refusal without mutation.
#[test]
fn trust_http_idempotency_real_http1_wire_framing() {
    let area = swarm_engine::fixture_area();
    let root = tempfile::Builder::new()
        .prefix("trust-http-wire-")
        .tempdir_in(&area)
        .unwrap();
    let bootstrap_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bootstrap = initialize(root.path(), &bootstrap_listener);
    bootstrap.close().unwrap();
    drop(bootstrap_listener);

    let server = NativeHttpServer::bind(root.path(), None).unwrap();
    let address = server.local_addr().unwrap();
    let session_file = std::fs::read_dir(root.path().join(".swarm"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("web-session-")
        })
        .expect("native web session file");
    let key = std::fs::read_to_string(session_file).unwrap();
    let namespace = format!(
        "swarm_session_{:.12}",
        format!("{:x}", Sha256::digest(address.to_string().as_bytes()))
    );
    let cookie = format!("{namespace}={key}");
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = std::thread::spawn(move || {
        server.serve_until(
            async {
                let _ = rx.await;
            },
            &mut |_: &swarm_web::NativeJobOutcome| Ok(()),
        )
    });

    let intent = command(
        "wire-request-1",
        json!({"mandate_id":"m-one","resource":"invoice/one",
        "amount_minor":325,"currency":"EUR","beneficiary":"supplier-one","idempotency_key":"wire-key-1"}),
    );
    let body = serde_json::to_string(&intent).unwrap();

    // HTTP/1 OWS around the quoted identifier is trimmed by hyper before header admission.
    let valid_wire = format!(
        "POST /api/v1/trust-actions?action=request HTTP/1.1\r\n\
         Host: {address}\r\n\
         Cookie: {cookie}\r\n\
         Origin: http://{address}\r\n\
         X-Swarm-CSRF: {key}\r\n\
         Authorization: Bearer {REQUESTER}\r\n\
         Idempotency-Key:   \"wire-key-1\"  \r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let (status, initial) = exchange_http1(address, valid_wire.clone());
    assert!(status.starts_with("HTTP/1.1 200"), "{status}: {initial}");
    assert_eq!(initial["state"], "pending_approval");
    assert_eq!(initial["idempotency_key"], "wire-key-1");
    let before = journal(root.path());

    let (replay_status, replayed) = exchange_http1(address, valid_wire);
    assert!(replay_status.starts_with("HTTP/1.1 200"), "{replay_status}");
    assert_eq!(replayed, initial);
    assert_eq!(journal(root.path()), before);

    // Two distinct Idempotency-Key wire header lines must refuse HTTP 400 without leaking key.
    let dup_wire = format!(
        "POST /api/v1/trust-actions?action=request HTTP/1.1\r\n\
         Host: {address}\r\n\
         Cookie: {cookie}\r\n\
         Origin: http://{address}\r\n\
         X-Swarm-CSRF: {key}\r\n\
         Authorization: Bearer {REQUESTER}\r\n\
         Idempotency-Key: \"wire-key-1\"\r\n\
         Idempotency-Key: \"wire-key-1\"\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let (dup_status, dup_doc) = exchange_http1(address, dup_wire);
    assert!(dup_status.starts_with("HTTP/1.1 400"), "{dup_status}");
    assert_eq!(
        dup_doc["failure"]["code"],
        "trust-idempotency-header-duplicate"
    );
    assert!(!dup_doc.to_string().contains("wire-key-1"));
    assert_eq!(journal(root.path()), before);

    // GET /api/v1/trust-actions with Idempotency-Key on the wire must refuse HTTP 400.
    let get_wire = format!(
        "GET /api/v1/trust-actions HTTP/1.1\r\n\
         Host: {address}\r\n\
         Cookie: {cookie}\r\n\
         Idempotency-Key: \"wire-key-1\"\r\n\
         Connection: close\r\n\r\n"
    );
    let (get_status, get_doc) = exchange_http1(address, get_wire);
    assert!(get_status.starts_with("HTTP/1.1 400"), "{get_status}");
    assert_eq!(
        get_doc["failure"]["code"],
        "trust-idempotency-header-operation"
    );
    assert!(!get_doc.to_string().contains("wire-key-1"));
    assert_eq!(journal(root.path()), before);

    tx.send(()).unwrap();
    let report = handle.join().unwrap().unwrap();
    assert_eq!(report.connection_failures, 0);
}

/// Persisted operator policy `http_idempotency.conflict_status` (`409` default
/// vs `422` IETF HTTPAPI -09 opt-in): preview without mutation, invalid value
/// rejection, persistence across Root close/reopen, keyed 422 vs headerless
/// 409 separation, and return to `409`.
#[test]
fn trust_http_idempotency_persisted_conflict_status_policy_and_reopen() {
    let area = swarm_engine::fixture_area();
    let root = tempfile::Builder::new()
        .prefix("trust-http-policy-")
        .tempdir_in(&area)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = initialize(root.path(), &listener);

    // 1. Default (omitted policy): `show` omits `http_idempotency` and keyed conflict stays 409.
    let initial_view = success(get_trust(&service, &listener, &[]));
    assert!(initial_view.get("http_idempotency").is_none());

    let intent_rev1 = command(
        "policy-req-1",
        json!({"mandate_id":"m-one","resource":"invoice/one",
        "amount_minor":200,"currency":"EUR","beneficiary":"supplier-one","idempotency_key":"pol-key-1"}),
    );
    assert_eq!(
        success(post(
            &service,
            &listener,
            "request",
            &serde_json::to_vec(&intent_rev1).unwrap(),
            REQUESTER,
            &["\"pol-key-1\""],
            true,
        ))["state"],
        "pending_approval"
    );
    let mut discordant_rev1 = intent_rev1.clone();
    discordant_rev1["event_id"] = "policy-req-1-diff".into();
    discordant_rev1["amount_minor"] = 201.into();
    let snap = journal(root.path());
    let conflict_default = post(
        &service,
        &listener,
        "request",
        &serde_json::to_vec(&discordant_rev1).unwrap(),
        REQUESTER,
        &["\"pol-key-1\""],
        true,
    );
    assert_eq!(conflict_default.response.status(), StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(conflict_default.response.body()).unwrap()["failure"]
            ["code"],
        "idempotency_conflict"
    );
    assert_eq!(journal(root.path()), snap);

    // 2. Invalid conflict_status values (418, 200, null, unknown field) refuse 400 without mutation.
    for (ev, bad_block) in [
        ("cfg-bad-418", json!({"conflict_status": 418})),
        ("cfg-bad-200", json!({"conflict_status": 200})),
        ("cfg-bad-null", Value::Null),
        (
            "cfg-bad-extra",
            json!({"conflict_status": 422, "extra": true}),
        ),
    ] {
        let mut cfg = configuration(ev, 1);
        cfg["http_idempotency"] = bad_block;
        for op in ["config-preview", "config-apply"] {
            let refused = post(
                &service,
                &listener,
                op,
                &serde_json::to_vec(&cfg).unwrap(),
                ADMIN,
                &[],
                true,
            );
            assert_eq!(refused.response.status(), StatusCode::BAD_REQUEST);
            assert_eq!(journal(root.path()), snap);
        }
    }

    // 3. `config-preview` with 422 validates without mutating state (conflicts stay 409).
    let mut cfg_422 = configuration("cfg-opt-422", 1);
    cfg_422["http_idempotency"] = json!({"conflict_status": 422});
    let preview = call(&service, &listener, "config-preview", &cfg_422, ADMIN);
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["proposed_revision"], 2);
    assert_eq!(preview["http_idempotency"]["conflict_status"], 422);
    assert_eq!(journal(root.path()), snap);
    assert_eq!(
        post(
            &service,
            &listener,
            "request",
            &serde_json::to_vec(&discordant_rev1).unwrap(),
            REQUESTER,
            &["\"pol-key-1\""],
            true,
        )
        .response
        .status(),
        StatusCode::CONFLICT
    );

    // 4. `config-apply` persists 422; verify persistence across close + reopen.
    let applied = call(&service, &listener, "config-apply", &cfg_422, ADMIN);
    assert_eq!(applied["revision"], 2);
    assert_eq!(applied["http_idempotency"]["conflict_status"], 422);
    service.close().unwrap();

    let reopened = NativeHttpService::open(
        root.path(),
        LocalWebAuthority::from_listener(&listener, SESSION).unwrap(),
    )
    .unwrap();
    let view = success(get_trust(&reopened, &listener, &[]));
    assert_eq!(view["revision"], 2);
    assert_eq!(view["http_idempotency"]["conflict_status"], 422);

    // Renew mandate under revision 2.
    let m2 = command(
        "m-rev2",
        json!({"mandate_id":"m-rev2","subject":"requester",
        "actions":["settle"],"resource":"invoice/one","max_amount_minor":1000,
        "currency":"EUR","beneficiary":"supplier-one"}),
    );
    assert_eq!(
        call(&reopened, &listener, "mandate-create", &m2, ADMIN)["state"],
        "admitted"
    );

    let intent_rev2 = command(
        "policy-req-2",
        json!({"mandate_id":"m-rev2","resource":"invoice/one",
        "amount_minor":350,"currency":"EUR","beneficiary":"supplier-one","idempotency_key":"pol-key-2"}),
    );
    let orig_rev2 = serde_json::to_vec(&intent_rev2).unwrap();
    let created = success(post(
        &reopened,
        &listener,
        "request",
        &orig_rev2,
        REQUESTER,
        &["\"pol-key-2\""],
        true,
    ));
    assert_eq!(created["state"], "pending_approval");
    let snap2 = journal(root.path());

    // Exact keyed replay stays HTTP 200 without mutation.
    assert_eq!(
        success(post(
            &reopened,
            &listener,
            "request",
            &orig_rev2,
            REQUESTER,
            &["\"pol-key-2\""],
            true,
        )),
        created
    );
    assert_eq!(journal(root.path()), snap2);

    // Discordant keyed request -> HTTP 422 Unprocessable Entity + `idempotency_conflict`, zero mutation.
    let mut discordant_rev2 = intent_rev2.clone();
    discordant_rev2["event_id"] = "policy-req-2-diff".into();
    discordant_rev2["amount_minor"] = 351.into();
    let keyed_422 = post(
        &reopened,
        &listener,
        "request",
        &serde_json::to_vec(&discordant_rev2).unwrap(),
        REQUESTER,
        &["\"pol-key-2\""],
        true,
    );
    assert_eq!(
        keyed_422.response.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        serde_json::from_slice::<Value>(keyed_422.response.body()).unwrap()["failure"]["code"],
        "idempotency_conflict"
    );
    assert_eq!(journal(root.path()), snap2);

    // Discordant HEADERLESS request stays HTTP 409 Conflict (legacy JSON compatibility preserved).
    let headerless_409 = post(
        &reopened,
        &listener,
        "request",
        &serde_json::to_vec(&discordant_rev2).unwrap(),
        REQUESTER,
        &[],
        true,
    );
    assert_eq!(headerless_409.response.status(), StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(headerless_409.response.body()).unwrap()["failure"]["code"],
        "idempotency_conflict"
    );
    assert_eq!(journal(root.path()), snap2);

    // 5. Switch back to 409 -> discordant keyed request returns HTTP 409 again.
    let mut cfg_409 = configuration("cfg-back-409", 2);
    cfg_409["http_idempotency"] = json!({"conflict_status": 409});
    assert_eq!(
        call(&reopened, &listener, "config-apply", &cfg_409, ADMIN)["http_idempotency"]
            ["conflict_status"],
        409
    );
    let m3 = command(
        "m-rev3",
        json!({"mandate_id":"m-rev3","subject":"requester",
        "actions":["settle"],"resource":"invoice/one","max_amount_minor":1000,
        "currency":"EUR","beneficiary":"supplier-one"}),
    );
    assert_eq!(
        call(&reopened, &listener, "mandate-create", &m3, ADMIN)["state"],
        "admitted"
    );
    let mut discordant_rev3 = discordant_rev2;
    discordant_rev3["mandate_id"] = "m-rev3".into();
    discordant_rev3["event_id"] = "policy-req-3-diff".into();
    let back_409 = post(
        &reopened,
        &listener,
        "request",
        &serde_json::to_vec(&discordant_rev3).unwrap(),
        REQUESTER,
        &["\"pol-key-2\""],
        true,
    );
    assert_eq!(back_409.response.status(), StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(back_409.response.body()).unwrap()["failure"]["code"],
        "idempotency_conflict"
    );

    // 6. Verify embedded Admin UI assets expose the persisted policy selector & FR/EN labels.
    let authority = LocalWebAuthority::from_listener(&listener, SESSION).unwrap();
    for (uri, needle) in [
        ("/trust-actions.html", "trust-http-idempotency-status"),
        ("/trust-native.js", "http_idempotency"),
        ("/trust-workbench.js", "trust-http-idempotency-setting"),
        (
            "/i18n-en.js",
            "422 Unprocessable Entity (IETF HTTPAPI -09 opt-in)",
        ),
    ] {
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .header(HOST, authority.host())
            .header(COOKIE, format!("{}={SESSION}", authority.cookie_name()))
            .body(Vec::new())
            .unwrap();
        let reply = reopened.handle(req).unwrap();
        assert_eq!(reply.response.status(), StatusCode::OK, "{uri}");
        let body = String::from_utf8_lossy(reply.response.body());
        assert!(body.contains(needle), "{uri} missing {needle}");
    }

    reopened.close().unwrap();
}
