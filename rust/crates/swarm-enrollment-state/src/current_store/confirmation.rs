//! Single local observation of an existing signed v2 journal.
use super::{current, Context, Error, Journal, JournalCore};
use crate::{scoped_transaction, TransactionStart};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// Confirm two original signed changes at the exact terminal head of a WAL.
/// Supply an absolute path in a directory protected against substitution,
/// independent authority and project pins, and the original trusted base.
/// The caller checks operation semantics and approval separately. No create,
/// signing, append, migration or retry. SQLite may maintain WAL sidecars.
/// The result describes one local snapshot, never freshness or permission.
/// Preserve validation, cancellation, rollback and explicit close errors.
pub fn confirm_current_pair(
    ctx: &Context,
    path: &Path,
    authority: &current::Authority,
    project: [u8; 32],
    base: &current::Head,
    frames: [&[u8]; 2],
) -> Result<current::Head, Error> {
    ctx.check()?;
    if !path.is_absolute() {
        return Err(Error::Context);
    }
    let core = JournalCore::new(authority.clone(), project);
    let (next, verified) = core.verify_batch(ctx, base, &frames)?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let result = (|| {
        Journal::configure(ctx, &db)?;
        scoped_transaction(ctx, &db, TransactionStart::ReadSnapshot, |conn| {
            let mode: String = conn.query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
            if mode != "wal" {
                return Err(Error::Context);
            }
            core.check_terminal(ctx, conn, &next, &verified)
        })
    })();
    match (result, db.close()) {
        (result, Ok(())) => result,
        (Ok(_), Err((_, close))) => Err(Error::Sqlite(close)),
        (Err(cause), Err((_, close))) => Err(Error::Close {
            cause: Box::new(cause),
            close,
        }),
    }
}
