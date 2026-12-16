//! Retained existing-only v2 connection. Protected directories, publication,
//! independent authority and rollback checks remain caller responsibilities.
use super::{current, Context, Error, JournalCore};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// One exclusive owner. Reuse this handle, never resolve the path per action.
pub(crate) struct Existing {
    core: JournalCore,
    db: Option<Connection>,
    closed: bool,
}

impl Existing {
    /// Open a pre-existing, privately held absolute WAL path without following
    /// the final symlink. Verify history against caller pins before returning.
    /// No creation or migration. Preserve initialization and close errors.
    pub(crate) fn open(ctx: &Context, path: &Path, core: JournalCore) -> Result<Self, Error> {
        ctx.check()?;
        if !path.is_absolute() {
            return Err(Error::Context);
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let verify = || -> Result<(), Error> {
            crate::Journal::configure(ctx, &db)?;
            let mode: String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
            if mode != "wal" {
                return Err(Error::Context);
            }
            core.snapshot(ctx, &db).map(|_| ())
        };
        if let Err(cause) = verify() {
            return match db.close() {
                Ok(()) => Err(cause),
                Err((_, close)) => Err(Error::Close {
                    cause: Box::new(cause),
                    close,
                }),
            };
        }
        Ok(Self {
            core,
            db: Some(db),
            closed: false,
        })
    }

    /// Reject new operations even after an unsuccessful explicit close.
    fn connection(&self) -> Result<&Connection, Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.db.as_ref().ok_or(Error::Closed)
    }

    /// Append only at the original base on the retained connection. A stale
    /// or already applied batch refuses with Head. Preserve cancellation and
    /// SQL causes. Only the caller can establish a current parent reservation.
    pub(crate) fn append_fresh(
        &self,
        ctx: &Context,
        base: &current::Head,
        frames: &[&[u8]],
    ) -> Result<current::Head, Error> {
        self.core.write_batch(ctx, self.connection()?, base, frames, super::WriteMode::FreshOnly)
    }

    /// Atomically replace one active record with a new enrollment at base.
    /// Require the signed revocation target to contain the exact independently
    /// expected body. Refuse stale heads, absent, revoked or mismatched records
    /// before insertion. The caller checks identities and parent authorization.
    pub(crate) fn replace_active(
        &self,
        ctx: &Context,
        base: &current::Head,
        pair: [&[u8]; 2],
        expected: &[u8],
    ) -> Result<current::Head, Error> {
        self.core.write_batch(
            ctx, self.connection()?, base, &pair, super::WriteMode::ReplaceActive(expected),
        )
    }

    /// Check the exact terminal batch on this connection without applying it.
    /// Propagates storage, cancellation and signature errors. No retry.
    pub(crate) fn confirm(
        &self,
        ctx: &Context,
        base: &current::Head,
        frames: &[&[u8]],
    ) -> Result<current::Head, Error> {
        self.core
            .confirm_batch(ctx, self.connection()?, base, frames)
    }

    /// Stop accepting work. Preserve a failed handle for another explicit
    /// close and return its SQLite cause. Repeated successful close is a no-op.
    pub(crate) fn close(&mut self) -> Result<(), Error> {
        self.closed = true;
        if let Some(db) = self.db.take() {
            if let Err((db, cause)) = db.close() {
                self.db = Some(db);
                return Err(Error::Sqlite(cause));
            }
        }
        Ok(())
    }
}
