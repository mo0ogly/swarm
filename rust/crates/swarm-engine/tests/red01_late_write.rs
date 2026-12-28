//! RED_01 synthetic SQLite effect and the existing Linux PQ04 Rust decision.
#![cfg(target_os = "linux")]
use rusqlite::{params, Connection};
use swarm_protection_contract::effect_ordering::{
    reconcile_independent_effect, AgreementBinding, IndependentLedgerEntry, ReconcileVerdict,
};

const SCOPE: &str = "queue-blue";
const ACTION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PARAMETERS: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn expected(generation: u64) -> AgreementBinding {
    AgreementBinding {
        intent_id: "A".into(), action_digest: ACTION.into(),
        attempt_id: format!("A-{generation}"), authority_version: 3,
        sink_id: SCOPE.into(), parameters_digest: PARAMETERS.into(),
    }
}

fn late_write_case(original_first: bool) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("recipient.db");
    let writer = Connection::open(&path).unwrap();
    writer.execute_batch(include_str!("red01/receiver.sql")).unwrap();
    // This fixture binds the entire stable operation as the terms value.
    let terms = serde_json::to_string(&(ACTION, PARAMETERS, SCOPE, 3_u64)).unwrap();
    writer.execute("INSERT INTO operation(intent, terms) VALUES ('A', ?1)", [&terms]).unwrap();
    let witness = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let send = |generation: i64| writer.execute(
        "INSERT INTO delivery VALUES ('A', ?1, ?2)", params![&terms, generation]
    );
    let after_zero = reconcile_independent_effect(&expected(1), 0, 0, &[], false).unwrap();
    assert_eq!(after_zero, ReconcileVerdict::UnknownIncompleteObservation);
    if original_first { send(1).unwrap(); }
    writer.execute("INSERT INTO close_original VALUES ('A', ?1)", [&terms]).unwrap();
    assert!(send(1).is_err(), "old request must be denied at the receiver");
    // Duplicate recovery requests carrying generation 2 cannot create another effect.
    send(2).unwrap();
    send(2).unwrap();

    let mut query = witness.prepare("SELECT rowid, intent, terms, generation FROM effect ORDER BY rowid").unwrap();
    let rows = query.query_map([], |row| Ok((
        row.get::<_, i64>(0)?, row.get::<_, String>(1)?,
        row.get::<_, String>(2)?, row.get::<_, i64>(3)?
    ))).unwrap();
    let mut entries = Vec::new();
    for row in rows {
        let (seq, intent, stored_terms, generation) = row.unwrap();
        let seq = u64::try_from(seq).expect("receiver rowid must be nonnegative");
        let generation = u64::try_from(generation).expect("receiver generation must be nonnegative");
        let (action, parameters, sink, authority): (String, String, String, u64) =
            serde_json::from_str(&stored_terms).unwrap();
        entries.push(IndependentLedgerEntry {
            seq, attempt_id: format!("{intent}-{generation}"), intent_id: intent,
            action_digest: action, authority_version: authority, sink_id: sink,
            parameters_digest: parameters,
        });
    }
    assert_eq!(entries.len(), 1);
    let generation = if original_first { 1 } else { 2 };
    // All writers in this fixture have returned; the reader scanned the whole table.
    let last = entries[0].seq;
    assert_eq!(reconcile_independent_effect(&expected(generation), 0, last, &entries, true).unwrap(),
               ReconcileVerdict::CommittedExact);
    assert_eq!(reconcile_independent_effect(&expected(3 - generation), 0, last, &entries, true).unwrap(),
               ReconcileVerdict::RefusedParameterSubstitution);
}

#[test]
fn original_commits_before_seal() { late_write_case(true); }

#[test]
fn delayed_original_reaches_sealed_receiver() { late_write_case(false); }
