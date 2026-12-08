//! Validated P01 settings shared by the Admin, CLI and persisted settings journal.
use super::{nonnegative, refuse, EngineSettingsError, EngineSettingsValues, SettingCap};

/// Explicit limits for an output budget window. Applying the settings stores
/// this policy data. Use at an emission point still needs an authorized scope,
/// receiver, mandate and durable reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct P01OutputLimits {
    pub max_calls: i64,
    pub max_bytes: i64,
    pub window_seconds: i64,
}

impl EngineSettingsValues {
    /// Report whether any P01 field was stored, including an explicit null.
    /// This is a wire-version check and does not activate a budget.
    pub(super) fn has_p01_output_settings(&self) -> bool {
        self.p01_output_max_calls.is_some()
            || self.p01_output_max_bytes.is_some()
            || self.p01_output_window_seconds.is_some()
    }

    /// Return validated saved limits, or `None` for a historical document or an
    /// explicitly unconfigured group. Partial groups, negative values and a zero
    /// window are refused. A zero call or byte limit is an explicit upper bound.
    /// No fallback, IO, reservation or emission authorization occurs here.
    pub fn p01_output_limits(&self) -> Result<Option<P01OutputLimits>, EngineSettingsError> {
        match (
            self.p01_output_max_calls,
            self.p01_output_max_bytes,
            self.p01_output_window_seconds,
        ) {
            (None, None, None)
            | (Some(SettingCap(None)), Some(SettingCap(None)), Some(SettingCap(None))) => Ok(None),
            (
                Some(SettingCap(Some(calls))),
                Some(SettingCap(Some(bytes))),
                Some(SettingCap(Some(window))),
            ) => {
                let window_seconds = nonnegative(window)?;
                if window_seconds == 0 {
                    return Err(refuse("settings-p01-output-window-required"));
                }
                Ok(Some(P01OutputLimits {
                    max_calls: nonnegative(calls)?,
                    max_bytes: nonnegative(bytes)?,
                    window_seconds,
                }))
            }
            _ => Err(refuse("settings-p01-output-incomplete")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine_settings::historical_settings_fixture, EngineSettingsChange, EngineSettingsDocument,
        SettingCount,
    };

    #[test]
    fn p01_output_requires_an_explicit_complete_policy() {
        let old = historical_settings_fixture(52);
        assert_eq!(old.p01_output_limits().unwrap(), None);

        let mut values = EngineSettingsValues::installation_defaults().unwrap();
        assert_eq!(values.schema_version(), 54);
        assert_eq!(values.p01_output_limits().unwrap(), None);
        values.p01_output_max_calls = Some(SettingCap(Some(SettingCount(0))));
        assert_eq!(
            values.validate().unwrap_err().reason(),
            "settings-p01-output-incomplete"
        );
        values.p01_output_max_bytes = Some(SettingCap(Some(SettingCount(64))));
        values.p01_output_window_seconds = Some(SettingCap(Some(SettingCount(0))));
        assert_eq!(
            values.validate().unwrap_err().reason(),
            "settings-p01-output-window-required"
        );
        values.p01_output_window_seconds = Some(SettingCap(Some(SettingCount(60))));
        let reopened = EngineSettingsValues::decode(&serde_json::to_vec(&values).unwrap()).unwrap();
        assert_eq!(
            reopened.p01_output_limits().unwrap().unwrap(),
            P01OutputLimits {
                max_calls: 0,
                max_bytes: 64,
                window_seconds: 60,
            }
        );
    }

    #[test]
    fn p01_policy_reopens_from_the_settings_journal_with_exact_values() {
        let actor = "fixture/uid:1".to_owned();
        let at = "2026-11-30T12:00:00Z".to_owned();
        let before = EngineSettingsDocument::initial(
            historical_settings_fixture(52),
            actor.clone(),
            at.clone(),
        )
        .unwrap();
        let mut values = EngineSettingsValues::installation_defaults().unwrap();
        values.p01_output_max_calls = Some(SettingCap(Some(SettingCount(3))));
        let mut change = EngineSettingsChange {
            schema_version: values.schema_version(),
            event_id: "p01-fixture-policy".into(),
            expected_revision: before.revision,
            values,
            reason: "Configure a complete P01 fixture policy".into(),
            preview_token: String::new(),
        };
        assert_eq!(
            before.preview(&change).unwrap_err().reason(),
            "settings-p01-output-incomplete"
        );
        assert_eq!(before.values.p01_output_limits().unwrap(), None);

        let max_bytes = 9_007_199_254_740_993;
        change.values.p01_output_max_bytes = Some(SettingCap(Some(SettingCount(max_bytes))));
        change.values.p01_output_window_seconds = Some(SettingCap(Some(SettingCount(30))));
        let preview = before.preview(&change).unwrap();
        change.preview_token = preview.preview_token;
        let (saved, replayed) = before.apply(&change, actor.clone(), at.clone()).unwrap();
        assert!(!replayed);
        let reopened =
            EngineSettingsDocument::decode(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(reopened.revision, preview.proposed_revision);
        assert_eq!(
            reopened.values.p01_output_limits().unwrap(),
            Some(P01OutputLimits {
                max_calls: 3,
                max_bytes,
                window_seconds: 30,
            })
        );
        let (again, replayed) = reopened.apply(&change, actor, at).unwrap();
        assert!(replayed);
        assert_eq!(again.history.len(), reopened.history.len());
    }
}
