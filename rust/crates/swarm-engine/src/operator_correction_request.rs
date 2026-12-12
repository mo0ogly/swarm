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

/// Content-free lifecycle event shared by the register and activity reader.
/// Stored data is not authority. Unknown fields, names, states, sequences or
/// timestamps refuse; the correction text never belongs in this structure.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CorrectionTransition {
    pub schema_version: i64,
    pub correction_id: String,
    pub task_id: String,
    pub attempt_id: String,
    pub delivered_attempt: Option<String>,
    pub state: String,
    pub sequence: i64,
    pub at: String,
}
impl CorrectionTransition {
    /// Validate the protocol envelope without IO or policy changes.
    pub(crate) fn validate(&self) -> Result<(), AgentLaunchError> {
        if self.schema_version != 1 || self.sequence < 1
            || ![&self.correction_id,&self.task_id,&self.attempt_id].into_iter().all(|v| named(v))
            || !matches!(self.state.as_str(), "recorded"|"delivered"|"stale"|"withdrawn")
            || (self.state == "delivered") != self.delivered_attempt.is_some()
            || self.delivered_attempt.as_deref().is_some_and(|v| !named(v))
            || swarm_wire_json::go_rfc3339::parse(&self.at).is_err()
        { return Err(AgentLaunchError::Refused("operator-correction-event-invalid")); }
        Ok(())
    }
}

/// Observe an explicit correction identifier as a complete engine-name token.
/// A textual instruction substring, a prefixed/suffixed identifier or an empty
/// identifier never counts. This observes a report reference only, granting no
/// authority and proving neither agent acceptance nor application.
pub(crate) fn report_reference(contents: &str, id: &str) -> bool {
    named(id) && contents.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .any(|token| token == id)
}

#[cfg(test)]
mod citation_tests {
    /// Valid reference precedes no-reference, short text and embedded-name
    /// controls; punctuation is a boundary, engine-name characters are not.
    #[test]
    fn correction_reference_requires_exact_identifier_token() {
        let id="correction-1";
        assert!(super::report_reference("Referenced (correction-1).",id));
        for text in ["rapport terminé","prefixcorrection-1","correction-1suffix","correction-10","correction-1_other"] {
            assert!(!super::report_reference(text,id),"{text}");
        }
        assert!(!super::report_reference("a report","correction-1"));
        assert!(!super::report_reference("any report",""));
    }
}
