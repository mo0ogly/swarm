//! Optional persisted operator policy for Trust HTTP loopback effect connector
//! egress: explicit enable gate, loopback port allowlist, IO timeout in
//! milliseconds, and strict echoed `Idempotency-Key` response header toggle.
//!
//! Omission preserves historical `ConfigDigest` hashes and keeps policy-bound
//! connector dispatch fail-closed (`EgressDisabled`) until an I3 administrator
//! explicitly admits loopback ports and a non-zero timeout via
//! `config-preview`/`config-apply`. This policy governs loopback peers only;
//! non-loopback internet egress remains refused at the connector boundary.
use super::TrustError as E;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

/// Technical representation bound on the number of allowed loopback ports.
/// Exposed via `policy_bounds.http_egress.max_allowed_ports`; not a business cap.
pub const HTTP_EGRESS_MAX_ALLOWED_PORTS: usize = 64;

/// Technical representation bound on the connector IO timeout in milliseconds
/// (5 minutes). Exposed via `policy_bounds.http_egress.io_timeout_ms`.
pub const HTTP_EGRESS_MAX_IO_TIMEOUT_MS: u64 = 300_000;

/// Persisted operator policy governing Trust loopback HTTP effect egress.
/// Every field is mandatory when the block is present; unknown fields refuse.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpEgressPolicy {
    /// Fail-closed gate: `false` refuses all policy-governed HTTP egress.
    pub enabled: bool,
    /// Explicit unique loopback TCP ports (`1..=65535`). Empty list is
    /// permitted only while `enabled == false` (never acts as a wildcard).
    pub allowed_loopback_ports: Vec<u16>,
    /// Explicit connector IO timeout in milliseconds (`1..=300_000` when
    /// `enabled == true`; `0` allowed only while `enabled == false`).
    pub io_timeout_ms: u64,
    /// When `true`, responses lacking an echoed RFC 8941 `Idempotency-Key`
    /// header matching the request key are classified as `OutcomeUnknown`.
    pub require_idempotency_key_echo: bool,
}

/// An omitted optional block is allowed; explicit `null` is not a policy.
pub(crate) fn present<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<HttpEgressPolicy>, D::Error> {
    HttpEgressPolicy::deserialize(d).map(Some)
}

impl HttpEgressPolicy {
    /// Validate policy invariants without mutation or fallback defaults.
    ///
    /// Rejects port `0`, duplicate ports, more than `HTTP_EGRESS_MAX_ALLOWED_PORTS`
    /// entries, `io_timeout_ms > HTTP_EGRESS_MAX_IO_TIMEOUT_MS`, and an enabled
    /// policy with an empty allowlist or zero timeout (fail-closed).
    pub fn validate(&self) -> Result<(), E> {
        if self.allowed_loopback_ports.len() > HTTP_EGRESS_MAX_ALLOWED_PORTS {
            return Err(E::Invalid("trust-http-egress-allowlist-bound"));
        }
        let mut seen = BTreeSet::new();
        for &port in &self.allowed_loopback_ports {
            if port == 0 {
                return Err(E::Invalid("trust-http-egress-port-invalid"));
            }
            if !seen.insert(port) {
                return Err(E::Invalid("trust-http-egress-port-duplicate"));
            }
        }
        if self.io_timeout_ms > HTTP_EGRESS_MAX_IO_TIMEOUT_MS {
            return Err(E::Invalid("trust-http-egress-timeout-bound"));
        }
        if self.enabled {
            if self.allowed_loopback_ports.is_empty() {
                return Err(E::Invalid("trust-http-egress-allowlist-required"));
            }
            if self.io_timeout_ms == 0 {
                return Err(E::Invalid("trust-http-egress-timeout-required"));
            }
        }
        Ok(())
    }

    /// Return `true` iff egress is enabled and `port` is explicitly listed.
    pub fn admits_loopback_port(&self, port: u16) -> bool {
        self.enabled && port != 0 && self.allowed_loopback_ports.contains(&port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_disabled_and_enabled_http_egress_policies_strictly() {
        let disabled_empty = HttpEgressPolicy {
            enabled: false,
            allowed_loopback_ports: vec![],
            io_timeout_ms: 0,
            require_idempotency_key_echo: false,
        };
        assert!(disabled_empty.validate().is_ok());
        assert!(!disabled_empty.admits_loopback_port(8080));

        // Disabled policy may retain previously configured ports and timeout.
        let disabled_retained = HttpEgressPolicy {
            enabled: false,
            allowed_loopback_ports: vec![8080, 9090],
            io_timeout_ms: 2_500,
            require_idempotency_key_echo: true,
        };
        assert!(disabled_retained.validate().is_ok());
        assert!(!disabled_retained.admits_loopback_port(8080));

        let enabled_ok = HttpEgressPolicy {
            enabled: true,
            allowed_loopback_ports: vec![8080, 9090],
            io_timeout_ms: 2_500,
            require_idempotency_key_echo: true,
        };
        assert!(enabled_ok.validate().is_ok());
        assert!(enabled_ok.admits_loopback_port(8080));
        assert!(enabled_ok.admits_loopback_port(9090));
        assert!(!enabled_ok.admits_loopback_port(8081));
        assert!(!enabled_ok.admits_loopback_port(0));

        // Fail-closed: enabled with empty allowlist or zero timeout MUST refuse.
        assert_eq!(
            HttpEgressPolicy {
                enabled: true,
                allowed_loopback_ports: vec![],
                io_timeout_ms: 2_000,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-allowlist-required"
        );
        assert_eq!(
            HttpEgressPolicy {
                enabled: true,
                allowed_loopback_ports: vec![8080],
                io_timeout_ms: 0,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-timeout-required"
        );
        // Port 0, duplicates, oversize allowlist and oversize timeout refuse even when disabled.
        assert_eq!(
            HttpEgressPolicy {
                enabled: false,
                allowed_loopback_ports: vec![0],
                io_timeout_ms: 0,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-port-invalid"
        );
        assert_eq!(
            HttpEgressPolicy {
                enabled: false,
                allowed_loopback_ports: vec![8080, 8080],
                io_timeout_ms: 0,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-port-duplicate"
        );
        assert_eq!(
            HttpEgressPolicy {
                enabled: false,
                allowed_loopback_ports: (1..=65).collect(),
                io_timeout_ms: 0,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-allowlist-bound"
        );
        assert_eq!(
            HttpEgressPolicy {
                enabled: false,
                allowed_loopback_ports: vec![8080],
                io_timeout_ms: HTTP_EGRESS_MAX_IO_TIMEOUT_MS + 1,
                require_idempotency_key_echo: false,
            }
            .validate()
            .unwrap_err()
            .reason(),
            "trust-http-egress-timeout-bound"
        );
    }
}
