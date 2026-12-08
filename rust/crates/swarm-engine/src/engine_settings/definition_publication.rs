//! Pinned definition publication key (v54).
//!
//! Purpose: let the operator of an execution Root name, through the Admin, the
//! one hybrid publication key (Ed25519 followed by ML-DSA-65) whose signed
//! definition packages this Root accepts. A classical key alone is refused.
//! Consumer: `RootStore::import_pinned_definition_package`.
//! Preconditions: decoded `EngineSettingsValues`.
//! Outputs: the decoded hybrid public key, or `None` when no key is pinned
//! (field absent before v54, or saved empty).
//! Errors: `settings-definition-publication-key-invalid` for anything that is
//! not the canonical unpadded base64url text of a complete hybrid public key
//! (valid non-weak Ed25519 half and ML-DSA-65 half of the exact size).
//! A pinned key grants nothing by itself: without the matching private key no
//! package can be signed, and an imported package is a ready plan only.
//! No side effects: no file, key store or network is read.
use super::{refuse, EngineSettingsError, EngineSettingsValues};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

impl EngineSettingsValues {
    /// Return the pinned publication key; see module docs for `None` and the
    /// refusal. Pure read with no fallback key.
    pub fn definition_publication_key(&self) -> Result<Option<crate::DefinitionVerifyingKey>, EngineSettingsError> {
        let Some(text) = self.definition_publication_public_key.as_deref() else {
            return Ok(None);
        };
        if text.is_empty() {
            return Ok(None);
        }
        let invalid = || refuse("settings-definition-publication-key-invalid");
        let raw = URL_SAFE_NO_PAD.decode(text).map_err(|_| invalid())?;
        let key = crate::DefinitionVerifyingKey::from_bytes(&raw).map_err(|_| invalid())?;
        if URL_SAFE_NO_PAD.encode(key.to_bytes()) != text {
            return Err(invalid());
        }
        Ok(Some(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(seed: u8) -> crate::DefinitionVerifyingKey {
        crate::DefinitionSigningKey::from_seeds(&[seed; 32], &[seed.wrapping_add(100); 32]).verifying_key()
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
        let bytes = key.to_bytes();
        s.definition_publication_public_key = Some(URL_SAFE_NO_PAD.encode(&bytes));
        s.validate().unwrap();
        assert_eq!(s.definition_publication_key().unwrap(), Some(key));
        let padded = format!("{}==", URL_SAFE_NO_PAD.encode(&bytes));
        let short = URL_SAFE_NO_PAD.encode(&bytes[..bytes.len() - 1]);
        // A classical Ed25519 key alone, however valid, is not a publication key.
        let classical_only = URL_SAFE_NO_PAD.encode(&bytes[..32]);
        let post_quantum_only = URL_SAFE_NO_PAD.encode(&bytes[32..]);
        for bad in ["not base64 !", "AAAA", padded.as_str(), short.as_str(), classical_only.as_str(), post_quantum_only.as_str(), " "] {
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
