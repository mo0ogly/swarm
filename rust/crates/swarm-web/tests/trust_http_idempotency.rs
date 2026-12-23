//! Protected native Trust HTTP regression, with two isolated Roots and only
//! the existing synthetic ledger connector. No remote request is sent.

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use serde_json::{json, Value};
use std::{error::Error, net::TcpListener, path::Path};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_web::{HttpReply, LocalWebAuthority, NativeHttpService};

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
