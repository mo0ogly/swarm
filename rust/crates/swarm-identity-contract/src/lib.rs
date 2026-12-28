//! Native port of Go's `internal/identitycontract` data validation.
//!
//! Valid data does not authenticate a principal or grant authority. There is no
//! wire codec, journal, OS boundary or public Swarm command in this crate yet.
#![forbid(unsafe_code)]

/// Whether a raw Linux UID has an assignable numeric representation. The all-ones
/// UID (-1) is reserved by Linux; zero remains representable. This pure check does
/// no account lookup, namespace mapping, IO, authentication or authorization and
/// is not an operator policy ceiling. A true result is data only, never a grant.
pub fn linux_uid(value: u32) -> bool {
    value != u32::MAX
}

/// Existing identifier representation: 1..=100 ASCII bytes, not an execution policy.
pub fn name(value: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Opaque, nonempty UTF-8 without controls or leading/trailing Unicode whitespace.
pub fn text(value: &[u8]) -> bool {
    let Ok(value) = std::str::from_utf8(value) else {
        return false;
    };
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

/// A 32-byte digest's exact lowercase hexadecimal representation.
pub fn digest(value: &[u8]) -> bool {
    value.len() == 64
        && value
            .iter()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

/// Required URI scheme prefix for SPIFFE IDs (SPIFFE ID specification invariant).
pub const SPIFFE_URI_SCHEME: &str = "spiffe://";

/// Maximum interoperability length in bytes of a SPIFFE ID URI (SPIFFE spec).
/// Protocol representation bound, not an operator execution policy.
pub const SPIFFE_ID_MAX_BYTES: usize = 2048;

/// Maximum length in bytes of a SPIFFE trust domain name (RFC 3986 / SPIFFE spec).
/// Protocol representation bound, not an operator execution policy.
pub const SPIFFE_TRUST_DOMAIN_MAX_BYTES: usize = 255;

/// Validate a SPIFFE trust domain name (`1..=255` lowercase ASCII `[a-z0-9._-]`).
///
/// Pure syntactic check only; establishes neither federation trust nor authority.
pub fn spiffe_trust_domain(value: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= SPIFFE_TRUST_DOMAIN_MAX_BYTES
        && value.iter().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'-' | b'_')
        })
}

/// Validate a workload SPIFFE ID URI (`spiffe://<trust-domain>/<path>`).
///
/// Enforces the SPIFFE ID specification bounds: total length `<= 2048` bytes,
/// exact `spiffe://` scheme, valid lowercase trust domain (`1..=255` bytes),
/// non-empty workload path without trailing slash, empty segments, `.` or `..`
/// dot-segments, query (`?`), or fragment (`#`), and path bytes restricted to
/// `[A-Za-z0-9._-/]`. Pure syntactic check; proves no SVID authenticity or grant.
pub fn spiffe_id(value: &[u8]) -> bool {
    if value.len() > SPIFFE_ID_MAX_BYTES || !value.starts_with(SPIFFE_URI_SCHEME.as_bytes()) {
        return false;
    }
    let rest = &value[SPIFFE_URI_SCHEME.len()..];
    let Some(slash) = rest.iter().position(|&b| b == b'/') else {
        return false;
    };
    let td = &rest[..slash];
    let path = &rest[slash..];
    if !spiffe_trust_domain(td) || path.len() < 2 || path.ends_with(b"/") {
        return false;
    }
    for segment in path[1..].split(|&b| b == b'/') {
        if segment.is_empty() || segment == b"." || segment == b".." {
            return false;
        }
        if !segment
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return false;
        }
    }
    true
}

/// Structurally validated workload SPIFFE ID (`spiffe://<trust-domain>/<path>`).
///
/// Pure value object; holding a `SpiffeId` proves neither SVID verification nor
/// business authorization.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpiffeId {
    raw: String,
    trust_domain_end: usize,
}

impl SpiffeId {
    /// Parse and structurally validate a workload SPIFFE ID URI.
    pub fn parse(raw: &str) -> Option<Self> {
        if !spiffe_id(raw.as_bytes()) {
            return None;
        }
        let rest = &raw[SPIFFE_URI_SCHEME.len()..];
        let slash = rest.find('/')?;
        Some(Self {
            raw: raw.to_owned(),
            trust_domain_end: SPIFFE_URI_SCHEME.len() + slash,
        })
    }

    /// Return the full canonical SPIFFE ID URI (`spiffe://<trust-domain>/<path>`).
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Return the validated lowercase trust domain component without scheme.
    pub fn trust_domain(&self) -> &str {
        &self.raw[SPIFFE_URI_SCHEME.len()..self.trust_domain_end]
    }

    /// Return the trust domain URI (`spiffe://<trust-domain>`).
    pub fn trust_domain_uri(&self) -> &str {
        &self.raw[..self.trust_domain_end]
    }

    /// Return the validated workload path component starting with `/`.
    pub fn path(&self) -> &str {
        &self.raw[self.trust_domain_end..]
    }
}

/// Unauthenticated principal data. `valid` is structural validation only.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Principal {
    #[cfg_attr(feature = "serde", serde(rename = "principal_id"))]
    pub id: String,
    #[cfg_attr(feature = "serde", serde(rename = "principal_kind"))]
    pub kind: String,
    pub issuer: String,
    pub subject: String,
}

impl Principal {
    /// Construct a structurally validated federated SPIFFE service principal
    /// mapping a Swarm `principal_id` (`name`) to a workload [`SpiffeId`].
    ///
    /// Returns `None` if `id` does not satisfy [`name`]. Produces unauthenticated
    /// data only; never proves SVID verification or grants authority.
    pub fn spiffe_service(id: impl Into<String>, spiffe: &SpiffeId) -> Option<Self> {
        let id = id.into();
        let principal = Self {
            id,
            kind: "service".into(),
            issuer: spiffe.trust_domain_uri().into(),
            subject: spiffe.as_str().into(),
        };
        principal.valid().then_some(principal)
    }

    pub fn valid(&self) -> bool {
        if !name(self.id.as_bytes())
            || !text(self.issuer.as_bytes())
            || !text(self.subject.as_bytes())
        {
            return false;
        }
        match self.kind.as_str() {
            "local" => self.issuer == "urn:swarm:local" && self.subject == self.id,
            "human" | "service" => self.issuer != "urn:swarm:local",
            _ => false,
        }
    }
}

/// Plan scope. i64 matches Go's int on the observed Linux/amd64 reference.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Scope {
    pub work_id: String,
    pub plan_version: i64,
    pub plan_digest: String,
}

impl Scope {
    pub fn valid(&self) -> bool {
        name(self.work_id.as_bytes())
            && self.plan_version > 0
            && digest(self.plan_digest.as_bytes())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Permission {
    pub operation: String,
    pub resource: String,
}

impl Permission {
    pub fn valid(&self) -> bool {
        matches!(
            self.operation.as_str(),
            "agent.create"
                | "memory.read"
                | "memory.summarize"
                | "memory.transmit"
                | "tool.invoke"
                | "effect.execute"
        ) && text(self.resource.as_bytes())
            && !self
                .resource
                .bytes()
                .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']'))
    }
}

#[cfg(test)]
mod linux_uid_tests {
    /// Representation only: root and the maximum assignable value are not grants
    /// or existing account claims; the all-ones sentinel is the sole exclusion.
    #[test]
    fn linux_uid_representation_refuses_only_reserved_sentinel() {
        for uid in [0, 1, u32::MAX - 1] {
            assert!(super::linux_uid(uid));
        }
        assert!(!super::linux_uid(u32::MAX));
    }
}
