//! Protected on-disk publication and durable readback of `swarm-personal-pending-v2`.
//! Uses `Documents` for 0700/0600, O_NOFOLLOW, create-only NOREPLACE and fsync.
//! Never touches v1 `personal-checkpoint.json`, signs, replays or infers authority.
use super::{current, state, Batch, Error};
use std::{error::Error as StdError, fmt, path::Path};
use swarm_enrollment_config::{
    self as config,
    store::{
        self,
        documents::{Documents, Publication},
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
    #[cfg(test)]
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
}

impl RecoverError {
    /// Independent reservation-release error when `finish()` also failed after
    /// a durable-read refusal.
    #[cfg(test)]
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
        let reservation = documents.reserve(files_ctx).map_err(|e| RecoverError {
            cause: Error::Storage(e),
            cleanup: None,
        })?;
        let read = reservation.read_trusted_private_durable(FILE);
        let finish = reservation.finish();
        let raw = match (read, finish) {
            (Ok(raw), Ok(())) => raw,
            (Ok(raw), Err(unlock)) => {
                drop(raw);
                return Err(RecoverError {
                    cause: Error::Storage(unlock),
                    cleanup: None,
                });
            }
            (Err(err), Ok(())) => {
                return Err(RecoverError {
                    cause: Error::Read(err),
                    cleanup: None,
                });
            }
            (Err(err), Err(unlock)) => {
                return Err(RecoverError {
                    cause: Error::Read(err),
                    cleanup: Some(unlock),
                });
            }
        };
        self.confirm_intent(journal_ctx, wal_path, raw.as_bytes(), issuer)
            .map_err(|cause| RecoverError {
                cause,
                cleanup: None,
            })
    }
}
