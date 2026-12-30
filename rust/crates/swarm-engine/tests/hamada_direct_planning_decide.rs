#![cfg(target_os = "linux")]

use rusqlite::Connection;
use std::path::PathBuf;
use swarm_engine::{
    encode_planning_request, read_planning_report, BusinessRecipient,
    DecisionProposalEnvelope, DirectSupersededPlanningRefusalDisposition, GitObservation,
    LateDecisionRelayStore, LocalIdentityRegistry, LocalPrincipalIdentity, PlanningRequest,
    ProposalAction, ProposalOutcome, RevocationOrderEnvelope, RevocationOutcome, RootStore,
    SignedDecisionProposal, SignedRevocationOrder, SystemEnvironment, WorkEnvironment,
    LEGACY_RECORDED_COMMAND_SCHEMA_VERSION, PROPOSAL_ENVELOPE_SCHEMA_VERSION,
    RECORDED_COMMAND_SCHEMA_VERSION, REVOCATION_ORDER_SCHEMA_VERSION,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let path = swarm_engine::fixture_root(prefix);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct FixedClock {
    timestamp: String,
    operator: String,
    counter: u64,
}

impl FixedClock {
    fn new(timestamp: &str) -> Self {
        Self {
            timestamp: timestamp.into(),
            operator: "operator-test".into(),
            counter: 0,
        }
    }

    fn set(&mut self, timestamp: &str) {
        self.timestamp = timestamp.into();
    }
}

impl WorkEnvironment for FixedClock {
    fn timestamp(&mut self) -> Result<String, swarm_engine::RuntimeError> {
        Ok(self.timestamp.clone())
    }

    fn identifier(&mut self, prefix: &str) -> Result<String, swarm_engine::RuntimeError> {
        self.counter += 1;
        Ok(format!("{prefix}{}", self.counter))
    }

    fn operator(&mut self) -> Result<String, swarm_engine::RuntimeError> {
        Ok(self.operator.clone())
    }

    fn git(&mut self, root: &std::path::Path) -> Result<GitObservation, swarm_engine::RuntimeError> {
        SystemEnvironment.git(root)
    }
}

fn setup_planning_work(
    store: &mut RootStore,
    clock: &mut FixedClock,
) -> (String, i64, String) {
    let created = store
        .execute_external(
            "",
            "work.create",
            br#"{"schema_version":1,"event_id":"ev-create","expected_revision":0,"title":"LD12","objective":"Direct planning decide refusal conservation","scope":"Root","criteria":["Strict PQ evidence"]}"#,
            clock,
        )
        .unwrap()
        .result
        .work;
    let enable = PlanningRequest {
        schema_version: 1,
        event_id: "ev-enable".into(),
        expected_revision: created.revision,
        max_tasks: 10,
        max_activations: 10,
        max_decisions: 10,
        ..Default::default()
    };
    let enabled = store
        .execute_external(
            &created.id,
            "planning.enable",
            &encode_planning_request(&enable).unwrap(),
            clock,
        )
        .unwrap()
        .result
        .work;
    let inbox_event_id = enabled
        .planning
        .as_ref()
        .unwrap()
        .inbox
        .as_ref()
        .unwrap()[0]
        .id
        .clone();
    (created.id, enabled.revision, inbox_event_id)
}

fn claim_scope(
    store: &mut RootStore,
    work_id: &str,
    expected_revision: i64,
    event_id: &str,
    holder: &str,
    lease_seconds: i64,
    clock: &mut FixedClock,
) -> swarm_engine::Work {
    let claim = PlanningRequest {
        schema_version: 1,
        event_id: event_id.into(),
        expected_revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: holder.into(),
        lease_seconds,
        ..Default::default()
    };
    store
        .execute_external(
            work_id,
            "planning.claim",
            &encode_planning_request(&claim).unwrap(),
            clock,
        )
        .unwrap()
        .result
        .work
}

#[test]
fn ld12_schema_37_to_38_readonly_compat_and_atomic_writable_upgrade() {
    assert_eq!(LEGACY_RECORDED_COMMAND_SCHEMA_VERSION, 37);
    assert_eq!(RECORDED_COMMAND_SCHEMA_VERSION, 38);

    // 1. Fresh initialization produces schema 38 directly.
    let fresh_dir = TempDir::new("ld12-fresh-v38-");
    let fresh_store = RootStore::initialize(&fresh_dir.0, &mut SystemEnvironment).unwrap();
    fresh_store.close().unwrap();
    let db_path = fresh_dir.0.join(".swarm").join("state.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA main.user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 38);
    }

    // 2. Downgrade a clean initialized DB back to canonical v37 to test legacy compat & upgrade.
    let legacy_dir = TempDir::new("ld12-legacy-v37-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&legacy_dir.0, &mut clock).unwrap();
    let (work_id, _, _) = setup_planning_work(&mut store, &mut clock);
    store.close().unwrap();

    let legacy_db = legacy_dir.0.join(".swarm").join("state.db");
    {
        let conn = Connection::open(&legacy_db).unwrap();
        conn.execute_batch(
            "DROP TABLE direct_planning_superseded_refusal_events;
             DROP TABLE direct_planning_superseded_refusals;
             PRAGMA user_version = 37;",
        )
        .unwrap();
    }

    // 2a. Read-only open succeeds on v37 without mutating disk or user_version.
    let ro = RootStore::open(&legacy_dir.0, false).unwrap();
    assert_eq!(ro.read_work(&work_id).unwrap().id, work_id);
    assert!(ro.list_direct_planning_superseded_refusals(None).unwrap().is_empty());
    ro.close().unwrap();
    {
        let conn = Connection::open(&legacy_db).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA main.user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 37, "read-only open must never mutate legacy v37");
    }

    // 2b. Writable open atomically upgrades verified v37 -> v38 preserving existing Work.
    let rw = RootStore::open(&legacy_dir.0, true).unwrap();
    assert_eq!(rw.read_work(&work_id).unwrap().id, work_id);
    rw.close().unwrap();
    {
        let conn = Connection::open(&legacy_db).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA main.user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 38);
    }

    // 3. Unsupported versions refuse explicitly.
    {
        let conn = Connection::open(&legacy_db).unwrap();
        conn.pragma_update(None, "user_version", 36).unwrap();
    }
    assert_eq!(
        RootStore::open(&legacy_dir.0, false).err().unwrap().code(),
        "storage_upgrade_required"
    );
    {
        let conn = Connection::open(&legacy_db).unwrap();
        conn.pragma_update(None, "user_version", 39).unwrap();
    }
    assert_eq!(
        RootStore::open(&legacy_dir.0, false).err().unwrap().code(),
        "storage_version_conflict"
    );
}

#[test]
fn ld12_direct_planning_decide_post_relay_stale_lease_and_revision_conflict_conserved_without_work_mutation() {
    let dir = TempDir::new("ld12-post-relay-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);

    // Owner 1 claims generation 1 (lease expires at 10:01:00Z).
    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    assert_eq!(w1.planning.as_ref().unwrap().scopes.as_ref().unwrap()[0].generation, 1);

    // Relay: at 10:02:00Z, deputy claims generation 2.
    clock.set("2026-12-28T10:02:00Z");
    let w2 = claim_scope(
        &mut store,
        &work_id,
        w1.revision,
        "ev-claim-2",
        "owner-deputy",
        300,
        &mut clock,
    );
    let before = store.read_work(&work_id).unwrap();
    assert_eq!(before.revision, w2.revision);

    // 1. Late direct planning.decide by superseded owner-old (gen 1) -> stale_lease, 0 Work mutation.
    clock.set("2026-12-28T10:02:10Z");
    let late_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-direct-1".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id.clone()]),
        operations: Some(vec![]),
        reason: "Late closure proposal from superseded holder".into(),
        ..Default::default()
    };
    let late_raw = encode_planning_request(&late_req).unwrap();
    let err1 = store
        .execute_external(&work_id, "planning.decide", &late_raw, &mut clock)
        .err()
        .unwrap();
    assert_eq!(err1.code(), "stale_lease");
    assert_eq!(store.read_work(&work_id).unwrap(), before);

    let rows = store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap();
    assert_eq!(rows.len(), 1);
    let rec1 = &rows[0];
    assert_eq!(rec1.event_id, "ev-late-direct-1");
    assert_eq!(rec1.superseded_holder, "owner-old");
    assert_eq!(rec1.superseded_generation, 1);
    assert_eq!(rec1.observed_current_holder, "owner-deputy");
    assert_eq!(rec1.observed_current_generation, 2);
    assert_eq!(rec1.reason_code, "stale_lease");
    assert_eq!(rec1.artifact_sha3_512.len(), 128);
    assert_eq!(rec1.request_sha3_512.len(), 128);
    assert_eq!(rec1.replay_count, 0);
    assert_eq!(rec1.conflict_count, 0);
    let first_artifact = rec1.artifact_name.clone();
    let first_req_digest = rec1.request_sha3_512.clone();

    // 2. Identical repeat (even with extra whitespace) -> stale_lease, replay_count == 1, same piece.
    clock.set("2026-12-28T10:02:20Z");
    let mut pretty_raw = b"  ".to_vec();
    pretty_raw.extend_from_slice(&late_raw);
    pretty_raw.extend_from_slice(b"\n");
    let err2 = store
        .execute_external(&work_id, "planning.decide", &pretty_raw, &mut clock)
        .err()
        .unwrap();
    assert_eq!(err2.code(), "stale_lease");
    assert_eq!(store.read_work(&work_id).unwrap(), before);

    // 3. Conflicting reuse of same event_id with modified reason -> stale_lease, conflict_count == 1, 1st piece untouched.
    clock.set("2026-12-28T10:02:30Z");
    let mut conflict_req = late_req.clone();
    conflict_req.reason = "Tampered late proposal under reused event_id".into();
    let conflict_raw = encode_planning_request(&conflict_req).unwrap();
    let err3 = store
        .execute_external(&work_id, "planning.decide", &conflict_raw, &mut clock)
        .err()
        .unwrap();
    assert_eq!(err3.code(), "stale_lease");
    assert_eq!(store.read_work(&work_id).unwrap(), before);

    let rows_after = store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap();
    assert_eq!(rows_after.len(), 1);
    assert_eq!(rows_after[0].artifact_name, first_artifact);
    assert_eq!(rows_after[0].request_sha3_512, first_req_digest);
    assert_eq!(rows_after[0].replay_count, 1);
    assert_eq!(rows_after[0].conflict_count, 1);
    assert_eq!(rows_after[0].last_observed_at, "2026-12-28T10:02:30Z");

    let events = store
        .list_direct_planning_superseded_refusal_events("ev-late-direct-1")
        .unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[0].disposition,
        DirectSupersededPlanningRefusalDisposition::Recorded
    );
    assert_eq!(
        events[1].disposition,
        DirectSupersededPlanningRefusalDisposition::ReplayRefused
    );
    assert_eq!(
        events[2].disposition,
        DirectSupersededPlanningRefusalDisposition::PayloadConflict
    );
    assert_ne!(events[2].request_sha3_512, events[0].request_sha3_512);

    // 4. Deputy decides (advances scope.revision 1 -> 2, generation 2 -> 3), then old holder sends revision_conflict.
    clock.set("2026-12-28T10:02:40Z");
    let deputy_decide = PlanningRequest {
        schema_version: 1,
        event_id: "ev-deputy-decide".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-deputy".into(),
        generation: 2,
        input_events: Some(vec![inbox_event_id.clone()]),
        operations: Some(vec![]),
        reason: "Deputy acknowledges input".into(),
        ..Default::default()
    };
    let w3 = store
        .execute_external(
            &work_id,
            "planning.decide",
            &encode_planning_request(&deputy_decide).unwrap(),
            &mut clock,
        )
        .unwrap()
        .result
        .work;
    clock.set("2026-12-28T10:02:50Z");
    let late_rev_conflict = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-rev-conflict".into(),
        expected_revision: w3.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "Late proposal after scope revision moved".into(),
        ..Default::default()
    };
    let err4 = store
        .execute_external(
            &work_id,
            "planning.decide",
            &encode_planning_request(&late_rev_conflict).unwrap(),
            &mut clock,
        )
        .err()
        .unwrap();
    assert_eq!(err4.code(), "revision_conflict");
    assert_eq!(store.read_work(&work_id).unwrap(), w3);

    // 5. Persistence across close and reopen.
    store.close().unwrap();
    let reopened = RootStore::open(&dir.0, false).unwrap();
    let persisted = reopened
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap();
    assert_eq!(persisted.len(), 2);
    assert!(persisted
        .iter()
        .any(|r| r.event_id == "ev-late-rev-conflict" && r.reason_code == "revision_conflict"));
    reopened.close().unwrap();
}

#[test]
fn ld12_direct_planning_decide_non_post_relay_refusals_excluded() {
    let dir = TempDir::new("ld12-non-post-relay-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);

    // 1. Never-claimed scope (generation == 0): refused stale_lease, NOT recorded.
    let unclaimed_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-unclaimed".into(),
        expected_revision: rev,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id.clone()]),
        operations: Some(vec![]),
        reason: "Before any claim".into(),
        ..Default::default()
    };
    let err = store
        .execute_external(
            &work_id,
            "planning.decide",
            &encode_planning_request(&unclaimed_req).unwrap(),
            &mut clock,
        )
        .err()
        .unwrap();
    assert_eq!(err.code(), "stale_lease");
    assert!(store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap()
        .is_empty());

    // 2. Claim gen 1 (lease until 10:01:00Z). Same-holder revision_conflict -> NOT recorded.
    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    let same_holder_rev = PlanningRequest {
        schema_version: 1,
        event_id: "ev-same-holder-rev".into(),
        expected_revision: w1.revision,
        scope: "root".into(),
        scope_revision: 99,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id.clone()]),
        operations: Some(vec![]),
        reason: "Wrong revision by current holder".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&same_holder_rev).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "revision_conflict"
    );
    assert!(store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap()
        .is_empty());

    // 3. Same-holder self-expiration (10:02:00Z >= 10:01:00Z, no relay) -> NOT recorded.
    clock.set("2026-12-28T10:02:00Z");
    let self_expired = PlanningRequest {
        schema_version: 1,
        event_id: "ev-self-expired".into(),
        expected_revision: w1.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id.clone()]),
        operations: Some(vec![]),
        reason: "Expired without relay".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&self_expired).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );
    assert!(store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap()
        .is_empty());

    // 4. Paused planning mission -> planning-decision-stopped, NOT recorded.
    let pause = PlanningRequest {
        schema_version: 1,
        event_id: "ev-pause".into(),
        expected_revision: w1.revision,
        reason: "Operator pause".into(),
        ..Default::default()
    };
    let w_paused = store
        .execute_external(
            &work_id,
            "planning.pause",
            &encode_planning_request(&pause).unwrap(),
            &mut clock,
        )
        .unwrap()
        .result
        .work;
    let paused_decide = PlanningRequest {
        schema_version: 1,
        event_id: "ev-paused-decide".into(),
        expected_revision: w_paused.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-other".into(),
        generation: 9,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "While paused".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&paused_decide).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "planning-decision-stopped"
    );
    assert!(store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap()
        .is_empty());
    store.close().unwrap();
}

#[test]
fn ld12_direct_superseded_refusal_access_control_and_tamper_fence_before_disk() {
    let dir = TempDir::new("ld12-access-control-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);

    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    clock.set("2026-12-28T10:02:00Z");
    let w2 = claim_scope(
        &mut store,
        &work_id,
        w1.revision,
        "ev-claim-2",
        "owner-deputy",
        300,
        &mut clock,
    );
    clock.set("2026-12-28T10:02:10Z");
    let late_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-acl".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "Late direct proposal for ACL test".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&late_req).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );

    // Active deputy reads verified evidence.
    let read = store
        .read_direct_superseded_planning_refusal(
            "ev-late-acl",
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:00Z",
        )
        .unwrap();
    assert_eq!(read.record.event_id, "ev-late-acl");
    assert!(read.artifact.path.starts_with(".swarm/planning-direct-refusal-"));
    assert!(!read.evidence_bytes.is_empty());

    // Tamper disk bytes: unauthorized callers MUST still receive stale_lease (fence before disk!).
    let artifact_path = dir.0.join(&read.artifact.path);
    std::fs::write(&artifact_path, b"{\"tampered\":true}").unwrap();

    for (holder, gen, rev_arg, at, expected) in [
        ("owner-old", 1, 1, "2026-12-28T10:03:00Z", "stale_lease"),
        ("mallory", 2, 1, "2026-12-28T10:03:00Z", "stale_lease"),
        ("owner-deputy", 2, 99, "2026-12-28T10:03:00Z", "revision_conflict"),
        ("owner-deputy", 2, 1, "2026-12-28T10:10:00Z", "stale_lease"),
    ] {
        let err = store
            .read_direct_superseded_planning_refusal("ev-late-acl", holder, gen, rev_arg, at)
            .err()
            .unwrap();
        assert_eq!(err.code(), expected, "caller {holder} must fail fence before disk");
    }

    // Active deputy detects disk tamper.
    let tamper_err = store
        .read_direct_superseded_planning_refusal(
            "ev-late-acl",
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:00Z",
        )
        .err()
        .unwrap();
    assert_eq!(tamper_err.code(), "planning-direct-refusal-artifact-conflict");
    store.close().unwrap();
}

#[test]
fn ld12_direct_superseded_refusal_handoff_idempotent_and_zero_closure() {
    let dir = TempDir::new("ld12-handoff-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);

    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    clock.set("2026-12-28T10:02:00Z");
    let w2 = claim_scope(
        &mut store,
        &work_id,
        w1.revision,
        "ev-claim-2",
        "owner-deputy",
        300,
        &mut clock,
    );
    clock.set("2026-12-28T10:02:10Z");
    let late_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-handoff".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "Late proposal to hand over".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&late_req).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );

    // Old holder cannot deliver handoff.
    let err_old = store
        .deliver_direct_superseded_refusal_handoff(
            "ev-late-handoff",
            "ev-ho-1",
            w2.revision,
            "owner-old",
            1,
            1,
            "2026-12-28T10:03:00Z",
        )
        .err()
        .unwrap();
    assert_eq!(err_old.code(), "stale_lease");

    // Deputy delivers handoff -> 1 handoff event, readable by read_planning_report, 0 closure.
    let w_after = store
        .deliver_direct_superseded_refusal_handoff(
            "ev-late-handoff",
            "ev-ho-1",
            w2.revision,
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:00Z",
        )
        .unwrap();
    let p = w_after.planning.as_ref().unwrap();
    assert_eq!(p.decisions, 0);
    assert_ne!(p.scopes.as_ref().unwrap()[0].state, "closed");
    let handoff_events: Vec<_> = p
        .inbox
        .as_ref()
        .unwrap()
        .iter()
        .filter(|e| e.id == "ev-ho-1" && e.kind == "handoff")
        .collect();
    assert_eq!(handoff_events.len(), 1);
    let report = read_planning_report(&dir.0, handoff_events[0], Some(1024 * 1024))
        .unwrap()
        .unwrap();
    assert!(report.text.contains("ev-late-handoff"));

    // Idempotent replay of same handoff_event_id returns existing Work without duplicating.
    let w_replay = store
        .deliver_direct_superseded_refusal_handoff(
            "ev-late-handoff",
            "ev-ho-1",
            w2.revision,
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:00Z",
        )
        .unwrap();
    assert_eq!(w_replay.revision, w_after.revision);
    assert_eq!(
        w_replay
            .planning
            .as_ref()
            .unwrap()
            .inbox
            .as_ref()
            .unwrap()
            .iter()
            .filter(|e| e.id == "ev-ho-1")
            .count(),
        1
    );
    store.close().unwrap();
}

#[test]
fn ld12_direct_superseded_refusal_bridges_to_relay_mandatory_hybrid() {
    struct CountingRecipient {
        closures: usize,
    }
    impl BusinessRecipient for CountingRecipient {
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

    let dir = TempDir::new("ld12-relay-bridge-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);

    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    clock.set("2026-12-28T10:02:00Z");
    let w2 = claim_scope(
        &mut store,
        &work_id,
        w1.revision,
        "ev-claim-2",
        "owner-deputy",
        300,
        &mut clock,
    );
    clock.set("2026-12-28T10:02:10Z");
    let late_req = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-bridge".into(),
        expected_revision: w2.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "Late proposal bridged with mandatory hybrid Ed25519+ML-DSA-65".into(),
        ..Default::default()
    };
    assert_eq!(
        store
            .execute_external(
                &work_id,
                "planning.decide",
                &encode_planning_request(&late_req).unwrap(),
                &mut clock,
            )
            .err()
            .unwrap()
            .code(),
        "stale_lease"
    );

    let rec = store
        .list_direct_planning_superseded_refusals(Some(&work_id))
        .unwrap()
        .pop()
        .unwrap();

    // Mandatory hybrid Ed25519 + ML-DSA-65 keys (corrected decision of 28 Dec 2026).
    let old_key = swarm_engine::HybridSigningKey::from_master_seed(&[11u8; 32]);
    let deputy_key = swarm_engine::HybridSigningKey::from_master_seed(&[22u8; 32]);
    let auth_key = swarm_engine::HybridSigningKey::from_master_seed(&[55u8; 32]);
    let mut registry = LocalIdentityRegistry::new();
    registry
        .register(
            LocalPrincipalIdentity::new("owner-old", old_key.verifying_key()).unwrap(),
        )
        .unwrap();
    registry
        .register(
            LocalPrincipalIdentity::new("owner-deputy", deputy_key.verifying_key()).unwrap(),
        )
        .unwrap();
    registry
        .register(
            LocalPrincipalIdentity::new("revocation-auth", auth_key.verifying_key()).unwrap(),
        )
        .unwrap();

    let relay_path = dir.0.join(".swarm").join("late-decision-relay.sqlite3");
    let mut relay = LateDecisionRelayStore::open(&relay_path).unwrap();
    // 1. Register lagging mandate (still owner-old gen 1) -> bridge MUST refuse.
    relay
        .register_scope(&work_id, "root", "owner-old", 1, 1, true)
        .unwrap();
    relay
        .grant_revocation_authority(&work_id, "root", "revocation-auth", "2026-12-28T10:00:00Z")
        .unwrap();
    let envelope = DecisionProposalEnvelope {
        schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
        proposal_id: "prop-ld12-1".into(),
        author_principal_id: "owner-old".into(),
        work_id: work_id.clone(),
        scope_id: "root".into(),
        generation: 1,
        scope_revision: 1,
        action: ProposalAction::CloseScope,
        evidence_digest: rec.artifact_sha3_512.clone(),
        expires_at: "2026-12-28T10:30:00Z".into(),
        reason: "Bridged late direct planning.decide refusal".into(),
    };
    let signed = SignedDecisionProposal::sign(envelope, &old_key).unwrap();
    let mut recipient = CountingRecipient { closures: 0 };

    let lag_err = store
        .bridge_direct_superseded_planning_refusal_to_relay(
            "ev-late-bridge",
            &mut relay,
            &signed,
            "2026-12-28T10:03:00Z",
            &registry,
            &mut recipient,
        )
        .err()
        .unwrap();
    assert_eq!(lag_err.code(), "planning-superseded-relay-mandate-not-superseded");
    assert_eq!(recipient.closures, 0);

    // 2. Apply mandatory hybrid Ed25519+ML-DSA-65 R4 revocation order transferring to owner-deputy gen 2.
    let rev_order = SignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
            order_id: "rev-ld12-bridge-01".into(),
            work_id: work_id.clone(),
            scope_id: "root".into(),
            authority_principal_id: "revocation-auth".into(),
            policy_version: "policy-v1".into(),
            expected_current_generation: 1,
            deputy_principal_id: "owner-deputy".into(),
            deputy_can_close: true,
            extra_authorized_readers: vec![],
            issued_at: "2026-12-28T10:02:00Z".into(),
        },
        &auth_key,
    )
    .unwrap();
    assert!(matches!(
        relay
            .apply_revocation_order(&rev_order, "2026-12-28T10:02:05Z", &registry)
            .unwrap(),
        RevocationOutcome::Applied { .. }
    ));

    let outcome = store
        .bridge_direct_superseded_planning_refusal_to_relay(
            "ev-late-bridge",
            &mut relay,
            &signed,
            "2026-12-28T10:03:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert_eq!(recipient.closures, 0);
    assert!(matches!(
        outcome,
        ProposalOutcome::Refused {
            evidence_piece_id: Some(_),
            ..
        }
    ));

    let metrics = relay
        .compute_window_metrics("2026-12-28T10:00:00Z", "2026-12-28T11:00:00Z")
        .unwrap();
    assert_eq!(metrics.stale_proposals.distinct_evaluated, 1);
    assert_eq!(metrics.stale_proposals.distinct_stale, 1);
    relay.close().unwrap();
    store.close().unwrap();
}

#[test]
fn ld12_review_regressions_concurrent_v37_upgrade_handoff_conflict_and_report_limit_cleanup() {
    use std::error::Error as StdError;
    use std::sync::{Arc, Barrier};
    use swarm_engine::{EngineSettingsChange, RootStoreError, SettingCap, SettingCount};

    // (a) Concurrent writable open on a legacy v37 database: both threads must succeed.
    let v37_dir = TempDir::new("ld12-concurrent-v37-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut init = RootStore::initialize(&v37_dir.0, &mut clock).unwrap();
    let (v37_work_id, _, _) = setup_planning_work(&mut init, &mut clock);
    init.close().unwrap();
    {
        let conn = Connection::open(v37_dir.0.join(".swarm").join("state.db")).unwrap();
        conn.execute_batch(
            "DROP TABLE direct_planning_superseded_refusal_events;
             DROP TABLE direct_planning_superseded_refusals;
             PRAGMA user_version = 37;",
        )
        .unwrap();
    }
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let p = v37_dir.0.clone();
        let b = Arc::clone(&barrier);
        let wid = v37_work_id.clone();
        handles.push(std::thread::spawn(move || {
            b.wait();
            let s = RootStore::open(&p, true).expect("concurrent v37->v38 open must succeed");
            assert_eq!(s.read_work(&wid).unwrap().id, wid);
            s.close().unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    {
        let conn = Connection::open(v37_dir.0.join(".swarm").join("state.db")).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA main.user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 38);
    }

    // (b) Conflicting handoff_event_id reuse must refuse with event_conflict.
    let dir = TempDir::new("ld12-review-reg-");
    let mut clock = FixedClock::new("2026-12-28T10:00:00Z");
    let mut store = RootStore::initialize(&dir.0, &mut clock).unwrap();
    let (work_id, rev, inbox_event_id) = setup_planning_work(&mut store, &mut clock);
    let w1 = claim_scope(&mut store, &work_id, rev, "ev-claim-1", "owner-old", 60, &mut clock);
    clock.set("2026-12-28T10:02:00Z");
    let w2 = claim_scope(
        &mut store,
        &work_id,
        w1.revision,
        "ev-claim-2",
        "owner-deputy",
        300,
        &mut clock,
    );
    clock.set("2026-12-28T10:02:10Z");
    for ev in ["ev-late-a", "ev-late-b"] {
        let late = PlanningRequest {
            schema_version: 1,
            event_id: ev.into(),
            expected_revision: w2.revision,
            scope: "root".into(),
            scope_revision: 1,
            holder: "owner-old".into(),
            generation: 1,
            input_events: Some(vec![inbox_event_id.clone()]),
            operations: Some(vec![]),
            reason: format!("Late proposal {ev}"),
            ..Default::default()
        };
        assert_eq!(
            store
                .execute_external(
                    &work_id,
                    "planning.decide",
                    &encode_planning_request(&late).unwrap(),
                    &mut clock,
                )
                .err()
                .unwrap()
                .code(),
            "stale_lease"
        );
    }
    let handed = store
        .deliver_direct_superseded_refusal_handoff(
            "ev-late-a",
            "ev-ho-shared",
            w2.revision,
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:00Z",
        )
        .unwrap();
    let conflict_err = store
        .deliver_direct_superseded_refusal_handoff(
            "ev-late-b",
            "ev-ho-shared",
            handed.revision,
            "owner-deputy",
            2,
            1,
            "2026-12-28T10:03:05Z",
        )
        .err()
        .expect("conflicting handoff_event_id must refuse");
    assert_eq!(conflict_err.code(), "event_conflict");

    // (c) planning_report_limit exceeded surfaces chained RootStoreError::Cleanup
    // preserving primary stale_lease, with 0 Work mutation and 0 orphan artifact.
    let current_settings = store.settings().unwrap();
    let mut tightened = current_settings.values.clone();
    tightened.planning_report_max_bytes = Some(SettingCap(Some(SettingCount(64))));
    let change = EngineSettingsChange {
        schema_version: current_settings.schema_version,
        event_id: "ev-tighten-report-limit".into(),
        expected_revision: current_settings.revision,
        values: tightened,
        reason: "Tighten planning report limit to verify LD12 cleanup chaining".into(),
        preview_token: String::new(),
    };
    let preview = store.preview_settings(&change).unwrap();
    let mut apply = change;
    apply.preview_token = preview.preview_token;
    store.apply_settings(&apply, &mut clock).unwrap();

    let before_cap = store.read_work(&work_id).unwrap();
    let files_before: usize = std::fs::read_dir(dir.0.join(".swarm"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("planning-direct-refusal-")
        })
        .count();
    let late_over_cap = PlanningRequest {
        schema_version: 1,
        event_id: "ev-late-over-cap".into(),
        expected_revision: before_cap.revision,
        scope: "root".into(),
        scope_revision: 1,
        holder: "owner-old".into(),
        generation: 1,
        input_events: Some(vec![inbox_event_id]),
        operations: Some(vec![]),
        reason: "Late proposal exceeding 64-byte planning_report_max_bytes cap".into(),
        ..Default::default()
    };
    let cap_err = store
        .execute_external(
            &work_id,
            "planning.decide",
            &encode_planning_request(&late_over_cap).unwrap(),
            &mut clock,
        )
        .err()
        .expect("refusal + report-limit persistence error must surface");
    match &cap_err {
        RootStoreError::Cleanup { primary, cleanup } => {
            assert_eq!(
                primary.as_deref().map(RootStoreError::code),
                Some("stale_lease")
            );
            assert_eq!(cleanup.code(), "planning-direct-refusal-report-limit");
        }
        other => panic!("expected RootStoreError::Cleanup, got {other:?}"),
    }
    assert!(cap_err.source().is_some());
    assert_eq!(store.read_work(&work_id).unwrap(), before_cap);
    let files_after: usize = std::fs::read_dir(dir.0.join(".swarm"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("planning-direct-refusal-")
        })
        .count();
    assert_eq!(files_after, files_before, "report-limit refusal must leave zero orphan artifact");
    store.close().unwrap();
}
