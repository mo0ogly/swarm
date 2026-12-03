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
}
