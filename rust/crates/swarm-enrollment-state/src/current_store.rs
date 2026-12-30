//! Internal SQLite v2 core, with a private existing-only confirmation handle.
//!
//! JournalCore never opens a path, publishes a file, chooses a pin, signs a
//! message or grants authority. Callers must supply the independently pinned
//! context and their owned connection. No production entry point is wired yet.

mod existing;
pub(crate) mod confirmation;

/// Local transaction semantics. Confirmation never counts as a fresh append.
enum WriteMode<'a> {
    AllowExactReplay,
    FreshOnly,
    ReplaceActive(&'a [u8]),
}

use crate::{current, event_bytes, transaction, Context, Entry, Error, Journal, Record};
use rusqlite::{params, Connection};
use std::{collections::HashMap, path::Path};

/// SQLite metadata discriminator, distinct from the unchanged legacy schema.
const SCHEMA_VERSION: i64 = 2;

/// Independently supplied verification context, never learned from SQLite.
pub(crate) struct JournalCore {
    authority: current::Authority,
    project: [u8; 32],
}

/// Fully reverified database contents within the caller's reservation.
/// Not a permission, rollback witness or independently trusted checkpoint.
struct Loaded {
    head: current::Head,
    records: HashMap<String, Entry>,
}

impl JournalCore {
    /// Retain the expected full pin and project. Pure construction; neither
    /// input is approved by this function, and no database is observed.
    pub(crate) fn new(authority: current::Authority, project: [u8; 32]) -> Self {
        Self { authority, project }
    }

    /// Initialize only an empty, exclusively owned unpublished staging database.
    /// The future file layer must establish those ownership/publication facts;
    /// this function cannot establish them from a Connection. Existing user
    /// schema refuses without adoption. Both tables and genesis metadata share
    /// one transaction; SQL/cancellation/rollback causes are retained. No WAL
    /// checkpoint, file close, publication or durability qualification is implied.
    pub(crate) fn initialize_unpublished(
        &self,
        ctx: &Context,
        connection: &Connection,
    ) -> Result<(), Error> {
        // An existing transaction belongs to its caller; never roll it back.
        if !connection.is_autocommit() {
            return Err(Error::State);
        }
        Journal::configure(ctx, connection)?;
        transaction(ctx, connection, |connection| {
            crate::check_journal_namespace(connection)?;
            let existing: i64 = connection.query_row(
                "SELECT count(*) FROM main.sqlite_master WHERE name NOT GLOB 'sqlite_*'",
                [],
                |row| row.get(0),
            )?;
            if existing != 0 {
                return Err(Error::Exists);
            }
            connection.execute_batch(
                "CREATE TABLE main.enrollment_meta (singleton INTEGER PRIMARY KEY CHECK(singleton=1), schema_version INTEGER NOT NULL, authority_key_id TEXT NOT NULL, project_digest TEXT NOT NULL, sequence INTEGER NOT NULL CHECK(sequence>=0), digest TEXT NOT NULL);
                 CREATE TABLE main.enrollment_events (sequence INTEGER PRIMARY KEY CHECK(sequence>0), body BLOB NOT NULL)",
            )?;
            let inserted = connection.execute(
                "INSERT INTO main.enrollment_meta(singleton,schema_version,authority_key_id,project_digest,sequence,digest) VALUES(1,?,?,?,0,'')",
                params![SCHEMA_VERSION, self.authority.key_id(), crate::hex(&self.project)],
            )?;
            if inserted != 1 { return Err(Error::Schema); }
            let initialized = self.load(ctx, connection)?;
            if initialized.head != current::Head::genesis() || !initialized.records.is_empty() {
                return Err(Error::Head);
            }
            Ok(())
        })
    }

    /// Reverify every stored exact frame and the declared terminal metadata.
    /// Requires the caller's SQLite reservation and configured owned connection.
    /// No state is repaired or learned as a trusted independent head; malformed
    /// metadata, wrong context, sequence, signature or history refuses with its
    /// typed cause. TEXT/BLOB semantics match the existing journal byte reader.
    fn load(&self, ctx: &Context, connection: &Connection) -> Result<Loaded, Error> {
        ctx.check()?;
        crate::check_journal_schema(connection)?;
        let count: i64 =
            connection.query_row("SELECT count(*) FROM main.enrollment_meta", [], |row| row.get(0))?;
        if count != 1 {
            return Err(Error::Context);
        }
        let (version, key, project, sequence, digest): (i64, String, String, i64, String) =
            connection.query_row(
                "SELECT schema_version,authority_key_id,project_digest,sequence,digest FROM main.enrollment_meta WHERE singleton=1",
                [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )?;
        if version != SCHEMA_VERSION
            || key != self.authority.key_id()
            || project != crate::hex(&self.project)
        {
            return Err(Error::Context);
        }
        let declared = current::Head::new(sequence, &digest).map_err(Error::CurrentWire)?;
        let mut query =
            connection.prepare("SELECT sequence,body FROM main.enrollment_events ORDER BY sequence")?;
        let mut rows = query.query([])?;
        let mut head = current::Head::genesis();
        let mut records = HashMap::new();
        while let Some(row) = rows.next()? {
            ctx.check()?;
            let stored_sequence: i64 = row.get(0)?;
            let raw = event_bytes(row.get_ref(1)?)?;
            let verified = current::verify_change(&raw, &self.authority, self.project, &head)
                .map_err(|cause| Error::History(Box::new(Error::CurrentWire(cause))))?;
            if stored_sequence != verified.sequence() {
                return Err(Error::Head);
            }
            advance(&mut records, &verified).map_err(|cause| Error::History(Box::new(cause)))?;
            head = verified.next_head();
        }
        if head != declared {
            return Err(Error::Head);
        }
        Ok(Loaded { head, records })
    }

    /// Read a fully reverified head and active IDs under one write reservation.
    /// No append or file operation occurs. The returned head is observed data,
    /// not an independently adopted rollback checkpoint. SQL/context/history,
    /// cancellation and rollback errors propagate; no retry or cap is added.
    pub(crate) fn snapshot(
        &self,
        ctx: &Context,
        connection: &Connection,
    ) -> Result<(current::Head, Vec<String>), Error> {
        // An existing transaction belongs to its caller; never roll it back.
        if !connection.is_autocommit() {
            return Err(Error::State);
        }
        Journal::configure(ctx, connection)?;
        transaction(ctx, connection, |connection| {
            let loaded = self.load(ctx, connection)?;
            let mut active: Vec<String> = loaded
                .records
                .into_iter()
                .filter(|(_, entry)| !entry.revoked)
                .map(|(id, _)| id)
                .collect();
            active.sort();
            Ok((loaded.head, active))
        })
    }

    /// Verify a nonempty ordered batch against the supplied base and pins,
    /// without touching SQLite. Return its predicted head and exact signed
    /// frames, or the original wire/cancellation error. This grants no rights.
    fn verify_batch(
        &self,
        ctx: &Context,
        base: &current::Head,
        raws: &[&[u8]],
    ) -> Result<(current::Head, Vec<current::VerifiedProposal>), Error> {
        ctx.check()?;
        if raws.is_empty() {
            return Err(Error::Change);
        }
        let mut next = base.clone();
        let mut verified = Vec::with_capacity(raws.len());
        for raw in raws {
            ctx.check()?;
            let proposal = current::verify_change(raw, &self.authority, self.project, &next)
                .map_err(Error::CurrentWire)?;
            next = proposal.next_head();
            verified.push(proposal);
        }
        Ok((next, verified))
    }

    /// Compare all expected bytes inside the same reservation as the full
    /// history check. Propagate cancellation, SQLite and byte-decoding errors.
    /// A mismatch refuses even if the caller already checked the head.
    fn match_frames(
        ctx: &Context,
        connection: &Connection,
        verified: &[current::VerifiedProposal],
    ) -> Result<(), Error> {
        for proposal in verified {
            ctx.check()?;
            let stored = connection.query_row(
                "SELECT body FROM main.enrollment_events WHERE sequence=?",
                [proposal.sequence()],
                |row| Ok(event_bytes(row.get_ref(0)?)),
            )??;
            if stored != proposal.raw() {
                return Err(Error::Change);
            }
        }
        Ok(())
    }

    /// Confirm only a complete terminal batch on an owned connection.
    /// Reverify the supplied originals and stored history under the same pins.
    /// Reserve SQLite as in snapshot, without appending or repairing rows.
    /// Any other head (including the base) refuses. Preserve wire, storage,
    /// cancellation and rollback causes. Success is a local observation only,
    /// not an independent receipt, freshness check or authority to retry.
    pub(crate) fn confirm_batch(
        &self,
        ctx: &Context,
        connection: &Connection,
        base: &current::Head,
        raws: &[&[u8]],
    ) -> Result<current::Head, Error> {
        let (next, verified) = self.verify_batch(ctx, base, raws)?;
        if !connection.is_autocommit() {
            return Err(Error::State);
        }
        Journal::configure(ctx, connection)?;
        transaction(ctx, connection, |connection| {
            self.check_terminal(ctx, connection, &next, &verified)
        })
    }

    /// Check history and original bytes together in the caller's transaction.
    /// A valid prefix or a later head cannot acknowledge the supplied batch.
    fn check_terminal(
        &self,
        ctx: &Context,
        connection: &Connection,
        next: &current::Head,
        verified: &[current::VerifiedProposal],
    ) -> Result<current::Head, Error> {
        let loaded = self.load(ctx, connection)?;
        if &loaded.head != next {
            return Err(Error::Head);
        }
        Self::match_frames(ctx, connection, verified)?;
        Ok(loaded.head)
    }

    /// Validate the complete nonempty batch before storage, then atomically
    /// append it only at the independently supplied base. Exact byte-for-byte
    /// replay is accepted only at that batch's terminal head. A later journal
    /// advancement refuses the stale batch. All events and metadata commit in
    /// one transaction, retaining SQL/cancellation/rollback causes on refusal.
    /// No business callback, signature creation, file publication or rights are
    /// provided by this internal method; the future retained handle owns close.
    pub(crate) fn apply_batch(
        &self,
        ctx: &Context,
        connection: &Connection,
        base: &current::Head,
        raws: &[&[u8]],
    ) -> Result<current::Head, Error> {
        self.write_batch(ctx, connection, base, raws, WriteMode::AllowExactReplay)
    }

    /// Check the base and append in one SQLite reservation. FreshOnly rejects
    /// even an identical terminal batch. ReplaceActive additionally checks the
    /// revoked record against the supplied body under the same reservation.
    /// The caller must reconcile separately.
    /// Preserve wire, storage, rollback and cancellation errors.
    fn write_batch(
        &self,
        ctx: &Context,
        connection: &Connection,
        base: &current::Head,
        raws: &[&[u8]],
        mode: WriteMode<'_>,
    ) -> Result<current::Head, Error> {
        let (next, verified) = self.verify_batch(ctx, base, raws)?;
        // An existing transaction belongs to its caller; never roll it back.
        if !connection.is_autocommit() {
            return Err(Error::State);
        }
        Journal::configure(ctx, connection)?;
        transaction(ctx, connection, |connection| {
            let mut loaded = self.load(ctx, connection)?;
            if loaded.head == next && matches!(mode, WriteMode::AllowExactReplay) {
                Self::match_frames(ctx, connection, &verified)?;
                return Ok(loaded.head);
            }
            if &loaded.head != base {
                return Err(Error::Head);
            }
            if let WriteMode::ReplaceActive(expected) = mode {
                let [prior, replacement] = verified.as_slice() else {
                    return Err(Error::Change);
                };
                if prior.operation() != "revoke" || replacement.operation() != "enroll" {
                    return Err(Error::Change);
                }
                let active = loaded.records.get(prior.id()).ok_or(Error::Missing)?;
                if active.revoked {
                    return Err(Error::Revoked);
                }
                if active.record.body.as_slice() != expected {
                    return Err(Error::Context);
                }
            }
            for proposal in &verified {
                ctx.check()?;
                advance(&mut loaded.records, proposal)?;
                let inserted = connection.execute(
                    "INSERT INTO main.enrollment_events(sequence,body) VALUES(?,?)",
                    params![proposal.sequence(), proposal.raw()],
                )?;
                if inserted != 1 { return Err(Error::Change); }
            }
            let changed = connection.execute(
                "UPDATE main.enrollment_meta SET sequence=?,digest=? WHERE singleton=1 AND sequence=? AND digest=?",
                params![next.sequence(), next.digest(), base.sequence(), base.digest()],
            )?;
            if changed != 1 {
                return Err(Error::Head);
            }
            // Read back and authenticate final MAIN contents before COMMIT.
            if self.load(ctx, connection)?.head != next { return Err(Error::Head); }
            Self::match_frames(ctx, connection, &verified)?;
            Ok(next.clone())
        })
    }
}

/// Apply enrollment/revocation rules to a previously cryptographically verified
/// frame. Duplicate enrollment (including a revoked ID), missing revocation and
/// repeated revocation refuse without changing the map. This local projection
/// alone proves neither persistence nor business authority.
fn advance(
    records: &mut HashMap<String, Entry>,
    proposal: &current::VerifiedProposal,
) -> Result<(), Error> {
    if proposal.operation() == "enroll" {
        if records.contains_key(proposal.id()) {
            return Err(Error::Exists);
        }
        records.insert(
            proposal.id().to_owned(),
            Entry {
                record: Record {
                    id: proposal.id().to_owned(),
                    body: proposal.body().to_vec(),
                    enrolled_sequence: proposal.sequence(),
                },
                revoked: false,
            },
        );
    } else {
        let entry = records.get_mut(proposal.id()).ok_or(Error::Missing)?;
        if entry.revoked {
            return Err(Error::Revoked);
        }
        entry.revoked = true;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use std::error::Error as _;
    use swarm_enrollment_config::AuthorityPin;
    use swarm_hybrid_signature::SigningKey;

    const PROJECT: [u8; 32] = [0x23; 32];

    /// Synthetic-only fixture. In-memory SQLite exercises transaction semantics,
    /// not WAL/file publication, protected key loading or explicit-close faults.
    fn fixture() -> (Context, Connection, SigningKey, JournalCore) {
        let key = SigningKey::from_seeds(&[0x41; 32], &[0x59; 32]);
        let pin = AuthorityPin::parse(&URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes()))
            .expect("synthetic pin");
        let core = JournalCore::new(current::Authority::new(&pin).expect("authority"), PROJECT);
        let connection = Connection::open_in_memory().expect("isolated memory SQLite");
        let ctx = Context::new();
        core.initialize_unpublished(&ctx, &connection)
            .expect("new schema2");
        let (head, ids) = core
            .snapshot(&ctx, &connection)
            .expect("positive genesis control");
        assert_eq!(head, current::Head::genesis());
        assert!(ids.is_empty());
        (ctx, connection, key, core)
    }

    fn proposal(key: &SigningKey, core: &JournalCore, base: &current::Head, id: &str) -> Vec<u8> {
        current::sign_change(
            key,
            &core.authority,
            PROJECT,
            base,
            "enroll",
            id,
            b"synthetic-body",
        )
        .expect("synthetic signed proposal")
    }

    fn next(core: &JournalCore, base: &current::Head, raw: &[u8]) -> current::Head {
        current::verify_change(raw, &core.authority, PROJECT, base)
            .expect("pure control verifies")
            .next_head()
    }

    /// A valid terminal pair must be observable without applying it to an
    /// empty or partially advanced journal. Independent writes build the
    /// fixtures. Only a separate, explicit append may complete the pair.
    #[test]
    fn confirmation_never_appends_at_base_or_intermediate_head() {
        let (ctx, connection, key, core) = fixture();
        let base = current::Head::genesis();
        let first = proposal(&key, &core, &base, "first");
        let one = next(&core, &base, &first);
        let second = proposal(&key, &core, &one, "second");
        let pair = [first.as_slice(), second.as_slice()];
        let terminal = core.apply_batch(&ctx, &connection, &base, &pair).unwrap();
        let confirm = |db: &Connection| core.confirm_batch(&ctx, db, &base, &pair);
        assert_eq!(confirm(&connection).unwrap(), terminal);

        connection.execute_batch("BEGIN").unwrap();
        assert!(matches!(confirm(&connection), Err(Error::State)));
        assert!(!connection.is_autocommit());
        connection.execute_batch("ROLLBACK").unwrap();
        assert_eq!(confirm(&connection).unwrap(), terminal);

        let other = Connection::open_in_memory().unwrap();
        core.initialize_unpublished(&ctx, &other).unwrap();
        assert!(matches!(confirm(&other), Err(Error::Head)));
        assert_eq!(core.snapshot(&ctx, &other).unwrap(), (base.clone(), Vec::<String>::new()));
        core.apply_batch(&ctx, &other, &base, &[&first]).unwrap();
        assert!(matches!(confirm(&other), Err(Error::Head)));
        assert_eq!(core.snapshot(&ctx, &other).unwrap(), (one.clone(), vec!["first".to_owned()]));
        core.apply_batch(&ctx, &other, &one, &[&second]).unwrap();
        assert_eq!(confirm(&other).unwrap(), terminal);

        assert!(matches!(core.confirm_batch(&ctx, &other, &base, &[]), Err(Error::Change)));
        let alternate = proposal(&key, &core, &one, "alternate");
        assert!(matches!(
            core.confirm_batch(&ctx, &other, &base, &[&first, &alternate]),
            Err(Error::Head)
        ));
        assert_eq!(confirm(&other).unwrap(), terminal);
        let third = proposal(&key, &core, &terminal, "third");
        let later = core.apply_batch(&ctx, &other, &terminal, &[&third]).unwrap();
        assert!(matches!(confirm(&other), Err(Error::Head)));
        assert_eq!(core.snapshot(&ctx, &other).unwrap().0, later);
    }

    #[test]
    fn full_batch_replay_only_at_terminal_head_then_stale_refusal() {
        let (ctx, connection, key, core) = fixture();
        let base = current::Head::genesis();
        let first = proposal(&key, &core, &base, "first");
        let one = next(&core, &base, &first);
        let second = proposal(&key, &core, &one, "second");
        let batch = [first.as_slice(), second.as_slice()];
        let terminal = core
            .apply_batch(&ctx, &connection, &base, &batch)
            .expect("batch commit");
        assert_eq!(
            core.apply_batch(&ctx, &connection, &base, &batch)
                .expect("exact replay"),
            terminal
        );
        let count: i64 = connection
            .query_row("SELECT count(*) FROM enrollment_events", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count, 2);
        let third = proposal(&key, &core, &terminal, "third");
        let final_head = core
            .apply_batch(&ctx, &connection, &terminal, &[&third])
            .expect("advance");
        assert!(matches!(
            core.apply_batch(&ctx, &connection, &base, &batch),
            Err(Error::Head)
        ));
        let (observed, ids) = core
            .snapshot(&ctx, &connection)
            .expect("read after refusal");
        assert_eq!(observed, final_head);
        assert_eq!(ids, ["first", "second", "third"]);
    }

    #[test]
    fn later_batch_failure_rolls_back_first_insert_and_recovers() {
        let (ctx, connection, key, core) = fixture();
        let first = proposal(&key, &core, &current::Head::genesis(), "first");
        let one = core
            .apply_batch(&ctx, &connection, &current::Head::genesis(), &[&first])
            .expect("positive commit");
        let second = proposal(&key, &core, &one, "second");
        let two = next(&core, &one, &second);
        let duplicate = proposal(&key, &core, &two, "first");
        assert!(matches!(
            core.apply_batch(&ctx, &connection, &one, &[&second, &duplicate]),
            Err(Error::Exists)
        ));
        let (head, ids) = core.snapshot(&ctx, &connection).expect("rollback observed");
        assert_eq!(head, one);
        assert_eq!(ids, ["first"]);
        let count: i64 = connection
            .query_row("SELECT count(*) FROM enrollment_events", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count, 1, "no partial second event");
        assert_eq!(
            core.apply_batch(&ctx, &connection, &one, &[&second])
                .expect("recovery"),
            two
        );
    }

    #[test]
    fn existing_schema_and_caller_transaction_refuse_without_adoption() {
        let (ctx, connection, _, core) = fixture();
        assert!(matches!(
            core.initialize_unpublished(&ctx, &connection),
            Err(Error::Exists)
        ));
        core.snapshot(&ctx, &connection)
            .expect("existing schema unmodified");
        let other = Connection::open_in_memory().expect("separate fixture");
        other.execute_batch("BEGIN; CREATE TABLE sqliteProof(value INTEGER); INSERT INTO sqliteProof VALUES(17)").expect("caller reservation");
        assert!(matches!(
            core.initialize_unpublished(&ctx, &other),
            Err(Error::State)
        ));
        assert!(
            !other.is_autocommit(),
            "must not roll back caller transaction"
        );
        let value: i64 = other
            .query_row("SELECT value FROM sqliteProof", [], |r| r.get(0))
            .expect("caller value retained");
        assert_eq!(value, 17);
        other
            .execute_batch("COMMIT")
            .expect("owner completes transaction");
        assert!(
            matches!(
                core.initialize_unpublished(&ctx, &other),
                Err(Error::Exists)
            ),
            "sqliteProof is a user table, not a sqlite_ internal table"
        );
        core.snapshot(&ctx, &connection)
            .expect("positive recovery control");
    }

    #[test]
    fn wrong_context_schema_and_tampered_history_refuse_then_recover() {
        let (ctx, connection, key, core) = fixture();
        let first = proposal(&key, &core, &current::Head::genesis(), "first");
        let expected = core
            .apply_batch(&ctx, &connection, &current::Head::genesis(), &[&first])
            .expect("positive history");
        let wrong = JournalCore::new(core.authority.clone(), [0x42; 32]);
        assert!(matches!(
            wrong.snapshot(&ctx, &connection),
            Err(Error::Context)
        ));
        core.snapshot(&ctx, &connection).expect("context recovery");
        connection
            .execute("UPDATE enrollment_meta SET schema_version=1", [])
            .expect("isolated schema fault");
        assert!(matches!(
            core.snapshot(&ctx, &connection),
            Err(Error::Context)
        ));
        connection
            .execute("UPDATE enrollment_meta SET schema_version=2", [])
            .expect("restore synthetic metadata");
        core.snapshot(&ctx, &connection).expect("schema recovery");
        connection
            .execute(
                "UPDATE enrollment_events SET body=? WHERE sequence=1",
                [b"private-test-sentinel".as_slice()],
            )
            .expect("isolated frame fault");
        let error = core
            .snapshot(&ctx, &connection)
            .expect_err("tampered frame refuses");
        assert!(matches!(error, Error::History(_)));
        assert!(!format!("{error:?} {error}").contains("private-test-sentinel"));
        assert!(error.source().is_some(), "typed history cause retained");
        connection
            .execute(
                "UPDATE enrollment_events SET body=? WHERE sequence=1",
                [&first],
            )
            .expect("restore exact synthetic bytes");
        assert_eq!(
            core.snapshot(&ctx, &connection)
                .expect("history recovery")
                .0,
            expected
        );
    }

    #[test]
    fn revocation_refusals_preserve_history_and_recovery() {
        let (ctx, connection, key, core) = fixture();
        let first = proposal(&key, &core, &current::Head::genesis(), "first");
        let one = core
            .apply_batch(&ctx, &connection, &current::Head::genesis(), &[&first])
            .expect("positive enrollment");
        let missing = current::sign_change(
            &key,
            &core.authority,
            PROJECT,
            &one,
            "revoke",
            "missing",
            b"",
        )
        .expect("valid signed missing revocation");
        assert!(matches!(
            core.apply_batch(&ctx, &connection, &one, &[&missing]),
            Err(Error::Missing)
        ));
        assert_eq!(
            core.snapshot(&ctx, &connection)
                .expect("missing refusal unchanged")
                .0,
            one
        );
        let revoke =
            current::sign_change(&key, &core.authority, PROJECT, &one, "revoke", "first", b"")
                .expect("valid revocation");
        let two = core
            .apply_batch(&ctx, &connection, &one, &[&revoke])
            .expect("revocation recovery");
        let (head, ids) = core
            .snapshot(&ctx, &connection)
            .expect("revoked no longer active");
        assert_eq!(head, two);
        assert!(ids.is_empty());
        let repeated =
            current::sign_change(&key, &core.authority, PROJECT, &two, "revoke", "first", b"")
                .expect("signed repeat");
        assert!(matches!(
            core.apply_batch(&ctx, &connection, &two, &[&repeated]),
            Err(Error::Revoked)
        ));
        assert_eq!(
            core.snapshot(&ctx, &connection)
                .expect("repeat refusal unchanged")
                .0,
            two
        );
        let reenroll = proposal(&key, &core, &two, "first");
        assert!(matches!(
            core.apply_batch(&ctx, &connection, &two, &[&reenroll]),
            Err(Error::Exists)
        ));
        assert_eq!(
            core.snapshot(&ctx, &connection)
                .expect("reenroll refusal unchanged")
                .0,
            two
        );
        let recovery = proposal(&key, &core, &two, "second");
        core.apply_batch(&ctx, &connection, &two, &[&recovery])
            .expect("independent enrollment recovery");
        assert_eq!(
            core.snapshot(&ctx, &connection)
                .expect("final active set")
                .1,
            ["second"]
        );
    }

    #[test]
    fn ignored_insert_trigger_refuses_without_advancing_metadata_and_recovers() {
        let (ctx, connection, key, core) = fixture();
        let base = current::Head::genesis();
        let raw = proposal(&key, &core, &base, "first");
        next(&core, &base, &raw);
        connection.execute_batch("CREATE TRIGGER skip_event BEFORE INSERT ON enrollment_events BEGIN SELECT RAISE(IGNORE); END").expect("isolated ignoring trigger");
        assert!(core.apply_batch(&ctx, &connection, &base, &[&raw]).is_err(), "cannot acknowledge an event suppressed by a trigger");
        let rows: i64 = connection.query_row("SELECT count(*) FROM main.enrollment_events", [], |r| r.get(0)).expect("main event count");
        let sequence: i64 = connection.query_row("SELECT sequence FROM main.enrollment_meta", [], |r| r.get(0)).expect("main metadata");
        assert_eq!((rows, sequence), (0, 0));
        connection.execute_batch("DROP TRIGGER skip_event").expect("remove isolated fault");
        core.apply_batch(&ctx, &connection, &base, &[&raw]).expect("same valid proposal recovers");
    }

    #[test]
    fn rewriting_and_temp_triggers_refuse_then_recover() {
        let (ctx, connection, key, core) = fixture();
        let base = current::Head::genesis();
        let raw = proposal(&key, &core, &base, "first");
        connection.execute_batch("CREATE TRIGGER erase_event AFTER INSERT ON enrollment_events BEGIN DELETE FROM enrollment_events WHERE sequence=NEW.sequence; END").expect("isolated rewriting trigger");
        assert!(core.apply_batch(&ctx, &connection, &base, &[&raw]).is_err(), "direct changed-row count alone cannot establish persisted history");
        connection.execute_batch("DROP TRIGGER erase_event").expect("remove rewriting fault");
        let one = core.apply_batch(&ctx, &connection, &base, &[&raw]).expect("recovery after trigger removal");
        core.snapshot(&ctx, &connection).expect("valid history before temp trigger");
        let second = proposal(&key, &core, &one, "second");
        connection.execute_batch("CREATE TEMP TRIGGER skip_meta BEFORE UPDATE ON main.enrollment_meta BEGIN SELECT RAISE(IGNORE); END").expect("isolated temp trigger on main");
        assert!(core.apply_batch(&ctx, &connection, &one, &[&second]).is_err());
        let rows: i64 = connection.query_row("SELECT count(*) FROM main.enrollment_events", [], |r| r.get(0)).expect("main count after refusal");
        assert_eq!(rows, 1);
        connection.execute_batch("DROP TRIGGER temp.skip_meta").expect("remove temp trigger");
        core.apply_batch(&ctx, &connection, &one, &[&second]).expect("new event recovery");
    }

    #[test]
    fn temporary_homonyms_never_redirect_current_writes() {
        let (ctx, connection, key, core) = fixture();
        connection.execute_batch("CREATE TEMP TABLE unrelated(value INTEGER)").expect("benign temp table");
        core.snapshot(&ctx, &connection).expect("unrelated temp data is not forbidden");
        let base = current::Head::genesis();
        let raw = proposal(&key, &core, &base, "first");
        connection.execute_batch("CREATE TEMP TABLE enrollment_meta AS SELECT * FROM main.enrollment_meta; CREATE TEMP TABLE ENROLLMENT_EVENTS AS SELECT * FROM main.enrollment_events").expect("isolated shadow namespace");
        assert!(core.snapshot(&ctx, &connection).is_err(), "ambiguous caller namespace must refuse");
        assert!(core.apply_batch(&ctx, &connection, &base, &[&raw]).is_err());
        let main_rows: i64 = connection.query_row("SELECT count(*) FROM main.enrollment_events", [], |r| r.get(0)).expect("main count");
        let temp_rows: i64 = connection.query_row("SELECT count(*) FROM temp.ENROLLMENT_EVENTS", [], |r| r.get(0)).expect("temp count");
        assert_eq!((main_rows, temp_rows), (0, 0));
        connection.execute_batch("DROP TABLE temp.enrollment_meta; DROP TABLE temp.ENROLLMENT_EVENTS").expect("remove shadows");
        core.apply_batch(&ctx, &connection, &base, &[&raw]).expect("main-only recovery");
    }

    #[test]
    fn initialization_refuses_a_temp_journal_without_creating_main_tables() {
        let (ctx, _, _, core) = fixture();
        let fresh = Connection::open_in_memory().expect("fresh isolated connection");
        fresh.execute_batch("CREATE TEMP TABLE enrollment_meta(singleton,schema_version,authority_key_id,project_digest,sequence,digest); CREATE TEMP TABLE enrollment_events(sequence,body)").expect("temp journal names only");
        assert!(core.initialize_unpublished(&ctx, &fresh).is_err());
        let main_tables: i64 = fresh.query_row("SELECT count(*) FROM main.sqlite_master WHERE type='table'", [], |r| r.get(0)).expect("no main adoption");
        assert_eq!(main_tables, 0);
        fresh.execute_batch("DROP TABLE temp.enrollment_meta; DROP TABLE temp.enrollment_events").expect("remove isolated shadow");
        core.initialize_unpublished(&ctx, &fresh).expect("same fresh connection recovers");
    }

    /// An unrelated trigger's name is not a journal table/view binding.
    /// Keep a valid journal control, then retain that trigger while committing
    /// exact signed bytes; no trigger on a journal table is admitted by this case.
    #[test]
    fn unrelated_trigger_named_like_journal_does_not_block_commit() {
        let (ctx, connection, key, core) = fixture();
        let genesis = current::Head::genesis();
        assert_eq!(core.snapshot(&ctx, &connection).expect("valid control").0, genesis);
        connection.execute_batch("CREATE TABLE unrelated(value INTEGER); CREATE TRIGGER enrollment_events AFTER INSERT ON unrelated BEGIN SELECT 1; END").expect("unrelated trigger with journal name");
        let first = proposal(&key, &core, &genesis, "first");
        let one = core.apply_batch(&ctx, &connection, &genesis, &[&first]).expect("unrelated trigger does not intercept journal");
        assert_eq!(core.snapshot(&ctx, &connection).expect("authenticated main snapshot").0, one);
        let stored: Vec<u8> = connection.query_row("SELECT body FROM main.enrollment_events WHERE sequence=1", [], |row| row.get(0)).expect("exact stored bytes");
        assert_eq!(stored, first);
        let retained: i64 = connection.query_row("SELECT count(*) FROM main.sqlite_master WHERE type='trigger' AND name='enrollment_events' AND tbl_name='unrelated'", [], |row| row.get(0)).expect("unrelated trigger retained");
        assert_eq!(retained, 1);
    }

    /// An inbound cascade must not turn a journal head update into an unrelated
    /// write. Refuse even with FK enforcement disabled, preserve both states,
    /// then admit the same exact batch after removing the isolated relation.
    #[test]
    fn incoming_foreign_key_refuses_before_cascade_and_recovers() {
        for enforcement in ["ON", "OFF"] {
            let (ctx, connection, key, core) = fixture();
            connection.execute_batch(if enforcement == "ON" { "PRAGMA foreign_keys=ON" } else { "PRAGMA foreign_keys=OFF" }).expect("explicit fixture enforcement");
            let genesis = current::Head::genesis();
            assert_eq!(core.snapshot(&ctx, &connection).expect("valid same-setting control").0, genesis);
            connection.execute_batch("CREATE UNIQUE INDEX isolated_meta_sequence ON enrollment_meta(sequence); CREATE TABLE unrelated_relation(id INTEGER PRIMARY KEY, parent INTEGER REFERENCES enrollment_meta(sequence) ON UPDATE CASCADE); INSERT INTO unrelated_relation VALUES(1,0)").expect("incoming relation fixture");
            let first = proposal(&key, &core, &genesis, "first");
            assert!(matches!(core.apply_batch(&ctx, &connection, &genesis, &[&first]), Err(Error::Schema)));
            let state: (i64, i64, i64) = connection.query_row("SELECT (SELECT sequence FROM main.enrollment_meta WHERE singleton=1), (SELECT count(*) FROM main.enrollment_events), (SELECT parent FROM main.unrelated_relation WHERE id=1)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).expect("journal and unrelated row retained");
            assert_eq!(state, (0, 0, 0));
            assert!(connection.is_autocommit(), "refusal rolled back its own reservation");
            connection.execute_batch("DROP TABLE unrelated_relation; DROP INDEX isolated_meta_sequence").expect("remove isolated relation");
            let one = core.apply_batch(&ctx, &connection, &genesis, &[&first]).expect("exact batch recovery");
            assert_eq!(core.snapshot(&ctx, &connection).expect("recovery history").0, one);
        }
    }

    /// Foreign keys unrelated to either journal table are outside this guard;
    /// a subsequent FK declared on the journal itself is refused, not repaired.
    #[test]
    fn unrelated_foreign_keys_remain_allowed_but_journal_foreign_keys_refuse() {
        let (ctx, connection, key, core) = fixture();
        let genesis = current::Head::genesis();
        core.snapshot(&ctx, &connection).expect("valid journal control");
        connection.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE unrelated_parent(id INTEGER PRIMARY KEY); CREATE TABLE unrelated_child(id INTEGER REFERENCES unrelated_parent(id)); INSERT INTO unrelated_parent VALUES(1); INSERT INTO unrelated_child VALUES(1)").expect("unrelated valid foreign key");
        let first = proposal(&key, &core, &genesis, "first");
        let one = core.apply_batch(&ctx, &connection, &genesis, &[&first]).expect("unrelated relation allowed");
        assert_eq!(core.snapshot(&ctx, &connection).expect("valid same-setting control").0, one);
        connection.execute_batch("DROP TABLE main.enrollment_events; CREATE TABLE main.enrollment_events(sequence INTEGER PRIMARY KEY REFERENCES unrelated_parent(id), body BLOB NOT NULL)").expect("outgoing journal relation fixture");
        connection.execute("INSERT INTO main.enrollment_events VALUES(1,?)", [&first]).expect("preserve exact frame under valid outgoing relation");
        assert!(matches!(core.snapshot(&ctx, &connection), Err(Error::Schema)));
        let retained: (i64, Vec<u8>) = connection.query_row("SELECT (SELECT id FROM main.unrelated_child),body FROM main.enrollment_events WHERE sequence=1", [], |row| Ok((row.get(0)?, row.get(1)?))).expect("unrelated data and journal bytes retained");
        assert_eq!(retained, (1, first.clone()));
        connection.execute_batch("DROP TABLE main.enrollment_events; CREATE TABLE main.enrollment_events(sequence INTEGER PRIMARY KEY CHECK(sequence>0),body BLOB NOT NULL)").expect("restore isolated journal schema");
        connection.execute("INSERT INTO main.enrollment_events VALUES(1,?)", [&first]).expect("restore exact frame");
        assert_eq!(core.snapshot(&ctx, &connection).expect("recovery with unrelated FK retained").0, one);
    }

    /// Exercise the same hostile namespaces on the unchanged v1 wire protocol.
    /// This is a real signed legacy in-memory journal, not a filesystem test.
    #[test]
    fn legacy_journal_shares_namespace_and_trigger_guards() {
        let ctx = Context::new();
        let connection = Connection::open_in_memory().expect("legacy isolated SQLite");
        let key = crate::SigningKey::from_bytes(&[0x73; 32]);
        let public = key.verifying_key().to_bytes();
        let journal = Journal {
            path: std::path::PathBuf::new(), key: public.to_vec(),
            key_id: crate::hash(&public), project: crate::hex(&PROJECT),
            closed: std::sync::RwLock::new(false),
        };
        Journal::configure(&ctx, &connection).expect("owned memory settings");
        connection.execute_batch("CREATE TABLE enrollment_meta(singleton INTEGER PRIMARY KEY,schema_version INTEGER,authority_key_id TEXT,project_digest TEXT,sequence INTEGER,digest TEXT); CREATE TABLE enrollment_events(sequence INTEGER PRIMARY KEY,body BLOB)").expect("legacy memory schema");
        connection.execute("INSERT INTO main.enrollment_meta VALUES(1,1,?,?,0,'')", params![journal.key_id, journal.project]).expect("legacy genesis");
        journal.transaction(&ctx, &connection, |c| journal.load(&ctx, c).map(|_| ())).expect("legacy valid control");
        let base = crate::Head::default();
        let raw = crate::sign_change(&key, PROJECT, &base, "enroll", "legacy-first", b"synthetic-body").expect("real v1 signature");
        let raws = [raw.as_slice()];
        let (changes, terminal) = journal.prepare_batch(&ctx, &base, &raws).expect("legacy pure batch");
        connection.execute_batch("CREATE TRIGGER skip_legacy BEFORE INSERT ON enrollment_events BEGIN SELECT RAISE(IGNORE); END").expect("legacy trigger fault");
        assert!(journal.apply_prepared(&ctx, &connection, &base, &raws, &changes, &terminal).is_err());
        connection.execute_batch("DROP TRIGGER skip_legacy").expect("remove legacy trigger");
        connection.execute_batch("CREATE TEMP TABLE enrollment_meta AS SELECT * FROM main.enrollment_meta; CREATE TEMP TABLE enrollment_events AS SELECT * FROM main.enrollment_events").expect("legacy shadow fault");
        assert!(journal.apply_prepared(&ctx, &connection, &base, &raws, &changes, &terminal).is_err());
        connection.execute_batch("DROP TABLE temp.enrollment_meta; DROP TABLE temp.enrollment_events").expect("remove legacy shadows");
        journal.apply_prepared(&ctx, &connection, &base, &raws, &changes, &terminal).expect("legacy signed batch recovery");
        let stored: Vec<u8> = connection.query_row("SELECT body FROM main.enrollment_events WHERE sequence=1", [], |r| r.get(0)).expect("exact legacy main bytes");
        assert_eq!(stored, raw);
    }

    #[test]
    fn cancellation_keeps_current_wire_cause_and_fresh_request_recovers() {
        let (ctx, connection, key, core) = fixture();
        let first = proposal(&key, &core, &current::Head::genesis(), "first");
        let head = core
            .apply_batch(&ctx, &connection, &current::Head::genesis(), &[&first])
            .expect("positive commit");
        let failure =
            current::verify_change(b"private-test-sentinel", &core.authority, PROJECT, &head)
                .expect_err("synthetic malformed JSON");
        let result: Result<(), Error> = transaction(&ctx, &connection, |_| {
            ctx.cancel();
            Err(Error::CurrentWire(failure))
        });
        let error = result.expect_err("combined primary and cancellation refuse");
        let Error::CanceledWithCause(primary) = error else {
            panic!("cancellation carrier required")
        };
        assert!(matches!(
            primary.as_ref(),
            Error::CurrentWire(current::Error::Json(_))
        ));
        assert!(!format!("{primary:?} {primary}").contains("private-test-sentinel"));
        assert!(primary
            .source()
            .expect("wire cause")
            .source()
            .expect("JSON cause")
            .is::<serde_json::Error>());
        assert!(ctx.check().is_err(), "original request remains canceled");
        assert!(connection.is_autocommit(), "shared helper rolled back");
        let fresh = Context::new();
        let second = proposal(&key, &core, &head, "second");
        let two = core
            .apply_batch(&fresh, &connection, &head, &[&second])
            .expect("new request recovers");
        assert_eq!(
            core.snapshot(&fresh, &connection)
                .expect("recovery state")
                .0,
            two
        );
    }
}

/// Exercise explicit close and reopen on a private synthetic WAL database.
/// Only setup creates the file. Reopening must never recreate a missing DB.
/// This does not certify publication, crash recovery or the production owner.
#[cfg(test)]
#[test]
fn file_reopen_confirms_without_appending() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rusqlite::OpenFlags;
    use swarm_enrollment_config::AuthorityPin;
    use swarm_hybrid_signature::SigningKey;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let ctx = Context::new();
    let key = SigningKey::from_seeds(&[0x41; 32], &[0x59; 32]);
    let pin = AuthorityPin::parse(&URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes())).unwrap();
    let project = [0x23; 32];
    let core = JournalCore::new(current::Authority::new(&pin).unwrap(), project);
    let base = current::Head::genesis();
    let sign = |head: &current::Head, id: &str| {
        current::sign_change(&key, &core.authority, project, head, "enroll", id, b"synthetic-body")
            .unwrap()
    };
    let first = sign(&base, "first");
    let middle = current::verify_change(&first, &core.authority, project, &base)
        .unwrap()
        .next_head();
    let second = sign(&middle, "second");
    let pair = [first.as_slice(), second.as_slice()];
    let reopen = || Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE);
    let db = Connection::open(&path).unwrap();
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0)).unwrap();
    assert_eq!(mode, "wal");
    core.initialize_unpublished(&ctx, &db).unwrap();
    let terminal = core.apply_batch(&ctx, &db, &base, &pair).unwrap();
    db.close().unwrap();
    let db = reopen().unwrap();
    let before = core.snapshot(&ctx, &db).unwrap();
    assert_eq!(before.0, terminal);
    assert_eq!(before.1.len(), 2);
    assert_eq!(core.confirm_batch(&ctx, &db, &base, &pair).unwrap(), terminal);
    let alternate = sign(&middle, "alternate");
    assert!(matches!(
        core.confirm_batch(&ctx, &db, &base, &[&first, &alternate]),
        Err(Error::Head)
    ));
    assert_eq!(core.confirm_batch(&ctx, &db, &base, &pair).unwrap(), terminal);
    assert_eq!(db.total_changes(), 0);
    db.close().unwrap();
    let db = reopen().unwrap();
    assert_eq!(core.snapshot(&ctx, &db).unwrap(), before);
    db.close().unwrap();
    std::fs::rename(&path, dir.path().join("retained.sqlite")).unwrap();
    assert_eq!(reopen().unwrap_err().sqlite_error_code(), Some(rusqlite::ErrorCode::CannotOpen));
    assert!(!path.exists());
    dir.close().unwrap();
}

/// Check the retained owner on a synthetic, closed WAL journal. A wrong pin
/// context, a stale base, cancellation and closed handles must never append.
#[cfg(test)]
#[test]
fn existing_owner_rejects_stale_and_closed() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use swarm_enrollment_config::AuthorityPin;
    use swarm_hybrid_signature::SigningKey;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.sqlite");
    let ctx = Context::new();
    let key = SigningKey::from_seeds(&[0x41; 32], &[0x59; 32]);
    let pin = AuthorityPin::parse(&URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes())).unwrap();
    let project = [0x23; 32];
    let core = || JournalCore::new(current::Authority::new(&pin).unwrap(), project);
    let base = current::Head::genesis();
    let journal = core();
    let raw = current::sign_change(
        &key, &journal.authority, project, &base, "enroll", "first", b"synthetic-body",
    ).unwrap();
    let db = Connection::open(&path).unwrap();
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0)).unwrap();
    assert_eq!(mode, "wal");
    journal.initialize_unpublished(&ctx, &db).unwrap();
    let end = journal.verify_batch(&ctx, &base, &[&raw]).unwrap().0;
    db.close().unwrap();
    let mut handle = existing::Existing::open(&ctx, &path, core()).unwrap();
    assert!(matches!(handle.confirm(&ctx, &base, &[&raw]), Err(Error::Head)));
    assert_eq!(handle.append_fresh(&ctx, &base, &[&raw]).unwrap(), end);
    assert!(matches!(handle.append_fresh(&ctx, &base, &[&raw]), Err(Error::Head)));
    assert_eq!(handle.confirm(&ctx, &base, &[&raw]).unwrap(), end);
    let wrong = JournalCore::new(journal.authority.clone(), [0x24; 32]);
    assert!(matches!(existing::Existing::open(&ctx, &path, wrong), Err(Error::Context)));
    let canceled = Context::new();
    canceled.cancel();
    assert!(matches!(handle.confirm(&canceled, &base, &[&raw]), Err(Error::Canceled)));
    assert!(matches!(handle.append_fresh(&canceled, &base, &[&raw]), Err(Error::Canceled)));
    let other = current::sign_change(
        &key, &journal.authority, project, &base, "enroll", "other", b"synthetic-body",
    ).unwrap();
    assert!(matches!(handle.confirm(&ctx, &base, &[&other]), Err(Error::Head)));
    assert_eq!(handle.confirm(&ctx, &base, &[&raw]).unwrap(), end);
    handle.close().unwrap();
    assert!(matches!(handle.confirm(&ctx, &base, &[&raw]), Err(Error::Closed)));
    assert!(matches!(handle.append_fresh(&ctx, &base, &[&raw]), Err(Error::Closed)));
    handle.close().unwrap();
    let absent = dir.path().join("missing.sqlite");
    assert!(matches!(existing::Existing::open(&ctx, &absent, core()), Err(Error::Sqlite(_))));
    assert!(!absent.exists());
    dir.close().unwrap();
}

/// Synthetic journal for cross-crate tests only. Never accepts an outside path.
/// Fixture setup and verification panic on errors. No publication or live pins.
#[cfg(feature = "journal-test-fixtures")]
pub struct JournalFixture {
    core: JournalCore,
    owner: existing::Existing,
    dir: tempfile::TempDir,
}

#[cfg(feature = "journal-test-fixtures")]
impl JournalFixture {
    /// Expose the private synthetic WAL path only for the lifetime of this fixture.
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("child.sqlite")
    }

    /// Seed a fresh private WAL with a signed bootstrap and assert the exact base.
    /// Requires an admitted temporary root. Panics on storage or verification errors.
    pub fn seed(
        ctx: &Context,
        authority: current::Authority,
        project: [u8; 32],
        start: &[u8],
        base: &current::Head,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("child.sqlite")).unwrap();
        let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0)).unwrap();
        assert_eq!(mode, "wal");
        let core = JournalCore::new(authority, project);
        core.initialize_unpublished(ctx, &db).unwrap();
        let head = core.apply_batch(ctx, &db, &current::Head::genesis(), &[start]).unwrap();
        assert!(&head == base);
        db.close().unwrap();
        let retained = JournalCore::new(core.authority.clone(), project);
        let owner = existing::Existing::open(ctx, &dir.path().join("child.sqlite"), retained).unwrap();
        Self { core, owner, dir }
    }

    /// Replace the exact active bootstrap once. Return the terminal head or
    /// the original journal error. The caller handles uncertain outcomes.
    pub fn apply(
        &self,
        ctx: &Context,
        base: &current::Head,
        pair: [&[u8]; 2],
        expected_bootstrap: &[u8],
    ) -> Result<current::Head, Error> {
        self.owner.replace_active(ctx, base, pair, expected_bootstrap)
    }

    /// Close and independently reopen by path, confirm the exact pair twice
    /// without writing and remove the private fixture. Return the observed
    /// terminal head for reconciliation. Panic on any failure.
    pub fn verify_reopen(
        self,
        ctx: &Context,
        base: &current::Head,
        pair: [&[u8]; 2],
        expected: &current::Head,
    ) -> current::Head {
        let mut owner = self.owner;
        owner.close().unwrap();
        let path = self.dir.path().join("child.sqlite");
        let mut journal = existing::Existing::open(ctx, &path, self.core).unwrap();
        let observed = journal.confirm(ctx, base, &pair).unwrap();
        assert!(&observed == expected);
        assert!(journal.confirm(ctx, base, &pair).unwrap() == observed);
        journal.close().unwrap();
        self.dir.close().unwrap();
        observed
    }
}

/// Retained existing-only handle to a signed v2 SQLite WAL journal.
///
/// Opens only an already created private WAL file (`O_NOFOLLOW`, no create or
/// migration), verifies its complete signed history against independently
/// supplied `(authority, project)` pins before returning, and retains the
/// connection across operations. Callers own directory protection, independent
/// parent/freshness authority and explicit `close()`. Debug redacts all pins.
pub struct CurrentJournal(existing::Existing);

impl std::fmt::Debug for CurrentJournal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CurrentJournal { .. }")
    }
}

impl CurrentJournal {
    /// Create or idempotently complete an unpublished staged v2 WAL journal
    /// containing only the exact independently pinned initial genesis frame
    /// `initial_frame` producing `expected_head`.
    ///
    /// Verifies `initial_frame` against `(authority, project, genesis)` before
    /// touching disk and requires an absolute path. When `allow_existing_resume`
    /// is false, creates a fresh `0600` regular file (`O_CREAT | O_EXCL`, never
    /// following symlinks) and refuses `Error::Exists` if already present. When
    /// `allow_existing_resume` is true, accepts an existing non-symlink `0600`
    /// single-link regular file without resetting divergent history. Enables
    /// WAL mode, initializes the v2 schema when empty, applies `[initial_frame]`
    /// at genesis (exact replay only at `expected_head`), checkpoints WAL with
    /// `TRUNCATE` (refusing busy checkpoints), and explicitly closes SQLite
    /// preserving any `Error::Close`. Caller owns parent `0700` protection,
    /// `fsync` and atomic publication. Callers also own owner-UID verification
    /// and pre-open inspection of any `-wal`/`-shm` sidecars before calling
    /// (especially when `allow_existing_resume` is true).
    pub fn create_staged_initial(
        ctx: &Context,
        path: &Path,
        authority: current::Authority,
        project: [u8; 32],
        initial_frame: &[u8],
        expected_head: &current::Head,
        allow_existing_resume: bool,
    ) -> Result<(), Error> {
        ctx.check()?;
        if !path.is_absolute() {
            return Err(Error::Context);
        }
        let genesis = current::Head::genesis();
        let verified = current::verify_change(initial_frame, &authority, project, &genesis)
            .map_err(Error::CurrentWire)?;
        if &verified.next_head() != expected_head {
            return Err(Error::Head);
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
            {
                Ok(file) => {
                    let meta = file.metadata().map_err(Error::Io)?;
                    if (meta.mode() & 0o7777) != 0o600 || meta.nlink() != 1 {
                        return Err(Error::Context);
                    }
                    drop(file);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !allow_existing_resume {
                        return Err(Error::Exists);
                    }
                    let meta = std::fs::symlink_metadata(path).map_err(Error::Io)?;
                    if meta.file_type().is_symlink()
                        || !meta.file_type().is_file()
                        || (meta.mode() & 0o7777) != 0o600
                        || meta.nlink() != 1
                    {
                        return Err(Error::Context);
                    }
                }
                Err(e) => return Err(Error::Io(e)),
            }
        }
        #[cfg(not(unix))]
        {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(file) => drop(file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !allow_existing_resume {
                        return Err(Error::Exists);
                    }
                }
                Err(e) => return Err(Error::Io(e)),
            }
        }

        let db = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let core = JournalCore::new(authority, project);
        let result = (|| -> Result<(), Error> {
            Journal::configure(ctx, &db)?;
            let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
            if mode != "wal" {
                return Err(Error::Context);
            }
            match core.initialize_unpublished(ctx, &db) {
                Ok(()) => (),
                Err(Error::Exists) if allow_existing_resume => (),
                Err(e) => return Err(e),
            }
            let head = core.apply_batch(ctx, &db, &genesis, &[initial_frame])?;
            if &head != expected_head {
                return Err(Error::Head);
            }
            let (busy, _, _): (i64, i64, i64) = db.query_row(
                "PRAGMA wal_checkpoint(TRUNCATE)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if busy != 0 {
                return Err(Error::Busy);
            }
            Ok(())
        })();
        match (result, db.close()) {
            (Ok(()), Ok(())) => Ok(()),
            (Ok(()), Err((_, close))) => Err(Error::Sqlite(close)),
            (Err(cause), Ok(())) => Err(cause),
            (Err(cause), Err((_, close))) => Err(Error::Close {
                cause: Box::new(cause),
                close,
            }),
        }
    }

    /// Open an existing private absolute WAL path without following a final
    /// symlink, verify `journal_mode = wal` and full signed v2 history against
    /// caller-pinned `(authority, project)`. Preserves initialization and close
    /// errors. Never creates or migrates a database.
    pub fn open(
        ctx: &Context,
        path: &Path,
        authority: current::Authority,
        project: [u8; 32],
    ) -> Result<Self, Error> {
        existing::Existing::open(ctx, path, JournalCore::new(authority, project)).map(Self)
    }

    /// Atomically replace one active record with a signed two-frame batch at
    /// `base`, requiring the revocation target body to match `expected` bytes
    /// exactly. Refuses stale heads, absent/revoked/mismatched records and
    /// closed handles before insertion. Caller owns parent/freshness checks.
    pub fn replace_active(
        &self,
        ctx: &Context,
        base: &current::Head,
        pair: [&[u8]; 2],
        expected: &[u8],
    ) -> Result<current::Head, Error> {
        self.0.replace_active(ctx, base, pair, expected)
    }

    /// Observe and confirm the exact terminal signed batch on this retained
    /// connection without appending or retrying.
    pub fn confirm(
        &self,
        ctx: &Context,
        base: &current::Head,
        frames: &[&[u8]],
    ) -> Result<current::Head, Error> {
        self.0.confirm(ctx, base, frames)
    }

    /// Explicitly close the retained SQLite connection. On close failure the
    /// handle remains non-callable and retained for another explicit close.
    pub fn close(&mut self) -> Result<(), Error> {
        self.0.close()
    }
}
