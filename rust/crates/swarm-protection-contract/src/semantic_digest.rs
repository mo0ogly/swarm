//! Pure BF25 semantic digest codec — adopted decision "Construction arrêtée
//! BF25" (Swarm 00, 11 décembre 2026), digest lot only.
//!
//! What this module provides, and nothing else:
//!
//! * FIPS 202 SHA3-512 over the adopted `swarm-bf25-digest` framing, for the
//!   seven closed protocol domains with fixed arities. Fields are hashed as
//!   exact bytes: no Unicode or newline normalization, no NUL separation, no
//!   implicit termination, and no JSON serialization as a substitute for the
//!   frame. The codec does not validate UTF-8; producing the exact producer
//!   bytes is the caller's contract.
//! * The strict four-field version-1 digest reference JSON (`version`,
//!   `algorithm`, `domain`, `value` as 128 lowercase hex ASCII chars). This is
//!   one fixed encoding of validated fields, not a universal JSON
//!   canonicalization claim.
//! * The `pt2-`/`ba2-` canonical base64url identifiers (86 encoded chars, 90
//!   with prefix, no truncation) and the `blp-admission-v2-<86 chars>.receipt`
//!   technical name grammar.
//! * The persisted intent join string
//!   `bf25:1:sha3-512:swarm.bf25.intent.v2:<128 lowercase hex>`.
//!
//! Guarantees and non-goals:
//!
//! * Pure computation: no filesystem, network, SQL, clock, environment,
//!   provider, permission check, and no console or log output of any kind.
//!   Consumers must route [`SemanticDigestError::code`] values into their own
//!   diagnostics.
//! * Not a signature, not an authentication, not a BLP classifier and not a
//!   key-derivation function. Digest equality is a comparison under the hash collision assumptions;
//!   it proves neither byte identity nor authentication of a producer or caller.
//!   Consumers must enforce the expected domain explicitly
//!   ([`DigestReference::require_domain`] or the intent-specific helpers).
//! * No fallback algorithm, no negotiation, no operator size policy. Frame
//!   lengths are unsigned 64-bit big-endian with checked arithmetic; overflow
//!   is refused and no hidden maximum is imposed (size policies belong to the
//!   operator layer).
//! * SHA3-512 is fed chunk by chunk; the frame is never materialized as one
//!   buffer. Returned `String`s are fixed-size or proportional to validated
//!   fixed-size data. Rust's global allocator may abort on allocation
//!   failure; recovery is not promised by this module.
//! * Errors are [`SemanticDigestError`]: public `Display`, `Debug` and `code()`
//!   carry only static diagnostic codes, never input contents. The original
//!   serde_json/base64 cause stays reachable through
//!   [`std::error::Error::source`] for private diagnostics.
//!
//! This module is additive. It does not modify the PAEA `SCHEMA_VERSION`, the
//! legacy SHA-256 canonicalization path, or any historical format, and it
//! provides no downgrade path.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use sha3::{Digest, Sha3_512};
use std::{error::Error as StdError, fmt};

use crate::strict_json;

/// Scoped failure type for the BF25 digest codec. Kept separate from the
/// crate-wide [`crate::Error`] so JSON/base64 causes stay preserved here
/// without touching the PAEA error contract.
pub enum SemanticDigestError {
    /// The strict decoder rejected a reference. Its complete original error
    /// chain (which may quote caller input) is reachable only through
    /// `std::error::Error::source()`, never through Display/Debug/code.
    Contract(crate::Error),
    /// A base64url identifier or receipt-name body was invalid. The base64
    /// cause is reachable only through `std::error::Error::source()`.
    Base64(base64::DecodeError),
    /// A validated invariant failed; the payload-free static code is the whole
    /// public message and carries no cause.
    Invalid(&'static str),
}

impl SemanticDigestError {
    /// Stable shared diagnostic code: `Contract` maps to
    /// `bf25-reference-json-invalid`, `Base64` to `bf25-base64-invalid`, and
    /// `Invalid(code)` to its own code. Consumers route these codes; the codec
    /// itself emits no logs or console output.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Contract(_) => "bf25-reference-json-invalid",
            Self::Base64(_) => "bf25-base64-invalid",
            Self::Invalid(code) => code,
        }
    }
}

impl fmt::Display for SemanticDigestError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl fmt::Debug for SemanticDigestError {
    /// Renders only the stable code. Nested serde_json/base64 causes, which may
    /// quote caller input, stay behind `std::error::Error::source()`.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl StdError for SemanticDigestError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Contract(cause) => Some(cause),
            Self::Base64(cause) => Some(cause),
            Self::Invalid(_) => None,
        }
    }
}

/// The seven closed BF25 digest domains. The exact ASCII name and the field
/// count (arity) are protocol invariants:
///
/// | variant | exact name | arity |
/// |---|---|---|
/// | `Prompt` | `swarm.bf25.prompt.v2` | 1 |
/// | `Slice` | `swarm.bf25.slice.v2` | 1 |
/// | `Intent` | `swarm.bf25.intent.v2` | 1 |
/// | `TurnKey` | `swarm.bf25.turn-key.v2` | 2 |
/// | `AdmissionKey` | `swarm.bf25.admission-key.v2` | 3 |
/// | `AdmissionRequest` | `swarm.bf25.admission-request.v2` | 3 |
/// | `Policy` | `swarm.bf25.policy.v2` | 1 |
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum DigestDomain {
    /// Exact UTF-8 bytes of the assembled prompt.
    Prompt,
    /// Exact bytes of the slice `[start, end)`; origin and position are
    /// verified separately by the manifest, never here.
    Slice,
    /// Exact output of the retained typed producer after decode/validation.
    Intent,
    /// Preparation ID, event ID (both UTF-8).
    TurnKey,
    /// Principal, preparation ID, event ID (all UTF-8).
    AdmissionKey,
    /// Operation name, principal, typed request re-encoded by the retained
    /// single producer.
    AdmissionRequest,
    /// Bytes of the current policy codec, shared by producer and verifier.
    Policy,
}

impl DigestDomain {
    /// All domains, in the order fixed by the adopted decision.
    pub const ALL: [DigestDomain; 7] = [
        DigestDomain::Prompt,
        DigestDomain::Slice,
        DigestDomain::Intent,
        DigestDomain::TurnKey,
        DigestDomain::AdmissionKey,
        DigestDomain::AdmissionRequest,
        DigestDomain::Policy,
    ];

    /// Exact ASCII protocol name (the JSON `domain` value and the framing
    /// domain string). Contains only `a-z`, `0-9`, `.` and `-`, so it needs no
    /// JSON escaping.
    pub fn as_str(self) -> &'static str {
        match self {
            DigestDomain::Prompt => "swarm.bf25.prompt.v2",
            DigestDomain::Slice => "swarm.bf25.slice.v2",
            DigestDomain::Intent => "swarm.bf25.intent.v2",
            DigestDomain::TurnKey => "swarm.bf25.turn-key.v2",
            DigestDomain::AdmissionKey => "swarm.bf25.admission-key.v2",
            DigestDomain::AdmissionRequest => "swarm.bf25.admission-request.v2",
            DigestDomain::Policy => "swarm.bf25.policy.v2",
        }
    }

    /// Number of ordered byte fields the framing requires. The arity is part of
    /// the protocol; [`digest`] and [`frame_len`] refuse any other count.
    pub fn arity(self) -> usize {
        match self {
            DigestDomain::Prompt
            | DigestDomain::Slice
            | DigestDomain::Intent
            | DigestDomain::Policy => 1,
            DigestDomain::TurnKey => 2,
            DigestDomain::AdmissionKey | DigestDomain::AdmissionRequest => 3,
        }
    }

    /// Parse one exact protocol domain name. No case folding, aliasing or
    /// version fallback: unknown, uppercase or v1 names return `None`.
    pub fn from_name(name: &str) -> Option<DigestDomain> {
        DigestDomain::ALL
            .iter()
            .copied()
            .find(|domain| domain.as_str() == name)
    }
}

impl fmt::Display for DigestDomain {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}

impl fmt::Debug for DigestDomain {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

/// Digest algorithm fixed by the adopted decision; the only accepted
/// `algorithm` value in reference JSON. No fallback, no negotiation.
pub const DIGEST_ALGORITHM: &str = "sha3-512";

/// Canonical identifier prefix for the turn-key domain (`pt2-` + 86 base64url
/// chars = 90 chars).
pub const TURN_KEY_ID_PREFIX: &str = "pt2-";

/// Canonical identifier prefix for the admission-key domain (`ba2-` + 86
/// base64url chars = 90 chars).
pub const ADMISSION_KEY_ID_PREFIX: &str = "ba2-";

/// Exact v2 receipt-name prefix (`blp-admission-v2-`).
pub const RECEIPT_NAME_V2_PREFIX: &str = "blp-admission-v2-";

/// Reserved receipt-name space. Any name starting with this prefix that fails
/// its version grammar must be refused by the reader that encounters it —
/// never skipped. This module validates only the v2 grammar.
pub const RECEIPT_RESERVED_PREFIX: &str = "blp-admission-";

const RECEIPT_NAME_SUFFIX: &str = ".receipt";
const FRAME_LABEL: &[u8] = b"swarm-bf25-digest";
const ALGORITHM_NAME: &[u8] = b"sha3-512";
const FORMAT_VERSION: u16 = 1;
/// label(17) + zero(1) + U16 version(2) + U64 alg len(8) + alg(8)
/// + U64 domain len(8) + U64 count(8) = 52 fixed header bytes.
const FRAME_FIXED_OVERHEAD: u64 = 52;
const INTENT_JOIN_PREFIX: &str = "bf25:1:sha3-512:swarm.bf25.intent.v2:";
const DIGEST_LEN: usize = 64;
const HEX_VALUE_LEN: usize = 128;
const ID_BODY_LEN: usize = 86;
const HEX_ALPHABET: &[u8; 16] = b"0123456789abcdef";

/// Bytewise two-nibble lowercase encoding. Leading zeros are retained because
/// each byte is emitted independently; `LowerHex` is deliberately not assumed
/// for the 64-byte array (no such impl exists — E0277 counterexample kept by
/// PR269).
fn lower_hex(bytes: &[u8; DIGEST_LEN]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX_ALPHABET[(byte >> 4) as usize] as char);
        out.push(HEX_ALPHABET[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Decode one lowercase hex nibble; uppercase and non-hex bytes are refused.
fn hex_nibble(byte: u8) -> Result<u8, SemanticDigestError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(SemanticDigestError::Invalid("bf25-reference-value-hex")),
    }
}

/// Decode exactly 128 lowercase hex chars into 64 bytes.
/// Errors: `bf25-reference-value-length`, `bf25-reference-value-hex`.
fn decode_value_hex(text: &str) -> Result<[u8; DIGEST_LEN], SemanticDigestError> {
    let bytes = text.as_bytes();
    if bytes.len() != HEX_VALUE_LEN {
        return Err(SemanticDigestError::Invalid("bf25-reference-value-length"));
    }
    let mut value = [0u8; DIGEST_LEN];
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        value[index] = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
    }
    Ok(value)
}

/// Canonical unpadded base64url of 64 bytes: exactly 86 chars.
fn encode_id_body(value: &[u8; DIGEST_LEN]) -> String {
    URL_SAFE_NO_PAD.encode(value)
}

/// Decode and canonically re-encode an 86-char base64url body. The engine
/// already rejects padding and non-zero trailing bits; the re-encode equality
/// additionally enforces "recalculated and re-encoded identically" as adopted.
/// Errors: `bf25-canonical-id-length`, `bf25-base64-invalid` (cause preserved),
/// `bf25-canonical-id-noncanonical`.
fn decode_id_body(body: &str) -> Result<[u8; DIGEST_LEN], SemanticDigestError> {
    if body.len() != ID_BODY_LEN {
        return Err(SemanticDigestError::Invalid("bf25-canonical-id-length"));
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(SemanticDigestError::Base64)?;
    let value = <[u8; DIGEST_LEN]>::try_from(decoded.as_slice())
        .map_err(|_| SemanticDigestError::Invalid("bf25-canonical-id-length"))?;
    if URL_SAFE_NO_PAD.encode(value) != body {
        return Err(SemanticDigestError::Invalid(
            "bf25-canonical-id-noncanonical",
        ));
    }
    Ok(value)
}

/// Preserve the complete strict-decoder cause behind the safe BF25 code.
/// No variant is collapsed into a successful or cause-free fallback.
fn map_contract_error(err: crate::Error) -> SemanticDigestError {
    SemanticDigestError::Contract(err)
}

/// Stream the exact adopted framing through `emit` chunk by chunk. Preconditions:
/// `fields.len() == domain.arity()`. Errors: `bf25-frame-arity`,
/// `bf25-frame-length-overflow` (a field length does not fit U64). Emits no
/// padding, no terminator, no normalization; field bytes go through verbatim.
fn feed_frame<E: FnMut(&[u8])>(
    domain: DigestDomain,
    fields: &[&[u8]],
    emit: &mut E,
) -> Result<(), SemanticDigestError> {
    if fields.len() != domain.arity() {
        return Err(SemanticDigestError::Invalid("bf25-frame-arity"));
    }
    // Validate every conversion and the total before feeding any byte.
    let field_lens = fields
        .iter()
        .map(|field| {
            u64::try_from(field.len())
                .map_err(|_| SemanticDigestError::Invalid("bf25-frame-length-overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    frame_len(domain, &field_lens)?;
    let algorithm_len = u64::try_from(ALGORITHM_NAME.len())
        .map_err(|_| SemanticDigestError::Invalid("bf25-frame-length-overflow"))?;
    let domain_len = u64::try_from(domain.as_str().len())
        .map_err(|_| SemanticDigestError::Invalid("bf25-frame-length-overflow"))?;
    let count = u64::try_from(fields.len())
        .map_err(|_| SemanticDigestError::Invalid("bf25-frame-length-overflow"))?;
    emit(FRAME_LABEL);
    emit(&[0x00]);
    emit(&FORMAT_VERSION.to_be_bytes());
    emit(&algorithm_len.to_be_bytes());
    emit(ALGORITHM_NAME);
    let domain_bytes = domain.as_str().as_bytes();
    emit(&domain_len.to_be_bytes());
    emit(domain_bytes);
    emit(&count.to_be_bytes());
    for (field, len) in fields.iter().zip(field_lens) {
        emit(&len.to_be_bytes());
        emit(field);
    }
    Ok(())
}

/// Compute the BF25 digest value (64 bytes, FIPS 202 SHA3-512, untruncated).
///
/// Inputs: one closed [`DigestDomain`] and the ordered exact field byte slices.
/// Preconditions: `fields.len() == domain.arity()`; fields are the exact
/// producer bytes (no normalization of any kind is applied or expected here).
/// The header and each length/field chunk are fed directly into the hasher, so
/// the frame is never fully materialized and no maximum size is applied.
/// Errors: `bf25-frame-arity`, `bf25-frame-length-overflow`, or the defensive
/// `bf25-internal-digest-length` if the fixed-output hash contract is violated.
/// No IO, no clock, no authority, no logging. The output is a digest, not an
/// approval or an authentication.
pub fn digest(
    domain: DigestDomain,
    fields: &[&[u8]],
) -> Result<[u8; DIGEST_LEN], SemanticDigestError> {
    let mut hasher = Sha3_512::new();
    feed_frame(domain, fields, &mut |chunk| hasher.update(chunk))?;
    let out = hasher.finalize();
    let bytes: &[u8] = out.as_ref();
    let mut value = [0u8; DIGEST_LEN];
    if bytes.len() != value.len() {
        // Unreachable for Sha3_512 (fixed 64-byte output); defensive, no panic.
        return Err(SemanticDigestError::Invalid("bf25-internal-digest-length"));
    }
    value.copy_from_slice(bytes);
    Ok(value)
}

/// Checked total framing length in bytes for a domain and field lengths.
/// Planning/boundary helper only: it allocates nothing, caps nothing, and is
/// not an operator size policy. Preconditions: `field_lens.len() ==
/// domain.arity()`. Errors: `bf25-frame-arity`,
/// `bf25-frame-length-overflow` (U64 checked addition/multiplication refused).
pub fn frame_len(domain: DigestDomain, field_lens: &[u64]) -> Result<u64, SemanticDigestError> {
    const ARITY: SemanticDigestError = SemanticDigestError::Invalid("bf25-frame-arity");
    const OVERFLOW: SemanticDigestError =
        SemanticDigestError::Invalid("bf25-frame-length-overflow");
    if field_lens.len() != domain.arity() {
        return Err(ARITY);
    }
    let domain_len = u64::try_from(domain.as_str().len()).map_err(|_| OVERFLOW)?;
    let count = u64::try_from(field_lens.len()).map_err(|_| OVERFLOW)?;
    let mut total = FRAME_FIXED_OVERHEAD
        .checked_add(domain_len)
        .ok_or(OVERFLOW)?;
    let per_field_len_bytes = 8u64.checked_mul(count).ok_or(OVERFLOW)?;
    total = total.checked_add(per_field_len_bytes).ok_or(OVERFLOW)?;
    for &len in field_lens {
        total = total.checked_add(len).ok_or(OVERFLOW)?;
    }
    Ok(total)
}

/// Private strict wire DTO for reference JSON. Decoding goes exclusively
/// through [`crate::strict_json::decode`] (duplicate keys, unknown fields,
/// floats, trailing input refused) followed by explicit field validation.
/// It is deliberately not exported and [`DigestReference`] implements no
/// `serde::Deserialize`, so no public path can skip validation.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceWire {
    version: u64,
    algorithm: String,
    domain: String,
    value: String,
}

/// A validated BF25 digest reference: one closed domain plus the exact 64-byte
/// SHA3-512 digest value.
///
/// Fields are private and the type implements neither `serde::Deserialize` nor
/// any string-accepting constructor, so every existing instance passed the
/// strict JSON path or was built from typed parts. The type never stores the
/// hashed inputs. Debug redacts the value; explicit Display/to_json serializes
/// the reference and must only be sent to a recipient entitled to that data.
///
/// A reference is protocol data, not an approval: digest equality authenticates
/// nothing, and consumers must check the domain explicitly.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DigestReference {
    domain: DigestDomain,
    value: [u8; DIGEST_LEN],
}

impl DigestReference {
    /// Build a reference from a typed domain and an exact 64-byte value.
    /// Validated by construction; no parsing, no IO, no authority.
    pub fn from_parts(domain: DigestDomain, value: [u8; DIGEST_LEN]) -> Self {
        Self { domain, value }
    }

    /// The closed protocol domain of this reference.
    pub fn domain(&self) -> DigestDomain {
        self.domain
    }

    /// The exact 64-byte digest value.
    pub fn value(&self) -> &[u8; DIGEST_LEN] {
        &self.value
    }

    /// 128-char lowercase hex of the digest value; leading zeros are preserved
    /// bytewise. Allocates one `String` of fixed size.
    pub fn hex_value(&self) -> String {
        lower_hex(&self.value)
    }

    /// Explicit expected-domain check for consumers. Precondition before any
    /// use of a decoded reference: the consumer states the domain it tolerates.
    /// Errors: `bf25-reference-domain-mismatch`. No authority is granted by
    /// success; hashing equality is not authentication.
    pub fn require_domain(&self, expected: DigestDomain) -> Result<(), SemanticDigestError> {
        if self.domain == expected {
            Ok(())
        } else {
            Err(SemanticDigestError::Invalid(
                "bf25-reference-domain-mismatch",
            ))
        }
    }

    /// Strictly decode the four-field version-1 JSON reference using the
    /// crate's strict decoder. Inputs: raw JSON bytes of one whole object.
    /// Refused (with `bf25-reference-json-invalid` and the serde_json cause in
    /// `source()`): duplicate keys, unknown fields, missing fields, nulls,
    /// wrong types, floating-point numbers, trailing input. Refused with
    /// dedicated codes: version ≠ 1 (`bf25-reference-version-unsupported`),
    /// algorithm ≠ `sha3-512` (`bf25-reference-algorithm-unsupported`, no
    /// fallback), unknown domain (`bf25-reference-domain-unknown`), value not
    /// exactly 128 lowercase hex chars (`bf25-reference-value-length`,
    /// `bf25-reference-value-hex`). No IO, no side effects.
    pub fn from_json(raw: &[u8]) -> Result<Self, SemanticDigestError> {
        let wire: ReferenceWire = strict_json::decode(raw).map_err(map_contract_error)?;
        if wire.version != 1 {
            return Err(SemanticDigestError::Invalid(
                "bf25-reference-version-unsupported",
            ));
        }
        if wire.algorithm != DIGEST_ALGORITHM {
            return Err(SemanticDigestError::Invalid(
                "bf25-reference-algorithm-unsupported",
            ));
        }
        let domain = DigestDomain::from_name(&wire.domain).ok_or(SemanticDigestError::Invalid(
            "bf25-reference-domain-unknown",
        ))?;
        let value = decode_value_hex(&wire.value)?;
        Ok(Self { domain, value })
    }

    /// Strict decode with a mandatory caller-selected domain. Same errors as
    /// from_json plus domain-mismatch; no IO, permission or authenticity follows.
    pub fn from_json_for_domain(
        raw: &[u8],
        expected: DigestDomain,
    ) -> Result<Self, SemanticDigestError> {
        let reference = Self::from_json(raw)?;
        reference.require_domain(expected)?;
        Ok(reference)
    }

    /// Single canonical wire encoding with fixed member order
    /// `version, algorithm, domain, value`. Domain names come from the closed
    /// ASCII set and need no escaping (unit-tested). Allocates the hex buffer
    /// and the resulting JSON string.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"version\":1,\"algorithm\":\"{}\",\"domain\":\"{}\",\"value\":\"{}\"}}",
            DIGEST_ALGORITHM,
            self.domain.as_str(),
            self.hex_value()
        )
    }
}

impl fmt::Display for DigestReference {
    /// The canonical JSON wire form. Contains only protocol data (closed
    /// domain name and digest hex), never the hashed inputs.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.to_json())
    }
}

impl fmt::Debug for DigestReference {
    /// Redact the digest value from incidental diagnostics. No input is stored.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("DigestReference")
            .field("domain", &self.domain)
            .field("value", &"<redacted>")
            .finish()
    }
}

/// Build the canonical identifier for the key-carrying domains: 86 canonical
/// unpadded base64url chars of the 64-byte digest, prefixed `pt2-` (turn-key)
/// or `ba2-` (admission-key). The 90-char form fits the existing generic
/// validators (100-byte name bound, 128-byte preparation-key bound) per the
/// adopted decision; no truncation is performed. Errors:
/// `bf25-canonical-id-domain` for any other domain. No IO, no authority.
pub fn canonical_id(
    domain: DigestDomain,
    value: &[u8; DIGEST_LEN],
) -> Result<String, SemanticDigestError> {
    let prefix = match domain {
        DigestDomain::TurnKey => TURN_KEY_ID_PREFIX,
        DigestDomain::AdmissionKey => ADMISSION_KEY_ID_PREFIX,
        _ => return Err(SemanticDigestError::Invalid("bf25-canonical-id-domain")),
    };
    Ok(format!("{prefix}{}", encode_id_body(value)))
}

/// Parse a canonical v2 identifier. Exact prefixes, case-sensitive; legacy
/// `pt-`/`ba-` grammars are history readers elsewhere and are refused here.
/// Returns the decoded domain and the exact 64 digest bytes. Errors:
/// `bf25-canonical-id-prefix`, `bf25-canonical-id-length`,
/// `bf25-base64-invalid` (cause preserved), `bf25-canonical-id-noncanonical`.
/// A parsed identifier grants no right by itself.
pub fn parse_canonical_id(
    id: &str,
) -> Result<(DigestDomain, [u8; DIGEST_LEN]), SemanticDigestError> {
    let (domain, body) = if let Some(body) = id.strip_prefix(TURN_KEY_ID_PREFIX) {
        (DigestDomain::TurnKey, body)
    } else if let Some(body) = id.strip_prefix(ADMISSION_KEY_ID_PREFIX) {
        (DigestDomain::AdmissionKey, body)
    } else {
        return Err(SemanticDigestError::Invalid("bf25-canonical-id-prefix"));
    };
    let value = decode_id_body(body)?;
    Ok((domain, value))
}

/// Build the v2 receipt technical name from validated 64 digest bytes:
/// `blp-admission-v2-<86 base64url chars>.receipt`. The engine constructs and
/// resolves names itself; a name is never a caller-supplied path and carries no
/// read authority. Pure string construction, no IO.
pub fn receipt_name(value: &[u8; DIGEST_LEN]) -> String {
    format!(
        "{RECEIPT_NAME_V2_PREFIX}{}{RECEIPT_NAME_SUFFIX}",
        encode_id_body(value)
    )
}

/// Parse exactly the v2 receipt-name grammar and return the 64 digest bytes.
/// Errors: `bf25-receipt-name-prefix`, `bf25-receipt-name-suffix`,
/// `bf25-canonical-id-length`, `bf25-base64-invalid` (cause preserved),
/// `bf25-canonical-id-noncanonical`. Per the adopted decision, any name in the
/// reserved space that fails its version grammar is refused, never skipped;
/// this parser covers only v2 and confers no read authority.
pub fn parse_receipt_name(name: &str) -> Result<[u8; DIGEST_LEN], SemanticDigestError> {
    let body = name
        .strip_prefix(RECEIPT_NAME_V2_PREFIX)
        .ok_or(SemanticDigestError::Invalid("bf25-receipt-name-prefix"))?;
    let body = body
        .strip_suffix(RECEIPT_NAME_SUFFIX)
        .ok_or(SemanticDigestError::Invalid("bf25-receipt-name-suffix"))?;
    decode_id_body(body)
}

/// Whether a name lies in the reserved `blp-admission-` space at all. Readers
/// use this to distinguish "reserved and must satisfy a version grammar" from
/// "not a receipt name"; a `true` result imposes refusal duties on the reader,
/// it grants nothing.
pub fn receipt_name_is_reserved(name: &str) -> bool {
    name.starts_with(RECEIPT_RESERVED_PREFIX)
}

/// Encode the persisted intent join string for a validated reference:
/// `bf25:1:sha3-512:swarm.bf25.intent.v2:<128 lowercase hex>`. Preconditions:
/// the reference domain is `Intent`. Errors:
/// `bf25-reference-domain-mismatch`. The logical join remains `(provider,
/// decoded and validated reference)`; this fixed string exists only for the
/// persisted typed field, never as a length-guessing comparison key.
pub fn intent_join_string(reference: &DigestReference) -> Result<String, SemanticDigestError> {
    reference.require_domain(DigestDomain::Intent)?;
    Ok(format!("{INTENT_JOIN_PREFIX}{}", reference.hex_value()))
}

/// Parse exactly the intent join format above; any other algorithm, domain,
/// version, separator or hex content is refused. Inputs: one whole string.
/// Errors: `bf25-join-malformed` for the prefix, or the precise value length/hex code; no payload echoed. The
/// returned reference still has no authority; consumers must compare the
/// decoded `(provider, reference)` pair, not string prefixes.
pub fn parse_intent_join(join: &str) -> Result<DigestReference, SemanticDigestError> {
    const MALFORMED: SemanticDigestError = SemanticDigestError::Invalid("bf25-join-malformed");
    let hex = join.strip_prefix(INTENT_JOIN_PREFIX).ok_or(MALFORMED)?;
    let value = decode_value_hex(hex)?;
    Ok(DigestReference {
        domain: DigestDomain::Intent,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frozen empty-message witness from independent CPython _sha3/OpenSSL
    /// reference producers; provenance is retained with the vector fixture.
    const EMPTY_SHA3_512_REFERENCE: &str = "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a615b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26";

    /// Test-local hex encoder, independent of the implementation under test.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn ref_json(version: &str, algorithm: &str, domain: &str, value: &str) -> String {
        format!("{{\"version\":{version},\"algorithm\":\"{algorithm}\",\"domain\":\"{domain}\",\"value\":\"{value}\"}}")
    }

    fn assert_refused(raw: &str, expected_code: &'static str) {
        let err = DigestReference::from_json(raw.as_bytes()).unwrap_err();
        assert_eq!(err.code(), expected_code);
    }

    #[test]
    fn semantic_digest_error_is_a_std_error() {
        fn assert_error<E: StdError>() {}
        assert_error::<SemanticDigestError>();
    }

    #[test]
    fn domain_table_matches_adopted_protocol() {
        let expected = [
            (DigestDomain::Prompt, "swarm.bf25.prompt.v2", 1usize),
            (DigestDomain::Slice, "swarm.bf25.slice.v2", 1),
            (DigestDomain::Intent, "swarm.bf25.intent.v2", 1),
            (DigestDomain::TurnKey, "swarm.bf25.turn-key.v2", 2),
            (DigestDomain::AdmissionKey, "swarm.bf25.admission-key.v2", 3),
            (
                DigestDomain::AdmissionRequest,
                "swarm.bf25.admission-request.v2",
                3,
            ),
            (DigestDomain::Policy, "swarm.bf25.policy.v2", 1),
        ];
        assert_eq!(DigestDomain::ALL.len(), 7);
        for (domain, name, arity) in expected {
            assert_eq!(domain.as_str(), name);
            assert_eq!(domain.arity(), arity);
            assert_eq!(DigestDomain::from_name(name), Some(domain));
        }
        assert_eq!(DigestDomain::from_name("swarm.bf25.prompt.v1"), None);
        assert_eq!(DigestDomain::from_name("SWARM.BF25.PROMPT.V2"), None);
        assert_eq!(DigestDomain::from_name(""), None);
        // JSON-safe characters only, so to_json needs no escaping.
        for domain in DigestDomain::ALL {
            assert!(domain
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-'));
        }
    }

    #[test]
    fn frame_bytes_match_adopted_framing() {
        // Turn-key (two fields); the second field deliberately contains a
        // newline and a non-UTF-8 byte to pin byte-exactness: no normalization.
        let fields: [&[u8]; 2] = [b"prep-1", b"ev\n\x80"];
        let mut frame = Vec::new();
        feed_frame(DigestDomain::TurnKey, &fields, &mut |chunk| {
            frame.extend_from_slice(chunk)
        })
        .unwrap();
        // Hand-written expected bytes, no to_be_bytes, no shared helper.
        let mut expected = Vec::new();
        expected.extend_from_slice(b"swarm-bf25-digest");
        expected.extend_from_slice(&[0x00]);
        expected.extend_from_slice(&[0x00, 0x01]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 8]);
        expected.extend_from_slice(b"sha3-512");
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 22]);
        expected.extend_from_slice(b"swarm.bf25.turn-key.v2");
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 2]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 6]);
        expected.extend_from_slice(b"prep-1");
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 4]);
        expected.extend_from_slice(b"ev\n\x80");
        assert_eq!(frame, expected);
        assert_eq!(
            frame.len() as u64,
            frame_len(DigestDomain::TurnKey, &[6, 4]).unwrap()
        );
    }

    #[test]
    fn digest_refuses_wrong_arity() {
        assert_eq!(
            digest(DigestDomain::Prompt, &[]).unwrap_err().code(),
            "bf25-frame-arity"
        );
        let a: &[u8] = b"a";
        let b: &[u8] = b"b";
        let c: &[u8] = b"c";
        let d: &[u8] = b"d";
        assert_eq!(
            digest(DigestDomain::Prompt, &[a, b]).unwrap_err().code(),
            "bf25-frame-arity"
        );
        assert_eq!(
            digest(DigestDomain::TurnKey, &[a]).unwrap_err().code(),
            "bf25-frame-arity"
        );
        assert_eq!(
            digest(DigestDomain::AdmissionKey, &[a, b, c, d])
                .unwrap_err()
                .code(),
            "bf25-frame-arity"
        );
        assert_eq!(
            digest(DigestDomain::AdmissionRequest, &[a, b])
                .unwrap_err()
                .code(),
            "bf25-frame-arity"
        );
    }

    #[test]
    fn digest_accepts_empty_field_without_hidden_minimum() {
        let empty: &[u8] = b"";
        let mut frame = Vec::new();
        feed_frame(DigestDomain::Prompt, &[empty], &mut |c| {
            frame.extend_from_slice(c)
        })
        .unwrap();
        assert_eq!(frame.last(), Some(&0)); // field length 0 encoded verbatim
        assert!(digest(DigestDomain::Prompt, &[empty]).is_ok());
    }

    #[test]
    fn digest_equals_primitive_over_hand_built_frame() {
        // Composition pin, NOT an independent vector: expected = primitive over
        // hand-written literal frame bytes; the primitive is pinned by the independent
        // empty-message test. Independent full-frame vectors are the
        // versioned source fixture (see test below).
        let mut frame = Vec::new();
        frame.extend_from_slice(b"swarm-bf25-digest");
        frame.extend_from_slice(&[0x00, 0x00, 0x01]);
        frame.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 8]);
        frame.extend_from_slice(b"sha3-512");
        frame.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 20]);
        frame.extend_from_slice(b"swarm.bf25.prompt.v2");
        frame.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        frame.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 3]);
        frame.extend_from_slice(b"abc");
        let expected = Sha3_512::digest(&frame);
        let value = digest(DigestDomain::Prompt, &[b"abc"]).unwrap();
        assert_eq!(value.as_slice(), expected.as_slice());
        assert_eq!(
            frame.len() as u64,
            frame_len(DigestDomain::Prompt, &[3]).unwrap()
        );
    }

    #[test]
    fn sha3_512_primitive_matches_independent_empty_message() {
        // Independent expected bytes, not computed by this implementation.
        let out = Sha3_512::digest(b"");
        assert_eq!(hex(out.as_slice()), EMPTY_SHA3_512_REFERENCE);
    }

    #[test]
    fn frame_len_matches_layout_and_refuses_overflow_without_allocations() {
        assert_eq!(frame_len(DigestDomain::Prompt, &[3]).unwrap(), 83); // 52+20+8+3
        assert_eq!(frame_len(DigestDomain::TurnKey, &[5, 7]).unwrap(), 102);
        assert_eq!(frame_len(DigestDomain::Policy, &[0]).unwrap(), 80); // 52+20+8
        assert_eq!(
            frame_len(DigestDomain::Prompt, &[]).unwrap_err().code(),
            "bf25-frame-arity"
        );
        assert_eq!(
            frame_len(DigestDomain::Policy, &[u64::MAX])
                .unwrap_err()
                .code(),
            "bf25-frame-length-overflow"
        );
        assert_eq!(
            frame_len(DigestDomain::AdmissionRequest, &[u64::MAX, 0, 0])
                .unwrap_err()
                .code(),
            "bf25-frame-length-overflow"
        );
    }

    #[test]
    fn reference_json_round_trip_and_exact_wire_form() {
        let value = [0x07u8; 64];
        let reference = DigestReference::from_parts(DigestDomain::Intent, value);
        let expected = format!(
            "{{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.intent.v2\",\"value\":\"{}\"}}",
            hex(&value)
        );
        assert_eq!(reference.to_json(), expected);
        assert_eq!(
            DigestReference::from_json(expected.as_bytes()).unwrap(),
            reference
        );
        // Leading zeros survive the round trip bytewise.
        let mut zeros = [0u8; 64];
        zeros[1] = 0x0a;
        let zero_ref = DigestReference::from_parts(DigestDomain::Slice, zeros);
        assert!(zero_ref.to_json().contains("\"value\":\"000a"));
        assert_eq!(
            DigestReference::from_json(zero_ref.to_json().as_bytes()).unwrap(),
            zero_ref
        );
    }

    #[test]
    fn reference_json_accepts_exactly_the_seven_domains() {
        for domain in DigestDomain::ALL {
            let raw = ref_json("1", "sha3-512", domain.as_str(), &"00".repeat(64));
            let parsed = DigestReference::from_json(raw.as_bytes()).unwrap();
            assert_eq!(parsed.domain(), domain);
            assert_eq!(parsed.value(), &[0u8; 64]);
            assert!(parsed.hex_value().starts_with("00"));
        }
    }

    #[test]
    fn reference_json_refuses_duplicate_null_unknown_wrong_type_and_trailing() {
        let good_hex = "ab".repeat(64);
        let dup = format!("{{\"version\":1,\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.policy.v2\",\"value\":\"{good_hex}\"}}");
        assert_refused(&dup, "bf25-reference-json-invalid");
        assert!(DigestReference::from_json(dup.as_bytes())
            .unwrap_err()
            .source()
            .is_some());
        let unknown = format!("{{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.policy.v2\",\"value\":\"{good_hex}\",\"note\":\"n\"}}");
        assert_refused(&unknown, "bf25-reference-json-invalid");
        assert_refused(
            "{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.policy.v2\"}",
            "bf25-reference-json-invalid",
        );
        assert_refused(
            "{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.policy.v2\",\"value\":null}",
            "bf25-reference-json-invalid",
        );
        assert_refused(
            "{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":\"swarm.bf25.policy.v2\",\"value\":123}",
            "bf25-reference-json-invalid",
        );
        assert_refused(
            "{\"version\":1,\"algorithm\":\"sha3-512\",\"domain\":5,\"value\":\"\"}",
            "bf25-reference-json-invalid",
        );
        assert_refused(
            &ref_json("\"1\"", "sha3-512", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-json-invalid",
        );
        assert_refused(
            &ref_json("1.0", "sha3-512", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-json-invalid",
        );
        let raw = format!(
            "{}x",
            ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &good_hex)
        );
        assert_refused(&raw, "bf25-reference-json-invalid");
    }

    #[test]
    fn reference_json_refuses_version_algorithm_domain_and_value_variants() {
        let good_hex = "ab".repeat(64);
        assert_refused(
            &ref_json("2", "sha3-512", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-version-unsupported",
        );
        assert_refused(
            &ref_json("1", "sha-256", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-algorithm-unsupported",
        );
        assert_refused(
            &ref_json("1", "sha3-256", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-algorithm-unsupported",
        );
        assert_refused(
            &ref_json("1", "SHA3-512", "swarm.bf25.policy.v2", &good_hex),
            "bf25-reference-algorithm-unsupported",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.prompt.v1", &good_hex),
            "bf25-reference-domain-unknown",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "SWARM.BF25.POLICY.V2", &good_hex),
            "bf25-reference-domain-unknown",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "", &good_hex),
            "bf25-reference-domain-unknown",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &"AB".repeat(64)),
            "bf25-reference-value-hex",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &"ab".repeat(63)),
            "bf25-reference-value-length",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", ""),
            "bf25-reference-value-length",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", "abc"),
            "bf25-reference-value-length",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &"zz".repeat(64)),
            "bf25-reference-value-hex",
        );
        assert_refused(
            &ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &"é".repeat(64)),
            "bf25-reference-value-hex",
        );
    }

    #[test]
    fn error_public_surfaces_carry_no_input_payload() {
        let value = format!("{}TOPSECRET!", "ab".repeat(59));
        assert_eq!(value.len(), 128);
        let err = DigestReference::from_json(
            ref_json("1", "sha3-512", "swarm.bf25.policy.v2", &value).as_bytes(),
        )
        .unwrap_err();
        assert_eq!(err.code(), "bf25-reference-value-hex");
        assert_eq!(err.to_string(), "bf25-reference-value-hex");
        assert_eq!(format!("{err:?}"), "bf25-reference-value-hex");
        assert!(!err.to_string().contains("TOPSECRET"));
        assert!(!format!("{err:?}").contains("TOPSECRET"));
        assert!(err.source().is_none());
        let id = format!("pt2-{}!", "A".repeat(85));
        let err = parse_canonical_id(&id).unwrap_err();
        assert_eq!(err.code(), "bf25-base64-invalid");
        assert!(!err.to_string().contains('!'));
        assert!(!format!("{err:?}").contains('!'));
        assert!(err
            .source()
            .unwrap()
            .downcast_ref::<base64::DecodeError>()
            .is_some());
    }

    #[test]
    fn require_domain_refuses_cross_domain_use() {
        let reference = DigestReference::from_parts(DigestDomain::Prompt, [1u8; 64]);
        assert!(reference.require_domain(DigestDomain::Prompt).is_ok());
        assert_eq!(
            reference
                .require_domain(DigestDomain::Intent)
                .unwrap_err()
                .code(),
            "bf25-reference-domain-mismatch"
        );
        assert_eq!(
            intent_join_string(&reference).unwrap_err().code(),
            "bf25-reference-domain-mismatch"
        );
    }

    #[test]
    fn reference_display_and_debug_print_protocol_data_only() {
        let reference = DigestReference::from_parts(DigestDomain::Slice, [0x01u8; 64]);
        assert_eq!(reference.to_string(), reference.to_json());
        assert!(format!("{reference:?}").contains("<redacted>"));
        assert!(!format!("{reference:?}").contains(&reference.hex_value()));
    }

    #[test]
    fn canonical_ids_use_exact_prefixes_and_round_trip() {
        let value = [0x5au8; 64];
        let id = canonical_id(DigestDomain::TurnKey, &value).unwrap();
        assert_eq!(id.len(), 90);
        assert!(id.starts_with("pt2-"));
        assert_eq!(
            parse_canonical_id(&id).unwrap(),
            (DigestDomain::TurnKey, value)
        );
        let id = canonical_id(DigestDomain::AdmissionKey, &value).unwrap();
        assert_eq!(id.len(), 90);
        assert!(id.starts_with("ba2-"));
        assert_eq!(
            parse_canonical_id(&id).unwrap(),
            (DigestDomain::AdmissionKey, value)
        );
        assert_eq!(
            canonical_id(DigestDomain::Prompt, &value)
                .unwrap_err()
                .code(),
            "bf25-canonical-id-domain"
        );
        assert_eq!(
            canonical_id(DigestDomain::Intent, &value)
                .unwrap_err()
                .code(),
            "bf25-canonical-id-domain"
        );
    }

    #[test]
    fn canonical_id_parsing_refuses_legacy_prefix_and_noncanonical_forms() {
        let good = canonical_id(DigestDomain::TurnKey, &[9u8; 64]).unwrap();
        let body: String = good.chars().skip(4).collect();
        assert_eq!(body.len(), 86);
        // Legacy grammars stay legacy; this parser is v2-only.
        assert_eq!(
            parse_canonical_id(&format!("pt-{body}"))
                .unwrap_err()
                .code(),
            "bf25-canonical-id-prefix"
        );
        assert_eq!(
            parse_canonical_id(&format!("ba-{body}"))
                .unwrap_err()
                .code(),
            "bf25-canonical-id-prefix"
        );
        // Case-sensitive prefix.
        assert_eq!(
            parse_canonical_id(&format!("PT2-{body}"))
                .unwrap_err()
                .code(),
            "bf25-canonical-id-prefix"
        );
        // Wrong body length.
        let short: String = body.chars().take(85).collect();
        assert_eq!(
            parse_canonical_id(&format!("pt2-{short}"))
                .unwrap_err()
                .code(),
            "bf25-canonical-id-length"
        );
        // Padding is not canonical here.
        assert_eq!(
            parse_canonical_id(&format!("{good}=")).unwrap_err().code(),
            "bf25-canonical-id-length"
        );
        // Non-URL alphabet character.
        let plus = format!("pt2-{}+", &body[..85]);
        assert!(matches!(
            parse_canonical_id(&plus).unwrap_err(),
            SemanticDigestError::Base64(_)
        ));
        // Non-zero trailing bits in the final symbol are rejected by the engine
        // (pinned base64 0.22.1 defaults); a canonical final symbol always has
        // zero low bits, so substituting 'B' must fail.
        let mut trailing = body.clone();
        trailing.replace_range(85..86, "B");
        assert!(matches!(
            parse_canonical_id(&format!("pt2-{trailing}")).unwrap_err(),
            SemanticDigestError::Base64(_)
        ));
    }

    #[test]
    fn receipt_names_round_trip_and_reserved_prefix_refuses_foreign_versions() {
        let value = [0xa5u8; 64];
        let name = receipt_name(&value);
        assert_eq!(name.len(), 17 + 86 + 8);
        assert!(name.starts_with("blp-admission-v2-"));
        assert!(name.ends_with(".receipt"));
        assert_eq!(parse_receipt_name(&name).unwrap(), value);
        assert!(receipt_name_is_reserved(&name));
        // Reserved space, other version: recognized as reserved, refused as v2.
        let v1 = format!("blp-admission-v1-{}a", "a".repeat(85));
        assert!(receipt_name_is_reserved(&v1));
        assert_eq!(
            parse_receipt_name(&v1).unwrap_err().code(),
            "bf25-receipt-name-prefix"
        );
        // Missing suffix.
        let no_suffix: String = name.chars().take(name.len() - 8).collect();
        assert_eq!(
            parse_receipt_name(&no_suffix).unwrap_err().code(),
            "bf25-receipt-name-suffix"
        );
        // Non-URL body byte.
        let mut bad = name.clone();
        bad.replace_range(17..18, "/");
        assert!(matches!(
            parse_receipt_name(&bad).unwrap_err(),
            SemanticDigestError::Base64(_)
        ));
    }

    #[test]
    fn intent_join_round_trip_and_refusals() {
        let reference = DigestReference::from_parts(DigestDomain::Intent, [0x3c; 64]);
        let good = intent_join_string(&reference).unwrap();
        assert_eq!(parse_intent_join(&good).unwrap(), reference);
        for bad in [
            good.replace("bf25:1:", "bf25:2:"),
            good.replace("sha3-512", "sha-256"),
            good.replace("intent.v2", "prompt.v2"),
        ] {
            assert_eq!(
                parse_intent_join(&bad).unwrap_err().code(),
                "bf25-join-malformed"
            );
        }
        assert_eq!(
            parse_intent_join(&good[..good.len() - 2])
                .unwrap_err()
                .code(),
            "bf25-reference-value-length"
        );
        let uppercase = format!(
            "{INTENT_JOIN_PREFIX}{}",
            reference.hex_value().to_uppercase()
        );
        assert_eq!(
            parse_intent_join(&uppercase).unwrap_err().code(),
            "bf25-reference-value-hex"
        );
    }

    #[test]
    fn strict_json_cause_and_expected_domain_are_preserved() {
        let reference = DigestReference::from_parts(DigestDomain::Prompt, [0; 64]);
        let good = reference.to_json();
        assert_eq!(
            DigestReference::from_json_for_domain(good.as_bytes(), DigestDomain::Prompt).unwrap(),
            reference
        );
        assert_eq!(
            DigestReference::from_json_for_domain(good.as_bytes(), DigestDomain::Intent)
                .unwrap_err()
                .code(),
            "bf25-reference-domain-mismatch"
        );
        let malformed = good.replacen("{", "{\"secret-field\":null,", 1);
        let error = DigestReference::from_json(malformed.as_bytes()).unwrap_err();
        assert_eq!(error.code(), "bf25-reference-json-invalid");
        let cause = error
            .source()
            .unwrap()
            .downcast_ref::<crate::Error>()
            .unwrap();
        assert!(cause.source().unwrap().is::<serde_json::Error>());
        assert!(!format!("{error:?}").contains("secret-field"));
    }

    #[test]
    fn independent_full_frame_vectors_match_bytes_and_digests() {
        #[derive(serde::Deserialize)]
        struct Fixture {
            vectors: Vec<Vector>,
        }
        #[derive(serde::Deserialize)]
        struct Vector {
            name: String,
            domain: String,
            fields_hex: Vec<String>,
            frame_hex: String,
            sha3_512: String,
        }
        fn unhex(text: &str) -> Vec<u8> {
            assert_eq!(text.len() % 2, 0);
            text.as_bytes()
                .chunks_exact(2)
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
                .collect()
        }
        let fixture: Fixture =
            serde_json::from_str(include_str!("../tests/semantic_digest_vectors.json")).unwrap();
        assert_eq!(fixture.vectors.len(), 11);
        let mut covered = std::collections::HashSet::new();
        let mut leading_zero = false;
        for vector in fixture.vectors {
            let domain = DigestDomain::from_name(&vector.domain).unwrap();
            covered.insert(domain);
            let owned: Vec<_> = vector.fields_hex.iter().map(|s| unhex(s)).collect();
            let fields: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
            let mut frame = Vec::new();
            feed_frame(domain, &fields, &mut |chunk| frame.extend_from_slice(chunk)).unwrap();
            assert_eq!(hex(&frame), vector.frame_hex, "{} frame", vector.name);
            let actual = digest(domain, &fields).unwrap();
            assert_eq!(hex(&actual), vector.sha3_512, "{} digest", vector.name);
            assert_eq!(
                frame_len(
                    domain,
                    &owned
                        .iter()
                        .map(|b| u64::try_from(b.len()).unwrap())
                        .collect::<Vec<_>>()
                )
                .unwrap(),
                u64::try_from(frame.len()).unwrap()
            );
            let reference = DigestReference::from_parts(domain, actual);
            assert_eq!(reference.hex_value(), vector.sha3_512);
            leading_zero |= vector.sha3_512.starts_with("00");
        }
        assert_eq!(covered.len(), DigestDomain::ALL.len());
        assert!(leading_zero);
    }
}
