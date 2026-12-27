//! End-to-end deterministic qualification for APEX H05-Geoffrey-Swarm-R2
//! (Gap 2 post-TCP sync hardening, strict post-unlock revocation race, and
//! read-only post-sync recovery without duplicate `POST /effects`).
//!
//! Covers:
//! - H05-R2-01: real concurrent `mandate-revoke` winning the Gap 2 window
//!   strictly after `reserve_trust(false)` release and before `POST ?action=commit`,
//!   surfacing `TrustSyncFailedAfterRemote { trust_code: "trust-bridge-trust-denied" }`,
//!   auditing the denial with intact proof chain, and proving read-only recovery
//!   reports `PostRemoteMandateRevoked` without bypassing the revocation or
//!   issuing a second `POST /effects`.
//! - H05-R2-02: transient Gap 2 sync failure (`.initializing`) recovering cleanly
//!   across `NativeHttpService` reopen via read-only `GET /receipts/{key}` +
//!   local `commit` with zero duplicate `POST /effects` and exactly one ledger entry.
//! - H05-R2-03: non-fabrication on `404` / `409` / `503` (active mandate stays
//!   `StillUnknown { trust_mutated: false }`; revoked mandate reports
//!   `PostRemoteMandateRevoked` retaining the observed remote outcome).
//! - H05-R2-04: pre-socket enforcement of session auth, effect Biba I2 role,
//!   unused `event_id`, `approved` state, `grant-access` refusal, role separation,
//!   and proof integrity (`0` TCP requests on every negative case).
//!
//! Scope limit: isolated loopback HTTP/1 simulation only; no live provider,
//! external internet egress, OS confinement against same-UID writers, or
//! Swarm-Lite (`H05-Geoffrey-Lite-R1`) behavior is claimed here.
#![cfg(target_os = "linux")]

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_web::{
    trust_http_connector::{
        BridgeError, BridgeOutcome, RemoteEffectOutcome, TrustLoopbackEffectBridge,
    },
    LocalWebAuthority, NativeHttpService,
};

const SESSION: &str = "session-0123456789abcdef01234567";
const REQUESTER: &str = "h05-requester-token-1";
const APPROVER: &str = "h05-approver-token-1";
const ADMIN: &str = "h05-admin-token-0001";

#[derive(Clone)]
enum GetOverride {
    Normal,
    Status(u16),
}

struct PeerState {
    post_count: usize,
    get_count: usize,
    receipts: BTreeMap<String, (String, String)>, // key -> (receipt_id, action_digest)
    get_override: GetOverride,
    next_post_receipt_id: Option<String>,
    on_post: Option<Box<dyn FnOnce() + Send>>,
}

impl Default for PeerState {
    fn default() -> Self {
        Self {
            post_count: 0,
            get_count: 0,
            receipts: BTreeMap::new(),
            get_override: GetOverride::Normal,
            next_post_receipt_id: None,
            on_post: None,
        }
    }
}

struct RecoveryLoopbackPeer {
    addr: SocketAddr,
    state: Arc<Mutex<PeerState>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl RecoveryLoopbackPeer {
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
                let first_line = head.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("");

                if method == "POST" && target == "/effects" {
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
                    let (rcpt_id, hook) = {
                        let mut st = state_bg.lock().unwrap();
                        st.post_count += 1;
                        let rcpt_id = st
                            .next_post_receipt_id
                            .take()
                            .unwrap_or_else(|| format!("rcpt-{}", st.receipts.len() + 1));
                        st.receipts
                            .entry(key.clone())
                            .or_insert_with(|| (rcpt_id.clone(), digest.clone()));
                        let stored = st.receipts[&key].0.clone();
                        (stored, st.on_post.take())
                    };
                    if let Some(hook) = hook {
                        hook();
                    }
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
                } else if method == "GET" && target.starts_with("/receipts/") {
                    let key = target.trim_start_matches("/receipts/");
                    let (override_mode, stored) = {
                        let mut st = state_bg.lock().unwrap();
                        st.get_count += 1;
                        (st.get_override.clone(), st.receipts.get(key).cloned())
                    };
                    let (status_line, resp_body) = match override_mode {
                        GetOverride::Status(404) => ("404 Not Found", b"{}".to_vec()),
                        GetOverride::Status(409) => ("409 Conflict", b"{}".to_vec()),
                        GetOverride::Status(503) => ("503 Service Unavailable", b"{}".to_vec()),
                        GetOverride::Status(_) => ("500 Internal Server Error", b"{}".to_vec()),
                        GetOverride::Normal => match stored {
                            Some((rcpt_id, digest)) => (
                                "200 OK",
                                serde_json::to_vec(&json!({
                                    "idempotency_key": key,
                                    "receipt_id": rcpt_id,
                                    "action_digest": digest,
                                    "replayed": true
                                }))
                                .unwrap(),
                            ),
                            None => ("404 Not Found", b"{}".to_vec()),
                        },
                    };
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&resp_body);
                    let _ = stream.flush();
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

    fn set_get_override(&self, mode: GetOverride) {
        self.state.lock().unwrap().get_override = mode;
    }

    fn set_next_post(&self, receipt_id: &str, hook: impl FnOnce() + Send + 'static) {
        let mut st = self.state.lock().unwrap();
        st.next_post_receipt_id = Some(receipt_id.to_owned());
        st.on_post = Some(Box::new(hook));
    }
}

impl Drop for RecoveryLoopbackPeer {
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
                "event_id": "cfg-h05-r2-init",
                "expected_revision": 0,
                "reason": "H05-Geoffrey-Swarm-R2 fixture configuration",
                "policy": {
                    "mandate_ttl_seconds": 3600,
                    "unknown_reconcile_seconds": 0,
                    "evidence_retention_days": 365,
                    "require_separation": true
                },
                "delegation": { "max_depth": 2 },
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

    fn reopen_service(&self) -> NativeHttpService {
        NativeHttpService::open(
            self.root(),
            LocalWebAuthority::from_listener(&self.listener, SESSION).unwrap(),
        )
        .unwrap()
    }

    fn trust_call(&self, op: &str, body: &Value, token: &str) -> Value {
        Self::trust_call_on(&self.service, &self.authority, op, body, token)
    }

    fn trust_call_on(
        service: &NativeHttpService,
        authority: &LocalWebAuthority,
        op: &str,
        body: &Value,
        token: &str,
    ) -> Value {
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
        let reply = service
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

    fn verify_exported_chain(&self) {
        let store = RootStore::open(self.root(), false).unwrap();
        let export = store.trust("export", b"", "").unwrap().bytes;
        let anchor = store.trust("anchor", b"", "").unwrap().bytes;
        store.close().unwrap();
        let key = std::fs::read_to_string(self.root().join(".swarm/trust-actions-proof.key"))
            .unwrap();
        let proof = format!(
            "{{\"export\":{},\"anchor\":{},\"verification_key\":{}}}",
            String::from_utf8(export).unwrap(),
            String::from_utf8(anchor).unwrap(),
            serde_json::to_string(&key).unwrap()
        );
        let verdict: Value =
            serde_json::from_slice(&swarm_engine::verify_trust(proof.as_bytes()).unwrap()).unwrap();
        assert_eq!(verdict["verified"], true, "{verdict}");
    }
}

/// H05-R2-01: real concurrent `mandate-revoke` queued on `LOCK_EX` during
/// `POST /effects` wins Gap 2 strictly after `reserve_trust(false)` release and
/// before `POST ?action=commit`, producing `trust-bridge-trust-denied`, an
/// audited denial with intact chain, and read-only `PostRemoteMandateRevoked`
/// observation on recovery without a second `POST /effects` or Trust mutation.
#[test]
fn h05_r2_01_post_unlock_revocation_race_surfaces_trust_denied_and_recovers_read_only() {
    let h = Harness::new("h05-r2-01-");
    let peer = RecoveryLoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    h.create_mandate("m-gap2", "invoice/gap2-rev", 500, "supplier-gap2");
    let (action_id, digest) = h.request_and_approve(
        "gap2-rev",
        "m-gap2",
        "invoice/gap2-rev",
        120,
        "supplier-gap2",
        "h05-r2-key-rev",
    );

    let svc_rev = Arc::clone(&h.service);
    let auth_rev = h.authority();
    let rev_completed = Arc::new(AtomicBool::new(false));
    let rev_completed_bg = Arc::clone(&rev_completed);
    let (rev_done_tx, rev_done_rx) = mpsc::channel();
    peer.set_next_post("rcpt-post-unlock", move || {
        let (queued_tx, queued_rx) = mpsc::channel();
        let rev_flag = Arc::clone(&rev_completed_bg);
        thread::spawn(move || {
            queued_tx.send(()).unwrap();
            let res = Harness::trust_call_on(
                &svc_rev,
                &auth_rev,
                "mandate-revoke",
                &json!({
                    "schema_version": 1,
                    "event_id": "rev-m-gap2",
                    "mandate_id": "m-gap2",
                    "reason": "strict post-unlock revocation race"
                }),
                ADMIN,
            );
            rev_flag.store(true, Ordering::SeqCst);
            rev_done_tx.send(res).unwrap();
        });
        queued_rx.recv().unwrap();
        // Give the revocation thread time to park on flock(LOCK_EX) before
        // the peer sends HTTP 201 and commit_approved releases LOCK_SH.
        thread::sleep(Duration::from_millis(80));
        assert!(
            !rev_completed_bg.load(Ordering::SeqCst),
            "mandate-revoke must remain blocked on LOCK_EX while LOCK_SH is held"
        );
    });

    let err = bridge
        .commit_approved(
            &h.service,
            &h.authority,
            SESSION,
            ADMIN,
            "ev-commit-gap2",
            &action_id,
        )
        .unwrap_err();
    let rev_res = rev_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(rev_res["state"], "revoked");
    match err {
        BridgeError::TrustSyncFailedAfterRemote {
            remote_outcome:
                RemoteEffectOutcome::Committed {
                    receipt_id,
                    action_digest,
                    replayed,
                },
            trust_code,
        } => {
            assert_eq!(receipt_id, "rcpt-post-unlock");
            assert_eq!(action_digest, digest);
            assert!(!replayed);
            assert_eq!(trust_code, "trust-bridge-trust-denied");
        }
        other => panic!("expected TrustSyncFailedAfterRemote(trust-bridge-trust-denied), got {other:?}"),
    }
    assert_eq!(peer.counts(), (1, 0));

    // Verify Trust state & proof chain: mandate revoked, action remains approved,
    // zero local ledger entries, commit denial recorded in audit evidence.
    let show = h.trust_show();
    assert_eq!(show["actions"][&action_id]["state"], "approved");
    assert_eq!(show["ledger"].as_array().unwrap().len(), 0);
    assert!(
        !show["mandates"]["m-gap2"]["revoked_at"]
            .as_str()
            .unwrap_or("")
            .is_empty(),
        "mandate must carry non-empty revoked_at: {}",
        show["mandates"]["m-gap2"]
    );
    let store_ev = RootStore::open(h.root(), false).unwrap();
    let export_doc: Value =
        serde_json::from_slice(&store_ev.trust("export", b"", "").unwrap().bytes).unwrap();
    store_ev.close().unwrap();
    let evidence = export_doc["evidence"].as_array().unwrap();
    assert!(evidence.iter().any(|e| e["kind"] == "mandate-revoke" && e["object_id"] == "m-gap2"));
    assert!(evidence.iter().any(|e| {
        e["kind"] == "commit" && e["object_id"] == action_id && e["result"] == "denied"
    }));
    h.verify_exported_chain();

    // Read-only post-Gap-2 recovery across a reopened service MUST NOT emit a
    // second POST /effects and MUST NOT bypass the revoked mandate, while
    // independently confirming the remote peer committed `rcpt-post-unlock`.
    let reopened = h.reopen_service();
    let rec_err = bridge
        .recover_approved_after_sync_failure(
            &reopened,
            &h.authority(),
            SESSION,
            ADMIN,
            "ev-rec-gap2-rev",
            &action_id,
        )
        .unwrap_err();
    assert_eq!(rec_err.code(), "trust-bridge-post-remote-mandate-revoked");
    match rec_err {
        BridgeError::PostRemoteMandateRevoked {
            remote_outcome:
                RemoteEffectOutcome::Committed {
                    receipt_id,
                    action_digest,
                    replayed,
                },
            reason,
        } => {
            assert_eq!(receipt_id, "rcpt-post-unlock");
            assert_eq!(action_digest, digest);
            assert!(replayed);
            assert!(!reason.is_empty());
        }
        other => panic!("expected PostRemoteMandateRevoked(Committed), got {other:?}"),
    }
    assert_eq!(peer.counts(), (1, 1), "recovery must issue 0 POST and 1 GET");

    // Trust remains strictly unmutated after read-only divergence observation.
    let show_after = h.trust_show();
    assert_eq!(show_after["actions"][&action_id]["state"], "approved");
    assert_eq!(show_after["ledger"].as_array().unwrap().len(), 0);
    h.verify_exported_chain();
}

/// H05-R2-02: transient Gap 2 sync failure (`.initializing` marker) recovers
/// cleanly after reopen via read-only `GET /receipts/{key}` + local `commit`,
/// with zero duplicate `POST /effects`, one single ledger entry, intact proof
/// chain, and pre-socket refusal on any subsequent recovery attempt.
#[test]
fn h05_r2_02_transient_gap2_sync_failure_recovers_without_duplicate_post() {
    let h = Harness::new("h05-r2-02-");
    let peer = RecoveryLoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    h.create_mandate("m-tr", "invoice/transient", 500, "supplier-tr");
    let (action_id, digest) = h.request_and_approve(
        "tr",
        "m-tr",
        "invoice/transient",
        150,
        "supplier-tr",
        "h05-r2-key-tr",
    );

    let marker = h.root().join(".swarm/trust-actions.json.initializing");
    let marker_bg = marker.clone();
    peer.set_next_post("rcpt-transient", move || {
        std::fs::write(&marker_bg, b"pending").unwrap();
    });

    let err = bridge
        .commit_approved(
            &h.service,
            &h.authority,
            SESSION,
            ADMIN,
            "ev-commit-tr",
            &action_id,
        )
        .unwrap_err();
    std::fs::remove_file(&marker).unwrap();
    match err {
        BridgeError::TrustSyncFailedAfterRemote {
            remote_outcome: RemoteEffectOutcome::Committed { receipt_id, .. },
            trust_code,
        } => {
            assert_eq!(receipt_id, "rcpt-transient");
            assert_eq!(trust_code, "trust-bridge-trust-http-refused");
        }
        other => panic!("expected TrustSyncFailedAfterRemote(http-refused), got {other:?}"),
    }
    assert_eq!(peer.counts(), (1, 0));
    assert_eq!(h.trust_show()["actions"][&action_id]["state"], "approved");

    // Simulate process restart and recover without re-issuing POST /effects.
    let reopened = h.reopen_service();
    let outcome = bridge
        .recover_approved_after_sync_failure(
            &reopened,
            &h.authority(),
            SESSION,
            ADMIN,
            "ev-recover-tr",
            &action_id,
        )
        .unwrap();
    assert_eq!(
        outcome,
        BridgeOutcome::Committed {
            action_id: action_id.clone(),
            remote_receipt_id: "rcpt-transient".to_owned(),
            action_digest: digest.clone(),
            replayed: true,
        }
    );
    assert_eq!(peer.counts(), (1, 1), "must not emit a second POST /effects");

    let show = h.trust_show();
    assert_eq!(show["actions"][&action_id]["state"], "committed");
    assert_eq!(show["ledger"].as_array().unwrap().len(), 1);
    assert_eq!(show["ledger"][0]["idempotency_key"], "h05-r2-key-tr");
    h.verify_exported_chain();

    // Second recovery attempt on already-committed action fails pre-socket (0 new GET).
    let second = bridge
        .recover_approved_after_sync_failure(
            &reopened,
            &h.authority(),
            SESSION,
            ADMIN,
            "ev-recover-tr-2",
            &action_id,
        )
        .unwrap_err();
    assert_eq!(second, BridgeError::ActionStateInvalid { expected: "approved" });
    assert_eq!(peer.counts(), (1, 1));
}

/// H05-R2-03: recovery NEVER fabricates `committed` or mutates Trust when
/// `GET /receipts/{key}` returns `404` (`remote-receipt-absent`), `409`
/// (`remote-in-flight-409`), or `503` (`remote-reconcile-status-unexpected`),
/// and preserves `PostRemoteMandateRevoked { remote_outcome: OutcomeUnknown }`
/// when the mandate was revoked and the peer returned `404`.
#[test]
fn h05_r2_03_recovery_never_fabricates_commit_on_absent_or_uncertain_peer() {
    let h = Harness::new("h05-r2-03-");
    let peer = RecoveryLoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    h.create_mandate("m-unc", "invoice/unc", 500, "supplier-unc");
    let (action_id, _) = h.request_and_approve(
        "unc",
        "m-unc",
        "invoice/unc",
        80,
        "supplier-unc",
        "h05-r2-key-unc",
    );

    // 404 (receipt absent) -> StillUnknown, trust_mutated: false
    peer.set_get_override(GetOverride::Status(404));
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "ev-unc-404",
                &action_id
            )
            .unwrap(),
        BridgeOutcome::StillUnknown {
            action_id: action_id.clone(),
            reason: "remote-receipt-absent",
            trust_mutated: false,
        }
    );

    // 409 (in-flight) -> StillUnknown, trust_mutated: false
    peer.set_get_override(GetOverride::Status(409));
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "ev-unc-409",
                &action_id
            )
            .unwrap(),
        BridgeOutcome::StillUnknown {
            action_id: action_id.clone(),
            reason: "remote-in-flight-409",
            trust_mutated: false,
        }
    );

    // 503 (server error) -> StillUnknown, trust_mutated: false
    peer.set_get_override(GetOverride::Status(503));
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "ev-unc-503",
                &action_id
            )
            .unwrap(),
        BridgeOutcome::StillUnknown {
            action_id: action_id.clone(),
            reason: "remote-reconcile-status-unexpected",
            trust_mutated: false,
        }
    );
    assert_eq!(h.trust_show()["actions"][&action_id]["state"], "approved");
    assert_eq!(h.trust_show()["ledger"].as_array().unwrap().len(), 0);
    assert_eq!(peer.counts(), (0, 3));

    // Revoke mandate then run recovery against 404: reports PostRemoteMandateRevoked
    // retaining OutcomeUnknown("remote-receipt-absent") with zero Trust mutation.
    let rev = h.trust_call(
        "mandate-revoke",
        &json!({
            "schema_version": 1,
            "event_id": "rev-m-unc",
            "mandate_id": "m-unc",
            "reason": "revoked before receipt confirmed"
        }),
        ADMIN,
    );
    assert_eq!(rev["state"], "revoked");
    peer.set_get_override(GetOverride::Status(404));
    let rev_err = bridge
        .recover_approved_after_sync_failure(
            &h.service,
            &h.authority,
            SESSION,
            ADMIN,
            "ev-unc-rev-404",
            &action_id,
        )
        .unwrap_err();
    match rev_err {
        BridgeError::PostRemoteMandateRevoked {
            remote_outcome: RemoteEffectOutcome::OutcomeUnknown { reason: "remote-receipt-absent" },
            reason,
        } => {
            assert!(!reason.is_empty());
        }
        other => panic!("expected PostRemoteMandateRevoked(remote-receipt-absent), got {other:?}"),
    }
    assert_eq!(peer.counts(), (0, 4));
    assert_eq!(h.trust_show()["actions"][&action_id]["state"], "approved");
    assert_eq!(h.trust_show()["ledger"].as_array().unwrap().len(), 0);
    h.verify_exported_chain();
}

/// H05-R2-04: pre-socket security boundary on `recover_approved_after_sync_failure`
/// refuses invalid session, unauthorized roles, reused `event_id`, `pending_approval`
/// state, `grant-access` connector, `role_separation` conflict, and tampered
/// resource integrity with zero TCP requests.
#[test]
fn h05_r2_04_recovery_enforces_session_auth_event_id_role_separation_integrity_and_connector() {
    let h = Harness::new("h05-r2-04-");
    let peer = RecoveryLoopbackPeer::start();
    let bridge = TrustLoopbackEffectBridge::new(peer.addr, Duration::from_secs(2)).unwrap();

    h.create_mandate("m-g", "invoice/guard", 500, "supplier-g");
    let (action_id, _) = h.request_and_approve(
        "g",
        "m-g",
        "invoice/guard",
        60,
        "supplier-g",
        "h05-r2-key-g",
    );

    // 1. Bad native session -> TrustHttp 401/403 pre-socket.
    let bad_sess = bridge
        .recover_approved_after_sync_failure(
            &h.service,
            &h.authority,
            "bad-session",
            ADMIN,
            "ev-g-1",
            &action_id,
        )
        .unwrap_err();
    assert!(matches!(bad_sess, BridgeError::TrustHttp { .. }), "{bad_sess:?}");

    // 2. Unauthorized actor tokens (REQUESTER / APPROVER / unknown).
    for (idx, tok) in [REQUESTER, APPROVER, "unknown-token"].iter().enumerate() {
        let err = bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                tok,
                &format!("ev-g-tok-{idx}"),
                &action_id,
            )
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::EffectUnauthorized { .. }),
            "expected EffectUnauthorized for {tok}, got {err:?}"
        );
    }

    // 3. Reused event_id -> EventAlreadyUsed pre-socket.
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "mk-m-g",
                &action_id,
            )
            .unwrap_err(),
        BridgeError::EventAlreadyUsed
    );

    // 4. pending_approval action -> ActionStateInvalid { expected: "approved" }.
    let pending = h.trust_call(
        "request",
        &json!({
            "schema_version": 1,
            "event_id": "req-pending",
            "mandate_id": "m-g",
            "resource": "invoice/guard",
            "amount_minor": 40,
            "currency": "EUR",
            "beneficiary": "supplier-g",
            "idempotency_key": "h05-r2-key-pending"
        }),
        REQUESTER,
    );
    let pending_id = pending["id"].as_str().unwrap().to_string();
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "ev-g-pending",
                &pending_id,
            )
            .unwrap_err(),
        BridgeError::ActionStateInvalid { expected: "approved" }
    );

    // 5. grant-access connector -> OperationUnsupported { operation: "grant-access" }.
    let m_acc = h.trust_call(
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
    assert_eq!(m_acc["state"], "admitted");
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
            "idempotency_key": "h05-r2-key-acc",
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
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h.service,
                &h.authority,
                SESSION,
                ADMIN,
                "ev-g-acc",
                &acc_id,
            )
            .unwrap_err(),
        BridgeError::OperationUnsupported {
            operation: "grant-access".to_owned()
        }
    );

    // 6. Role-separation conflict (`effect` and `approver` on same principal).
    let h_sep = Harness::new("h05-r2-04-sep-");
    h_sep.trust_call(
        "config-apply",
        &json!({
            "schema_version": 1,
            "event_id": "cfg-sep-r2",
            "expected_revision": 1,
            "reason": "Enable principal role separation",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "delegation": { "max_depth": 2 },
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
    let (sep_id, _) = h_sep.request_and_approve(
        "sep",
        "m-sep",
        "invoice/sep",
        50,
        "supplier-sep",
        "h05-r2-key-sep",
    );
    assert_eq!(
        bridge
            .recover_approved_after_sync_failure(
                &h_sep.service,
                &h_sep.authority,
                SESSION,
                ADMIN,
                "ev-g-sep",
                &sep_id,
            )
            .unwrap_err(),
        BridgeError::RoleSeparationConflict
    );

    // 7. Tampered resource on disk -> AdmissionRefused("trust-proof-integrity").
    let state_path = h.root().join(".swarm/trust-actions.json");
    let mut doc: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    doc["actions"][&action_id]["resource"] = json!("invoice/tampered");
    std::fs::write(&state_path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    let tamper_err = bridge
        .recover_approved_after_sync_failure(
            &h.service,
            &h.authority,
            SESSION,
            ADMIN,
            "ev-g-tamper",
            &action_id,
        )
        .unwrap_err();
    assert!(
        matches!(tamper_err, BridgeError::AdmissionRefused { ref code } if code == "trust-proof-integrity"),
        "expected AdmissionRefused(trust-proof-integrity), got {tamper_err:?}"
    );

    // 8. Policy-governed bridge fails closed (`EgressDisabled`) pre-socket when
    // `http_egress` is not configured on the Root (PR #314 parity on recovery).
    let policy_bridge = TrustLoopbackEffectBridge::for_policy_peer(peer.addr).unwrap();
    assert_eq!(
        policy_bridge
            .recover_approved_after_sync_failure(
                &h_sep.service,
                &h_sep.authority,
                SESSION,
                ADMIN,
                "ev-g-egress-disabled",
                &sep_id,
            )
            .unwrap_err(),
        BridgeError::RoleSeparationConflict
    );
    let h_egress = Harness::new("h05-r2-04-egress-");
    h_egress.create_mandate("m-eg", "invoice/eg", 500, "supplier-eg");
    let (eg_id, _) = h_egress.request_and_approve(
        "eg",
        "m-eg",
        "invoice/eg",
        50,
        "supplier-eg",
        "h05-r2-key-eg",
    );
    assert_eq!(
        policy_bridge
            .recover_approved_after_sync_failure(
                &h_egress.service,
                &h_egress.authority,
                SESSION,
                ADMIN,
                "ev-g-egress-off",
                &eg_id,
            )
            .unwrap_err(),
        BridgeError::EgressDisabled
    );

    assert_eq!(peer.counts(), (0, 0), "every negative guard must refuse with 0 TCP");
}
