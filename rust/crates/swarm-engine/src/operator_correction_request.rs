//! Portable operator correction request: wire shape and strict decoding of
//! `task.correct` and `task.correct-withdraw`. Kept apart from the register
//! (`operator_correction`, Linux only, since it reuses the launch storage
//! helpers) so the Work engine can decode the request on every target.
//! Applying it is refused outside Linux before the mutation is recorded.
use crate::AgentLaunchError;

/// Engine identifiers only; free text is not an identifier.
fn named(value: &str) -> bool {
    swarm_identity_contract::name(value.as_bytes())
}

/// Public operator request: `task.correct` records `text` for the task's latest
/// attempt; `task.correct-withdraw` withdraws `correction_id` at the observed
/// `expected_sequence`. The other kind's fields must stay at their zero value.
/// Data only: it authenticates nobody and grants no right.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaskCorrectionRequest {
    pub schema_version: i64,
    pub event_id: String,
    pub expected_revision: i64,
    pub task_id: String,
    pub text: String,
    pub correction_id: String,
    pub expected_sequence: i64,
}

/// Wire fields of `TaskCorrectionRequest`; unknown fields refuse.
fn request_shape() -> crate::model_wire::Fields {
    use crate::model_wire::Kind;
    &[
        ("schema_version", Kind::Int64),
        ("event_id", Kind::String),
        ("expected_revision", Kind::Int64),
        ("task_id", Kind::String),
        ("text", Kind::String),
        ("correction_id", Kind::String),
        ("expected_sequence", Kind::Int64),
    ]
}

/// Strict decoding for `task.correct` (`withdraw == false`) or
/// `task.correct-withdraw`. Refuses with `operator-correction-request-invalid`
/// (cause kept) on unknown fields, bad types, schema other than 1, revision
/// below 1, invalid identifiers, an empty text when recording, or a field of
/// the other kind. Size is checked later against the saved policy. No IO.
pub fn decode_task_correction_request(raw: &[u8], withdraw: bool) -> Result<TaskCorrectionRequest, AgentLaunchError> {
    let r: TaskCorrectionRequest = crate::work::decode_mode(raw, request_shape(), true)
        .map_err(|e| AgentLaunchError::caused("operator-correction-request-invalid", e))?;
    let shape = if withdraw {
        r.text.is_empty() && named(&r.correction_id) && r.expected_sequence >= 1
    } else {
        !r.text.trim().is_empty() && r.correction_id.is_empty() && r.expected_sequence == 0
    };
    if r.schema_version != 1 || r.expected_revision < 1 || !named(&r.event_id) || !named(&r.task_id) || !shape {
        return Err(AgentLaunchError::Refused("operator-correction-request-invalid"));
    }
    Ok(r)
}
