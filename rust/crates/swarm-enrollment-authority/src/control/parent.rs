//! An independent, externally pinned journal gates delegated Trust calls.
//! The grant issuer binds an exact child permission to its parent source.
use super::trust_action::{Identity, Request, Use};
use super::{Control, Error};
use sha2::{Digest, Sha256};
use std::path::Path;
use swarm_enrollment_state::{self as state, BoundJournal, Context, Head};
use swarm_identity_contract::{Permission, Principal, Scope};

/// Held source, selected only at protected startup. The operator must keep
/// the journal distinct from personal/business storage and outside Root backups.
pub struct Parent {
    source: BoundJournal,
    id: String,
    generation: i64,
    tag: String,
}

impl Parent {
    /// Open an existing signed source under independent pins. No head is
    /// learned or adopted. The caller retains the owner for explicit close.
    pub fn open(
        ctx: &Context,
        path: &Path,
        key: [u8; 32],
        project: [u8; 32],
        id: &str,
        generation: i64,
    ) -> Result<Self, state::Error> {
        if id.trim().is_empty() || id.chars().any(char::is_control) || generation <= 0 {
            return Err(state::Error::Context);
        }
        let mut h = Sha256::new();
        h.update(b"trust-parent-source-v1\0");
        h.update(key);
        h.update(project);
        h.update(generation.to_be_bytes());
        h.update(id.as_bytes());
        let tag = format!("{:x}", h.finalize());
        let source = BoundJournal::open(ctx, path, &key, project)?;
        Ok(Self {
            source,
            id: id.to_owned(),
            generation,
            tag,
        })
    }

    /// Build the exact resource to sign in the business grant. It cannot
    /// match a direct permission when the external source is omitted.
    pub fn permission(&self, request: &Request) -> Permission {
        let mut p = request.permission();
        p.resource = format!("trust-delegated-v1/{}/{}", self.tag, p.resource);
        p
    }

    /// Canonical parent intent for the trusted issuer. Excludes the fresh
    /// physical nonce, which the signed child permission binds separately.
    /// No grant, storage mutation or principal authentication is performed.
    pub fn intent(
        request: &Request,
        principal: &Principal,
        scope: &Scope,
        project: &str,
        revision: i64,
    ) -> Result<Vec<u8>, Error> {
        swarm_wire_json::encode(&(
            "trust-parent-intent-v1",
            principal,
            scope,
            project,
            revision,
            request.operation().as_str(),
            request.request_digest(),
        ))
        .map_err(|_| Error::Binding)
    }

    /// Close after all startup users have finished. Busy/close errors are
    /// explicit. A closed source cannot be replaced implicitly.
    pub fn close(&self) -> Result<(), state::Error> {
        self.source.close()
    }
}

impl Control {
    /// Check the current parent after personal authentication and before the
    /// child grant. Keep both reservations across the Root callback. Preserve
    /// any result and inner failure even if parent completion subsequently fails.
    pub(crate) fn delegated<T, E>(
        &self,
        proof: &crate::credentials::Proof<'_>,
        ctx: &Context,
        head: &Head,
        request: &Request,
        parent: &Parent,
        expected: &Head,
        f: impl for<'a> FnOnce(&Identity<'a>) -> Result<T, E>,
    ) -> Use<T, E> {
        let mut used = Use {
            authority: Ok(()),
            action: None,
        };
        let result = parent
            .source
            .with_active(ctx, expected, &parent.id, |record| {
                used.authority = Err(Error::Binding);
                if record.enrolled_sequence != parent.generation {
                    return Ok(());
                }
                let intent = match Parent::intent(
                    request,
                    &self.binding.principal,
                    &self.binding.scope,
                    &self.project,
                    self.binding.trust_revision,
                ) {
                    Ok(body) => body,
                    Err(e) => {
                        used.authority = Err(e);
                        return Ok(());
                    }
                };
                if record.body != intent {
                    return Ok(());
                }
                used = self.trust_action(proof, ctx, head, request, &parent.permission(request), f);
                Ok(())
            });
        if let Err(cause) = result {
            used.authority = Err(Error::Parent {
                cause,
                inner: used.authority.err().map(Box::new),
            });
        }
        used
    }
}
pub mod feed;
