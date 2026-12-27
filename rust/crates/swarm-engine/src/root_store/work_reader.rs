//! Read authority for the aggregate Work CLI projections, independent of scheduler authority.
use super::{
    absent, finished,
    trust_store::{MAX_STATE, STATE},
    RootStore, RootStoreError as R,
};
use crate::{
    local_storage::LocalReservation,
    trust::{authentication, state::State, TrustError},
};

/// A fresh grant serialized with Trust writers. Close explicitly after one
/// publication or one output flush. Never carry it across a Work acquisition.
#[must_use]
pub struct WorkReadPermit(LocalReservation);

impl WorkReadPermit {
    /// Release the shared Trust reservation. An error cannot retract prior output.
    pub fn close(self) -> Result<(), R> {
        self.0.close().map_err(R::Storage)
    }
}

fn trust_error(e: TrustError) -> R {
    R::Trust(Box::new(e))
}

impl RootStore {
    /// Reconstruct the aggregate object identifier from the open database and
    /// directory, not from caller labels. This classifies the entire Work's two
    /// CLI views across revisions, never individual fields or provider rights.
    #[cfg(target_os = "linux")]
    fn work_reader_digest(&self, work: &str) -> Result<String, R> {
        use sha2::{Digest, Sha256};
        let instance = self.instance()?;
        let (d, i) = instance.directory;
        let (b, j) = instance.database;
        let scope = format!("swarm.work-views.v1:{d}:{i}:{b}:{j}:{work}");
        Ok(format!("{:x}", Sha256::digest(scope.as_bytes())))
    }

    #[cfg(not(target_os = "linux"))]
    fn work_reader_digest(&self, _: &str) -> Result<String, R> {
        Err(R::Refused("work-reader-instance-unsupported"))
    }

    /// Check a local operator before reading Work content. This preflight
    /// grants no future release. Preserve unclassified local operation only
    /// without a bearer and without a BLP policy. Corrupt state never falls back.
    pub fn check_work_reader(&self, work: &str, token: Option<&str>) -> Result<(), R> {
        let raw = match self.directory.read_bounded(STATE, MAX_STATE) {
            Ok(raw) => raw,
            Err(e) if absent(&e) && token.is_none() => return Ok(()),
            Err(e) if absent(&e) => return Err(R::Refused("work-reader-policy-required")),
            Err(e) => return Err(R::Storage(e)),
        };
        let state = State::decode(&raw).map_err(trust_error)?;
        state.validate().map_err(trust_error)?;
        state.require_supported().map_err(trust_error)?;
        if state.confidentiality.is_none() && token.is_none() {
            return Ok(());
        }
        let token = token.ok_or(R::Refused("work-reader-authentication-required"))?;
        let actor = authentication::authenticated(&state, authentication::Source::Local(token))
            .map_err(trust_error)?;
        let current = state
            .confidentiality
            .as_ref()
            .ok_or(R::Refused("work-reader-policy-required"))?
            .current()
            .map_err(trust_error)?;
        if current.trust_revision() != state.revision {
            return Err(R::Refused("work-reader-policy-stale"));
        }
        let digest = self.work_reader_digest(work)?;
        let (level, _, compartments) = current
            .attribution_for(&digest, self.root.as_os_str().as_encoded_bytes())
            .ok_or(R::Refused("work-reader-attribution-required"))?;
        let label = swarm_confidentiality::Classification {
            level: level.to_owned(),
            compartments: compartments.to_vec(),
        };
        current
            .policy()
            .check_read(&actor.subject, Some(&label))
            .map_err(|_| R::Refused("work-reader-access-denied"))
    }

    /// Render resume WORK with the existing exclusive Work reservation.
    /// Check the local reader before projection and under shared Trust before
    /// replacing the file. Unwind Trust before Work even on publication failure.
    /// Late errors may follow publication. The returned view grants no stdout
    /// authority. The caller must independently reserve it before emission.
    #[cfg(target_os = "linux")]
    pub fn resume_work_view(
        &self,
        id: &str,
        language: crate::WorkViewLanguage,
        token: Option<&str>,
    ) -> Result<crate::WorkViewObservation, R> {
        if !self.writable {
            return Err(R::Refused("root-read-only"));
        }
        self.check_work_reader(id, token)?;
        let work = self.directory.reserve(true, false).map_err(R::Storage)?;
        let result = (|| {
            let view = self.work_view_inner(id, None, language)?;
            let permit = self.reserve_work_reader(id, token)?;
            finished(self.publish_work_summary(&view), permit.close())?;
            Ok(view)
        })();
        finished(result, work.close().map_err(R::Storage))
    }

    /// Recheck identity, attribution and clearance before one release. Acquire
    /// inside Work for file publication or outside Work for CLI output.
    /// Trust writers serialize until close.
    /// A refusal retains release failures and returns no permit.
    pub fn reserve_work_reader(
        &self,
        work: &str,
        token: Option<&str>,
    ) -> Result<WorkReadPermit, R> {
        let lock = self.directory.reserve_trust(false).map_err(R::Storage)?;
        match self.check_work_reader(work, token) {
            Ok(()) => Ok(WorkReadPermit(lock)),
            Err(e) => finished(Err(e), lock.close().map_err(R::Storage)),
        }
    }
}
