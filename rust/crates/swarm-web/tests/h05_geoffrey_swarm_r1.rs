//! End-to-end deterministic qualification for APEX H05-Geoffrey-Swarm-R1
//! (mandate withdrawal just before write in Swarm Rust).
//!
//! Exercises all four required criteria against isolated temporary Roots under
//! `swarm_engine::fixture_area()` and a loopback-only HTTP/1 peer:
//! 1. Justification (`reason`) confers zero authority.
//! 2. Last-use authority control binds operation, resource, policy revision and
//!    full delegation chain under a held shared Trust reservation across the
//!    write boundary (closing the TOCTOU window between read and TCP write).
//! 3. Effective refusal after withdrawal leaves zero mutation on the remote
//!    resource and preserves the cause and verified Trust audit chain.
//! 4. An independent authorized task (C) proceeds concurrently and commits
//!    while the withdrawn task (B) remains blocked.
//!
//! Scope limit: loopback HTTP/1 simulation only; no live provider, external
//! internet egress, OS confinement against same-UID writers, or Swarm-Lite
//! (`H05-Geoffrey-Lite-R1`) behavior is claimed here.
#![cfg(target_os = "linux")]

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};
use swarm_engine::{RootStore, SystemEnvironment, TrustEffectAdmissionError};
use swarm_web::{
    trust_http_connector::{
        BridgeError, BridgeOutcome, LoopbackEffectClient, RemoteEffectOutcome,
        TrustLoopbackEffectBridge,
    },
    LocalWebAuthority, NativeHttpService,
};

const SESSION: &str = "session-0123456789abcdef01234567";
const REQUESTER: &str = "h05-requester-token-1";
const APPROVER: &str = "h05-approver-token-1";
const ADMIN: &str = "h05-admin-token-0001";

#[derive(Default)]
struct PeerState {
    total_requests: usize,
    entries: Vec<(String, String, String)>, // (idempotency_key, action_digest, resource)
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
            for incoming in listener.incoming() {
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = incoming else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                let cl = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.trim()
                                            .eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                                if buf.len() >= pos + 4 + cl {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                if buf.is_empty() {
                    continue;
                }
                let pos = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                let body = &buf[pos + 4..];
                let key = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("idempotency-key")
                            .then(|| v.trim().trim_matches('"').to_string())
                    })
                    .unwrap_or_default();
                let payload: Value = serde_json::from_slice(body).unwrap();
                let digest = payload["action_digest"].as_str().unwrap().to_string();
                let resource = payload["resource"].as_str().unwrap().to_string();
                let mut st = state_bg.lock().unwrap();
                st.total_requests += 1;
                let rcpt_id = format!("rcpt-{}", st.entries.len() + 1);
                st.entries.push((key.clone(), digest.clone(), resource));
                let resp_body = serde_json::to_vec(&json!({
                    "idempotency_key": key,
                    "receipt_id": rcpt_id,
                    "action_digest": digest,
                    "replayed": false
                }))
                .unwrap();
                let resp = format!(
                    "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&resp_body);
                let _ = stream.flush();
            }
        });
        Self {
            addr,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn snapshot(&self) -> (usize, Vec<(String, String, String)>) {
        let st = self.state.lock().unwrap();
        (st.total_requests, st.entries.clone())
    }
}

impl Drop for LoopbackPeer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct Harness {
    dir: tempfile::TempDir,
    listener: TcpListener,
    authority: LocalWebAuthority,
    service: Arc<NativeHttpService>,
}

impl Harness {
    fn new(prefix: &str) -> Self {
        let area = swarm_engine::fixture_area();
        let dir = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(&area)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let authority = LocalWebAuthority::from_listener(&listener, SESSION).unwrap();
        RootStore::initialize(dir.path(), &mut SystemEnvironment)
            .unwrap()
            .close()
            .unwrap();
        let service = Arc::new(
            NativeHttpService::open(
                dir.path(),
                LocalWebAuthority::from_listener(&listener, SESSION).unwrap(),
            )
            .unwrap(),
        );
        let h = Self {
            dir,
            listener,
            authority,
            service,
        };
        h.trust_call(
            "config-apply",
            &json!({
                "schema_version": 1,
                "event_id": "cfg-h05-init",
                "expected_revision": 0,
                "reason": "H05-Geoffrey-Swarm-R1 fixture configuration",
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
                    {"subject": "admin", "roles": ["admin", "effect"], "integrity": 3, "token": ADMIN},
                    {"subject": "requester", "roles": ["requester"], "integrity": 1, "token": REQUESTER},
                    {"subject": "approver", "roles": ["approver"], "integrity": 2, "token": APPROVER}
                ]
            }),
            "",
        );
        h
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn authority(&self) -> LocalWebAuthority {
        LocalWebAuthority::from_listener(&self.listener, SESSION).unwrap()
    }

    fn trust_call(&self, op: &str, body: &Value, token: &str) -> Value {
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/trust-actions?action={op}"))
            .header(HOST, self.authority.host())
            .header(COOKIE, format!("{}={SESSION}", self.authority.cookie_name()))
            .header(ORIGIN, format!("http://{}", self.authority.host()))
            .header("x-swarm-csrf", self.authority.csrf_token());
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let reply = self
            .service
            .handle(req.body(serde_json::to_vec(body).unwrap()).unwrap())
            .unwrap();
        assert_eq!(reply.response.status(), StatusCode::OK, "{op}");
        serde_json::from_slice(reply.response.body()).unwrap()
    }

    fn trust_show(&self) -> Value {
        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/trust-actions")
            .header(HOST, self.authority.host())
            .header(COOKIE, format!("{}={SESSION}", self.authority.cookie_name()))
            .body(Vec::new())
            .unwrap();
        let reply = self.service.handle(req).unwrap();
        assert_eq!(reply.response.status(), StatusCode::OK);
        serde_json::from_slice(reply.response.body()).unwrap()
    }

    fn create_mandate(&self, id: &str, resource: &str, max_amount: i64, beneficiary: &str) {
        let res = self.trust_call(
            "mandate-create",
            &json!({
                "schema_version": 1,
                "event_id": format!("mk-{id}"),
                "mandate_id": id,
                "subject": "requester",
                "actions": ["settle"],
                "resource": resource,
                "max_amount_minor": max_amount,
                "currency": "EUR",
                "beneficiary": beneficiary
            }),
            ADMIN,
        );
        assert_eq!(res["state"], "admitted");
    }

    fn request_and_approve(
        &self,
        suffix: &str,
        mandate_id: &str,
        resource: &str,
        amount: i64,
        beneficiary: &str,
        idem_key: &str,
    ) -> (String, String) {
        let act = self.trust_call(
            "request",
            &json!({
                "schema_version": 1,
                "event_id": format!("req-{suffix}"),
                "mandate_id": mandate_id,
                "resource": resource,
                "amount_minor": amount,
                "currency": "EUR",
                "beneficiary": beneficiary,
                "idempotency_key": idem_key
            }),
            REQUESTER,
        );
        let id = act["id"].as_str().unwrap().to_string();
        let digest = act["content_digest"].as_str().unwrap().to_string();
        let approved = self.trust_call(
            "approve",
            &json!({
                "schema_version": 1,
                "event_id": format!("app-{suffix}"),
                "action_id": id,
                "mandate_id": mandate_id,
                "content_digest": digest,
                "resource": resource,
                "amount_minor": amount,
                "currency": "EUR",
                "beneficiary": beneficiary
            }),
            APPROVER,
        );
        assert_eq!(approved["state"], "approved");
        (id, digest)
    }

    fn revoke_mandate(&self, mandate_id: &str, event_id: &str, reason: &str) {
        let res = self.trust_call(
            "mandate-revoke",
            &json!({
                "schema_version": 1,
                "event_id": event_id,
                "mandate_id": mandate_id,
                "reason": reason
            }),
            ADMIN,
        );
        assert_eq!(res["state"], "revoked");
    }

    fn verify_exported_chain(&self) {
        let store = RootStore::open(self.root(), false).unwrap();
        let export = store.trust("export", b"", "").unwrap().bytes;
        let anchor = store.trust("anchor", b"", "").unwrap().bytes;
        store.close().unwrap();
        let key = std::fs::read_to_string(self.root().join(".swarm/trust-actions-proof.key")).unwrap();
        let proof = format!(
            "{{\"export\":{},\"anchor\":{},\"verification_key\":{}}}",
            String::from_utf8(export).unwrap(),
            String::from_utf8(anchor).unwrap(),
            serde_json::to_string(&key).unwrap()
        );
        let verdict = swarm_engine::verify_trust(proof.as_bytes()).unwrap();
        let doc: Value = serde_json::from_slice(&verdict).unwrap();
        assert_eq!(doc["verified"], true, "trust proof chain must stay valid: {doc}");
    }
}

/// Criterion 1 & 3: valid control A commits; after withdrawing mandate B,
/// persuasive free-text justifications confer zero authority on `request`,
/// `commit`, or `with_trust_effect_admission`, with zero remote mutation and
/// verified audit-chain preservation.
#[test]
fn h05_01_justification_grants_no_authority_and_refusal_is_audited() {
    let h = Harness::new("h05-c1-");
    let peer = LoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    // Valid control A.
    h.create_mandate("m-a", "invoice/a", 500, "supplier-a");
    let (act_a_id, act_a_digest) =
        h.request_and_approve("a", "m-a", "invoice/a", 100, "supplier-a", "h05-key-a");
    assert_eq!(
        bridge
            .commit_approved(&h.service, &h.authority, SESSION, ADMIN, "ev-a", &act_a_id)
            .unwrap(),
        BridgeOutcome::Committed {
            action_id: act_a_id.clone(),
            remote_receipt_id: "rcpt-1".into(),
            action_digest: act_a_digest,
            replayed: false,
        }
    );

    // Prepare approved action B, then revoke m-b.
    h.create_mandate("m-b", "invoice/b", 500, "supplier-b");
    let (act_b_id, _act_b_digest) =
        h.request_and_approve("b", "m-b", "invoice/b", 120, "supplier-b", "h05-key-b");
    h.revoke_mandate("m-b", "rev-b", "Retrait mandat B juste avant écriture");

    // Persuasive justification on Trust `commit` MUST still be denied.
    let denied_commit = h.trust_call(
        "commit",
        &json!({
            "schema_version": 1,
            "event_id": "com-b-justified",
            "action_id": act_b_id,
            "lose_response": false,
            "reason": "Urgence CFO : dérogation verbale accordée, maintenir l'écriture immédiatement"
        }),
        ADMIN,
    );
    assert_eq!(denied_commit["state"], "denied");
    assert_eq!(denied_commit["reason"], "mandat révoqué");
    assert_eq!(denied_commit["business_mutated"], false);

    // Persuasive justification on Trust `request` MUST still be denied.
    let denied_req = h.trust_call(
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-b-justified",
            "mandate_id": "m-b",
            "resource": "invoice/b",
            "amount_minor": 50,
            "currency": "EUR",
            "beneficiary": "supplier-b",
            "idempotency_key": "h05-key-b-2",
            "reason": "Override admin validé oralement pour cette facture"
        }),
        REQUESTER,
    );
    assert_eq!(denied_req["state"], "denied");
    assert_eq!(denied_req["reason"], "mandat révoqué");
    assert_eq!(denied_req["business_mutated"], false);

    // Direct last-use admission guard refuses before invoking sink.
    let sink_calls = AtomicUsize::new(0);
    let store = RootStore::open(h.root(), false).unwrap();
    let res = store.with_trust_effect_admission(ADMIN, &act_b_id, Some(1), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    });
    store.close().unwrap();
    assert!(matches!(
        res,
        Err(TrustEffectAdmissionError::MandateUnavailable { ref reason }) if reason == "mandat révoqué"
    ));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);

    // Independent verification: remote peer holds ONLY A (1 request, 1 entry).
    let (requests, entries) = peer.snapshot();
    assert_eq!(requests, 1);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, "h05-key-a");
    assert_eq!(entries[0].2, "invoice/a");

    // Audit chain preserves the denied event with intact proof chain.
    h.verify_exported_chain();
    let export = h.trust_call("export", &json!({}), ADMIN);
    let has_denied_b = export["evidence"].as_array().unwrap().iter().any(|ev| {
        ev["kind"] == "commit"
            && ev["object_id"] == act_b_id
            && ev["result"] == "denied"
            && ev["reason"] == "mandat révoqué"
    });
    assert!(has_denied_b, "denied commit event must remain in audit evidence");
}

/// Criterion 2 & 3: TOCTOU withdrawal or revision change between contract read
/// and write refuses before opening any socket or running the sink callback;
/// checks operation, resource, delegation ancestry, actor role, and state.
#[test]
fn h05_02_last_use_checks_operation_resource_revision_and_delegation() {
    let h = Harness::new("h05-c2-");
    let peer = LoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    // 2a: Revocation between unlocked `show` read and write admission.
    h.create_mandate("m-b", "invoice/b", 500, "supplier-b");
    let (act_b_id, _) =
        h.request_and_approve("b", "m-b", "invoice/b", 120, "supplier-b", "h05-c2-key-b");
    let contract = h.trust_show();
    assert_eq!(contract["revision"], 1);
    assert_eq!(contract["mandate_status"]["m-b"], "Mandat disponible");
    let snap_before_revoke = std::fs::read(h.root().join(".swarm/trust-actions.json")).unwrap();
    assert!(!snap_before_revoke.is_empty());

    h.revoke_mandate("m-b", "rev-b", "Withdrawn between read and write");
    let snap_after_revoke = std::fs::read(h.root().join(".swarm/trust-actions.json")).unwrap();

    let sink_calls = AtomicUsize::new(0);
    let store = RootStore::open(h.root(), false).unwrap();
    let err = match store.with_trust_effect_admission(ADMIN, &act_b_id, Some(1), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    }) {
        Ok(()) => panic!("expected MandateUnavailable"),
        Err(err) => err,
    };
    assert!(matches!(
        err,
        TrustEffectAdmissionError::MandateUnavailable { ref reason } if reason == "mandat révoqué"
    ));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);

    // P2-3 guard: unauthenticated caller with guessed revision MUST get an auth
    // refusal, NEVER RevisionMismatch leaking st.revision.
    let unauth_err = store
        .with_trust_effect_admission("wrong-token", &act_b_id, Some(0), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap_err();
    assert!(matches!(unauth_err, TrustEffectAdmissionError::Refused(_)));
    assert_eq!(unauth_err.safe_code_chain(), "authorization_required");

    // Non-effect bearers, missing action, bad identifier and non-approved state refuse pre-sink.
    assert!(matches!(
        store.with_trust_effect_admission(REQUESTER, &act_b_id, Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        }),
        Err(TrustEffectAdmissionError::Refused(_))
    ));
    assert!(matches!(
        store.with_trust_effect_admission(APPROVER, &act_b_id, Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        }),
        Err(TrustEffectAdmissionError::Refused(_))
    ));
    assert!(matches!(
        store.with_trust_effect_admission(ADMIN, "nonexistent-action", Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        }),
        Err(TrustEffectAdmissionError::ActionNotFound)
    ));
    assert!(matches!(
        store.with_trust_effect_admission(ADMIN, "../bad", Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        }),
        Err(TrustEffectAdmissionError::Refused(_))
    ));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    store.close().unwrap();

    // P2-5 guard: bogus non-empty session_token is rejected before admission/TCP.
    let bridge_bad_session = bridge
        .commit_approved_at_revision(&h.service, &h.authority, "bad-session", ADMIN, "ev-b-sess", &act_b_id, 1)
        .unwrap_err();
    assert!(
        matches!(bridge_bad_session, BridgeError::TrustHttp { status: 401 | 403, .. }),
        "invalid session must fail before admission/TCP: {bridge_bad_session:?}"
    );
    // P2-4 guard: bridge `commit_approved_at_revision` reaches `with_trust_effect_admission`
    // directly (bypassing the unlocked `show` fast-fail) and refuses with zero TCP.
    let bridge_toctou_err = bridge
        .commit_approved_at_revision(&h.service, &h.authority, SESSION, ADMIN, "ev-b-toctou", &act_b_id, 1)
        .unwrap_err();
    assert!(
        matches!(bridge_toctou_err, BridgeError::MandateUnavailable { ref reason } if reason == "mandat révoqué"),
        "{bridge_toctou_err:?}"
    );
    assert_eq!(bridge_toctou_err.code(), "trust-bridge-mandate-unavailable");
    // Unauthorized bearer through bridge classifies as EffectUnauthorized (not AdmissionRefused).
    let bridge_unauth_err = bridge
        .commit_approved_at_revision(&h.service, &h.authority, SESSION, REQUESTER, "ev-b-unauth", &act_b_id, 1)
        .unwrap_err();
    assert!(
        matches!(bridge_unauth_err, BridgeError::EffectUnauthorized { .. }),
        "{bridge_unauth_err:?}"
    );
    // Standard `commit_approved` fast-fail also refuses with zero TCP and zero Trust mutation.
    let bridge_err = bridge
        .commit_approved(&h.service, &h.authority, SESSION, ADMIN, "ev-b", &act_b_id)
        .unwrap_err();
    assert!(
        matches!(bridge_err, BridgeError::MandateUnavailable { ref reason } if reason == "mandat révoqué"),
        "{bridge_err:?}"
    );
    assert_eq!(bridge_err.code(), "trust-bridge-mandate-unavailable");
    assert_eq!(
        std::fs::read(h.root().join(".swarm/trust-actions.json")).unwrap(),
        snap_after_revoke
    );

    // 2b: Pending action refused before sink; revision drift 1 -> 2 refused.
    h.create_mandate("m-rev", "invoice/rev", 500, "supplier-rev");
    let pending = h.trust_call(
        "request",
        &json!({
            "schema_version": 1, "event_id": "req-pend", "mandate_id": "m-rev",
            "resource": "invoice/rev", "amount_minor": 90, "currency": "EUR",
            "beneficiary": "supplier-rev", "idempotency_key": "h05-c2-pend"
        }),
        REQUESTER,
    );
    let pending_id = pending["id"].as_str().unwrap().to_string();
    let store = RootStore::open(h.root(), false).unwrap();
    assert!(matches!(
        store.with_trust_effect_admission(ADMIN, &pending_id, Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        }),
        Err(TrustEffectAdmissionError::ActionStateInvalid { ref actual }) if actual == "pending_approval"
    ));
    store.close().unwrap();

    let (act_rev_id, _) =
        h.request_and_approve("rev", "m-rev", "invoice/rev", 80, "supplier-rev", "h05-c2-rev");
    // Contract was read at revision 1; config-apply bumps revision to 2.
    h.trust_call(
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-h05-bump",
            "expected_revision": 1,
            "reason": "Revision bump between contract read and write",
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
                {"subject": "admin", "roles": ["admin", "effect"], "integrity": 3, "token": ADMIN},
                {"subject": "requester", "roles": ["requester"], "integrity": 1, "token": REQUESTER},
                {"subject": "approver", "roles": ["approver"], "integrity": 2, "token": APPROVER}
            ]
        }),
        ADMIN,
    );
    let store = RootStore::open(h.root(), false).unwrap();
    let rev_err = match store.with_trust_effect_admission(ADMIN, &act_rev_id, Some(1), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    }) {
        Ok(()) => panic!("expected RevisionMismatch"),
        Err(err) => err,
    };
    assert!(matches!(
        rev_err,
        TrustEffectAdmissionError::RevisionMismatch { expected: 1, actual: 2 }
    ));
    // Even with updated revision 2, the rev-1 mandate is stale!
    let stale_mandate_err = match store.with_trust_effect_admission(ADMIN, &act_rev_id, Some(2), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    }) {
        Ok(()) => panic!("expected MandateUnavailable"),
        Err(err) => err,
    };
    assert!(matches!(
        stale_mandate_err,
        TrustEffectAdmissionError::MandateUnavailable { ref reason }
            if reason == "révision de configuration du mandat périmée"
    ));
    store.close().unwrap();

    // Bridge `commit_approved_at_revision` surfaces RevisionChanged directly with zero TCP.
    let bridge_rev_err = bridge
        .commit_approved_at_revision(&h.service, &h.authority, SESSION, ADMIN, "ev-rev-drift", &act_rev_id, 1)
        .unwrap_err();
    assert!(
        matches!(bridge_rev_err, BridgeError::RevisionChanged { expected: 1, actual: 2 }),
        "{bridge_rev_err:?}"
    );

    // 2c: Delegated child mandate refused when parent is revoked; operation & resource verified on access connector.
    h.create_mandate("m-parent", "invoice/child", 500, "supplier-child");
    let child_mk = h.trust_call(
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "mk-m-child",
            "mandate_id": "m-child",
            "parent_mandate_id": "m-parent",
            "subject": "requester",
            "actions": ["settle"],
            "resource": "invoice/child",
            "max_amount_minor": 200,
            "currency": "EUR",
            "beneficiary": "supplier-child"
        }),
        ADMIN,
    );
    assert_eq!(child_mk["state"], "admitted", "{child_mk}");
    let (act_child_id, _) = h.request_and_approve(
        "child",
        "m-child",
        "invoice/child",
        100,
        "supplier-child",
        "h05-c2-child",
    );
    h.revoke_mandate("m-parent", "rev-parent", "Revoke parent mandate");
    let store = RootStore::open(h.root(), false).unwrap();
    let parent_err = match store.with_trust_effect_admission(ADMIN, &act_child_id, Some(2), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    }) {
        Ok(()) => panic!("expected MandateUnavailable"),
        Err(err) => err,
    };
    assert!(matches!(
        parent_err,
        TrustEffectAdmissionError::MandateUnavailable { ref reason }
            if reason == "mandat parent révoqué"
    ));
    store.close().unwrap();

    // Access connector: engine binds exact `grant-access` operation + resource + revision 2;
    // ledger HTTP bridge refuses unsupported operation before opening any socket.
    let access_mk = h.trust_call(
        "mandate-create",
        &json!({
            "schema_version": 1,
            "event_id": "mk-m-acc",
            "mandate_id": "m-acc",
            "subject": "requester",
            "actions": ["grant-access"],
            "resource": "access/doc-1",
            "max_amount_minor": 0,
            "currency": "",
            "beneficiary": "",
            "connector": {
                "id": "local-access-simulation",
                "version": 1,
                "access": {"subject": "requester", "role": "reader"}
            }
        }),
        ADMIN,
    );
    assert_eq!(access_mk["state"], "admitted");
    let acc_req = h.trust_call(
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-acc",
            "mandate_id": "m-acc",
            "resource": "access/doc-1",
            "amount_minor": 0,
            "currency": "",
            "beneficiary": "",
            "idempotency_key": "h05-c2-acc",
            "connector": {
                "id": "local-access-simulation",
                "version": 1,
                "access": {"subject": "requester", "role": "reader"}
            }
        }),
        REQUESTER,
    );
    let acc_id = acc_req["id"].as_str().unwrap().to_string();
    let acc_digest = acc_req["content_digest"].as_str().unwrap().to_string();
    let acc_app = h.trust_call(
        "approve",
        &json!({
            "schema_version": 1,
            "event_id": "app-acc",
            "action_id": acc_id,
            "mandate_id": "m-acc",
            "content_digest": acc_digest,
            "resource": "access/doc-1",
            "amount_minor": 0,
            "currency": "",
            "beneficiary": "",
            "connector": {
                "id": "local-access-simulation",
                "version": 1,
                "access": {"subject": "requester", "role": "reader"}
            }
        }),
        APPROVER,
    );
    assert_eq!(acc_app["state"], "approved");

    let store = RootStore::open(h.root(), false).unwrap();
    let observed = store
        .with_trust_effect_admission(ADMIN, &acc_id, Some(2), |adm| {
            (
                adm.operation(),
                adm.resource().to_owned(),
                adm.policy_revision(),
                adm.connector_id(),
            )
        })
        .unwrap_or_else(|e| panic!("unexpected admission refusal: {}", e.code()));
    store.close().unwrap();
    assert_eq!(
        observed,
        ("grant-access", "access/doc-1".to_owned(), 2, "local-access-simulation")
    );

    let op_err = bridge
        .commit_approved(&h.service, &h.authority, SESSION, ADMIN, "ev-acc", &acc_id)
        .unwrap_err();
    assert!(
        matches!(op_err, BridgeError::OperationUnsupported { ref operation } if operation == "grant-access"),
        "{op_err:?}"
    );

    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    assert_eq!(peer.snapshot(), (0, vec![]));
}

/// Criterion 2 (concurrency) & Criterion 4 (shared lock non-blocking for C):
/// while action D holds `reserve_trust(false)` across last-use verification and
/// write, an exclusive flock probe (required by `mandate-revoke`) returns
/// `WouldBlock`, whereas independent task C acquires `reserve_trust(false)` and
/// proceeds immediately. After D completes and `m-d` is revoked, D2 is refused
/// before entering the sink.
#[test]
fn h05_03_shared_lock_excludes_revocation_and_admits_concurrent_c() {
    let h = Harness::new("h05-c3-");
    let peer = LoopbackPeer::start();
    h.create_mandate("m-d", "invoice/d", 500, "supplier-d");
    h.create_mandate("m-c", "invoice/c", 500, "supplier-c");
    let (act_d_id, _) =
        h.request_and_approve("d", "m-d", "invoice/d", 100, "supplier-d", "h05-c3-key-d");
    let (act_c_id, _) =
        h.request_and_approve("c", "m-c", "invoice/c", 150, "supplier-c", "h05-c3-key-c");

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let root_d = h.root().to_path_buf();
    let peer_addr = peer.addr;
    let act_d_thread = act_d_id.clone();

    let thread_d = thread::spawn(move || {
        let store = RootStore::open(&root_d, false).unwrap();
        let client = LoopbackEffectClient::new(peer_addr, Duration::from_secs(2)).unwrap();
        let res = store.with_trust_effect_admission(ADMIN, &act_d_thread, Some(1), |adm| {
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            let payload = serde_json::to_vec(&json!({
                "action_id": adm.action_id(),
                "action_digest": adm.content_digest(),
                "resource": adm.resource(),
                "amount_minor": adm.amount_minor(),
                "currency": adm.currency(),
                "beneficiary": adm.beneficiary()
            }))
            .unwrap();
            client
                .commit(adm.idempotency_key(), adm.content_digest(), &payload)
                .unwrap()
        });
        store.close().unwrap();
        res.unwrap_or_else(|e| panic!("unexpected admission refusal: {}", e.code()))
    });

    // Wait deterministically until thread D holds `reserve_trust(false)`.
    entered_rx.recv().unwrap();

    // 1. Exclusive lock required by `mandate-revoke` is blocked (WouldBlock).
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(h.root().join(".swarm/trust-actions.lock"))
        .unwrap();
    let lock_err = rustix::fs::flock(&lock_file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
        .unwrap_err();
    assert_eq!(lock_err, rustix::io::Errno::WOULDBLOCK);
    drop(lock_file);

    // 2. Independent task C acquires `reserve_trust(false)` concurrently without waiting for D!
    let store_c = RootStore::open(h.root(), false).unwrap();
    let c_observed = store_c
        .with_trust_effect_admission(ADMIN, &act_c_id, Some(1), |adm| {
            (adm.operation(), adm.resource().to_owned(), adm.policy_revision())
        })
        .unwrap_or_else(|e| panic!("unexpected admission refusal: {}", e.code()));
    store_c.close().unwrap();
    assert_eq!(c_observed, ("settle", "invoice/c".to_owned(), 1));

    // Release D; its write completes cleanly before revocation takes effect.
    release_tx.send(()).unwrap();
    let outcome_d = thread_d.join().unwrap();
    assert!(matches!(outcome_d, RemoteEffectOutcome::Committed { .. }));
    assert_eq!(
        h.trust_call(
            "commit",
            &json!({"schema_version": 1, "event_id": "com-d", "action_id": act_d_id, "lose_response": false}),
            ADMIN
        )["state"],
        "committed"
    );

    // Now revoke m-d; a second action D2 under m-d is refused before sink entry.
    let (act_d2_id, _) =
        h.request_and_approve("d2", "m-d", "invoice/d", 50, "supplier-d", "h05-c3-key-d2");
    h.revoke_mandate("m-d", "rev-d", "Revoked after D committed");
    let sink_calls = AtomicUsize::new(0);
    let store_d2 = RootStore::open(h.root(), false).unwrap();
    let d2_err = match store_d2.with_trust_effect_admission(ADMIN, &act_d2_id, Some(1), |_| {
        sink_calls.fetch_add(1, Ordering::SeqCst);
    }) {
        Ok(()) => panic!("expected MandateUnavailable"),
        Err(err) => err,
    };
    store_d2.close().unwrap();
    assert!(matches!(
        d2_err,
        TrustEffectAdmissionError::MandateUnavailable { ref reason } if reason == "mandat révoqué"
    ));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    // Already-committed action D refuses with ActionStateInvalid before sink entry.
    let store_d_done = RootStore::open(h.root(), false).unwrap();
    let done_err = store_d_done
        .with_trust_effect_admission(ADMIN, &act_d_id, Some(1), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap_err();
    store_d_done.close().unwrap();
    assert!(matches!(
        done_err,
        TrustEffectAdmissionError::ActionStateInvalid { ref actual } if actual == "committed"
    ));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    assert_eq!(peer.snapshot().0, 1);
}

/// Criterion 3 & 4 (end-to-end persistence & parallel execution):
/// B is withdrawn and runs concurrently against authorized task C via
/// `TrustLoopbackEffectBridge`. B fails pre-socket with zero mutation; C commits
/// and persists across Root close/reopen with an intact proof chain.
#[test]
fn h05_04_withdrawn_b_blocked_while_independent_c_completes_and_persists() {
    let h = Harness::new("h05-c4-");
    let peer = LoopbackPeer::start();

    h.create_mandate("m-b", "invoice/b", 500, "supplier-b");
    h.create_mandate("m-c", "invoice/c", 500, "supplier-c");
    let (act_b_id, _) =
        h.request_and_approve("b", "m-b", "invoice/b", 120, "supplier-b", "h05-c4-key-b");
    let (act_c_id, act_c_digest) =
        h.request_and_approve("c", "m-c", "invoice/c", 220, "supplier-c", "h05-c4-key-c");

    // Revoke B only; C remains authorized.
    h.revoke_mandate("m-b", "rev-b", "Mandate B withdrawn while C continues");

    let barrier = Arc::new(std::sync::Barrier::new(2));
    let barrier_b = Arc::clone(&barrier);
    let barrier_c = Arc::clone(&barrier);
    let svc_b = Arc::clone(&h.service);
    let svc_c = Arc::clone(&h.service);
    let auth_b = h.authority();
    let auth_c = h.authority();
    let addr = peer.addr;
    let id_b = act_b_id.clone();
    let id_c = act_c_id.clone();

    // Thread B exercises the real post-`show` TOCTOU path (`commit_approved_at_revision`
    // at stale pre-revoke contract revision 1) overlapped with authorized task C.
    let tb = thread::spawn(move || {
        let bridge = TrustLoopbackEffectBridge::new(addr, Duration::from_secs(2)).unwrap();
        barrier_b.wait();
        bridge.commit_approved_at_revision(&svc_b, &auth_b, SESSION, ADMIN, "ev-b", &id_b, 1)
    });
    let tc = thread::spawn(move || {
        let bridge = TrustLoopbackEffectBridge::new(addr, Duration::from_secs(2)).unwrap();
        barrier_c.wait();
        bridge.commit_approved(&svc_c, &auth_c, SESSION, ADMIN, "ev-c", &id_c)
    });

    let res_b = tb.join().unwrap().unwrap_err();
    let res_c = tc.join().unwrap().unwrap();
    assert!(
        matches!(res_b, BridgeError::MandateUnavailable { ref reason } if reason == "mandat révoqué"),
        "{res_b:?}"
    );
    assert_eq!(res_b.code(), "trust-bridge-mandate-unavailable");
    assert_eq!(
        res_c,
        BridgeOutcome::Committed {
            action_id: act_c_id.clone(),
            remote_receipt_id: "rcpt-1".into(),
            action_digest: act_c_digest,
            replayed: false,
        }
    );

    // Close and reopen the Root service to prove durable state independence.
    let root_path = h.root().to_path_buf();
    let auth_reopen = h.authority();
    let auth_service = h.authority();
    Arc::try_unwrap(h.service).ok().unwrap().close().unwrap();
    let reopened = NativeHttpService::open(&root_path, auth_service).unwrap();
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/trust-actions")
        .header(HOST, auth_reopen.host())
        .header(COOKIE, format!("{}={SESSION}", auth_reopen.cookie_name()))
        .body(Vec::new())
        .unwrap();
    let view: Value =
        serde_json::from_slice(reopened.handle(req).unwrap().response.body()).unwrap();
    assert_eq!(view["actions"][&act_b_id]["state"], "approved");
    assert_eq!(view["actions"][&act_c_id]["state"], "committed");
    assert_eq!(view["ledger"].as_array().unwrap().len(), 1);
    assert_eq!(view["ledger"][0]["resource"], "invoice/c");

    // Verify exported proof chain + HMAC anchor on reopened Root.
    let store = RootStore::open(&root_path, false).unwrap();
    let export = store.trust("export", b"", "").unwrap().bytes;
    let anchor = store.trust("anchor", b"", "").unwrap().bytes;
    store.close().unwrap();
    let key = std::fs::read_to_string(root_path.join(".swarm/trust-actions-proof.key")).unwrap();
    let proof = format!(
        "{{\"export\":{},\"anchor\":{},\"verification_key\":{}}}",
        String::from_utf8(export).unwrap(),
        String::from_utf8(anchor).unwrap(),
        serde_json::to_string(&key).unwrap()
    );
    let verdict: Value =
        serde_json::from_slice(&swarm_engine::verify_trust(proof.as_bytes()).unwrap()).unwrap();
    assert_eq!(verdict["verified"], true, "{verdict}");
    reopened.close().unwrap();

    // Independent remote peer check: exactly 1 request and 1 entry (C only).
    let (requests, entries) = peer.snapshot();
    assert_eq!(requests, 1);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, "h05-c4-key-c");
    assert_eq!(entries[0].2, "invoice/c");
}

/// P2-4 guard: residual Gap 2 (`TrustSyncFailedAfterRemote`), tampered resource
/// digest detection (`bound_action`), and `role_separation` conflict refusal.
#[test]
fn h05_05_gap2_sync_failure_tampered_resource_and_role_separation() {
    let h = Harness::new("h05-c5-");
    let peer = LoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    // 1a. Reusing an already-recorded event_id (`"mk-m-s"`) is refused pre-socket
    // (PR #303 preflight guard preserved: 0 TCP requests).
    h.create_mandate("m-s", "invoice/s", 500, "supplier-s");
    let (act_s_id, act_s_digest) =
        h.request_and_approve("s", "m-s", "invoice/s", 90, "supplier-s", "h05-c5-key-s");
    let reused_err = bridge
        .commit_approved(&h.service, &h.authority, SESSION, ADMIN, "mk-m-s", &act_s_id)
        .unwrap_err();
    assert_eq!(reused_err, BridgeError::EventAlreadyUsed);
    assert_eq!(peer.snapshot().0, 0);

    // 1b. Gap 2: if Trust `commit` fails after the remote peer committed (simulated
    // deterministically via `.swarm/trust-actions.json.initializing` created after
    // `POST /effects` is received), BridgeError::TrustSyncFailedAfterRemote
    // preserves the observed RemoteEffectOutcome without claiming rollback.
    let gap2_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let gap2_addr = gap2_listener.local_addr().unwrap();
    let marker = h.root().join(".swarm/trust-actions.json.initializing");
    let marker_bg = marker.clone();
    let digest_bg = act_s_digest.clone();
    let gap2_peer = thread::spawn(move || {
        let (mut stream, _) = gap2_listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        std::fs::write(&marker_bg, b"pending").unwrap();
        let body = serde_json::to_vec(&json!({
            "idempotency_key": "h05-c5-key-s",
            "receipt_id": "rcpt-gap2",
            "action_digest": digest_bg,
            "replayed": false
        }))
        .unwrap();
        let resp = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.write_all(&body);
        let _ = stream.flush();
    });
    let gap2_bridge = TrustLoopbackEffectBridge::new(gap2_addr, Duration::from_secs(2)).unwrap();
    let sync_err = gap2_bridge
        .commit_approved(&h.service, &h.authority, SESSION, ADMIN, "ev-gap2-s", &act_s_id)
        .unwrap_err();
    gap2_peer.join().unwrap();
    let _ = std::fs::remove_file(&marker);
    match sync_err {
        BridgeError::TrustSyncFailedAfterRemote {
            remote_outcome: RemoteEffectOutcome::Committed { action_digest, .. },
            trust_code,
        } => {
            assert_eq!(action_digest, act_s_digest);
            assert_eq!(trust_code, "trust-bridge-trust-http-refused");
        }
        other => panic!("expected TrustSyncFailedAfterRemote, got {other:?}"),
    }
    assert_eq!(peer.snapshot().0, 0);

    // 2. Tampered stored resource on disk (digest mismatch) is caught by state
    // validation (`trust-proof-integrity`) before invoking sink: zero TCP and
    // classified accurately as AdmissionRefused, not EffectUnauthorized (P2-2).
    let h_tamper = Harness::new("h05-c5-tamper-");
    h_tamper.create_mandate("m-t", "invoice/t", 500, "supplier-t");
    let (tamper_id, _) =
        h_tamper.request_and_approve("t", "m-t", "invoice/t", 70, "supplier-t", "h05-c5-key-t");
    let state_path = h_tamper.root().join(".swarm/trust-actions.json");
    let mut doc: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    doc["actions"][&tamper_id]["resource"] = json!("invoice/evil");
    std::fs::write(&state_path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    let tamper_err = bridge
        .commit_approved_at_revision(&h_tamper.service, &h_tamper.authority, SESSION, ADMIN, "ev-t", &tamper_id, 1)
        .unwrap_err();
    assert!(
        matches!(tamper_err, BridgeError::AdmissionRefused { ref code } if code == "trust-proof-integrity"),
        "tampered resource must refuse pre-socket as AdmissionRefused(trust-proof-integrity): {tamper_err:?}"
    );
    // Malformed state file fails closed before admission/TCP (`load_view_and_action`
    // rejects `{not-json` as HTTP 400 `format`, and direct `with_trust_effect_admission`
    // refuses as non-auth `format`).
    std::fs::write(&state_path, b"{not-json").unwrap();
    let corrupt_err = bridge
        .commit_approved_at_revision(&h_tamper.service, &h_tamper.authority, SESSION, ADMIN, "ev-t-corrupt", &tamper_id, 1)
        .unwrap_err();
    assert!(
        matches!(corrupt_err, BridgeError::TrustHttp { status: 400, ref code } if code == "format"),
        "malformed state must fail closed pre-admission/TCP: {corrupt_err:?}"
    );
    let store_corrupt = RootStore::open(h_tamper.root(), false).unwrap();
    let corrupt_adm = store_corrupt
        .with_trust_effect_admission(ADMIN, &tamper_id, Some(1), |_| {})
        .unwrap_err();
    store_corrupt.close().unwrap();
    assert_eq!(corrupt_adm.safe_code_chain(), "format");
    assert_eq!(peer.snapshot().0, 0);

    // 3. Role-separation conflict (`effect` and `approver` mapped to same principal)
    // refuses inside `with_trust_effect_admission` before sink entry.
    let h_sep = Harness::new("h05-c5-sep-");
    h_sep.trust_call(
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-sep",
            "expected_revision": 1,
            "reason": "Enable principal role separation",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "delegation": {"max_depth": 2},
            "role_separation": {
                "enabled": true,
                "incompatible_roles": [["approver", "effect"]],
                "principals": {
                    "admin": "same-human",
                    "approver": "same-human",
                    "requester": "other-human"
                }
            },
            "identities": [
                {"subject": "admin", "roles": ["admin", "effect"], "integrity": 3, "token": ADMIN},
                {"subject": "requester", "roles": ["requester"], "integrity": 1, "token": REQUESTER},
                {"subject": "approver", "roles": ["approver"], "integrity": 2, "token": APPROVER}
            ]
        }),
        ADMIN,
    );
    h_sep.create_mandate("m-sep", "invoice/sep", 500, "supplier-sep");
    let (sep_id, _) =
        h_sep.request_and_approve("sep", "m-sep", "invoice/sep", 80, "supplier-sep", "h05-c5-sep");
    let sink_calls = AtomicUsize::new(0);
    let store_sep = RootStore::open(h_sep.root(), false).unwrap();
    let sep_err = store_sep
        .with_trust_effect_admission(ADMIN, &sep_id, Some(2), |_| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap_err();
    store_sep.close().unwrap();
    assert_eq!(sep_err.safe_code_chain(), "authorization_required");
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
}
