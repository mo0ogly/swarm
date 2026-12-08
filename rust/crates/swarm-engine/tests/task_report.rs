#![cfg(target_os = "linux")]
#[path = "support/task_report.rs"]
mod support;
use swarm_engine::{RootStore, SystemEnvironment, WorkEngine};
/// Valid witness precedes an event INSERT fault after staged Work mutation.
/// Complete rollback preserves Work/events/agent/receipt, then identical intent
/// recovers after only the owned TEMP trigger is removed; replay adds nothing.
#[test]
fn task_report_event_failure_rolls_back_and_identical_intent_recovers() {
    let witness = support::Fixture::new();
    let mut s = RootStore::open(&witness.root, true).unwrap();
    s.execute_external(
        &witness.work,
        "task.submit",
        &witness.request("witness"),
        &mut SystemEnvironment,
    )
    .unwrap();
    s.close().unwrap();
    let f = support::Fixture::new();
    let s = RootStore::open(&f.root, false).unwrap();
    let settings = s.settings().unwrap();
    s.close().unwrap();
    let mut db = rusqlite::Connection::open(f.root.join(".swarm/state.db")).unwrap();
    swarm_engine::register_identity_plan_projection(&db).unwrap();
    let snapshot = |db: &rusqlite::Connection| {
        let w = swarm_engine::read_recorded_work(db, &f.work).unwrap();
        let events = db
            .query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap();
        let agent = swarm_engine::read_agent(db, "session").unwrap();
        let receipt = db
            .query_row(
                "SELECT state,amount FROM reservations WHERE agent_id='session'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
            )
            .unwrap();
        (w, events, agent, receipt)
    };
    let before = snapshot(&db);
    let limits = settings.values.mutation_limits().unwrap();
    let request = f.request("submit");
    db.execute_batch("CREATE TEMP TRIGGER report_fault BEFORE INSERT ON main.events WHEN NEW.kind='task.submit' BEGIN SELECT RAISE(ABORT,'PRIVATE event fault'); END;").unwrap();
    let error = WorkEngine::new(&mut db, &f.root, &mut SystemEnvironment, &limits)
        .with_planning_settings(&settings)
        .execute_external(&f.work, "task.submit", &request)
        .unwrap_err();
    assert!(!error.to_string().contains("PRIVATE"));
    assert!(db.is_autocommit());
    assert_eq!(snapshot(&db), before);
    db.execute_batch("DROP TRIGGER report_fault").unwrap();
    let result = WorkEngine::new(&mut db, &f.root, &mut SystemEnvironment, &limits)
        .with_planning_settings(&settings)
        .execute_external(&f.work, "task.submit", &request)
        .unwrap();
    assert!(!result.replayed);
    assert_eq!(result.work.tasks.as_ref().unwrap()[0].status, "submitted");
    assert_eq!(
        result.work.tasks.as_ref().unwrap()[0].attempts,
        before.0.tasks.as_ref().unwrap()[0].attempts
    );
    let after = snapshot(&db);
    assert_eq!(after.2, before.2);
    assert_eq!(after.3, before.3);
    assert!(
        WorkEngine::new(&mut db, &f.root, &mut SystemEnvironment, &limits)
            .with_planning_settings(&settings)
            .execute_external(&f.work, "task.submit", &request)
            .unwrap()
            .replayed
    );
    assert_eq!(snapshot(&db), after);
    db.close().unwrap();
}

/// Lost-response resume: a fresh event id carrying the current revision
/// reconciles an already-submitted task with zero planning mutation, exactly
/// one applied journal row, and a resumed journal row; a divergent resume
/// refuses after rollback with a logged refusal row; an unknown-origin gate
/// refusal is also journaled post-rollback. Fixture-only storage double.
#[test]
fn task_report_resume_reconciles_and_journal_follows_state() {
    let f = support::Fixture::new();
    let s = RootStore::open(&f.root, false).unwrap();
    let settings = s.settings().unwrap();
    s.close().unwrap();
    let mut db = rusqlite::Connection::open(f.root.join(".swarm/state.db")).unwrap();
    swarm_engine::register_identity_plan_projection(&db).unwrap();
    let limits = settings.values.mutation_limits().unwrap();
    macro_rules! engine {
        ($db:expr) => {
            WorkEngine::new($db, &f.root, &mut SystemEnvironment, &limits)
                .with_planning_settings(&settings)
        };
    }
    let count = |db: &rusqlite::Connection, kind: &str| -> i64 {
        db.query_row(
            "SELECT count(*) FROM agent_logs WHERE kind=?",
            [kind],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    // Liaison durable non managée : la tâche du double de stockage porte une
    // revalidation vide ; le premier apply y écrit report/report_hash (même
    // transaction que la transition) — la reprise la relit.
    // EN: unmanaged durable binding: the storage-double task carries an empty
    // revalidation; the first apply writes report/report_hash into it (same
    // transaction as the transition) — the resume reads it back.
    let mut w = swarm_engine::read_recorded_work(&db, &f.work).unwrap();
    w.tasks.as_mut().unwrap()[0].revalidation =
        Some(Box::new(swarm_engine::Revalidation::default()));
    db.execute(
        "UPDATE works SET body=? WHERE id=?",
        rusqlite::params![swarm_engine::encode_model(&w).unwrap(), f.work],
    )
    .unwrap();
    // T1: fresh submit — Applied, exactly one applied row, one handoff.
    let result = engine!(&mut db)
        .execute_external(&f.work, "task.submit", &f.request("submit-a"))
        .unwrap();
    assert!(!result.replayed);
    assert_eq!(result.work.tasks.as_ref().unwrap()[0].status, "submitted");
    assert_eq!(count(&db, "task.submit.applied"), 1);
    let applied = |db: &rusqlite::Connection| {
        db.query_row(
            "SELECT message FROM agent_logs WHERE kind='task.submit.applied'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    };
    let message = applied(&db);
    assert!(message.contains(&format!("report_sha256={:x}", {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"Controlled report\n")
    })));
    assert!(!message.contains("handoff.md")); // pas de chemin privé dans le journal.
    // T2: lost-response resume — new event id, fresh expected_revision (3
    // after the submit bumped revision 2 -> 3), identical terms.
    let resume_request = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1, "event_id": "submit-b", "expected_revision": 3,
        "id": "task", "agent_id": "session",
        "report_path": "handoff.md",
        "report_sha256": sha(b"Controlled report\n")
    }))
    .unwrap();
    let resumed = engine!(&mut db)
        .execute_external(&f.work, "task.submit", &resume_request)
        .unwrap();
    assert!(!resumed.replayed); // Reconciled est un Ok ordinaire, pas un rejeu.
    assert_eq!(resumed.work.revision, 3); // zéro mutation : révision inchangée.
    assert_eq!(count(&db, "task.submit.applied"), 1); // pas de second applied.
    assert_eq!(count(&db, "task.submit.resumed"), 1);
    // T2bis: the resume event is not recorded (no mutation, early return
    // before stage_recorded_change) — its event id does not replay through
    // the recorded-command path. A re-emission reconciles again with zero
    // new journal rows (one decision = at most one row).
    let re_emitted = engine!(&mut db)
        .execute_external(&f.work, "task.submit", &resume_request)
        .unwrap();
    assert!(!re_emitted.replayed);
    assert_eq!(re_emitted.work.revision, 3);
    assert_eq!(count(&db, "task.submit.resumed"), 1);
    assert_eq!(count(&db, "task.submit.applied"), 1);
    // T3: divergent resume refuses with no mutation and a logged refusal.
    let before = swarm_engine::read_recorded_work(&db, &f.work).unwrap();
    let divergent = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1, "event_id": "submit-c", "expected_revision": 3,
        "id": "task", "agent_id": "session",
        "report_path": "handoff.md",
        "report_sha256": sha(b"Other bytes\n")
    }))
    .unwrap();
    let error = engine!(&mut db)
        .execute_external(&f.work, "task.submit", &divergent)
        .unwrap_err();
    // Le rapprochement passe avant toute relecture de fichier : une
    // divergence d'artefact refuse par la porte de reprise.
    // EN: reconciliation runs before any file re-read: an artifact divergence
    // refuses through the resume gate.
    assert_eq!(error.code(), "task-report-reconcile-artifact-mismatch");
    assert_eq!(swarm_engine::read_recorded_work(&db, &f.work).unwrap(), before);
    assert_eq!(count(&db, "task.submit.refused"), 1);
    // T7: refusal row carries the claimed agent id, the stable code, no path.
    let refusal = |db: &rusqlite::Connection| {
        db.query_row(
            "SELECT agent_id, message FROM agent_logs WHERE kind='task.submit.refused'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap()
    };
    let (agent_id, refusal_message) = refusal(&db);
    assert_eq!(agent_id, "session");
    assert!(refusal_message.contains("code=task-report-reconcile-artifact-mismatch"));
    assert!(!refusal_message.contains("handoff.md"));
    db.close().unwrap();
}

/// Unmanaged mandate gate: a completed operator agent without mission passes;
/// an unknown origin refuses at the point of effect before any mutation, with
/// the refusal journaled post-rollback on the claimed agent id. Fixture-only.
#[test]
fn task_report_unmanaged_gate_refuses_unknown_origin_and_journals() {
    let f = support::Fixture::new();
    let s = RootStore::open(&f.root, false).unwrap();
    let settings = s.settings().unwrap();
    s.close().unwrap();
    let mut db = rusqlite::Connection::open(f.root.join(".swarm/state.db")).unwrap();
    swarm_engine::register_identity_plan_projection(&db).unwrap();
    // T6: unknown origin — patched agent body at the storage double level.
    db.execute(
        "UPDATE agents SET body=json_set(body,'$.origin','tier-externe') WHERE id='session'",
        [],
    )
    .unwrap();
    let limits = settings.values.mutation_limits().unwrap();
    let error = WorkEngine::new(&mut db, &f.root, &mut SystemEnvironment, &limits)
        .with_planning_settings(&settings)
        .execute_external(&f.work, "task.submit", &f.request("gate-refused"))
        .unwrap_err();
    assert_eq!(error.code(), "task-report-mandate-origin-unknown");
    let w = swarm_engine::read_recorded_work(&db, &f.work).unwrap();
    assert_eq!(w.tasks.as_ref().unwrap()[0].status, "blocked"); // zéro mutation.
    let (agent_id, message): (String, String) = db
        .query_row(
            "SELECT agent_id, message FROM agent_logs WHERE kind='task.submit.refused'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap();
    assert_eq!(agent_id, "session");
    assert!(message.contains("code=task-report-mandate-origin-unknown"));
    assert!(!message.contains("handoff.md"));
    db.close().unwrap();
}

/// Hash actual fixture bytes, independent of any identity/quality assertion.
fn sha(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(b))
}
