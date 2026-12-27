//! Per-action Biba reference monitor. Fixed simulated effects only; no provider,
//! Linux confinement or authority is conferred by deserializing its data.
pub(crate) mod authentication;
pub(crate) mod command;
pub(crate) mod audit;
pub(crate) mod config;
pub(crate) mod confidentiality;
pub(crate) mod data_policy;
pub(crate) mod extensions;
pub mod error;
pub(crate) mod http_egress;
pub(crate) mod http_idempotency;
pub(crate) mod json;
pub(crate) mod operations;
pub(crate) mod proof;
pub(crate) mod public_evidence;
pub(crate) mod proof_types;
pub(crate) mod response;
pub(crate) mod separation;
pub(crate) mod security;
pub(crate) mod state;
pub use error::TrustError;
pub use http_egress::{
    HttpEgressPolicy, HTTP_EGRESS_MAX_ALLOWED_PORTS, HTTP_EGRESS_MAX_IO_TIMEOUT_MS,
};
pub use operations::{
    TrustBridgePreflight, TrustBridgePreflightRefusal, TrustPostRemoteRecoveryPreflight,
};
pub use public_evidence::{
    CheckpointUpdate, PublicCheckpointRetention,
    verify as verify_public_trust, verify_checkpoint as verify_public_trust_checkpoint,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
/// Observable reply retained through Root close/output failures. Publication
/// describes recorded/replayed or uncertain state, never client receipt or a
/// new effect inferred from replay. The caller owes checked delivery.
pub struct TrustReply {
    pub bytes: Vec<u8>,
    pub publication: Option<&'static str>,
}
/// Hash complete bytes with SHA256. Domain separation belongs to each producer.
pub(crate) fn hash(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
/// Go-compatible JSON string escaping and typed field order; no authentication.
pub(crate) fn encoded<T: Serialize>(value: &T) -> Result<Vec<u8>, TrustError> {
    swarm_wire_json::encode(value).map_err(Into::into)
}
/// Digest the complete typed Go preimage, retaining encoding errors.
pub(crate) fn digest<T: Serialize>(value: &T) -> Result<String, TrustError> {
    encoded(value).map(|raw| hash(&raw))
}
/// Public wrapper over `digest` for served projections: the web layer binds a
/// reader authorization to the EXACT canonical bytes it is about to serve by
/// digesting the same serialized model here (one encoding+hash domain, no
/// second implementation). Inputs: any serializable engine model. Output: the
/// lowercase 64-hex digest of its canonical wire encoding. Errors: encoding
/// failures propagate typed `TrustError`. Limits: a digest binds bytes, not
/// meaning — provenance stays the CURRENT `blp-object-attribute` attribution
/// the reader guard consumes; this helper classifies nothing by itself.
pub fn digest_trust<T: Serialize>(value: &T) -> Result<String, TrustError> {
    digest(value)
}
/// Pure verification with a separately supplied symmetric key and anchor. No
/// Root, credentials, clock or provider is consulted; malformed/missing material
/// refuses. Integrity does not establish an independent checkpoint or time.
pub fn verify_trust(raw: &[u8]) -> Result<Vec<u8>, TrustError> {
    let c: command::Command = swarm_wire_json::decode(raw)?;
    let export = c.export.ok_or(TrustError::Invalid("export requis"))?;
    let anchor = c.anchor.ok_or(TrustError::Invalid("ancre requise"))?;
    let key = proof::decode_key(&c.verification_key)?;
    proof::verify(&export, &anchor, &key)?;
    encoded(
        &serde_json::json!({"schema_version":1,"verified":true,"simulation":true,"evidence_count":export.evidence.len(),"sequence":anchor.sequence,"hash":anchor.hash}),
    )
}
