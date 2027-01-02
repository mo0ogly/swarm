//! Native signed enrollment journal. Records are opaque data, not business rights.
//! Pins and the independent Head must come from trusted bootstrap, never this file.
//! SQLite serialization is local; signed replies can be stale before final use.
#![forbid(unsafe_code)]
mod bound;
mod reply;
mod current_store;
pub use current_store::{confirmation::confirm_current_pair, CurrentJournal};
#[cfg(feature = "journal-test-fixtures")]
pub use current_store::JournalFixture;
/// B1 pure memory codec (proposal `enrollment-current-wire`): in-memory
/// sign/verify of the v2 enrollment change frame only. No storage, adapter,
/// runtime or admission is wired by this declaration; B2 storage/close and
/// B3 stay owned by the root.
pub mod current;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
pub use bound::{BatchPreview, BoundJournal};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier as _, VerifyingKey};
pub use reply::{decode_active_reply, ActiveReply, ACTIVE_REPLY_SCHEMA};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
};
use swarm_enrollment_proof::{sign_response, sign_response_hybrid, Request, PROTOCOL_HYBRID};
use swarm_identity_contract::digest;
use swarm_wire_json as wire;
const PROTOCOL: &str = "swarm-enrollment-change-v1";
/// Public diagnostic wrapper retaining primary and independent cleanup causes.
/// Display/Debug expose fixed classes; typed sources and explicit cleanup fields
/// can contain private data and are for authorized inspection only. No error
/// alone establishes whether an earlier external effect was published.
pub enum Error {
    Context,
    /// Journal objects must be main tables with no write-intercepting triggers.
    /// The fixed diagnostic never includes schema text or private values.
    Schema,
    /// TEMP tables/views must not mask either journal table on this connection.
    Namespace,
    Head,
    Change,
    /// Typed refusal from the separate v2 codec; public formatting stays fixed.
    CurrentWire(current::Error),
    History(Box<Error>),
    Exists,
    Missing,
    Revoked,
    Reply,
    ReplyVersion,
    Canceled,
    /// Cancellation observed together with an already-recorded primary error.
    /// The entire original cause is retained through source() and the
    /// structured fields; the carrier adds no policy, retry, timeout or
    /// context reset, and a plain Canceled or already-carried cause is never
    /// wrapped again.
    CanceledWithCause(Box<Error>),
    Closed,
    Busy,
    State,
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Proof(swarm_enrollment_proof::Error),
    Close {
        cause: Box<Error>,
        close: rusqlite::Error,
    },
    Rollback {
        cause: Box<Error>,
        rollback: rusqlite::Error,
    },
}
impl Error {
    /// Stable diagnostic category; typed storage/cleanup causes remain available.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Schema => "journal-schema",
            Self::Namespace => "journal-namespace",
            Self::Head => "head",
            Self::Change | Self::History(_) => "change",
            Self::CurrentWire(cause) => cause.code(),
            Self::Exists => "exists",
            Self::Missing => "missing",
            Self::Revoked => "revoked",
            Self::Reply => "reply",
            Self::ReplyVersion => "reply-version",
            Self::Canceled | Self::CanceledWithCause(_) => "canceled",
            Self::Closed => "closed",
            Self::Busy => "busy",
            Self::State => "state",
            Self::Sqlite(_) => "sqlite",
            Self::Io(_) => "io",
            Self::Proof(e) => e.code(),
            Self::Rollback { .. } => "rollback",
            Self::Close { .. } => "close",
        }
    }
    /// True only for immediate ownership/SQLite contention, never a cleanup failure.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
            || matches!(self,Self::Sqlite(rusqlite::Error::SqliteFailure(e,_)) if matches!(e.code,rusqlite::ErrorCode::DatabaseBusy|rusqlite::ErrorCode::DatabaseLocked))
    }
}
impl fmt::Display for Error {
    /// Render fixed public classes only, preserving private typed causes in source/fields.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Schema => write!(f, "enrollment state: journal schema refused; inspect without modifying the journal"),
            Self::Namespace => write!(f, "enrollment state: temporary journal namespace refused; use an independently opened connection"),
            Self::Sqlite(_) => write!(f, "enrollment state: sqlite; typed cause retained"),
            Self::Io(_) => write!(f, "enrollment state: io; typed cause retained"),
            Self::Proof(e) => write!(f, "enrollment state: proof: {}", e.code()),
            Self::History(cause) => {
                write!(f, "enrollment state: invalid history: {}", cause.code())
            }
            Self::Rollback { cause, .. } => write!(
                f,
                "enrollment state: rollback: primary {} retained",
                cause.code()
            ),
            Self::Close { cause, .. } => write!(
                f,
                "enrollment state: close: primary {} retained",
                cause.code()
            ),
            Self::CanceledWithCause(cause) => write!(
                f,
                "enrollment state: canceled: original {} retained",
                cause.code()
            ),
            e => write!(f, "enrollment state: {}", e.code()),
        }
    }
}
impl fmt::Debug for Error {
    /// Fixed wrapper diagnostics only: no cause text, SQL, path, pin or data
    /// is reflected, including nested cancellation and cleanup. Typed causes
    /// stay reachable through source() and the explicit Rollback/Close
    /// fields; the wrapper promises no recursively safe formatting of
    /// arbitrary third-party sources.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Error({})", self.code())
    }
}
/// source() visits the primary cause only; the secondary cleanup causes of
/// Rollback/Close stay in their explicit fields. Typed causes may keep
/// private text for authorized diagnostics.
impl std::error::Error for Error {
    /// Borrow the entire primary cause; inspect Rollback/Close fields separately for cleanup.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CurrentWire(cause) => Some(cause),
            Self::Sqlite(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Proof(e) => Some(e),
            Self::Rollback { cause, .. } | Self::Close { cause, .. } | Self::History(cause) => {
                Some(cause.as_ref())
            }
            Self::CanceledWithCause(cause) => Some(cause.as_ref()),
            _ => None,
        }
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}
/// Explicit cancellation, with no deadline, polling thread or retry policy.
#[derive(Clone, Default)]
pub struct Context(Arc<AtomicBool>);
impl Context {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst)
    }
    fn check(&self) -> Result<(), Error> {
        if self.0.load(Ordering::SeqCst) {
            Err(Error::Canceled)
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub sequence: i64,
    pub digest: String,
}
impl Head {
    pub fn valid(&self) -> bool {
        self.sequence == 0 && self.digest.is_empty()
            || self.sequence > 0 && digest(self.digest.as_bytes())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Record {
    pub id: String,
    #[serde(serialize_with = "reply::serialize_body")]
    pub body: Vec<u8>,
    pub enrolled_sequence: i64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    protocol: String,
    authority_key_id: String,
    project_digest: String,
    sequence: i64,
    previous: String,
    operation: String,
    id: String,
    body: String,
    signature: String,
}
struct Loaded {
    head: Head,
    records: HashMap<String, Entry>,
}
struct Entry {
    record: Record,
    revoked: bool,
}
fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
fn hex(raw: &[u8]) -> String {
    raw.iter().map(|b| format!("{b:02x}")).collect()
}
/// Preserve exact SQLite TEXT/BLOB event bytes as Go Scan([]byte) does. Storage
/// class supplies no authority: signatures/canonical history are checked by load.
/// Numeric/null/special representations refuse instead of becoming empty events.
fn event_bytes(value: rusqlite::types::ValueRef<'_>) -> Result<Vec<u8>, Error> {
    match value {
        rusqlite::types::ValueRef::Text(raw) | rusqlite::types::ValueRef::Blob(raw) => {
            Ok(raw.to_vec())
        }
        _ => Err(Error::Change),
    }
}
fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(char::is_control)
}
fn decode_body(s: &str) -> Result<Vec<u8>, Error> {
    let raw = URL_SAFE_NO_PAD.decode(s).map_err(|_| Error::Change)?;
    if URL_SAFE_NO_PAD.encode(&raw) != s {
        return Err(Error::Change);
    }
    Ok(raw)
}
impl Change {
    fn valid(&self) -> bool {
        self.protocol == PROTOCOL
            && digest(self.authority_key_id.as_bytes())
            && digest(self.project_digest.as_bytes())
            && self.sequence > 0
            && Head {
                sequence: self.sequence - 1,
                digest: self.previous.clone(),
            }
            .valid()
            && valid_id(&self.id)
            && decode_body(&self.body).is_ok()
            && (self.operation == "enroll" || self.operation == "revoke" && self.body.is_empty())
    }
    fn signed_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut output = format!("{PROTOCOL}\0change\0").into_bytes();
        let mut copy = self.clone();
        copy.signature.clear();
        output.extend(wire::encode(&copy).map_err(|_| Error::Change)?);
        Ok(output)
    }
}
/// Build the canonical unsigned change. No journal read or authorization.
fn proposal(
    public: &[u8],
    project: [u8; 32],
    base: &Head,
    operation: &str,
    id: &str,
    body: &[u8],
) -> Result<Change, Error> {
    if !base.valid() || base.sequence == i64::MAX {
        return Err(Error::Change);
    }
    let c = Change {
        protocol: PROTOCOL.into(),
        authority_key_id: hash(public),
        project_digest: hex(&project),
        sequence: base.sequence + 1,
        previous: base.digest.clone(),
        operation: operation.into(),
        id: id.into(),
        body: URL_SAFE_NO_PAD.encode(body),
        signature: String::new(),
    };
    if !c.valid() {
        return Err(Error::Change);
    }
    Ok(c)
}
/// Sign a proposal only; no storage acceptance or private-key provisioning.
pub fn sign_change(
    key: &SigningKey,
    project: [u8; 32],
    base: &Head,
    operation: &str,
    id: &str,
    body: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut c = proposal(
        &key.verifying_key().to_bytes(),
        project,
        base,
        operation,
        id,
        body,
    )?;
    c.signature = URL_SAFE_NO_PAD.encode(key.sign(&c.signed_bytes()?).to_bytes());
    wire::encode(&c).map_err(|_| Error::Change)
}
const PAIR_DOMAIN: &[u8] = b"swarm-c07-parent-ed25519-ml-dsa-65-v1\0";
/// Sign a C07 parent or business proposal only. The journal checks the pin,
/// sequence and project separately before applying it.
pub fn sign_change_paired(
    key: &swarm_hybrid_signature::SigningKey,
    project: [u8; 32],
    base: &Head,
    operation: &str,
    id: &str,
    body: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut c = proposal(
        &key.verifying_key().to_bytes(),
        project,
        base,
        operation,
        id,
        body,
    )?;
    c.signature = URL_SAFE_NO_PAD.encode(
        key.sign(PAIR_DOMAIN, &c.signed_bytes()?)
            .map_err(|_| Error::Change)?
            .to_bytes(),
    );
    wire::encode(&c).map_err(|_| Error::Change)
}
/// Connections are operation-local; no process mutex serializes SQLite writers.
/// close waits for active operations and rejects new ones, as a closed Go DB does.
pub struct Journal {
    path: PathBuf,
    key: Vec<u8>,
    key_id: String,
    project: String,
    closed: RwLock<bool>,
}
impl Journal {
    pub fn open(
        ctx: &Context,
        path: impl AsRef<Path>,
        key: &[u8],
        project: [u8; 32],
    ) -> Result<Self, Error> {
        if key.len() != 32 {
            return Err(Error::Context);
        }
        Self::open_inner(ctx, path, key, project)
    }
    /// Require a full Ed25519 + ML-DSA-65 key before any journal IO. No negotiation.
    pub fn open_paired(
        ctx: &Context,
        path: impl AsRef<Path>,
        key: &[u8],
        project: [u8; 32],
    ) -> Result<Self, Error> {
        swarm_hybrid_signature::VerifyingKey::from_bytes(key).map_err(|_| Error::Context)?;
        Self::open_inner(ctx, path, key, project)
    }
    fn open_inner(
        ctx: &Context,
        path: impl AsRef<Path>,
        key: &[u8],
        project: [u8; 32],
    ) -> Result<Self, Error> {
        if path.as_ref().as_os_str().is_empty() {
            return Err(Error::Context);
        }
        ctx.check()?;
        let path = if path.as_ref().is_absolute() {
            path.as_ref().to_path_buf()
        } else {
            std::env::current_dir().map_err(Error::Io)?.join(path)
        };
        let j = Self {
            path,
            key: key.to_vec(),
            key_id: hash(key),
            project: hex(&project),
            closed: RwLock::new(false),
        };
        let c = j.connect(ctx)?;
        let mode: String = c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(Error::Context);
        }
        j.transaction(ctx,&c,|c|{
   check_journal_namespace(c)?;
   c.execute_batch("CREATE TABLE IF NOT EXISTS main.enrollment_meta (singleton INTEGER PRIMARY KEY CHECK(singleton=1), schema_version INTEGER NOT NULL, authority_key_id TEXT NOT NULL, project_digest TEXT NOT NULL, sequence INTEGER NOT NULL CHECK(sequence>=0), digest TEXT NOT NULL); CREATE TABLE IF NOT EXISTS main.enrollment_events (sequence INTEGER PRIMARY KEY CHECK(sequence>0), body BLOB NOT NULL)")?;
   c.execute("INSERT INTO main.enrollment_meta(singleton,schema_version,authority_key_id,project_digest,sequence,digest) VALUES(1,1,?,?,0,'') ON CONFLICT(singleton) DO NOTHING",params![j.key_id,j.project])?;j.load(ctx,c)?;Ok(())
  })?;
        Ok(j)
    }
    pub fn close(&self) -> Result<(), Error> {
        *self.closed.write().map_err(|_| Error::State)? = true;
        Ok(())
    }
    fn connect(&self, ctx: &Context) -> Result<Connection, Error> {
        ctx.check()?;
        let c = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::configure(ctx, &c)?;
        Ok(c)
    }
    /// Install this call's cancellation hook and durable SQLite settings. There
    /// is no waiting/retry policy; callers must explicitly resume after Busy.
    /// Precondition: the connection must be owned; hook registration fails
    /// with SQLite misuse on a borrowed handle, and the inspected journal
    /// callers construct owned connections. Inputs are explicit cancellation
    /// context and connection; returns success or the original SQLite/canceled
    /// failure. Effects: installs busy/progress handling and synchronous mode,
    /// without schema creation. No deadline or automatic retry.
    fn configure(ctx: &Context, c: &Connection) -> Result<(), Error> {
        ctx.check()?;
        // Remove rusqlite's 5000 ms default. Go's journal has no busy handler/retry.
        c.busy_handler(None)?;
        let token = ctx.clone();
        c.progress_handler(1, Some(move || token.check().is_err()))?;
        c.execute_batch("PRAGMA synchronous=FULL")?;
        ctx.check()?;
        Ok(())
    }
    /// Run one SQLite write reservation with the callback. If the callback or
    /// the commit check fails while cancellation is also observed, the entire
    /// original primary error is kept inside the explicit cancellation carrier
    /// (stable code "canceled", source() = the whole original error); a plain
    /// Canceled or an already-carried cause stays unwrapped. Rollback failures
    /// keep the existing structured Rollback fields and outer code. Owned
    /// connections only; no success, CAS, commit, retry, timeout or wire
    /// change. Inputs: an owned connection, cancellation context and one local
    /// callback; output: the callback result after COMMIT or a refusal retaining
    /// the primary/rollback causes. Effects: BEGIN IMMEDIATE/COMMIT or ROLLBACK;
    /// an external callback effect cannot be undone by this transaction. Hook
    /// removal uses rusqlite's ownership check; borrowed handles are outside
    /// this helper's precondition. Rollback failure can leave a transaction open.
    fn transaction<T>(
        &self,
        ctx: &Context,
        c: &Connection,
        f: impl FnOnce(&Connection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        transaction(ctx, c, f)
    }

    fn decode(&self, raw: &[u8]) -> Result<Change, Error> {
        let c: Change = wire::decode(raw).map_err(|_| Error::Change)?;
        if wire::encode(&c).map_err(|_| Error::Change)? != raw || !c.valid() {
            return Err(Error::Change);
        }
        if c.authority_key_id != self.key_id || c.project_digest != self.project {
            return Err(Error::Context);
        }
        let sig = decode_body(&c.signature)?;
        if self.key.len() == swarm_hybrid_signature::PUBLIC_KEY_BYTES {
            use swarm_hybrid_signature as pq;
            let signature = pq::Signature::from_bytes(&sig).map_err(|_| Error::Change)?;
            let key = pq::VerifyingKey::from_bytes(&self.key).map_err(|_| Error::Change)?;
            key.verify(PAIR_DOMAIN, &c.signed_bytes()?, &signature)
                .map_err(|_| Error::Change)?;
            return Ok(c);
        }
        let sig = Signature::from_slice(&sig).map_err(|_| Error::Change)?;
        let key =
            VerifyingKey::from_bytes(self.key.as_slice().try_into().map_err(|_| Error::Context)?)
                .map_err(|_| Error::Change)?;
        key.verify(&c.signed_bytes()?, &sig)
            .map_err(|_| Error::Change)?;
        Ok(c)
    }
    fn load(&self, ctx: &Context, c: &Connection) -> Result<Loaded, Error> {
        check_journal_schema(c)?;
        let count: i64 = c.query_row("SELECT count(*) FROM main.enrollment_meta", [], |row| row.get(0))?;
        if count != 1 { return Err(Error::Schema); }
        let(version,key,project,sequence,digest):(i64,String,String,i64,String)=c.query_row("SELECT schema_version,authority_key_id,project_digest,sequence,digest FROM main.enrollment_meta WHERE singleton=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        if version != 1 || key != self.key_id || project != self.project {
            return Err(Error::Context);
        }
        let declared = Head { sequence, digest };
        let mut query =
            c.prepare("SELECT sequence,body FROM main.enrollment_events ORDER BY sequence")?;
        let mut rows = query.query([])?;
        let mut head = Head::default();
        let mut records = HashMap::new();
        while let Some(row) = rows.next()? {
            ctx.check()?;
            let sequence: i64 = row.get(0)?;
            // Go Scan([]byte) accepts both SQLite TEXT and BLOB. Authenticate
            // the unchanged bytes rather than granting meaning to a storage class.
            let raw = event_bytes(row.get_ref(1)?)?;
            let change = self.decode(&raw)?;
            if head.sequence == i64::MAX
                || sequence != head.sequence + 1
                || change.sequence != sequence
                || change.previous != head.digest
            {
                return Err(Error::Change);
            }
            advance(&mut records, &change).map_err(|cause| Error::History(Box::new(cause)))?;
            head = Head {
                sequence,
                digest: hash(&raw),
            };
        }
        if head != declared {
            return Err(Error::Head);
        }
        Ok(Loaded { head, records })
    }
    /// Apply one signed event with the original exact-last-event replay contract.
    /// Validates pins/chain before storage, then uses one SQLite transaction. An
    /// error after SQLite publication does not prove no change; preserve/replay
    /// the exact signed bytes. No head is learned automatically from storage.
    pub fn apply(&self, ctx: &Context, base: &Head, raw: &[u8]) -> Result<Head, Error> {
        // Preserve single-event refusal precedence: base, signed frame/chain,
        // closed state, then cancellation/storage. Batch cancellation is separate.
        if !base.valid() || base.sequence == i64::MAX {
            return Err(Error::Head);
        }
        let change = self.decode(raw)?;
        if change.sequence != base.sequence + 1 || change.previous != base.digest {
            return Err(Error::Head);
        }
        let closed = self.closed.read().map_err(|_| Error::State)?;
        if *closed {
            return Err(Error::Closed);
        }
        let c = self.connect(ctx)?;
        let next = Head {
            sequence: change.sequence,
            digest: hash(raw),
        };
        self.apply_prepared(ctx, &c, base, &[raw], &[change], &next)
    }
    /// Validate every signed change and its complete chain before installing a
    /// connection callback or touching storage. Empty batches refuse; no implicit
    /// count/size/attempt limit is added. Cancellation is checked between changes.
    fn prepare_batch(
        &self,
        ctx: &Context,
        base: &Head,
        raws: &[&[u8]],
    ) -> Result<(Vec<Change>, Head), Error> {
        ctx.check()?;
        if !base.valid() || base.sequence == i64::MAX {
            return Err(Error::Head);
        }
        if raws.is_empty() {
            return Err(Error::Change);
        }
        let mut head = base.clone();
        let mut changes = Vec::new();
        for raw in raws {
            ctx.check()?;
            let change = self.decode(raw)?;
            if head.sequence == i64::MAX
                || change.sequence != head.sequence + 1
                || change.previous != head.digest
            {
                return Err(Error::Head);
            }
            head = Head {
                sequence: change.sequence,
                digest: hash(raw),
            };
            changes.push(change);
        }
        Ok((changes, head))
    }
    /// Commit a previously validated full batch on the actual owned connection.
    /// CAS compares the independently expected base, or accepts only exact full
    /// batch replay at its terminal head. All intermediate events and the final
    /// metadata update share one transaction; a later refusal rolls back earlier
    /// writes. Does not invoke external business effects or invent authority.
    fn apply_prepared(
        &self,
        ctx: &Context,
        c: &Connection,
        base: &Head,
        raws: &[&[u8]],
        changes: &[Change],
        next: &Head,
    ) -> Result<Head, Error> {
        self.transaction(ctx, c, |c| {
            let Loaded {
                head, mut records, ..
            } = self.load(ctx, c)?;
            if &head == next {
                for (change, raw) in changes.iter().zip(raws) {
                    let stored = c.query_row(
                        "SELECT body FROM main.enrollment_events WHERE sequence=?",
                        [change.sequence],
                        |r| Ok(event_bytes(r.get_ref(0)?)),
                    )??;
                    if stored != *raw {
                        return Err(Error::Change);
                    }
                }
                return Ok(head);
            }
            if &head != base {
                return Err(Error::Head);
            }
            for (change, raw) in changes.iter().zip(raws) {
                ctx.check()?;
                advance(&mut records, change)?;
                let inserted = c.execute(
                    "INSERT INTO main.enrollment_events(sequence,body) VALUES(?,?)",
                    params![change.sequence, *raw],
                )?;
                if inserted != 1 { return Err(Error::Change); }
            }
            let updated = c.execute(
                "UPDATE main.enrollment_meta SET sequence=?,digest=? WHERE singleton=1 AND sequence=? AND digest=?",
                params![next.sequence, next.digest, base.sequence, base.digest],
            )?;
            if updated != 1 { return Err(Error::Head); }
            // Reauthenticate the actual final MAIN state, still reserved, rather
            // than treating SQLite changed-row counts as proof of persistence.
            if self.load(ctx, c)?.head != *next { return Err(Error::Head); }
            for (change, raw) in changes.iter().zip(raws) {
                ctx.check()?;
                let stored = c.query_row(
                    "SELECT body FROM main.enrollment_events WHERE sequence=?",
                    [change.sequence], |row| Ok(event_bytes(row.get_ref(0)?)),
                )??;
                if stored != *raw { return Err(Error::Change); }
            }
            Ok(next.clone())
        })
    }
    /// Read the verified current head and the sorted ids of active (enrolled,
    /// not revoked) records, from one signed load under the journal's write
    /// reservation. Read-only: nothing is appended. Errors: closed journal,
    /// cancellation, Busy (no retry) and any load/signature failure. The head
    /// is the caller's CAS base for the next `apply`; it is not a rollback
    /// witness by itself (callers must compare it with an independent one).
    pub fn snapshot(&self, ctx: &Context) -> Result<(Head, Vec<String>), Error> {
        let closed = self.closed.read().map_err(|_| Error::State)?;
        if *closed {
            return Err(Error::Closed);
        }
        let c = self.connect(ctx)?;
        self.transaction(ctx, &c, |c| {
            let Loaded { head, records } = self.load(ctx, c)?;
            let mut active: Vec<String> = records
                .into_iter()
                .filter(|(_, e)| !e.revoked)
                .map(|(id, _)| id)
                .collect();
            active.sort();
            Ok((head, active))
        })
    }
    /// Keep callbacks local and reversible. No reentry, close or waiting on writers.
    /// Commit can fail after callback execution; this is not an external-action permit.
    pub fn with_active<T>(
        &self,
        ctx: &Context,
        expected: &Head,
        id: &str,
        f: impl FnOnce(Record) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if !expected.valid() {
            return Err(Error::Head);
        }
        let closed = self.closed.read().map_err(|_| Error::State)?;
        if *closed {
            return Err(Error::Closed);
        }
        let c = self.connect(ctx)?;
        self.active_on(ctx, &c, expected, id, f)
    }
    /// Check signed current state while retaining a write reservation through
    /// the callback and COMMIT. Callback effects cannot be undone by rollback.
    fn active_on<T>(
        &self,
        ctx: &Context,
        c: &Connection,
        expected: &Head,
        id: &str,
        f: impl FnOnce(Record) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.transaction(ctx, c, |c| {
            let Loaded {
                head, mut records, ..
            } = self.load(ctx, c)?;
            if &head != expected {
                return Err(Error::Head);
            }
            let current = records.remove(id).ok_or(Error::Missing)?;
            if current.revoked {
                return Err(Error::Revoked);
            }
            ctx.check()?;
            f(current.record)
        })
    }
    pub fn sign_active(
        &self,
        ctx: &Context,
        expected: &Head,
        id: &str,
        request: Request,
        key: &SigningKey,
    ) -> Result<Vec<u8>, Error> {
        if key.verifying_key().to_bytes().as_slice() != self.key.as_slice()
            || request.project_digest != self.project
        {
            return Err(Error::Context);
        }
        self.with_active(ctx, expected, id, |record| {
            let payload = wire::encode(&ActiveReply {
                schema_version: ACTIVE_REPLY_SCHEMA,
                head: expected.clone(),
                record,
            })
            .map_err(|_| Error::Reply)?;
            sign_response(&request, &payload, key).map_err(Error::Proof)
        })
    }

    /// Sign an active journal record response with mandatory Ed25519 + ML-DSA-65
    /// (`swarm-enrollment-statement-v2`) for a paired journal opened with
    /// [`Journal::open_paired`].
    ///
    /// Preconditions: this journal must be pinned to a full hybrid public key
    /// (`PUBLIC_KEY_BYTES`), `key.verifying_key().to_bytes()` must match that
    /// pinned key, `request.project_digest` must match this journal's project,
    /// and `request.protocol` must equal `swarm-enrollment-statement-v2`.
    /// Errors: [`Error::Context`] for classical journals, key mismatch, or
    /// project mismatch; [`Error::Proof`] for malformed/non-v2 challenge
    /// requests; [`Error::Head`], [`Error::Missing`], [`Error::Revoked`],
    /// [`Error::Reply`], or storage errors from [`Journal::with_active`].
    /// Effects: takes a `BEGIN IMMEDIATE` SQLite reservation via `with_active`
    /// without mutating rows; can return [`Error::Busy`] against concurrent writers.
    /// Limits: proves active state at `expected` head only; does not establish
    /// freshness after subsequent revocations or runtime authorization.
    pub fn sign_active_paired(
        &self,
        ctx: &Context,
        expected: &Head,
        id: &str,
        request: Request,
        key: &swarm_hybrid_signature::SigningKey,
    ) -> Result<Vec<u8>, Error> {
        if self.key.len() != swarm_hybrid_signature::PUBLIC_KEY_BYTES
            || key.verifying_key().to_bytes().as_slice() != self.key.as_slice()
            || request.project_digest != self.project
        {
            return Err(Error::Context);
        }
        if request.protocol != PROTOCOL_HYBRID {
            return Err(Error::Proof(swarm_enrollment_proof::Error::Challenge));
        }
        self.with_active(ctx, expected, id, |record| {
            let payload = wire::encode(&ActiveReply {
                schema_version: ACTIVE_REPLY_SCHEMA,
                head: expected.clone(),
                record,
            })
            .map_err(|_| Error::Reply)?;
            sign_response_hybrid(&request, &payload, key).map_err(Error::Proof)
        })
    }
}


/// Check the journal namespace before either initialization or existing reads.
/// Requires the caller's SQLite reservation. MAIN views at journal names and
/// MAIN/TEMP triggers on either journal table refuse as Schema; TEMP table/view
/// homonyms refuse as Namespace, case-insensitively as SQLite resolves names.
/// Unrelated triggers, including journal-named triggers on other tables, and
/// unrelated TEMP objects remain allowed. Queries are fixed and data-free; typed
/// SQLite failures propagate. No schema repair, deletion or privilege is inferred.
fn check_journal_namespace(connection: &Connection) -> Result<(), Error> {
    let shadows: i64 = connection.query_row(
        "SELECT count(*) FROM temp.sqlite_master WHERE type IN ('table','view') AND name COLLATE NOCASE IN ('enrollment_meta','enrollment_events')",
        [], |row| row.get(0),
    )?;
    if shadows != 0 { return Err(Error::Namespace); }
    let invalid_main: i64 = connection.query_row(
        "SELECT count(*) FROM main.sqlite_master WHERE type='view' AND name COLLATE NOCASE IN ('enrollment_meta','enrollment_events')",
        [], |row| row.get(0),
    )?;
    let interceptors: i64 = connection.query_row(
        "SELECT (SELECT count(*) FROM main.sqlite_master WHERE type='trigger' AND tbl_name COLLATE NOCASE IN ('enrollment_meta','enrollment_events')) + (SELECT count(*) FROM temp.sqlite_master WHERE type='trigger' AND tbl_name COLLATE NOCASE IN ('enrollment_meta','enrollment_events'))",
        [], |row| row.get(0),
    )?;
    if invalid_main != 0 || interceptors != 0 { return Err(Error::Schema); }
    Ok(())
}

/// Require both journal objects to be MAIN tables, after namespace checks.
/// Column values and exact authenticated history are checked by the respective
/// v1/v2 loaders; no equivalence of arbitrary SQLite schema text is claimed.
/// Foreign keys from or to journal tables refuse independently of their current
/// enforcement setting: their actions could mutate data outside this history.
/// Unrelated foreign keys remain allowed. MAIN is explicit in the read-only
/// pragma function, so TEMP cannot redirect schema inspection. Unsupported SQL
/// or malformed schema preserves the typed SQLite error, never an empty success.
/// Missing/view/intercepted objects refuse without repairs or empty fallbacks.
fn check_journal_schema(connection: &Connection) -> Result<(), Error> {
    check_journal_namespace(connection)?;
    let tables: i64 = connection.query_row(
        "SELECT count(*) FROM main.sqlite_master WHERE type='table' AND name COLLATE NOCASE IN ('enrollment_meta','enrollment_events')",
        [], |row| row.get(0),
    )?;
    if tables != 2 { return Err(Error::Schema); }
    let related_foreign_keys: i64 = connection.query_row(
        "SELECT count(*) FROM main.sqlite_master AS owner JOIN pragma_foreign_key_list(owner.name, 'main') AS relation WHERE owner.type='table' AND (owner.name COLLATE NOCASE IN ('enrollment_meta','enrollment_events') OR relation.\"table\" COLLATE NOCASE IN ('enrollment_meta','enrollment_events'))",
        [], |row| row.get(0),
    )?;
    if related_foreign_keys != 0 { return Err(Error::Schema); }
    Ok(())
}

/// Shared owned-connection SQLite reservation for legacy and current journals.
/// Inputs are an explicit cancellation context, an owned connection borrowed for
/// this call, and a local callback. Returns its value only after COMMIT; preserves
/// the complete primary error, cancellation carrier and secondary rollback cause.
/// Effects are BEGIN IMMEDIATE/COMMIT or rollback, with no retry, deadline or
/// context reset. Configure the owned connection before use. Callback external
/// effects cannot be undone. This extraction retains the existing implementation;
/// it supplies no file publication, object binding or business authority.
fn transaction<T>(
    ctx: &Context,
    c: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    scoped_transaction(ctx, c, TransactionStart::Reserve, f)
}

enum TransactionStart {
    Reserve,
    ReadSnapshot,
}

/// Share cancellation and rollback handling for a single owned connection.
/// Writers always reserve immediately. Only the read-only confirmation path
/// requests a deferred snapshot. Neither path retries a failed transaction.
fn scoped_transaction<T>(
    ctx: &Context,
    c: &Connection,
    start: TransactionStart,
    f: impl FnOnce(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    ctx.check()?;
    let result = (|| {
        c.execute_batch(match start {
            TransactionStart::Reserve => "BEGIN IMMEDIATE",
            TransactionStart::ReadSnapshot => "BEGIN DEFERRED",
        })?;
        let out = f(c)?;
        ctx.check()?;
        c.execute_batch("COMMIT")?;
        Ok(out)
    })();
    // A canceled progress hook must not prevent cleanup; no errors are swallowed.
    c.progress_handler(0, None::<fn() -> bool>)?;
    match result {
        Ok(value) => Ok(value),
        Err(e) => {
            // Explicit cancellation carrier: when cancellation is also
            // observed, the entire original primary error is retained
            // instead of being discarded. A plain Canceled, or a cause
            // that already carries cancellation, is never wrapped again.
            // No context reset, retry, timeout or policy change; the
            // success/CAS/commit paths are untouched.
            let cause = if ctx.check().is_err() {
                match e {
                    Error::Canceled => Error::Canceled,
                    already @ Error::CanceledWithCause(_) => already,
                    original => Error::CanceledWithCause(Box::new(original)),
                }
            } else {
                e
            };
            if !c.is_autocommit() {
                if let Err(rollback) = c.execute_batch("ROLLBACK") {
                    return Err(Error::Rollback {
                        cause: Box::new(cause),
                        rollback,
                    });
                }
            }
            Err(cause)
        }
    }
}

fn advance(records: &mut HashMap<String, Entry>, c: &Change) -> Result<(), Error> {
    if c.operation == "enroll" {
        if records.contains_key(&c.id) {
            return Err(Error::Exists);
        }
        records.insert(
            c.id.clone(),
            Entry {
                record: Record {
                    id: c.id.clone(),
                    body: decode_body(&c.body)?,
                    enrolled_sequence: c.sequence,
                },
                revoked: false,
            },
        );
        return Ok(());
    }
    let current = records.get_mut(&c.id).ok_or(Error::Missing)?;
    if current.revoked {
        return Err(Error::Revoked);
    }
    current.revoked = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Use the explicit existing protected fixture area, refusing invalid selection;
    /// otherwise preserve the private operator fallback (0700 chain), replicating
    /// `swarm_engine::fallback_area()` inline: this crate has no swarm-engine
    /// dependency and these fixtures contract private ancestors.
    fn area() -> std::path::PathBuf {
        if let Some(raw) = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA") {
            let root = std::path::PathBuf::from(raw);
            assert!(
                root.is_absolute() && root.is_dir(),
                "explicit protected fixture root required"
            );
            return root;
        }
        use std::os::unix::fs::DirBuilderExt;
        let home = std::env::var_os("HOME")
            .unwrap_or_else(|| panic!("HOME required for the operator fallback fixture area"));
        let area = std::path::Path::new(&home).join(".local/state/swarm-fixtures");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&area)
            .unwrap_or_else(|e| {
                panic!(
                    "fallback fixture area {} cannot be created: {e}",
                    area.display()
                )
            });
        area
    }

    use super::*;
    #[test]
    fn paired_parent_requires_both_signatures_on_one_change() {
        use swarm_hybrid_signature::{SigningKey as Pair, ED25519_SIGNATURE_BYTES as CUT};
        let dir = tempfile::tempdir_in(area()).unwrap();
        let ctx = Context::new();
        let path = dir.path().join("paired.sqlite");
        let key = Pair::from_seeds(&[3; 32], &[4; 32]);
        let public = key.verifying_key().to_bytes();
        let project = [5; 32];
        let base = Head::default();
        let journal = Journal::open_paired(&ctx, &path, &public, project).unwrap();
        let first = sign_change_paired(&key, project, &base, "enroll", "parent", b"grant").unwrap();
        let live = journal.apply(&ctx, &base, &first).unwrap();
        let revoke = sign_change_paired(&key, project, &live, "revoke", "parent", b"").unwrap();
        let mut change: Change = wire::decode(&revoke).unwrap();
        let sig = decode_body(&change.signature).unwrap();
        let control: Change = wire::decode(&first).unwrap();
        let other = decode_body(&control.signature).unwrap();
        let bound = BoundJournal::open_paired(&ctx, &path, &public, project).unwrap();
        assert!(BoundJournal::open_paired(&ctx, &path, &public[..32], project).is_err());
        assert!(BoundJournal::open_paired(&ctx, &path, &public[32..], project).is_err());
        for invalid in [
            sig[..CUT].to_vec(),
            sig[CUT..].to_vec(),
            [&sig[..CUT], &other[CUT..]].concat(),
            [&other[..CUT], &sig[CUT..]].concat(),
        ] {
            change.signature = URL_SAFE_NO_PAD.encode(invalid);
            let bad = wire::encode(&change).unwrap();
            assert!(matches!(
                journal.apply(&ctx, &live, &bad),
                Err(Error::Change)
            ));
            assert_eq!(journal.snapshot(&ctx).unwrap().0, live);
        }
        bound
            .with_active(&ctx, &live, "parent", |_| Ok(()))
            .unwrap();
        let next = journal.apply(&ctx, &live, &revoke).unwrap();
        assert!(matches!(
            bound.with_active(&ctx, &next, "parent", |_| -> Result<(), Error> {
                panic!("revoked parent reached callback")
            }),
            Err(Error::Revoked)
        ));
        assert_eq!(journal.snapshot(&ctx).unwrap().0, next);
        bound.close().unwrap();
        journal.close().unwrap();
    }
    #[test]
    fn every_connection_has_full_sync_no_busy_timeout_and_sql_cancellation_recovers() {
        let dir = tempfile::tempdir_in(area()).unwrap();
        let key = SigningKey::from_bytes(&[7; 32]);
        let ctx = Context::new();
        let j = Journal::open(
            &ctx,
            dir.path().join("journal.sqlite"),
            &key.verifying_key().to_bytes(),
            [11; 32],
        )
        .unwrap();
        for _ in 0..2 {
            let c = j.connect(&ctx).unwrap();
            let sync: i64 = c.query_row("PRAGMA synchronous", [], |r| r.get(0)).unwrap();
            let busy: i64 = c
                .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
                .unwrap();
            assert_eq!(sync, 2);
            assert_eq!(busy, 0);
        }
        let c = j.connect(&ctx).unwrap();
        j.transaction(&ctx, &c, |c| {
            let n: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
        let token = ctx.clone();
        let mut steps = 0;
        c.progress_handler(
            1,
            Some(move || {
                steps += 1;
                if steps == 20 {
                    token.cancel()
                }
                token.check().is_err()
            }),
        )
        .unwrap();
        assert_eq!(j.transaction(&ctx,&c,|c|{c.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1000) SELECT sum(x) FROM n")?;Ok(())}).unwrap_err().code(),"canceled");
        assert!(c.is_autocommit());
        let fresh = Context::new();
        let raw = sign_change(&key, [11; 32], &Head::default(), "enroll", "alice", b"").unwrap();
        j.apply(&fresh, &Head::default(), &raw).unwrap();
    }
}

// Bounded prerequisite A repro suite (H1H3-JOURNAL-CURRENT-1), appended to the
// exact base lib.rs. It compiles against the existing base API only and never
// names the cancellation carrier introduced by the later fix. All storage is a
// real in-memory rusqlite connection; no HOME, temp file or fixture area is
// used and no Journal::open or connect call is ever made.
#[cfg(test)]
mod journal_cause_retention {
    use super::*;

    /// Inert journal fixture: `Journal::transaction` touches only the passed
    /// connection and context, never `path`, so the empty path is never
    /// accessed. Private construction replaces open/connect here.
    fn inert_journal() -> Journal {
        let key = [7u8; 32];
        Journal {
            path: PathBuf::new(),
            key: key.to_vec(),
            key_id: hash(&key),
            project: hex(&key),
            closed: RwLock::new(false),
        }
    }

    /// Walk the standard source chain and report whether the expected real
    /// SQLite cause (identified by the sentinel text that typed causes are
    /// allowed to keep) survives under the wrapper.
    fn sqlite_cause_retained(
        start: Option<&(dyn std::error::Error + 'static)>,
        sentinel: &str,
    ) -> bool {
        let mut current = start;
        while let Some(cause) = current {
            if let Some(sqlite) = cause.downcast_ref::<rusqlite::Error>() {
                return sqlite.to_string().contains(sentinel);
            }
            current = std::error::Error::source(cause);
        }
        false
    }

    /// Create only the in-memory probe table; never opens a path.
    fn create_probe_table(c: &Connection) {
        c.execute_batch("CREATE TABLE probe_events (sequence INTEGER PRIMARY KEY, body BLOB)")
            .expect("fixture table creation");
    }

    /// Observe the same in-memory transaction table, including rollback effects.
    fn count(c: &Connection) -> i64 {
        c.query_row("SELECT count(*) FROM probe_events", [], |r| r.get(0))
            .expect("probe count")
    }

    /// Control first: a valid transaction commits and its effect is observed.
    /// Then a real SQLite failure is captured before cancellation, the closure
    /// cancels afterwards and returns the typed Sqlite error: the storage
    /// failure must not be replaced by bare cancellation, the partial write
    /// must roll back, and a fresh explicit context must resume on the same
    /// in-memory database. The final source-chain assertion intentionally
    /// fails before the cause-retention fix.
    #[test]
    fn sql_failure_with_cancellation_retains_sqlite_primary_and_recovers() {
        let sentinel = "enrollment_repro_missing_table_cause_retention";
        let ctx = Context::new();
        let j = inert_journal();
        let c = Connection::open_in_memory().expect("owned in-memory connection");
        Journal::configure(&ctx, &c).expect("configure installs the cancellation hook");
        create_probe_table(&c);

        j.transaction::<()>(&ctx, &c, |c| {
            c.execute(
                "INSERT INTO probe_events(sequence,body) VALUES(1, X'01')",
                [],
            )?;
            Ok(())
        })
        .expect("control transaction commits");
        let baseline = count(&c);
        assert_eq!(baseline, 1, "control effect is observable");

        Journal::configure(&ctx, &c).expect("reinstall matching fault preconditions after control");
        let err = j
            .transaction::<()>(&ctx, &c, |c| {
                c.execute(
                    "INSERT INTO probe_events(sequence,body) VALUES(2, X'02')",
                    [],
                )
                .expect("partial write inside the failing transaction");
                let cause = c
                    .prepare(&format!("SELECT * FROM {sentinel}"))
                    .err()
                    .expect("real missing-table SQLite failure captured first");
                ctx.cancel();
                Err(Error::Sqlite(cause))
            })
            .expect_err("the storage failure must surface even under cancellation");

        // Guarantees that hold in every revision, before the repro assertions.
        assert!(c.is_autocommit(), "the failed transaction must roll back");
        assert_eq!(
            count(&c),
            baseline,
            "no partial write survives the rollback"
        );
        let fresh = Context::new();
        Journal::configure(&fresh, &c).expect("reinstall hook preconditions for resume");
        j.transaction::<()>(&fresh, &c, |c| {
            c.execute(
                "INSERT INTO probe_events(sequence,body) VALUES(3, X'03')",
                [],
            )?;
            Ok(())
        })
        .expect("a fresh explicit context resumes on the same in-memory database");
        assert_eq!(count(&c), baseline + 1, "resume effect is observable");

        // Stable wrapper classification; the cancellation outcome is not
        // contention and its wrapper reflects no input data.
        assert_eq!(err.code(), "canceled");
        assert!(!err.is_busy());
        let display = format!("{err}");
        let debug = format!("{err:?}");
        assert!(!display.contains(sentinel), "display leak: {display}");
        assert!(!debug.contains(sentinel), "debug leak: {debug}");

        // Repro: the entire original SQLite cause must stay reachable through
        // the standard source chain under explicit cancellation.
        assert!(
            sqlite_cause_retained(std::error::Error::source(&err), sentinel),
            "original SQLite primary must be retained under explicit cancellation"
        );
    }

    /// Second real mechanism: an SQLite authorizer denies only the ROLLBACK
    /// transaction operation. The refusal surfaces through the existing
    /// Error::Rollback structured fields while the SQL primary must survive
    /// beside it. The fault is disarmed, the reservation explicitly rolled
    /// back and the fixture restored BEFORE the retention assertion that
    /// intentionally fails before the fix; the error is never mapped to
    /// success and no clean state is claimed while the rollback is denied.
    #[test]
    fn sql_failure_with_cancellation_and_denied_rollback_retains_primary_and_cleans_up() {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

        let sentinel = "enrollment_repro_missing_table_denied_rollback";
        let ctx = Context::new();
        let j = inert_journal();
        let c = Connection::open_in_memory().expect("owned in-memory connection");
        Journal::configure(&ctx, &c).expect("configure installs the cancellation hook");
        create_probe_table(&c);

        j.transaction::<()>(&ctx, &c, |c| {
            c.execute(
                "INSERT INTO probe_events(sequence,body) VALUES(1, X'01')",
                [],
            )?;
            Ok(())
        })
        .expect("control transaction commits");
        let baseline = count(&c);
        assert_eq!(baseline, 1, "control effect is observable");

        let rollback_denied = Arc::new(AtomicBool::new(false));
        let denied = rollback_denied.clone();
        Journal::configure(&ctx, &c).expect("reinstall matching fault preconditions after control");
        let err = j
            .transaction::<()>(&ctx, &c, |c| {
                c.execute(
                    "INSERT INTO probe_events(sequence,body) VALUES(2, X'02')",
                    [],
                )
                .expect("partial write inside the failing transaction");
                let cause = c
                    .prepare(&format!("SELECT * FROM {sentinel}"))
                    .err()
                    .expect("real missing-table SQLite failure captured first");
                // Installed after the real SQL failure and before cancellation
                // and return: only the rollback operation is denied, never the
                // SQL primary or the control transaction.
                c.authorizer(Some(move |auth: AuthContext<'_>| match auth.action {
                    AuthAction::Transaction {
                        operation: TransactionOperation::Rollback,
                    } => {
                        denied.store(true, Ordering::SeqCst);
                        Authorization::Deny
                    }
                    _ => Authorization::Allow,
                }))
                .expect("authorizer installs on an owned connection");
                ctx.cancel();
                Err(Error::Sqlite(cause))
            })
            .expect_err("the denied rollback must surface the existing rollback wrapper");

        // The reservation is still active: nothing may be claimed as cleaned
        // or successful while the denied rollback leaves the transaction open.
        assert!(
            !c.is_autocommit(),
            "denied rollback keeps the write reservation active"
        );

        // Disarm the fault and restore the fixture BEFORE the repro assertion.
        c.authorizer(None::<for<'r> fn(AuthContext<'r>) -> Authorization>)
            .expect("authorizer removal on an owned connection");
        c.execute_batch("ROLLBACK")
            .expect("explicit rollback after disarming");
        assert!(c.is_autocommit(), "explicit rollback restores autocommit");
        assert_eq!(
            count(&c),
            baseline,
            "no partial write survives the explicit rollback"
        );
        assert!(
            rollback_denied.load(Ordering::SeqCst),
            "the authorizer must have denied the internal rollback attempt"
        );

        let fresh = Context::new();
        Journal::configure(&fresh, &c).expect("reinstall hook preconditions for resume");
        j.transaction::<()>(&fresh, &c, |c| {
            c.execute(
                "INSERT INTO probe_events(sequence,body) VALUES(3, X'03')",
                [],
            )?;
            Ok(())
        })
        .expect("a fresh explicit context resumes on the same in-memory database");
        assert_eq!(count(&c), baseline + 1, "resume effect is observable");

        // Existing stable classification and existing structured fields only.
        let display = format!("{err}");
        let debug = format!("{err:?}");
        assert_eq!(err.code(), "rollback");
        assert!(!err.is_busy(), "the rollback wrapper is not contention");
        assert!(!display.contains(sentinel), "display leak: {display}");
        assert!(!debug.contains(sentinel), "debug leak: {debug}");
        match err {
            Error::Rollback { cause, rollback } => {
                // The actual rollback cause stays accessible in its existing
                // field and is the denial, not the SQL primary.
                assert!(matches!(rollback, rusqlite::Error::SqliteFailure(..)));
                assert!(!rollback.to_string().contains(sentinel));
                assert_eq!(cause.code(), "canceled");
                // Repro: the SQL primary must survive beside the rollback
                // refusal; the chain loses it before the cause-retention fix.
                assert!(
                    sqlite_cause_retained(std::error::Error::source(&*cause), sentinel),
                    "SQL primary must be retained beside the rollback refusal"
                );
            }
            other => panic!(
                "expected the existing Rollback wrapper, got code {}",
                other.code()
            ),
        }
    }

    /// Cancellation alone keeps the plain stable shape: code "canceled", no
    /// fabricated source, not contention. A canceled context refuses before
    /// the callback and keeps refusing; only a fresh explicit context
    /// recovers. The context is never reset here.
    #[test]
    fn plain_cancellation_keeps_code_and_never_fabricates_a_source() {
        let j = inert_journal();
        let c = Connection::open_in_memory().expect("owned in-memory connection");

        let control = Context::new();
        Journal::configure(&control, &c).expect("configure the valid cancellation control");
        j.transaction::<()>(&control, &c, |c| {
            let one: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
            assert_eq!(one, 1);
            Ok(())
        })
        .expect("valid control before cancellation refusal");
        let refused = Context::new();
        refused.cancel();
        let mut entered = false;
        let err = j
            .transaction::<()>(&refused, &c, |_c| {
                entered = true;
                Ok(())
            })
            .expect_err("a canceled context refuses before the callback");
        assert!(!entered, "the callback must not run after cancellation");
        assert_eq!(err.code(), "canceled");
        assert!(!err.is_busy(), "cancellation is not contention");
        assert!(
            std::error::Error::source(&err).is_none(),
            "plain cancellation fabricates no source"
        );

        let mut entered_again = false;
        let again = j
            .transaction::<()>(&refused, &c, |_c| {
                entered_again = true;
                Ok(())
            })
            .expect_err("the retained canceled context keeps refusing");
        assert!(!entered_again);
        assert_eq!(again.code(), "canceled");
        assert!(std::error::Error::source(&again).is_none());

        // Cancellation raised inside the callback stays a plain Canceled: the
        // outcome must not wrap a plain Canceled again.
        let ctx = Context::new();
        Journal::configure(&ctx, &c).expect("configure for the in-transaction cancellation");
        let inside = j
            .transaction::<()>(&ctx, &c, |_c| {
                ctx.cancel();
                Err(Error::Canceled)
            })
            .expect_err("in-callback cancellation surfaces");
        assert_eq!(inside.code(), "canceled");
        assert!(std::error::Error::source(&inside).is_none());
        assert!(c.is_autocommit(), "cleanup after plain cancellation");

        let fresh = Context::new();
        Journal::configure(&fresh, &c).expect("reinstall hook preconditions for resume");
        j.transaction::<()>(&fresh, &c, |c| {
            let one: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
            assert_eq!(one, 1);
            Ok(())
        })
        .expect("a fresh explicit context recovers on the same database");
    }

    /// Wrapper diagnostics are fixed labels for every original family and the
    /// wrapping paths, while typed sources keep the real causes unharmed.
    /// Cases are built from real errors and safe sentinels only; no OS
    /// close-failure injection is required. The Display/Debug assertions
    /// intentionally fail before the safe-diagnostics fix.
    #[test]
    fn wrapper_diagnostics_are_fixed_labels_while_typed_sources_remain() {
        let sql_sentinel = "diagnostic_private_sql_sentinel";
        let io_sentinel = "diagnostic_private_io_sentinel";
        let proof_sentinel = "diagnostic_private_proof_io_sentinel";
        let c = Connection::open_in_memory().expect("owned in-memory connection");

        let sqlite_err = Error::Sqlite(
            c.prepare(&format!("SELECT * FROM {sql_sentinel}"))
                .err()
                .expect("real missing-table SQLite error"),
        );
        let io_err = Error::Io(std::io::Error::new(std::io::ErrorKind::Other, io_sentinel));
        let proof_err = Error::Proof(swarm_enrollment_proof::Error::Io(std::io::Error::new(
            std::io::ErrorKind::Other,
            proof_sentinel,
        )));
        let history_err = Error::History(Box::new(Error::Sqlite(
            c.prepare(&format!("SELECT * FROM history_{sql_sentinel}"))
                .err()
                .expect("real history SQLite diagnostic cause"),
        )));
        let rollback_err = Error::Rollback {
            cause: Box::new(Error::Sqlite(
                c.prepare(&format!("SELECT * FROM primary_{sql_sentinel}"))
                    .err()
                    .expect("real primary SQLite error"),
            )),
            rollback: c
                .prepare(&format!("SELECT * FROM cleanup_{sql_sentinel}"))
                .err()
                .expect("real cleanup SQLite error"),
        };
        let close_err = Error::Close {
            cause: Box::new(Error::Io(std::io::Error::new(
                std::io::ErrorKind::Other,
                "diagnostic_private_close_primary_sentinel",
            ))),
            close: c
                .prepare(&format!("SELECT * FROM close_{sql_sentinel}"))
                .err()
                .expect("real close SQLite error"),
        };

        // Stable codes and unharmed typed sources (allowed private text).
        assert_eq!(sqlite_err.code(), "sqlite");
        assert_eq!(io_err.code(), "io");
        assert_eq!(proof_err.code(), "entropy");
        assert_eq!(history_err.code(), "change");
        assert_eq!(rollback_err.code(), "rollback");
        assert_eq!(close_err.code(), "close");
        let sqlite_source = std::error::Error::source(&sqlite_err).expect("sqlite keeps its cause");
        assert!(sqlite_source.downcast_ref::<rusqlite::Error>().is_some());
        assert!(sqlite_source.to_string().contains(sql_sentinel));
        let io_source = std::error::Error::source(&io_err).expect("io keeps its cause");
        assert!(io_source.downcast_ref::<std::io::Error>().is_some());
        assert!(io_source.to_string().contains(io_sentinel));
        let proof_source = std::error::Error::source(&proof_err).expect("proof keeps its cause");
        assert!(proof_source.to_string().contains(proof_sentinel));
        let rollback_source =
            std::error::Error::source(&rollback_err).expect("rollback keeps its primary");
        assert!(sqlite_cause_retained(Some(rollback_source), sql_sentinel));
        assert!(sqlite_cause_retained(
            std::error::Error::source(&history_err),
            sql_sentinel
        ));
        match &close_err {
            Error::Close { cause, close } => {
                assert!(matches!(**cause, Error::Io(_)));
                assert!(close.to_string().contains(sql_sentinel));
            }
            _ => unreachable!("constructed close wrapper"),
        }

        // The wrapper Display/Debug never reflect any cause text.
        for (name, wrapped) in [
            ("sqlite", &sqlite_err),
            ("io", &io_err),
            ("proof", &proof_err),
            ("history", &history_err),
            ("rollback", &rollback_err),
            ("close", &close_err),
        ] {
            let display = format!("{wrapped}");
            let debug = format!("{wrapped:?}");
            for leak in [
                sql_sentinel,
                io_sentinel,
                proof_sentinel,
                "diagnostic_private_close_primary_sentinel",
            ] {
                assert!(!display.contains(leak), "{name} display leak: {display}");
                assert!(!debug.contains(leak), "{name} debug leak: {debug}");
            }
        }
    }
}

// Appended after the cause-retention fix: carrier double-wrap guard using the
// new explicit variant, which cannot be named against the base API (hence not
// part of the repro module). Real in-memory rusqlite; no path is accessed.
#[cfg(test)]
mod journal_cause_retention_carrier {
    use super::*;

    /// The cancellation outcome must never wrap a cause that already carries
    /// cancellation: a returned carrier stays exactly one carrier level, with
    /// source() pointing at the entire original error.
    #[test]
    fn cancellation_carrier_is_never_double_wrapped() {
        let sentinel = "carrier_no_double_wrap_sentinel";
        let ctx = Context::new();
        let key = [7u8; 32];
        let j = Journal {
            path: PathBuf::new(),
            key: key.to_vec(),
            key_id: hash(&key),
            project: hex(&key),
            closed: RwLock::new(false),
        };
        let c = Connection::open_in_memory().expect("owned in-memory connection");
        Journal::configure(&ctx, &c).expect("configure installs the cancellation hook");
        j.transaction::<()>(&ctx, &c, |c| {
            let one: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
            assert_eq!(one, 1);
            Ok(())
        })
        .expect("valid control before already-carried cancellation");
        Journal::configure(&ctx, &c).expect("reinstall fault preconditions after control");
        let sql_cause = c
            .prepare(&format!("SELECT * FROM {sentinel}"))
            .err()
            .expect("real missing-table SQLite error");
        let err = j
            .transaction::<()>(&ctx, &c, |_c| {
                ctx.cancel();
                Err(Error::CanceledWithCause(Box::new(Error::Sqlite(sql_cause))))
            })
            .expect_err("an already-carried cause is returned unchanged");
        assert_eq!(err.code(), "canceled");
        assert!(!err.is_busy());
        // Exactly one carrier level: source() keeps the whole original
        // enrollment Error::Sqlite, whose source keeps the rusqlite cause.
        let source = std::error::Error::source(&err).expect("carrier keeps its original cause");
        let original = source
            .downcast_ref::<Error>()
            .expect("source keeps the entire original enrollment error");
        assert!(
            matches!(original, Error::Sqlite(_)),
            "no second cancellation carrier"
        );
        let sqlite = std::error::Error::source(original)
            .unwrap()
            .downcast_ref::<rusqlite::Error>()
            .unwrap();
        assert!(sqlite.to_string().contains(sentinel));
        // rusqlite::SqliteFailure itself keeps its lower-level SQLite cause;
        // retaining that cause is part of preservation, not a double wrap.
        assert!(std::error::Error::source(sqlite).is_some());
        let display = format!("{err}");
        let debug = format!("{err:?}");
        assert!(!display.contains(sentinel), "display leak: {display}");
        assert!(!debug.contains(sentinel), "debug leak: {debug}");
        assert!(
            c.is_autocommit(),
            "cleanup still rolls the reservation back"
        );
        assert!(
            matches!(ctx.check(), Err(Error::Canceled)),
            "original context remains canceled"
        );
        let fresh = Context::new();
        Journal::configure(&fresh, &c).unwrap();
        j.transaction::<()>(&fresh, &c, |c| {
            let one: i64 = c.query_row("SELECT 1", [], |r| r.get(0))?;
            assert_eq!(one, 1);
            Ok(())
        })
        .expect("fresh context recovers on the same connection");
    }
}
