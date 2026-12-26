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
    /// admission predicates (including persisted `http_egress` enablement and
    /// loopback port allowlist) under one shared read-only Trust reservation
    /// before any loopback TCP IO. Performs no mutation and does not substitute
    /// for Trust's authoritative write transition.
    pub(crate) fn preflight_trust_effect_bridge(
        &self,
        op: &str,
        action_id: &str,
        event_id: &str,
        token: &str,
        peer_port: Option<u16>,
        require_configured_egress: bool,
    ) -> Result<
        Result<swarm_engine::TrustBridgePreflight, swarm_engine::TrustBridgePreflightRefusal>,
        HttpServiceError,
    > {
        let store = RootStore::open(&self.root, false).map_err(|e| root("trust-open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            store
                .trust_preflight_effect_bridge_for_port(
                    op,
                    action_id,
                    event_id,
                    token,
                    peer_port,
                    require_configured_egress,
                )
                .map_err(|e| root("trust-effect-preflight", e))
        })();
        close(result, store.close())
    }
}
