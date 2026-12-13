//! Worker file read preflight. This path cannot produce a data-bearing reply.
//! The existing supervisor writes its reply AFTER SQL/Trust release. A positive
//! read needs a separate guarded egress, not an ordinary TrustReply.
use super::native_task_scope::NativeExecutionContext;
use super::trust_store::{MAX_STATE, STATE};
use super::{finished, RootInstanceIdentity, RootStore, RootStoreError as R};
use crate::trust::{authentication, state::State, TrustError};
use crate::{check_biba, BibaAccess, Integrity};
use std::convert::Infallible;
use swarm_confidentiality::{Classification, Policy};

/// Versioned opcode. The target must come exclusively from the trusted owner.
pub(crate) const READ: &str = "file.read.v1";

/// Empty object only. No path, token, identity, classification, size or output
/// destination may be supplied by a worker. Input is broker-reserialized JSON.
pub(super) fn validate_input(raw: &[u8]) -> Result<(), R> {
    if raw != b"{}" {
        return Err(R::Refused("native-file-read-input-invalid"));
    }
    Ok(())
}

/// Check both mandatory label rules on the same object. Missing attribution
/// never defaults to a public level. Passing these rules is not a mandate,
/// proof of provenance or permission to send bytes to a process.
fn labels(
    policy: &Policy,
    subject: &str,
    integrity: i64,
    object: Option<(&Classification, Integrity)>,
) -> Result<(), R> {
    policy
        .check_read(subject, object.map(|(label, _)| label))
        .map_err(|e| R::Refused(e.code()))?;
    let (_, source) = object.ok_or(R::Refused("native-file-read-attribution-required"))?;
    // Trust identities admit I1..I3. Never truncate an invalid stored integer.
    let reader = match integrity {
        1 => Integrity::I1,
        2 => Integrity::I2,
        3 => Integrity::I3,
        _ => return Err(R::Refused("native-file-read-integrity-invalid")),
    };
    check_biba(reader, source, BibaAccess::Read)
        .map_err(|_| R::Refused("native-file-read-integrity-denied"))
}

/// Check the current native mapping and policy while the caller owns the
/// execution reservation. The recipient observation v1 carries no classified
/// copy or read mandate. Neither its hash nor a Git attribution can label it.
/// No path lookup, file open, publication or raw payload in the return type.
pub(super) fn preflight(
    store: &RootStore,
    original: &RootInstanceIdentity,
    context: &NativeExecutionContext,
) -> Result<Infallible, R> {
    let lock = store.directory.reserve_trust(false).map_err(R::Storage)?;
    let failure = |cause: TrustError| R::Trust(Box::new(cause));
    let result = (|| {
        if &store.instance()? != original {
            return Err(R::Refused("native-trust-source-refused"));
        }
        let raw = store
            .directory
            .read_bounded(STATE, MAX_STATE)
            .map_err(R::Storage)?;
        let state = State::decode(&raw).map_err(failure)?;
        state.validate().map_err(failure)?;
        state.require_supported().map_err(failure)?;
        let actor = authentication::authenticated(&state, authentication::Source::Native(context))
            .map_err(failure)?;
        let record = state
            .confidentiality
            .as_ref()
            .ok_or(R::Refused("paea-reader-policy-required"))?;
        let current = record.current().map_err(failure)?;
        if current.trust_revision() != state.revision {
            return Err(R::Refused("paea-reader-policy-stale"));
        }
        // No independently bound file label exists in the observation contract.
        labels(current.policy(), &actor.subject, actor.integrity, None)?;
        Err(R::Refused("native-file-read-egress-required"))
    })();
    finished(result, lock.close().map_err(R::Storage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_empty_input_is_admitted() {
        assert!(validate_input(b"{}").is_ok());
        for raw in [
            r#"{"path":"file"}"#,
            r#"{"level":"low"}"#,
            r#"{"uid":1}"#,
            r#"{"destination":"stdout"}"#,
            "null",
            "[]",
            "false",
        ] {
            assert!(validate_input(raw.as_bytes()).is_err());
        }
    }

    #[test]
    fn label_checks_require_both_rules_and_recover() {
        let policy: Policy = serde_json::from_value(serde_json::json!({
            "schema_version":1,
            "levels":[{"id":"low","name_fr":"Bas","name_en":"Low"},
                      {"id":"high","name_fr":"Haut","name_en":"High"}],
            "compartments":["lab"],
            "clearances":{"worker":{"level":"low","compartments":[]}}
        }))
        .unwrap();
        let low = Classification {
            level: "low".into(),
            compartments: vec![],
        };
        let high = Classification {
            level: "high".into(),
            compartments: vec![],
        };
        let lab = Classification {
            level: "low".into(),
            compartments: vec!["lab".into()],
        };
        let valid = || labels(&policy, "worker", 2, Some((&low, Integrity::I2)));
        assert!(valid().is_ok());
        assert!(labels(&policy, "worker", 2, None).is_err());
        assert!(labels(&policy, "worker", 2, Some((&low, Integrity::I1))).is_err());
        assert!(labels(&policy, "worker", 2, Some((&high, Integrity::I3))).is_err());
        assert!(labels(&policy, "worker", 2, Some((&lab, Integrity::I3))).is_err());
        assert!(labels(&policy, "other", 2, Some((&low, Integrity::I3))).is_err());
        assert!(valid().is_ok());
    }
}
