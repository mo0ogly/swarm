//! Isolated C07 hybrid enrollment coordinator composing v5 startup inputs,
//! dedicated `EnrollmentParent`, protected `Documents` (`personal-pending-v2.bin`)
//! and `CurrentJournal` v2 WAL. No production CLI, `PersonalLifecycle` cutover,
//! external freshness witness or PRE-02 operational authority is implied.
use super::{
    commitment::{self, Batch, EnrollmentParent, JournalPin, ObservationRequest, Parent},
    declaration::{HybridStartupInputs, PreparedHybridStartup},
};
use crate::personal;
use std::{error::Error as StdError, fmt};
use swarm_enrollment_config::{
    self as config,
    store::{
        self,
        documents::{Documents, Publication},
    },
};
use swarm_enrollment_state::{self as state, current, CurrentJournal};

/// Observed journal-application phase, kept strictly separate from on-disk
/// `personal-pending-v2.bin` publication. `NotAttempted` is reported ONLY when
/// the enrollment-parent reservation refused before entering the child write.
/// Any error from `replace_active` is recorded as `Unknown`, never `NotAttempted`.
#[derive(Clone, PartialEq, Eq)]
pub enum JournalOutcome {
    NotAttempted,
    Unknown,
    Acknowledged(current::Head),
}

impl fmt::Debug for JournalOutcome {
    /// Fixed phase label only; omits head digests from ordinary diagnostics.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAttempted => "NotAttempted",
            Self::Unknown => "Unknown",
            Self::Acknowledged(_) => "Acknowledged",
        })
    }
}

/// Separate observable effects preserved across both success and every error.
/// A `Durable` intent never implies a journal write, and `Acknowledged` never
/// proves independent external freshness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub intent: Publication,
    pub journal: JournalOutcome,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            intent: Publication::NotAttempted,
            journal: JournalOutcome::NotAttempted,
        }
    }
}

/// Successful single enrollment outcome carrying observed `H2` and effect phases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnrollReceipt {
    pub head: current::Head,
    pub progress: Progress,
}

/// Typed primary open refusal plus independent close causes of any resources
/// already acquired before failure. Ordinary formatting omits paths and keys.
pub struct OpenError {
    pub cause: OpenCause,
    pub parent_close: Option<state::Error>,
    pub documents_close: Option<config::Error>,
}

/// Primary open refusal branch.
pub enum OpenCause {
    Parent(state::Error),
    Documents(config::Error),
    Journal(state::Error),
}

impl fmt::Display for OpenCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Parent(_) => "hybrid coordinator parent open refused",
            Self::Documents(_) => "hybrid coordinator pending-v2 store open refused",
            Self::Journal(_) => "hybrid coordinator personal journal open refused",
        })
    }
}

impl fmt::Debug for OpenCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for OpenCause {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Parent(e) | Self::Journal(e) => Some(e),
            Self::Documents(e) => Some(e),
        }
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.cause)
    }
}

impl fmt::Debug for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for OpenError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// Independent close outcomes across all three owned resources. Dropping the
/// coordinator always zeroizes the private hybrid signer regardless of errors.
pub struct CloseError {
    pub personal_journal: Option<state::Error>,
    pub documents: Option<config::Error>,
    pub parent: Option<state::Error>,
}

impl fmt::Display for CloseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("hybrid coordinator close refused")
    }
}

impl fmt::Debug for CloseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for CloseError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        if let Some(e) = &self.personal_journal {
            Some(e)
        } else if let Some(e) = &self.documents {
            Some(e)
        } else if let Some(e) = &self.parent {
            Some(e)
        } else {
            None
        }
    }
}

/// Primary enrollment refusal branch, preserving exact typed underlying errors.
pub enum EnrollCause {
    Commitment(commitment::Error),
    Sign(current::Error),
    Reservation(state::Error),
    Journal(state::Error),
}

impl fmt::Display for EnrollCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Commitment(e) => write!(f, "{e}"),
            Self::Sign(_) => f.write_str("hybrid personal frame signing refused"),
            Self::Reservation(_) => f.write_str("enrollment parent reservation refused"),
            Self::Journal(_) => f.write_str("hybrid personal journal write refused"),
        }
    }
}

impl fmt::Debug for EnrollCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for EnrollCause {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Commitment(e) => Some(e),
            Self::Sign(e) => Some(e),
            Self::Reservation(e) | Self::Journal(e) => Some(e),
        }
    }
}

/// Enrollment refusal carrying observed `Progress`, primary `cause`, and any
/// independent secondary file-release or parent-reservation failure.
pub struct EnrollError {
    pub progress: Progress,
    pub cause: EnrollCause,
    pub file_cleanup: Option<config::Error>,
    pub reservation_cleanup: Option<state::Error>,
}

impl fmt::Display for EnrollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "hybrid enrollment refused ({:?}, {:?}): {}",
            self.progress.intent, self.progress.journal, self.cause
        )
    }
}

impl fmt::Debug for EnrollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for EnrollError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// Recovery refusal preserving commitment/storage/WAL cause and any independent
/// file-reservation release error without implying absence of prior writes.
pub struct RecoverError {
    pub cause: commitment::Error,
    pub cleanup: Option<config::Error>,
}

impl fmt::Display for RecoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "hybrid enrollment recovery refused: {}", self.cause)
    }
}

impl fmt::Debug for RecoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for RecoverError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// One-shot verifier-side challenge owner for an independent hybrid observer.
/// Non-Clone, non-Serialize and redacted in `Debug`. Consumed on the first
/// `verify_observation` call (success or failure) so a challenge can never be
/// replayed or probed twice. Does not establish physical observer independence.
pub struct ObserverChallenge<'a>(ObservationRequest<'a>);

impl fmt::Debug for ObserverChallenge<'_> {
    /// Fixed redacted label; omits challenge bytes, commitment digest and head.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ObserverChallenge { <one-shot> }")
    }
}

/// Owned isolated C07 hybrid enrollment coordinator.
///
/// Holds the validated v5 `PreparedHybridStartup` (inputs + zeroizing hybrid
/// signing snapshot), the dedicated `EnrollmentParent` journal handle, the
/// protected `Documents` directory for `personal-pending-v2.bin` and the
/// existing v2 `CurrentJournal` WAL handle. Never holds the `Documents` lock
/// while writing SQLite, never falls back to v1/v3 and never retries writes.
pub struct HybridEnrollmentCoordinator {
    startup: PreparedHybridStartup,
    parent: EnrollmentParent,
    documents: Documents,
    personal_journal: CurrentJournal,
}

impl fmt::Debug for HybridEnrollmentCoordinator {
    /// Fixed redacted representation; omits keys, paths, digests and identities.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridEnrollmentCoordinator { <private> }")
    }
}

impl HybridEnrollmentCoordinator {
    /// Open the three pre-existing storage resources declared by `startup`:
    /// 1) dedicated `EnrollmentParent` (rejecting overlap with business or
    ///    optional Trust parent pins), 2) `Documents` store for `pending-v2`,
    /// 3) existing v2 `CurrentJournal` WAL. On any failure, closes already
    /// acquired handles explicitly, drops/zeroizes `startup` and retains all
    /// close errors. Creates no file, journal or account.
    pub fn open(
        ctx: &state::Context,
        startup: PreparedHybridStartup,
        trust_pin: Option<([u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES], [u8; 32])>,
    ) -> Result<Self, OpenError> {
        let inputs = startup.inputs();
        let enrollment_pin = JournalPin {
            key: inputs.parent_key(),
            project: inputs.parent_project(),
        };
        let business_pin = JournalPin {
            key: inputs.business_key(),
            project: inputs.business_project(),
        };
        let trust = trust_pin.map(|(key, project)| JournalPin { key, project });

        let parent = EnrollmentParent::open(
            ctx,
            inputs.parent_journal_path(),
            enrollment_pin,
            business_pin,
            trust,
        )
        .map_err(|e| OpenError {
            cause: OpenCause::Parent(e),
            parent_close: None,
            documents_close: None,
        })?;

        let documents = match Documents::open(inputs.pending_directory(), inputs.service_uid()) {
            Ok(docs) => docs,
            Err(cause) => {
                let parent_close = parent.close().err();
                return Err(OpenError {
                    cause: OpenCause::Documents(cause),
                    parent_close,
                    documents_close: None,
                });
            }
        };

        let personal_journal = match CurrentJournal::open(
            ctx,
            inputs.personal_journal_path(),
            inputs.personal_authority().clone(),
            inputs.personal_project(),
        ) {
            Ok(journal) => journal,
            Err(cause) => {
                let documents_close = documents.close().err();
                let parent_close = parent.close().err();
                return Err(OpenError {
                    cause: OpenCause::Journal(cause),
                    parent_close,
                    documents_close,
                });
            }
        };

        Ok(Self {
            startup,
            parent,
            documents,
            personal_journal,
        })
    }

    /// Borrow the independently validated v5 startup inputs.
    pub fn inputs(&self) -> &HybridStartupInputs {
        self.startup.inputs()
    }

    /// Verify bootstrap identity against pinned v5 startup expectations and
    /// construct the C07 `Batch` context. Pure: no IO or mutation.
    fn batch<'a>(
        &'a self,
        bootstrap: &'a personal::Bootstrap,
        lot: &'a str,
    ) -> Result<Batch<'a>, commitment::Error> {
        let inputs = self.startup.inputs();
        let expected = inputs.expected();
        if bootstrap.installation_digest != expected.installation_digest
            || bootstrap.principal != expected.principal
            || bootstrap.generation != expected.generation
        {
            return Err(commitment::Error::Context);
        }
        Ok(Batch {
            project: inputs.personal_project(),
            authority: inputs.personal_authority(),
            grant: inputs.grant_id(),
            generation: inputs.grant_generation(),
            lot,
            base: inputs.bootstrap_head(),
            bootstrap,
        })
    }

    /// Perform one C07 hybrid enrollment:
    /// 1) verify `bootstrap`, canonical `account_body` and detached hybrid
    ///    `detached_approval` against pinned v5 inputs before signing or IO;
    /// 2) sign the ordered `[revoke, enroll]` v2 frames once and verify them;
    /// 3) atomically publish `personal-pending-v2.bin` (`NOREPLACE`, `0600`,
    ///    file+dir `fsync`) and finish the directory lock BEFORE touching SQLite;
    /// 4) under the dedicated `EnrollmentParent` write lock, atomically apply
    ///    `replace_active` on the retained v2 WAL.
    ///
    /// Existing `personal-pending-v2.bin` refuses `Exists` without overwriting
    /// or writing SQLite; callers must use `recover_committed` instead of
    /// re-enrolling. Never retries, never falls back to v1/v3, and preserves
    /// `Progress` plus primary and secondary cleanup causes on every error.
    pub fn enroll_once(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        bootstrap: &personal::Bootstrap,
        lot: &str,
        account_body: &[u8],
        detached_approval: &[u8],
    ) -> Result<EnrollReceipt, EnrollError> {
        let mut progress = Progress::default();
        let inputs = self.startup.inputs();
        let batch = self.batch(bootstrap, lot).map_err(|e| EnrollError {
            progress: progress.clone(),
            cause: EnrollCause::Commitment(e),
            file_cleanup: None,
            reservation_cleanup: None,
        })?;

        batch
            .verify_commitment(account_body, inputs.issuer_authority(), detached_approval)
            .map_err(|e| EnrollError {
                progress: progress.clone(),
                cause: EnrollCause::Commitment(e),
                file_cleanup: None,
                reservation_cleanup: None,
            })?;

        let signing_key = self.startup.signer().signing_key();
        let revoke = current::sign_change(
            signing_key,
            inputs.personal_authority(),
            inputs.personal_project(),
            inputs.bootstrap_head(),
            "revoke",
            personal::BOOTSTRAP_ID,
            b"",
        )
        .map_err(|e| EnrollError {
            progress: progress.clone(),
            cause: EnrollCause::Sign(e),
            file_cleanup: None,
            reservation_cleanup: None,
        })?;
        let middle = current::verify_change(
            &revoke,
            inputs.personal_authority(),
            inputs.personal_project(),
            inputs.bootstrap_head(),
        )
        .map_err(|e| EnrollError {
            progress: progress.clone(),
            cause: EnrollCause::Sign(e),
            file_cleanup: None,
            reservation_cleanup: None,
        })?
        .next_head();
        let enroll = current::sign_change(
            signing_key,
            inputs.personal_authority(),
            inputs.personal_project(),
            &middle,
            "enroll",
            personal::ACCOUNT_ID,
            account_body,
        )
        .map_err(|e| EnrollError {
            progress: progress.clone(),
            cause: EnrollCause::Sign(e),
            file_cleanup: None,
            reservation_cleanup: None,
        })?;
        let frames = [revoke.as_slice(), enroll.as_slice()];

        batch
            .verify_pair(
                frames[0],
                frames[1],
                inputs.issuer_authority(),
                detached_approval,
            )
            .map_err(|e| EnrollError {
                progress: progress.clone(),
                cause: EnrollCause::Commitment(e),
                file_cleanup: None,
                reservation_cleanup: None,
            })?;

        match batch.persist_intent(
            files_ctx,
            &self.documents,
            frames,
            inputs.issuer_authority(),
            detached_approval,
        ) {
            Ok(publication) => progress.intent = publication,
            Err(err) => {
                progress.intent = err.publication;
                return Err(EnrollError {
                    progress,
                    cause: EnrollCause::Commitment(err.cause),
                    file_cleanup: err.cleanup,
                    reservation_cleanup: None,
                });
            }
        }

        self.apply_reserved_pair(journal_ctx, &batch, frames, detached_approval, progress)
    }

    /// Apply one verified original pair under the dedicated `EnrollmentParent`
    /// reservation, preserving `Progress { intent, journal }` and any secondary
    /// reservation cleanup error across all outcomes.
    fn apply_reserved_pair(
        &self,
        journal_ctx: &state::Context,
        batch: &Batch<'_>,
        frames: [&[u8]; 2],
        detached_approval: &[u8],
        mut progress: Progress,
    ) -> Result<EnrollReceipt, EnrollError> {
        let inputs = self.startup.inputs();
        let parent = Parent {
            journal: &self.parent,
            expected: inputs.parent_head(),
            issuer: inputs.issuer_authority(),
        };
        let outcome = batch
            .with_reserved_effect(
                journal_ctx,
                parent,
                frames,
                detached_approval,
                |h0, pair, _h2, expected_bootstrap| {
                    self.personal_journal
                        .replace_active(journal_ctx, h0, pair, expected_bootstrap)
                },
            )
            .map_err(|e| EnrollError {
                progress: progress.clone(),
                cause: EnrollCause::Commitment(e),
                file_cleanup: None,
                reservation_cleanup: None,
            })?;

        match (outcome.action, outcome.reservation) {
            (Some(Ok(head)), Ok(())) => {
                progress.journal = JournalOutcome::Acknowledged(head.clone());
                Ok(EnrollReceipt { head, progress })
            }
            (Some(Ok(head)), Err(res_err)) => {
                progress.journal = JournalOutcome::Acknowledged(head);
                Err(EnrollError {
                    progress,
                    cause: EnrollCause::Reservation(res_err),
                    file_cleanup: None,
                    reservation_cleanup: None,
                })
            }
            (Some(Err(journal_err)), Ok(())) => {
                progress.journal = JournalOutcome::Unknown;
                Err(EnrollError {
                    progress,
                    cause: EnrollCause::Journal(journal_err),
                    file_cleanup: None,
                    reservation_cleanup: None,
                })
            }
            (Some(Err(journal_err)), Err(res_err)) => {
                progress.journal = JournalOutcome::Unknown;
                Err(EnrollError {
                    progress,
                    cause: EnrollCause::Journal(journal_err),
                    file_cleanup: None,
                    reservation_cleanup: Some(res_err),
                })
            }
            (None, Err(res_err)) => Err(EnrollError {
                progress,
                cause: EnrollCause::Reservation(res_err),
                file_cleanup: None,
                reservation_cleanup: None,
            }),
            (None, Ok(())) => Err(EnrollError {
                progress,
                cause: EnrollCause::Commitment(commitment::Error::Context),
                file_cleanup: None,
                reservation_cleanup: None,
            }),
        }
    }

    /// Explicitly resume a previously published `personal-pending-v2.bin` intent
    /// when `enroll_once` left the personal WAL at `H0` (e.g., transient SQLite
    /// `Busy` contention or post-publish `Unlock` refusal).
    ///
    /// Never runs automatically, never re-signs, and never rewrites
    /// `personal-pending-v2.bin`. Durably reads the saved intent into zeroizing
    /// memory, releases the `Documents` lock BEFORE touching SQLite, re-verifies
    /// both original frames and the detached hybrid approval against v5 pins,
    /// confirms whether the WAL is already at exact `H2` (returning idempotently
    /// with zero writes if so), and otherwise applies the exact saved original
    /// pair under the live `EnrollmentParent` reservation. Refuses revoked or
    /// stale parent grants before writing the WAL.
    pub fn resume_pending(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        bootstrap: &personal::Bootstrap,
        lot: &str,
    ) -> Result<EnrollReceipt, EnrollError> {
        let mut progress = Progress::default();
        let batch = self.batch(bootstrap, lot).map_err(|cause| EnrollError {
            progress: progress.clone(),
            cause: EnrollCause::Commitment(cause),
            file_cleanup: None,
            reservation_cleanup: None,
        })?;
        let raw = Batch::read_intent_durable(files_ctx, &self.documents).map_err(|err| {
            if err.observed_durable {
                progress.intent = Publication::Durable;
            }
            EnrollError {
                progress: progress.clone(),
                cause: EnrollCause::Commitment(err.cause),
                file_cleanup: err.cleanup,
                reservation_cleanup: None,
            }
        })?;
        progress.intent = Publication::Durable;

        let inputs = self.startup.inputs();
        let saved = batch
            .restore_intent(raw.as_bytes(), inputs.issuer_authority())
            .map_err(|cause| EnrollError {
                progress: progress.clone(),
                cause: EnrollCause::Commitment(cause),
                file_cleanup: None,
                reservation_cleanup: None,
            })?;

        match batch.confirm_intent(
            journal_ctx,
            inputs.personal_journal_path(),
            raw.as_bytes(),
            inputs.issuer_authority(),
        ) {
            Ok(head) => {
                progress.journal = JournalOutcome::Acknowledged(head.clone());
                return Ok(EnrollReceipt { head, progress });
            }
            Err(commitment::Error::Journal(state::Error::Head)) => {
                // WAL has not reached H2 yet (expected H0); proceed under parent lock.
            }
            Err(cause) => {
                return Err(EnrollError {
                    progress,
                    cause: EnrollCause::Commitment(cause),
                    file_cleanup: None,
                    reservation_cleanup: None,
                });
            }
        }

        self.apply_reserved_pair(journal_ctx, &batch, saved.frames, saved.approval, progress)
    }

    /// Durably read `personal-pending-v2.bin`, finish the file reservation
    /// before opening the read-only SQLite WAL snapshot, re-verify the pair
    /// and detached approval against v5 pins and confirm exact `H2`.
    /// Never signs, appends or retries. Returns only local WAL observation of
    /// `H2`, never external freshness or PRE-02 operational rights.
    pub fn recover_committed(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        bootstrap: &personal::Bootstrap,
        lot: &str,
    ) -> Result<current::Head, RecoverError> {
        let batch = self.batch(bootstrap, lot).map_err(|cause| RecoverError {
            cause,
            cleanup: None,
        })?;
        let inputs = self.startup.inputs();
        batch
            .recover_intent(
                files_ctx,
                journal_ctx,
                &self.documents,
                inputs.personal_journal_path(),
                inputs.issuer_authority(),
            )
            .map_err(|err| RecoverError {
                cause: err.cause,
                cleanup: err.cleanup,
            })
    }

    /// Issue a one-shot 32-byte OS challenge bound to the durably read
    /// `personal-pending-v2.bin` commitment `C` and locally confirmed WAL head
    /// `H2`. Rejects any observer sharing its Ed25519 or ML-DSA-65 key half
    /// with the personal journal authority or detached approval issuer, and
    /// refuses OS randomness errors without fallback. Never writes or signs.
    pub fn issue_observation<'a>(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        bootstrap: &personal::Bootstrap,
        lot: &str,
        observer: &'a current::Authority,
    ) -> Result<(ObserverChallenge<'a>, [u8; 32]), RecoverError> {
        let batch = self.batch(bootstrap, lot).map_err(|cause| RecoverError {
            cause,
            cleanup: None,
        })?;
        let inputs = self.startup.inputs();
        let public = observer.public_bytes();
        let (ed, ml) = public.split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
        for key in [inputs.parent_key(), inputs.business_key()] {
            let (other_ed, other_ml) = key.split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
            if ed == other_ed || ml == other_ml {
                return Err(RecoverError {
                    cause: commitment::Error::Context,
                    cleanup: None,
                });
            }
        }
        let (request, nonce) = batch
            .issue_observed_intent(
                files_ctx,
                journal_ctx,
                &self.documents,
                inputs.personal_journal_path(),
                inputs.issuer_authority(),
                observer,
            )
            .map_err(|err| RecoverError {
                cause: err.cause,
                cleanup: err.cleanup,
            })?;
        Ok((ObserverChallenge(request), nonce))
    }

    /// Consume `challenge` once and verify an external hybrid observer receipt
    /// (`Ed25519 + ML-DSA-65` under `swarm-personal-observed-v1`) against the
    /// durably read `personal-pending-v2.bin` originals and read-only WAL `H2`.
    /// Already spent challenges fail immediately with `Error::Spent` before IO.
    /// Never writes, signs or retries; physical observer separation stays PRE-02.
    pub fn verify_observation(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        bootstrap: &personal::Bootstrap,
        lot: &str,
        challenge: &mut ObserverChallenge<'_>,
        witness_signature: &[u8],
    ) -> Result<current::Head, RecoverError> {
        if !challenge.0.has_pending() {
            return Err(RecoverError {
                cause: commitment::Error::Spent,
                cleanup: None,
            });
        }
        let batch = match self.batch(bootstrap, lot) {
            Ok(batch) => batch,
            Err(cause) => {
                challenge.0.consume();
                return Err(RecoverError {
                    cause,
                    cleanup: None,
                });
            }
        };
        let inputs = self.startup.inputs();
        batch
            .verify_observed_intent(
                files_ctx,
                journal_ctx,
                &self.documents,
                inputs.personal_journal_path(),
                inputs.issuer_authority(),
                &mut challenge.0,
                witness_signature,
            )
            .map_err(|err| RecoverError {
                cause: err.cause,
                cleanup: err.cleanup,
            })
    }

    /// Explicitly close all three owned storage handles, dropping and zeroizing
    /// the hybrid signing snapshot regardless of close errors.
    pub fn close(mut self) -> Result<(), CloseError> {
        let personal_journal = self.personal_journal.close().err();
        let documents = self.documents.close().err();
        let parent = self.parent.close().err();
        drop(self);
        if personal_journal.is_some() || documents.is_some() || parent.is_some() {
            return Err(CloseError {
                personal_journal,
                documents,
                parent,
            });
        }
        Ok(())
    }

    #[cfg(all(test, feature = "journal-test-fixtures"))]
    fn fixture_document_faults(&self, faults: &[store::FixtureFault]) {
        self.documents.fixture_faults(faults);
    }
}

#[cfg(all(test, feature = "journal-test-fixtures"))]
mod tests {
    use super::*;
    use crate::{
        authenticated_startup::hybrid::{commitment::DOMAIN, declaration::load_hybrid_startup},
        credentials,
    };
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
    use sha2::{Digest, Sha256};
    use std::{
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
    };
    use swarm_enrollment_bootstrap::{
        encode_hybrid_authenticated, ControlDocument, Document, EnrollmentParentDeclaration,
        HybridAuthenticatedDocument, HybridHead, HybridPersonalDeclaration,
    };
    use swarm_enrollment_config::{AuthorityPin, Pins};
    use swarm_enrollment_state::{Head, Journal};
    use swarm_hybrid_signature::SigningKey as HybridSigningKey;
    use swarm_identity_contract::{Principal, Scope};

    fn write_0600(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn mkdir_0700(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        p
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn test_account() -> (personal::Bootstrap, Vec<u8>) {
        let principal = Principal {
            id: "operator-1".into(),
            kind: "human".into(),
            issuer: "urn:swarm:test-issuer".into(),
            subject: "operator-1".into(),
        };
        let parameters = credentials::Parameters {
            memory_kib: 8,
            passes: 1,
            parallelism: 1,
        };
        let bootstrap = personal::Bootstrap {
            schema_version: 1,
            installation_digest: "a".repeat(64),
            principal: principal.clone(),
            generation: 1,
            proof_commitment: "b".repeat(64),
            parameters,
        };
        let record = credentials::Record {
            schema_version: 1,
            algorithm: "argon2id-v19".into(),
            installation_digest: "a".repeat(64),
            principal,
            generation: 1,
            parameters,
            salt: B64.encode([7u8; 32]),
            derived: B64.encode([8u8; 32]),
        };
        let body = credentials::encode(&record).unwrap();
        (bootstrap, body)
    }

    struct Bench {
        _root: tempfile::TempDir,
        decl_path: PathBuf,
        decl_pin: String,
        ed_seed_path: PathBuf,
        ml_seed_path: PathBuf,
        pending_dir: PathBuf,
        parent_writer: Journal,
        parent_owner: swarm_hybrid_signature::SigningKey,
        parent_project: [u8; 32],
        parent_live: Head,
        bootstrap: personal::Bootstrap,
        account_body: Vec<u8>,
        approval: Vec<u8>,
        lot: &'static str,
        grant_id: &'static str,
        _child_guard: state::JournalFixture,
    }

    fn build_bench(ctx: &state::Context, name: &str) -> Bench {
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let uid = rustix::process::geteuid().as_raw();
        let base_dir = mkdir_0700(root.path(), name);

        let decl_dir = mkdir_0700(&base_dir, "decl");
        let cfg_dir = mkdir_0700(&base_dir, "cfg");
        let witness_dir = mkdir_0700(&base_dir, "witness");
        let biz_dir = mkdir_0700(&base_dir, "business");
        let parent_dir = mkdir_0700(&base_dir, "enrollment-parent");
        let pending_dir = mkdir_0700(&base_dir, "pending-v2");
        let personal_dir = mkdir_0700(&base_dir, "personal-v2");
        let seed_dir = mkdir_0700(&base_dir, "seeds");

        let ed_seed = [0x11u8; 32];
        let ml_seed = [0x22u8; 32];
        let ed_seed_path = seed_dir.join("ed.seed");
        let ml_seed_path = seed_dir.join("ml.seed");
        write_0600(&ed_seed_path, &ed_seed);
        write_0600(&ml_seed_path, &ml_seed);

        let personal_key = HybridSigningKey::from_seeds(&ed_seed, &ml_seed);
        let issuer_key = HybridSigningKey::from_seeds(&[0x44u8; 32], &[0x55u8; 32]);
        let personal_pub = B64.encode(personal_key.verifying_key().to_bytes());
        let issuer_pub = B64.encode(issuer_key.verifying_key().to_bytes());
        let personal_auth =
            current::Authority::new(&AuthorityPin::parse(&personal_pub).unwrap()).unwrap();

        let personal_project = [0x33u8; 32];
        let personal_project_hex = hex::encode(personal_project);
        let parent_project = [0x22u8; 32];
        let parent_project_hex = hex::encode(parent_project);
        let biz_project_hex = "11".repeat(32);

        let (bootstrap, account_body) = test_account();
        let genesis = current::Head::genesis();
        let start = current::sign_change(
            &personal_key,
            &personal_auth,
            personal_project,
            &genesis,
            "enroll",
            personal::BOOTSTRAP_ID,
            &personal::encode_bootstrap(&bootstrap).unwrap(),
        )
        .unwrap();
        let h0 = current::verify_change(&start, &personal_auth, personal_project, &genesis)
            .unwrap()
            .next_head();

        // Seed a real v2 WAL via JournalFixture, then copy its WAL DB file cleanly
        // into the dedicated 0700 personal_dir with 0600 permissions so bootstrap loader
        // checks all 6 roots and 3 journals on real files.
        let child_guard =
            state::JournalFixture::seed(ctx, personal_auth.clone(), personal_project, &start, &h0);
        let personal_journal = personal_dir.join("personal.sqlite");
        std::fs::copy(child_guard.path(), &personal_journal).unwrap();
        std::fs::set_permissions(&personal_journal, std::fs::Permissions::from_mode(0o600))
            .unwrap();
        // Copy WAL/SHM sidecars if present so SQLite sees the seeded bootstrap state.
        for suffix in ["-wal", "-shm"] {
            let src = PathBuf::from(format!("{}{suffix}", child_guard.path().display()));
            if src.exists() {
                let dst = PathBuf::from(format!("{}{suffix}", personal_journal.display()));
                std::fs::copy(&src, &dst).unwrap();
                std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }

        let grant_id = "enroll-grant";
        let lot = "lot-c07";
        let batch = Batch {
            project: personal_project,
            authority: &personal_auth,
            grant: grant_id,
            generation: 1,
            lot,
            base: &h0,
            bootstrap: &bootstrap,
        };
        let digest = batch.commit(&account_body).unwrap();
        let approval = issuer_key.sign(DOMAIN, &digest).unwrap().to_bytes();

        let parent_owner =
            swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x77u8; 32]);
        let parent_pub_bytes = parent_owner.verifying_key().to_bytes();
        let parent_pub = B64.encode(&parent_pub_bytes);
        let parent_journal = parent_dir.join("parent.sqlite");
        let parent_writer =
            Journal::open_paired(ctx, &parent_journal, &parent_pub_bytes, parent_project).unwrap();
        let zero = Head::default();
        let grant_frame = state::sign_change_paired(
            &parent_owner,
            parent_project,
            &zero,
            "enroll",
            grant_id,
            &digest,
        )
        .unwrap();
        let parent_live = parent_writer.apply(ctx, &zero, &grant_frame).unwrap();
        std::fs::set_permissions(&parent_journal, std::fs::Permissions::from_mode(0o600)).unwrap();

        let biz_owner = swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x66u8; 32]);
        let biz_pub = B64.encode(biz_owner.verifying_key().to_bytes());
        let biz_journal = biz_dir.join("business.sqlite");
        write_0600(&biz_journal, b"biz-placeholder");

        let doc = HybridAuthenticatedDocument {
            schema_version: 5,
            control: ControlDocument {
                schema_version: 2,
                installation: Document {
                    schema_version: 1,
                    pins: Pins {
                        installation_digest: "a".repeat(64),
                        public_key: biz_pub,
                        principal: bootstrap.principal.clone(),
                    },
                    service_uid: uid,
                    controller_uid: uid.saturating_add(1),
                    configuration_directory: cfg_dir.to_str().unwrap().into(),
                    witness_directory: witness_dir.to_str().unwrap().into(),
                },
                journal_path: biz_journal.to_str().unwrap().into(),
                project_context_digest: biz_project_hex,
                authority_head: Head {
                    sequence: 1,
                    digest: "e".repeat(64),
                },
                enrollment_id: "business-grant".into(),
                generation: 1,
                scope: Scope {
                    work_id: "work-1".into(),
                    plan_version: 1,
                    plan_digest: "f".repeat(64),
                },
                trust_configuration_revision: 1,
            },
            enrollment_parent: EnrollmentParentDeclaration {
                authority_public_key: parent_pub,
                project_context_digest: parent_project_hex,
                journal_path: parent_journal.to_str().unwrap().into(),
                grant_id: grant_id.into(),
                grant_generation: 1,
                expected_head: parent_live.clone(),
            },
            personal: HybridPersonalDeclaration {
                authority_public_key: personal_pub,
                issuer_public_key: issuer_pub,
                project_context_digest: personal_project_hex,
                journal_path: personal_journal.to_str().unwrap().into(),
                checkpoint_directory: pending_dir.to_str().unwrap().into(),
                generation: 1,
                bootstrap_head: HybridHead {
                    sequence: h0.sequence(),
                    digest: h0.digest().into(),
                },
            },
        };
        let raw = encode_hybrid_authenticated(&doc).unwrap();
        let decl_pin = sha256_hex(&raw);
        let decl_path = decl_dir.join("hybrid-v5.json");
        write_0600(&decl_path, &raw);

        Bench {
            _root: root,
            decl_path,
            decl_pin,
            ed_seed_path,
            ml_seed_path,
            pending_dir,
            parent_writer,
            parent_owner,
            parent_project,
            parent_live,
            bootstrap,
            account_body,
            approval,
            lot,
            grant_id,
            _child_guard: child_guard,
        }
    }

    mod hex {
        pub fn encode(bytes: [u8; 32]) -> String {
            let mut out = String::with_capacity(64);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(&mut out, "{b:02x}");
            }
            out
        }
    }

    #[test]
    fn hybrid_coordinator_enrolls_once_refuses_violations_and_recovers_after_reopen() {
        let ctx = state::Context::new();
        let files_ctx = store::Context::new();

        // 1. Valid end-to-end control: v5 load -> open -> enroll_once -> H2 -> reopen -> recover.
        let b1 = build_bench(&ctx, "valid");
        let startup = load_hybrid_startup(
            b1.decl_path.to_str().unwrap(),
            &b1.decl_pin,
            &b1.ed_seed_path,
            &b1.ml_seed_path,
        )
        .unwrap();
        let coord = HybridEnrollmentCoordinator::open(&ctx, startup, None).unwrap();
        assert!(!format!("{coord:?}").contains("pending-v2"));

        // Before enroll: bad approval and mismatched bootstrap refuse before disk IO.
        let mut bad_sig = b1.approval.clone();
        bad_sig[0] ^= 1;
        let err_sig = coord
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &bad_sig)
            .unwrap_err();
        assert_eq!(err_sig.progress.intent, Publication::NotAttempted);
        assert_eq!(err_sig.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(err_sig.cause, EnrollCause::Commitment(commitment::Error::Signature(_))));
        assert!(!b1.pending_dir.join("personal-pending-v2.bin").try_exists().unwrap());

        let mut bad_boot = b1.bootstrap.clone();
        bad_boot.generation = 2;
        let err_boot = coord
            .enroll_once(&files_ctx, &ctx, &bad_boot, b1.lot, &b1.account_body, &b1.approval)
            .unwrap_err();
        assert_eq!(err_boot.progress.intent, Publication::NotAttempted);
        assert_eq!(err_boot.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(err_boot.cause, EnrollCause::Commitment(commitment::Error::Context)));
        assert!(!b1.pending_dir.join("personal-pending-v2.bin").try_exists().unwrap());

        // Valid single enrollment.
        let receipt = coord
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &b1.approval)
            .unwrap();
        assert_eq!(receipt.progress.intent, Publication::Durable);
        assert_eq!(receipt.progress.journal, JournalOutcome::Acknowledged(receipt.head.clone()));
        assert_eq!(receipt.head.sequence(), 3);

        // Second enroll_once refuses Exists without rewriting pending file or WAL.
        let second = coord
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &b1.approval)
            .unwrap_err();
        assert_eq!(second.progress.intent, Publication::NotAttempted);
        assert_eq!(second.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(
            second.cause,
            EnrollCause::Commitment(commitment::Error::Write(ref w))
                if matches!(w.cause, config::Error::Exists)
        ));
        assert!(!format!("{second}").contains("personal-pending-v2.bin"));
        coord.close().unwrap();

        // Reopen fresh coordinator from v5 declaration and recover H2 twice without writing.
        let startup2 = load_hybrid_startup(
            b1.decl_path.to_str().unwrap(),
            &b1.decl_pin,
            &b1.ed_seed_path,
            &b1.ml_seed_path,
        )
        .unwrap();
        let coord2 = HybridEnrollmentCoordinator::open(&ctx, startup2, None).unwrap();
        assert_eq!(
            coord2.recover_committed(&files_ctx, &ctx, &b1.bootstrap, b1.lot).unwrap(),
            receipt.head
        );
        assert_eq!(
            coord2.recover_committed(&files_ctx, &ctx, &b1.bootstrap, b1.lot).unwrap(),
            receipt.head
        );
        coord2.close().unwrap();
        b1.parent_writer.close().unwrap();

        // 2. Role overlap: Trust pin matching enrollment parent pin refuses before opening.
        let b2 = build_bench(&ctx, "trust-overlap");
        let startup_ov = load_hybrid_startup(
            b2.decl_path.to_str().unwrap(),
            &b2.decl_pin,
            &b2.ed_seed_path,
            &b2.ml_seed_path,
        )
        .unwrap();
        let overlapping_trust = (
            startup_ov.inputs().parent_key(),
            startup_ov.inputs().parent_project(),
        );
        let open_err =
            HybridEnrollmentCoordinator::open(&ctx, startup_ov, Some(overlapping_trust))
                .unwrap_err();
        assert!(matches!(open_err.cause, OpenCause::Parent(state::Error::Context)));
        assert!(open_err.parent_close.is_none());
        assert!(open_err.documents_close.is_none());
        b2.parent_writer.close().unwrap();

        // 3. Revoked parent grant BEFORE enroll_once: intent persists Durable, parent refuses
        //    before child write (journal == NotAttempted), recover_committed refuses Head.
        let b3 = build_bench(&ctx, "revoked-parent");
        let revoke_grant = state::sign_change_paired(
            &b3.parent_owner,
            b3.parent_project,
            &b3.parent_live,
            "revoke",
            b3.grant_id,
            b"",
        )
        .unwrap();
        b3.parent_writer.apply(&ctx, &b3.parent_live, &revoke_grant).unwrap();

        let startup3 = load_hybrid_startup(
            b3.decl_path.to_str().unwrap(),
            &b3.decl_pin,
            &b3.ed_seed_path,
            &b3.ml_seed_path,
        )
        .unwrap();
        let coord3 = HybridEnrollmentCoordinator::open(&ctx, startup3, None).unwrap();
        let rev_err = coord3
            .enroll_once(&files_ctx, &ctx, &b3.bootstrap, b3.lot, &b3.account_body, &b3.approval)
            .unwrap_err();
        assert_eq!(rev_err.progress.intent, Publication::Durable);
        assert_eq!(rev_err.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(rev_err.cause, EnrollCause::Reservation(_)));

        let rec_head_err = coord3
            .recover_committed(&files_ctx, &ctx, &b3.bootstrap, b3.lot)
            .unwrap_err();
        assert!(matches!(rec_head_err.cause, commitment::Error::Journal(state::Error::Head)));
        coord3.close().unwrap();
        b3.parent_writer.close().unwrap();

        // 4. Storage unlock fault after intent publication preserves Publication::Durable
        //    and blocks SQLite write (journal == NotAttempted).
        let b4 = build_bench(&ctx, "unlock-fault");
        let startup4 = load_hybrid_startup(
            b4.decl_path.to_str().unwrap(),
            &b4.decl_pin,
            &b4.ed_seed_path,
            &b4.ml_seed_path,
        )
        .unwrap();
        let coord4 = HybridEnrollmentCoordinator::open(&ctx, startup4, None).unwrap();
        coord4.fixture_document_faults(&[store::FixtureFault::Unlock]);
        let fault_err = coord4
            .enroll_once(&files_ctx, &ctx, &b4.bootstrap, b4.lot, &b4.account_body, &b4.approval)
            .unwrap_err();
        assert_eq!(fault_err.progress.intent, Publication::Durable);
        assert_eq!(fault_err.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(
            fault_err.cause,
            EnrollCause::Commitment(commitment::Error::Storage(_))
        ));
        coord4.fixture_document_faults(&[]);
        // WAL is still at H0, so recover_committed refuses Head (no accidental write).
        assert!(matches!(
            coord4.recover_committed(&files_ctx, &ctx, &b4.bootstrap, b4.lot).unwrap_err().cause,
            commitment::Error::Journal(state::Error::Head)
        ));
        coord4.close().unwrap();
        b4.parent_writer.close().unwrap();

        // 7. OpenError partial-cleanup: missing child journal closes parent and documents cleanly.
        let b5 = build_bench(&ctx, "open-partial-cleanup");
        let startup5 = load_hybrid_startup(
            b5.decl_path.to_str().unwrap(),
            &b5.decl_pin,
            &b5.ed_seed_path,
            &b5.ml_seed_path,
        )
        .unwrap();
        let child_path = startup5.inputs().personal_journal_path().to_path_buf();
        std::fs::remove_file(&child_path).unwrap();
        let open_err = HybridEnrollmentCoordinator::open(&ctx, startup5, None).unwrap_err();
        assert!(matches!(open_err.cause, OpenCause::Journal(_)));
        assert!(open_err.parent_close.is_none());
        assert!(open_err.documents_close.is_none());
        b5.parent_writer.close().unwrap();

        // 8. Child WAL write failure (contended external BEGIN IMMEDIATE writer) preserves
        //    intent=Durable and reports JournalOutcome::Unknown rather than claiming NotAttempted.
        let b6 = build_bench(&ctx, "journal-unknown");
        let startup6 = load_hybrid_startup(
            b6.decl_path.to_str().unwrap(),
            &b6.decl_pin,
            &b6.ed_seed_path,
            &b6.ml_seed_path,
        )
        .unwrap();
        let child6 = startup6.inputs().personal_journal_path().to_path_buf();
        let coord6 = HybridEnrollmentCoordinator::open(&ctx, startup6, None).unwrap();
        let blocker = rusqlite::Connection::open(&child6).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let err_unk = coord6
            .enroll_once(&files_ctx, &ctx, &b6.bootstrap, b6.lot, &b6.account_body, &b6.approval)
            .unwrap_err();
        assert_eq!(err_unk.progress.intent, Publication::Durable);
        assert_eq!(err_unk.progress.journal, JournalOutcome::Unknown);
        assert!(matches!(err_unk.cause, EnrollCause::Journal(ref e) if e.is_busy()));
        blocker.execute_batch("ROLLBACK").unwrap();
        blocker.close().unwrap();
        coord6.close().unwrap();
        b6.parent_writer.close().unwrap();
    }

    #[test]
    fn hybrid_coordinator_verifies_one_shot_observer_receipt_and_refuses_replay() {
        use crate::authenticated_startup::hybrid::commitment::{
            inject_draw_error, observation, RECEIPT_DOMAIN,
        };

        let ctx = state::Context::new();
        let files_ctx = store::Context::new();

        let b1 = build_bench(&ctx, "observer-valid");
        let startup = load_hybrid_startup(
            b1.decl_path.to_str().unwrap(),
            &b1.decl_pin,
            &b1.ed_seed_path,
            &b1.ml_seed_path,
        )
        .unwrap();
        let coord = HybridEnrollmentCoordinator::open(&ctx, startup, None).unwrap();
        let receipt = coord
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &b1.approval)
            .unwrap();
        coord.close().unwrap();

        // Reopen fresh coordinator from v5 declaration.
        let startup2 = load_hybrid_startup(
            b1.decl_path.to_str().unwrap(),
            &b1.decl_pin,
            &b1.ed_seed_path,
            &b1.ml_seed_path,
        )
        .unwrap();
        let coord2 = HybridEnrollmentCoordinator::open(&ctx, startup2, None).unwrap();

        let observer_key = HybridSigningKey::from_seeds(&[0x91u8; 32], &[0x92u8; 32]);
        let observer_pub = B64.encode(observer_key.verifying_key().to_bytes());
        let observer_pin =
            current::Authority::new(&AuthorityPin::parse(&observer_pub).unwrap()).unwrap();

        // Compute the expected batch commitment digest C independently for the test observer.
        let batch_check = Batch {
            project: coord2.inputs().personal_project(),
            authority: coord2.inputs().personal_authority(),
            grant: coord2.inputs().grant_id(),
            generation: coord2.inputs().grant_generation(),
            lot: b1.lot,
            base: coord2.inputs().bootstrap_head(),
            bootstrap: &b1.bootstrap,
        };
        let digest_c = batch_check.commit(&b1.account_body).unwrap();
        let sign_receipt = |nonce: &[u8; 32], head: &current::Head| {
            observer_key
                .sign(RECEIPT_DOMAIN, &observation(nonce, &digest_c, head))
                .unwrap()
                .to_bytes()
        };

        // 1. Valid control: issue one-shot challenge -> observer signs -> verify succeeds.
        let (mut challenge1, nonce1) = coord2
            .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
            .unwrap();
        assert!(!format!("{challenge1:?}").contains("lot-c07"));
        let sig1 = sign_receipt(&nonce1, &receipt.head);
        assert_eq!(
            coord2
                .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut challenge1, &sig1)
                .unwrap(),
            receipt.head
        );

        // 2. Spent refusal after success (never replays).
        let spent_after_ok = coord2
            .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut challenge1, &sig1)
            .unwrap_err();
        assert!(matches!(spent_after_ok.cause, commitment::Error::Spent));

        // 3. Altered Ed25519 half and altered ML-DSA-65 half each refuse Signature and spend challenge.
        for bit_index in [0usize, swarm_hybrid_signature::ED25519_SIGNATURE_BYTES] {
            let (mut ch, nonce) = coord2
                .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
                .unwrap();
            let valid_sig = sign_receipt(&nonce, &receipt.head);
            let mut bad_sig = valid_sig.clone();
            bad_sig[bit_index] ^= 1;
            let err = coord2
                .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut ch, &bad_sig)
                .unwrap_err();
            assert!(matches!(err.cause, commitment::Error::Signature(_)));
            // Even presenting the valid signature on the spent challenge now refuses Spent.
            let retry_err = coord2
                .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut ch, &valid_sig)
                .unwrap_err();
            assert!(matches!(retry_err.cause, commitment::Error::Spent));
        }

        // 3b. Early failure (bad lot) consumes challenge; follow-up refuses Spent with zero IO
        //     even under pre-canceled file and journal contexts.
        let (mut ch_early, nonce_early) = coord2
            .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
            .unwrap();
        let sig_early = sign_receipt(&nonce_early, &receipt.head);
        let early_err = coord2
            .verify_observation(&files_ctx, &ctx, &b1.bootstrap, " ", &mut ch_early, &sig_early)
            .unwrap_err();
        assert!(matches!(early_err.cause, commitment::Error::Context));
        let canceled_files = store::Context::new();
        canceled_files.cancel();
        let canceled_journal = state::Context::new();
        canceled_journal.cancel();
        let zero_io_spent = coord2
            .verify_observation(
                &canceled_files,
                &canceled_journal,
                &b1.bootstrap,
                b1.lot,
                &mut ch_early,
                &sig_early,
            )
            .unwrap_err();
        assert!(matches!(zero_io_spent.cause, commitment::Error::Spent));

        // 4. Stale signature from an earlier challenge refuses Signature and spends the new challenge.
        let (mut ch_stale, _nonce_stale) = coord2
            .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
            .unwrap();
        let stale_err = coord2
            .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut ch_stale, &sig1)
            .unwrap_err();
        assert!(matches!(stale_err.cause, commitment::Error::Signature(_)));
        assert!(matches!(
            coord2
                .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut ch_stale, &sig1)
                .unwrap_err()
                .cause,
            commitment::Error::Spent
        ));

        // 5. Observer sharing Ed25519 or ML-DSA-65 half with personal journal or issuer refuses Context.
        let shared_cases = [
            HybridSigningKey::from_seeds(&[0x77u8; 32], &[0x97u8; 32]), // parent
            HybridSigningKey::from_seeds(&[0x66u8; 32], &[0x97u8; 32]), // business
            HybridSigningKey::from_seeds(&[0x11u8; 32], &[0x99u8; 32]), // shares personal Ed25519
            HybridSigningKey::from_seeds(&[0x98u8; 32], &[0x22u8; 32]), // shares personal ML-DSA-65
            HybridSigningKey::from_seeds(&[0x44u8; 32], &[0x97u8; 32]), // shares issuer Ed25519
            HybridSigningKey::from_seeds(&[0x96u8; 32], &[0x55u8; 32]), // shares issuer ML-DSA-65
        ];
        for bad_obs in shared_cases {
            let pub_str = B64.encode(bad_obs.verifying_key().to_bytes());
            let pin = current::Authority::new(&AuthorityPin::parse(&pub_str).unwrap()).unwrap();
            let err = coord2
                .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &pin)
                .unwrap_err();
            assert!(matches!(err.cause, commitment::Error::Context));
        }

        // 6. OS entropy fault refuses Random without issuing a challenge, then fresh issue recovers.
        inject_draw_error(getrandom::Error::new_custom(7));
        let rng_err = coord2
            .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
            .unwrap_err();
        assert!(matches!(rng_err.cause, commitment::Error::Random(_)));

        let (mut ch_rec, nonce_rec) = coord2
            .issue_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &observer_pin)
            .unwrap();
        let sig_rec = sign_receipt(&nonce_rec, &receipt.head);
        assert_eq!(
            coord2
                .verify_observation(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &mut ch_rec, &sig_rec)
                .unwrap(),
            receipt.head
        );
        coord2.close().unwrap();
        b1.parent_writer.close().unwrap();

        // 7. Bench still at H0 (revoked parent before apply): issue_observation refuses Head.
        let b2 = build_bench(&ctx, "observer-at-h0");
        let revoke_grant = state::sign_change_paired(
            &b2.parent_owner,
            b2.parent_project,
            &b2.parent_live,
            "revoke",
            b2.grant_id,
            b"",
        )
        .unwrap();
        b2.parent_writer.apply(&ctx, &b2.parent_live, &revoke_grant).unwrap();
        let startup_h0 = load_hybrid_startup(
            b2.decl_path.to_str().unwrap(),
            &b2.decl_pin,
            &b2.ed_seed_path,
            &b2.ml_seed_path,
        )
        .unwrap();
        let coord_h0 = HybridEnrollmentCoordinator::open(&ctx, startup_h0, None).unwrap();
        let _ = coord_h0
            .enroll_once(&files_ctx, &ctx, &b2.bootstrap, b2.lot, &b2.account_body, &b2.approval)
            .unwrap_err();
        let h0_err = coord_h0
            .issue_observation(&files_ctx, &ctx, &b2.bootstrap, b2.lot, &observer_pin)
            .unwrap_err();
        assert!(matches!(h0_err.cause, commitment::Error::Journal(state::Error::Head)));
        coord_h0.close().unwrap();
        b2.parent_writer.close().unwrap();
    }

    #[test]
    fn hybrid_coordinator_resumes_pending_intent_from_h0_and_refuses_revoked_parent() {
        let ctx = state::Context::new();
        let files_ctx = store::Context::new();

        // 1. Missing pending-v2.bin refuses before touching SQLite WAL.
        let b1 = build_bench(&ctx, "resume-h0");
        let startup1 = load_hybrid_startup(
            b1.decl_path.to_str().unwrap(),
            &b1.decl_pin,
            &b1.ed_seed_path,
            &b1.ml_seed_path,
        )
        .unwrap();
        let child1 = startup1.inputs().personal_journal_path().to_path_buf();
        let coord1 = HybridEnrollmentCoordinator::open(&ctx, startup1, None).unwrap();
        let err_missing = coord1
            .resume_pending(&files_ctx, &ctx, &b1.bootstrap, b1.lot)
            .unwrap_err();
        assert_eq!(err_missing.progress.intent, Publication::NotAttempted);
        assert_eq!(err_missing.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(err_missing.cause, EnrollCause::Commitment(commitment::Error::Read(_))));

        // 2. First enroll_once persists pending-v2.bin durably, then hits Busy on child WAL
        //    leaving WAL at H0 (intent=Durable, journal=Unknown).
        let blocker = rusqlite::Connection::open(&child1).unwrap();
        blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let err_busy = coord1
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &b1.approval)
            .unwrap_err();
        assert_eq!(err_busy.progress.intent, Publication::Durable);
        assert_eq!(err_busy.progress.journal, JournalOutcome::Unknown);
        assert!(matches!(err_busy.cause, EnrollCause::Journal(ref e) if e.is_busy()));
        blocker.execute_batch("ROLLBACK").unwrap();
        blocker.close().unwrap();

        // Re-running enroll_once refuses Exists without overwriting pending-v2.bin.
        let err_exists = coord1
            .enroll_once(&files_ctx, &ctx, &b1.bootstrap, b1.lot, &b1.account_body, &b1.approval)
            .unwrap_err();
        assert!(matches!(
            err_exists.cause,
            EnrollCause::Commitment(commitment::Error::Write(_))
        ));

        // 3. Explicit resume_pending applies the saved original pair from H0 -> H2 cleanly.
        let receipt = coord1
            .resume_pending(&files_ctx, &ctx, &b1.bootstrap, b1.lot)
            .unwrap();
        assert_eq!(receipt.progress.intent, Publication::Durable);
        assert_eq!(receipt.head.sequence(), 3);
        assert_eq!(
            receipt.progress.journal,
            JournalOutcome::Acknowledged(receipt.head.clone())
        );

        // 4. Second resume_pending observes already-committed H2 idempotently without writing
        //    (even if parent grant is subsequently revoked!).
        let revoke_after = state::sign_change_paired(
            &b1.parent_owner,
            b1.parent_project,
            &b1.parent_live,
            "revoke",
            b1.grant_id,
            b"",
        )
        .unwrap();
        b1.parent_writer.apply(&ctx, &b1.parent_live, &revoke_after).unwrap();
        let idem = coord1
            .resume_pending(&files_ctx, &ctx, &b1.bootstrap, b1.lot)
            .unwrap();
        assert_eq!(idem.head, receipt.head);
        assert_eq!(
            coord1
                .recover_committed(&files_ctx, &ctx, &b1.bootstrap, b1.lot)
                .unwrap(),
            receipt.head
        );
        coord1.close().unwrap();
        b1.parent_writer.close().unwrap();

        // 5. Bench still at H0 with pending-v2.bin durable and parent revoked BEFORE resume:
        //    resume_pending refuses Reservation(Revoked) with journal=NotAttempted and leaves WAL at H0.
        let b2 = build_bench(&ctx, "resume-revoked-parent");
        let startup2 = load_hybrid_startup(
            b2.decl_path.to_str().unwrap(),
            &b2.decl_pin,
            &b2.ed_seed_path,
            &b2.ml_seed_path,
        )
        .unwrap();
        let coord2 = HybridEnrollmentCoordinator::open(&ctx, startup2, None).unwrap();
        coord2.fixture_document_faults(&[store::FixtureFault::Unlock]);
        let err_unlock = coord2
            .enroll_once(&files_ctx, &ctx, &b2.bootstrap, b2.lot, &b2.account_body, &b2.approval)
            .unwrap_err();
        assert_eq!(err_unlock.progress.intent, Publication::Durable);
        assert_eq!(err_unlock.progress.journal, JournalOutcome::NotAttempted);
        coord2.fixture_document_faults(&[]);

        // Revoke parent grant while WAL is still at H0.
        let revoke_before = state::sign_change_paired(
            &b2.parent_owner,
            b2.parent_project,
            &b2.parent_live,
            "revoke",
            b2.grant_id,
            b"",
        )
        .unwrap();
        b2.parent_writer.apply(&ctx, &b2.parent_live, &revoke_before).unwrap();

        let err_revoked = coord2
            .resume_pending(&files_ctx, &ctx, &b2.bootstrap, b2.lot)
            .unwrap_err();
        assert_eq!(err_revoked.progress.intent, Publication::Durable);
        assert_eq!(err_revoked.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(
            err_revoked.cause,
            EnrollCause::Reservation(state::Error::Head | state::Error::Revoked)
        ));
        // WAL remains untouched at H0.
        assert!(matches!(
            coord2
                .recover_committed(&files_ctx, &ctx, &b2.bootstrap, b2.lot)
                .unwrap_err()
                .cause,
            commitment::Error::Journal(state::Error::Head)
        ));

        // 6. Post-read Unlock fault during resume_pending preserves intent=Durable (observed_durable).
        coord2.fixture_document_faults(&[store::FixtureFault::Unlock]);
        let err_read_unlock = coord2
            .resume_pending(&files_ctx, &ctx, &b2.bootstrap, b2.lot)
            .unwrap_err();
        assert_eq!(err_read_unlock.progress.intent, Publication::Durable);
        assert_eq!(err_read_unlock.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(
            err_read_unlock.cause,
            EnrollCause::Commitment(commitment::Error::Storage(_))
        ));
        coord2.fixture_document_faults(&[]);

        // 7. Corrupted personal-pending-v2.bin refuses resume_pending before touching SQLite.
        let pending_file = b2.pending_dir.join("personal-pending-v2.bin");
        write_0600(&pending_file, b"corrupted-pending-v2");
        let err_corrupt = coord2
            .resume_pending(&files_ctx, &ctx, &b2.bootstrap, b2.lot)
            .unwrap_err();
        assert_eq!(err_corrupt.progress.intent, Publication::Durable);
        assert_eq!(err_corrupt.progress.journal, JournalOutcome::NotAttempted);
        assert!(matches!(err_corrupt.cause, EnrollCause::Commitment(_)));

        coord2.close().unwrap();
        b2.parent_writer.close().unwrap();
    }
}
