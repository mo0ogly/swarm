#![cfg(target_os = "linux")]
//! End-to-end CLI integration tests for `swarm-rust late-decision`
//! (`SWARM-APEX-HAMADA-R1` Lot 4: superseded refusals, controlled deputy read
//! and non-closing handoff, `P1-08-Hamada-R4` signed revocation orders, A4
//! common-window metrics, and symlink/isolation guards).

use base64::Engine as _;
use rusqlite::params;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use swarm_engine::{
    encode_planning_request, encode_request,
    late_decision_relay::{HybridSigningKey, REVOCATION_ORDER_SCHEMA_VERSION},
    LocalPrincipalIdentity, PinnedPrincipalKeyWire, PlanningRequest, Request,
    RevocationOrderEnvelope, RootStore, SignedRevocationOrder, SignedRevocationOrderWire,
    SupervisorIdentity, SystemEnvironment, Work, WorkEnvironment,
    LATE_DECISION_RELAY_DB_NAME,
};
use time::{Duration, OffsetDateTime};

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

fn fixture_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(swarm_engine::fixture_area()).expect("fixture dir");
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).expect("chmod 0700");
    dir
}

fn call_cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_swarm-rust"))
        .args(args)
        .arg("--root")
        .arg(root)
        .output()
        .expect("run swarm-rust")
}

fn write_json(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).expect("write json input");
    path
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
    let child = Command::new("/bin/true").spawn().expect("spawn /bin/true");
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
    let mut store = RootStore::initialize(root, &mut past_env).expect("init root");
    let created = store
        .execute_external(
            "",
            "work.create",
            &encode_request(&Request {
                schema_version: 1,
                event_id: format!("evt-create-{label}"),
                title: "Hamada CLI fixture".into(),
                objective: "Verify CLI surface for superseded refusal".into(),
                scope: "Isolated CLI fixture".into(),
                criteria: Some(vec!["Observable CLI state".into()]),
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
    let proposal_secret = "SECRET-LATE-PROPOSAL-EVIDENCE-CLI-991";
    let proposal_json = json!({
        "input_events": [format!("evt-enable-{label}")],
        "reason": proposal_secret,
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

    // Reconcile the departed superseded run so the durable refusal is stored natively.
    let err = store.reconcile_planning(&claim_old).err().expect("stale refusal");
    assert_eq!(err.code(), "stale_lease");
    let work = store.read_work(&created.id).unwrap();
    store.close().unwrap();
    (work, claim_old, proposal_secret.to_string())
}

#[test]
fn hamada_cli_superseded_list_read_handoff_and_guards() {
    let dir = fixture_dir();
    let (work, claim_id, secret) = seed_superseded_refusal(dir.path(), "cli1");
    let now = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // 1. Metadata-only list (must never disclose proposal bytes).
    let list_out = call_cli(dir.path(), &["late-decision", "list", &work.id, "--json"]);
    assert!(list_out.status.success(), "{}", String::from_utf8_lossy(&list_out.stderr));
    let list_stdout = String::from_utf8(list_out.stdout).unwrap();
    assert!(!list_stdout.contains(&secret), "list must never disclose evidence bytes");
    let list_json: Value = serde_json::from_str(&list_stdout).unwrap();
    assert_eq!(list_json["authority"], "native-planning-fence");
    assert_eq!(list_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["items"][0]["claim_id"], claim_id);
    assert_eq!(list_json["items"][0]["superseded_holder"], "holder-old");
    assert_eq!(list_json["items"][0]["observed_current_holder"], "deputy-new");

    // 2. Read as superseded holder refuses with stale_lease and discloses zero bytes.
    let stale_req = write_json(
        dir.path(),
        "read-stale.json",
        &json!({
            "schema_version": 1,
            "claim_id": claim_id,
            "holder": "holder-old",
            "generation": 1,
            "scope_revision": 1,
            "at": now,
        }),
    );
    let stale_out = call_cli(
        dir.path(),
        &["late-decision", "read", "--input", stale_req.to_str().unwrap(), "--json"],
    );
    assert!(!stale_out.status.success());
    assert!(!String::from_utf8_lossy(&stale_out.stdout).contains(&secret));
    assert!(!String::from_utf8_lossy(&stale_out.stderr).contains(&secret));
    assert!(String::from_utf8_lossy(&stale_out.stderr).contains("stale_lease"));

    // 3. Read as active deputy succeeds and returns verified artifact + evidence.
    let deputy_req = write_json(
        dir.path(),
        "read-deputy.json",
        &json!({
            "schema_version": 1,
            "claim_id": claim_id,
            "holder": "deputy-new",
            "generation": 2,
            "scope_revision": 1,
            "at": now,
        }),
    );
    let read_out = call_cli(
        dir.path(),
        &["late-decision", "read", "--input", deputy_req.to_str().unwrap(), "--json"],
    );
    assert!(read_out.status.success(), "{}", String::from_utf8_lossy(&read_out.stderr));
    let read_json: Value = serde_json::from_slice(&read_out.stdout).unwrap();
    assert_eq!(read_json["record"]["claim_id"], claim_id);
    assert!(read_json["evidence"]["proposal"].as_str().unwrap().contains(&secret));

    // 4. Non-closing handoff + idempotent replay + conflicting event_id refusal.
    let handoff_req = write_json(
        dir.path(),
        "handoff.json",
        &json!({
            "schema_version": 1,
            "claim_id": claim_id,
            "event_id": "handoff-cli-1",
            "expected_revision": work.revision,
            "holder": "deputy-new",
            "generation": 2,
            "scope_revision": 1,
            "at": now,
        }),
    );
    let handoff_out = call_cli(
        dir.path(),
        &["late-decision", "handoff", "--input", handoff_req.to_str().unwrap(), "--json"],
    );
    assert!(handoff_out.status.success(), "{}", String::from_utf8_lossy(&handoff_out.stderr));
    let handoff_json: Value = serde_json::from_slice(&handoff_out.stdout).unwrap();
    assert_eq!(handoff_json["closure_applied"], false);
    assert_eq!(handoff_json["work_revision"], work.revision + 1);
    assert_eq!(handoff_json["work"]["planning"]["scopes"][0]["state"], "ready");

    let replay_out = call_cli(
        dir.path(),
        &["late-decision", "handoff", "--input", handoff_req.to_str().unwrap(), "--json"],
    );
    assert!(replay_out.status.success());
    let replay_json: Value = serde_json::from_slice(&replay_out.stdout).unwrap();
    assert_eq!(replay_json["work_revision"], work.revision + 1);
    assert_eq!(
        replay_json["work"]["planning"]["inbox"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "handoff")
            .count(),
        1
    );

    // Conflicting reuse of the same event_id for a different command fails with event_conflict.
    let conflict_pause = write_json(
        dir.path(),
        "conflict-pause.json",
        &json!({
            "schema_version": 1,
            "event_id": "handoff-cli-1",
            "expected_revision": work.revision + 1,
            "reason": "Conflicting reuse of handoff event id"
        }),
    );
    let conflict_out = call_cli(
        dir.path(),
        &[
            "planning",
            "pause",
            &work.id,
            "--input",
            conflict_pause.to_str().unwrap(),
            "--json",
        ],
    );
    assert!(!conflict_out.status.success());
    assert!(String::from_utf8_lossy(&conflict_out.stderr).contains("event_conflict"));
}

#[test]
fn hamada_cli_r4_revocation_duplicate_policy_conflict_and_authority() {
    let dir = fixture_dir();
    assert!(call_cli(dir.path(), &["init", "--json"]).status.success());
    let relay_path = dir.path().join(".swarm").join(LATE_DECISION_RELAY_DB_NAME);

    // 1. Read-only show AND refused revocation-apply / relay-authority BEFORE
    //    initialization must NOT create the relay DB file.
    let show_scope_req = write_json(
        dir.path(),
        "scope-show.json",
        &json!({"schema_version": 1, "work_id": "work-r4", "scope_id": "root"}),
    );
    let pre_show = call_cli(
        dir.path(),
        &["late-decision", "relay-scope-show", "--input", show_scope_req.to_str().unwrap(), "--json"],
    );
    assert!(pre_show.status.success(), "{}", String::from_utf8_lossy(&pre_show.stderr));
    let pre_json: Value = serde_json::from_slice(&pre_show.stdout).unwrap();
    assert_eq!(pre_json["relay_initialized"], false);
    assert!(!relay_path.exists(), "read-only show must not create relay DB");

    // Build mandatory hybrid Ed25519 + ML-DSA-65 signing key for rev-auth.
    let auth_key = HybridSigningKey::from_master_seed(&[11u8; 32]);
    let auth_id = LocalPrincipalIdentity::new("rev-auth", auth_key.verifying_key()).unwrap();
    let auth_wire = PinnedPrincipalKeyWire::from_identity(&auth_id);

    let env_v1 = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-cli-1".into(),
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
    let signed_v1 = SignedRevocationOrder::sign(env_v1.clone(), &auth_key).unwrap();
    let order_v1_wire = SignedRevocationOrderWire::from_signed(&signed_v1);
    let apply_v1_req = write_json(
        dir.path(),
        "rev-apply-v1.json",
        &json!({
            "schema_version": 1,
            "received_at": "2026-12-27T10:01:00Z",
            "identities": [auth_wire],
            "order": order_v1_wire,
        }),
    );

    // Self-signed revocation-apply on uninitialized Root refuses WITHOUT creating relay DB.
    let pre_apply = call_cli(
        dir.path(),
        &["late-decision", "revocation-apply", "--input", apply_v1_req.to_str().unwrap(), "--json"],
    );
    assert!(!pre_apply.status.success());
    assert!(String::from_utf8_lossy(&pre_apply.stderr).contains("revocation-scope-not-found"));
    assert!(!relay_path.exists(), "refused revocation-apply must not create relay DB");

    let grant_req = write_json(
        dir.path(),
        "grant.json",
        &json!({
            "schema_version": 1,
            "action": "grant",
            "work_id": "work-r4",
            "scope_id": "root",
            "principal_id": "rev-auth",
            "granted_at": "2026-12-27T09:59:00Z",
        }),
    );
    let pre_grant = call_cli(
        dir.path(),
        &["late-decision", "relay-authority", "--input", grant_req.to_str().unwrap(), "--json"],
    );
    assert!(!pre_grant.status.success());
    assert!(!relay_path.exists(), "refused relay-authority grant must not create relay DB");

    // 2. Register scope mandate (holder-old, gen 1).
    let reg_req = write_json(
        dir.path(),
        "scope-reg.json",
        &json!({
            "schema_version": 1,
            "work_id": "work-r4",
            "scope_id": "root",
            "holder_principal_id": "holder-old",
            "generation": 1,
            "scope_revision": 1,
            "can_close": true,
        }),
    );
    let reg_out = call_cli(
        dir.path(),
        &["late-decision", "relay-scope-register", "--input", reg_req.to_str().unwrap(), "--json"],
    );
    assert!(reg_out.status.success(), "{}", String::from_utf8_lossy(&reg_out.stderr));
    assert!(relay_path.exists());

    // 3. Applying before authority grant must refuse without reserving order_id.
    let unauth_out = call_cli(
        dir.path(),
        &["late-decision", "revocation-apply", "--input", apply_v1_req.to_str().unwrap(), "--json"],
    );
    assert!(!unauth_out.status.success());
    assert!(String::from_utf8_lossy(&unauth_out.stderr).contains("revocation-authority-not-granted"));

    // 4. Grant revocation authority (first grant changed:true, idempotent re-grant changed:false),
    //    then apply delivery #1 and identical duplicate #2.
    let grant_out = call_cli(
        dir.path(),
        &["late-decision", "relay-authority", "--input", grant_req.to_str().unwrap(), "--json"],
    );
    assert!(grant_out.status.success());
    let grant_json: Value = serde_json::from_slice(&grant_out.stdout).unwrap();
    assert_eq!(grant_json["changed"], true);

    let regrant_out = call_cli(
        dir.path(),
        &["late-decision", "relay-authority", "--input", grant_req.to_str().unwrap(), "--json"],
    );
    assert!(regrant_out.status.success());
    let regrant_json: Value = serde_json::from_slice(&regrant_out.stdout).unwrap();
    assert_eq!(regrant_json["changed"], false);

    let deliv1 = call_cli(
        dir.path(),
        &["late-decision", "revocation-apply", "--input", apply_v1_req.to_str().unwrap(), "--json"],
    );
    assert!(deliv1.status.success(), "{}", String::from_utf8_lossy(&deliv1.stderr));
    let j1: Value = serde_json::from_slice(&deliv1.stdout).unwrap();
    assert_eq!(j1["conflict"], false);
    assert_eq!(j1["result"]["outcome"], "applied");
    assert_eq!(j1["result"]["mandate"]["generation"], 2);
    assert_eq!(j1["result"]["ack"]["delivery_seq"], 1);
    assert_eq!(j1["result"]["ack"]["is_duplicate"], false);
    let decision_id = j1["result"]["ack"]["decision_id"].as_str().unwrap().to_string();

    let apply_v1_dup_req = write_json(
        dir.path(),
        "rev-apply-v1-dup.json",
        &json!({
            "schema_version": 1,
            "received_at": "2026-12-27T10:02:00Z",
            "identities": [auth_wire],
            "order": order_v1_wire,
        }),
    );
    let deliv2 = call_cli(
        dir.path(),
        &["late-decision", "revocation-apply", "--input", apply_v1_dup_req.to_str().unwrap(), "--json"],
    );
    assert!(deliv2.status.success(), "{}", String::from_utf8_lossy(&deliv2.stderr));
    let j2: Value = serde_json::from_slice(&deliv2.stdout).unwrap();
    assert_eq!(j2["conflict"], false);
    assert_eq!(j2["result"]["outcome"], "duplicate");
    assert_eq!(j2["result"]["mandate"]["generation"], 2);
    assert_eq!(j2["result"]["ack"]["delivery_seq"], 2);
    assert_eq!(j2["result"]["ack"]["is_duplicate"], true);
    assert_eq!(j2["result"]["ack"]["decision_id"], decision_id);

    // 5. Same order_id with different policy_version -> explicit policy_version_conflict, gen stays 2.
    let mut env_v2 = env_v1;
    env_v2.policy_version = "policy-v2".into();
    let signed_v2 = SignedRevocationOrder::sign(env_v2, &auth_key).unwrap();
    let order_v2_wire = SignedRevocationOrderWire::from_signed(&signed_v2);
    let apply_v2_req = write_json(
        dir.path(),
        "rev-apply-v2.json",
        &json!({
            "schema_version": 1,
            "received_at": "2026-12-27T10:03:00Z",
            "identities": [auth_wire],
            "order": order_v2_wire,
        }),
    );
    let conflict_out = call_cli(
        dir.path(),
        &["late-decision", "revocation-apply", "--input", apply_v2_req.to_str().unwrap(), "--json"],
    );
    assert!(conflict_out.status.success());
    let jc: Value = serde_json::from_slice(&conflict_out.stdout).unwrap();
    assert_eq!(jc["conflict"], true);
    assert_eq!(jc["result"]["outcome"], "policy_version_conflict");
    assert_eq!(jc["result"]["recorded_policy_version"], "policy-v1");
    assert_eq!(jc["result"]["incoming_policy_version"], "policy-v2");
    assert_eq!(jc["result"]["current_generation"], 2);

    // 6. Inspect via revocation-show and revoke authority cleanly.
    let show_rev_req = write_json(
        dir.path(),
        "rev-show.json",
        &json!({"schema_version": 1, "order_id": "rev-order-cli-1"}),
    );
    let show_rev = call_cli(
        dir.path(),
        &["late-decision", "revocation-show", "--input", show_rev_req.to_str().unwrap(), "--json"],
    );
    assert!(show_rev.status.success());
    let jr: Value = serde_json::from_slice(&show_rev.stdout).unwrap();
    assert_eq!(jr["relay_initialized"], true);
    assert_eq!(jr["acknowledgements"].as_array().unwrap().len(), 2);
    assert_eq!(jr["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(jr["conflicts"][0]["conflict_kind"], "policy_version_conflict");

    let revoke_req = write_json(
        dir.path(),
        "revoke.json",
        &json!({
            "schema_version": 1,
            "action": "revoke",
            "work_id": "work-r4",
            "scope_id": "root",
            "principal_id": "rev-auth",
        }),
    );
    let revoke_out = call_cli(
        dir.path(),
        &["late-decision", "relay-authority", "--input", revoke_req.to_str().unwrap(), "--json"],
    );
    assert!(revoke_out.status.success());
    let jrev: Value = serde_json::from_slice(&revoke_out.stdout).unwrap();
    assert_eq!(jrev["changed"], true);
    assert!(jrev["revocation_authorities"].as_array().unwrap().is_empty());
}

#[test]
fn hamada_cli_a4_metrics_uninitialized_undefined_ratio_and_inverted_window() {
    let dir = fixture_dir();
    assert!(call_cli(dir.path(), &["init", "--json"]).status.success());
    let relay_path = dir.path().join(".swarm").join(LATE_DECISION_RELAY_DB_NAME);

    // Inverted window fails even before relay store exists.
    let bad_req = write_json(
        dir.path(),
        "metrics-bad.json",
        &json!({
            "schema_version": 1,
            "window_start": "2026-12-28T00:00:00Z",
            "window_end": "2026-12-27T00:00:00Z",
        }),
    );
    let bad_out = call_cli(
        dir.path(),
        &["late-decision", "relay-metrics", "--input", bad_req.to_str().unwrap(), "--json"],
    );
    assert!(!bad_out.status.success());
    assert!(String::from_utf8_lossy(&bad_out.stderr).contains("metrics-window-inverted"));
    assert!(!relay_path.exists());

    // Valid window before initialization returns relay_initialized: false, metrics: null.
    let ok_req = write_json(
        dir.path(),
        "metrics-ok.json",
        &json!({
            "schema_version": 1,
            "window_start": "2026-12-27T00:00:00Z",
            "window_end": "2026-12-28T00:00:00Z",
        }),
    );
    let uninit = call_cli(
        dir.path(),
        &["late-decision", "relay-metrics", "--input", ok_req.to_str().unwrap(), "--json"],
    );
    assert!(uninit.status.success());
    let ju: Value = serde_json::from_slice(&uninit.stdout).unwrap();
    assert_eq!(ju["relay_initialized"], false);
    assert!(ju["metrics"].is_null());
    assert!(!relay_path.exists());

    // After initializing with 0 evaluated proposals, stale_ratio MUST be null (never 0.0).
    let reg_req = write_json(
        dir.path(),
        "reg.json",
        &json!({
            "schema_version": 1,
            "work_id": "work-m",
            "scope_id": "root",
            "holder_principal_id": "holder-a",
            "generation": 1,
            "scope_revision": 1,
            "can_close": true,
        }),
    );
    assert!(call_cli(
        dir.path(),
        &["late-decision", "relay-scope-register", "--input", reg_req.to_str().unwrap(), "--json"],
    )
    .status
    .success());
    let m_out = call_cli(
        dir.path(),
        &["late-decision", "relay-metrics", "--input", ok_req.to_str().unwrap(), "--json"],
    );
    assert!(m_out.status.success());
    let jm: Value = serde_json::from_slice(&m_out.stdout).unwrap();
    assert_eq!(jm["relay_initialized"], true);
    assert_eq!(jm["authority"], "local-hybrid-ed25519-ml-dsa-65");
    assert_eq!(jm["metrics"]["stale_proposals"]["distinct_evaluated"], 0);
    assert!(jm["metrics"]["stale_proposals"]["stale_ratio"].is_null());

    // Mandatory hybrid guard on CLI revocation-apply: classical Ed25519-only (32B/64B),
    // ML-DSA-65-only (1952B/3309B), and degraded (1000B/256B) wire keys/signatures MUST
    // be refused with zero state change, including a valid 1984B hybrid key paired with
    // single-algorithm or degraded signatures.
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let valid_hybrid_key_b64 = b64(&HybridSigningKey::from_master_seed(&[41u8; 32])
        .verifying_key()
        .to_bytes());
    for (name, key_b64, sig_b64, expected_code) in [
        (
            "classical-ed25519-key",
            b64(&[0x11u8; 32]),
            b64(&[0x44u8; 64]),
            "local-hybrid-single-algorithm-refused",
        ),
        (
            "mldsa65-only-key",
            b64(&[0x22u8; 1952]),
            b64(&[0x55u8; 3309]),
            "local-hybrid-single-algorithm-refused",
        ),
        (
            "degraded-truncated-key",
            b64(&[0x33u8; 1000]),
            b64(&[0x66u8; 256]),
            "identity-key-invalid",
        ),
        (
            "valid-hybrid-key-classical-sig",
            valid_hybrid_key_b64.clone(),
            b64(&[0x44u8; 64]),
            "local-hybrid-single-algorithm-refused",
        ),
        (
            "valid-hybrid-key-mldsa65-only-sig",
            valid_hybrid_key_b64.clone(),
            b64(&[0x55u8; 3309]),
            "local-hybrid-single-algorithm-refused",
        ),
        (
            "valid-hybrid-key-degraded-sig",
            valid_hybrid_key_b64,
            b64(&[0x66u8; 256]),
            "revocation-signature-length-invalid",
        ),
    ] {
        let bad_req = write_json(
            dir.path(),
            &format!("rev-bad-{name}.json"),
            &json!({
                "schema_version": 1,
                "received_at": "2026-12-28T10:01:00Z",
                "identities": [{"principal_id": "rev-auth", "verifying_key_base64": key_b64}],
                "order": {
                    "envelope": {
                        "schema_version": 1,
                        "order_id": format!("rev-cli-bad-{name}"),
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
                    "signature_base64": sig_b64
                }
            }),
        );
        let bad_out = call_cli(
            dir.path(),
            &["late-decision", "revocation-apply", "--input", bad_req.to_str().unwrap(), "--json"],
        );
        assert!(!bad_out.status.success(), "CLI must refuse {name}");
        let stderr = String::from_utf8_lossy(&bad_out.stderr);
        assert!(
            stderr.contains(expected_code),
            "CLI refusal {name} expected {expected_code}, got: {stderr}"
        );
    }

    // Verify generation stayed at 1 with zero mutation after all refused attempts.
    let show_m_req = write_json(
        dir.path(),
        "scope-show-m.json",
        &json!({"schema_version": 1, "work_id": "work-m", "scope_id": "root"}),
    );
    let show_m = call_cli(
        dir.path(),
        &["late-decision", "relay-scope-show", "--input", show_m_req.to_str().unwrap(), "--json"],
    );
    assert!(show_m.status.success(), "{}", String::from_utf8_lossy(&show_m.stderr));
    let jm_scope: Value = serde_json::from_slice(&show_m.stdout).unwrap();
    assert_eq!(jm_scope["mandate"]["generation"], 1);
    assert_eq!(jm_scope["mandate"]["holder_principal_id"], "holder-a");
}

#[test]
fn hamada_cli_refuses_symlink_relay_path_without_following() {
    let dir = fixture_dir();
    assert!(call_cli(dir.path(), &["init", "--json"]).status.success());
    let outside_target = dir.path().join("outside-target.sqlite3");
    let relay_path = dir.path().join(".swarm").join(LATE_DECISION_RELAY_DB_NAME);
    symlink(&outside_target, &relay_path).expect("create symlink");

    let show_req = write_json(
        dir.path(),
        "scope-show-sym.json",
        &json!({"schema_version": 1, "work_id": "work-s", "scope_id": "root"}),
    );
    let out = call_cli(
        dir.path(),
        &["late-decision", "relay-scope-show", "--input", show_req.to_str().unwrap(), "--json"],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("late-decision-relay-path-invalid"));
    assert!(!outside_target.exists(), "symlink target must never be created");
}

#[test]
fn hamada_cli_direct_list_events_read_and_non_closing_handoff() {
    let dir = fixture_dir();
    let mut store = RootStore::initialize(dir.path(), &mut SystemEnvironment).unwrap();
    let created = store
        .execute_external(
            "",
            "work.create",
            br#"{"schema_version":1,"event_id":"ev-create-d2","expected_revision":0,"title":"LD12 CLI","objective":"Direct refusal CLI","scope":"Root","criteria":["PQ"]}"#,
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
                event_id: "ev-enable-d2".into(),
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
                event_id: "ev-claim-old-d2".into(),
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
                event_id: "ev-claim-deputy-d2".into(),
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
        event_id: "ev-direct-cli-1".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "holder-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_id]),
        operations: Some(vec![]),
        reason: "Late direct CLI proposal".into(),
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
    // Repeat once to produce replay_refused audit entry.
    assert_eq!(
        store
            .execute_external(&created.id, "planning.decide", &late_raw, &mut SystemEnvironment)
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );
    store.close().unwrap();

    // 1. direct-list returns metadata only.
    let list_out = call_cli(
        dir.path(),
        &["late-decision", "direct-list", &created.id, "--json"],
    );
    assert!(list_out.status.success(), "{}", String::from_utf8_lossy(&list_out.stderr));
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(list_json["items"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["items"][0]["event_id"], "ev-direct-cli-1");
    assert_eq!(list_json["items"][0]["replay_count"], 1);
    assert!(list_json["items"][0].get("diagnostic_json").is_none());

    // 2. direct-events returns [recorded, replay_refused].
    let ev_out = call_cli(
        dir.path(),
        &["late-decision", "direct-events", "ev-direct-cli-1", "--json"],
    );
    assert!(ev_out.status.success(), "{}", String::from_utf8_lossy(&ev_out.stderr));
    let ev_json: Value = serde_json::from_slice(&ev_out.stdout).unwrap();
    let evs = ev_json["events"].as_array().unwrap();
    assert_eq!(evs.len(), 2);
    assert_eq!(evs[0]["disposition"], "recorded");
    assert_eq!(evs[1]["disposition"], "replay_refused");

    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // 3. direct-read refused for superseded old holder.
    let stale_read_req = write_json(
        dir.path(),
        "direct-read-stale.json",
        &json!({
            "schema_version": 1,
            "event_id": "ev-direct-cli-1",
            "holder": "holder-old",
            "generation": 1,
            "scope_revision": 1,
            "at": now_rfc3339
        }),
    );
    let stale_out = call_cli(
        dir.path(),
        &["late-decision", "direct-read", "--input", stale_read_req.to_str().unwrap(), "--json"],
    );
    assert!(!stale_out.status.success());
    assert!(String::from_utf8_lossy(&stale_out.stderr).contains("stale_lease"));

    // 4. direct-read succeeds for active deputy.
    let deputy_read_req = write_json(
        dir.path(),
        "direct-read-deputy.json",
        &json!({
            "schema_version": 1,
            "event_id": "ev-direct-cli-1",
            "holder": "deputy-new",
            "generation": 2,
            "scope_revision": 1,
            "at": now_rfc3339
        }),
    );
    let read_out = call_cli(
        dir.path(),
        &["late-decision", "direct-read", "--input", deputy_read_req.to_str().unwrap(), "--json"],
    );
    assert!(read_out.status.success(), "{}", String::from_utf8_lossy(&read_out.stderr));
    let read_json: Value = serde_json::from_slice(&read_out.stdout).unwrap();
    assert_eq!(read_json["evidence"]["event_id"], "ev-direct-cli-1");

    // 5. direct-handoff succeeds without closing scope.
    let ho_req = write_json(
        dir.path(),
        "direct-ho.json",
        &json!({
            "schema_version": 1,
            "refusal_event_id": "ev-direct-cli-1",
            "handoff_event_id": "ev-ho-cli-1",
            "expected_revision": w2.revision,
            "holder": "deputy-new",
            "generation": 2,
            "scope_revision": 1,
            "at": now_rfc3339
        }),
    );
    let ho_out = call_cli(
        dir.path(),
        &["late-decision", "direct-handoff", "--input", ho_req.to_str().unwrap(), "--json"],
    );
    assert!(ho_out.status.success(), "{}", String::from_utf8_lossy(&ho_out.stderr));
    let ho_json: Value = serde_json::from_slice(&ho_out.stdout).unwrap();
    assert_eq!(ho_json["closure_applied"], false);
    assert_eq!(ho_json["work_revision"], w2.revision + 1);
}
