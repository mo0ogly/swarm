//! Reconciliation mode of a retained review whose owner has departed (v55).
//!
//! Purpose: let the operator decide, through the Admin, whether the automatic
//! review selector may itself reconcile a running review that its owner left
//! behind, instead of waiting for an explicit `task review-reconcile`.
//! Consumer: `RootStore::run_next_mission_review`.
//! Preconditions: decoded `EngineSettingsValues`.
//! Outputs: `false` for mode `0` (explicit operator reconciliation) and for a
//! document that predates v55; `true` for mode `1`.
//! Errors: `settings-review-reconciliation-mode-invalid` for any saved value
//! outside the closed 0/1 vocabulary; null, negative and malformed strings
//! already refuse at decode.
//! The mode grants nothing by itself: the selector still requires the
//! engine's own proof that the owner departed and a recorded original, and
//! the reconciliation applies that original without any reviewer call,
//! acceptance, refund or budget change.
//! No side effects: no IO, journal adoption or migration occurs here.
use super::{refuse, EngineSettingsError, EngineSettingsValues};

impl EngineSettingsValues {
    /// Whether the automatic selector may reconcile a retained review whose
    /// owner has departed; see module docs for the values and the refusal.
    /// Historical absence is the manual mode, never an implicit adoption.
    pub fn review_departed_owner_reconciliation_automatic(&self) -> Result<bool, EngineSettingsError> {
        match self.review_departed_owner_reconciliation.map(|mode| mode.0) {
            None | Some(0) => Ok(false),
            Some(1) => Ok(true),
            Some(_) => Err(refuse("settings-review-reconciliation-mode-invalid")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_default_is_manual_at_the_current_schema() {
        let s = EngineSettingsValues::installation_defaults().unwrap();
        s.validate().unwrap();
        assert_eq!(s.schema_version(), 55);
        assert_eq!(s.review_departed_owner_reconciliation.map(|mode| mode.0), Some(0));
        assert!(!s.review_departed_owner_reconciliation_automatic().unwrap());
    }

    #[test]
    fn historical_document_has_no_field_and_stays_manual() {
        let s = super::super::historical_settings_fixture(54);
        assert!(s.review_departed_owner_reconciliation.is_none());
        assert!(!s.review_departed_owner_reconciliation_automatic().unwrap());
    }

    #[test]
    fn only_the_closed_vocabulary_is_accepted() {
        let base = serde_json::to_value(EngineSettingsValues::installation_defaults().unwrap()).unwrap();
        let with = |mode: &str| {
            let mut value = base.clone();
            value["review_departed_owner_reconciliation"] = serde_json::Value::String(mode.into());
            EngineSettingsValues::decode(&serde_json::to_vec(&value).unwrap())
        };
        assert!(!with("0").unwrap().review_departed_owner_reconciliation_automatic().unwrap());
        let automatic = with("1").unwrap();
        automatic.validate().unwrap();
        assert!(automatic.review_departed_owner_reconciliation_automatic().unwrap());
        // Decoding validates: a value outside the vocabulary never becomes a document.
        assert_eq!(with("2").unwrap_err().reason(), "settings-review-reconciliation-mode-invalid");
        assert!(with("-1").is_err());
        let mut forged = EngineSettingsValues::installation_defaults().unwrap();
        forged.review_departed_owner_reconciliation = Some(crate::SettingCount(2));
        assert_eq!(forged.review_departed_owner_reconciliation_automatic().unwrap_err().reason(), "settings-review-reconciliation-mode-invalid");
        assert!(forged.validate().is_err());
    }
}
