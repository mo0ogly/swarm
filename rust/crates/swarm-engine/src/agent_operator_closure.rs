//! Explicit operator closure of a failed Agent whose supervisor is gone.
//!
//! FR — Un agent peut rester noté actif après la disparition de son superviseur
//! (redémarrage de la machine) alors que son journal de fin décrit un échec :
//! sortie incomplète, ou hôte d'un démarrage antérieur. `agent reconcile`
//! refuse ces cas par contrat. Ce module porte la demande explicite de
//! l'opérateur et les résultats publics ; les contrôles et l'écriture sont dans
//! `agent_completion_journal` (Linux). La demande est liée à l'empreinte du
//! journal d'origine : l'opérateur clôt ce qu'il a lu, rien d'autre.
//!
//! EN — An Agent can stay recorded as active after its supervisor vanished (a
//! machine reboot) while its completion journal describes a failure: incomplete
//! output, or a host tuple from an earlier boot. `agent reconcile` refuses
//! those cases by contract. This module carries the explicit operator request
//! and the public results; checks and the write live in
//! `agent_completion_journal` (Linux). The request is bound to the digest of
//! the original journal: the operator closes what was read, nothing else.
use crate::{
    model_wire::{Fields, Kind},
    AgentLaunchError as E,
};
use serde::{Deserialize, Serialize};

/// Operator closure request, version 1. No reason text, actor, outcome or
/// status is accepted: the engine derives them from the original journal and
/// the observed operator. Private fields keep consumers on the checked decoder.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct AgentClosureRequest {
    pub(crate) schema_version: i64,
    pub(crate) agent_id: String,
    pub(crate) receipt_sha256: String,
}
fn shape() -> Fields {
    &[
        ("schema_version", Kind::Int64),
        ("agent_id", Kind::String),
        ("receipt_sha256", Kind::String),
    ]
}
/// Strictly decode one closure request. Purpose: admit only the versioned
/// triple (schema, agent, bound receipt digest). Inputs: raw JSON bytes.
/// Output: the request. Errors: `agent-closure-request-invalid` for unknown
/// fields, wrong types, several documents, an invalid identifier or a digest
/// that is not lowercase SHA-256 hex; the decoding cause is retained. Effects:
/// none, no IO. Limits: a well-formed request proves nothing about the Agent,
/// its journal or the caller's authority.
pub fn decode_agent_closure_request(raw: &[u8]) -> Result<AgentClosureRequest, E> {
    let request: AgentClosureRequest = crate::work::decode_mode(raw, shape(), true)
        .map_err(|e| E::caused("agent-closure-request-invalid", e))?;
    if request.schema_version != 1
        || !swarm_identity_contract::name(request.agent_id.as_bytes())
        || !crate::provider_configuration::configuration_digest_valid(&request.receipt_sha256)
    {
        return Err(E::Refused("agent-closure-request-invalid"));
    }
    Ok(request)
}
/// What a closure would bind to, read without any write. `receipt_sha256` is
/// the value the operator copies into the request. `outcome` is the terminal
/// status the closure would record; it is never `completed`. `owner_proof`
/// names the absence proof the engine established. `repository_check` is
/// `verified` when the Work has a managed repository and its after-execution
/// worker check passed in this preview, `not-managed` when the Work has none;
/// a failed check refuses the preview instead. Identifiers only: no prompt,
/// capture, host tuple or process stamp is projected.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct AgentClosurePreview {
    pub schema_version: i64,
    pub agent_id: String,
    pub work_id: String,
    pub task_id: String,
    pub attempt_id: String,
    pub status: String,
    pub receipt_sha256: String,
    pub incomplete_output: bool,
    pub owner_proof: &'static str,
    pub outcome: &'static str,
    pub repository_check: &'static str,
}
/// One Agent recorded active, with what an operator closure of it would meet.
/// `closure` is `eligible` when the full preview passed (then `receipt_sha256`
/// and `repository_check` are set) and `refused` otherwise, with the stable
/// producer code in `refusal`. A refusal is the normal answer for an Agent
/// whose supervisor is alive (`agent-closure-owner-same-boot`) or that has no
/// original journal; it is not a defect. Identifiers and codes only.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct AgentClosureCandidate {
    pub agent_id: String,
    pub work_id: String,
    pub task_id: String,
    pub status: String,
    pub closure: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository_check: Option<&'static str>,
}
/// Result of a closure. `replayed` is true when the Agent already carried this
/// exact closure and nothing was written. The Agent is terminal and its task is
/// not accepted by this operation.
pub struct AgentClosureOutcome {
    pub agent: crate::Agent,
    pub replayed: bool,
    pub receipt_sha256: String,
    pub owner_proof: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Valid witness first, then each off-contract variant refuses.
    #[test]
    fn closure_request_is_strict() {
        let valid = serde_json::json!({"schema_version":1,"agent_id":"session","receipt_sha256":"a".repeat(64)});
        let decoded = decode_agent_closure_request(&serde_json::to_vec(&valid).unwrap()).unwrap();
        assert_eq!(decoded.agent_id, "session");
        for patch in [
            serde_json::json!({"schema_version":2}),
            serde_json::json!({"agent_id":""}),
            serde_json::json!({"agent_id":"bad id"}),
            serde_json::json!({"receipt_sha256":"A".repeat(64)}),
            serde_json::json!({"receipt_sha256":"abc"}),
            serde_json::json!({"reason":"free text"}),
            serde_json::json!({"outcome":"completed"}),
        ] {
            let mut request = valid.clone();
            request.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
            let error = decode_agent_closure_request(&serde_json::to_vec(&request).unwrap()).err().unwrap();
            assert_eq!(error.code(), "agent-closure-request-invalid", "{patch}");
        }
    }
}
