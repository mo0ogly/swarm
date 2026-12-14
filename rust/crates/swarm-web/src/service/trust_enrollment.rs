//! Trusted single-intent HTTP source, never constructed from request JSON.
use std::{error::Error, fmt};
use swarm_engine::{RootStore, RootStoreError, TrustEnrollmentRequest, TrustReply};
use swarm_enrollment_authority::{
    authenticated_control::{AuthenticatedControl, CloseError, Context},
    authenticated_startup,
};
use swarm_enrollment_authority::{
    control::{self, parent::feed::Feed},
    trust_action::Use,
};
use swarm_enrollment_state::Head;

/// Own one explicitly prepared exact intent and its independently pinned source.
/// This is a trusted startup input, not a general identity provider or queue.
/// The caller provisions its exact permission separately before opening it.
pub struct TrustEnrollmentSource {
    prepared: TrustEnrollmentRequest,
    authority: AuthenticatedControl,
    head: Head,
    feed: Option<Feed>,
}
/// Startup/close causes are independent; close failure is never authentication.
/// No path, pin, password or private nested diagnostic is formatted.
pub struct TrustEnrollmentSourceError {
    pub parent: Option<control::Error>,
    pub startup: Option<authenticated_startup::Error>,
    pub authority_close: Option<CloseError>,
    pub request_close: Option<RootStoreError>,
}
impl TrustEnrollmentSourceError {
    /// Complete retained causes; source() alone cannot enumerate cleanup errors.
    pub fn branches(&self) -> Vec<&(dyn Error + 'static)> {
        let mut causes: Vec<&(dyn Error + 'static)> = Vec::new();
        if let Some(e) = &self.startup {
            causes.push(e);
        }
        if let Some(e) = &self.parent {
            causes.push(e);
        }
        if let Some(e) = &self.authority_close {
            causes.push(e);
        }
        if let Some(e) = &self.request_close {
            causes.push(e);
        }
        causes
    }
}
impl fmt::Display for TrustEnrollmentSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("trust-enrollment-source-failed")
    }
}
impl fmt::Debug for TrustEnrollmentSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl Error for TrustEnrollmentSourceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.branches().into_iter().next()
    }
}
impl TrustEnrollmentSource {
    /// Compare the prepared witness against the very Root being bound, before
    /// web-session publication. Caller keeps that opened Root through bootstrap.
    pub(super) fn check_root(&self, root: &RootStore) -> Result<(), RootStoreError> {
        self.prepared.check_root(root)
    }
    /// A delegated source may never retry a Trust action with a direct credential.
    pub(super) fn delegated(&self) -> bool {
        self.feed.is_some()
    }
    /// Public startup observation only; this does not authenticate the next call
    /// or promise that its account/grant remains current. Contains no body/secret.
    pub(super) fn capability(&self) -> serde_json::Value {
        serde_json::json!({"root_api_available":true,"http_available":true,"scope":"single_prepared_intent","reason":"trusted-single-intent-source-bound","operation":self.prepared.request().operation().as_str(),"request_digest":self.prepared.request().request_digest()})
    }
    /// Open only an independently approved protected declaration/pin, after the
    /// owner has provisioned the prepared permission. No enrollment/account is
    /// created or current head adopted. On refusal close the owned request too.
    pub fn open(
        prepared: TrustEnrollmentRequest,
        declaration: &str,
        pin: &str,
    ) -> Result<Self, TrustEnrollmentSourceError> {
        Self::open_source(prepared, declaration, pin, None)
    }
    /// Consume the independently protected feed, never a request-selected
    /// checkpoint. On failure close the prepared request and the parent.
    pub fn open_delegated(
        prepared: TrustEnrollmentRequest,
        declaration: &str,
        pin: &str,
        feed: Feed,
    ) -> Result<Self, TrustEnrollmentSourceError> {
        Self::open_source(prepared, declaration, pin, Some(feed))
    }
    /// Pin exactly one mode until drain. Neither failure branch retries direct.
    fn open_source(
        prepared: TrustEnrollmentRequest,
        declaration: &str,
        pin: &str,
        feed: Option<Feed>,
    ) -> Result<Self, TrustEnrollmentSourceError> {
        let ctx = swarm_enrollment_state::Context::new();
        let startup = match &feed {
            Some(source) => {
                authenticated_startup::open_with_parent(&ctx, declaration, pin, source.parent())
            }
            None => authenticated_startup::open(&ctx, declaration, pin),
        };
        match startup {
            Ok((authority, head)) => Ok(Self {
                prepared,
                authority,
                head,
                feed,
            }),
            Err(startup) => Err(TrustEnrollmentSourceError {
                startup: Some(startup),
                parent: feed.and_then(|source| source.close().err()),
                authority_close: None,
                request_close: prepared.close().err(),
            }),
        }
    }
    /// Run only the configured exact operation. Root validates original bytes,
    /// physical binding, current plan/revision and mapped role under held guards.
    /// Authentication failure never falls back to a local bearer. Caller retains
    /// HTTP header/body ownership and owes cancellation/transport policy handling.
    pub fn call(
        &self,
        root: &RootStore,
        operation: &str,
        raw: &[u8],
        password: &[u8],
    ) -> Result<TrustReply, RootStoreError> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(raw)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if operation != self.prepared.request().operation().as_str()
            || digest != self.prepared.request().request_digest()
        {
            return Err(RootStoreError::Refused("trust-enrollment-operation"));
        }
        let mut context = Context::new();
        if let Some(feed) = &self.feed {
            let parent_head = feed.head().map_err(|error| {
                RootStoreError::TrustEnrollment(Box::new(
                    swarm_engine::TrustEnrollmentCallError::Authority(Use {
                        authority: Err(error),
                        action: None,
                    }),
                ))
            })?;
            context = context.with_parent_head(parent_head);
        }
        root.call_trust_as_enrolled(
            &self.prepared,
            &self.authority,
            &context,
            &self.head,
            password,
            raw,
        )
        .map_err(|e| RootStoreError::TrustEnrollment(Box::new(e)))
    }
    /// Close all owners after requests drain and preserve independent causes.
    /// This neither revokes the signed grant nor removes persisted account data.
    pub fn close(self) -> Result<(), TrustEnrollmentSourceError> {
        let authority_close = self.authority.close().err();
        let request_close = self.prepared.close().err();
        let parent = self.feed.and_then(|feed| feed.close().err());
        if parent.is_some() || authority_close.is_some() || request_close.is_some() {
            Err(TrustEnrollmentSourceError {
                parent,
                startup: None,
                authority_close,
                request_close,
            })
        } else {
            Ok(())
        }
    }
}
