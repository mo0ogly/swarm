//! Native-session protected trust routes; bearer identity is a separate authority.
use super::{close, root, HttpServiceError, NativeHttpService, RouteBody};
use http::{Method, Request};
use swarm_engine::RootStore;
mod idempotency;
impl NativeHttpService {
    /// Decode only fixed operations behind Host/session/CSRF admission. No input
    /// selects a root, executable, URL or integrity authority. Close failures
    /// preserve the exact known trust publication, never a successful empty body.
    /// Object attribution is an explicit mutating I3/admin control intent whose
    /// bearer, revisions and label are checked by the existing engine producer.
    /// Its separate preview uses the same validation with a readonly Root and
    /// no publication; it never turns a refusal into an empty successful result.
    /// Session admission alone grants no classification or declassification rights.
    /// `security-show` uses the same I3/admin admission, shared read reservation
    /// and close path; its metadata includes no evidence-import or execution grant.
    /// Optional `Idempotency-Key` admission runs on `POST request` before opening
    /// the Root and refuses malformed, duplicate, mismatching or misplaced headers.
    pub(super) fn trust_actions(
        &self,
        r: &Request<Vec<u8>>,
    ) -> Result<RouteBody, HttpServiceError> {
        let op = if matches!(*r.method(), Method::GET | Method::HEAD) {
            "show"
        } else if r.method() == Method::POST {
            r.uri()
                .query()
                .and_then(|q| q.strip_prefix("action="))
                .ok_or(HttpServiceError::Refused("trust-action-required"))?
        } else {
            return Err(HttpServiceError::Method("GET, HEAD, POST"));
        };
        if !matches!(
            op,
            "show" | "security-show"
                | "export"
                | "anchor"
                | "verify"
                | "config-preview"
                | "config-apply"
                | "direct-write"
                | "elevate"
                | "elevate-integrity"
                | "mandate-create"
                | "mandate-revoke"
                | "request"
                | "approve"
                | "commit"
                | "reconcile"
                | "read-object"
                | "read-original"
                | "audit-transaction"
                | "blp-show" | "blp-policy-preview" | "blp-policy-apply" | "blp-check" | "blp-object-attribute" | "blp-object-attribute-preview" | "blp-preparation-check" | "blp-preparation-attribute" | "blp-preparation-input-attribute" | "blp-preparation-destination-attribute" | "blp-preparation-admit" | "blp-preparation-admission-show" | "blp-preparation-transport"
                | "public-anchor" | "public-verify" | "public-verify-checkpoint" | "evidence-key-prepare" | "evidence-key-activate" | "evidence-key-revoke"
        ) {
            return Err(HttpServiceError::Refused("trust-action-unknown"));
        }
        swarm_engine::check_command_input_size(r.body()).map_err(HttpServiceError::Input)?;
        if r.headers().get_all(http::header::AUTHORIZATION).iter().count()>1 { return Err(HttpServiceError::Refused("trust-authentication-header")); }
        // Retain original command bytes; the Trust engine owns durable replay.
        let has_idempotency_header = idempotency::validate(r, op)?;
        if matches!(*r.method(), Method::GET | Method::HEAD)
            && (r.uri().query().is_some() || !r.body().is_empty())
        {
            return Err(HttpServiceError::Refused("trust-read-query-or-body"));
        }
        if r.method() == Method::POST && matches!(op, "show" | "export" | "anchor") {
            let value: serde_json::Value =
                serde_json::from_slice(r.body()).map_err(HttpServiceError::Json)?;
            if !value.as_object().is_some_and(|v| v.is_empty()) {
                return Err(HttpServiceError::Refused("trust-read-body-invalid"));
            }
        }
        let verified = match op {
            "verify" => Some(swarm_engine::verify_trust(r.body())),
            "public-verify" => Some(swarm_engine::verify_public_trust(r.body())),
            "public-verify-checkpoint" => Some(swarm_engine::verify_public_trust_checkpoint(r.body())),
            _ => None,
        };
        if let Some(result) = verified {
            return result
                .map(RouteBody::plain)
                .map_err(|e| {
                    let operation = if op == "public-verify-checkpoint" {
                        "trust-verify-checkpoint"
                    } else {
                        "trust-verify"
                    };
                    root(operation, swarm_engine::RootStoreError::Trust(Box::new(e)))
                });
        }
        let readonly = matches!(
            op,
            "show" | "export" | "anchor" | "config-preview" | "read-object" | "read-original" | "public-anchor"
                | "blp-show" | "blp-policy-preview" | "blp-object-attribute-preview" | "blp-check" | "blp-preparation-check" | "blp-preparation-admission-show"
                | "blp-preparation-transport" | "security-show"
        );
        let store = RootStore::open(&self.root, !readonly).map_err(|e| root("trust-open", e))?;
        let mut publication = None;
        let result = (|| {
            self.check_binding(&store)?;
            let authorization = r
                .headers()
                .get(http::header::AUTHORIZATION)
                .map(|v| v.to_str().map_err(|_|HttpServiceError::Refused("trust-authentication-header")))
                .transpose()?.unwrap_or("");
            let mut reply = if op=="show" {
                store.trust_as_principal(op,r.body(),"").map_err(|e|root("trust-show",e))?
            } else if let Some(encoded)=authorization.strip_prefix("Enrollment ") {
                use base64::{Engine,engine::general_purpose::URL_SAFE_NO_PAD};
                let source=self.trust_enrollment.as_ref().ok_or(HttpServiceError::Refused("trust-enrollment-source-unavailable"))?;
                let mut password=zeroize::Zeroizing::new(Vec::new());
                URL_SAFE_NO_PAD.decode_vec(encoded, &mut password).map_err(|_|HttpServiceError::Refused("trust-enrollment-credential"))?;
                if password.is_empty() { return Err(HttpServiceError::Refused("trust-enrollment-credential")); }
                source.call(&store,op,r.body(),password.as_slice()).map_err(|e|root(if op=="request"&&has_idempotency_header{"trust-enrollment-keyed-request"}else{"trust-enrollment-command"},e))?
            } else if authorization.is_empty() || authorization.starts_with("Bearer ") {
                store.trust_as_principal(op, r.body(), authorization.strip_prefix("Bearer ").unwrap_or(""))
                    .map_err(|e| root(if op == "request" && has_idempotency_header { "trust-keyed-request" } else { "trust-command" }, e))?
            } else { return Err(HttpServiceError::Refused("trust-authentication-scheme")); };
            if let Some(source)=self.trust_enrollment.as_ref().filter(|_|op=="show") {
                let mut view:serde_json::Value=serde_json::from_slice(&reply.bytes).map_err(HttpServiceError::ResponseJson)?;
                view["identity_authentication"]["held_enrollment"]=source.capability();
                reply.bytes=serde_json::to_vec(&view).map_err(HttpServiceError::ResponseJson)?;
            }
            publication = reply.publication;
            let mut body = RouteBody::plain(reply.bytes);
            body.trust_publication = publication;
            Ok(body)
        })();
        let closed = store.close().map_err(|e| match publication {
            Some(publication) => swarm_engine::RootStoreError::TrustPublished {
                primary: Box::new(e),
                publication,
            },
            None => e,
        });
        close(result, closed)
    }

    /// Atomic read-only preflight for `TrustLoopbackEffectBridge` bound to
    /// this Root instance. Reuses the engine's exact `"commit"` / `"reconcile"`
    /// admission predicates under one shared read-only Trust reservation before
    /// any loopback TCP IO. Performs no mutation and does not substitute for
    /// Trust's authoritative write transition.
    pub(crate) fn preflight_trust_effect_bridge(
        &self,
        op: &str,
        action_id: &str,
        event_id: &str,
        token: &str,
    ) -> Result<
        Result<swarm_engine::TrustBridgePreflight, swarm_engine::TrustBridgePreflightRefusal>,
        HttpServiceError,
    > {
        let store = RootStore::open(&self.root, false).map_err(|e| root("trust-open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            store
                .trust_preflight_effect_bridge(op, action_id, event_id, token)
                .map_err(|e| root("trust-effect-preflight", e))
        })();
        close(result, store.close())
    }

    /// Run a bounded external effect callback under the engine's held shared
    /// Trust reservation on this physically bound Root.
    ///
    /// Preconditions: opens the Root read-only, verifies `check_binding`, and
    /// delegates last-use authority verification (authentication before
    /// revision, operation, resource, delegation chain, separation, proofs,
    /// `effect` role and Biba I2+ Invoke) to
    /// [`RootStore::with_trust_effect_admission`]. `sink` MUST NOT re-enter
    /// Trust with an exclusive writer (`reserve_trust(true)`) on the same Root
    /// (self-deadlock on the held shared `flock`). Any refusal before invoking
    /// `sink` guarantees zero external IO; secondary close errors retain both
    /// the typed primary refusal and the cleanup cause inside
    /// [`swarm_engine::TrustEffectAdmissionError::RefusedWithCleanup`], while
    /// close failures after `sink` ran preserve the exact callback outcome
    /// inside [`swarm_engine::TrustEffectAdmissionError::CloseFailedAfterUse`].
    pub(crate) fn with_trust_effect_admission<T, F>(
        &self,
        token: &str,
        action_id: &str,
        expected_revision: Option<i64>,
        sink: F,
    ) -> Result<T, swarm_engine::TrustEffectAdmissionError<T>>
    where
        F: FnOnce(&swarm_engine::TrustEffectAdmission) -> T,
    {
        use swarm_engine::{RootStoreError, TrustEffectAdmissionError as A};
        let store = RootStore::open(&self.root, false).map_err(A::Refused)?;
        if let Err(err) = self.check_binding(&store) {
            let primary = RootStoreError::Refused(err.code());
            return Err(match store.close() {
                Ok(()) => A::Refused(primary),
                Err(cleanup) => A::RefusedWithCleanup {
                    primary: Box::new(A::Refused(primary)),
                    cleanup,
                },
            });
        }
        let result = store.with_trust_effect_admission(token, action_id, expected_revision, sink);
        let closed = store.close();
        match (result, closed) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Ok(outcome), Err(cause)) => Err(A::CloseFailedAfterUse { outcome, cause }),
            (Err(A::CloseFailedAfterUse { outcome, cause }), Ok(())) => {
                Err(A::CloseFailedAfterUse { outcome, cause })
            }
            (Err(A::CloseFailedAfterUse { outcome, cause }), Err(cleanup)) => {
                Err(A::CloseFailedAfterUse {
                    outcome,
                    cause: RootStoreError::Cleanup {
                        primary: Some(Box::new(cause)),
                        cleanup: Box::new(cleanup),
                    },
                })
            }
            (Err(other), Ok(())) => Err(other),
            (Err(A::RefusedWithCleanup { primary, cleanup: first }), Err(second)) => {
                Err(A::RefusedWithCleanup {
                    primary,
                    cleanup: RootStoreError::Cleanup {
                        primary: Some(Box::new(first)),
                        cleanup: Box::new(second),
                    },
                })
            }
            (Err(other), Err(cleanup)) => Err(A::RefusedWithCleanup {
                primary: Box::new(other),
                cleanup,
            }),
        }
    }

    /// Run a bounded loopback-bridge `commit` sink under the engine's held
    /// shared Trust reservation (`reserve_trust(false)`) on this bound Root,
    /// combining `preflight_effect_bridge` with `expected_revision` and
    /// close-error / outcome preservation.
    pub(crate) fn with_trust_effect_bridge_commit<T, F>(
        &self,
        token: &str,
        action_id: &str,
        event_id: &str,
        expected_revision: Option<i64>,
        sink: F,
    ) -> Result<
        Result<T, swarm_engine::TrustBridgePreflightRefusal>,
        swarm_engine::TrustEffectAdmissionError<
            Result<T, swarm_engine::TrustBridgePreflightRefusal>,
        >,
    >
    where
        F: FnOnce(&swarm_engine::TrustBridgePreflight) -> T,
    {
        use swarm_engine::{RootStoreError, TrustEffectAdmissionError as A};
        let store = RootStore::open(&self.root, false).map_err(A::Refused)?;
        if let Err(err) = self.check_binding(&store) {
            let primary = RootStoreError::Refused(err.code());
            return Err(match store.close() {
                Ok(()) => A::Refused(primary),
                Err(cleanup) => A::RefusedWithCleanup {
                    primary: Box::new(A::Refused(primary)),
                    cleanup,
                },
            });
        }
        let result = store.with_trust_effect_bridge_commit(
            token,
            action_id,
            event_id,
            expected_revision,
            sink,
        );
        let closed = store.close();
        match (result, closed) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Ok(outcome), Err(cause)) => Err(A::CloseFailedAfterUse { outcome, cause }),
            (Err(A::CloseFailedAfterUse { outcome, cause }), Ok(())) => {
                Err(A::CloseFailedAfterUse { outcome, cause })
            }
            (Err(A::CloseFailedAfterUse { outcome, cause }), Err(cleanup)) => {
                Err(A::CloseFailedAfterUse {
                    outcome,
                    cause: RootStoreError::Cleanup {
                        primary: Some(Box::new(cause)),
                        cleanup: Box::new(cleanup),
                    },
                })
            }
            (Err(other), Ok(())) => Err(other),
            (Err(A::RefusedWithCleanup { primary, cleanup: first }), Err(second)) => {
                Err(A::RefusedWithCleanup {
                    primary,
                    cleanup: RootStoreError::Cleanup {
                        primary: Some(Box::new(first)),
                        cleanup: Box::new(second),
                    },
                })
            }
            (Err(other), Err(cleanup)) => Err(A::RefusedWithCleanup {
                primary: Box::new(other),
                cleanup,
            }),
        }
    }
}
