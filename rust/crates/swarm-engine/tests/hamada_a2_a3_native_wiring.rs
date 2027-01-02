//! End-to-end verification of `SWARM-APEX-HAMADA-R1` Lot 2 (A2/A3 real native
//! planner consumer wiring in `planning_native.rs` / `planning_rejection_feedback.rs`).
//!
//! Covers:
//! 1. Healthy control (current-owner business refusal produces `planning.rejected`
//!    and reconciles cleanly) vs superseded-owner refusal (`reconcile_planning`
//!    preserves a single immutable `.swarm/planning-superseded-refusal-{sha256}.json`
//!    artifact and `native_planning_superseded_refusals` row without mutating or
//!    closing `Work`, reconciles without `planning-rejection-feedback-missing`,
//!    restricts `read_superseded_planning_refusal` to the active scope holder via
//!    `observe_work_planning_fence`, and detects artifact tampering).
//! 2. Independent deputy inbox handoff (`deliver_superseded_refusal_handoff`)
//!    without closing the scope or re-emitting the refused decision, idempotent
//!    replay, conflict detection on modified `event_id` reuse, and real native
//!    context report verification via `read_planning_report`.
//! 3. Full bridge from `RootStore` into `LateDecisionRelayStore` paired with an
//!    R4 signed revocation order (`apply_revocation_order` + `bridge_superseded_planning_refusal_to_relay`),
//!    verifying single logical `piece_id` across repeated presentation, zero
//!    closures on an independent `BusinessRecipient`, deputy signed `Ed25519 + ML-DSA-65` receipt,
//!    and A4 common-window metrics.
//! 4. Legacy terminal-only `Phase::Refused` regression: absence from both
//!    `events(kind='planning.rejected')` and `native_planning_superseded_refusals`
//!    still refuses explicitly with `planning-rejection-feedback-missing`.

#![cfg(target_os = "linux")]

use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};
use swarm_engine::{
    encode_planning_request, encode_request, read_planning_report, sha3_512_hex,
    BusinessRecipient, DecisionProposalEnvelope, DeputyReceiptEnvelope, EvidenceReadEnvelope,
    LateDecisionRelayStore, LocalIdentityRegistry, LocalPrincipalIdentity, PlanningRequest,
    ProposalAction, ProposalOutcome, RefusalReason, Request, RevocationOrderEnvelope,
    RevocationOutcome, RootStore, SignedDecisionProposal, SignedDeputyReceipt, SignedReadRequest,
    SignedRevocationOrder, SupervisorIdentity, SystemEnvironment, Work, WorkEnvironment,
    PROPOSAL_ENVELOPE_SCHEMA_VERSION, REVOCATION_ORDER_SCHEMA_VERSION,
};
use swarm_engine::HybridSigningKey as SigningKey;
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

#[derive(Default)]
struct IndependentRecipient {
    closures: usize,
}

impl BusinessRecipient for IndependentRecipient {
    fn apply_scope_closure(
        &mut self,
        _work_id: &str,
        _scope_id: &str,
        _proposal_id: &str,
        _generation: i64,
    ) -> Result<(), String> {
        self.closures += 1;
        Ok(())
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
    let child = Command::new("/bin/true")
        .spawn()
        .expect("spawn /bin/true for absent owner pid");
    let pid = i64::from(child.id());
    let status = child.wait_with_output().expect("reap /bin/true");
    assert!(status.status.success());
    pid
}

fn seed_departed_permitted_run(
    root: &Path,
    work_id: &str,
    scope_id: &str,
    claim_id: &str,
    holder: &str,
    generation: i64,
    scope_revision: i64,
    prepared_revision: i64,
    proposal_json: &str,
) -> Vec<u8> {
    let swarm_dir = root.join(".swarm");
    let db_path = swarm_dir.join("state.db");
    let dir_meta = fs::metadata(&swarm_dir).expect("stat .swarm");
    let db_meta = fs::metadata(&db_path).expect("stat state.db");
    let host = SupervisorIdentity::current()
        .expect("current host")
        .host()
        .to_string();
    let dead_pid = reaped_pid();
    let mut dead_child_pid = reaped_pid();
    if dead_child_pid == dead_pid {
        dead_child_pid = reaped_pid();
    }
    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .expect("format rfc3339");
    let future_rfc3339 = (OffsetDateTime::now_utc() + Duration::hours(1))
        .format(&time::format_description::well_known::Rfc3339)
        .expect("format future rfc3339");

    let conn = rusqlite::Connection::open(&db_path).expect("open fixture db");
    let (context_sha, workflow_sha): (String, String) = conn
        .query_row(
            "SELECT context_sha256, workflow_prompt_sha256 FROM native_planning_claims WHERE claim_id = ?1",
            [claim_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("load real native_planning_claims row");

    let settings_revision: i64 = 1;
    let host_scope = sha256_hex(b"fixture-host-scope");
    let prompt_sha = sha256_hex(b"fixture-prompt");
    let provider_digest = sha256_hex(b"fixture-provider");
    let decision_event = format!("planning-decision-{claim_id}");

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS native_planning_runs(claim_id TEXT PRIMARY KEY REFERENCES native_planning_claims(claim_id),work_id TEXT NOT NULL REFERENCES works(id),scope_id TEXT NOT NULL,holder TEXT NOT NULL,generation INTEGER NOT NULL CHECK(generation>0),scope_revision INTEGER NOT NULL CHECK(scope_revision>0),prepared_revision INTEGER NOT NULL CHECK(prepared_revision>0),settings_revision INTEGER NOT NULL CHECK(settings_revision>0),owner_pid INTEGER NOT NULL CHECK(owner_pid>0),owner_stamp TEXT NOT NULL,owner_host TEXT NOT NULL,child_pid INTEGER,parent_pid INTEGER,group_id INTEGER,child_stamp TEXT,phase TEXT NOT NULL CHECK(phase IN ('claimed','registered','permitted','applied','refused','unresolved')),permission INTEGER NOT NULL CHECK(permission IN (0,1)),host_scope TEXT NOT NULL,preflight_until TEXT NOT NULL,context_sha256 TEXT NOT NULL,workflow_prompt_sha256 TEXT NOT NULL,prompt_sha256 TEXT NOT NULL,provider_digest TEXT NOT NULL,directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,decision_event TEXT NOT NULL UNIQUE,prepared_at TEXT NOT NULL,receipt_sha256 TEXT,applied_revision INTEGER,refusal_code TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS native_planning_live_scope ON native_planning_runs(work_id,scope_id) WHERE phase IN ('claimed','registered','permitted','unresolved');
         CREATE TABLE IF NOT EXISTS native_planning_run_bindings(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),schema_version INTEGER NOT NULL CHECK(schema_version=1),directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,database_device TEXT NOT NULL,database_inode TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS native_planning_usage(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),quality TEXT NOT NULL CHECK(quality IN ('not_reported','observed','invalid','incomplete')),input_tokens INTEGER,output_tokens INTEGER,cache_read_input_tokens INTEGER,cache_creation_input_tokens INTEGER,cached_input_tokens INTEGER,provider_reported_cost_usd REAL,source TEXT,at TEXT,reported_model TEXT,model_source TEXT,model_at TEXT);",
    )
    .expect("ensure native planning tables");

    conn.execute(
        "INSERT INTO native_planning_runs VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'100001',?10,?11,?9,?11,'100002','permitted',1,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,NULL,NULL,NULL)",
        params![
            claim_id,
            work_id,
            scope_id,
            holder,
            generation,
            scope_revision,
            prepared_revision,
            settings_revision,
            dead_pid,
            host,
            dead_child_pid,
            host_scope,
            future_rfc3339,
            context_sha,
            workflow_sha,
            prompt_sha,
            provider_digest,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            decision_event,
            now_rfc3339,
        ],
    )
    .expect("insert permitted native planning run");

    conn.execute(
        "INSERT INTO native_planning_run_bindings VALUES (?1,1,?2,?3,?4,?5)",
        params![
            claim_id,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            db_meta.dev().to_string(),
            db_meta.ino().to_string(),
        ],
    )
    .expect("insert run binding");

    let receipt = json!({
        "schema_version": 1,
        "run": {
            "claim_id": claim_id,
            "work_id": work_id,
            "scope_id": scope_id,
            "holder": holder,
            "generation": generation,
            "scope_revision": scope_revision,
            "prepared_revision": prepared_revision,
            "settings_revision": settings_revision,
            "owner_pid": dead_pid,
            "owner_stamp": "100001",
            "owner_host": host,
            "child_pid": dead_child_pid,
            "parent_pid": dead_pid,
            "group_id": dead_child_pid,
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
            "claim_id": claim_id,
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

    let body = serde_json::to_vec(&receipt).expect("encode receipt json");
    let frame = encode_sr1_receipt(&body);
    let receipt_file: PathBuf = swarm_dir.join(format!(
        "native-planning-{}.receipt",
        sha256_hex(claim_id.as_bytes())
    ));
    fs::write(&receipt_file, frame).expect("write SR1 receipt");
    body
}

fn setup_relayed_native_root(
    tmp: &tempfile::TempDir,
    label: &str,
) -> (RootStore, Work, String, String) {
    let mut past_env = FixedClockEnv {
        now: (OffsetDateTime::now_utc() - Duration::minutes(10))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        counter: 0,
    };
    let mut store = RootStore::initialize(tmp.path(), &mut past_env).expect("init root store");

    let created = store
        .execute_external(
            "",
            "work.create",
            &encode_request(&Request {
                schema_version: 1,
                event_id: format!("evt-create-{label}"),
                title: "Hamada A2/A3 native wiring".into(),
                objective: "Keep superseded refusal durable and readable by deputy".into(),
                scope: "SOC incident fixture".into(),
                criteria: Some(vec!["SOC evidence preserved".into()]),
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

    let proposal = json!({
        "input_events": [format!("evt-enable-{label}")],
        "reason": "Late closure proposal from holder-old carrying fresh SOC evidence log-9841",
        "operations": []
    })
    .to_string();

    // Deputy takes over generation 2 under the default 300s lease policy.
    let relayed = store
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

    seed_departed_permitted_run(
        tmp.path(),
        &created.id,
        "root",
        &claim_old,
        "holder-old",
        1,
        1,
        claimed_old.revision,
        &proposal,
    );

    let persisted_relayed = store.read_work(&created.id).unwrap();
    let scope = &persisted_relayed.planning.as_ref().unwrap().scopes.as_ref().unwrap()[0];
    assert_eq!(scope.generation, 2);
    assert_eq!(scope.holder, "deputy-new");
    let _ = relayed;
    (store, persisted_relayed, claim_old, proposal)
}

#[test]
fn hamada_a2_a3_superseded_refusal_reconciles_preserves_single_piece_and_forbids_old_holder_read() {
    // 0. Healthy control: current-owner business refusal still stages `planning.rejected` on Work
    //    and reconciles cleanly without regressing existing current-owner behavior.
    {
        let ctrl_tmp = tempfile::tempdir().expect("control temp dir");
        let mut ctrl_store =
            RootStore::initialize(ctrl_tmp.path(), &mut SystemEnvironment).expect("init control");
        let created = ctrl_store
            .execute_external(
                "",
                "work.create",
                &encode_request(&Request {
                    schema_version: 1,
                    event_id: "evt-create-ctrl".into(),
                    title: "Control".into(),
                    objective: "Current owner business refusal control".into(),
                    scope: "SOC control".into(),
                    criteria: Some(vec!["Valid req".into()]),
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let enabled = ctrl_store
            .execute_external(
                &created.id,
                "planning.enable",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "evt-enable-ctrl".into(),
                    expected_revision: created.revision,
                    max_tasks: 4,
                    max_decisions: 4,
                    max_activations: 6,
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let claimed = ctrl_store
            .execute_external(
                &created.id,
                "planning.claim",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "claim-ctrl".into(),
                    expected_revision: enabled.revision,
                    scope: "root".into(),
                    scope_revision: 1,
                    holder: "holder-current".into(),
                    lease_seconds: 300,
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let bad_proposal = json!({
            "input_events": ["evt-enable-ctrl"],
            "reason": "Invalid requirement ref",
            "operations": [{
                "kind": "task",
                "id": "t-bad",
                "title": "Bad",
                "requirements": ["req-999"],
                "deliverable": "none",
                "criteria": ["none"]
            }]
        })
        .to_string();
        seed_departed_permitted_run(
            ctrl_tmp.path(),
            &created.id,
            "root",
            "claim-ctrl",
            "holder-current",
            1,
            1,
            claimed.revision,
            &bad_proposal,
        );
        let first_err = ctrl_store.reconcile_planning("claim-ctrl").err().unwrap();
        assert_eq!(first_err.code(), "work-state-preserved");
        let after_ctrl = ctrl_store.read_work(&created.id).unwrap();
        assert!(after_ctrl
            .planning
            .as_ref()
            .unwrap()
            .inbox
            .as_ref()
            .unwrap()
            .iter()
            .any(|e| e.kind == "planning_rejected"));
        let second_err = ctrl_store.reconcile_planning("claim-ctrl").err().unwrap();
        assert_eq!(second_err.code(), "planning-receipt-business-refused");
    }

    // 1. Superseded-owner refusal: 1st reconcile refuses stale_lease, mutates ZERO Work state,
    //    stages ZERO planning.rejected event, and persists ONE logical artifact + auxiliary row.
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let (mut store, before_work, claim_old, proposal) = setup_relayed_native_root(&tmp, "core");

    let first_err = store
        .reconcile_planning(&claim_old)
        .err()
        .expect("must refuse stale holder");
    assert_eq!(first_err.code(), "stale_lease");
    assert_eq!(store.read_work(&before_work.id).unwrap(), before_work);

    // 2. 2nd reconcile: previously failed with `planning-rejection-feedback-missing`!
    //    Now verifies the persisted superseded-refusal record & artifact and returns
    //    `planning-receipt-business-refused` with zero Work mutation and zero duplicate file.
    let second_err = store
        .reconcile_planning(&claim_old)
        .err()
        .expect("must stay refused on replay");
    assert_eq!(second_err.code(), "planning-receipt-business-refused");
    assert_eq!(store.read_work(&before_work.id).unwrap(), before_work);

    let superseded_files: Vec<_> = fs::read_dir(tmp.path().join(".swarm"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("planning-superseded-refusal-")
        })
        .collect();
    assert_eq!(superseded_files.len(), 1, "exactly one logical artifact file");

    // 3. Access-controlled read (`read_superseded_planning_refusal`):
    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let expired_rfc3339 = (OffsetDateTime::now_utc() + Duration::hours(2))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // 3a. Superseded old holder MUST be refused (`stale_lease`, 0 bytes disclosed).
    let old_err = store
        .read_superseded_planning_refusal(&claim_old, "holder-old", 1, 1, &now_rfc3339)
        .err()
        .unwrap();
    assert_eq!(old_err.code(), "stale_lease");

    // 3b. Outsider MUST be refused (`stale_lease`).
    let outsider_err = store
        .read_superseded_planning_refusal(&claim_old, "outsider-bob", 2, 1, &now_rfc3339)
        .err()
        .unwrap();
    assert_eq!(outsider_err.code(), "stale_lease");

    // 3c. Deputy with wrong scope_revision MUST be refused (`revision_conflict`).
    let rev_err = store
        .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 99, &now_rfc3339)
        .err()
        .unwrap();
    assert_eq!(rev_err.code(), "revision_conflict");

    // 3d. Deputy after lease expiry MUST be refused (`stale_lease`).
    let exp_err = store
        .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &expired_rfc3339)
        .err()
        .unwrap();
    assert_eq!(exp_err.code(), "stale_lease");

    // 3e. Authorized current deputy reads exact verified artifact + SHA-256 + SHA3-512.
    let read = store
        .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
        .expect("authorized deputy reads superseded refusal evidence");
    assert_eq!(read.record.claim_id, claim_old);
    assert_eq!(read.record.superseded_holder, "holder-old");
    assert_eq!(read.record.superseded_generation, 1);
    assert_eq!(read.record.observed_current_holder, "deputy-new");
    assert_eq!(read.record.observed_current_generation, 2);
    assert_eq!(read.record.reason_code, "stale_lease");
    assert_eq!(sha256_hex(&read.evidence_bytes), read.record.artifact_sha256);
    assert_eq!(sha3_512_hex(&read.evidence_bytes), read.record.evidence_sha3_512);
    assert_eq!(read.artifact.path, format!(".swarm/{}", read.record.artifact_name));
    let parsed: serde_json::Value = serde_json::from_slice(&read.evidence_bytes).unwrap();
    assert_eq!(parsed["proposal"].as_str(), Some(proposal.as_str()));

    // 4. Tamper detection: corrupting the artifact on disk causes BOTH reconcile and deputy read
    //    to refuse with `planning-rejection-artifact-conflict`; restoring original bytes recovers.
    let artifact_disk = tmp.path().join(".swarm").join(&read.record.artifact_name);
    let original_bytes = fs::read(&artifact_disk).unwrap();
    fs::write(&artifact_disk, b"{\"tampered\":true}").unwrap();
    assert_eq!(
        store.reconcile_planning(&claim_old).err().unwrap().code(),
        "planning-rejection-artifact-conflict"
    );
    assert_eq!(
        store
            .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
            .err()
            .unwrap()
            .code(),
        "planning-rejection-artifact-conflict"
    );
    fs::write(&artifact_disk, &original_bytes).unwrap();
    assert_eq!(
        store.reconcile_planning(&claim_old).err().unwrap().code(),
        "planning-receipt-business-refused"
    );
    assert_eq!(
        store
            .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
            .unwrap()
            .evidence_bytes,
        original_bytes
    );
}

#[test]
fn hamada_a3_superseded_refusal_handoff_delivers_once_and_projects_in_deputy_context() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let (mut store, before_work, claim_old, proposal) = setup_relayed_native_root(&tmp, "handoff");

    assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "stale_lease");
    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // Unauthorized holder cannot deliver the handoff into the deputy's inbox.
    let unauth_err = store
        .deliver_superseded_refusal_handoff(
            &claim_old,
            "evt-handoff-1",
            before_work.revision,
            "holder-old",
            1,
            1,
            &now_rfc3339,
        )
        .err()
        .unwrap();
    assert_eq!(unauth_err.code(), "stale_lease");
    assert_eq!(store.read_work(&before_work.id).unwrap(), before_work);

    // Authorized deputy delivers the handoff once WITHOUT closing the scope or re-emitting decision.
    let handed = store
        .deliver_superseded_refusal_handoff(
            &claim_old,
            "evt-handoff-1",
            before_work.revision,
            "deputy-new",
            2,
            1,
            &now_rfc3339,
        )
        .expect("authorized deputy handoff");
    assert_eq!(handed.revision, before_work.revision + 1);
    let planning = handed.planning.as_ref().unwrap();
    assert_eq!(planning.decisions, 0);
    let scope = &planning.scopes.as_ref().unwrap()[0];
    assert_eq!(scope.state, "ready");
    assert_eq!(scope.generation, 2);
    assert_eq!(scope.holder, "deputy-new");

    let inbox = planning.inbox.as_ref().unwrap();
    let handoff_events: Vec<_> = inbox.iter().filter(|e| e.id == "evt-handoff-1").collect();
    assert_eq!(handoff_events.len(), 1);
    assert_eq!(handoff_events[0].kind, "handoff");

    // Exact replay of the same handoff event returns existing Work with ZERO duplicate inbox event.
    let replayed = store
        .deliver_superseded_refusal_handoff(
            &claim_old,
            "evt-handoff-1",
            before_work.revision,
            "deputy-new",
            2,
            1,
            &now_rfc3339,
        )
        .expect("idempotent replay of handoff");
    assert_eq!(replayed.revision, handed.revision);
    assert_eq!(
        replayed.planning.as_ref().unwrap().inbox.as_ref().unwrap().len(),
        inbox.len()
    );

    // Reusing an existing event_id with a different command/payload refuses explicitly.
    let conflict_err = store
        .deliver_superseded_refusal_handoff(
            &claim_old,
            "evt-enable-handoff",
            handed.revision,
            "deputy-new",
            2,
            1,
            &now_rfc3339,
        )
        .err()
        .expect("conflicting event_id must refuse");
    assert_eq!(conflict_err.code(), "event_conflict");

    // Real native context report reader verifies the handed-over artifact bytes and SHA-256.
    let report = read_planning_report(tmp.path(), handoff_events[0], Some(1024 * 1024))
        .expect("read_planning_report")
        .expect("handoff report present");
    assert_eq!(report.event_id, "evt-handoff-1");
    assert!(report.text.contains("log-9841"));
    let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
    assert_eq!(parsed["proposal"].as_str(), Some(proposal.as_str()));
}

#[test]
fn hamada_a2_a3_a4_native_superseded_refusal_bridges_to_late_decision_relay_store() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let (mut store, before_work, claim_old, _) = setup_relayed_native_root(&tmp, "bridge");
    assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "stale_lease");

    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let read = store
        .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
        .unwrap();

    // Setup LateDecisionRelayStore with mandatory hybrid Ed25519 + ML-DSA-65 local keys and apply an R4 signed revocation order
    // (gen 1 -> 2) matching the native relay.
    let old_key = SigningKey::from_master_seed(&[11u8; 32]);
    let deputy_key = SigningKey::from_master_seed(&[22u8; 32]);
    let auth_key = SigningKey::from_master_seed(&[55u8; 32]);
    let mut registry = LocalIdentityRegistry::new();
    registry
        .register(LocalPrincipalIdentity::new("holder-old", old_key.verifying_key()).unwrap())
        .unwrap();
    registry
        .register(LocalPrincipalIdentity::new("deputy-new", deputy_key.verifying_key()).unwrap())
        .unwrap();
    registry
        .register(LocalPrincipalIdentity::new("revocation-auth", auth_key.verifying_key()).unwrap())
        .unwrap();

    let relay_path = tmp.path().join("relay.sqlite3");
    let mut relay = LateDecisionRelayStore::open(&relay_path).unwrap();
    relay
        .register_scope(&before_work.id, "root", "holder-old", 1, 1, true)
        .unwrap();
    relay
        .grant_revocation_authority(
            &before_work.id,
            "root",
            "revocation-auth",
            "2026-12-26T10:00:00Z",
        )
        .unwrap();
    let rev_order = SignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
            order_id: "rev-native-bridge-01".into(),
            work_id: before_work.id.clone(),
            scope_id: "root".into(),
            authority_principal_id: "revocation-auth".into(),
            policy_version: "policy-v1".into(),
            expected_current_generation: 1,
            deputy_principal_id: "deputy-new".into(),
            deputy_can_close: true,
            extra_authorized_readers: vec![],
            issued_at: "2026-12-26T10:01:00Z".into(),
        },
        &auth_key,
    )
    .unwrap();
    assert!(matches!(
        relay
            .apply_revocation_order(&rev_order, "2026-12-26T10:01:05Z", &registry)
            .unwrap(),
        RevocationOutcome::Applied { .. }
    ));

    let mut recipient = IndependentRecipient::default();
    let expires_at = (OffsetDateTime::now_utc() + Duration::hours(2))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();

    // Mismatched evidence_digest must be refused before invoking LateDecisionRelayStore.
    let bad_proposal = SignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
            proposal_id: "prop-native-bad-digest".into(),
            work_id: before_work.id.clone(),
            scope_id: "root".into(),
            author_principal_id: "holder-old".into(),
            generation: 1,
            scope_revision: 1,
            action: ProposalAction::CloseScope,
            evidence_digest: sha3_512_hex(b"wrong-bytes"),
            expires_at: expires_at.clone(),
            reason: "Mismatched digest".into(),
        },
        &old_key,
    )
    .unwrap();
    assert_eq!(
        store
            .bridge_superseded_planning_refusal_to_relay(
                &claim_old,
                &mut relay,
                &bad_proposal,
                &now_rfc3339,
                &registry,
                &mut recipient,
            )
            .err()
            .unwrap()
            .code(),
        "planning-superseded-relay-proposal-mismatch"
    );

    // Valid bridged proposal bound to the verified native artifact's SHA3-512 digest.
    let good_proposal = SignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
            proposal_id: "prop-native-bridged-1".into(),
            work_id: before_work.id.clone(),
            scope_id: "root".into(),
            author_principal_id: "holder-old".into(),
            generation: 1,
            scope_revision: 1,
            action: ProposalAction::CloseScope,
            evidence_digest: read.record.evidence_sha3_512.clone(),
            expires_at,
            reason: "Bridged late native refusal".into(),
        },
        &old_key,
    )
    .unwrap();

    let first_bridged = store
        .bridge_superseded_planning_refusal_to_relay(
            &claim_old,
            &mut relay,
            &good_proposal,
            &now_rfc3339,
            &registry,
            &mut recipient,
        )
        .expect("bridge native refusal into relay store");
    let piece_id = match first_bridged {
        ProposalOutcome::Refused {
            reason,
            evidence_piece_id,
            ..
        } => {
            assert_eq!(reason, RefusalReason::StaleGeneration);
            evidence_piece_id.expect("single logical piece_id")
        }
        other => panic!("expected Refused, got {other:?}"),
    };
    assert_eq!(recipient.closures, 0);

    // Second bridged delivery returns ReplayRefused with the EXACT same piece_id and 0 closure.
    let second_bridged = store
        .bridge_superseded_planning_refusal_to_relay(
            &claim_old,
            &mut relay,
            &good_proposal,
            &now_rfc3339,
            &registry,
            &mut recipient,
        )
        .expect("replay bridged refusal");
    assert_eq!(
        second_bridged,
        ProposalOutcome::ReplayRefused {
            proposal_id: "prop-native-bridged-1".into(),
            reason: RefusalReason::StaleGeneration,
            observed_generation: 1,
            current_generation: 2,
            evidence_piece_id: Some(piece_id.clone()),
        }
    );
    assert_eq!(recipient.closures, 0);

    // Deputy reads the bridged piece via signed ML-DSA-65 request and issues a signed ML-DSA-65 receipt.
    let read_req = SignedReadRequest::sign(
        EvidenceReadEnvelope {
            piece_id: piece_id.clone(),
            work_id: before_work.id.clone(),
            scope_id: "root".into(),
            reader_principal_id: "deputy-new".into(),
            requested_at: "2026-12-26T10:02:00Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    let verified_read = relay.read_evidence_piece(&read_req, &registry).unwrap();
    assert_eq!(verified_read.evidence_bytes, read.evidence_bytes);

    relay
        .begin_handover_delivery(&piece_id, "deputy-new", "2026-12-26T10:02:02Z")
        .unwrap();
    let receipt = SignedDeputyReceipt::sign(
        DeputyReceiptEnvelope {
            receipt_id: "rcpt-native-bridged-1".into(),
            piece_id: piece_id.clone(),
            work_id: before_work.id.clone(),
            scope_id: "root".into(),
            relay_generation: 2,
            evidence_digest: read.record.evidence_sha3_512.clone(),
            deputy_principal_id: "deputy-new".into(),
            received_at: "2026-12-26T10:02:05Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    relay.confirm_deputy_receipt(&receipt, &registry).unwrap();

    // A4 common-window metrics confirm 1 evaluated, 1 stale, 1 replay_refused, 1 verified handover.
    let window_end = (OffsetDateTime::now_utc() + Duration::hours(1))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let metrics = relay
        .compute_window_metrics("2026-12-26T10:00:00Z", &window_end)
        .unwrap();
    assert_eq!(metrics.stale_proposals.distinct_evaluated, 1);
    assert_eq!(metrics.stale_proposals.distinct_stale, 1);
    assert_eq!(metrics.stale_proposals.replay_refused_count, 1);
    assert_eq!(metrics.relay_receipts.verified_handovers.len(), 1);
    assert_eq!(metrics.relay_receipts.unreceipted_handovers.len(), 0);
}

#[test]
fn hamada_a2_legacy_terminal_refusal_without_feedback_still_refuses_missing() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let (mut store, _, claim_old, _) = setup_relayed_native_root(&tmp, "legacy");

    // Simulate a legacy terminal-only Phase::Refused row with NEITHER planning.rejected
    // NOR native_planning_superseded_refusals.
    let receipt_path = tmp.path().join(".swarm").join(format!(
        "native-planning-{}.receipt",
        sha256_hex(claim_old.as_bytes())
    ));
    let raw_frame = fs::read(&receipt_path).unwrap();
    let header_end = raw_frame
        .windows(1)
        .enumerate()
        .filter(|(_, w)| w == b"\n")
        .nth(2)
        .unwrap()
        .0
        + 1;
    let receipt_body_sha = sha256_hex(&raw_frame[header_end..]);
    let conn = rusqlite::Connection::open(tmp.path().join(".swarm/state.db")).unwrap();
    conn.execute(
        "INSERT INTO native_planning_usage VALUES (?1,'not_reported',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL)",
        [&claim_old],
    )
    .unwrap();
    conn.execute(
        "UPDATE native_planning_runs SET phase = 'refused', receipt_sha256 = ?2, refusal_code = 'stale_lease' WHERE claim_id = ?1",
        params![&claim_old, &receipt_body_sha],
    )
    .unwrap();
    drop(conn);

    let err = store
        .reconcile_planning(&claim_old)
        .err()
        .expect("legacy refusal without feedback must refuse");
    assert_eq!(err.code(), "planning-rejection-feedback-missing");
}

fn seed_departed_failed_run(
    root: &Path,
    work_id: &str,
    scope_id: &str,
    claim_id: &str,
    holder: &str,
    generation: i64,
    scope_revision: i64,
    prepared_revision: i64,
    failure_code: &str,
) {
    let swarm_dir = root.join(".swarm");
    let db_path = swarm_dir.join("state.db");
    let dir_meta = fs::metadata(&swarm_dir).expect("stat .swarm");
    let db_meta = fs::metadata(&db_path).expect("stat state.db");
    let host = SupervisorIdentity::current()
        .expect("current host")
        .host()
        .to_string();
    let dead_pid = reaped_pid();
    let mut dead_child_pid = reaped_pid();
    if dead_child_pid == dead_pid {
        dead_child_pid = reaped_pid();
    }
    let now_rfc3339 = OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .expect("format rfc3339");
    let future_rfc3339 = (OffsetDateTime::now_utc() + Duration::hours(1))
        .format(&time::format_description::well_known::Rfc3339)
        .expect("format future rfc3339");

    let conn = rusqlite::Connection::open(&db_path).expect("open fixture db");
    let (context_sha, workflow_sha): (String, String) = conn
        .query_row(
            "SELECT context_sha256, workflow_prompt_sha256 FROM native_planning_claims WHERE claim_id = ?1",
            [claim_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("load real native_planning_claims row");

    let settings_revision: i64 = 1;
    let host_scope = sha256_hex(b"fixture-host-scope");
    let prompt_sha = sha256_hex(b"fixture-prompt");
    let provider_digest = sha256_hex(b"fixture-provider");
    let decision_event = format!("planning-decision-{claim_id}");

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS native_planning_runs(claim_id TEXT PRIMARY KEY REFERENCES native_planning_claims(claim_id),work_id TEXT NOT NULL REFERENCES works(id),scope_id TEXT NOT NULL,holder TEXT NOT NULL,generation INTEGER NOT NULL CHECK(generation>0),scope_revision INTEGER NOT NULL CHECK(scope_revision>0),prepared_revision INTEGER NOT NULL CHECK(prepared_revision>0),settings_revision INTEGER NOT NULL CHECK(settings_revision>0),owner_pid INTEGER NOT NULL CHECK(owner_pid>0),owner_stamp TEXT NOT NULL,owner_host TEXT NOT NULL,child_pid INTEGER,parent_pid INTEGER,group_id INTEGER,child_stamp TEXT,phase TEXT NOT NULL CHECK(phase IN ('claimed','registered','permitted','applied','refused','unresolved')),permission INTEGER NOT NULL CHECK(permission IN (0,1)),host_scope TEXT NOT NULL,preflight_until TEXT NOT NULL,context_sha256 TEXT NOT NULL,workflow_prompt_sha256 TEXT NOT NULL,prompt_sha256 TEXT NOT NULL,provider_digest TEXT NOT NULL,directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,decision_event TEXT NOT NULL UNIQUE,prepared_at TEXT NOT NULL,receipt_sha256 TEXT,applied_revision INTEGER,refusal_code TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS native_planning_live_scope ON native_planning_runs(work_id,scope_id) WHERE phase IN ('claimed','registered','permitted','unresolved');
         CREATE TABLE IF NOT EXISTS native_planning_run_bindings(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),schema_version INTEGER NOT NULL CHECK(schema_version=1),directory_device TEXT NOT NULL,directory_inode TEXT NOT NULL,database_device TEXT NOT NULL,database_inode TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS native_planning_usage(claim_id TEXT PRIMARY KEY REFERENCES native_planning_runs(claim_id),quality TEXT NOT NULL CHECK(quality IN ('not_reported','observed','invalid','incomplete')),input_tokens INTEGER,output_tokens INTEGER,cache_read_input_tokens INTEGER,cache_creation_input_tokens INTEGER,cached_input_tokens INTEGER,provider_reported_cost_usd REAL,source TEXT,at TEXT,reported_model TEXT,model_source TEXT,model_at TEXT);",
    )
    .expect("ensure native planning tables");

    conn.execute(
        "INSERT INTO native_planning_runs VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'100001',?10,?11,?9,?11,'100002','permitted',1,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,NULL,NULL,NULL)",
        params![
            claim_id,
            work_id,
            scope_id,
            holder,
            generation,
            scope_revision,
            prepared_revision,
            settings_revision,
            dead_pid,
            host,
            dead_child_pid,
            host_scope,
            future_rfc3339,
            context_sha,
            workflow_sha,
            prompt_sha,
            provider_digest,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            decision_event,
            now_rfc3339,
        ],
    )
    .expect("insert failed native planning run");

    conn.execute(
        "INSERT INTO native_planning_run_bindings VALUES (?1,1,?2,?3,?4,?5)",
        params![
            claim_id,
            dir_meta.dev().to_string(),
            dir_meta.ino().to_string(),
            db_meta.dev().to_string(),
            db_meta.ino().to_string(),
        ],
    )
    .expect("insert run binding");

    let receipt = json!({
        "schema_version": 1,
        "run": {
            "claim_id": claim_id,
            "work_id": work_id,
            "scope_id": scope_id,
            "holder": holder,
            "generation": generation,
            "scope_revision": scope_revision,
            "prepared_revision": prepared_revision,
            "settings_revision": settings_revision,
            "owner_pid": dead_pid,
            "owner_stamp": "100001",
            "owner_host": host,
            "child_pid": dead_child_pid,
            "parent_pid": dead_pid,
            "group_id": dead_child_pid,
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
        "exit_code": 1,
        "signal": null,
        "output_complete": false,
        "proposal": null,
        "usage": {
            "claim_id": claim_id,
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
        "failure": failure_code,
        "grant_attempted": true,
        "failure_causes": null,
        "gate": null,
        "stderr": [],
        "stderr_truncated": false
    });

    let body = serde_json::to_vec(&receipt).expect("encode failed receipt json");
    let frame = encode_sr1_receipt(&body);
    let receipt_file: PathBuf = swarm_dir.join(format!(
        "native-planning-{}.receipt",
        sha256_hex(claim_id.as_bytes())
    ));
    fs::write(&receipt_file, frame).expect("write failed SR1 receipt");
}

fn count_swarm_files(root: &Path, prefix: &str) -> usize {
    fs::read_dir(root.join(".swarm"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .count()
}

#[test]
fn hamada_review_regressions_lagging_relay_failure_replay_fence_before_disk_and_diagnostic_tamper() {
    // 1. Finding #1: bridging against a lagging gen-1 LateDecisionRelayStore MUST refuse
    //    without calling BusinessRecipient::apply_scope_closure; scope_revision mismatch MUST refuse.
    {
        let tmp = tempfile::tempdir().expect("lagging relay tempdir");
        let (mut store, before_work, claim_old, _) = setup_relayed_native_root(&tmp, "lag");
        assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "stale_lease");
        let now_rfc3339 = OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let read = store
            .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
            .unwrap();

        let old_key = SigningKey::from_master_seed(&[31u8; 32]);
        let mut registry = LocalIdentityRegistry::new();
        registry
            .register(LocalPrincipalIdentity::new("holder-old", old_key.verifying_key()).unwrap())
            .unwrap();
        let mut relay = LateDecisionRelayStore::open(&tmp.path().join("lag-relay.sqlite3")).unwrap();
        // Deliberately lagging: relay store still has holder-old gen 1 open with can_close=true!
        relay
            .register_scope(&before_work.id, "root", "holder-old", 1, 1, true)
            .unwrap();
        let expires_at = (OffsetDateTime::now_utc() + Duration::hours(2))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let mut recipient = IndependentRecipient::default();

        // 1a. Mismatched scope_revision must be refused before relay store.
        let bad_rev_proposal = SignedDecisionProposal::sign(
            DecisionProposalEnvelope {
                schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
                proposal_id: "prop-bad-scope-rev".into(),
                work_id: before_work.id.clone(),
                scope_id: "root".into(),
                author_principal_id: "holder-old".into(),
                generation: 1,
                scope_revision: 99,
                action: ProposalAction::CloseScope,
                evidence_digest: read.record.evidence_sha3_512.clone(),
                expires_at: expires_at.clone(),
                reason: "Wrong scope_revision".into(),
            },
            &old_key,
        )
        .unwrap();
        assert_eq!(
            store
                .bridge_superseded_planning_refusal_to_relay(
                    &claim_old,
                    &mut relay,
                    &bad_rev_proposal,
                    &now_rfc3339,
                    &registry,
                    &mut recipient,
                )
                .err()
                .unwrap()
                .code(),
            "planning-superseded-relay-proposal-mismatch"
        );
        assert_eq!(recipient.closures, 0);

        // 1b. Lagging gen-1 relay store must refuse and MUST NOT close scope!
        let lagging_proposal = SignedDecisionProposal::sign(
            DecisionProposalEnvelope {
                schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
                proposal_id: "prop-lagging-relay".into(),
                work_id: before_work.id.clone(),
                scope_id: "root".into(),
                author_principal_id: "holder-old".into(),
                generation: 1,
                scope_revision: 1,
                action: ProposalAction::CloseScope,
                evidence_digest: read.record.evidence_sha3_512.clone(),
                expires_at,
                reason: "Lagging relay guard test".into(),
            },
            &old_key,
        )
        .unwrap();
        assert_eq!(
            store
                .bridge_superseded_planning_refusal_to_relay(
                    &claim_old,
                    &mut relay,
                    &lagging_proposal,
                    &now_rfc3339,
                    &registry,
                    &mut recipient,
                )
                .err()
                .unwrap()
                .code(),
            "planning-superseded-relay-mandate-not-superseded"
        );
        assert_eq!(recipient.closures, 0);
    }

    // 2. Finding #2: replaying reconcile_planning on `!output_complete` failures MUST NOT create
    //    duplicate superseded artifacts (superseded path) OR spurious superseded artifacts
    //    (current-owner path).
    {
        // 2a. Superseded `!output_complete` failure replay across distinct timestamps.
        let sup_tmp = tempfile::tempdir().expect("superseded failure tempdir");
        let mut past_env = FixedClockEnv {
            now: (OffsetDateTime::now_utc() - Duration::minutes(10))
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap(),
            counter: 0,
        };
        let mut sup_store = RootStore::initialize(sup_tmp.path(), &mut past_env).unwrap();
        let created = sup_store
            .execute_external(
                "",
                "work.create",
                &encode_request(&Request {
                    schema_version: 1,
                    event_id: "evt-create-supfail".into(),
                    title: "Superseded failure replay".into(),
                    objective: "Single artifact on replay".into(),
                    scope: "SOC".into(),
                    criteria: Some(vec!["One artifact".into()]),
                    ..Default::default()
                })
                .unwrap(),
                &mut past_env,
            )
            .unwrap()
            .result
            .work;
        let enabled = sup_store
            .execute_external(
                &created.id,
                "planning.enable",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "evt-enable-supfail".into(),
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
        let claimed_old = sup_store
            .execute_external(
                &created.id,
                "planning.claim",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "claim-supfail-old".into(),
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
        let _relayed = sup_store
            .execute_external(
                &created.id,
                "planning.claim",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "claim-supfail-new".into(),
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
        seed_departed_failed_run(
            sup_tmp.path(),
            &created.id,
            "root",
            "claim-supfail-old",
            "holder-old",
            1,
            1,
            claimed_old.revision,
            "planning-provider-failed",
        );
        assert!(sup_store.reconcile_planning("claim-supfail-old").is_err());
        assert_eq!(count_swarm_files(sup_tmp.path(), "planning-superseded-refusal-"), 1);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(sup_store.reconcile_planning("claim-supfail-old").is_err());
        assert_eq!(
            count_swarm_files(sup_tmp.path(), "planning-superseded-refusal-"),
            1,
            "replaying a superseded failure must not publish a second orphan artifact"
        );

        // 2b. Current-owner `!output_complete` failure replay must emit ZERO superseded artifacts.
        let cur_tmp = tempfile::tempdir().expect("current failure tempdir");
        let mut cur_store = RootStore::initialize(cur_tmp.path(), &mut SystemEnvironment).unwrap();
        let created = cur_store
            .execute_external(
                "",
                "work.create",
                &encode_request(&Request {
                    schema_version: 1,
                    event_id: "evt-create-curfail".into(),
                    title: "Current failure replay".into(),
                    objective: "Zero spurious superseded artifacts".into(),
                    scope: "SOC".into(),
                    criteria: Some(vec!["No spurious file".into()]),
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let enabled = cur_store
            .execute_external(
                &created.id,
                "planning.enable",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "evt-enable-curfail".into(),
                    expected_revision: created.revision,
                    max_tasks: 4,
                    max_decisions: 4,
                    max_activations: 6,
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let claimed = cur_store
            .execute_external(
                &created.id,
                "planning.claim",
                &encode_planning_request(&PlanningRequest {
                    schema_version: 1,
                    event_id: "claim-curfail".into(),
                    expected_revision: enabled.revision,
                    scope: "root".into(),
                    scope_revision: 1,
                    holder: "holder-current".into(),
                    lease_seconds: 300,
                    ..Default::default()
                })
                .unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        seed_departed_failed_run(
            cur_tmp.path(),
            &created.id,
            "root",
            "claim-curfail",
            "holder-current",
            1,
            1,
            claimed.revision,
            "planning-provider-failed",
        );
        assert!(cur_store.reconcile_planning("claim-curfail").is_err());
        assert_eq!(count_swarm_files(cur_tmp.path(), "planning-rejection-"), 1);
        assert_eq!(count_swarm_files(cur_tmp.path(), "planning-superseded-refusal-"), 0);
        assert!(cur_store.reconcile_planning("claim-curfail").is_err());
        assert_eq!(count_swarm_files(cur_tmp.path(), "planning-rejection-"), 1);
        assert_eq!(
            count_swarm_files(cur_tmp.path(), "planning-superseded-refusal-"),
            0,
            "replaying a current-owner failure must not emit a spurious superseded artifact"
        );
    }

    // 3. Findings #3 & #4: fence BEFORE disk read on deliver_superseded_refusal_handoff AND
    //    unified SupersededDiagnostic schema/field validation across all 4 consumers.
    {
        let tmp = tempfile::tempdir().expect("fence & tamper tempdir");
        let (mut store, before_work, claim_old, _) = setup_relayed_native_root(&tmp, "sec");
        assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "stale_lease");
        let now_rfc3339 = OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let read = store
            .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
            .unwrap();
        let artifact_disk = tmp.path().join(".swarm").join(&read.record.artifact_name);

        // 3a. Tamper disk bytes: unauthorized callers MUST receive stale_lease (NOT artifact-conflict).
        let original_bytes = fs::read(&artifact_disk).unwrap();
        fs::write(&artifact_disk, b"{\"tampered\":true}").unwrap();
        assert_eq!(
            store
                .deliver_superseded_refusal_handoff(
                    &claim_old,
                    "evt-unauth-old",
                    before_work.revision,
                    "holder-old",
                    1,
                    1,
                    &now_rfc3339,
                )
                .err()
                .unwrap()
                .code(),
            "stale_lease"
        );
        assert_eq!(
            store
                .deliver_superseded_refusal_handoff(
                    &claim_old,
                    "evt-unauth-out",
                    before_work.revision,
                    "outsider-eve",
                    2,
                    1,
                    &now_rfc3339,
                )
                .err()
                .unwrap()
                .code(),
            "stale_lease"
        );
        // Authorized deputy reaches disk verification and observes artifact-conflict.
        assert_eq!(
            store
                .deliver_superseded_refusal_handoff(
                    &claim_old,
                    "evt-auth-tampered",
                    before_work.revision,
                    "deputy-new",
                    2,
                    1,
                    &now_rfc3339,
                )
                .err()
                .unwrap()
                .code(),
            "planning-rejection-artifact-conflict"
        );
        fs::write(&artifact_disk, &original_bytes).unwrap();

        // 4. Finding #4: tamper BOTH SQLite diagnostic_json + digests AND matching disk file
        //    with (a) `{}` invalid schema and (b) valid SupersededDiagnostic with mismatched reason_code.
        let old_key = SigningKey::from_master_seed(&[41u8; 32]);
        let mut registry = LocalIdentityRegistry::new();
        registry
            .register(LocalPrincipalIdentity::new("holder-old", old_key.verifying_key()).unwrap())
            .unwrap();
        let mut relay = LateDecisionRelayStore::open(&tmp.path().join("sec-relay.sqlite3")).unwrap();
        relay
            .register_scope(&before_work.id, "root", "holder-old", 1, 1, true)
            .unwrap();
        relay
            .relay_scope_mandate(&before_work.id, "root", "deputy-new", true, "2026-12-26T10:01:00Z", &[])
            .unwrap();
        let expires_at = (OffsetDateTime::now_utc() + Duration::hours(2))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let mut recipient = IndependentRecipient::default();

        // 4a. `{}` matching SHA-256 & SHA3-512 on disk and in SQLite -> ALL 4 consumers refuse invalid.
        let bogus_bytes = b"{}".to_vec();
        let bogus_sha256 = sha256_hex(&bogus_bytes);
        let bogus_sha3 = sha3_512_hex(&bogus_bytes);
        let bogus_name = format!("planning-superseded-refusal-{bogus_sha256}.json");
        fs::write(tmp.path().join(".swarm").join(&bogus_name), &bogus_bytes).unwrap();
        {
            let conn = rusqlite::Connection::open(tmp.path().join(".swarm/state.db")).unwrap();
            conn.execute(
                "UPDATE native_planning_superseded_refusals SET artifact_name=?2, artifact_sha256=?3, evidence_sha3_512=?4, diagnostic_json=?5 WHERE claim_id=?1",
                params![&claim_old, &bogus_name, &bogus_sha256, &bogus_sha3, &bogus_bytes],
            )
            .unwrap();
        }
        let bogus_proposal = SignedDecisionProposal::sign(
            DecisionProposalEnvelope {
                schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
                proposal_id: "prop-bogus-diag".into(),
                work_id: before_work.id.clone(),
                scope_id: "root".into(),
                author_principal_id: "holder-old".into(),
                generation: 1,
                scope_revision: 1,
                action: ProposalAction::CloseScope,
                evidence_digest: bogus_sha3,
                expires_at: expires_at.clone(),
                reason: "Bogus diagnostic".into(),
            },
            &old_key,
        )
        .unwrap();
        assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "planning-rejection-record-invalid");
        assert_eq!(
            store
                .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-invalid"
        );
        assert_eq!(
            store
                .deliver_superseded_refusal_handoff(
                    &claim_old,
                    "evt-bogus-diag",
                    before_work.revision,
                    "deputy-new",
                    2,
                    1,
                    &now_rfc3339,
                )
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-invalid"
        );
        assert_eq!(
            store
                .bridge_superseded_planning_refusal_to_relay(
                    &claim_old,
                    &mut relay,
                    &bogus_proposal,
                    &now_rfc3339,
                    &registry,
                    &mut recipient,
                )
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-invalid"
        );

        // 4b. Valid SupersededDiagnostic JSON whose `reason_code` disagrees with SQLite column -> conflict.
        let mut drifted_json: serde_json::Value = serde_json::from_slice(&original_bytes).unwrap();
        drifted_json["reason_code"] = json!("forged_reason_code");
        let drifted_bytes = serde_json::to_vec(&drifted_json).unwrap();
        let drifted_sha256 = sha256_hex(&drifted_bytes);
        let drifted_sha3 = sha3_512_hex(&drifted_bytes);
        let drifted_name = format!("planning-superseded-refusal-{drifted_sha256}.json");
        fs::write(tmp.path().join(".swarm").join(&drifted_name), &drifted_bytes).unwrap();
        {
            let conn = rusqlite::Connection::open(tmp.path().join(".swarm/state.db")).unwrap();
            conn.execute(
                "UPDATE native_planning_superseded_refusals SET artifact_name=?2, artifact_sha256=?3, evidence_sha3_512=?4, diagnostic_json=?5 WHERE claim_id=?1",
                params![&claim_old, &drifted_name, &drifted_sha256, &drifted_sha3, &drifted_bytes],
            )
            .unwrap();
        }
        let drifted_proposal = SignedDecisionProposal::sign(
            DecisionProposalEnvelope {
                schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
                proposal_id: "prop-drifted-diag".into(),
                work_id: before_work.id.clone(),
                scope_id: "root".into(),
                author_principal_id: "holder-old".into(),
                generation: 1,
                scope_revision: 1,
                action: ProposalAction::CloseScope,
                evidence_digest: drifted_sha3,
                expires_at,
                reason: "Drifted diagnostic".into(),
            },
            &old_key,
        )
        .unwrap();
        assert_eq!(store.reconcile_planning(&claim_old).err().unwrap().code(), "planning-rejection-record-conflict");
        assert_eq!(
            store
                .read_superseded_planning_refusal(&claim_old, "deputy-new", 2, 1, &now_rfc3339)
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-conflict"
        );
        assert_eq!(
            store
                .deliver_superseded_refusal_handoff(
                    &claim_old,
                    "evt-drifted-diag",
                    before_work.revision,
                    "deputy-new",
                    2,
                    1,
                    &now_rfc3339,
                )
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-conflict"
        );
        assert_eq!(
            store
                .bridge_superseded_planning_refusal_to_relay(
                    &claim_old,
                    &mut relay,
                    &drifted_proposal,
                    &now_rfc3339,
                    &registry,
                    &mut recipient,
                )
                .err()
                .unwrap()
                .code(),
            "planning-rejection-record-conflict"
        );
    }
}
