//! Preparation bound of a native validation control's private helper (v56).
use super::{nonnegative, refuse, EngineSettingsError, EngineSettingsValues, SettingCap};
use std::time::Duration;

impl EngineSettingsValues {
    /// Return the saved bound on a control's preparation, from the start of
    /// the control's run until its command actually starts (supervisor
    /// registration, Root opening, candidate re-observation, I0 confinement). `None` means no bound: a historical
    /// document without this field or an explicit null. Zero and negative
    /// values are refused (`settings-validation-preparation-timeout-invalid`).
    /// This bound is distinct from the control's own `timeout_seconds`, which
    /// covers its command only. No IO, fallback or authorization occurs here.
    pub fn validation_preparation_timeout(&self) -> Result<Option<Duration>, EngineSettingsError> {
        match self.validation_preparation_timeout_seconds {
            None | Some(SettingCap(None)) => Ok(None),
            Some(SettingCap(Some(seconds))) => match nonnegative(seconds)? {
                0 => Err(refuse("settings-validation-preparation-timeout-invalid")),
                positive => Ok(Some(Duration::from_secs(positive as u64))),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        engine_settings::historical_settings_fixture, EngineSettingsValues, SettingCap, SettingCount,
    };
    use std::time::Duration;

    /// Absence keeps no bound and the previous schema version; null is an
    /// explicit unbounded choice; zero refuses; a positive value is a bound.
    #[test]
    fn preparation_timeout_absent_null_zero_and_positive() {
        let old = historical_settings_fixture(55);
        assert_eq!(old.validation_preparation_timeout_seconds, None);
        assert_eq!(old.validation_preparation_timeout().unwrap(), None);
        assert_eq!(old.schema_version(), 55);
        let mut values = EngineSettingsValues::installation_defaults().unwrap();
        assert_eq!(values.schema_version(), 56);
        assert_eq!(values.validation_preparation_timeout().unwrap(), Some(Duration::from_secs(600)));
        values.validation_preparation_timeout_seconds = Some(SettingCap(None));
        assert_eq!(values.validation_preparation_timeout().unwrap(), None);
        assert_eq!(values.schema_version(), 56);
        values.validation_preparation_timeout_seconds = Some(SettingCap(Some(SettingCount(0))));
        assert_eq!(
            values.validation_preparation_timeout().unwrap_err().reason(),
            "settings-validation-preparation-timeout-invalid"
        );
        assert!(values.validate().is_err());
        values.validation_preparation_timeout_seconds = Some(SettingCap(Some(SettingCount(600))));
        assert_eq!(values.validation_preparation_timeout().unwrap(), Some(Duration::from_secs(600)));
    }
}
