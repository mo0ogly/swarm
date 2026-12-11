//! Register of operator corrections addressed to a task's running attempt.
//!
//! An operator may record one correction for the attempt a task is running.
//! It is delivered at most once, to the next attempt the engine creates for
//! that task, in the transaction that creates it, and never by rewriting the
//! task's persistent instructions (`Task.next`). If another attempt replaced
//! the addressed one first, the correction becomes stale instead of reaching
//! an agent it was not written for. The operator may withdraw it while it is
//! still waiting.
//!
//! The register records facts only: recorded, delivered (with the attempt that
//! received it), withdrawn, stale. It proves that the engine wrote the text
//! into the next attempt's launch, not that an agent read, understood or
//! applied it. A row grants nothing: no permission, scope, budget, provider
//! or acceptance is ever derived from the text.
//!
//! Scalar SQL columns only, created on first use inside the caller's
//! transaction, with an exact schema check like the review progress register.
use crate::{agent_launch::query, AgentLaunchError as E};
use rusqlite::{params, Connection};

/// Lifecycle of one correction. `Recorded` is the only open state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Waiting for the next attempt of its task.
    Recorded,
    /// Written into the launch of the next attempt (`delivered_attempt`).
    Delivered,
    /// Withdrawn by the operator before any delivery.
    Withdrawn,
    /// Another attempt replaced the addressed one before delivery.
    Stale,
}

impl State {
    /// Stored spelling; protocol data, not operator policy.
    fn text(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::Delivered => "delivered",
            Self::Withdrawn => "withdrawn",
            Self::Stale => "stale",
        }
    }
    /// Decode a stored spelling; an unknown word refuses instead of defaulting.
    fn parse(text: &str) -> Result<Self, E> {
        Ok(match text {
            "recorded" => Self::Recorded,
            "delivered" => Self::Delivered,
            "withdrawn" => Self::Withdrawn,
            "stale" => Self::Stale,
            _ => return Err(E::Refused("operator-correction-state-unknown")),
        })
    }
}

/// Whether a correction may move from `from` to `to`. Only an open
/// correction moves, and only once, to one of the three closed states.
pub(crate) fn allowed(from: State, to: State) -> bool {
    from == State::Recorded && to != State::Recorded
}

/// One stored correction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Correction {
    pub id: String,
    pub work_id: String,
    pub task_id: String,
    /// The attempt the operator addressed; delivery requires it to still be
    /// the latest attempt when the next one is created.
    pub attempt_id: String,
    /// Work revision observed by the operator when recording.
    pub work_revision: i64,
    pub actor: String,
    pub recorded_at: String,
    pub text: String,
    pub state: State,
    /// Increases by one per transition; the compare-and-swap key.
    pub sequence: i64,
    pub delivered_attempt: Option<String>,
    pub closed_at: Option<String>,
}

/// Request to record a correction. The caller has already authenticated the
/// operator and checked their right on the task; this module checks shape,
/// size and uniqueness only.
pub(crate) struct NewCorrection<'a> {
    pub id: &'a str,
    pub work_id: &'a str,
    pub task_id: &'a str,
    pub attempt_id: &'a str,
    pub work_revision: i64,
    pub actor: &'a str,
    pub at: &'a str,
    pub text: &'a str,
}

const TABLE: &str = "operator_corrections";
const INDEX: &str = "operator_corrections_open";
const DDL: &str = "CREATE TABLE operator_corrections(id TEXT PRIMARY KEY,work_id TEXT NOT NULL REFERENCES works(id),task_id TEXT NOT NULL,attempt_id TEXT NOT NULL,work_revision INTEGER NOT NULL CHECK(work_revision>=0),actor TEXT NOT NULL,recorded_at TEXT NOT NULL,text TEXT NOT NULL CHECK(length(text)>0),state TEXT NOT NULL CHECK(state IN ('recorded','delivered','withdrawn','stale')),sequence INTEGER NOT NULL CHECK(sequence>=1),delivered_attempt TEXT,closed_at TEXT,CHECK((state='recorded' AND closed_at IS NULL AND delivered_attempt IS NULL) OR (state='delivered' AND closed_at IS NOT NULL AND delivered_attempt IS NOT NULL) OR (state IN ('withdrawn','stale') AND closed_at IS NOT NULL AND delivered_attempt IS NULL)))";
const INDEX_DDL: &str = "CREATE UNIQUE INDEX operator_corrections_open ON operator_corrections(work_id,task_id) WHERE state='recorded'";

/// Mutation requires the caller's transaction.
fn transaction(db: &Connection) -> Result<(), E> {
    if db.is_autocommit() {
        return Err(E::Refused("operator-correction-transaction-required"));
    }
    Ok(())
}

/// Read the exact stored definition of one schema object, refusing duplicates.
fn definition(db: &Connection, name: &str) -> Result<Option<(String, String)>, E> {
    query(db, "SELECT type,sql FROM main.sqlite_schema WHERE name=?", [name], |rows| {
        let row = rows.next()?.map(|r| Ok::<_, rusqlite::Error>((r.get(0)?, r.get(1)?))).transpose()?;
        if rows.next()?.is_some() {
            return Err(E::Refused("operator-correction-schema-duplicate"));
        }
        Ok(row)
    })
}

/// Recognize the exact register schema, read-only. `false` when the table and
/// its index are both absent (no correction was ever recorded). Any other
/// combination or definition refuses. SQLite causes propagate.
pub(crate) fn schema(db: &Connection) -> Result<bool, E> {
    match (definition(db, TABLE)?, definition(db, INDEX)?) {
        (None, None) => Ok(false),
        (Some(table), Some(index)) if table == ("table".into(), DDL.into()) && index == ("index".into(), INDEX_DDL.into()) => Ok(true),
        _ => Err(E::Refused("operator-correction-schema-invalid")),
    }
}

/// Engine identifiers only; free text is not an identifier.
fn named(value: &str) -> bool {
    swarm_identity_contract::name(value.as_bytes())
}

/// Validate one row's shape against its state before every use.
fn valid(row: &Correction) -> Result<(), E> {
    let shape = match row.state {
        State::Recorded => row.closed_at.is_none() && row.delivered_attempt.is_none(),
        State::Delivered => row.closed_at.is_some() && row.delivered_attempt.as_deref().is_some_and(named),
        State::Withdrawn | State::Stale => row.closed_at.is_some() && row.delivered_attempt.is_none(),
    };
    if !shape
        || !named(&row.id)
        || !named(&row.work_id)
        || !named(&row.task_id)
        || !named(&row.attempt_id)
        || row.work_revision < 0
        || row.sequence < 1
        || row.text.trim().is_empty()
    {
        return Err(E::Refused("operator-correction-row-invalid"));
    }
    Ok(())
}

const COLUMNS: &str = "id,work_id,task_id,attempt_id,work_revision,actor,recorded_at,text,state,sequence,delivered_attempt,closed_at";

/// Decode one row selected with `COLUMNS`, then validate it.
fn decode(r: &rusqlite::Row<'_>) -> Result<Correction, E> {
    let state: String = r.get(8)?;
    let value = Correction {
        id: r.get(0)?,
        work_id: r.get(1)?,
        task_id: r.get(2)?,
        attempt_id: r.get(3)?,
        work_revision: r.get(4)?,
        actor: r.get(5)?,
        recorded_at: r.get(6)?,
        text: r.get(7)?,
        state: State::parse(&state)?,
        sequence: r.get(9)?,
        delivered_attempt: r.get(10)?,
        closed_at: r.get(11)?,
    };
    valid(&value)?;
    Ok(value)
}

/// Read one correction by id; `None` when the register or the row is absent.
pub(crate) fn get(db: &Connection, id: &str) -> Result<Option<Correction>, E> {
    if !schema(db)? {
        return Ok(None);
    }
    query(db, &format!("SELECT {COLUMNS} FROM operator_corrections WHERE id=?"), [id], |rows| {
        rows.next()?.map(decode).transpose()
    })
}

/// The open correction of one task, if any. Read-only; `None` before the
/// register exists.
pub(crate) fn pending(db: &Connection, work_id: &str, task_id: &str) -> Result<Option<Correction>, E> {
    if !schema(db)? {
        return Ok(None);
    }
    query(
        db,
        &format!("SELECT {COLUMNS} FROM operator_corrections WHERE work_id=? AND task_id=? AND state='recorded'"),
        params![work_id, task_id],
        |rows| {
            let found = rows.next()?.map(decode).transpose()?;
            if rows.next()?.is_some() {
                return Err(E::Refused("operator-correction-open-duplicate"));
            }
            Ok(found)
        },
    )
}

/// Every correction of one task, oldest first, for the receipt display.
pub(crate) fn history(db: &Connection, work_id: &str, task_id: &str) -> Result<Vec<Correction>, E> {
    if !schema(db)? {
        return Ok(Vec::new());
    }
    query(
        db,
        &format!("SELECT {COLUMNS} FROM operator_corrections WHERE work_id=? AND task_id=? ORDER BY rowid"),
        params![work_id, task_id],
        |rows| {
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push(decode(r)?);
            }
            Ok(out)
        },
    )
}

/// Record one correction (state `Recorded`, sequence 1) in the caller's
/// transaction, creating the register on first use. `max_bytes` is the
/// operator's saved limit (`None`: no limit). Refuses a malformed id, an
/// empty or whitespace-only text, a text over the limit, a second open
/// correction for the same task (`operator-correction-already-pending`) and
/// an id already used. Every error requires caller rollback.
pub(crate) fn record(db: &Connection, new: &NewCorrection<'_>, max_bytes: Option<usize>) -> Result<Correction, E> {
    transaction(db)?;
    if new.text.trim().is_empty() {
        return Err(E::Refused("operator-correction-text-empty"));
    }
    if max_bytes.is_some_and(|cap| new.text.len() > cap) {
        return Err(E::Refused("operator-correction-text-too-long"));
    }
    let fresh = Correction {
        id: new.id.into(),
        work_id: new.work_id.into(),
        task_id: new.task_id.into(),
        attempt_id: new.attempt_id.into(),
        work_revision: new.work_revision,
        actor: new.actor.into(),
        recorded_at: new.at.into(),
        text: new.text.into(),
        state: State::Recorded,
        sequence: 1,
        delivered_attempt: None,
        closed_at: None,
    };
    valid(&fresh)?;
    if !schema(db)? {
        db.execute_batch(DDL)?;
        db.execute_batch(INDEX_DDL)?;
    }
    if pending(db, new.work_id, new.task_id)?.is_some() {
        return Err(E::Refused("operator-correction-already-pending"));
    }
    if get(db, new.id)?.is_some() {
        return Err(E::Refused("operator-correction-id-used"));
    }
    if db.execute(
        "INSERT INTO operator_corrections(id,work_id,task_id,attempt_id,work_revision,actor,recorded_at,text,state,sequence) VALUES(?,?,?,?,?,?,?,?,'recorded',1)",
        params![fresh.id, fresh.work_id, fresh.task_id, fresh.attempt_id, fresh.work_revision, fresh.actor, fresh.recorded_at, fresh.text],
    )? != 1
    {
        return Err(E::Refused("operator-correction-insert"));
    }
    match get(db, new.id)? {
        Some(stored) if stored == fresh => { event(db, &fresh)?; Ok(fresh) },
        _ => Err(E::Refused("operator-correction-insert-readback")),
    }
}

/// Append one content-free structured transition to the existing activity log.
/// Caller owns the mutation transaction. Exact readback precedes success;
/// failure propagates and requires rollback, so no successful state lacks its
/// event. Preview rollback and command replay cannot publish a duplicate.
fn event(db: &Connection, row: &Correction) -> Result<(), E> {
    transaction(db)?;
    let value = crate::operator_correction_request::CorrectionTransition {
        schema_version: 1, correction_id: row.id.clone(), task_id: row.task_id.clone(),
        attempt_id: row.attempt_id.clone(), delivered_attempt: row.delivered_attempt.clone(),
        state: row.state.text().into(), sequence: row.sequence,
        at: row.closed_at.as_ref().unwrap_or(&row.recorded_at).clone(),
    };
    value.validate()?;
    let message = serde_json::to_string(&value).map_err(|e| E::caused("operator-correction-event-encoding", e))?;
    let seq: i64 = query(db, "INSERT INTO main.cockpit_events(work_id,at,kind,message) VALUES(?,?,'operator-correction',?) RETURNING seq",
        params![row.work_id,value.at,message], |rows| Ok(rows.next()?.ok_or(E::Refused("operator-correction-event-not-recorded"))?.get(0)?))?;
    let actual: (String,String,String,String) = query(db,
        "SELECT work_id,at,kind,message FROM main.cockpit_events WHERE seq=?", [seq],
        |rows| { let r=rows.next()?.ok_or(E::Refused("operator-correction-event-readback"))?; Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)) })?;
    if actual != (row.work_id.clone(),value.at,"operator-correction".into(),message) {
        return Err(E::Refused("operator-correction-event-readback"));
    }
    Ok(())
}

/// Close an open correction by compare-and-swap on its observed sequence.
fn close(db: &Connection, old: &Correction, to: State, delivered: Option<&str>, at: &str) -> Result<Correction, E> {
    transaction(db)?;
    valid(old)?;
    if !allowed(old.state, to) {
        return Err(E::Refused("operator-correction-transition-invalid"));
    }
    let mut new = old.clone();
    new.state = to;
    new.sequence = old.sequence + 1;
    new.delivered_attempt = delivered.map(Into::into);
    new.closed_at = Some(at.into());
    valid(&new)?;
    if db.execute(
        "UPDATE operator_corrections SET state=?,sequence=?,delivered_attempt=?,closed_at=? WHERE id=? AND sequence=? AND state='recorded'",
        params![new.state.text(), new.sequence, new.delivered_attempt, new.closed_at, old.id, old.sequence],
    )? != 1
    {
        return Err(E::Refused("operator-correction-state-changed"));
    }
    match get(db, &old.id)? {
        Some(stored) if stored == new => { event(db, &new)?; Ok(new) },
        _ => Err(E::Refused("operator-correction-update-readback")),
    }
}

/// Withdraw an open correction. `expected_sequence` is the sequence the
/// operator observed: a correction delivered, withdrawn or made stale in the
/// meantime refuses with `operator-correction-state-changed` and is left as
/// it is. An unknown id refuses.
pub(crate) fn withdraw(db: &Connection, id: &str, expected_sequence: i64, at: &str) -> Result<Correction, E> {
    transaction(db)?;
    let current = get(db, id)?.ok_or(E::Refused("operator-correction-unknown"))?;
    if current.sequence != expected_sequence || current.state != State::Recorded {
        return Err(E::Refused("operator-correction-state-changed"));
    }
    close(db, &current, State::Withdrawn, None, at)
}

/// Deliver the open correction of a task to the attempt being created, in the
/// transaction that creates it. `replaced_attempt` is the task's latest
/// attempt before this one. When the correction addressed that attempt, it
/// becomes `Delivered` to `new_attempt` and its text, prefixed with its exact
/// `Correction-ID` correlation reference (no authority), is returned for the
/// launch; when it addressed an earlier attempt, it becomes `Stale` and
/// `None` is returned. No open correction, or no register, returns `None`.
/// A second call for the same correction finds it closed and returns `None`:
/// delivery happens at most once.
pub(crate) fn deliver(
    db: &Connection,
    work_id: &str,
    task_id: &str,
    replaced_attempt: &str,
    new_attempt: &str,
    at: &str,
) -> Result<Option<String>, E> {
    transaction(db)?;
    let Some(open) = pending(db, work_id, task_id)? else {
        return Ok(None);
    };
    if !named(new_attempt) || new_attempt == replaced_attempt {
        return Err(E::Refused("operator-correction-attempt-invalid"));
    }
    if open.attempt_id == replaced_attempt {
        let delivered = close(db, &open, State::Delivered, Some(new_attempt), at)?;
        Ok(Some(format!("Correction-ID: {}\n{}", delivered.id, delivered.text)))
    } else {
        close(db, &open, State::Stale, None, at)?;
        Ok(None)
    }
}

/// Receipt line of one correction, for the operator's display (CR-T5). The
/// states are facts recorded by the engine: `delivered` proves the text was
/// written into that attempt's launch, not that the agent read or applied it.
/// The text is returned as recorded; its display follows the reader's rights
/// on the Work.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct OperatorCorrectionView {
    pub id: String,
    pub task_id: String,
    pub attempt_id: String,
    pub work_revision: i64,
    pub actor: String,
    pub recorded_at: String,
    pub text: String,
    pub state: &'static str,
    pub sequence: i64,
    pub delivered_attempt: Option<String>,
    pub closed_at: Option<String>,
    /// Decision observed in the engine register; never agent acceptance.
    pub engine_decision: &'static str,
    pub engine_decision_at: String,
    /// No Route-B acknowledgement protocol is implemented by this Route-A view.
    pub agent_decision: &'static str,
    pub effect: &'static str,
    pub effect_at: Option<String>,
    pub report_sha256: Option<String>,
    pub report_status: &'static str,

}

/// Every correction of one task as receipt lines, oldest first; `[]` before
/// the register exists. Read-only; invalid stored rows refuse.
pub(crate) fn views(db: &Connection, work_id: &str, task_id: &str) -> Result<Vec<OperatorCorrectionView>, E> {
    Ok(history(db, work_id, task_id)?
        .into_iter()
        .map(|c| OperatorCorrectionView {
            id: c.id,
            task_id: c.task_id,
            attempt_id: c.attempt_id,
            work_revision: c.work_revision,
            actor: c.actor,
            recorded_at: c.recorded_at.clone(),
            text: c.text,
            state: c.state.text(),
            sequence: c.sequence,
            delivered_attempt: c.delivered_attempt,
            engine_decision: c.state.text(),
            engine_decision_at: c.closed_at.as_ref().unwrap_or(&c.recorded_at).clone(),
            agent_decision: "not-established",
            effect: "not-established", effect_at: None, report_sha256: None,
            report_status: "absent",
            closed_at: c.closed_at,
        })
        .collect())
}

/// Apply one decoded operator request inside the Work mutation transaction.
/// Recording addresses the task's latest attempt (refused with
/// `operator-correction-no-attempt` when the task has none), derives the id
/// from the Work and event, and caps the text at the saved launch context
/// limit (`agent_launch_context_max_bytes`), since the delivered text must fit
/// in that prompt. Withdrawal requires the correction to belong to this Work
/// and task. Actor and time come from the engine environment and are
/// observations, not authentication. Errors require caller rollback.
pub(crate) fn apply_request<Ev: crate::WorkEnvironment>(
    db: &Connection,
    w: &crate::Work,
    r: &crate::TaskCorrectionRequest,
    withdraw: bool,
    settings: &crate::EngineSettingsDocument,
    env: &mut Ev,
) -> Result<Correction, E> {
    let mut found = w.tasks.iter().flatten().filter(|t| t.id == r.task_id);
    let task = found.next().ok_or(E::Refused("operator-correction-task-missing"))?;
    if found.next().is_some() {
        return Err(E::Refused("operator-correction-task-duplicate"));
    }
    let at = env.timestamp().map_err(|e| E::caused("operator-correction-time", e))?;
    if withdraw {
        let current = get(db, &r.correction_id)?.ok_or(E::Refused("operator-correction-unknown"))?;
        if current.work_id != w.id || current.task_id != r.task_id {
            return Err(E::Refused("operator-correction-unknown"));
        }
        return self::withdraw(db, &r.correction_id, r.expected_sequence, &at);
    }
    let attempt = task
        .attempts
        .as_deref()
        .and_then(|v| v.last())
        .map(|v| v.id.as_str())
        .ok_or(E::Refused("operator-correction-no-attempt"))?;
    let policy = settings.values.agent_launch_policy().map_err(|e| E::caused(e.reason(), e))?;
    let actor = env.operator().map_err(|e| E::caused("operator-correction-operator", e))?;
    let id = format!(
        "oc-{}",
        &crate::agent_launch_preflight::hash(format!("{}|{}", w.id, r.event_id).as_bytes())[..24]
    );
    record(
        db,
        &NewCorrection {
            id: &id,
            work_id: &w.id,
            task_id: &r.task_id,
            attempt_id: attempt,
            work_revision: r.expected_revision,
            actor: &actor,
            at: &at,
            text: &r.text,
        },
        policy.context_bytes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-12-11T14:40:00Z";

    /// In-memory stand-in for the Work table: only its id matters here.
    /// Not the production schema.
    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE works(id TEXT PRIMARY KEY); INSERT INTO works(id) VALUES('work'); CREATE TABLE cockpit_events(seq INTEGER PRIMARY KEY AUTOINCREMENT,work_id TEXT NOT NULL,at TEXT NOT NULL,kind TEXT NOT NULL,message TEXT NOT NULL);").unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        db
    }

    fn new<'a>(id: &'a str, attempt: &'a str, text: &'a str) -> NewCorrection<'a> {
        NewCorrection { id, work_id: "work", task_id: "task", attempt_id: attempt, work_revision: 3, actor: "operator", at: AT, text }
    }

    fn code<T>(result: Result<T, E>) -> &'static str {
        match result {
            Err(E::Refused(code)) => code,
            Err(_) => "other-error",
            Ok(_) => "ok",
        }
    }

    #[test]
    fn only_an_open_correction_moves_and_only_to_a_closed_state() {
        let states = [State::Recorded, State::Delivered, State::Withdrawn, State::Stale];
        for from in states {
            for to in states {
                assert_eq!(allowed(from, to), from == State::Recorded && to != State::Recorded, "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn nothing_is_read_or_delivered_before_the_register_exists() {
        let db = database();
        assert!(!schema(&db).unwrap());
        assert!(pending(&db, "work", "task").unwrap().is_none());
        assert!(history(&db, "work", "task").unwrap().is_empty());
        assert_eq!(deliver(&db, "work", "task", "a-1", "a-2", AT).unwrap(), None);
        assert!(!schema(&db).unwrap(), "a delivery attempt never creates the register");
    }

    #[test]
    fn a_correction_is_delivered_once_to_the_next_attempt() {
        let db = database();
        let stored = record(&db, &new("c-1", "a-1", "Do not touch the billing module"), Some(2000)).unwrap();
        assert_eq!((stored.state, stored.sequence), (State::Recorded, 1));
        assert!(schema(&db).unwrap());
        assert_eq!(pending(&db, "work", "task").unwrap(), Some(stored));
        assert_eq!(deliver(&db, "work", "task", "a-1", "a-2", AT).unwrap().as_deref(), Some("Correction-ID: c-1\nDo not touch the billing module"));
        let done = get(&db, "c-1").unwrap().unwrap();
        assert_eq!((done.state, done.sequence, done.delivered_attempt.as_deref()), (State::Delivered, 2, Some("a-2")));
        assert_eq!(deliver(&db, "work", "task", "a-2", "a-3", AT).unwrap(), None, "delivered at most once");
        assert!(pending(&db, "work", "task").unwrap().is_none());
    }

    #[test]
    fn a_correction_for_a_replaced_attempt_becomes_stale_and_reaches_nobody() {
        let db = database();
        record(&db, &new("c-1", "a-1", "Stop after the parser"), None).unwrap();
        assert_eq!(deliver(&db, "work", "task", "a-2", "a-3", AT).unwrap(), None);
        let stale = get(&db, "c-1").unwrap().unwrap();
        assert_eq!((stale.state, stale.delivered_attempt), (State::Stale, None));
    }

    #[test]
    fn withdrawal_only_while_waiting_and_on_the_observed_sequence() {
        let db = database();
        record(&db, &new("c-1", "a-1", "Use the existing helper"), None).unwrap();
        assert_eq!(code(withdraw(&db, "c-1", 2, AT)), "operator-correction-state-changed");
        let withdrawn = withdraw(&db, "c-1", 1, AT).unwrap();
        assert_eq!((withdrawn.state, withdrawn.sequence), (State::Withdrawn, 2));
        assert_eq!(deliver(&db, "work", "task", "a-1", "a-2", AT).unwrap(), None, "a withdrawn correction is never delivered");
        assert_eq!(code(withdraw(&db, "c-1", 2, AT)), "operator-correction-state-changed");
        assert_eq!(code(withdraw(&db, "unknown", 1, AT)), "operator-correction-unknown");
    }

    #[test]
    fn one_open_correction_per_task_and_a_new_one_after_closure() {
        let db = database();
        record(&db, &new("c-1", "a-1", "First correction"), None).unwrap();
        assert_eq!(code(record(&db, &new("c-2", "a-1", "Second correction"), None)), "operator-correction-already-pending");
        withdraw(&db, "c-1", 1, AT).unwrap();
        record(&db, &new("c-2", "a-1", "Second correction"), None).unwrap();
        assert_eq!(code(record(&db, &new("c-1", "a-1", "Reused id"), None)), "operator-correction-already-pending");
        withdraw(&db, "c-2", 1, AT).unwrap();
        assert_eq!(code(record(&db, &new("c-1", "a-1", "Reused id"), None)), "operator-correction-id-used");
        assert_eq!(history(&db, "work", "task").unwrap().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c-1", "c-2"]);
    }

    #[test]
    fn malformed_requests_refuse_and_write_nothing() {
        let db = database();
        record(&db, &new("c-0", "a-0", "Valid witness"), Some(20)).unwrap();
        withdraw(&db, "c-0", 1, AT).unwrap();
        assert_eq!(code(record(&db, &new("c-1", "a-1", "   "), None)), "operator-correction-text-empty");
        assert_eq!(code(record(&db, &new("c-1", "a-1", "far more than twenty bytes"), Some(20))), "operator-correction-text-too-long");
        assert_eq!(code(record(&db, &new("../c", "a-1", "Text"), None)), "operator-correction-row-invalid");
        assert_eq!(code(record(&db, &new("c-1", "", "Text"), None)), "operator-correction-row-invalid");
        assert_eq!(history(&db, "work", "task").unwrap().len(), 1, "only the witness was stored");
        record(&db, &new("c-1", "a-1", "Text"), None).unwrap();
        assert_eq!(code(deliver(&db, "work", "task", "a-1", "a-1", AT)), "operator-correction-attempt-invalid");
        assert_eq!(code(deliver(&db, "work", "task", "a-1", "../x", AT)), "operator-correction-attempt-invalid");
        assert_eq!(pending(&db, "work", "task").unwrap().unwrap().id, "c-1", "still open after refused deliveries");
    }

    #[test]
    fn mutation_outside_a_transaction_refuses() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE works(id TEXT PRIMARY KEY); INSERT INTO works(id) VALUES('work');").unwrap();
        assert_eq!(code(record(&db, &new("c-1", "a-1", "Text"), None)), "operator-correction-transaction-required");
        assert_eq!(code(deliver(&db, "work", "task", "a-1", "a-2", AT)), "operator-correction-transaction-required");
        assert_eq!(code(withdraw(&db, "c-1", 1, AT)), "operator-correction-transaction-required");
    }

    #[test]
    fn an_altered_schema_refuses_instead_of_being_used() {
        let db = database();
        db.execute_batch("CREATE TABLE operator_corrections(id TEXT PRIMARY KEY)").unwrap();
        assert_eq!(code(schema(&db)), "operator-correction-schema-invalid");
        assert_eq!(code(pending(&db, "work", "task")), "operator-correction-schema-invalid");
        assert_eq!(code(record(&db, &new("c-1", "a-1", "Text"), None)), "operator-correction-schema-invalid");
    }

    /// A valid transition produces one structured content-free event; replay
    /// produces none, all four states project safely, and rollback removes the
    /// register changes and events together.
    #[test]
    fn structured_events_follow_transitions_without_text_and_rollback() {
        let db=database();
        record(&db,&new("c-1","a-1","PRIVATE-CORRECTION-TEXT"),None).unwrap();
        deliver(&db,"work","task","a-1","a-2",AT).unwrap();
        deliver(&db,"work","task","a-2","a-3",AT).unwrap();
        record(&db,&new("c-2","a-1","PRIVATE-CORRECTION-TEXT"),None).unwrap();
        deliver(&db,"work","task","a-2","a-3",AT).unwrap();
        record(&db,&new("c-3","a-2","PRIVATE-CORRECTION-TEXT"),None).unwrap();
        withdraw(&db,"c-3",1,AT).unwrap();
        let mut stmt=db.prepare("SELECT seq,at,kind,message FROM cockpit_events ORDER BY seq").unwrap();
        let rows:Vec<(i64,String,String,String)>=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap().map(Result::unwrap).collect();
        drop(stmt);
        assert_eq!(rows.len(),6,"no second delivery event on replay");
        let states:Vec<String>=rows.iter().map(|(_,_,_,m)|serde_json::from_str::<serde_json::Value>(m).unwrap()["state"].as_str().unwrap().into()).collect();
        assert_eq!(states,["recorded","delivered","recorded","stale","recorded","withdrawn"]);
        for (seq,at,kind,message) in rows {
            assert!(!message.contains("PRIVATE-CORRECTION-TEXT"));
            let view=crate::activity_entry::control(seq,at,kind,message).unwrap();
            assert_eq!(view.task_id,"task");assert_eq!(view.label,"Correction opérateur");
        }
        assert!(crate::activity_entry::control(1,AT.into(),"operator-correction".into(),"{}".into()).is_err());
        let bad=serde_json::json!({"schema_version":1,"correction_id":"c-1","task_id":"task","attempt_id":"a-1","delivered_attempt":null,"state":"accepted","sequence":1,"at":AT});
        assert!(crate::activity_entry::control(1,AT.into(),"operator-correction".into(),bad.to_string()).is_err());
        db.execute_batch("ROLLBACK").unwrap();
        let count:i64=db.query_row("SELECT count(*) FROM cockpit_events",[],|r|r.get(0)).unwrap();
        assert_eq!(count,0,"rolled-back transitions published events");
        assert!(!schema(&db).unwrap(),"rolled-back register survived");
    }

}
