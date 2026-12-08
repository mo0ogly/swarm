//! Durable P01 reservation fixture. Only an isolated SQLite connection belongs here.

use crate::{EngineSettingsError, EngineSettingsValues, P01OutputLimits};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::fmt;

/// A new reservation is distinct from an acknowledgement of an existing
/// charge. Neither authorizes transport or establishes the delivery result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reservation {
    Charged,
    Replay,
}

/// Typed refusal and persistence outcomes without emission content.
pub enum BudgetError {
    Settings(EngineSettingsError),
    Unconfigured,
    InvalidWindow,
    UnregisteredWindow,
    StalePolicy,
    OutsideWindow,
    Exhausted,
    InvalidEmissionId,
    DivergentReplay,
    Storage(rusqlite::Error),
    /// The named operation may have committed. Verify that stage before retry.
    CommitUnknown {
        operation: &'static str,
        cause: rusqlite::Error,
    },
}

impl fmt::Display for BudgetError {
    /// Return the stage only. The payload is never part of a diagnostic.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Settings(_) => "P01 settings are invalid",
            Self::Unconfigured => "P01 output budget is unconfigured",
            Self::InvalidWindow => "P01 window is invalid or overlaps an existing window",
            Self::UnregisteredWindow => "P01 window is unregistered",
            Self::StalePolicy => "P01 policy differs from the registered window",
            Self::OutsideWindow => "P01 emission is outside its registered window",
            Self::Exhausted => "P01 capacity is exhausted",
            Self::InvalidEmissionId => "P01 emission identity is empty",
            Self::DivergentReplay => "P01 reservation identity was reused with different inputs",
            Self::Storage(_) => "P01 ledger operation failed",
            Self::CommitUnknown { operation, .. } => {
                return write!(
                    out,
                    "P01 {operation} outcome is unknown. Reread the ledger before retry."
                );
            }
        })
    }
}

impl fmt::Debug for BudgetError {
    /// Render a diagnostic without including the nested settings or SQL cause.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CommitUnknown { .. } => {
                out.write_str("P01 commit outcome is unknown. Reread the ledger before retry.")
            }
            _ => fmt::Display::fmt(self, out),
        }
    }
}

impl std::error::Error for BudgetError {
    /// Keep the underlying settings or storage cause for trusted callers.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Settings(cause) => Some(cause),
            Self::Storage(cause) | Self::CommitUnknown { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for BudgetError {
    /// Classify pre-commit SQL errors. Commit failures are wrapped separately.
    fn from(cause: rusqlite::Error) -> Self {
        Self::Storage(cause)
    }
}

/// Caller-allocated window identity and saved settings for one isolated scope.
/// Times are integer seconds on the same trusted clock; revision is positive.
pub struct BudgetWindow<'a> {
    pub scope: &'a str,
    pub starts_at: i64,
    pub policy_revision: i64,
    pub settings: &'a EngineSettingsValues,
}

impl BudgetWindow<'_> {
    /// Decode saved explicit limits and derive their half-open end. No fallback
    /// fills an unconfigured budget, and scope identity comes from the caller.
    fn limits(&self) -> Result<(P01OutputLimits, i64), BudgetError> {
        if self.scope.is_empty() || self.policy_revision <= 0 {
            return Err(BudgetError::InvalidWindow);
        }
        let limits = self
            .settings
            .p01_output_limits()
            .map_err(BudgetError::Settings)?
            .ok_or(BudgetError::Unconfigured)?;
        let ends_at = self
            .starts_at
            .checked_add(limits.window_seconds)
            .ok_or(BudgetError::InvalidWindow)?;
        Ok((limits, ends_at))
    }
}

/// Create the ledger tables atomically. The caller must exclusively own the
/// schema of an isolated fixture database, never a running mission database.
pub fn install(db: &mut Connection) -> Result<(), BudgetError> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS p01_windows(
            scope TEXT NOT NULL, starts INTEGER NOT NULL, ends INTEGER NOT NULL,
            revision INTEGER NOT NULL, max_calls INTEGER NOT NULL, max_bytes INTEGER NOT NULL,
            PRIMARY KEY(scope, starts)
        );
        CREATE TABLE IF NOT EXISTS p01_charges(
            scope TEXT NOT NULL, emission TEXT NOT NULL, starts INTEGER NOT NULL,
            bytes INTEGER NOT NULL, digest BLOB NOT NULL,
            PRIMARY KEY(scope, emission)
        );
        CREATE INDEX IF NOT EXISTS p01_charges_by_window ON p01_charges(scope, starts);",
    )?;
    tx.commit().map_err(|cause| BudgetError::CommitUnknown {
        operation: "schema installation",
        cause,
    })
}

/// Register a deliberately allocated window. An identical restart is
/// idempotent and a second overlapping window cannot reset the original budget.
pub fn register(db: &mut Connection, window: &BudgetWindow<'_>) -> Result<(), BudgetError> {
    let (limits, end) = window.limits()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(record) = stored_window(&tx, window.scope, window.starts_at)? {
        return if record
            == (
                end,
                window.policy_revision,
                limits.max_calls,
                limits.max_bytes,
            ) {
            Ok(())
        } else {
            Err(BudgetError::StalePolicy)
        };
    }
    let overlap = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM p01_windows
            WHERE scope = ?1 AND starts < ?3 AND ends > ?2)",
        params![window.scope, window.starts_at, end],
        |row| row.get::<_, bool>(0),
    )?;
    if overlap {
        return Err(BudgetError::InvalidWindow);
    }
    tx.execute(
        "INSERT INTO p01_windows(scope, starts, ends, revision, max_calls, max_bytes)
          VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            window.scope,
            window.starts_at,
            end,
            window.policy_revision,
            limits.max_calls,
            limits.max_bytes
        ],
    )?;
    tx.commit().map_err(|cause| BudgetError::CommitUnknown {
        operation: "window registration",
        cause,
    })
}

/// Charge one emission and its exact UTF-8 bytes before any transport.
/// Same-scope identical replay reads the existing charge even after expiry.
/// New charges require a registered window and a current time within it.
/// Duplicates with different window or payload refuse. The ledger conserves
/// charges for uncertain effects. Caller owns identity, policy, retry and IO.
pub fn reserve(
    db: &mut Connection,
    window: &BudgetWindow<'_>,
    now: i64,
    emission_id: &str,
    text: &str,
) -> Result<Reservation, BudgetError> {
    let (limits, end) = window.limits()?;
    if emission_id.is_empty() {
        return Err(BudgetError::InvalidEmissionId);
    }
    let byte_count = i64::try_from(text.len()).map_err(|_| BudgetError::Exhausted)?;
    let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let policy = stored_window(&tx, window.scope, window.starts_at)?
        .ok_or(BudgetError::UnregisteredWindow)?;
    if policy
        != (
            end,
            window.policy_revision,
            limits.max_calls,
            limits.max_bytes,
        )
    {
        return Err(BudgetError::StalePolicy);
    }
    let prior = tx
        .query_row(
            "SELECT starts, bytes, digest FROM p01_charges WHERE scope = ?1 AND emission = ?2",
            params![window.scope, emission_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((old_start, old_bytes, old_digest)) = prior {
        return if old_start == window.starts_at && old_bytes == byte_count && old_digest == digest {
            Ok(Reservation::Replay)
        } else {
            Err(BudgetError::DivergentReplay)
        };
    }
    if now < window.starts_at || now >= end {
        return Err(BudgetError::OutsideWindow);
    }
    let (calls, bytes): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM p01_charges WHERE scope = ?1 AND starts = ?2",
        params![window.scope, window.starts_at], |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if calls >= limits.max_calls
        || bytes
            .checked_add(byte_count)
            .is_none_or(|sum| sum > limits.max_bytes)
    {
        return Err(BudgetError::Exhausted);
    }
    tx.execute(
        "INSERT INTO p01_charges(scope, emission, starts, bytes, digest) VALUES (?1,?2,?3,?4,?5)",
        params![
            window.scope,
            emission_id,
            window.starts_at,
            byte_count,
            &digest[..]
        ],
    )?;
    tx.commit().map_err(|cause| BudgetError::CommitUnknown {
        operation: "reservation",
        cause,
    })?;
    Ok(Reservation::Charged)
}

/// Decode the installed time and policy binding without modifying the ledger.
fn stored_window(
    db: &Connection,
    scope: &str,
    start: i64,
) -> Result<Option<(i64, i64, i64, i64)>, rusqlite::Error> {
    db.query_row(
        "SELECT ends, revision, max_calls, max_bytes FROM p01_windows WHERE scope = ?1 AND starts = ?2",
        params![scope, start],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SettingCap, SettingCount};

    #[test]
    fn ledger_debug_hides_sql_cause_and_keeps_commit_recovery() {
        let detail = "fixture-private-sqlite";
        let storage = BudgetError::Storage(rusqlite::Error::InvalidParameterName(detail.into()));
        let commit = BudgetError::CommitUnknown {
            operation: "reservation",
            cause: rusqlite::Error::InvalidParameterName(detail.into()),
        };
        assert_eq!(
            commit.to_string(),
            "P01 reservation outcome is unknown. Reread the ledger before retry."
        );
        for (error, safe) in [
            (storage, "P01 ledger operation failed"),
            (
                commit,
                "P01 commit outcome is unknown. Reread the ledger before retry.",
            ),
        ] {
            assert_eq!(format!("{error:?}"), safe);
            assert_eq!(format!("{error:#?}"), safe);
            let cause = std::error::Error::source(&error)
                .and_then(|source| source.downcast_ref::<rusqlite::Error>());
            assert!(
                matches!(cause, Some(rusqlite::Error::InvalidParameterName(name)) if name == detail)
            );
        }
    }

    /// Set explicit call, UTF-8 byte and time limits for the isolated fixture.
    fn settings() -> EngineSettingsValues {
        let mut settings = EngineSettingsValues::installation_defaults().unwrap();
        settings.p01_output_max_calls = Some(SettingCap(Some(SettingCount(2))));
        settings.p01_output_max_bytes = Some(SettingCap(Some(SettingCount(4))));
        settings.p01_output_window_seconds = Some(SettingCap(Some(SettingCount(10))));
        settings
    }

    #[test]
    fn p01_reservations_reopen_without_charging_exact_replay() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("isolated-p01.sqlite");
        let mut db = Connection::open(&db_path).unwrap();
        let settings = settings();
        let window = BudgetWindow {
            scope: "fixture",
            starts_at: 20,
            policy_revision: 2,
            settings: &settings,
        };
        install(&mut db).unwrap();
        register(&mut db, &window).unwrap();
        assert_eq!(
            reserve(&mut db, &window, 20, "a", "é").unwrap(),
            Reservation::Charged
        );
        drop(db);
        let mut db = Connection::open(&db_path).unwrap();
        register(&mut db, &window).unwrap();
        assert_eq!(
            reserve(&mut db, &window, 30, "a", "é").unwrap(),
            Reservation::Replay
        );
        assert!(matches!(
            reserve(&mut db, &window, 21, "a", "ab"),
            Err(BudgetError::DivergentReplay)
        ));
        assert!(matches!(
            reserve(&mut db, &window, 21, "b", "éé"),
            Err(BudgetError::Exhausted)
        ));
        assert_eq!(
            reserve(&mut db, &window, 21, "b", "ab").unwrap(),
            Reservation::Charged
        );
        assert!(matches!(
            reserve(&mut db, &window, 29, "c", ""),
            Err(BudgetError::Exhausted)
        ));
        assert!(matches!(
            reserve(&mut db, &window, 30, "c", ""),
            Err(BudgetError::OutsideWindow)
        ));
        let total: (i64, i64) = db
            .query_row("SELECT COUNT(*), SUM(bytes) FROM p01_charges", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(total, (2, 4));
    }

    #[test]
    fn p01_window_refuses_overlap_and_stale_policy_before_new_charge() {
        let mut db = Connection::open_in_memory().unwrap();
        let settings = settings();
        let window = BudgetWindow {
            scope: "fixture",
            starts_at: 20,
            policy_revision: 2,
            settings: &settings,
        };
        install(&mut db).unwrap();
        register(&mut db, &window).unwrap();
        assert!(matches!(
            reserve(&mut db, &window, 20, "", "é"),
            Err(BudgetError::InvalidEmissionId)
        ));
        let overlap = BudgetWindow {
            starts_at: 29,
            ..window
        };
        assert!(matches!(
            register(&mut db, &overlap),
            Err(BudgetError::InvalidWindow)
        ));
        let stale = BudgetWindow {
            policy_revision: 1,
            ..window
        };
        assert!(matches!(
            reserve(&mut db, &stale, 20, "a", "é"),
            Err(BudgetError::StalePolicy)
        ));
        let next = BudgetWindow {
            starts_at: 30,
            policy_revision: 3,
            ..window
        };
        register(&mut db, &next).unwrap();
        assert_eq!(
            reserve(&mut db, &next, 30, "a", "é").unwrap(),
            Reservation::Charged
        );
    }

    /// Exercise the safe operator outputs for a real pre-commit lock refusal.
    /// The failure leaves the ledger uncharged and preserves the typed cause.
    #[test]
    fn p01_busy_writer_preserves_the_final_available_charge() {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("competing-p01.sqlite");
        let mut writer = Connection::open(&db_path).unwrap();
        let mut contender = Connection::open(&db_path).unwrap();
        contender.busy_timeout(std::time::Duration::ZERO).unwrap();
        let mut settings = settings();
        settings.p01_output_max_calls = Some(SettingCap(Some(SettingCount(1))));
        let window = BudgetWindow {
            scope: "fixture",
            starts_at: 20,
            policy_revision: 2,
            settings: &settings,
        };
        install(&mut writer).unwrap();
        register(&mut writer, &window).unwrap();
        let held = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let error = reserve(&mut contender, &window, 21, "same", "é").unwrap_err();
        let BudgetError::Storage(cause) = &error else {
            panic!("expected the ledger write lock to hold, got {error:?}");
        };
        assert_eq!(
            cause.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let outputs = crate::tool_diagnostics::write_tool_diagnostics(
            "WARN biba-p01-ledger",
            &error,
            &mut journal,
            &mut std::io::stderr().lock(),
        );
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-p01-ledger: P01 ledger operation failed\n"
        );

        let charged: i64 = held
            .query_row("SELECT COUNT(*) FROM p01_charges", [], |row| row.get(0))
            .unwrap();
        assert_eq!(charged, 0);
        held.rollback().unwrap();
        assert_eq!(
            reserve(&mut contender, &window, 21, "same", "é").unwrap(),
            Reservation::Charged
        );
        assert!(matches!(
            reserve(&mut writer, &window, 21, "other", ""),
            Err(BudgetError::Exhausted)
        ));
        let charged: (i64, i64) = writer
            .query_row("SELECT COUNT(*), SUM(bytes) FROM p01_charges", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(charged, (1, 2));
    }

    /// Final outcome of one witness request: what the ledger answered once it
    /// was reachable, how many pre-commit lock refusals preceded it and how
    /// many commits were reported with an unknown outcome.
    struct Attempt {
        outcome: Result<Reservation, BudgetError>,
        busy_refusals: usize,
        unknown_commits: usize,
    }

    /// Shared progress of the witness presenters: number of completed ledger
    /// attempts and number of presenters that returned their final outcome.
    struct Turns {
        state: std::sync::Mutex<(u64, usize)>,
        changed: std::sync::Condvar,
        presenters: usize,
    }

    impl Turns {
        fn new(presenters: usize) -> Self {
            Self {
                state: std::sync::Mutex::new((0, 0)),
                changed: std::sync::Condvar::new(),
                presenters,
            }
        }

        /// Lock the shared progress even if a presenter panicked while
        /// holding it: the counters stay meaningful for the surviving peer.
        fn state(&self) -> std::sync::MutexGuard<'_, (u64, usize)> {
            self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        /// Register one presenter. Dropping the returned guard records its
        /// end and wakes the peer, on normal return and on panic alike.
        fn enter(&self) -> Presenter<'_> {
            Presenter(self)
        }

        /// Record one attempt that must be presented again, then block until
        /// another presenter completes an attempt or every other presenter
        /// has ended: the wait follows the competitor's actual progress.
        fn retry_after_peer(&self) {
            let mut state = self.state();
            state.0 += 1;
            let mine = state.0;
            self.changed.notify_all();
            while state.0 == mine && state.1 + 1 < self.presenters {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
    }

    /// Presence of one witness presenter; its drop is the observable end.
    struct Presenter<'a>(&'a Turns);

    impl Drop for Presenter<'_> {
        fn drop(&mut self) {
            let mut state = self.0.state();
            state.0 += 1;
            state.1 += 1;
            self.0.changed.notify_all();
        }
    }

    /// Open one zero-wait witness connection. Callers prepare every
    /// connection before the presenters meet, so a failure here ends the test
    /// before any thread waits for a peer.
    fn connect(path: &std::path::Path) -> Connection {
        let db = Connection::open(path).unwrap();
        db.busy_timeout(std::time::Duration::ZERO).unwrap();
        db
    }

    /// Witness consumer for the tests below, not a product emitter: on the
    /// prepared zero-wait connection it asks for the reservation and appends the
    /// emission identifier to `emitted` only after `Reservation::Charged`. A
    /// replay acknowledges an existing charge and never emits: the ledger does
    /// not say which presenter charged, so after an unknown commit a replay is
    /// not proof that this presenter owns the emission (at most one emission
    /// per charge, possibly none). A `DatabaseBusy` refusal or an unknown
    /// commit emits nothing and the same identifier and bytes are presented
    /// again, which is the ledger reread required before retry. Each new
    /// presentation waits for the competing presenter to complete an attempt
    /// or to end (`Turns`), never for a count or a delay. Nothing fallible
    /// precedes the rendezvous, and the presenter's end is recorded by a drop
    /// guard, so a failing presenter cannot leave its peer waiting.
    fn request(
        mut db: Connection,
        window: &BudgetWindow<'_>,
        start: &std::sync::Barrier,
        turns: &Turns,
        emission: &str,
        text: &str,
        emitted: &std::sync::Mutex<Vec<String>>,
    ) -> Attempt {
        let _presence = turns.enter();
        start.wait();
        let (mut busy_refusals, mut unknown_commits) = (0, 0);
        loop {
            let outcome = reserve(&mut db, window, 21, emission, text);
            match &outcome {
                Err(BudgetError::Storage(cause))
                    if cause.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) =>
                {
                    busy_refusals += 1;
                    turns.retry_after_peer();
                    continue;
                }
                Err(BudgetError::CommitUnknown { operation, cause }) => {
                    assert_eq!(*operation, "reservation");
                    assert_eq!(
                        cause.sqlite_error_code(),
                        Some(rusqlite::ErrorCode::DatabaseBusy)
                    );
                    unknown_commits += 1;
                    turns.retry_after_peer();
                    continue;
                }
                _ => {}
            }
            if matches!(outcome, Ok(Reservation::Charged)) {
                emitted.lock().unwrap().push(emission.to_owned());
            }
            return Attempt {
                outcome,
                busy_refusals,
                unknown_commits,
            };
        }
    }

    /// Run two witness requests released together on separate connections.
    fn race(
        path: &std::path::Path,
        window: &BudgetWindow<'_>,
        requests: [(&str, &str); 2],
        emitted: &std::sync::Mutex<Vec<String>>,
    ) -> Vec<Attempt> {
        let start = std::sync::Barrier::new(2);
        let turns = Turns::new(2);
        let connections = [connect(path), connect(path)];
        std::thread::scope(|scope| {
            let handles: Vec<_> = connections
                .into_iter()
                .zip(requests)
                .map(|(db, (emission, text))| {
                    let (start, turns) = (&start, &turns);
                    scope.spawn(move || request(db, window, start, turns, emission, text, emitted))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        })
    }

    /// Rows and bytes charged in one scope, read on a fresh connection.
    fn charged(path: &std::path::Path, scope: &str) -> (i64, i64) {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM p01_charges WHERE scope = ?1",
                [scope],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    /// Lot 51. Under a one-call ceiling, two concurrent requests with distinct
    /// identifiers yield exactly one charge and one emission; the other is
    /// refused as exhausted and emits nothing. Two concurrent presentations of
    /// the same identifier and bytes yield one charge, one replay and a single
    /// emission. An unconfigured ceiling and a ledger whose tables are absent
    /// refuse before any emission and leave the charges unchanged.
    ///
    /// Observed while writing this witness: with zero-wait connections the
    /// commit of a reservation can itself be refused as busy by the competing
    /// presenter. The ledger then reports an unknown commit although nothing
    /// was charged; presenting the same request again settles it. The counts
    /// of such refusals depend on scheduling and are printed, not asserted.
    ///
    /// Scope: isolated file database and the test's own witness consumer. No
    /// product emitter calls this ledger, so the order "reservation before
    /// emission" is established for this witness only.
    #[test]
    fn p01_concurrent_requests_charge_once_and_emit_only_after_reservation() {
        let directory = tempfile::tempdir_in(crate::fallback_area()).unwrap();
        let path = directory.path().join("concurrent-p01.sqlite");
        let mut settings = settings();
        settings.p01_output_max_calls = Some(SettingCap(Some(SettingCount(1))));
        let distinct = BudgetWindow {
            scope: "distinct",
            starts_at: 20,
            policy_revision: 2,
            settings: &settings,
        };
        let replayed = BudgetWindow {
            scope: "replayed",
            ..distinct
        };
        let mut db = Connection::open(&path).unwrap();
        install(&mut db).unwrap();
        register(&mut db, &distinct).unwrap();
        register(&mut db, &replayed).unwrap();
        drop(db);
        let emitted = std::sync::Mutex::new(Vec::new());

        let attempts = race(&path, &distinct, [("left", "é"), ("right", "é")], &emitted);
        let won: Vec<_> = attempts
            .iter()
            .filter(|attempt| matches!(attempt.outcome, Ok(Reservation::Charged)))
            .collect();
        let refused: Vec<_> = attempts
            .iter()
            .filter(|attempt| matches!(attempt.outcome, Err(BudgetError::Exhausted)))
            .collect();
        assert_eq!(
            (won.len(), refused.len()),
            (1, 1),
            "outcomes: {:?}",
            attempts
                .iter()
                .map(|attempt| match &attempt.outcome {
                    Err(BudgetError::Storage(cause)) => format!("storage {:?}", cause.sqlite_error()),
                    other => format!("{other:?}"),
                })
                .collect::<Vec<_>>()
        );
        assert_eq!(charged(&path, "distinct"), (1, 2));
        let first = emitted.lock().unwrap().clone();
        assert_eq!(first.len(), 1);
        assert!(first[0] == "left" || first[0] == "right");

        let attempts = race(&path, &replayed, [("same", "é"), ("same", "é")], &emitted);
        let mut outcomes: Vec<_> = attempts
            .iter()
            .map(|attempt| *attempt.outcome.as_ref().unwrap())
            .collect();
        outcomes.sort_by_key(|outcome| *outcome == Reservation::Replay);
        assert_eq!(outcomes, [Reservation::Charged, Reservation::Replay]);
        assert_eq!(charged(&path, "replayed"), (1, 2));
        assert_eq!(*emitted.lock().unwrap(), [first[0].as_str(), "same"]);
        println!(
            "p01-concurrency-witness same-identifier busy_refusals={} unknown_commits={}",
            attempts
                .iter()
                .map(|attempt| attempt.busy_refusals)
                .sum::<usize>(),
            attempts
                .iter()
                .map(|attempt| attempt.unknown_commits)
                .sum::<usize>()
        );

        let (single, alone) = (std::sync::Barrier::new(1), Turns::new(1));
        let unconfigured = EngineSettingsValues::installation_defaults().unwrap();
        let no_ceiling = BudgetWindow {
            settings: &unconfigured,
            ..distinct
        };
        let attempt = request(connect(&path), &no_ceiling, &single, &alone, "no-ceiling", "é", &emitted);
        assert!(matches!(attempt.outcome, Err(BudgetError::Unconfigured)));
        let absent = directory.path().join("absent-ledger.sqlite");
        let attempt = request(connect(&absent), &distinct, &single, &alone, "no-ledger", "é", &emitted);
        let Err(BudgetError::Storage(cause)) = &attempt.outcome else {
            panic!("expected the absent ledger to refuse");
        };
        assert_eq!(cause.sqlite_error_code(), Some(rusqlite::ErrorCode::Unknown));
        assert_eq!(emitted.lock().unwrap().len(), 2);
        assert_eq!(charged(&path, "distinct"), (1, 2));
        assert_eq!(charged(&path, "replayed"), (1, 2));
    }

    /// A presenter that fails after the rendezvous still ends observably: the
    /// peer waiting for its progress is released instead of waiting forever.
    #[test]
    fn p01_witness_peer_is_released_when_a_presenter_fails() {
        let turns = Turns::new(2);
        let start = std::sync::Barrier::new(2);
        let failed = std::thread::scope(|scope| {
            let failing = scope.spawn(|| {
                let _presence = turns.enter();
                start.wait();
                panic!("synthetic presenter failure");
            });
            let waiting = scope.spawn(|| {
                let _presence = turns.enter();
                start.wait();
                turns.retry_after_peer();
            });
            waiting.join().unwrap();
            failing.join().is_err()
        });
        assert!(failed);
        assert_eq!(*turns.state(), (3, 2));
    }
}
