#![cfg(target_os = "linux")]
//! Protected HTTP integration tests for `SWARM-APEX-HAMADA-R1` Lot 4:
//! all 7 `/api/v1/late-decision/*` routes, `/api/v1/native-capabilities`,
//! embedded `/native-runtime/late-decision.js` byte identity, R4 duplicate 200
//! vs `PolicyVersionConflict` 409, A4 undefined `stale_ratio`, and symlink 500.

use http::{
    header::{COOKIE, HOST, ORIGIN},
    Request, StatusCode,
};
use rusqlite::params;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    net::TcpListener,
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use swarm_engine::{
    encode_planning_request, encode_request,
    late_decision_relay::{HybridSigningKey, REVOCATION_ORDER_SCHEMA_VERSION},
    LateDecisionRelayOpenMode, LocalPrincipalIdentity, PinnedPrincipalKeyWire, PlanningRequest,
    Request as WorkRequest, RevocationOrderEnvelope, RootStore, SignedRevocationOrder,
    SignedRevocationOrderWire, SupervisorIdentity, SystemEnvironment, Work, WorkEnvironment,
    LATE_DECISION_RELAY_DB_NAME,
};
use swarm_web::{LocalWebAuthority, NativeHttpService};
use time::{Duration, OffsetDateTime};

const KEY: &str = "session-0123456789abcdef01234567";

struct FixedClockEnv {
    now: String,
    counter: u64,
}

impl WorkEnvironment for FixedClockEnv {
    fn identifier(&mut self, prefix: &str) -> Result<String, swarm_engine::RuntimeError> {
        self.counter += 1;
        Ok(format!("{prefix}{:08x}", self.counter))
    }

    fn timestamp(&mut self) -> Result<String, swarm_engine::RuntimeError> {
        Ok(self.now.clone())
    }

    fn operator(&mut self) -> Result<String, swarm_engine::RuntimeError> {
        SystemEnvironment.operator()
    }

    fn git(
        &mut self,
        path: &Path,
    ) -> Result<swarm_engine::GitObservation, swarm_engine::RuntimeError> {
        SystemEnvironment.git(path)
    }
}

struct WebFixture {
    root: PathBuf,
    listener: TcpListener,
}

impl WebFixture {
    fn new(prefix: &str) -> Self {
        let root = swarm_engine::fixture_root(prefix);
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let store = RootStore::initialize(&root, &mut SystemEnvironment).unwrap();
        store.close().unwrap();
        Self {
            root,
            listener: TcpListener::bind("127.0.0.1:0").unwrap(),
        }
    }

    fn authority(&self) -> LocalWebAuthority {
        LocalWebAuthority::from_listener(&self.listener, KEY).unwrap()
    }

    fn request(&self, method: &str, path: &str, body: Vec<u8>) -> Request<Vec<u8>> {
        let a = self.authority();
        let mut r = Request::builder()
            .method(method)
            .uri(path)
            .header(HOST, a.host())
            .header(COOKIE, format!("{}={KEY}", a.cookie_name()))
            .body(body)
            .unwrap();
        if method != "GET" && method != "HEAD" {
            r.headers_mut()
                .insert(ORIGIN, format!("http://{}", a.host()).parse().unwrap());
            r.headers_mut().insert("x-swarm-csrf", KEY.parse().unwrap());
        }
        r
    }
}

impl Drop for WebFixture {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn encode_sr1_receipt(body: &[u8]) -> Vec<u8> {
    let header = format!("SR1\n{:020}\n{}\n", body.len(), sha256_hex(body));
    let mut frame = Vec::with_capacity(header.len() + body.len());
    frame.extend_from_slice(header.as_bytes());
    frame.extend_from_slice(body);
    frame
}

fn reaped_pid() -> i64 {
    let child = Command::new("/bin/true").spawn().unwrap();
    let pid = i64::from(child.id());
    assert!(child.wait_with_output().unwrap().status.success());
    pid
}

fn seed_superseded_refusal(root: &Path, label: &str) -> (Work, String, String) {
    let mut past_env = FixedClockEnv {
        now: (OffsetDateTime::now_utc() - Duration::minutes(10))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        counter: 0,
    };
    let mut store = RootStore::open(root, true).unwrap();
    let created = store
        .execute_external(
            "",
            "work.create",
            &encode_request(&WorkRequest {
                schema_version: 1,
                event_id: format!("evt-create-{label}"),
                title: "Hamada HTTP fixture".into(),
                objective: "Verify HTTP surface".into(),
                scope: "Isolated HTTP fixture".into(),
                criteria: Some(vec!["Observable HTTP state".into()]),
                ..Default::default()
            })
            .unwrap(),
            &mut past_env,
        )
        .unwrap()
        .result
        .work;
    let enabled = store
        .execute_external(
            &created.id,
            "planning.enable",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: format!("evt-enable-{label}"),
                expected_revision: created.revision,
                max_tasks: 4,
                max_decisions: 4,
                max_activations: 6,
                ..Default::default()
            })
            .unwrap(),
            &mut past_env,
        )
        .unwrap()
        .result
        .work;
    let claim_old = format!("claim-old-{label}");
    let claimed_old = store
        .execute_external(
            &created.id,
            "planning.claim",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: claim_old.clone(),
                expected_revision: enabled.revision,
                scope: "root".into(),
                scope_revision: 1,
                holder: "holder-old".into(),
                lease_seconds: 60,
                ..Default::default()
            })
            .unwrap(),
            &mut past_env,
        )
        .unwrap()
        .result
        .work;
    let _relayed = store
        .execute_external(
            &created.id,
            "planning.claim",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: format!("claim-deputy-{label}"),
                expected_revision: claimed_old.revision,
                scope: "root".into(),
                scope_revision: 1,
                holder: "deputy-new".into(),
                lease_seconds: 300,
                ..Default::default()
            })
            .unwrap(),
            &mut SystemEnvironment,
        )
        .unwrap()
        .result
        .work;

    let swarm_dir = root.join(".swarm");
    let db_path = swarm_dir.join("state.db");
    let dir_meta = fs::metadata(&swarm_dir).unwrap();
    let db_meta = fs::metadata(&db_path).unwrap();
    let host = SupervisorIdentity::current().unwrap().host().to_string();
    let dead_pid = reaped_pid();
    let mut dead_child = reaped_pid();
    if dead_child == dead_pid {
        dead_child = reaped_pid();
    }
    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let future_rfc3339 = (OffsetDateTime::now_utc() + Duration::hours(1))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let (context_sha, workflow_sha): (String, String) = conn
        .query_row(
            "SELECT context_sha256, workflow_prompt_sha256 FROM native_planning_claims WHERE claim_id = ?1",
            [&claim_old],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let secret = "SECRET-LATE-PROPOSAL-HTTP-772";
    let proposal_json = json!({
        "input_events": [format!("evt-enable-{label}")],
        "reason": secret,
        "operations": []
    })
    .to_string();
    let host_scope = sha256_hex(b"fixture-host-scope");
    let prompt_sha = sha256_hex(b"fixture-prompt");
    let provider_digest = sha256_hex(b"fixture-provider");
    let decision_event = format!("planning-decision-{claim_old}");
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS native_planning_runs(claim_id TEXT PRIMARY KEY REFERENCES native_planning_claims(claim_id),work_id TEXT NOT NULL REFERENCES works(id),scope_id TEXT NOT NULL,holder TEXT NOT NULL,generation INTEGER NOT NULL CHECK(generation>0),scope_revision INTEGER NOT NULL CHECK(scope_revision>0),prepared_revision INTEGER NOT NULL CHECK(prepared_revision>0),settings_revision INTEGER NOT NULL CHECK(settings_revision>0),owner_pid INTEGER NOT NULL CHECK(owner_pid>0),owner_stamp TEXT NOT NULL,owner_host TEXT NOT NULL,child_pid INTEGER,parent_pid INTEGER,group_id INTEGER,child_stamp TEXT,phase TEXT NOT NULL CHECK(phase IN ('claimed','registered','permitted','applied','refused','unresolved')),permission INTEGER NOT NULL CHECK(permission IN (0,1)),host_scope TEXT NOT NULL,preflight_until TEXT NOT NULL,context_sha256 TEXT NOT NULL,workflow_prompt_sha256 TEXT NOT NULL,prompt_sha256 TEXT NOT NULL,provider_digest TEXT NOT NULL,directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,decision_event TEXT NOT NULL UNIQUE,prepared_at TEXT NOT NULL,receipt_sha256 TEXT,applied_revision INTEGER,refusal_code TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS native_planning_live_scope ON native_planning_runs(work_id,scope_id) WHERE phase IN ('claimed','registered','permitted','unresolved');
         CREATE TABLE IF NOT EXISTS native_planning_run_bindings(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),schema_version INTEGER NOT NULL CHECK(schema_version=1),directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,database_device TEXT NOT NULL,database_inode TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS native_planning_usage(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),quality TEXT NOT NULL CHECK(quality IN ('not_reported','observed','invalid','incomplete')),input_tokens INTEGER,output_tokens INTEGER,cache_read_input_tokens INTEGER,cache_creation_input_tokens INTEGER,cached_input_tokens INTEGER,provider_reported_cost_usd REAL,source TEXT,at TEXT,reported_model TEXT,model_source TEXT,model_at TEXT);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO native_planning_runs VALUES (?1,?2,'root','holder-old',1,1,?3,1,?4,'100001',?5,?6,?4,?6,'100002','permitted',1,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,NULL,NULL,NULL)",
        params![
            &claim_old,
            &created.id,
            claimed_old.revision,
            dead_pid,
            &host,
            dead_child,
            &host_scope,
            &future_rfc3339,
            &context_sha,
            &workflow_sha,
            &prompt_sha,
            &provider_digest,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            &decision_event,
            &now_rfc3339,
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO native_planning_run_bindings VALUES (?1,1,?2,?3,?4,?5)",
        params![
            &claim_old,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            db_meta.dev().to_string(),
            db_meta.ino().to_string(),
        ],
    )
    .unwrap();
    conn.close().unwrap();

    let receipt = json!({
        "schema_version": 1,
        "run": {
            "claim_id": claim_old,
            "work_id": created.id,
            "scope_id": "root",
            "holder": "holder-old",
            "generation": 1,
            "scope_revision": 1,
            "prepared_revision": claimed_old.revision,
            "settings_revision": 1,
            "owner_pid": dead_pid,
            "owner_stamp": "100001",
            "owner_host": host,
            "child_pid": dead_child,
            "parent_pid": dead_pid,
            "group_id": dead_child,
            "child_stamp": "100002",
            "phase": "permitted",
            "permission": 1,
            "host_scope": host_scope,
            "preflight_until": future_rfc3339,
            "context_sha256": context_sha,
            "workflow_prompt_sha256": workflow_sha,
            "prompt_sha256": prompt_sha,
            "provider_digest": provider_digest,
            "directory_device": dir_meta.dev().to_string(),
            "directory_inode": dir_meta.ino().to_string(),
            "decision_event": decision_event,
            "prepared_at": now_rfc3339,
            "receipt_sha256": null,
            "applied_revision": null,
            "refusal_code": null
        },
        "finished_at": now_rfc3339,
        "exit_code": 0,
        "signal": null,
        "output_complete": true,
        "proposal": proposal_json,
        "usage": {
            "claim_id": claim_old,
            "quality": "not_reported",
            "input_tokens": null,
            "output_tokens": null,
            "cache_read_input_tokens": null,
            "cache_creation_input_tokens": null,
            "cached_input_tokens": null,
            "provider_reported_cost_usd": null,
            "source": null,
            "at": null,
            "reported_model": null,
            "model_source": null,
            "model_at": null
        },
        "facts": {},
        "failure": null,
        "grant_attempted": true,
        "failure_causes": null,
        "gate": null,
        "stderr": [],
        "stderr_truncated": false
    });
    let body = serde_json::to_vec(&receipt).unwrap();
    fs::write(
        swarm_dir.join(format!("native-planning-{}.receipt", sha256_hex(claim_old.as_bytes()))),
        encode_sr1_receipt(&body),
    )
    .unwrap();
    let err = store.reconcile_planning(&claim_old).err().unwrap();
    assert_eq!(err.code(), "stale_lease");
    let work = store.read_work(&created.id).unwrap();
    store.close().unwrap();
    (work, claim_old, secret.to_string())
}

#[test]
fn hamada_http_capabilities_auth_csrf_and_embedded_asset_identity() {
    let f = WebFixture::new("hamada-http-cap-");
    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();

    // 1. Capabilities advertise all 7 late_decision entries.
    let cap = service
        .handle(f.request("GET", "/api/v1/native-capabilities", vec![]))
        .unwrap();
    assert_eq!(cap.response.status(), StatusCode::OK);
    let cap_json: Value = serde_json::from_slice(cap.response.body()).unwrap();
    let caps: Vec<&str> = cap_json["late_decision"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        caps,
        vec![
            "superseded-list",
            "superseded-read",
            "superseded-handoff",
            "direct-list",
            "direct-events",
            "direct-read",
            "direct-handoff",
            "scope-show",
            "metrics-show",
            "revocation-show",
            "revocation-apply",
            "spiffe-status",
        ]
    );

    // 1b. Read-only SPIFFE status reports disabled v57 default without creating relay store.
    let spiffe = service
        .handle(f.request("GET", "/api/v1/late-decision/spiffe/status", vec![]))
        .unwrap();
    assert_eq!(spiffe.response.status(), StatusCode::OK);
    let spiffe_json: Value = serde_json::from_slice(spiffe.response.body()).unwrap();
    assert_eq!(spiffe_json["relay_initialized"], false);
    assert_eq!(spiffe_json["policy"]["enabled"], false);
    assert_eq!(spiffe_json["policy"]["workload_timeout_seconds"], 5);
    assert_eq!(spiffe_json["policy"]["workload_max_response_bytes"], 262_144);

    // 2. Embedded /native-runtime/late-decision.js matches exact disk source bytes.
    let asset = service
        .handle(f.request("GET", "/native-runtime/late-decision.js", vec![]))
        .unwrap();
    assert_eq!(asset.response.status(), StatusCode::OK);
    let expected_bytes = include_bytes!("../../../../web/native-late-decision.js");
    assert_eq!(asset.response.body().as_slice(), expected_bytes.as_slice());

    // 3. Unauthenticated GET and missing-CSRF POST refuse with 403; wrong method -> 405.
    let unauth = Request::builder()
        .method("GET")
        .uri("/api/v1/late-decision/superseded")
        .header(HOST, f.authority().host())
        .body(vec![])
        .unwrap();
    let unauth_reply = service.handle(unauth).unwrap();
    assert_eq!(unauth_reply.response.status(), StatusCode::FORBIDDEN);

    let mut no_csrf = f.request("POST", "/api/v1/late-decision/superseded/read", b"{}".to_vec());
    no_csrf.headers_mut().remove("x-swarm-csrf");
    assert_eq!(
        service.handle(no_csrf).unwrap().response.status(),
        StatusCode::FORBIDDEN
    );

    let wrong_method = service
        .handle(f.request("POST", "/api/v1/late-decision/superseded", vec![]))
        .unwrap();
    assert_eq!(wrong_method.response.status(), StatusCode::METHOD_NOT_ALLOWED);

    let bad_query = service
        .handle(f.request("GET", "/api/v1/late-decision/superseded?extra=1", vec![]))
        .unwrap();
    assert_eq!(bad_query.response.status(), StatusCode::BAD_REQUEST);

    service.close().unwrap();
}

/// The access policy lists these routes as read-only, so a write on them needs
/// no right of its own. That holds only while the engine refuses every write:
/// each one answers 405 here, for a caller the session and CSRF gates accept.
#[test]
fn read_only_routes_refuse_every_write() {
    let f = WebFixture::new("read-only-routes-");
    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();
    for path in [
        "/api/v1/agent-logs/orchestration-signals",
        "/api/v1/agent-logs/task-actions",
        "/api/v1/agent-logs/task-review-files",
        "/api/v1/late-decision/direct",
        "/api/v1/late-decision/direct/events",
        "/api/v1/late-decision/metrics",
        "/api/v1/late-decision/revocation",
        "/api/v1/late-decision/scope",
        "/api/v1/late-decision/spiffe/status",
        "/api/v1/late-decision/superseded",
    ] {
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            let reply = service.handle(f.request(method, path, b"{}".to_vec())).unwrap();
            assert_eq!(reply.response.status(), StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
        }
    }
    service.close().unwrap();
}

#[test]
fn hamada_http_superseded_list_read_and_non_closing_handoff() {
    let f = WebFixture::new("hamada-http-sup-");
    let (work, claim_id, secret) = seed_superseded_refusal(&f.root, "http1");
    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();
    let now = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // Metadata-only GET list (never discloses evidence bytes).
    let list = service
        .handle(f.request(
            "GET",
            &format!("/api/v1/late-decision/superseded?work={}", work.id),
            vec![],
        ))
        .unwrap();
    assert_eq!(list.response.status(), StatusCode::OK);
    let list_str = String::from_utf8(list.response.body().clone()).unwrap();
    assert!(!list_str.contains(&secret));
    let list_json: Value = serde_json::from_str(&list_str).unwrap();
    assert_eq!(list_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["items"][0]["claim_id"], claim_id);

    // Superseded holder read -> 409 Conflict (stale_lease), zero disclosure.
    let stale_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "claim_id": claim_id,
        "holder": "holder-old",
        "generation": 1,
        "scope_revision": 1,
        "at": now,
    }))
    .unwrap();
    let stale = service
        .handle(f.request("POST", "/api/v1/late-decision/superseded/read", stale_body))
        .unwrap();
    assert_eq!(stale.response.status(), StatusCode::CONFLICT);
    assert!(!String::from_utf8_lossy(stale.response.body()).contains(&secret));
    let stale_json: Value = serde_json::from_slice(stale.response.body()).unwrap();
    assert_eq!(stale_json["failure"]["code"], "stale_lease");

    // Missing claim -> 404 Not Found.
    let missing_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "claim_id": "claim-missing-999",
        "holder": "deputy-new",
        "generation": 2,
        "scope_revision": 1,
        "at": now,
    }))
    .unwrap();
    let missing = service
        .handle(f.request("POST", "/api/v1/late-decision/superseded/read", missing_body))
        .unwrap();
    assert_eq!(missing.response.status(), StatusCode::NOT_FOUND);

    // Active deputy read -> 200 OK with verified artifact & evidence.
    let deputy_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "claim_id": claim_id,
        "holder": "deputy-new",
        "generation": 2,
        "scope_revision": 1,
        "at": now,
    }))
    .unwrap();
    let read = service
        .handle(f.request("POST", "/api/v1/late-decision/superseded/read", deputy_body))
        .unwrap();
    assert_eq!(read.response.status(), StatusCode::OK);
    let read_json: Value = serde_json::from_slice(read.response.body()).unwrap();
    assert!(read_json["evidence"]["proposal"].as_str().unwrap().contains(&secret));

    // Active deputy non-closing handoff -> 200 OK + recorded_work + idempotent replay.
    let handoff_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "claim_id": claim_id,
        "event_id": "handoff-http-1",
        "expected_revision": work.revision,
        "holder": "deputy-new",
        "generation": 2,
        "scope_revision": 1,
        "at": now,
    }))
    .unwrap();
    let handoff = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/superseded/handoff",
            handoff_body.clone(),
        ))
        .unwrap();
    assert_eq!(handoff.response.status(), StatusCode::OK);
    assert_eq!(handoff.recorded_work, Some((work.id.clone(), work.revision + 1)));
    let h_json: Value = serde_json::from_slice(handoff.response.body()).unwrap();
    assert_eq!(h_json["closure_applied"], false);
    assert_eq!(h_json["work"]["planning"]["scopes"][0]["state"], "ready");

    let replay = service
        .handle(f.request("POST", "/api/v1/late-decision/superseded/handoff", handoff_body))
        .unwrap();
    assert_eq!(replay.response.status(), StatusCode::OK);
    assert_eq!(replay.recorded_work, Some((work.id.clone(), work.revision + 1)));

    // Conflicting reuse of the same event_id on another planning control -> 409 Conflict.
    let conflict_pause = serde_json::to_vec(&json!({
        "schema_version": 1,
        "event_id": "handoff-http-1",
        "expected_revision": work.revision + 1,
        "reason": "Conflicting reuse of handoff event id"
    }))
    .unwrap();
    let conflict = service
        .handle(f.request(
            "POST",
            &format!("/api/v1/planning?work={}&action=pause", work.id),
            conflict_pause,
        ))
        .unwrap();
    assert_eq!(conflict.response.status(), StatusCode::CONFLICT);
    let c_json: Value = serde_json::from_slice(conflict.response.body()).unwrap();
    assert_eq!(c_json["failure"]["code"], "event_conflict");

    // Pausing planning stops the scope fence -> POST superseded/read returns 409 Conflict
    // (planning-decision-stopped), never 500 Internal Server Error.
    let pause_ok = serde_json::to_vec(&json!({
        "schema_version": 1,
        "event_id": "pause-after-handoff",
        "expected_revision": work.revision + 1,
        "reason": "Pause planning to test 409 stopped fence"
    }))
    .unwrap();
    let paused = service
        .handle(f.request(
            "POST",
            &format!("/api/v1/planning?work={}&action=pause", work.id),
            pause_ok,
        ))
        .unwrap();
    assert_eq!(paused.response.status(), StatusCode::OK);
    let stopped_read_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "claim_id": claim_id,
        "holder": "deputy-new",
        "generation": 2,
        "scope_revision": 1,
        "at": now,
    }))
    .unwrap();
    let stopped_read = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/superseded/read",
            stopped_read_body,
        ))
        .unwrap();
    assert_eq!(stopped_read.response.status(), StatusCode::CONFLICT);
    let sr_json: Value = serde_json::from_slice(stopped_read.response.body()).unwrap();
    assert_eq!(sr_json["failure"]["code"], "planning-decision-stopped");

    service.close().unwrap();
}

#[test]
fn hamada_http_r4_revocation_apply_duplicate_200_vs_policy_conflict_409_and_scope_inspect() {
    let f = WebFixture::new("hamada-http-r4-");
    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();
    let relay_path = f.root.join(".swarm").join(LATE_DECISION_RELAY_DB_NAME);

    // 1. Uninitialized read-only GETs return relay_initialized:false and create ZERO files.
    let pre_scope = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/scope?work=work-r4&scope=root",
            vec![],
        ))
        .unwrap();
    assert_eq!(pre_scope.response.status(), StatusCode::OK);
    let ps_json: Value = serde_json::from_slice(pre_scope.response.body()).unwrap();
    assert_eq!(ps_json["relay_initialized"], false);
    assert!(!relay_path.exists());

    // 2. Invalid signature on POST revocation/apply refuses 400 BEFORE creating relay DB.
    let auth_key = HybridSigningKey::from_master_seed(&[31u8; 32]);
    let other_key = HybridSigningKey::from_master_seed(&[51u8; 32]);
    let auth_id = LocalPrincipalIdentity::new("rev-auth", auth_key.verifying_key()).unwrap();
    let other_id = LocalPrincipalIdentity::new("ungranted-auth", other_key.verifying_key()).unwrap();
    let auth_wire = PinnedPrincipalKeyWire::from_identity(&auth_id);
    let other_wire = PinnedPrincipalKeyWire::from_identity(&other_id);

    let env_v1 = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-http-1".into(),
        work_id: "work-r4".into(),
        scope_id: "root".into(),
        authority_principal_id: "rev-auth".into(),
        policy_version: "policy-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-27T10:00:00Z".into(),
    };
    let bad_signed = SignedRevocationOrder::sign(env_v1.clone(), &other_key).unwrap();
    let bad_body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "received_at": "2026-12-27T10:01:00Z",
        "identities": [auth_wire],
        "order": SignedRevocationOrderWire::from_signed(&bad_signed),
    }))
    .unwrap();
    let bad_reply = service
        .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", bad_body))
        .unwrap();
    assert_eq!(bad_reply.response.status(), StatusCode::BAD_REQUEST);
    assert!(!relay_path.exists(), "invalid signature must not initialize relay DB");

    // 2b. Validly self-signed order against an uninitialized Root -> 404 Not Found
    //     WITHOUT creating .swarm/late-decision-relay.sqlite3!
    let signed_v1 = SignedRevocationOrder::sign(env_v1.clone(), &auth_key).unwrap();
    let body_v1 = serde_json::to_vec(&json!({
        "schema_version": 1,
        "received_at": "2026-12-27T10:01:00Z",
        "identities": [auth_wire],
        "order": SignedRevocationOrderWire::from_signed(&signed_v1),
    }))
    .unwrap();
    let pre_apply = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/revocation/apply",
            body_v1.clone(),
        ))
        .unwrap();
    assert_eq!(pre_apply.response.status(), StatusCode::NOT_FOUND);
    assert!(
        !relay_path.exists(),
        "refused 404 revocation/apply must not create relay DB"
    );

    // 3. Seed scope & grant rev-auth via RootStore::open_late_decision_relay.
    let store = RootStore::open(&f.root, true).unwrap();
    let mut relay = store
        .open_late_decision_relay(LateDecisionRelayOpenMode::CreateWritable)
        .unwrap()
        .unwrap();
    relay
        .register_scope("work-r4", "root", "holder-old", 1, 1, true)
        .unwrap();
    relay
        .grant_revocation_authority("work-r4", "root", "rev-auth", "2026-12-27T09:59:00Z")
        .unwrap();
    relay.close().unwrap();
    store.close().unwrap();

    // 4. Delivery #1 -> 200 OK (Applied, gen 1 -> 2, is_duplicate=false).
    let r1 = service
        .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", body_v1))
        .unwrap();
    assert_eq!(r1.response.status(), StatusCode::OK);
    let j1: Value = serde_json::from_slice(r1.response.body()).unwrap();
    assert_eq!(j1["conflict"], false);
    assert_eq!(j1["result"]["outcome"], "applied");
    assert_eq!(j1["result"]["mandate"]["generation"], 2);
    assert_eq!(j1["result"]["ack"]["is_duplicate"], false);
    let decision_id = j1["result"]["ack"]["decision_id"].as_str().unwrap().to_string();

    // 5. Delivery #2 (identical order) -> 200 OK (Duplicate, gen stays 2, same decision_id).
    let body_v1_dup = serde_json::to_vec(&json!({
        "schema_version": 1,
        "received_at": "2026-12-27T10:02:00Z",
        "identities": [auth_wire],
        "order": SignedRevocationOrderWire::from_signed(&signed_v1),
    }))
    .unwrap();
    let r2 = service
        .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", body_v1_dup))
        .unwrap();
    assert_eq!(r2.response.status(), StatusCode::OK);
    let j2: Value = serde_json::from_slice(r2.response.body()).unwrap();
    assert_eq!(j2["conflict"], false);
    assert_eq!(j2["result"]["outcome"], "duplicate");
    assert_eq!(j2["result"]["mandate"]["generation"], 2);
    assert_eq!(j2["result"]["ack"]["delivery_seq"], 2);
    assert_eq!(j2["result"]["ack"]["is_duplicate"], true);
    assert_eq!(j2["result"]["ack"]["decision_id"], decision_id);

    // 6. Conflicting policy_version under same order_id -> 409 Conflict with full JSON body.
    let mut env_v2 = env_v1.clone();
    env_v2.policy_version = "policy-v2".into();
    let signed_v2 = SignedRevocationOrder::sign(env_v2, &auth_key).unwrap();
    let body_v2 = serde_json::to_vec(&json!({
        "schema_version": 1,
        "received_at": "2026-12-27T10:03:00Z",
        "identities": [auth_wire],
        "order": SignedRevocationOrderWire::from_signed(&signed_v2),
    }))
    .unwrap();
    let rc = service
        .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", body_v2))
        .unwrap();
    assert_eq!(rc.response.status(), StatusCode::CONFLICT);
    assert_eq!(
        rc.failure.as_ref().unwrap().code(),
        "revocation-policy-version-conflict"
    );
    let jc: Value = serde_json::from_slice(rc.response.body()).unwrap();
    assert_eq!(jc["conflict"], true);
    assert_eq!(jc["failure"]["code"], "revocation-policy-version-conflict");
    assert_eq!(jc["result"]["outcome"], "policy_version_conflict");
    assert_eq!(jc["result"]["recorded_policy_version"], "policy-v1");
    assert_eq!(jc["result"]["incoming_policy_version"], "policy-v2");
    assert_eq!(jc["result"]["current_generation"], 2);

    // 7. Unauthorized authority -> 403 Forbidden.
    let mut env_unauth = env_v1;
    env_unauth.order_id = "rev-http-unauth".into();
    env_unauth.authority_principal_id = "ungranted-auth".into();
    let signed_unauth = SignedRevocationOrder::sign(env_unauth, &other_key).unwrap();
    let body_unauth = serde_json::to_vec(&json!({
        "schema_version": 1,
        "received_at": "2026-12-27T10:04:00Z",
        "identities": [other_wire],
        "order": SignedRevocationOrderWire::from_signed(&signed_unauth),
    }))
    .unwrap();
    let ru = service
        .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", body_unauth))
        .unwrap();
    assert_eq!(ru.response.status(), StatusCode::FORBIDDEN);

    // 8. GET scope & GET revocation reflect persisted mandate, 2 acks, 1 conflict.
    let scope_get = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/scope?work=work-r4&scope=root",
            vec![],
        ))
        .unwrap();
    assert_eq!(scope_get.response.status(), StatusCode::OK);
    let sg: Value = serde_json::from_slice(scope_get.response.body()).unwrap();
    assert_eq!(sg["relay_initialized"], true);
    assert_eq!(sg["mandate"]["holder_principal_id"], "deputy-new");
    assert_eq!(sg["mandate"]["generation"], 2);

    let rev_get = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/revocation?order_id=rev-http-1",
            vec![],
        ))
        .unwrap();
    assert_eq!(rev_get.response.status(), StatusCode::OK);
    let rg: Value = serde_json::from_slice(rev_get.response.body()).unwrap();
    assert_eq!(rg["acknowledgements"].as_array().unwrap().len(), 2);
    assert_eq!(rg["conflicts"].as_array().unwrap().len(), 1);

    service.close().unwrap();
}

#[test]
fn hamada_http_a4_metrics_and_symlink_safety_status_500() {
    let f = WebFixture::new("hamada-http-met-");
    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();

    // Inverted window -> 400 Bad Request.
    let inv = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/metrics?window_start=2026-12-28T00:00:00Z&window_end=2026-12-27T00:00:00Z",
            vec![],
        ))
        .unwrap();
    assert_eq!(inv.response.status(), StatusCode::BAD_REQUEST);

    // Valid window before relay initialization -> 200 OK with relay_initialized:false, metrics:null.
    let uninit = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/metrics?window_start=2026-12-27T00:00:00Z&window_end=2026-12-28T00:00:00Z",
            vec![],
        ))
        .unwrap();
    assert_eq!(uninit.response.status(), StatusCode::OK);
    let ju: Value = serde_json::from_slice(uninit.response.body()).unwrap();
    assert_eq!(ju["relay_initialized"], false);
    assert!(ju["metrics"].is_null());

    // Initialized relay with 0 evaluated proposals -> stale_ratio MUST be null (never 0.0).
    let store = RootStore::open(&f.root, true).unwrap();
    let mut relay = store
        .open_late_decision_relay(LateDecisionRelayOpenMode::CreateWritable)
        .unwrap()
        .unwrap();
    relay
        .register_scope("work-m", "root", "holder-a", 1, 1, true)
        .unwrap();
    relay.close().unwrap();
    store.close().unwrap();
    let init_m = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/metrics?window_start=2026-12-27T00:00:00Z&window_end=2026-12-28T00:00:00Z",
            vec![],
        ))
        .unwrap();
    assert_eq!(init_m.response.status(), StatusCode::OK);
    let jm: Value = serde_json::from_slice(init_m.response.body()).unwrap();
    assert_eq!(jm["relay_initialized"], true);
    assert_eq!(jm["authority"], "local-hybrid-ed25519-ml-dsa-65");
    assert_eq!(jm["metrics"]["stale_proposals"]["distinct_evaluated"], 0);
    assert!(jm["metrics"]["stale_proposals"]["stale_ratio"].is_null());

    // Mandatory hybrid guard on HTTP POST /api/v1/late-decision/revocation/apply:
    // classical Ed25519-only (32 B key / 64 B sig), ML-DSA-65-only (1952 B key / 3309 B sig),
    // and degraded chains — including valid 1984 B hybrid keys paired with bad signatures —
    // MUST return 400 Bad Request with exact refusal codes and zero state mutation.
    {
        use base64::Engine as _;
        let valid_hybrid_key = HybridSigningKey::from_master_seed(&[42u8; 32])
            .verifying_key()
            .to_bytes();
        for (label, key_bytes, sig_bytes, expected_code) in [
            (
                "classical-ed25519-key",
                vec![0x11u8; 32],
                vec![0x22u8; 64],
                "local-hybrid-single-algorithm-refused",
            ),
            (
                "mldsa65-only-key",
                vec![0x33u8; 1952],
                vec![0x44u8; 3309],
                "local-hybrid-single-algorithm-refused",
            ),
            (
                "valid-hybrid-key-classical-sig",
                valid_hybrid_key.clone(),
                vec![0x22u8; 64],
                "local-hybrid-single-algorithm-refused",
            ),
            (
                "valid-hybrid-key-mldsa65-only-sig",
                valid_hybrid_key.clone(),
                vec![0x44u8; 3309],
                "local-hybrid-single-algorithm-refused",
            ),
            (
                "valid-hybrid-key-degraded-sig",
                valid_hybrid_key,
                vec![0x55u8; 256],
                "revocation-signature-length-invalid",
            ),
        ] {
            let body = serde_json::to_vec(&json!({
                "schema_version": 1,
                "received_at": "2026-12-28T10:01:00Z",
                "identities": [{
                    "principal_id": "rev-auth",
                    "verifying_key_base64": base64::engine::general_purpose::STANDARD.encode(&key_bytes),
                }],
                "order": {
                    "envelope": {
                        "schema_version": 1,
                        "order_id": format!("rev-http-bad-{label}"),
                        "work_id": "work-m",
                        "scope_id": "root",
                        "authority_principal_id": "rev-auth",
                        "policy_version": "policy-v1",
                        "expected_current_generation": 1,
                        "deputy_principal_id": "deputy-new",
                        "deputy_can_close": true,
                        "extra_authorized_readers": [],
                        "issued_at": "2026-12-28T10:00:00Z"
                    },
                    "signature_base64": base64::engine::general_purpose::STANDARD.encode(&sig_bytes),
                }
            }))
            .unwrap();
            let reply = service
                .handle(f.request("POST", "/api/v1/late-decision/revocation/apply", body))
                .unwrap();
            assert_eq!(reply.response.status(), StatusCode::BAD_REQUEST, "HTTP must refuse {label}");
            let rj: Value = serde_json::from_slice(reply.response.body()).unwrap();
            assert_eq!(
                rj["error"], expected_code,
                "expected mandatory hybrid refusal code {expected_code} for {label}, got {rj}"
            );
        }
    }

    // Replace relay DB with a symlink -> 500 Internal Server Error (never 400/200).
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(f.root.join(".swarm").join(format!("{LATE_DECISION_RELAY_DB_NAME}{suffix}")));
    }
    let outside = f.root.join("outside.sqlite3");
    symlink(&outside, f.root.join(".swarm").join(LATE_DECISION_RELAY_DB_NAME)).unwrap();
    let sym = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/metrics?window_start=2026-12-27T00:00:00Z&window_end=2026-12-28T00:00:00Z",
            vec![],
        ))
        .unwrap();
    assert_eq!(sym.response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!outside.exists());

    service.close().unwrap();
}

#[test]
fn hamada_http_direct_list_events_read_and_non_closing_handoff() {
    let f = WebFixture::new("hamada-http-direct-");
    let mut store = RootStore::open(&f.root, true).unwrap();
    let created = store
        .execute_external(
            "",
            "work.create",
            br#"{"schema_version":1,"event_id":"ev-create-hd2","expected_revision":0,"title":"LD12 HTTP","objective":"Direct refusal HTTP","scope":"Root","criteria":["PQ"]}"#,
            &mut SystemEnvironment,
        )
        .unwrap()
        .result
        .work;
    let enabled = store
        .execute_external(
            &created.id,
            "planning.enable",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: "ev-enable-hd2".into(),
                expected_revision: created.revision,
                max_tasks: 8,
                max_activations: 8,
                max_decisions: 8,
                ..Default::default()
            })
            .unwrap(),
            &mut SystemEnvironment,
        )
        .unwrap()
        .result
        .work;
    let inbox_id = enabled.planning.as_ref().unwrap().inbox.as_ref().unwrap()[0].id.clone();

    let mut past = FixedClockEnv {
        now: (OffsetDateTime::now_utc() - Duration::minutes(10))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        counter: 0,
    };
    let w1 = store
        .execute_external(
            &created.id,
            "planning.claim",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: "ev-claim-old-hd2".into(),
                expected_revision: enabled.revision,
                scope: "root".into(),
                scope_revision: 1,
                holder: "holder-old".into(),
                lease_seconds: 60,
                ..Default::default()
            })
            .unwrap(),
            &mut past,
        )
        .unwrap()
        .result
        .work;
    let w2 = store
        .execute_external(
            &created.id,
            "planning.claim",
            &encode_planning_request(&PlanningRequest {
                schema_version: 1,
                event_id: "ev-claim-deputy-hd2".into(),
                expected_revision: w1.revision,
                scope: "root".into(),
                scope_revision: 1,
                holder: "deputy-new".into(),
                lease_seconds: 300,
                ..Default::default()
            })
            .unwrap(),
            &mut SystemEnvironment,
        )
        .unwrap()
        .result
        .work;
    let late_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-direct-http-1".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "holder-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_id]),
        operations: Some(vec![]),
        reason: "Late direct HTTP proposal".into(),
        ..Default::default()
    };
    let late_raw = encode_planning_request(&late_req).unwrap();
    assert_eq!(
        store
            .execute_external(&created.id, "planning.decide", &late_raw, &mut SystemEnvironment)
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );
    let mut conflict_req = late_req.clone();
    conflict_req.reason = "Conflicting payload".into();
    assert_eq!(
        store
            .execute_external(
                &created.id,
                "planning.decide",
                &encode_planning_request(&conflict_req).unwrap(),
                &mut SystemEnvironment,
            )
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );
    store.close().unwrap();

    let service = NativeHttpService::open(&f.root, f.authority()).unwrap();

    // 1. GET /api/v1/late-decision/direct?work=... -> 200 OK metadata only.
    let list_reply = service
        .handle(f.request(
            "GET",
            &format!("/api/v1/late-decision/direct?work={}", created.id),
            vec![],
        ))
        .unwrap();
    assert_eq!(list_reply.response.status(), StatusCode::OK);
    let list_json: Value = serde_json::from_slice(list_reply.response.body()).unwrap();
    assert_eq!(list_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["items"][0]["conflict_count"], 1);
    assert!(list_json["items"][0].get("diagnostic_json").is_none());

    // 2. GET /api/v1/late-decision/direct/events?event_id=... -> 200 OK [recorded, payload_conflict].
    let ev_reply = service
        .handle(f.request(
            "GET",
            "/api/v1/late-decision/direct/events?event_id=ev-direct-http-1",
            vec![],
        ))
        .unwrap();
    assert_eq!(ev_reply.response.status(), StatusCode::OK);
    let ev_json: Value = serde_json::from_slice(ev_reply.response.body()).unwrap();
    let evs = ev_json["events"].as_array().unwrap();
    assert_eq!(evs.len(), 2);
    assert_eq!(evs[0]["disposition"], "recorded");
    assert_eq!(evs[1]["disposition"], "payload_conflict");

    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // 3. POST /api/v1/late-decision/direct/read -> 409 for superseded holder, 404 for unknown event, 200 for active deputy.
    let stale_reply = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/direct/read",
            serde_json::to_vec(&json!({
                "schema_version": 1,
                "event_id": "ev-direct-http-1",
                "holder": "holder-old",
                "generation": 1,
                "scope_revision": 1,
                "at": now_rfc3339
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(stale_reply.response.status(), StatusCode::CONFLICT);

    let missing_reply = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/direct/read",
            serde_json::to_vec(&json!({
                "schema_version": 1,
                "event_id": "ev-does-not-exist",
                "holder": "deputy-new",
                "generation": 2,
                "scope_revision": 1,
                "at": now_rfc3339
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(missing_reply.response.status(), StatusCode::NOT_FOUND);

    let ok_read = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/direct/read",
            serde_json::to_vec(&json!({
                "schema_version": 1,
                "event_id": "ev-direct-http-1",
                "holder": "deputy-new",
                "generation": 2,
                "scope_revision": 1,
                "at": now_rfc3339
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(ok_read.response.status(), StatusCode::OK);
    let ok_json: Value = serde_json::from_slice(ok_read.response.body()).unwrap();
    assert_eq!(ok_json["evidence"]["event_id"], "ev-direct-http-1");

    // 4. POST /api/v1/late-decision/direct/handoff -> 200 OK closure_applied=false.
    let ho_reply = service
        .handle(f.request(
            "POST",
            "/api/v1/late-decision/direct/handoff",
            serde_json::to_vec(&json!({
                "schema_version": 1,
                "refusal_event_id": "ev-direct-http-1",
                "handoff_event_id": "ev-ho-http-1",
                "expected_revision": w2.revision,
                "holder": "deputy-new",
                "generation": 2,
                "scope_revision": 1,
                "at": now_rfc3339
            }))
            .unwrap(),
        ))
        .unwrap();
    assert_eq!(ho_reply.response.status(), StatusCode::OK);
    let ho_json: Value = serde_json::from_slice(ho_reply.response.body()).unwrap();
    assert_eq!(ho_json["closure_applied"], false);
    assert_eq!(ho_json["work_revision"], w2.revision + 1);

    service.close().unwrap();
}
