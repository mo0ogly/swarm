//! Persisted SPIFFE / SVID federation and Workload API operator policy (v57).
//!
//! All parameters are explicitly persisted in `EngineSettings`, validated
//! authoritatively across engine, API, CLI, and Admin UI, and fail closed by
//! default (`spiffe_federation_enabled = 0`, empty trust-domain allowlist).
//! Historical settings documents prior to v57 remain disabled without silently
//! adopting runtime defaults.

use super::{nonnegative, refuse, EngineSettingsError, EngineSettingsValues};
use serde::Serialize;
use std::collections::BTreeSet;

/// Effective persisted SPIFFE federation and Workload API operator policy.
///
/// Pure configuration data; enabling federation never grants scope closure,
/// revocation, or evidence-read rights without a verified mandatory hybrid
/// `Ed25519 + ML-DSA-65` federated proof and an active scope mandate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpiffeFederationPolicy {
    /// Whether federated SPIFFE/SVID authentication is enabled for this Root.
    pub enabled: bool,
    /// Configured SPIRE Agent Workload API socket (`unix:///...` or absolute path).
    pub workload_socket_path: String,
    /// Explicit allowlist of lowercase SPIFFE trust domains admitted by this Root.
    pub allowed_trust_domains: Vec<String>,
    /// Expected JWT-SVID audience when JWT-SVIDs are accepted.
    pub expected_audience: String,
    /// Explicit per-RPC Workload API timeout in seconds (`0` only when historical v<=56 absent).
    pub workload_timeout_seconds: u64,
    /// Explicit maximum gRPC response payload size in bytes (`0` only when historical v<=56 absent).
    pub workload_max_response_bytes: usize,
}

impl SpiffeFederationPolicy {
    /// Authoritatively enforce the persisted v57 policy before accepting a
    /// federated SPIFFE operation for `trust_domain` (and optional `jwt_audience`).
    pub fn enforce_federated_access(
        &self,
        trust_domain: &str,
        jwt_audience: Option<&str>,
    ) -> Result<(), crate::LateDecisionError> {
        if !self.enabled {
            return Err(crate::LateDecisionError::Spiffe(
                "spiffe-policy-federation-disabled",
            ));
        }
        if !self
            .allowed_trust_domains
            .iter()
            .any(|td| td == trust_domain)
        {
            return Err(crate::LateDecisionError::Spiffe(
                "spiffe-policy-trust-domain-denied",
            ));
        }
        if let Some(aud) = jwt_audience {
            if self.expected_audience.is_empty() || aud != self.expected_audience {
                return Err(crate::LateDecisionError::Spiffe(
                    "spiffe-policy-audience-denied",
                ));
            }
        }
        Ok(())
    }

    /// Build a [`crate::WorkloadApiConfig`] strictly from this persisted policy.
    pub fn workload_api_config(&self) -> Result<crate::WorkloadApiConfig, crate::LateDecisionError> {
        if !self.enabled {
            return Err(crate::LateDecisionError::Spiffe(
                "spiffe-policy-federation-disabled",
            ));
        }
        Ok(crate::WorkloadApiConfig {
            socket_path: self.workload_socket_path.clone(),
            timeout: std::time::Duration::from_secs(self.workload_timeout_seconds),
            max_response_bytes: self.workload_max_response_bytes,
        })
    }
}

impl EngineSettingsValues {
    /// Whether any v57 SPIFFE federation policy field is present on this document.
    pub fn has_spiffe_federation_settings(&self) -> bool {
        self.spiffe_federation_enabled.is_some()
            || self.spiffe_workload_socket_path.is_some()
            || self.spiffe_allowed_trust_domains.is_some()
            || self.spiffe_expected_audience.is_some()
            || self.spiffe_workload_timeout_seconds.is_some()
            || self.spiffe_workload_max_response_bytes.is_some()
    }

    /// Authoritatively validate and return the persisted v57 SPIFFE federation
    /// policy. Historical documents before v57 return a disabled policy without
    /// silently adopting defaults.
    pub fn spiffe_federation_policy(&self) -> Result<SpiffeFederationPolicy, EngineSettingsError> {
        if !self.has_spiffe_federation_settings() {
            return Ok(SpiffeFederationPolicy {
                enabled: false,
                workload_socket_path: String::new(),
                allowed_trust_domains: Vec::new(),
                expected_audience: String::new(),
                workload_timeout_seconds: 0,
                workload_max_response_bytes: 0,
            });
        }
        let missing = || refuse("settings-spiffe-federation-incomplete");
        let enabled_raw = nonnegative(self.spiffe_federation_enabled.ok_or_else(missing)?)?;
        if !matches!(enabled_raw, 0 | 1) {
            return Err(refuse("settings-spiffe-federation-enabled-invalid"));
        }
        let enabled = enabled_raw == 1;

        let socket = self
            .spiffe_workload_socket_path
            .as_deref()
            .ok_or_else(missing)?;
        if socket.trim() != socket || socket.chars().any(char::is_control) {
            return Err(refuse("settings-spiffe-workload-socket-invalid"));
        }
        if !socket.is_empty() {
            let stripped = socket.strip_prefix("unix://").unwrap_or(socket);
            if !stripped.starts_with('/') {
                return Err(refuse("settings-spiffe-workload-socket-invalid"));
            }
        } else if enabled {
            return Err(refuse("settings-spiffe-workload-socket-required"));
        }

        let domains = self
            .spiffe_allowed_trust_domains
            .as_ref()
            .ok_or_else(missing)?;
        let mut seen = BTreeSet::new();
        for td in domains {
            if !swarm_identity_contract::spiffe_trust_domain(td.as_bytes()) {
                return Err(refuse("settings-spiffe-trust-domain-invalid"));
            }
            if !seen.insert(td.as_str()) {
                return Err(refuse("settings-spiffe-trust-domain-duplicate"));
            }
        }
        if enabled && domains.is_empty() {
            return Err(refuse("settings-spiffe-trust-domains-required"));
        }

        let audience = self
            .spiffe_expected_audience
            .as_deref()
            .ok_or_else(missing)?;
        if audience.trim() != audience || audience.chars().any(char::is_control) {
            return Err(refuse("settings-spiffe-expected-audience-invalid"));
        }

        let timeout_i64 = nonnegative(self.spiffe_workload_timeout_seconds.ok_or_else(missing)?)?;
        if timeout_i64 <= 0 {
            return Err(refuse("settings-spiffe-workload-timeout-invalid"));
        }
        let max_bytes_i64 =
            nonnegative(self.spiffe_workload_max_response_bytes.ok_or_else(missing)?)?;
        if max_bytes_i64 < 64 {
            return Err(refuse("settings-spiffe-workload-max-bytes-invalid"));
        }
        let max_bytes = usize::try_from(max_bytes_i64).map_err(EngineSettingsError::Count)?;

        Ok(SpiffeFederationPolicy {
            enabled,
            workload_socket_path: socket.to_owned(),
            allowed_trust_domains: domains.clone(),
            expected_audience: audience.to_owned(),
            workload_timeout_seconds: timeout_i64 as u64,
            workload_max_response_bytes: max_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{engine_settings::historical_settings_fixture, EngineSettingsValues, SettingCount};

    #[test]
    fn spiffe_federation_policy_historical_defaults_and_validation() {
        let old = historical_settings_fixture(56);
        assert!(!old.has_spiffe_federation_settings());
        let old_policy = old.spiffe_federation_policy().unwrap();
        assert!(!old_policy.enabled);
        assert_eq!(old.schema_version(), 56);

        let mut values = EngineSettingsValues::installation_defaults().unwrap();
        assert_eq!(values.schema_version(), 57);
        let default_policy = values.spiffe_federation_policy().unwrap();
        assert!(!default_policy.enabled);
        assert_eq!(default_policy.workload_timeout_seconds, 5);
        assert_eq!(default_policy.workload_max_response_bytes, 262_144);

        // Enabling without socket/domains fails closed.
        values.spiffe_federation_enabled = Some(SettingCount(1));
        assert_eq!(
            values.spiffe_federation_policy().unwrap_err().reason(),
            "settings-spiffe-workload-socket-required"
        );

        values.spiffe_workload_socket_path = Some("unix:///run/spire/sockets/agent.sock".into());
        assert_eq!(
            values.spiffe_federation_policy().unwrap_err().reason(),
            "settings-spiffe-trust-domains-required"
        );

        values.spiffe_allowed_trust_domains = Some(vec!["BAD.UPPER".into()]);
        assert_eq!(
            values.spiffe_federation_policy().unwrap_err().reason(),
            "settings-spiffe-trust-domain-invalid"
        );

        values.spiffe_allowed_trust_domains = Some(vec!["swarm.example.org".into()]);
        values.spiffe_expected_audience = Some("swarm-late-decision".into());
        let active = values.spiffe_federation_policy().unwrap();
        assert!(active.enabled);
        assert_eq!(active.allowed_trust_domains, vec!["swarm.example.org"]);
        assert!(values.validate().is_ok());

        // Zero timeout refuses.
        values.spiffe_workload_timeout_seconds = Some(SettingCount(0));
        assert_eq!(
            values.spiffe_federation_policy().unwrap_err().reason(),
            "settings-spiffe-workload-timeout-invalid"
        );
    }
}
