//! Pinned definition publication key (v54).
//!
//! Purpose: let the operator of an execution Root name, through the Admin, the
//! one Ed25519 public key whose signed definition packages this Root accepts.
//! Consumer: `RootStore::import_pinned_definition_package`.
//! Preconditions: decoded `EngineSettingsValues`.
//! Outputs: the 32 public key bytes, or `None` when no key is pinned (field
//! absent before v54, or saved empty).
//! Errors: `settings-definition-publication-key-invalid` for anything that is
//! not the canonical unpadded base64url text of a 32-byte, non-weak Ed25519
//! public key.
//! A pinned key grants nothing by itself: without the matching private key no
//! package can be signed, and an imported package is a ready plan only.
//! No side effects: no file, key store or network is read.
use super::{refuse, EngineSettingsError, EngineSettingsValues};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

impl EngineSettingsValues {
    /// Return the pinned publication key; see module docs for `None` and the
    /// refusal. Pure read with no fallback key.
    pub fn definition_publication_key(&self) -> Result<Option<[u8; 32]>, EngineSettingsError> {
        let Some(text) = self.definition_publication_public_key.as_deref() else {
            return Ok(None);
        };
        if text.is_empty() {
            return Ok(None);
        }
        let invalid = || refuse("settings-definition-publication-key-invalid");
        let raw = URL_SAFE_NO_PAD.decode(text).map_err(|_| invalid())?;
        let key: [u8; 32] = raw.try_into().map_err(|_| invalid())?;
        let verifying = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(|_| invalid())?;
        if verifying.is_weak() || URL_SAFE_NO_PAD.encode(key) != text {
            return Err(invalid());
        }
        Ok(Some(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(seed: u8) -> [u8; 32] {
        ed25519_dalek::SigningKey::from_bytes(&[seed; 32]).verifying_key().to_bytes()
    }

    #[test]
    fn installation_default_pins_no_key_at_the_current_schema() {
        let s = EngineSettingsValues::installation_defaults().unwrap();
        s.validate().unwrap();
        assert_eq!(s.schema_version(), 54);
        assert_eq!(s.definition_publication_public_key.as_deref(), Some(""));
        assert_eq!(s.definition_publication_key().unwrap(), None);
    }

    #[test]
    fn historical_document_has_no_field_and_no_key() {
        let s = super::super::historical_settings_fixture(53);
        assert!(s.definition_publication_public_key.is_none());
        assert_eq!(s.definition_publication_key().unwrap(), None);
    }

    #[test]
    fn a_valid_key_is_returned_and_anything_else_refuses() {
        let mut s = EngineSettingsValues::installation_defaults().unwrap();
        let key = public(7);
        s.definition_publication_public_key = Some(URL_SAFE_NO_PAD.encode(key));
        s.validate().unwrap();
        assert_eq!(s.definition_publication_key().unwrap(), Some(key));
        let padded = format!("{}=", URL_SAFE_NO_PAD.encode(key));
        let short = URL_SAFE_NO_PAD.encode([5u8; 31]);
        let weak = URL_SAFE_NO_PAD.encode([0u8; 32]);
        for bad in ["not base64 !", "AAAA", padded.as_str(), short.as_str(), weak.as_str(), " "] {
            s.definition_publication_public_key = Some(bad.into());
            assert_eq!(
                s.definition_publication_key().unwrap_err().reason(),
                "settings-definition-publication-key-invalid",
                "{bad:?}"
            );
            assert!(s.validate().is_err(), "{bad:?}");
        }
    }
}
