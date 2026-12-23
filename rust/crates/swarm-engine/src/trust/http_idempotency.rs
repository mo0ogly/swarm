//! Optional operator policy for HTTP `Idempotency-Key` conflict status.
//! Omission preserves the historical `409 Conflict` default without changing
//! prior configuration digests. Opt-in `422` aligns keyed HTTP request
//! conflicts with IETF `draft-ietf-httpapi-idempotency-key-header-09` §2.7
//! while keeping headerless JSON conflicts on `409` and preserving the durable
//! `idempotency_conflict` diagnostic code.
use super::TrustError as E;
use serde::{Deserialize, Deserializer, Serialize};

/// Historical default HTTP status for discordant idempotency-key reuse.
pub(crate) const CONFLICT_STATUS_409: u16 = 409;
/// Opt-in IETF HTTPAPI -09 HTTP status for discordant keyed `POST request` reuse.
pub(crate) const CONFLICT_STATUS_422: u16 = 422;

/// Persisted operator policy for keyed HTTP idempotency conflicts.
/// Every field is mandatory when the block is present; unknown fields refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HttpIdempotencyPolicy {
    pub conflict_status: u16,
}

/// An omitted optional block is allowed; explicit `null` is not a policy.
pub(crate) fn present<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<HttpIdempotencyPolicy>, D::Error> {
    HttpIdempotencyPolicy::deserialize(d).map(Some)
}

impl HttpIdempotencyPolicy {
    /// Validate that `conflict_status` is strictly `409` or `422`.
    /// Pure function: no IO, no mutation, no fallback to a default value.
    pub fn validate(&self) -> Result<(), E> {
        match self.conflict_status {
            CONFLICT_STATUS_409 | CONFLICT_STATUS_422 => Ok(()),
            _ => Err(E::Invalid("trust-http-idempotency-conflict-status")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_exact_supported_conflict_status_codes() {
        assert!(HttpIdempotencyPolicy {
            conflict_status: 409
        }
        .validate()
        .is_ok());
        assert!(HttpIdempotencyPolicy {
            conflict_status: 422
        }
        .validate()
        .is_ok());
        for bad in [0, 200, 400, 408, 418, 500] {
            let err = HttpIdempotencyPolicy {
                conflict_status: bad,
            }
            .validate()
            .unwrap_err();
            assert_eq!(err.reason(), "trust-http-idempotency-conflict-status");
        }
    }
}
