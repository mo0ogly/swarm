//! Private C07 commitment and local reservation boundary. No production
//! issuer, transaction sink, independent anchor or single-signature fallback.
mod intent;
mod pending_file;

use crate::{credentials, personal};
use swarm_enrollment_config::{self as config, store::documents::{DurableReadError, WriteError}};
use sha2::{Digest, Sha512};
use std::fmt;
use swarm_enrollment_state::{self as state, current};
use swarm_hybrid_signature::{self as hybrid, Signature, VerifyingKey};
use zeroize::Zeroizing;

/// Detached hybrid signature domain for the exact 64 bytes returned by
/// [Batch::commit]. This is separate from both grant v1 and v2 journal frames.
pub const DOMAIN: &[u8] = b"swarm-personal-batch-signature-v1\0";

/// Independent expected context, never extracted from the submitted frames.
/// The caller must pin the active bootstrap at base and the current grant
/// generation separately from the human generation inside the bootstrap.
pub struct Batch<'a> {
    pub project: [u8; 32],
    pub authority: &'a current::Authority,
    pub grant: &'a str,
    pub generation: i64,
    pub lot: &'a str,
    pub base: &'a current::Head,
    pub bootstrap: &'a personal::Bootstrap,
}

/// Structural, cryptographic or local observation refusal. Only expose the
/// outer label to logs. Nested causes are for protected inspection.
pub enum Error {
    Journal(state::Error),
    Storage(config::Error),
    Write(WriteError),
    Read(DurableReadError),
    Random(getrandom::Error),
    Spent,
    Context,
    Bootstrap(personal::Error),
    Credential(credentials::Error),
    Revoke(current::Error),
    Enroll(current::Error),
    Signature(hybrid::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Journal(_) => "personal journal confirmation refused",
            Self::Storage(_) => "personal pending-v2 storage refused",
            Self::Write(_) => "personal pending-v2 write refused",
            Self::Read(_) => "personal pending-v2 read refused",
            Self::Random(_) => "observation challenge unavailable",
            Self::Spent => "observation challenge already consumed",
            Self::Context => "personal batch context refused",
            Self::Bootstrap(_) => "personal batch bootstrap refused",
            Self::Credential(_) => "personal batch credential refused",
            Self::Revoke(_) => "personal batch revocation refused",
            Self::Enroll(_) => "personal batch enrollment refused",
            Self::Signature(_) => "personal batch signature refused",
        })
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Journal(e) => Some(e),
            Self::Storage(e) => Some(e),
            Self::Write(e) => Some(e),
            Self::Read(e) => Some(e),
            Self::Random(e) => Some(e),
            Self::Spent | Self::Context => None,
            Self::Bootstrap(e) => Some(e),
            Self::Credential(e) => Some(e),
            Self::Revoke(e) | Self::Enroll(e) => Some(e),
            Self::Signature(e) => Some(e),
        }
    }
}

/// Stream one byte string with a big-endian byte count, without building
/// a second serialized grant containing private credential material.
fn field(hash: &mut Sha512, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

/// Public key and project selected by protected startup for a signed journal.
/// Equal pins identify interchangeable signature domains, even on different paths.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct JournalPin {
    pub(super) key: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES],
    pub(super) project: [u8; 32],
}

/// Dedicated enrollment authorization. Neither a business grant nor a Trust
/// parent can be borrowed as this type. Startup owns physical isolation.
pub(super) struct EnrollmentParent(state::BoundJournal);

impl EnrollmentParent {
    /// Refuse overlap with the configured business or optional Trust parent
    /// signature domain before opening. Validate the existing file against the
    /// independent enrollment pins. Propagate storage and cancellation causes.
    /// No path isolation, freshness or permission is inferred from this check.
    pub(super) fn open(
        ctx: &state::Context,
        path: &std::path::Path,
        enrollment: JournalPin,
        business: JournalPin,
        trust: Option<JournalPin>,
    ) -> Result<Self, state::Error> {
        if enrollment == business || trust == Some(enrollment) {
            return Err(state::Error::Context);
        }
        state::BoundJournal::open_paired(ctx, path, &enrollment.key, enrollment.project).map(Self)
    }

    /// Close the retained connection explicitly and preserve a close failure.
    pub(super) fn close(&self) -> Result<(), state::Error> {
        self.0.close()
    }
}

/// Separate signature context for the synthetic observation protocol.
pub const RECEIPT_DOMAIN: &[u8] = b"swarm-personal-observed-v1\0";

/// Canonical digest of the verifier challenge, approved batch and observed H2.
/// This pure encoding does not authenticate the observer or generate freshness.
pub fn observation(challenge: &[u8; 32], batch: &[u8; 64], head: &current::Head) -> [u8; 64] {
    let mut hash = Sha512::new();
    hash.update(challenge);
    hash.update(batch);
    hash.update(head.sequence().to_be_bytes());
    field(&mut hash, head.digest().as_bytes());
    hash.finalize().into()
}

/// Borrowed evidence. The observer pin and challenge come from the verifier,
/// never from the receipt. Physical independence remains a deployment check.
#[derive(Clone, Copy)]
struct Witness<'a> {
    observer: &'a current::Authority,
    challenge: &'a [u8; 32],
    bound: &'a [u8; 64],
    head: &'a current::Head,
    signature: &'a [u8],
}

/// Single local verification request. Never serialize or reconstruct it from
/// the receipt. This does not protect against a fork or a process snapshot.
pub(super) struct ObservationRequest<'a> {
    observer: &'a current::Authority,
    pending: Option<[u8; 32]>,
    expected: Zeroizing<[u8; 64]>,
    terminal: current::Head,
}

#[cfg(test)]
std::thread_local! {
    // Fault only, local to this test thread and consumed by the next draw.
    static DRAW_ERROR: std::cell::Cell<Option<getrandom::Error>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(all(test, feature = "journal-test-fixtures"))]
pub(super) fn inject_draw_error(err: getrandom::Error) {
    DRAW_ERROR.with(|slot| slot.set(Some(err)));
}

/// Fill one challenge from the OS. On failure discard the entire buffer,
/// including any partially initialized prefix. Never retry or substitute.
fn draw_challenge() -> Result<[u8; 32], Error> {
    let mut nonce = [0; 32];
    #[cfg(test)]
    let fill = |bytes: &mut [u8]| match DRAW_ERROR.with(|slot| slot.take()) {
        Some(cause) => {
            bytes[0] = 1;
            Err(cause)
        }
        None => getrandom::fill(bytes),
    };
    #[cfg(not(test))]
    let fill = getrandom::fill;
    fill(&mut nonce).map_err(Error::Random)?;
    Ok(nonce)
}

impl<'a> ObservationRequest<'a> {
    /// Pin the expected batch and head and return a public challenge alongside
    /// its owner. OS randomness failures refuse issuance without a fallback.
    pub(super) fn issue(
        observer: &'a current::Authority,
        expected: [u8; 64],
        terminal: &current::Head,
    ) -> Result<(Self, [u8; 32]), Error> {
        let nonce = draw_challenge()?;
        Ok((Self {
            observer,
            pending: Some(nonce),
            expected: Zeroizing::new(expected),
            terminal: terminal.clone(),
        }, nonce))
    }

    /// True while this request still holds an unspent challenge.
    pub(super) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Discard any unspent challenge on an early refusal so a challenge can
    /// never be probed twice across failed attempts.
    pub(super) fn consume(&mut self) {
        self.pending = None;
    }

    /// Consume before checking any untrusted response, even on refusal. Verify
    /// the originals, observed terminal head and detached witness. No signing,
    /// journal append or retry. A lost response requires another observation.
    pub(super) fn finish(
        &mut self,
        batch: &Batch<'_>,
        frames: [&[u8]; 2],
        issuer: &current::Authority,
        approval: &[u8],
        observed: &current::Head,
        signature: &[u8],
    ) -> Result<(), Error> {
        let nonce = self.pending.take().ok_or(Error::Spent)?;
        batch.reconcile_terminal(frames, issuer, approval, observed, Some(Witness {
            observer: self.observer,
            challenge: &nonce,
            bound: &self.expected,
            head: &self.terminal,
            signature,
        }))
    }
}

/// Independently pinned inputs. The parent journal serializes local withdrawal
/// only. Its expected head and the hybrid issuer must not come from the frames.
pub(super) struct Parent<'a> {
    pub(super) journal: &'a EnrollmentParent,
    pub(super) expected: &'a state::Head,
    pub(super) issuer: &'a current::Authority,
}

/// Completion can fail after the action ran. Preserve both outcomes privately.
/// Only None proves that this call never entered the action.
#[must_use]
pub(super) struct Outcome<T, E> {
    pub(super) reservation: Result<(), state::Error>,
    pub(super) action: Option<Result<T, E>>,
}

impl Batch<'_> {
    /// Bind one canonical private account to this ordered transition. Refuse
    /// invalid context, noncanonical data and mismatched identity or KDF.
    /// Keep the digest private. It proves neither knowledge nor freshness.
    pub fn commit(&self, body: &[u8]) -> Result<[u8; 64], Error> {
        if self.generation <= 0
            || self.base.sequence() <= 0
            || self.base.sequence().checked_add(2).is_none()
            || [self.grant, self.lot]
                .iter()
                .any(|id| id.trim().is_empty() || id.chars().any(char::is_control))
        {
            return Err(Error::Context);
        }
        let b = self.bootstrap;
        let bootstrap = personal::encode_bootstrap(b).map_err(Error::Bootstrap)?;
        let record = credentials::decode(body).map_err(Error::Credential)?;
        if record.installation_digest != b.installation_digest
            || record.principal != b.principal
            || record.generation != b.generation
            || record.parameters != b.parameters
        {
            return Err(Error::Context);
        }

        let mut private = Sha512::new();
        private.update(b"swarm-personal-account-body-v1\0");
        field(&mut private, body);

        let mut hash = Sha512::new();
        hash.update(b"swarm-personal-batch-v1\0");
        field(&mut hash, current::PROTOCOL.as_bytes());
        field(&mut hash, &self.project);
        field(&mut hash, self.authority.public_bytes());
        field(&mut hash, self.grant.as_bytes());
        hash.update(self.generation.to_be_bytes());
        field(&mut hash, self.lot.as_bytes());
        hash.update(self.base.sequence().to_be_bytes());
        field(&mut hash, self.base.digest().as_bytes());
        field(&mut hash, &bootstrap);
        field(&mut hash, b"revoke");
        field(&mut hash, personal::BOOTSTRAP_ID.as_bytes());
        field(&mut hash, b"");
        field(&mut hash, b"enroll");
        field(&mut hash, personal::ACCOUNT_ID.as_bytes());
        field(&mut hash, &private.finalize());
        Ok(hash.finalize().into())
    }

    /// Check a detached approval using an independently pinned hybrid issuer.
    /// Both algorithms must verify the same domain and recomputed commitment.
    /// Refuses malformed or partial signatures. No signing ability is returned.
    pub fn verify_commitment(
        &self,
        body: &[u8],
        issuer: &current::Authority,
        signature: &[u8],
    ) -> Result<(), Error> {
        self.checked_digest(body, issuer, signature).map(|_| ())
    }

    /// Return only the exact commitment verified by both algorithms, requiring
    /// neither Ed25519 nor ML-DSA-65 half of `issuer` to match `self.authority`.
    fn checked_digest(
        &self, body: &[u8], issuer: &current::Authority, signature: &[u8],
    ) -> Result<[u8; 64], Error> {
        let split = hybrid::ED25519_PUBLIC_BYTES;
        let (auth_ed, auth_ml) = self.authority.public_bytes().split_at(split);
        let (iss_ed, iss_ml) = issuer.public_bytes().split_at(split);
        if auth_ed == iss_ed || auth_ml == iss_ml {
            return Err(Error::Context);
        }
        let digest = self.commit(body)?;
        let key = VerifyingKey::from_bytes(issuer.public_bytes()).map_err(Error::Signature)?;
        let pair = Signature::from_bytes(signature).map_err(Error::Signature)?;
        key.verify(DOMAIN, &digest, &pair).map_err(Error::Signature)?;
        Ok(digest)
    }

    /// Recheck the two original v2 frames in order and the detached approval.
    /// Reject on the first invalid frame, binding or signature. Return only
    /// the predicted terminal head, never a receipt or permission to replay.
    pub fn verify_pair(
        &self,
        revoke: &[u8],
        enroll: &[u8],
        issuer: &current::Authority,
        signature: &[u8],
    ) -> Result<current::Head, Error> {
        self.checked_pair(revoke, enroll, issuer, signature).map(|(head, _)| head)
    }

    /// Keep predicted H2 and the verified parent binding together, without
    /// decoding mutable caller data again inside the reservation.
    pub(super) fn checked_pair(
        &self, revoke: &[u8], enroll: &[u8], issuer: &current::Authority, signature: &[u8],
    ) -> Result<(current::Head, [u8; 64]), Error> {
        let first = current::verify_change(revoke, self.authority, self.project, self.base)
            .map_err(Error::Revoke)?;
        if first.operation() != "revoke" || first.id() != personal::BOOTSTRAP_ID
            || !first.body().is_empty()
        {
            return Err(Error::Context);
        }
        let second = current::verify_change(enroll, self.authority, self.project, &first.next_head())
            .map_err(Error::Enroll)?;
        if second.operation() != "enroll" || second.id() != personal::ACCOUNT_ID {
            return Err(Error::Context);
        }
        let digest = self.checked_digest(second.body(), issuer, signature)?;
        Ok((second.next_head(), digest))
    }

    /// Require that neither the Ed25519 half nor the ML-DSA-65 half of
    /// `observer` matches the journal authority or the detached approval issuer.
    pub(super) fn check_distinct_observer(
        &self,
        observer: &current::Authority,
        issuer: &current::Authority,
    ) -> Result<(), Error> {
        let split = hybrid::ED25519_PUBLIC_BYTES;
        let (ed, ml) = observer.public_bytes().split_at(split);
        for signer in [issuer, self.authority] {
            let (other_ed, other_ml) = signer.public_bytes().split_at(split);
            if ed == other_ed || ml == other_ml {
                return Err(Error::Context);
            }
        }
        Ok(())
    }

    /// Reconcile original signed frames with an exact journal readback and
    /// a separately supplied (commitment, terminal head) observation. The caller
    /// must pin a separate observer and a fresh challenge. Verify both signature
    /// components, preserving typed causes. No write, signing or retry.
    /// Missing or divergent input is not evidence that the effect was absent.
    fn reconcile_terminal(
        &self,
        frames: [&[u8]; 2],
        issuer: &current::Authority,
        approval: &[u8],
        observed: &current::Head,
        witness: Option<Witness<'_>>,
    ) -> Result<(), Error> {
        let (terminal, digest) = self.checked_pair(frames[0], frames[1], issuer, approval)?;
        let w = witness.ok_or(Error::Context)?;
        if observed != &terminal || w.head != observed || w.bound != &digest {
            return Err(Error::Context);
        }
        self.check_distinct_observer(w.observer, issuer)?;
        let key = VerifyingKey::from_bytes(w.observer.public_bytes()).map_err(Error::Signature)?;
        let proof = Signature::from_bytes(w.signature).map_err(Error::Signature)?;
        let message = observation(w.challenge, w.bound, w.head);
        key.verify(RECEIPT_DOMAIN, &message, &proof).map_err(Error::Signature)
    }

    /// Reject bad frames before journal access. Under the parent write lock,
    /// require the exact active generation and raw C, then run one synchronous
    /// action on the original pair and the canonical approved bootstrap.
    /// The trusted sink must check H0, the active bootstrap in its transaction
    /// and independent freshness before completing the transaction.
    /// Never queue work or retry on either error. No distributed atomicity.
    pub(super) fn with_reserved_effect<T, E>(
        &self,
        ctx: &state::Context,
        parent: Parent<'_>,
        frames: [&[u8]; 2],
        signature: &[u8],
        apply: impl FnOnce(&current::Head, [&[u8]; 2], &current::Head, &[u8]) -> Result<T, E>,
    ) -> Result<Outcome<T, E>, Error> {
        let (end, digest) = self.checked_pair(frames[0], frames[1], parent.issuer, signature)?;
        let expected = personal::encode_bootstrap(self.bootstrap).map_err(Error::Bootstrap)?;
        let mut action = None;
        let reservation = parent.journal.0.with_active(ctx, parent.expected, self.grant, |record| {
            if record.enrolled_sequence != self.generation || record.body.as_slice() != digest {
                return Err(state::Error::Context);
            }
            action = Some(apply(self.base, frames, &end, &expected));
            Ok(())
        });
        Ok(Outcome { reservation, action })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
    use swarm_enrollment_config::AuthorityPin;
    use swarm_hybrid_signature::{SigningKey, ED25519_SIGNATURE_BYTES};
    use swarm_identity_contract::Principal;

    /// Synthetic pins only. No installation, authority store or service.
    fn pin(key: &SigningKey) -> current::Authority {
        let bytes = B64.encode(key.verifying_key().to_bytes());
        current::Authority::new(&AuthorityPin::parse(&bytes).unwrap()).unwrap()
    }

    /// Keep the canonical envelope unchanged apart from one signature byte.
    fn corrupt(frame: &[u8], index: usize) -> Vec<u8> {
        let value: serde_json::Value = serde_json::from_slice(frame).unwrap();
        let sig = value["signature"].as_str().unwrap();
        let mut bytes = B64.decode(sig).unwrap();
        bytes[index] ^= 1;
        std::str::from_utf8(frame)
            .unwrap()
            .replacen(sig, &B64.encode(bytes), 1)
            .into_bytes()
    }

    /// Matching synthetic bootstrap and account, independent of grant generation.
    fn account() -> (personal::Bootstrap, credentials::Record) {
        let bootstrap = personal::Bootstrap {
            schema_version: 1,
            installation_digest: "a".repeat(64),
            principal: Principal {
                id: "human1".into(),
                kind: "human".into(),
                issuer: "urn:test".into(),
                subject: "user".into(),
            },
            generation: 1,
            parameters: credentials::Parameters { memory_kib: 8, passes: 1, parallelism: 1 },
            proof_commitment: "b".repeat(64),
        };
        let record = credentials::Record {
            schema_version: 1,
            algorithm: "argon2id-v19".into(),
            installation_digest: bootstrap.installation_digest.clone(),
            principal: bootstrap.principal.clone(),
            generation: bootstrap.generation,
            parameters: bootstrap.parameters,
            salt: B64.encode([6; 32]),
            derived: B64.encode([7; 32]),
        };
        (bootstrap, record)
    }

    /// Two connections compete for a real parent WAL. The action is a probe,
    /// never a personal journal write. Check late cancellation separately.
    #[test]
    fn reserved_effect_refuses_stale_or_revoked_parent() {
        exercise_reservation(Scenario::Probe);
    }

    /// Commit the synthetic pair under the parent lock. A late cancellation
    /// requires readback after explicit close, never another application.
    #[cfg(feature = "journal-test-fixtures")]
    #[test]
    fn durable_pair_after_late_cancel() {
        exercise_reservation(Scenario::Durable);
    }

    /// Reopen the protected originals after a late cancellation. Confirmation
    /// must never enter the write callback a second time.
    #[cfg(feature = "journal-test-fixtures")]
    #[test]
    fn original_intent_after_late_cancel() {
        exercise_reservation(Scenario::Intent);
    }

    /// Check the ordinary read-only adapter against real synthetic WALs.
    #[cfg(feature = "journal-test-fixtures")]
    #[test]
    fn read_only_terminal_confirmation() {
        exercise_reservation(Scenario::Confirm);
    }

    /// Exercise atomic on-disk publication, refusal without mutation, storage
    /// fault retention and read-only WAL recovery of `personal-pending-v2.bin`.
    #[cfg(feature = "journal-test-fixtures")]
    #[test]
    fn durable_pending_v2_file_and_recovery() {
        exercise_reservation(Scenario::PendingFile);
    }

    enum Scenario {
        #[cfg(feature = "journal-test-fixtures")]
        Confirm,
        #[cfg(feature = "journal-test-fixtures")]
        PendingFile,
        Probe,
        #[cfg(feature = "journal-test-fixtures")]
        Durable,
        #[cfg(feature = "journal-test-fixtures")]
        Intent,
    }

    /// Share the same synthetic pins and rejection cases. The durable variant
    /// requires the dedicated fixture feature and a fresh second WAL.
    fn exercise_reservation(scenario: Scenario) {
        let (bootstrap, record) = account();
        let body = credentials::encode(&record).unwrap();
        let key = SigningKey::from_seeds(&[1; 32], &[2; 32]);
        let signer = SigningKey::from_seeds(&[3; 32], &[4; 32]);
        let authority = pin(&key);
        let issuer = pin(&signer);
        let project = [5; 32];
        let frame = |head, op, id, bytes: &[u8]| {
            current::sign_change(&key, &authority, project, head, op, id, bytes).unwrap()
        };
        let genesis = current::Head::genesis();
        let start = frame(&genesis, "enroll", personal::BOOTSTRAP_ID,
            &personal::encode_bootstrap(&bootstrap).unwrap());
        let base = current::verify_change(&start, &authority, project, &genesis).unwrap().next_head();
        let batch = Batch {
            project, authority: &authority, grant: "grant", generation: 1,
            lot: "lot", base: &base, bootstrap: &bootstrap,
        };
        let revoke = frame(&base, "revoke", personal::BOOTSTRAP_ID, b"");
        let middle = current::verify_change(&revoke, &authority, project, &base).unwrap().next_head();
        let enroll = frame(&middle, "enroll", personal::ACCOUNT_ID, &body);
        let frames = [revoke.as_slice(), enroll.as_slice()];
        let digest = batch.commit(&body).unwrap();
        let approval = signer.sign(DOMAIN, &digest).unwrap().to_bytes();
        let ctx = state::Context::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("parent.sqlite");
        let owner = swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[33; 32]);
        let public: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES] =
            owner.verifying_key().to_bytes().try_into().unwrap();
        let realm = [22; 32];
        let writer = state::Journal::open_paired(&ctx, &path, &public, realm).unwrap();
        let zero = state::Head::default();
        let grant = state::sign_change_paired(&owner, realm, &zero, "enroll", batch.grant, &digest)
            .unwrap();
        let live = writer.apply(&ctx, &zero, &grant).unwrap();
        let withdrawal =
            state::sign_change_paired(&owner, realm, &live, "revoke", batch.grant, b"").unwrap();
        let enrollment = JournalPin {
            key: public,
            project: realm,
        };
        let business = JournalPin {
            key: public,
            project: [23; 32],
        };
        let trust = JournalPin {
            key: public,
            project: [24; 32],
        };
        let journal =
            EnrollmentParent::open(&ctx, &path, enrollment, business, Some(trust)).unwrap();
        // Keep the valid path and signed inputs fixed, varying only the role pins.
        assert!(matches!(
            EnrollmentParent::open(&ctx, &path, enrollment, enrollment, Some(trust)),
            Err(state::Error::Context)
        ));
        assert!(matches!(
            EnrollmentParent::open(&ctx, &path, enrollment, business, Some(enrollment)),
            Err(state::Error::Context)
        ));
        assert!(matches!(
            EnrollmentParent::open(&ctx, &path, business, enrollment, None),
            Err(state::Error::Context)
        ));
        assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
        let parent = |expected| Parent { journal: &journal, expected, issuer: &issuer };
        let mut calls = 0;
        #[cfg(feature = "journal-test-fixtures")]
        if matches!(scenario, Scenario::PendingFile) {
            use std::os::unix::fs::PermissionsExt;
            use swarm_enrollment_config::store::{
                self,
                documents::{Documents, Publication},
                FixtureFault,
            };

            let uid = rustix::process::geteuid().as_raw();
            let make_dir = |name: &str| {
                let p = dir.path().join(name);
                std::fs::create_dir(&p).unwrap();
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
                p
            };

            let child = state::JournalFixture::seed(&ctx, authority.clone(), project, &start, &base);
            let wal_path = child.path();
            let files_ctx = store::Context::new();

            // 1. Valid control: atomic publish into 0700 dir creates 0600 personal-pending-v2.bin.
            let pending_dir = make_dir("pending-v2-valid");
            let docs = Documents::open(&pending_dir, uid).unwrap();
            let published = batch
                .persist_intent(&files_ctx, &docs, frames, &issuer, &approval)
                .unwrap();
            assert_eq!(published, Publication::Durable);
            let pending_path = pending_dir.join(pending_file::FILE);
            let meta = std::fs::symlink_metadata(&pending_path).unwrap();
            assert!(meta.file_type().is_file());
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            let original_bytes = std::fs::read(&pending_path).unwrap();

            // 2. Before WAL apply (still at H0): recover_intent refuses Head and never writes.
            let pre_apply = batch
                .recover_intent(&files_ctx, &ctx, &docs, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(pre_apply.cause, Error::Journal(state::Error::Head)));
            assert!(pre_apply.cleanup_error().is_none());

            // 3. Single reserved WAL apply with late cancellation, then reopen fresh Documents.
            let operation = state::Context::new();
            let result = batch
                .with_reserved_effect(
                    &operation,
                    parent(&live),
                    frames,
                    &approval,
                    |h0, pair, _, expected| {
                        calls += 1;
                        let head = child.apply(&operation, h0, pair, expected)?;
                        operation.cancel();
                        Ok::<_, state::Error>(head)
                    },
                )
                .unwrap();
            assert!(matches!(result.reservation, Err(state::Error::Canceled)));
            let terminal = result.action.unwrap().unwrap();
            docs.close().unwrap();

            let reopened = Documents::open(&pending_dir, uid).unwrap();
            assert_eq!(
                batch
                    .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                    .unwrap(),
                terminal
            );
            assert_eq!(
                batch
                    .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                    .unwrap(),
                terminal
            );

            // 4. Refusal: invalid signature fails before IO, leaving zero file on disk.
            let bad_sig_dir = make_dir("pending-v2-bad-sig");
            let bad_sig_docs = Documents::open(&bad_sig_dir, uid).unwrap();
            let mut bad_approval = approval.clone();
            bad_approval[0] ^= 1;
            let bad_sig = batch
                .persist_intent(&files_ctx, &bad_sig_docs, frames, &issuer, &bad_approval)
                .unwrap_err();
            assert_eq!(bad_sig.publication, Publication::NotAttempted);
            assert!(matches!(bad_sig.cause, Error::Signature(_)));
            assert!(bad_sig.cleanup_error().is_none());
            assert!(!bad_sig_dir.join(pending_file::FILE).try_exists().unwrap());
            bad_sig_docs.close().unwrap();

            // 5. Refusal: second persist_intent on existing file refuses Exists without overwrite.
            let dup = batch
                .persist_intent(&files_ctx, &reopened, frames, &issuer, &approval)
                .unwrap_err();
            assert_eq!(dup.publication, Publication::NotAttempted);
            assert!(matches!(
                dup.cause,
                Error::Write(ref w) if matches!(w.cause, config::Error::Exists)
            ));
            assert!(dup.cleanup_error().is_none());
            assert_eq!(std::fs::read(&pending_path).unwrap(), original_bytes);
            let dup_display = format!("{dup}");
            let dup_debug = format!("{dup:?}");
            assert!(!dup_display.contains(pending_file::FILE));
            assert!(!dup_debug.contains(pending_file::FILE));

            // 6. Refusal: missing file on fresh directory refuses NotConfigured.
            let empty_dir = make_dir("pending-v2-empty");
            let empty_docs = Documents::open(&empty_dir, uid).unwrap();
            let missing = batch
                .recover_intent(&files_ctx, &ctx, &empty_docs, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(
                missing.cause,
                Error::Read(ref r) if matches!(r.cause, config::Error::NotConfigured)
            ));
            assert!(missing.cleanup_error().is_none());
            let miss_display = format!("{missing}");
            assert!(!miss_display.contains(pending_file::FILE));
            empty_docs.close().unwrap();

            // 7. Refusal: v1 JSON placed at pending-v2 path refuses Context.
            let v1_dir = make_dir("pending-v2-v1json");
            let v1_path = v1_dir.join(pending_file::FILE);
            std::fs::write(&v1_path, br#"{"schema_version":1}"#).unwrap();
            std::fs::set_permissions(&v1_path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let v1_docs = Documents::open(&v1_dir, uid).unwrap();
            let v1_err = batch
                .recover_intent(&files_ctx, &ctx, &v1_docs, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(v1_err.cause, Error::Context));
            v1_docs.close().unwrap();

            // 8. Refusal: corrupted byte in pending-v2 file refuses Signature.
            let corrupt_dir = make_dir("pending-v2-corrupt");
            let corrupt_path = corrupt_dir.join(pending_file::FILE);
            let mut tampered = original_bytes.clone();
            *tampered.last_mut().unwrap() ^= 1;
            std::fs::write(&corrupt_path, &tampered).unwrap();
            std::fs::set_permissions(&corrupt_path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let corrupt_docs = Documents::open(&corrupt_dir, uid).unwrap();
            let corrupt_err = batch
                .recover_intent(&files_ctx, &ctx, &corrupt_docs, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(corrupt_err.cause, Error::Signature(_)));
            corrupt_docs.close().unwrap();

            // 9. Refusal: symlink at pending-v2 path is never followed.
            let link_dir = make_dir("pending-v2-symlink");
            std::os::unix::fs::symlink(&pending_path, link_dir.join(pending_file::FILE)).unwrap();
            let link_docs = Documents::open(&link_dir, uid).unwrap();
            let link_err = batch
                .recover_intent(&files_ctx, &ctx, &link_docs, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(link_err.cause, Error::Read(_)));
            link_docs.close().unwrap();

            // 10. Refusal: pre-canceled file and journal contexts fail cleanly.
            let canceled_files = store::Context::new();
            canceled_files.cancel();
            let cancel_dir = make_dir("pending-v2-canceled");
            let cancel_docs = Documents::open(&cancel_dir, uid).unwrap();
            let cf_persist = batch
                .persist_intent(&canceled_files, &cancel_docs, frames, &issuer, &approval)
                .unwrap_err();
            assert_eq!(cf_persist.publication, Publication::NotAttempted);
            assert!(matches!(cf_persist.cause, Error::Storage(config::Error::Canceled)));
            assert!(!cancel_dir.join(pending_file::FILE).try_exists().unwrap());
            cancel_docs.close().unwrap();

            let cf_recover = batch
                .recover_intent(&canceled_files, &ctx, &reopened, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(cf_recover.cause, Error::Storage(config::Error::Canceled)));

            let canceled_journal = state::Context::new();
            canceled_journal.cancel();
            let cj_recover = batch
                .recover_intent(&files_ctx, &canceled_journal, &reopened, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(cj_recover.cause, Error::Journal(state::Error::Canceled)));

            // 11. Storage faults: Write, Write+Unlock, Unlock after publish, ReadClose, Read+Unlock.
            let write_fault_dir = make_dir("pending-v2-write-fault");
            let write_fault_docs = Documents::open(&write_fault_dir, uid).unwrap();
            write_fault_docs.fixture_faults(&[FixtureFault::Write]);
            let wf = batch
                .persist_intent(&files_ctx, &write_fault_docs, frames, &issuer, &approval)
                .unwrap_err();
            assert_eq!(wf.publication, Publication::NotAttempted);
            assert!(matches!(wf.cause, Error::Write(_)));
            assert!(wf.cleanup_error().is_none());
            assert!(!write_fault_dir.join(pending_file::FILE).try_exists().unwrap());

            write_fault_docs.fixture_faults(&[FixtureFault::Write, FixtureFault::Unlock]);
            let wfu = batch
                .persist_intent(&files_ctx, &write_fault_docs, frames, &issuer, &approval)
                .unwrap_err();
            assert_eq!(wfu.publication, Publication::NotAttempted);
            assert!(matches!(wfu.cause, Error::Write(_)));
            assert!(wfu.cleanup_error().is_some());
            write_fault_docs.fixture_faults(&[]);
            write_fault_docs.close().unwrap();

            let unlock_fault_dir = make_dir("pending-v2-unlock-fault");
            let unlock_fault_docs = Documents::open(&unlock_fault_dir, uid).unwrap();
            unlock_fault_docs.fixture_faults(&[FixtureFault::Unlock]);
            let uf = batch
                .persist_intent(&files_ctx, &unlock_fault_docs, frames, &issuer, &approval)
                .unwrap_err();
            assert_eq!(uf.publication, Publication::Durable);
            assert!(matches!(uf.cause, Error::Storage(_)));
            assert!(unlock_fault_dir.join(pending_file::FILE).is_file());
            unlock_fault_docs.fixture_faults(&[]);
            assert_eq!(
                batch
                    .recover_intent(&files_ctx, &ctx, &unlock_fault_docs, &wal_path, &issuer)
                    .unwrap(),
                terminal
            );
            unlock_fault_docs.close().unwrap();

            reopened.fixture_faults(&[FixtureFault::ReadClose]);
            let rc = batch
                .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(rc.cause, Error::Read(_)));
            reopened.fixture_faults(&[FixtureFault::Unlock]);
            let ru = batch
                .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(ru.cause, Error::Storage(_)));
            reopened.fixture_faults(&[FixtureFault::ReadClose, FixtureFault::Unlock]);
            let rcu = batch
                .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                .unwrap_err();
            assert!(matches!(rcu.cause, Error::Read(_)));
            assert!(rcu.cleanup_error().is_some());

            // 12. Clean recovery after faults are cleared; single write preserved.
            reopened.fixture_faults(&[]);
            assert_eq!(
                batch
                    .recover_intent(&files_ctx, &ctx, &reopened, &wal_path, &issuer)
                    .unwrap(),
                terminal
            );
            assert_eq!(calls, 1);
            assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
            reopened.close().unwrap();
            journal.close().unwrap();
            writer.close().unwrap();
            return;
        }
        #[cfg(feature = "journal-test-fixtures")]
        if matches!(scenario, Scenario::Confirm) {
            let child = state::JournalFixture::seed(&ctx, authority.clone(), project, &start, &base);
            let saved = batch.encode_intent(frames, &issuer, &approval).unwrap();
            let path = child.path();
            let result = batch.with_reserved_effect(
                &ctx, parent(&live), frames, &approval,
                |h0, pair, _, expected| {
                    calls += 1;
                    child.apply(&ctx, h0, pair, expected)
                },
            ).unwrap();
            result.reservation.unwrap();
            let terminal = result.action.unwrap().unwrap();
            assert!(batch.confirm_intent(&ctx, &path, &saved, &issuer).unwrap() == terminal);

            let at_base = state::JournalFixture::seed(&ctx, authority.clone(), project, &start, &base);
            assert!(matches!(
                batch.confirm_intent(&ctx, &at_base.path(), &saved, &issuer),
                Err(Error::Journal(state::Error::Head))
            ));
            let missing = dir.path().join("missing.sqlite");
            let mut altered = zeroize::Zeroizing::new(saved.to_vec());
            *altered.last_mut().unwrap() ^= 1;
            assert!(matches!(
                batch.confirm_intent(&ctx, &missing, &altered, &issuer),
                Err(Error::Signature(_))
            ));
            assert!(matches!(
                batch.confirm_intent(&ctx, &missing, &saved, &issuer),
                Err(Error::Journal(state::Error::Sqlite(_)))
            ));
            assert!(!missing.try_exists().unwrap());
            let canceled = state::Context::new();
            canceled.cancel();
            assert!(matches!(
                batch.confirm_intent(&canceled, &path, &saved, &issuer),
                Err(Error::Journal(state::Error::Canceled))
            ));
            let link = dir.path().join("alias.sqlite");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(matches!(
                batch.confirm_intent(&ctx, &link, &saved, &issuer),
                Err(Error::Journal(state::Error::Sqlite(_)))
            ));
            assert!(batch.confirm_intent(&ctx, &path, &saved, &issuer).unwrap() == terminal);
            assert_eq!(calls, 1);
            assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
            journal.close().unwrap();
            writer.close().unwrap();
            return;
        }
        #[cfg(feature = "journal-test-fixtures")]
        if matches!(scenario, Scenario::Intent) {
            let child = state::JournalFixture::seed(&ctx, authority.clone(), project, &start, &base);
            let saved = batch.encode_intent(frames, &issuer, &approval).unwrap();
            let valid = batch.restore_intent(&saved, &issuer).unwrap();
            assert!(valid.frames == frames && valid.approval == &approval[..]);
            assert!(batch.restore_intent(b"{}", &issuer).is_err());
            assert!(batch.restore_intent(&saved[..saved.len() - 1], &issuer).is_err());
            let mut oversized = saved.to_vec();
            let prefix = b"swarm-personal-pending-v2\0".len();
            oversized[prefix..prefix + 8].fill(0xff);
            assert!(matches!(batch.restore_intent(&oversized, &issuer), Err(Error::Context)));
            let mut extra = saved.to_vec();
            extra.push(0);
            assert!(matches!(batch.restore_intent(&extra, &issuer), Err(Error::Context)));
            let other = Batch { lot: "another", ..batch };
            assert!(matches!(other.restore_intent(&saved, &issuer), Err(Error::Signature(_))));
            let mut altered = saved.to_vec();
            *altered.last_mut().unwrap() ^= 1;
            assert!(matches!(batch.restore_intent(&altered, &issuer), Err(Error::Signature(_))));
            assert!(matches!(
                batch.encode_intent([frames[1], frames[0]], &issuer, &approval),
                Err(Error::Revoke(_))
            ));
            // Publish only in this private fixture. Close the intent before the effect.
            let file = dir.path().join("intent");
            {
                use std::io::Write;
                let mut out = std::fs::File::create_new(&file).unwrap();
                out.write_all(&saved).unwrap();
                out.sync_all().unwrap();
            }
            std::fs::File::open(dir.path()).unwrap().sync_all().unwrap();
            let operation = state::Context::new();
            let result = batch.with_reserved_effect(
                &operation, parent(&live), valid.frames, valid.approval,
                |h0, pair, h2, expected| {
                    assert!(h2 == &valid.terminal);
                    calls += 1;
                    let head = child.apply(&operation, h0, pair, expected)?;
                    operation.cancel();
                    Ok::<_, state::Error>(head)
                },
            ).unwrap();
            assert!(matches!(result.reservation, Err(state::Error::Canceled)));
            assert!(result.action.unwrap().unwrap() == valid.terminal);
            drop(saved);
            let original = zeroize::Zeroizing::new(std::fs::read(&file).unwrap());
            let restored = batch.restore_intent(&original, &issuer).unwrap();
            assert!(restored.frames == frames && restored.approval == &approval[..]);
            let observed = child.verify_reopen(&ctx, &base, restored.frames, &restored.terminal);
            assert!(observed == restored.terminal);
            assert_eq!(calls, 1);
            assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
            journal.close().unwrap();
            writer.close().unwrap();
            return;
        }
        #[cfg(feature = "journal-test-fixtures")]
        if matches!(scenario, Scenario::Durable) {
            let child = state::JournalFixture::seed(&ctx, authority.clone(), project, &start, &base);
            // A correctly signed grant for a different bootstrap must not
            // consume the real one, even with matching generation and H0.
            let different = personal::Bootstrap {
                proof_commitment: "c".repeat(64),
                ..bootstrap.clone()
            };
            let wrong_batch = Batch { bootstrap: &different, ..batch };
            let other_digest = wrong_batch.commit(&body).unwrap();
            let other_approval = signer.sign(DOMAIN, &other_digest).unwrap().to_bytes();
            let other_path = dir.path().join("other-parent.sqlite");
            let other_writer =
                state::Journal::open_paired(&ctx, &other_path, &public, realm).unwrap();
            let alternate = state::sign_change_paired(
                &owner, realm, &zero, "enroll", batch.grant, &other_digest,
            ).unwrap();
            let other_live = other_writer.apply(&ctx, &zero, &alternate).unwrap();
            let other_parent = EnrollmentParent::open(&ctx, &other_path, enrollment, business, None).unwrap();
            let wrong = wrong_batch.with_reserved_effect(
                &ctx,
                Parent { journal: &other_parent, expected: &other_live, issuer: &issuer },
                frames, &other_approval, |h0, pair, _, expected| child.apply(&ctx, h0, pair, expected),
            ).unwrap();
            assert!(wrong.reservation.is_ok());
            assert!(matches!(wrong.action, Some(Err(state::Error::Context))),
                "a different bootstrap must refuse under the child reservation");
            other_parent.close().unwrap();
            other_writer.close().unwrap();
            let operation = state::Context::new();
            let outcome = batch.with_reserved_effect(
                &operation, parent(&live), frames, &approval, |h0, pair, h2, expected| {
                    assert!(writer.apply(&ctx, &live, &withdrawal).unwrap_err().is_busy());
                    let actual = child.apply(&operation, h0, pair, expected)?;
                    assert!(&actual == h2);
                    operation.cancel();
                    Ok::<_, state::Error>(actual)
                },
            ).unwrap();
            assert!(matches!(outcome.reservation, Err(state::Error::Canceled)));
            let actual = outcome.action.unwrap().unwrap();
            assert_eq!(actual.sequence(), base.sequence() + 2);
            let observed = child.verify_reopen(&ctx, &base, frames, &actual);
            // Synthetic values exercise the comparison, not observer provenance.
            let check = |read, witness| {
                batch.reconcile_terminal(frames, &issuer, &approval, read, witness)
            };
            let observer = SigningKey::from_seeds(&[9; 32], &[10; 32]);
            let observer_pin = pin(&observer);
            // The one-shot owner is distinct from the repeatable pure verifier.
            let issue = || ObservationRequest::issue(&observer_pin, digest, &actual).unwrap();
            let sign = |nonce| observer.sign(
                RECEIPT_DOMAIN, &observation(nonce, &digest, &actual),
            ).unwrap().to_bytes();
            let finish = |request: &mut ObservationRequest<'_>, proof: &[u8]| {
                request.finish(&batch, frames, &issuer, &approval, &observed, proof)
            };
            let (mut first, nonce) = issue();
            let response = sign(&nonce);
            finish(&mut first, &response).unwrap();
            assert!(matches!(finish(&mut first, &response), Err(Error::Spent)));
            // After a valid observation, fail a partial draw. Neither a request
            // nor a challenge may escape. Recover only through a new issuance.
            let cause = getrandom::Error::new_custom(7);
            DRAW_ERROR.with(|slot| assert!(slot.replace(Some(cause)).is_none()));
            let refusal = match ObservationRequest::issue(&observer_pin, digest, &actual) {
                Err(error) => error,
                Ok(_) => panic!("challenge issued after random failure"),
            };
            assert!(matches!(&refusal, Error::Random(e) if *e == cause));
            assert_eq!(
                std::error::Error::source(&refusal)
                    .and_then(|e| e.downcast_ref::<getrandom::Error>()),
                Some(&cause),
            );
            assert_eq!(refusal.to_string(), "observation challenge unavailable");
            DRAW_ERROR.with(|slot| assert!(slot.get().is_none()));
            let (mut recovered, next) = issue();
            finish(&mut recovered, &sign(&next)).unwrap();
            let (mut second, fresh) = issue();
            assert_ne!(nonce, fresh);
            assert!(matches!(finish(&mut second, &response), Err(Error::Signature(_))));
            assert!(matches!(finish(&mut second, &sign(&fresh)), Err(Error::Spent)));
            let (mut recovery, renewed) = issue();
            finish(&mut recovery, &sign(&renewed)).unwrap();
            let challenge = [11; 32];
            let message = observation(&challenge, &digest, &actual);
            let proof = observer.sign(RECEIPT_DOMAIN, &message).unwrap().to_bytes();
            let witness = Witness {
                observer: &observer_pin, challenge: &challenge, bound: &digest,
                head: &actual, signature: &proof,
            };
            let matching = Some(witness);
            check(&observed, matching).unwrap();
            assert!(matches!(check(&observed, None), Err(Error::Context)));
            assert!(matches!(check(&base, matching), Err(Error::Context)));
            assert!(matches!(check(&observed, Some(Witness { head: &base, ..witness })), Err(Error::Context)));
            assert!(matches!(check(&observed, Some(Witness { bound: &other_digest, ..witness })), Err(Error::Context)));
            let old = [12; 32];
            assert!(matches!(check(&observed, Some(Witness { challenge: &old, ..witness })),
                Err(Error::Signature(_))));
            for index in [0, ED25519_SIGNATURE_BYTES] {
                let mut damaged = proof.clone();
                damaged[index] ^= 1;
                assert!(matches!(batch.reconcile_terminal(frames, &issuer, &approval, &observed, Some(Witness { signature: &damaged, ..witness })),
                    Err(Error::Signature(_))));
            }
            for overlap in [
                SigningKey::from_seeds(&[1; 32], &[13; 32]),
                SigningKey::from_seeds(&[14; 32], &[4; 32]),
            ] {
                let reused = pin(&overlap);
                let signed = overlap.sign(RECEIPT_DOMAIN, &message).unwrap().to_bytes();
                assert!(matches!(batch.reconcile_terminal(
                    frames, &issuer, &approval, &observed,
                    Some(Witness { observer: &reused, signature: &signed, ..witness }),
                ), Err(Error::Context)));
            }
            assert!(batch.reconcile_terminal(
                [frames[1], frames[0]], &issuer, &approval, &observed, matching,
            ).is_err());
            check(&observed, matching).unwrap();
            assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
            return;
        }
        assert!(matches!(scenario, Scenario::Probe));
        let ok = batch.with_reserved_effect(&ctx, parent(&live), frames, &approval, |h0, pair, h2, _| {
            assert!(h0 == &base && pair == frames && h2.sequence() == base.sequence() + 2);
            assert!(writer.apply(&ctx, &live, &withdrawal).unwrap_err().is_busy());
            calls += 1;
            Ok::<_, ()>(())
        }).unwrap();
        assert!(ok.reservation.is_ok() && matches!(ok.action, Some(Ok(()))));
        let reject = |_: &current::Head, _: [&[u8]; 2], _: &current::Head, _: &[u8]| -> Result<(), ()> {
            panic!("unexpected effect")
        };
        let stale = batch.with_reserved_effect(&ctx, parent(&zero), frames, &approval, reject).unwrap();
        assert!(matches!(stale.reservation, Err(state::Error::Head)) && stale.action.is_none());
        let other = Batch { lot: "another", ..batch };
        let different = signer.sign(DOMAIN, &other.commit(&body).unwrap()).unwrap().to_bytes();
        let wrong = other.with_reserved_effect(&ctx, parent(&live), frames, &different, reject).unwrap();
        assert!(matches!(wrong.reservation, Err(state::Error::Context)) && wrong.action.is_none());
        let late = state::Context::new();
        let uncertain = batch.with_reserved_effect(&late, parent(&live), frames, &approval, |_, _, _, _| {
            late.cancel();
            Err::<(), _>("uncertain")
        }).unwrap();
        assert!(matches!(uncertain.reservation, Err(state::Error::Canceled)));
        assert!(matches!(uncertain.action, Some(Err("uncertain"))));
        assert_eq!(writer.snapshot(&ctx).unwrap().0, live);
        let revoked = writer.apply(&ctx, &live, &withdrawal).unwrap();
        let denied = batch.with_reserved_effect(&ctx, parent(&revoked), frames, &approval, reject).unwrap();
        assert!(matches!(denied.reservation, Err(state::Error::Revoked)) && denied.action.is_none());
        assert_eq!(writer.snapshot(&ctx).unwrap().0, revoked);
        assert_eq!(calls, 1);
        journal.close().unwrap();
        writer.close().unwrap();
    }

    /// Reuse a verified control for every fault. Rechecking originals predicts
    /// the same H2 without preparing new credentials or requesting another effect.
    #[test]
    fn private_pair_binding_and_readback() {
        let journal = SigningKey::from_seeds(&[1; 32], &[2; 32]);
        let signer = SigningKey::from_seeds(&[3; 32], &[4; 32]);
        let authority = pin(&journal);
        let issuer = pin(&signer);
        let project = [5; 32];
        let (bootstrap, mut record) = account();
        let body = credentials::encode(&record).unwrap();
        let genesis = current::Head::genesis();
        let start = current::sign_change(
            &journal, &authority, project, &genesis, "enroll", personal::BOOTSTRAP_ID,
            &personal::encode_bootstrap(&bootstrap).unwrap(),
        ).unwrap();
        let base = current::verify_change(&start, &authority, project, &genesis)
            .unwrap().next_head();
        let batch = Batch {
            project, authority: &authority, grant: "grant", generation: 3,
            lot: "lot", base: &base, bootstrap: &bootstrap,
        };
        let digest = batch.commit(&body).unwrap();
        let approval = signer.sign(DOMAIN, &digest).unwrap().to_bytes();
        batch.verify_commitment(&body, &issuer, &approval).unwrap();
        let revoke = current::sign_change(
            &journal, &authority, project, &base, "revoke", personal::BOOTSTRAP_ID, b"",
        ).unwrap();
        let middle = current::verify_change(&revoke, &authority, project, &base)
            .unwrap().next_head();
        let enroll_at = |head: &current::Head, bytes: &[u8]| {
            current::sign_change(
                &journal, &authority, project, head, "enroll", personal::ACCOUNT_ID, bytes,
            ).unwrap()
        };
        let enroll = enroll_at(&middle, &body);
        let check = |r: &[u8], e: &[u8], sig: &[u8]| batch.verify_pair(r, e, &issuer, sig);
        let end = check(&revoke, &enroll, &approval).unwrap();
        assert_eq!(end.sequence(), base.sequence() + 2);

        // Keep both frames and the approval intact. Never print private digests.
        let swapped = personal::Bootstrap {
            proof_commitment: "c".repeat(64),
            ..bootstrap.clone()
        };
        let changed = Batch { bootstrap: &swapped, ..batch };
        assert!(changed.commit(&body).unwrap() != digest);
        assert!(matches!(
            changed.verify_pair(&revoke, &enroll, &issuer, &approval),
            Err(Error::Signature(hybrid::Error::SignatureInvalid))
        ));
        assert!(check(&revoke, &enroll, &approval).unwrap() == end);

        for index in [0, ED25519_SIGNATURE_BYTES] {
            let mut bad = approval.clone();
            bad[index] ^= 1;
            assert!(matches!(check(&revoke, &enroll, &bad), Err(Error::Signature(_))));
            assert!(matches!(check(&corrupt(&revoke, index), &enroll, &approval),
                Err(Error::Revoke(current::Error::Crypto(_)))));
            assert!(matches!(check(&revoke, &corrupt(&enroll, index), &approval),
                Err(Error::Enroll(current::Error::Crypto(_)))));
        }
        assert!(matches!(check(&revoke, &enroll, &approval[..ED25519_SIGNATURE_BYTES]),
            Err(Error::Signature(_))));
        let legacy = signer.sign(b"swarm-enrollment-signing-grant-v1\0", &digest)
            .unwrap().to_bytes();
        assert!(matches!(check(&revoke, &enroll, &legacy), Err(Error::Signature(_))));
        assert!(batch.verify_commitment(&body, &authority, &approval).is_err());
        assert!(check(&enroll, &revoke, &approval).is_err());
        assert!(matches!(check(&revoke, &enroll_at(&base, &body), &approval),
            Err(Error::Enroll(_))));
        let other = current::sign_change(
            &journal, &authority, project, &base, "revoke", personal::ACCOUNT_ID, b"",
        ).unwrap();
        assert!(matches!(check(&other, &enroll, &approval), Err(Error::Context)));
        let other_authority = pin(&SigningKey::from_seeds(&[15; 32], &[16; 32]));
        for changed in [
            Batch { grant: "other", ..batch },
            Batch { generation: 4, ..batch },
            Batch { lot: "other", ..batch },
            Batch { base: &middle, ..batch },
            Batch { project: [8; 32], ..batch },
            Batch { authority: &other_authority, ..batch },
        ] {
            assert!(matches!(changed.verify_commitment(&body, &issuer, &approval),
                Err(Error::Signature(_))));
        }
        // Partial Ed25519 or ML-DSA-65 overlap between journal authority and issuer refuses Context
        // even when the signature itself is cryptographically valid.
        for overlapping in [
            SigningKey::from_seeds(&[1; 32], &[17; 32]),
            SigningKey::from_seeds(&[18; 32], &[2; 32]),
            SigningKey::from_seeds(&[1; 32], &[2; 32]),
        ] {
            let bad_issuer = pin(&overlapping);
            let bad_approval = overlapping.sign(DOMAIN, &digest).unwrap().to_bytes();
            assert!(matches!(
                batch.verify_commitment(&body, &bad_issuer, &bad_approval),
                Err(Error::Context)
            ));
        }
        let full = current::Head::new(i64::MAX - 1, base.digest()).unwrap();
        assert!(matches!((Batch { base: &full, ..batch }).commit(&body), Err(Error::Context)));
        let mut noncanonical = body.clone();
        noncanonical.push(b' ');
        assert!(matches!(batch.commit(&noncanonical), Err(Error::Credential(_))));
        let salt = std::mem::replace(&mut record.salt, B64.encode([9; 32]));
        let replaced = credentials::encode(&record).unwrap();
        assert!(matches!(check(&revoke, &enroll_at(&middle, &replaced), &approval),
            Err(Error::Signature(_))));
        record.salt = salt;
        record.derived = B64.encode([10; 32]);
        assert!(matches!(batch.verify_commitment(
            &credentials::encode(&record).unwrap(), &issuer, &approval
        ), Err(Error::Signature(_))));
        record.generation += 1;
        assert!(matches!(batch.commit(&credentials::encode(&record).unwrap()), Err(Error::Context)));
        assert_eq!(check(&revoke, &enroll, &approval).unwrap(), end);
    }
}
