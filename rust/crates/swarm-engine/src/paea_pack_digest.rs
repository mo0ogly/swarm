//! Versioned content digest for PAEA Git pack streams and strict v1/v2 wire receipt reader.
//!
//! This module separates **Git pack stream content integrity** from **Git object identifiers
//! (OIDs)**, **native SR1/SR2 receipts**, and **BF25 bindings**:
//! - Current production emission (`v2`) hashes the complete pack stream incrementally with
//!   domain-separated, length-prefixed SHA3-512:
//!   `SHA3-512("SWARM-PAEA-GIT-PACK-V2\0" || format!("{len:020}\n") || raw_pack_bytes)`.
//! - Historical transfer receipts (`schema_version = 1`, `pack_sha256`) remain strictly
//!   readable as [`PackContentDigestAlgorithm::LegacySha256`] without silently reinterpreting
//!   or downgrading current `v2` receipts.
//! - Ambiguous inputs (duplicate JSON keys, mixed `pack_sha256` and `pack_digest`, unknown
//!   schema versions, unknown fields, non-canonical hex, or invalid Git OID lengths) are
//!   explicitly refused.
//!
//! No IO authority, Git ref mutation, or business permission is granted by this module.

use serde::{
    de::{self, MapAccess, Visitor},
    ser::SerializeStruct,
    Deserialize, Deserializer, Serialize, Serializer,
};
use sha3::{Digest, Sha3_512};
use std::{
    error::Error,
    fmt,
    io::{self, Read},
};

/// Current schema version emitted for CLI (`paea-transfer-result`) and HTTP
/// (`paea-git-call-result`, `call = "transfer"`) PAEA Git transfer receipts.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V2: u8 = 2;

/// Historical schema version accepted read-only by the strict transfer receipt decoder.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V1: u8 = 1;

/// Digest version tag for domain-separated streaming SHA3-512 pack content digests.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_PACK_DIGEST_V2_VERSION: u8 = 2;

/// Algorithm label for current v2 pack content digests.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_PACK_DIGEST_V2_ALGORITHM: &str = "sha3-512";

/// Public domain label serialized in v2 pack content digests (preimage appends one NUL byte).
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_PACK_DIGEST_V2_DOMAIN: &str = "SWARM-PAEA-GIT-PACK-V2";

/// Historical digest version tag for legacy v1 SHA-256 pack receipts.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_PACK_DIGEST_V1_VERSION: u8 = 1;

/// Historical algorithm label for legacy v1 SHA-256 pack receipts.
/// Protocol invariant, not an operator-editable policy.
pub const PAEA_GIT_PACK_DIGEST_V1_ALGORITHM: &str = "sha-256";

/// Exact preimage domain prefix for v2 SHA3-512 pack streaming (public label + NUL).
const PREIMAGE_DOMAIN_V2: &[u8] = b"SWARM-PAEA-GIT-PACK-V2\0";

/// Technical IO chunk size for incremental pack streaming (64 KiB); not a product size cap.
pub(crate) const PACK_STREAM_CHUNK_BYTES: usize = 65_536;

/// Canonical lowercase hex length of a SHA3-512 digest (64 bytes = 128 hex characters).
const SHA3_512_HEX_LEN: usize = 128;

/// Canonical lowercase hex length of a historical SHA-256 digest (32 bytes = 64 hex characters).
const SHA256_HEX_LEN: usize = 64;

/// Canonical lowercase hex length of a Git SHA-1 object identifier (20 bytes = 40 hex chars).
const GIT_OID_SHA1_HEX_LEN: usize = 40;

/// Canonical lowercase hex length of a Git SHA-256 object identifier (32 bytes = 64 hex chars).
const GIT_OID_SHA256_HEX_LEN: usize = 64;

/// Explicit algorithm discriminator for PAEA Git pack content digests.
///
/// Separates current streaming SHA3-512 (`v2`) from read-only historical SHA-256 (`v1`)
/// receipts so consumers can never confuse legacy and post-quantum digests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackContentDigestAlgorithm {
    /// Current v2 domain-separated, length-prefixed SHA3-512 digest.
    Sha3_512,
    /// Historical v1 SHA-256 digest (read-only compatibility for archived v1 receipts).
    LegacySha256,
}

impl PackContentDigestAlgorithm {
    /// Canonical lowercase wire algorithm identifier (`"sha3-512"` or `"sha-256"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha3_512 => PAEA_GIT_PACK_DIGEST_V2_ALGORITHM,
            Self::LegacySha256 => PAEA_GIT_PACK_DIGEST_V1_ALGORITHM,
        }
    }
}

/// Typed, explicitly versioned PAEA Git pack content digest.
///
/// Invariants enforced on construction:
/// - `Sha3_512` always carries `version == 2`, `domain == Some("SWARM-PAEA-GIT-PACK-V2")`,
///   and an exact 128-character lowercase ASCII hexadecimal digest.
/// - `LegacySha256` always carries `version == 1`, `domain == None`, and an exact
///   64-character lowercase ASCII hexadecimal digest.
///
/// This value summarizes raw pack bytes only; it is never a Git object OID, a ref
/// commitment, an authority grant, or proof of source freshness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackContentDigest {
    version: u8,
    algorithm: PackContentDigestAlgorithm,
    domain: Option<&'static str>,
    hex: String,
}

impl PackContentDigest {
    /// Construct and validate a v2 SHA3-512 pack content digest from lowercase hex.
    ///
    /// Fails with [`PackReceiptDecodeError::InvalidDigestHex`] if `hex` is not an exact
    /// 128-character lowercase ASCII hexadecimal string. Performs no IO.
    pub fn sha3_512_v2(hex: impl Into<String>) -> Result<Self, PackReceiptDecodeError> {
        let hex = hex.into();
        if !is_lowercase_hex(&hex, SHA3_512_HEX_LEN) {
            return Err(PackReceiptDecodeError::InvalidDigestHex);
        }
        Ok(Self {
            version: PAEA_GIT_PACK_DIGEST_V2_VERSION,
            algorithm: PackContentDigestAlgorithm::Sha3_512,
            domain: Some(PAEA_GIT_PACK_DIGEST_V2_DOMAIN),
            hex,
        })
    }

    /// Construct and validate a historical v1 SHA-256 pack content digest from lowercase hex.
    ///
    /// Intended strictly for reading historical `schema_version = 1` receipts. Fails with
    /// [`PackReceiptDecodeError::InvalidDigestHex`] if `hex` is not an exact 64-character
    /// lowercase ASCII hexadecimal string. Performs no IO.
    pub fn legacy_sha256_v1(hex: impl Into<String>) -> Result<Self, PackReceiptDecodeError> {
        let hex = hex.into();
        if !is_lowercase_hex(&hex, SHA256_HEX_LEN) {
            return Err(PackReceiptDecodeError::InvalidDigestHex);
        }
        Ok(Self {
            version: PAEA_GIT_PACK_DIGEST_V1_VERSION,
            algorithm: PackContentDigestAlgorithm::LegacySha256,
            domain: None,
            hex,
        })
    }

    /// Compute the v2 domain-separated, length-prefixed SHA3-512 digest by streaming `reader`.
    ///
    /// Preimage: `b"SWARM-PAEA-GIT-PACK-V2\0"` followed by the canonical 20-digit ASCII
    /// decimal representation of `expected_bytes`, one LF (`\n`), and the exact stream bytes.
    ///
    /// Reads incrementally in fixed `PACK_STREAM_CHUNK_BYTES` (64 KiB) chunks without
    /// buffering the whole pack in memory. Returns `io::ErrorKind::InvalidData` (`"pack-length-mismatch"`)
    /// if EOF arrives before `expected_bytes` or if more bytes than `expected_bytes` exist,
    /// and `"pack-length-representation"` on `u64` overflow. Preserves underlying IO read
    /// errors verbatim. Grants no authority and modifies no external state.
    pub fn digest_stream<R: Read>(
        reader: &mut R,
        expected_bytes: u64,
    ) -> io::Result<(u64, Self)> {
        let length_prefix = format!("{expected_bytes:020}\n");
        let mut hasher = <Sha3_512 as Digest>::new();
        Digest::update(&mut hasher, PREIMAGE_DOMAIN_V2);
        Digest::update(&mut hasher, length_prefix.as_bytes());

        let mut bytes = 0u64;
        let mut buffer = [0u8; PACK_STREAM_CHUNK_BYTES];
        loop {
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            bytes = bytes.checked_add(n as u64).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "pack-length-representation")
            })?;
            if bytes > expected_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pack-length-mismatch",
                ));
            }
            Digest::update(&mut hasher, &buffer[..n]);
        }
        if bytes != expected_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "pack-length-mismatch",
            ));
        }

        let output = Digest::finalize(hasher);
        let hex = encode_lowercase_hex(output.as_ref());
        Ok((
            bytes,
            Self {
                version: PAEA_GIT_PACK_DIGEST_V2_VERSION,
                algorithm: PackContentDigestAlgorithm::Sha3_512,
                domain: Some(PAEA_GIT_PACK_DIGEST_V2_DOMAIN),
                hex,
            },
        ))
    }

    /// Compute the v2 domain-separated, length-prefixed SHA3-512 digest of complete `bytes`.
    ///
    /// Pure helper delegating to [`Self::digest_stream`] so in-memory test vectors and
    /// disk-streamed pack hashing share the exact same preimage implementation.
    pub fn digest_bytes(bytes: &[u8]) -> Self {
        let mut cursor = io::Cursor::new(bytes);
        let (_, digest) = Self::digest_stream(&mut cursor, bytes.len() as u64)
            .expect("in-memory cursor length always matches slice length");
        digest
    }

    /// Explicit digest format version (`2` for SHA3-512 v2, `1` for legacy SHA-256 v1).
    pub const fn version(&self) -> u8 {
        self.version
    }

    /// Explicit algorithm discriminator.
    pub const fn algorithm(&self) -> PackContentDigestAlgorithm {
        self.algorithm
    }

    /// Canonical lowercase algorithm label (`"sha3-512"` or `"sha-256"`).
    pub const fn algorithm_name(&self) -> &'static str {
        self.algorithm.as_str()
    }

    /// Explicit preimage domain label (`Some("SWARM-PAEA-GIT-PACK-V2")` for v2, `None` for v1).
    pub const fn domain(&self) -> Option<&'static str> {
        self.domain
    }

    /// Canonical lowercase hexadecimal digest string (128 chars for v2, 64 chars for v1).
    pub fn hex(&self) -> &str {
        &self.hex
    }

    /// Returns `true` strictly for historical v1 SHA-256 digests decoded from legacy receipts.
    pub const fn is_legacy(&self) -> bool {
        matches!(self.algorithm, PackContentDigestAlgorithm::LegacySha256)
    }
}

impl Serialize for PackContentDigest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.domain {
            Some(domain) => {
                let mut state = serializer.serialize_struct("PackContentDigest", 4)?;
                state.serialize_field("version", &self.version)?;
                state.serialize_field("algorithm", self.algorithm_name())?;
                state.serialize_field("domain", domain)?;
                state.serialize_field("hex", &self.hex)?;
                state.end()
            }
            None => {
                let mut state = serializer.serialize_struct("PackContentDigest", 3)?;
                state.serialize_field("version", &self.version)?;
                state.serialize_field("algorithm", self.algorithm_name())?;
                state.serialize_field("hex", &self.hex)?;
                state.end()
            }
        }
    }
}

/// Wire surface from which a serialized PAEA Git transfer receipt originated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaeaGitTransferReceiptSurface {
    /// CLI stdout event (`event = "paea-transfer-result"`).
    Cli,
    /// HTTP JSON body (`event = "paea-git-call-result"`, `call = "transfer"`, `outcome = "prepared"`).
    Http,
}

/// Decoded PAEA Git transfer receipt produced by [`decode_paea_git_transfer_receipt`].
///
/// Preserves the exact wire `schema_version`, originating [`PaeaGitTransferReceiptSurface`],
/// validated Git object OID (`candidate`), exact byte length (`pack_bytes`), and explicitly
/// typed [`PackContentDigest`] (either current `v2` SHA3-512 or historical `v1` SHA-256).
/// Decoding verifies syntactic schema conformance only; it never proves authority, pack
/// existence on disk, or reference publication.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedPaeaGitTransferReceipt {
    pub schema_version: u8,
    pub surface: PaeaGitTransferReceiptSurface,
    pub candidate: String,
    pub pack_bytes: u64,
    pub pack_digest: PackContentDigest,
}

/// Safe, fixed-code error returned when decoding or validating a PAEA Git transfer receipt.
///
/// Never embeds raw untrusted JSON fragments, paths, or secrets in `Display` or `Debug`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackReceiptDecodeError {
    /// Input was not valid JSON or did not contain a top-level JSON object.
    InvalidJson,
    /// A JSON object contained a duplicate key, making the wire format ambiguous.
    DuplicateField,
    /// A JSON object contained an unrecognized field.
    UnknownField,
    /// A required field was missing or had the wrong JSON type.
    MissingOrInvalidField,
    /// `schema_version` was neither historical `1` nor current `2`.
    UnsupportedSchemaVersion,
    /// `event`, `call`, or `outcome` did not match the CLI or HTTP transfer receipt contract.
    UnsupportedEvent,
    /// Both `pack_sha256` and `pack_digest` were present, or a field mismatched `schema_version`.
    AmbiguousDigestFormat,
    /// `pack_digest` carried an unsupported version, algorithm, or preimage domain.
    UnsupportedDigestMetadata,
    /// Digest hex string failed canonical lowercase length/charset validation.
    InvalidDigestHex,
    /// `candidate` was not a canonical 40-char (SHA-1) or 64-char (SHA-256) lowercase Git OID.
    InvalidCandidateOid,
}

impl PackReceiptDecodeError {
    /// Stable, safe diagnostic code excluding raw input bytes and private runtime data.
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidJson => "paea-pack-receipt-json",
            Self::DuplicateField => "paea-pack-receipt-duplicate-field",
            Self::UnknownField => "paea-pack-receipt-unknown-field",
            Self::MissingOrInvalidField => "paea-pack-receipt-invalid-field",
            Self::UnsupportedSchemaVersion => "paea-pack-receipt-unsupported-version",
            Self::UnsupportedEvent => "paea-pack-receipt-unsupported-event",
            Self::AmbiguousDigestFormat => "paea-pack-receipt-ambiguous-digest",
            Self::UnsupportedDigestMetadata => "paea-pack-receipt-unsupported-digest",
            Self::InvalidDigestHex => "paea-pack-receipt-invalid-hex",
            Self::InvalidCandidateOid => "paea-pack-receipt-invalid-oid",
        }
    }
}

impl fmt::Display for PackReceiptDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl Error for PackReceiptDecodeError {}

/// Validate a canonical lowercase ASCII Git object identifier (40-hex SHA-1 or 64-hex SHA-256).
///
/// Explicitly rejects 128-hex SHA3-512 pack content digests, uppercase hex, or arbitrary text
/// so Git OIDs and pack content digests can never be conflated.
pub fn is_valid_git_oid_hex(raw: &str) -> bool {
    is_lowercase_hex(raw, GIT_OID_SHA1_HEX_LEN) || is_lowercase_hex(raw, GIT_OID_SHA256_HEX_LEN)
}

/// Strictly decode one serialized CLI or HTTP PAEA Git transfer receipt (`v1` or `v2`).
///
/// Preconditions: `raw` is a complete UTF-8 JSON object without trailing garbage.
/// Outputs: a validated [`DecodedPaeaGitTransferReceipt`] preserving `schema_version`,
/// surface, Git OID, byte count, and typed [`PackContentDigest`].
/// Errors: returns [`PackReceiptDecodeError`] on malformed JSON, duplicate keys, unknown
/// fields, unsupported versions, mixed v1/v2 fields, invalid digest metadata/hex, or
/// invalid Git OIDs. Never falls back from `v2` to `v1` or vice versa.
pub fn decode_paea_git_transfer_receipt(
    raw: &[u8],
) -> Result<DecodedPaeaGitTransferReceipt, PackReceiptDecodeError> {
    let wire: RawTransferReceipt =
        serde_json::from_slice(raw).map_err(classify_serde_error)?;

    let schema_version = wire
        .schema_version
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    if schema_version != PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V1
        && schema_version != PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V2
    {
        return Err(PackReceiptDecodeError::UnsupportedSchemaVersion);
    }

    let event = wire
        .event
        .as_deref()
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    let surface = match event {
        "paea-transfer-result" => {
            if wire.call.is_some() || wire.outcome.is_some() {
                return Err(PackReceiptDecodeError::UnsupportedEvent);
            }
            PaeaGitTransferReceiptSurface::Cli
        }
        "paea-git-call-result" => {
            if wire.call.as_deref() != Some("transfer")
                || wire.outcome.as_deref() != Some("prepared")
            {
                return Err(PackReceiptDecodeError::UnsupportedEvent);
            }
            PaeaGitTransferReceiptSurface::Http
        }
        _ => return Err(PackReceiptDecodeError::UnsupportedEvent),
    };

    let candidate = wire
        .candidate
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    if !is_valid_git_oid_hex(&candidate) {
        return Err(PackReceiptDecodeError::InvalidCandidateOid);
    }

    let pack_bytes = wire
        .pack_bytes
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;

    let pack_digest = match (schema_version, wire.pack_sha256, wire.pack_digest) {
        (PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V1, Some(sha256_hex), None) => {
            PackContentDigest::legacy_sha256_v1(sha256_hex)?
        }
        (PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V2, None, Some(digest)) => {
            validate_v2_wire_digest(digest)?
        }
        (_, Some(_), Some(_))
        | (PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V1, None, Some(_))
        | (PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V2, Some(_), None) => {
            return Err(PackReceiptDecodeError::AmbiguousDigestFormat);
        }
        (_, None, None) => {
            return Err(PackReceiptDecodeError::MissingOrInvalidField);
        }
        _ => return Err(PackReceiptDecodeError::UnsupportedSchemaVersion),
    };

    Ok(DecodedPaeaGitTransferReceipt {
        schema_version,
        surface,
        candidate,
        pack_bytes,
        pack_digest,
    })
}

/// Validate strict v2 wire digest fields (`version`, `algorithm`, `domain`, `hex`).
fn validate_v2_wire_digest(
    raw: RawPackDigest,
) -> Result<PackContentDigest, PackReceiptDecodeError> {
    let version = raw
        .version
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    let algorithm = raw
        .algorithm
        .as_deref()
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    let domain = raw
        .domain
        .as_deref()
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;
    let hex = raw
        .hex
        .ok_or(PackReceiptDecodeError::MissingOrInvalidField)?;

    if version != PAEA_GIT_PACK_DIGEST_V2_VERSION
        || algorithm != PAEA_GIT_PACK_DIGEST_V2_ALGORITHM
        || domain != PAEA_GIT_PACK_DIGEST_V2_DOMAIN
    {
        return Err(PackReceiptDecodeError::UnsupportedDigestMetadata);
    }
    PackContentDigest::sha3_512_v2(hex)
}

const DUP_SENTINEL: &str = "__swarm_pq07_duplicate_field__";
const UNKNOWN_SENTINEL: &str = "__swarm_pq07_unknown_field__";

fn classify_serde_error(error: serde_json::Error) -> PackReceiptDecodeError {
    let message = error.to_string();
    if message.contains(DUP_SENTINEL) {
        PackReceiptDecodeError::DuplicateField
    } else if message.contains(UNKNOWN_SENTINEL) {
        PackReceiptDecodeError::UnknownField
    } else if error.is_syntax() || error.is_eof() {
        PackReceiptDecodeError::InvalidJson
    } else {
        PackReceiptDecodeError::MissingOrInvalidField
    }
}

struct RawPackDigest {
    version: Option<u8>,
    algorithm: Option<String>,
    domain: Option<String>,
    hex: Option<String>,
}

impl<'de> Deserialize<'de> for RawPackDigest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DigestVisitor;
        impl<'de> Visitor<'de> for DigestVisitor {
            type Value = RawPackDigest;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("pack_digest JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut version = None;
                let mut algorithm = None;
                let mut domain = None;
                let mut hex = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "version" => {
                            if version.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            version = Some(map.next_value()?);
                        }
                        "algorithm" => {
                            if algorithm.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            algorithm = Some(map.next_value()?);
                        }
                        "domain" => {
                            if domain.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            domain = Some(map.next_value()?);
                        }
                        "hex" => {
                            if hex.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            hex = Some(map.next_value()?);
                        }
                        _ => return Err(de::Error::custom(UNKNOWN_SENTINEL)),
                    }
                }
                Ok(RawPackDigest {
                    version,
                    algorithm,
                    domain,
                    hex,
                })
            }
        }
        deserializer.deserialize_map(DigestVisitor)
    }
}

struct RawTransferReceipt {
    schema_version: Option<u8>,
    event: Option<String>,
    call: Option<String>,
    outcome: Option<String>,
    candidate: Option<String>,
    pack_bytes: Option<u64>,
    pack_sha256: Option<String>,
    pack_digest: Option<RawPackDigest>,
}

impl<'de> Deserialize<'de> for RawTransferReceipt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReceiptVisitor;
        impl<'de> Visitor<'de> for ReceiptVisitor {
            type Value = RawTransferReceipt;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("PAEA Git transfer receipt JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut schema_version = None;
                let mut event = None;
                let mut call = None;
                let mut outcome = None;
                let mut candidate = None;
                let mut pack_bytes = None;
                let mut pack_sha256 = None;
                let mut pack_digest = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "schema_version" => {
                            if schema_version.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            schema_version = Some(map.next_value()?);
                        }
                        "event" => {
                            if event.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            event = Some(map.next_value()?);
                        }
                        "call" => {
                            if call.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            call = Some(map.next_value()?);
                        }
                        "outcome" => {
                            if outcome.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            outcome = Some(map.next_value()?);
                        }
                        "candidate" => {
                            if candidate.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            candidate = Some(map.next_value()?);
                        }
                        "pack_bytes" => {
                            if pack_bytes.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            pack_bytes = Some(map.next_value()?);
                        }
                        "pack_sha256" => {
                            if pack_sha256.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            pack_sha256 = Some(map.next_value()?);
                        }
                        "pack_digest" => {
                            if pack_digest.is_some() {
                                return Err(de::Error::custom(DUP_SENTINEL));
                            }
                            pack_digest = Some(map.next_value()?);
                        }
                        _ => return Err(de::Error::custom(UNKNOWN_SENTINEL)),
                    }
                }
                Ok(RawTransferReceipt {
                    schema_version,
                    event,
                    call,
                    outcome,
                    candidate,
                    pack_bytes,
                    pack_sha256,
                    pack_digest,
                })
            }
        }
        deserializer.deserialize_map(ReceiptVisitor)
    }
}

fn is_lowercase_hex(raw: &str, expected_len: usize) -> bool {
    raw.len() == expected_len
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn encode_lowercase_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingReader {
        prefix: Vec<u8>,
        emitted: bool,
    }

    impl Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.emitted && !self.prefix.is_empty() {
                self.emitted = true;
                let n = self.prefix.len().min(buf.len());
                buf[..n].copy_from_slice(&self.prefix[..n]);
                return Ok(n);
            }
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "synthetic-pack-read-io"))
        }
    }

    /// Independent known-answer vectors cross-checked with Python `hashlib.sha3_512`.
    #[test]
    fn pack_digest_v2_streaming_matches_independent_vectors_and_multiblock() {
        // Vector 1: empty pack (0 bytes)
        // Independent Python: hashlib.sha3_512(b"SWARM-PAEA-GIT-PACK-V2\x00" + b"00000000000000000000\n").hexdigest()
        let empty = PackContentDigest::digest_bytes(b"");
        assert_eq!(empty.version(), 2);
        assert_eq!(empty.algorithm(), PackContentDigestAlgorithm::Sha3_512);
        assert_eq!(empty.domain(), Some("SWARM-PAEA-GIT-PACK-V2"));
        assert_eq!(empty.hex().len(), 128);
        assert_eq!(
            empty.hex(),
            "cd79716f8c7c5a76b27faeff763a28daed7afe464daa64644ab5b47f63ea4d37967b723bcc200ae872beb9e464ab170e87e7e8f05417bb0fc62ca75df13563fe"
        );
        assert!(!empty.is_legacy());

        // Vector 2: synthetic PACK header + binary bytes including NUL (24 bytes)
        // Independent Python: hashlib.sha3_512(b"SWARM-PAEA-GIT-PACK-V2\x00" + b"00000000000000000024\n" + sample).hexdigest()
        let sample = b"PACK\x00\x00\x00\x02\x00\x00\x00\x01\xff\x00swarm-pq07";
        let d_sample = PackContentDigest::digest_bytes(sample);
        assert_eq!(
            d_sample.hex(),
            "b77ab7dee0a40b9d37f6f127c90d46b703a807e7c311dad39767e871791630953edbc0efa347132469eb064ac147deffc93d52ae7024673b0842b407b4370aab"
        );
        assert_ne!(d_sample.hex(), empty.hex());

        // Single-bit flip must change digest completely
        let mut flipped = sample.to_vec();
        flipped[12] ^= 0x01;
        let d_flipped = PackContentDigest::digest_bytes(&flipped);
        assert_ne!(d_flipped.hex(), d_sample.hex());

        // Multi-block streaming (> 65_536 bytes, 131_209 bytes) must equal single-slice
        // digest AND the independent Python hashlib.sha3_512 multi-block KAT vector.
        let big: Vec<u8> = (0..(PACK_STREAM_CHUNK_BYTES * 2 + 137))
            .map(|i| ((i * 31 + 7) & 0xff) as u8)
            .collect();
        let mut cursor = io::Cursor::new(big.as_slice());
        let (counted, streamed) =
            PackContentDigest::digest_stream(&mut cursor, big.len() as u64).unwrap();
        assert_eq!(counted, big.len() as u64);
        assert_eq!(streamed, PackContentDigest::digest_bytes(&big));
        assert_eq!(
            streamed.hex(),
            "fd307129b5879ab4fece9e9108b629ba02e61b0882af5ebe6cfd4765dadd398a9f20e03643e178021dfb95f259897a7ce8a5bb5243fbd3aeea947896aba3c1bf"
        );

        // Length prefix prevents raw-digest confusion (domain separation works)
        let raw_sha3 = encode_lowercase_hex(Sha3_512::digest(sample).as_ref());
        assert_ne!(d_sample.hex(), raw_sha3);
    }

    /// Streaming must refuse truncated/oversized inputs and propagate IO read errors.
    #[test]
    fn pack_digest_stream_refuses_length_mismatch_and_propagates_io_error() {
        let data = b"PACK-length-check";
        let mut short = io::Cursor::new(data.as_slice());
        let err_short =
            PackContentDigest::digest_stream(&mut short, data.len() as u64 + 1).unwrap_err();
        assert_eq!(err_short.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err_short.to_string(), "pack-length-mismatch");

        let mut extra = io::Cursor::new(data.as_slice());
        let err_extra =
            PackContentDigest::digest_stream(&mut extra, data.len() as u64 - 1).unwrap_err();
        assert_eq!(err_extra.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err_extra.to_string(), "pack-length-mismatch");

        let mut broken = FailingReader {
            prefix: b"PACK".to_vec(),
            emitted: false,
        };
        let err_io = PackContentDigest::digest_stream(&mut broken, 16).unwrap_err();
        assert_eq!(err_io.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(err_io.to_string(), "synthetic-pack-read-io");
    }

    /// Historical v1 (SHA-256) and current v2 (SHA3-512) receipts decode strictly for both CLI and HTTP.
    #[test]
    fn transfer_receipt_reader_preserves_v1_historical_and_decodes_v2_cli_http() {
        let oid_sha1 = "1".repeat(40);
        let oid_sha256 = "2".repeat(64);
        let sha256_hex = "a".repeat(64);
        let digest_v2 = PackContentDigest::digest_bytes(b"PACK-v2-sample");

        // Historical v1 CLI (SHA-1 Git OID)
        let v1_cli = serde_json::json!({
            "schema_version": 1,
            "event": "paea-transfer-result",
            "candidate": oid_sha1,
            "pack_bytes": 128,
            "pack_sha256": sha256_hex,
        });
        let dec = decode_paea_git_transfer_receipt(&serde_json::to_vec(&v1_cli).unwrap()).unwrap();
        assert_eq!(dec.schema_version, 1);
        assert_eq!(dec.surface, PaeaGitTransferReceiptSurface::Cli);
        assert_eq!(dec.candidate, oid_sha1);
        assert_eq!(dec.pack_bytes, 128);
        assert!(dec.pack_digest.is_legacy());
        assert_eq!(dec.pack_digest.version(), 1);
        assert_eq!(
            dec.pack_digest.algorithm(),
            PackContentDigestAlgorithm::LegacySha256
        );
        assert_eq!(dec.pack_digest.domain(), None);
        assert_eq!(dec.pack_digest.hex(), sha256_hex);

        // Historical v1 HTTP (SHA-256 Git OID preserved)
        let v1_http = serde_json::json!({
            "schema_version": 1,
            "event": "paea-git-call-result",
            "call": "transfer",
            "outcome": "prepared",
            "candidate": oid_sha256,
            "pack_bytes": 512,
            "pack_sha256": sha256_hex,
        });
        let dec = decode_paea_git_transfer_receipt(&serde_json::to_vec(&v1_http).unwrap()).unwrap();
        assert_eq!(dec.schema_version, 1);
        assert_eq!(dec.surface, PaeaGitTransferReceiptSurface::Http);
        assert_eq!(dec.candidate, oid_sha256);
        assert!(dec.pack_digest.is_legacy());

        // Current v2 CLI
        let v2_cli = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "candidate": oid_sha1,
            "pack_bytes": 14,
            "pack_digest": digest_v2,
        });
        let dec = decode_paea_git_transfer_receipt(&serde_json::to_vec(&v2_cli).unwrap()).unwrap();
        assert_eq!(dec.schema_version, 2);
        assert_eq!(dec.surface, PaeaGitTransferReceiptSurface::Cli);
        assert!(!dec.pack_digest.is_legacy());
        assert_eq!(dec.pack_digest, digest_v2);

        // Current v2 HTTP (SHA-256 Git OID preserved)
        let v2_http = serde_json::json!({
            "schema_version": 2,
            "event": "paea-git-call-result",
            "call": "transfer",
            "outcome": "prepared",
            "candidate": oid_sha256,
            "pack_bytes": 14,
            "pack_digest": digest_v2,
        });
        let dec = decode_paea_git_transfer_receipt(&serde_json::to_vec(&v2_http).unwrap()).unwrap();
        assert_eq!(dec.schema_version, 2);
        assert_eq!(dec.surface, PaeaGitTransferReceiptSurface::Http);
        assert_eq!(dec.candidate, oid_sha256);
        assert_eq!(dec.pack_digest, digest_v2);
    }

    /// Ambiguous formats, unknown versions, duplicate keys, bad metadata, and bad OIDs refuse.
    #[test]
    fn transfer_receipt_reader_refuses_ambiguous_malformed_and_unknown_formats() {
        let oid = "1".repeat(40);
        let sha256_hex = "a".repeat(64);
        let digest_v2 = PackContentDigest::digest_bytes(b"PACK");

        // Unknown schema_version (0 and 3)
        for bad_ver in [0u8, 3u8] {
            let doc = serde_json::json!({
                "schema_version": bad_ver,
                "event": "paea-transfer-result",
                "candidate": oid,
                "pack_bytes": 4,
                "pack_digest": digest_v2,
            });
            assert_eq!(
                decode_paea_git_transfer_receipt(&serde_json::to_vec(&doc).unwrap()),
                Err(PackReceiptDecodeError::UnsupportedSchemaVersion)
            );
        }

        // Mixed v1 + v2 fields in same receipt (both schema 1 and schema 2)
        for ver in [1u8, 2u8] {
            let doc = serde_json::json!({
                "schema_version": ver,
                "event": "paea-transfer-result",
                "candidate": oid,
                "pack_bytes": 4,
                "pack_sha256": sha256_hex,
                "pack_digest": digest_v2,
            });
            assert_eq!(
                decode_paea_git_transfer_receipt(&serde_json::to_vec(&doc).unwrap()),
                Err(PackReceiptDecodeError::AmbiguousDigestFormat)
            );
        }

        // Schema 2 carrying legacy pack_sha256 (downgrade attempt)
        let downgrade = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "candidate": oid,
            "pack_bytes": 4,
            "pack_sha256": sha256_hex,
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&downgrade).unwrap()),
            Err(PackReceiptDecodeError::AmbiguousDigestFormat)
        );

        // Schema 1 carrying v2 pack_digest
        let cross = serde_json::json!({
            "schema_version": 1,
            "event": "paea-transfer-result",
            "candidate": oid,
            "pack_bytes": 4,
            "pack_digest": digest_v2,
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&cross).unwrap()),
            Err(PackReceiptDecodeError::AmbiguousDigestFormat)
        );

        // Duplicate JSON keys (smuggling attempt)
        let dup_raw = format!(
            r#"{{"schema_version":2,"schema_version":1,"event":"paea-transfer-result","candidate":"{oid}","pack_bytes":4,"pack_sha256":"{sha256_hex}"}}"#
        );
        assert_eq!(
            decode_paea_git_transfer_receipt(dup_raw.as_bytes()),
            Err(PackReceiptDecodeError::DuplicateField)
        );

        // Unknown top-level field
        let unknown = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "candidate": oid,
            "pack_bytes": 4,
            "pack_digest": digest_v2,
            "extra": true,
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&unknown).unwrap()),
            Err(PackReceiptDecodeError::UnknownField)
        );

        // Wrong algorithm / domain / version in pack_digest
        for bad_digest in [
            serde_json::json!({"version": 1, "algorithm": "sha3-512", "domain": "SWARM-PAEA-GIT-PACK-V2", "hex": digest_v2.hex()}),
            serde_json::json!({"version": 2, "algorithm": "sha-256", "domain": "SWARM-PAEA-GIT-PACK-V2", "hex": digest_v2.hex()}),
            serde_json::json!({"version": 2, "algorithm": "sha3-512", "domain": "SWARM-OTHER-DOMAIN", "hex": digest_v2.hex()}),
        ] {
            let doc = serde_json::json!({
                "schema_version": 2,
                "event": "paea-transfer-result",
                "candidate": oid,
                "pack_bytes": 4,
                "pack_digest": bad_digest,
            });
            assert_eq!(
                decode_paea_git_transfer_receipt(&serde_json::to_vec(&doc).unwrap()),
                Err(PackReceiptDecodeError::UnsupportedDigestMetadata)
            );
        }

        // Uppercase or truncated hex in v2
        let upper = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "candidate": oid,
            "pack_bytes": 4,
            "pack_digest": {
                "version": 2,
                "algorithm": "sha3-512",
                "domain": "SWARM-PAEA-GIT-PACK-V2",
                "hex": digest_v2.hex().to_uppercase(),
            },
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&upper).unwrap()),
            Err(PackReceiptDecodeError::InvalidDigestHex)
        );

        // Conflating a 128-hex SHA3-512 digest into the Git OID field must refuse
        let oid_confusion = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "candidate": digest_v2.hex(),
            "pack_bytes": 4,
            "pack_digest": digest_v2,
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&oid_confusion).unwrap()),
            Err(PackReceiptDecodeError::InvalidCandidateOid)
        );

        // CLI event carrying HTTP fields must refuse
        let surface_mix = serde_json::json!({
            "schema_version": 2,
            "event": "paea-transfer-result",
            "call": "transfer",
            "candidate": oid,
            "pack_bytes": 4,
            "pack_digest": digest_v2,
        });
        assert_eq!(
            decode_paea_git_transfer_receipt(&serde_json::to_vec(&surface_mix).unwrap()),
            Err(PackReceiptDecodeError::UnsupportedEvent)
        );
    }
}
