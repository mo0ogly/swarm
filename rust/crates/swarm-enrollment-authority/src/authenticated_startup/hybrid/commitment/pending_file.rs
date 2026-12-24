//! Protected on-disk publication and durable readback of `swarm-personal-pending-v2`.
//! Uses `Documents` for 0700/0600, O_NOFOLLOW, create-only NOREPLACE and fsync.
//! Never touches v1 `personal-checkpoint.json`, signs, replays or infers authority.
use super::{current, state, Batch, Error, ObservationRequest};
use std::{error::Error as StdError, fmt, path::Path};
use swarm_enrollment_config::{
    self as config,
    store::{
        self,
        documents::{Documents, PrivateBytes, Publication},
    },
};

/// Distinct protocol filename for C07 hybrid pending bytes inside a dedicated
/// private `Documents` directory. Never reuse v1 `personal-checkpoint.json`.
pub(super) const FILE: &str = "personal-pending-v2.bin";

/// Failure while publishing `personal-pending-v2.bin`. Always retains the last
/// acknowledged publication phase and any independent reservation-release error
/// so post-publication cleanup failures never relabel a durable file as absent.
pub(in super::super) struct PersistError {
    pub(in super::super) publication: Publication,
    pub(in super::super) cause: Error,
    pub(in super::super) cleanup: Option<config::Error>,
}

impl PersistError {
    /// Independent reservation-release error, if `finish()` also failed after
    /// an earlier write refusal.
    #[cfg(all(test, feature = "journal-test-fixtures"))]
    pub(super) fn cleanup_error(&self) -> Option<&config::Error> {
        self.cleanup.as_ref()
    }
}

impl fmt::Display for PersistError {
    /// Fixed redacted phase and category only; omits paths, bytes and raw IO.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "personal pending-v2 publication refused: {:?} ({})",
            self.publication, self.cause
        )
    }
}

impl fmt::Debug for PersistError {
    /// Same redaction as Display.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for PersistError {
    /// Preserve the primary typed cause for authorized error traversal.
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

/// Failure while durably reading `personal-pending-v2.bin` or confirming the
/// exact pair at H2 on the read-only WAL snapshot. Never implies absence of a
/// prior journal effect or permits automatic replay.
pub(in super::super) struct RecoverError {
    pub(in super::super) cause: Error,
    pub(in super::super) cleanup: Option<config::Error>,
    pub(in super::super) observed_durable: bool,
}

impl RecoverError {
    /// Independent reservation-release error when `finish()` also failed after
    /// a durable-read refusal.
    #[cfg(all(test, feature = "journal-test-fixtures"))]
    pub(super) fn cleanup_error(&self) -> Option<&config::Error> {
        self.cleanup.as_ref()
    }
}

impl fmt::Display for RecoverError {
    /// Fixed redacted category only; omits paths, private bytes and raw IO.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "personal pending-v2 recovery refused: {}", self.cause)
    }
}

impl fmt::Debug for RecoverError {
    /// Same redaction as Display.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for RecoverError {
    /// Preserve the primary typed cause for authorized error traversal.
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.cause)
    }
}

impl Batch<'_> {
    /// Validate and encode the ordered pair and detached hybrid approval before
    /// touching disk, then atomically create `personal-pending-v2.bin` (NOREPLACE,
    /// 0600, file+dir fsync) inside an independently opened `Documents` store.
    /// Existing files refuse `Exists` without overwriting. Always finishes the
    /// file reservation and preserves `Publication` alongside release causes.
    pub(in super::super) fn persist_intent(
        &self,
        files_ctx: &store::Context,
        documents: &Documents,
        frames: [&[u8]; 2],
        issuer: &current::Authority,
        approval: &[u8],
    ) -> Result<Publication, PersistError> {
        let encoded = self
            .encode_intent(frames, issuer, approval)
            .map_err(|cause| PersistError {
                publication: Publication::NotAttempted,
                cause,
                cleanup: None,
            })?;
        let reservation = documents.reserve(files_ctx).map_err(|e| PersistError {
            publication: Publication::NotAttempted,
            cause: Error::Storage(e),
            cleanup: None,
        })?;
        let write = reservation.create(FILE, encoded.as_slice());
        let finish = reservation.finish();
        match (write, finish) {
            (Ok(publication), Ok(())) => Ok(publication),
            (Ok(publication), Err(unlock)) => Err(PersistError {
                publication,
                cause: Error::Storage(unlock),
                cleanup: None,
            }),
            (Err(err), Ok(())) => Err(PersistError {
                publication: err.publication,
                cause: Error::Write(err),
                cleanup: None,
            }),
            (Err(err), Err(unlock)) => Err(PersistError {
                publication: err.publication,
                cause: Error::Write(err),
                cleanup: Some(unlock),
            }),
        }
    }

    /// Durably read `personal-pending-v2.bin` into zeroizing memory and release
    /// the directory reservation BEFORE returning, preserving cleanup errors and
    /// whether durable presence on disk was already observed.
    pub(in super::super) fn read_intent_durable(
        files_ctx: &store::Context,
        documents: &Documents,
    ) -> Result<PrivateBytes, RecoverError> {
        let reservation = documents.reserve(files_ctx).map_err(|e| RecoverError {
            cause: Error::Storage(e),
            cleanup: None,
            observed_durable: false,
        })?;
        let read = reservation.read_trusted_private_durable(FILE);
        let finish = reservation.finish();
        match (read, finish) {
            (Ok(raw), Ok(())) => Ok(raw),
            (Ok(raw), Err(unlock)) => {
                drop(raw);
                Err(RecoverError {
                    cause: Error::Storage(unlock),
                    cleanup: None,
                    observed_durable: true,
                })
            }
            (Err(err), Ok(())) => {
                let observed_durable =
                    err.durability == store::documents::ReadDurability::DirectoryAcknowledged;
                Err(RecoverError {
                    cause: Error::Read(err),
                    cleanup: None,
                    observed_durable,
                })
            }
            (Err(err), Err(unlock)) => {
                let observed_durable =
                    err.durability == store::documents::ReadDurability::DirectoryAcknowledged;
                Err(RecoverError {
                    cause: Error::Read(err),
                    cleanup: Some(unlock),
                    observed_durable,
                })
            }
        }
    }

    /// Durably read `personal-pending-v2.bin` into zeroizing memory, release
    /// the directory reservation BEFORE opening the SQLite WAL, re-verify the
    /// exact originals against the independently pinned batch and issuer, and
    /// observe H2 on the read-only WAL snapshot. Never writes, signs or retries.
    /// Returns only local observation of H2, never external freshness or rights.
    pub(in super::super) fn recover_intent(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        documents: &Documents,
        wal_path: &Path,
        issuer: &current::Authority,
    ) -> Result<current::Head, RecoverError> {
        let raw = Self::read_intent_durable(files_ctx, documents)?;
        self.confirm_intent(journal_ctx, wal_path, raw.as_bytes(), issuer)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: true,
            })
    }

    /// Issue a one-shot OS challenge pinned to the durably read pending-v2
    /// commitment `C` and locally confirmed WAL head `H2`, refusing observers
    /// that share either key half with the journal authority or approval issuer.
    pub(in super::super) fn issue_observed_intent<'a>(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        documents: &Documents,
        wal_path: &Path,
        issuer: &current::Authority,
        observer: &'a current::Authority,
    ) -> Result<(ObservationRequest<'a>, [u8; 32]), RecoverError> {
        self.check_distinct_observer(observer, issuer)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: false,
            })?;
        let raw = Self::read_intent_durable(files_ctx, documents)?;
        let saved = self
            .restore_intent(raw.as_bytes(), issuer)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: true,
            })?;
        let (_, digest) = self
            .checked_pair(saved.frames[0], saved.frames[1], issuer, saved.approval)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: true,
            })?;
        let observed = self
            .confirm_intent(journal_ctx, wal_path, raw.as_bytes(), issuer)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: true,
            })?;
        ObservationRequest::issue(observer, digest, &observed).map_err(|cause| RecoverError {
            cause,
            cleanup: None,
            observed_durable: true,
        })
    }

    /// Consume `request` on every path (refusing immediately with `Error::Spent`
    /// if already consumed), durably read `personal-pending-v2.bin`, confirm H2
    /// on the read-only WAL snapshot, and verify both observer signature halves.
    pub(in super::super) fn verify_observed_intent(
        &self,
        files_ctx: &store::Context,
        journal_ctx: &state::Context,
        documents: &Documents,
        wal_path: &Path,
        issuer: &current::Authority,
        request: &mut ObservationRequest<'_>,
        witness_signature: &[u8],
    ) -> Result<current::Head, RecoverError> {
        if !request.has_pending() {
            return Err(RecoverError {
                cause: Error::Spent,
                cleanup: None,
                observed_durable: false,
            });
        }
        let raw = match Self::read_intent_durable(files_ctx, documents) {
            Ok(raw) => raw,
            Err(err) => {
                request.consume();
                return Err(err);
            }
        };
        let saved = match self.restore_intent(raw.as_bytes(), issuer) {
            Ok(saved) => saved,
            Err(cause) => {
                request.consume();
                return Err(RecoverError {
                    cause,
                    cleanup: None,
                    observed_durable: true,
                });
            }
        };
        let observed = match self.confirm_intent(journal_ctx, wal_path, raw.as_bytes(), issuer) {
            Ok(observed) => observed,
            Err(cause) => {
                request.consume();
                return Err(RecoverError {
                    cause,
                    cleanup: None,
                    observed_durable: true,
                });
            }
        };
        request
            .finish(
                self,
                saved.frames,
                issuer,
                saved.approval,
                &observed,
                witness_signature,
            )
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
                observed_durable: true,
            })?;
        Ok(observed)
    }
}
