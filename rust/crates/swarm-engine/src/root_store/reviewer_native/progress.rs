//! Durable publication-progress register for native review jobs (protocol E1).
//!
//! Wired into the native reviewer: enrollment at claim, original-ready after
//! the journal write, publication intention before custody, finalization with
//! the terminal job phase (publication and claim retirement), and the
//! selector/claim observation of "ready and never engaged". The unit tests
//! here qualify transitions and refusals in isolation; engine behavior is
//! evidenced separately by the S01-A candidate benches.
//!
//! The register answers one question the job ledger cannot: for a nonterminal
//! review, has any publication been committed to start? A job row in phase
//! `permitted` with a complete original looks the same before and after a failed
//! publication attempt. Here the intention to publish is recorded durably
//! before the first publication effect, so "ready and never engaged" is an
//! observed state rather than an inference from absent files.
//!
//! Scalar SQL columns only. A row grants nothing: it is neither an execution
//! permit, a review verdict, an acceptance nor proof that the original owner
//! has stopped; callers must still verify identity, sources, authority and
//! process quiescence through the existing guards.
use crate::{agent_launch::query, AgentLaunchError as E};
use rusqlite::{params, Connection};

/// Lifecycle vocabulary of one enrolled job. Transitions are strictly forward;
/// no state returns to an earlier one after an error.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// Enrolled with the claim; no complete original is recorded yet.
    AwaitingOriginal,
    /// The complete original is durably recorded; no publication is engaged.
    Ready,
    /// One publication intention is committed; file effects may exist.
    PublicationCommitted,
    /// The terminal job transition was committed with this intention.
    Final,
}

impl State {
    /// Stored spelling; protocol data, not operator policy.
    fn text(self) -> &'static str {
        match self {
            Self::AwaitingOriginal => "awaiting_original",
            Self::Ready => "ready",
            Self::PublicationCommitted => "publication_committed",
            Self::Final => "final",
        }
    }
    /// Decode a stored spelling; an unknown word refuses instead of defaulting.
    fn parse(text: &str) -> Result<Self, E> {
        Ok(match text {
            "awaiting_original" => Self::AwaitingOriginal,
            "ready" => Self::Ready,
            "publication_committed" => Self::PublicationCommitted,
            "final" => Self::Final,
            _ => return Err(E::Refused("review-progress-state-unknown")),
        })
    }
}

/// One register row. `sequence` increases by exactly one per transition and is
/// the compare-and-swap key. `receipt_sha256` is set when the job passes through
/// `Ready`; a job published without any original never has one.
/// `intent_id`/`intent_mode` are set from `PublicationCommitted` onwards.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Progress {
    pub job_id: String,
    pub state: State,
    pub sequence: i64,
    pub receipt_sha256: Option<String>,
    pub intent_id: Option<String>,
    pub intent_mode: Option<String>,
}

/// What the register knows about one job ID.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Membership {
    /// The job predates this register in this datastore: the historical
    /// reconciliation path applies and nothing here proves non-publication.
    Historical,
    /// The job is enrolled; its current row is returned.
    Enrolled(Progress),
}

const PROTOCOL: i64 = 1;
const TABLE: &str = "native_review_progress";
const EPOCH: &str = "native_review_progress_epoch";
const DDL: &str = "CREATE TABLE native_review_progress(job_id TEXT PRIMARY KEY REFERENCES native_review_jobs(id),protocol INTEGER NOT NULL CHECK(protocol=1),state TEXT NOT NULL CHECK(state IN ('awaiting_original','ready','publication_committed','final')),sequence INTEGER NOT NULL CHECK(sequence>0),receipt_sha256 TEXT,intent_id TEXT,intent_mode TEXT)";
const EPOCH_DDL: &str = "CREATE TABLE native_review_progress_epoch(singleton INTEGER PRIMARY KEY CHECK(singleton=1),protocol INTEGER NOT NULL CHECK(protocol=1),last_historical_job INTEGER NOT NULL CHECK(last_historical_job>=0))";

/// Mutation requires the caller's transaction, shared with the job ledger.
fn transaction(db: &Connection) -> Result<(), E> {
    if db.is_autocommit() {
        return Err(E::Refused("review-progress-transaction-required"));
    }
    Ok(())
}

/// SHA spelling is protocol data, not authentication.
fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

/// Read the exact stored definition of one table, refusing duplicates.
fn definition(db: &Connection, name: &str) -> Result<Option<(String, String)>, E> {
    query(db, "SELECT type,sql FROM main.sqlite_schema WHERE name=?", [name], |rows| {
        let row = rows.next()?.map(|r| Ok::<_, rusqlite::Error>((r.get(0)?, r.get(1)?))).transpose()?;
        if rows.next()?.is_some() {
            return Err(E::Refused("review-progress-schema-duplicate"));
        }
        Ok(row)
    })
}

/// Recognize the exact register schema, read-only. Returns `false` when both
/// tables are genuinely absent: that datastore is entirely historical. One
/// table without the other or an alternate definition refuses. SQLite causes
/// propagate.
pub(super) fn schema(db: &Connection) -> Result<bool, E> {
    let table = definition(db, TABLE)?;
    let epoch = definition(db, EPOCH)?;
    match (table, epoch) {
        (None, None) => Ok(false),
        (Some(table), Some(epoch))
            if table == ("table".into(), DDL.into()) && epoch == ("table".into(), EPOCH_DDL.into()) =>
        {
            Ok(true)
        }
        _ => Err(E::Refused("review-progress-schema-invalid")),
    }
}

/// Create the register for its first enrolled job, inside the caller's
/// transaction. The epoch records the highest job row strictly BEFORE
/// `first_job`, which is already inserted in the job ledger by the same
/// transaction: earlier jobs are historical, `first_job` and every later job
/// must be enrolled. An unknown `first_job` refuses before any table exists.
///
/// Invariant: the epoch is an implicit `rowid` of `native_review_jobs` (its key
/// is TEXT, so there is no INTEGER PRIMARY KEY alias). It stays meaningful
/// only while no row of that table is ever deleted and the table is never
/// rebuilt (`VACUUM` may renumber implicit rowids). The engine issues neither;
/// `review_job_rows_are_never_deleted` fails if a source of this crate does.
fn create(db: &Connection, first_job: &str) -> Result<(), E> {
    transaction(db)?;
    let ordinal: Option<i64> = query(db, "SELECT rowid FROM native_review_jobs WHERE id=?", [first_job], |rows| {
        Ok(rows.next()?.map(|r| r.get(0)).transpose()?)
    })?;
    let ordinal = ordinal.ok_or(E::Refused("review-progress-job-missing"))?;
    let last: i64 = query(db, "SELECT COALESCE(MAX(rowid),0) FROM native_review_jobs WHERE rowid<?", [ordinal], |rows| {
        Ok(rows.next()?.ok_or(E::Refused("review-progress-epoch-read"))?.get(0)?)
    })?;
    db.execute_batch(DDL)?;
    db.execute_batch(EPOCH_DDL)?;
    if db.execute(
        "INSERT INTO native_review_progress_epoch(singleton,protocol,last_historical_job) VALUES(1,?,?)",
        params![PROTOCOL, last],
    )? != 1
    {
        return Err(E::Refused("review-progress-epoch-insert"));
    }
    Ok(())
}

/// Validate one row's shape against its state before every use.
fn valid(row: &Progress) -> Result<(), E> {
    let receipt = row.receipt_sha256.as_deref();
    let intent = (row.intent_id.as_deref(), row.intent_mode.as_deref());
    let named = |v: &str| swarm_identity_contract::name(v.as_bytes());
    let shape = match row.state {
        State::AwaitingOriginal => receipt.is_none() && intent == (None, None),
        State::Ready => receipt.is_some_and(digest) && intent == (None, None),
        // A job retired before any original (unstarted mode) publishes with no
        // receipt hash; when one is present it must be a digest.
        State::PublicationCommitted | State::Final => {
            receipt.is_none_or(digest) && matches!(intent, (Some(id), Some(mode)) if named(id) && named(mode))
        }
    };
    if !named(&row.job_id) || row.sequence < 1 || !shape {
        return Err(E::Refused("review-progress-row-invalid"));
    }
    Ok(())
}

/// Read the current row of one job without interpreting its absence.
fn row(db: &Connection, job_id: &str) -> Result<Option<Progress>, E> {
    let found: Option<(i64, String, i64, Option<String>, Option<String>, Option<String>)> = query(
        db,
        "SELECT protocol,state,sequence,receipt_sha256,intent_id,intent_mode FROM native_review_progress WHERE job_id=?",
        [job_id],
        |rows| {
            Ok(rows
                .next()?
                .map(|r| Ok::<_, rusqlite::Error>((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
                .transpose()?)
        },
    )?;
    let Some((protocol, state, sequence, receipt_sha256, intent_id, intent_mode)) = found else {
        return Ok(None);
    };
    if protocol != PROTOCOL {
        return Err(E::Refused("review-progress-protocol-unknown"));
    }
    let value = Progress { job_id: job_id.into(), state: State::parse(&state)?, sequence, receipt_sha256, intent_id, intent_mode };
    valid(&value)?;
    Ok(Some(value))
}

/// Classify one existing job. An absent register, or a job row at or before
/// the recorded epoch, is `Historical`. A later job without its row refuses
/// with `review-progress-enrollment-missing`: a missing witness never falls
/// back to the historical path. An unknown job refuses. Read-only.
pub(super) fn membership(db: &Connection, job_id: &str) -> Result<Membership, E> {
    let ordinal: Option<i64> = query(db, "SELECT rowid FROM native_review_jobs WHERE id=?", [job_id], |rows| {
        Ok(rows.next()?.map(|r| r.get(0)).transpose()?)
    })?;
    let ordinal = ordinal.ok_or(E::Refused("review-progress-job-missing"))?;
    if !schema(db)? {
        return Ok(Membership::Historical);
    }
    let last: i64 = query(db, "SELECT last_historical_job FROM native_review_progress_epoch WHERE singleton=1 AND protocol=?", [PROTOCOL], |rows| {
        Ok(rows.next()?.ok_or(E::Refused("review-progress-epoch-missing"))?.get(0)?)
    })?;
    match row(db, job_id)? {
        Some(current) if ordinal > last => Ok(Membership::Enrolled(current)),
        Some(_) => Err(E::Refused("review-progress-historical-job-enrolled")),
        None if ordinal <= last => Ok(Membership::Historical),
        None => Err(E::Refused("review-progress-enrollment-missing")),
    }
}

/// Enroll a freshly claimed job (ET-00). Must run in the same transaction as
/// the job ledger insert, after it. Creates the register on first use. A second
/// enrollment of the same job refuses. Every error requires caller rollback.
pub(super) fn enroll(db: &Connection, job_id: &str) -> Result<Progress, E> {
    transaction(db)?;
    if !schema(db)? {
        create(db, job_id)?;
    }
    let fresh = Progress { job_id: job_id.into(), state: State::AwaitingOriginal, sequence: 1, receipt_sha256: None, intent_id: None, intent_mode: None };
    valid(&fresh)?;
    if db.execute(
        "INSERT INTO native_review_progress(job_id,protocol,state,sequence) VALUES(?,?,?,1)",
        params![job_id, PROTOCOL, fresh.state.text()],
    )? != 1
    {
        return Err(E::Refused("review-progress-insert"));
    }
    match membership(db, job_id)? {
        Membership::Enrolled(current) if current == fresh => Ok(fresh),
        _ => Err(E::Refused("review-progress-insert-readback")),
    }
}

/// Apply one forward transition by compare-and-swap on the observed row.
/// `old` must equal the stored row; the update matches its sequence and state.
/// A lost race, a skipped state or a changed receipt/intention refuses and the
/// stored row is left as it was. Every error requires caller rollback.
fn advance(db: &Connection, old: &Progress, new: &Progress) -> Result<(), E> {
    transaction(db)?;
    valid(old)?;
    valid(new)?;
    let forward = matches!(
        (old.state, new.state),
        (State::AwaitingOriginal, State::Ready | State::PublicationCommitted)
            | (State::Ready, State::PublicationCommitted)
            | (State::PublicationCommitted, State::Final)
    );
    if !forward
        || new.job_id != old.job_id
        || new.sequence != old.sequence + 1
        || (old.receipt_sha256.is_some() && old.receipt_sha256 != new.receipt_sha256)
        || (old.intent_id.is_some() && (old.intent_id != new.intent_id || old.intent_mode != new.intent_mode))
    {
        return Err(E::Refused("review-progress-transition-invalid"));
    }
    if row(db, &old.job_id)?.as_ref() != Some(old) {
        return Err(E::Refused("review-progress-state-changed"));
    }
    if db.execute(
        "UPDATE native_review_progress SET state=?,sequence=?,receipt_sha256=?,intent_id=?,intent_mode=? WHERE job_id=? AND sequence=? AND state=?",
        params![new.state.text(), new.sequence, new.receipt_sha256, new.intent_id, new.intent_mode, old.job_id, old.sequence, old.state.text()],
    )? != 1
        || row(db, &old.job_id)?.as_ref() != Some(new)
    {
        return Err(E::Refused("review-progress-update-readback"));
    }
    Ok(())
}

/// Record that the complete original is durable (ET-01). `receipt_sha256` is
/// the hash of the exact stored original. The caller must already have
/// synchronized that original and verified its wait/transport completeness;
/// this row does not establish either. Returns the new row.
pub(super) fn ready(db: &Connection, old: &Progress, receipt_sha256: &str) -> Result<Progress, E> {
    let mut new = old.clone();
    new.state = State::Ready;
    new.sequence = old.sequence + 1;
    new.receipt_sha256 = Some(receipt_sha256.into());
    advance(db, old, &new)?;
    Ok(new)
}

/// Commit one publication intention (ET-03). Must be committed by the caller
/// BEFORE the first publication effect, including any context file written
/// while preparing. `intent_id` identifies this publisher's attempt and
/// `intent_mode` the kind of result it will publish. The loser of a race gets
/// `review-progress-state-changed` and must publish nothing. Returns the row.
pub(super) fn commit_publication(db: &Connection, old: &Progress, intent_id: &str, intent_mode: &str) -> Result<Progress, E> {
    let mut new = old.clone();
    new.state = State::PublicationCommitted;
    new.sequence = old.sequence + 1;
    new.intent_id = Some(intent_id.into());
    new.intent_mode = Some(intent_mode.into());
    advance(db, old, &new)?;
    Ok(new)
}

/// Finalize the same intention (ET-05/ET-07) in the transaction that records
/// the terminal job transition. A different `intent_id` refuses: only the
/// committed intention, or a verified resumption carrying its identity, may
/// finish. Returns the new row.
pub(super) fn finalize(db: &Connection, old: &Progress, intent_id: &str) -> Result<Progress, E> {
    if old.intent_id.as_deref() != Some(intent_id) {
        return Err(E::Refused("review-progress-intent-mismatch"));
    }
    let mut new = old.clone();
    new.state = State::Final;
    new.sequence = old.sequence + 1;
    advance(db, old, &new)?;
    Ok(new)
}

/// Observation for a later selection (ET-02): `Some(row)` only when the job is
/// enrolled and exactly `Ready`. `None` for every other enrolled state.
/// A historical job refuses with `review-progress-historical-unproven`: its
/// non-publication cannot be established here. The caller must compare the
/// returned sequence again inside the transaction that admits another task,
/// and must separately prove that the original owner has departed.
pub(super) fn ready_unengaged(db: &Connection, job_id: &str) -> Result<Option<Progress>, E> {
    match membership(db, job_id)? {
        Membership::Historical => Err(E::Refused("review-progress-historical-unproven")),
        Membership::Enrolled(current) if current.state == State::Ready => Ok(Some(current)),
        Membership::Enrolled(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// In-memory stand-in for the job ledger: only the ID and implicit rowid
    /// matter to this register. Not the production job schema.
    fn database(jobs: &[&str]) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE native_review_jobs(id TEXT PRIMARY KEY);").unwrap();
        for id in jobs {
            db.execute("INSERT INTO native_review_jobs(id) VALUES(?)", [id]).unwrap();
        }
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        db
    }

    fn code<T>(result: Result<T, E>) -> &'static str {
        match result {
            Err(E::Refused(code)) => code,
            Err(_) => "other-error",
            Ok(_) => "ok",
        }
    }

    #[test]
    fn full_forward_path_and_ready_observation() {
        let db = database(&[]);
        db.execute("INSERT INTO native_review_jobs(id) VALUES('review-1')", []).unwrap();
        let enrolled = enroll(&db, "review-1").unwrap();
        assert!(ready_unengaged(&db, "review-1").unwrap().is_none());
        let ready_row = ready(&db, &enrolled, HASH).unwrap();
        assert!(ready_unengaged(&db, "review-1").unwrap() == Some(ready_row.clone()));
        let committed = commit_publication(&db, &ready_row, "intent-1", "verdict").unwrap();
        assert!(ready_unengaged(&db, "review-1").unwrap().is_none());
        let done = finalize(&db, &committed, "intent-1").unwrap();
        assert!(done.state == State::Final && done.sequence == 4);
        assert!(ready_unengaged(&db, "review-1").unwrap().is_none());
    }

    /// Guard of the epoch invariant documented on [`create`]: no source of this
    /// crate deletes a review job row, drops that table or vacuums a Root.
    /// A textual scan of `src/`, not a proof: it misses a statement built at
    /// run time, ignores other programs on the file, and also forbids
    /// `VACUUM INTO`, which writes a copy and renumbers nothing here.
    #[test]
    fn review_job_rows_are_never_deleted() {
        fn walk(dir: &std::path::Path, found: &mut Vec<String>, files: &mut usize) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found, files);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    *files += 1;
                    let text = std::fs::read_to_string(&path).unwrap().to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
                    for forbidden in ["DELETE FROM NATIVE_REVIEW_JOBS", "DROP TABLE NATIVE_REVIEW_JOBS", "DROP TABLE IF EXISTS NATIVE_REVIEW_JOBS", "VACUUM"] {
                        // This test names the patterns itself; skip its own file.
                        if text.contains(forbidden) && !path.ends_with("reviewer_native/progress.rs") {
                            found.push(format!("{}: {forbidden}", path.display()));
                        }
                    }
                }
            }
        }
        let (mut found, mut files) = (Vec::new(), 0);
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found, &mut files);
        assert!(files > 100, "the scan must really read the crate sources ({files} files)");
        assert!(found.is_empty(), "{found:?}");
    }
    #[test]
    fn historical_jobs_stay_historical_and_later_jobs_must_be_enrolled() {
        let db = database(&["old-1"]);
        assert!(membership(&db, "old-1").unwrap() == Membership::Historical);
        db.execute("INSERT INTO native_review_jobs(id) VALUES('new-1')", []).unwrap();
        enroll(&db, "new-1").unwrap();
        assert!(membership(&db, "old-1").unwrap() == Membership::Historical);
        assert_eq!(code(ready_unengaged(&db, "old-1")), "review-progress-historical-unproven");
        db.execute("INSERT INTO native_review_jobs(id) VALUES('new-2')", []).unwrap();
        assert_eq!(code(membership(&db, "new-2")), "review-progress-enrollment-missing");
        assert_eq!(code(membership(&db, "absent")), "review-progress-job-missing");
    }

    #[test]
    fn deleted_witness_never_falls_back_to_historical() {
        let db = database(&[]);
        db.execute("INSERT INTO native_review_jobs(id) VALUES('new-1')", []).unwrap();
        enroll(&db, "new-1").unwrap();
        db.execute("DELETE FROM native_review_progress WHERE job_id='new-1'", []).unwrap();
        assert_eq!(code(membership(&db, "new-1")), "review-progress-enrollment-missing");
        assert_eq!(code(ready_unengaged(&db, "new-1")), "review-progress-enrollment-missing");
    }

    #[test]
    fn races_skips_and_regressions_refuse_without_change() {
        let db = database(&[]);
        db.execute("INSERT INTO native_review_jobs(id) VALUES('review-1')", []).unwrap();
        let enrolled = enroll(&db, "review-1").unwrap();
        // A job with no original may engage directly (unstarted mode); it can
        // then never become `Ready`, so it is never offered to a selector.
        db.execute("INSERT INTO native_review_jobs(id) VALUES('review-0')", []).unwrap();
        let bare = enroll(&db, "review-0").unwrap();
        let engaged = commit_publication(&db, &bare, "intent-0", "unstarted").unwrap();
        assert!(engaged.receipt_sha256.is_none() && ready_unengaged(&db, "review-0").unwrap().is_none());
        // Going back to ready would be a ready row carrying an intention: refused on shape.
        assert_eq!(code(ready(&db, &engaged, HASH)), "review-progress-row-invalid");
        assert!(row(&db, "review-0").unwrap() == Some(engaged.clone()));
        assert!(finalize(&db, &engaged, "intent-0").unwrap().state == State::Final);
        assert_eq!(code(finalize(&db, &enrolled, "intent-1")), "review-progress-intent-mismatch");
        assert_eq!(code(enroll(&db, "review-1")), "other-error");
        let ready_row = ready(&db, &enrolled, HASH).unwrap();
        assert_eq!(code(ready(&db, &enrolled, HASH)), "review-progress-state-changed");
        let committed = commit_publication(&db, &ready_row, "intent-1", "verdict").unwrap();
        assert_eq!(code(commit_publication(&db, &ready_row, "intent-2", "verdict")), "review-progress-state-changed");
        assert_eq!(code(finalize(&db, &committed, "intent-2")), "review-progress-intent-mismatch");
        assert!(row(&db, "review-1").unwrap() == Some(committed));
    }

    #[test]
    fn invalid_inputs_and_schema_refuse() {
        let db = database(&[]);
        db.execute("INSERT INTO native_review_jobs(id) VALUES('review-1')", []).unwrap();
        let enrolled = enroll(&db, "review-1").unwrap();
        assert_eq!(code(ready(&db, &enrolled, "not-a-hash")), "review-progress-row-invalid");
        db.execute_batch("COMMIT").unwrap();
        assert_eq!(code(ready(&db, &enrolled, HASH)), "review-progress-transaction-required");
        let partial = Connection::open_in_memory().unwrap();
        partial.execute_batch(&format!("CREATE TABLE native_review_jobs(id TEXT PRIMARY KEY); {DDL};")).unwrap();
        assert_eq!(code(schema(&partial)), "review-progress-schema-invalid");
        let altered = Connection::open_in_memory().unwrap();
        altered.execute_batch(&format!("CREATE TABLE native_review_jobs(id TEXT PRIMARY KEY); CREATE TABLE native_review_progress(job_id TEXT PRIMARY KEY); {EPOCH_DDL};")).unwrap();
        assert_eq!(code(schema(&altered)), "review-progress-schema-invalid");
    }
}
