//! B1 pure memory codec for Swarm enrollment change proposals.
//!
//! Adopted bounded step (base bcacd650e6a7b61405b0e6d84d145a319f7180c2):
//! in-memory signing and verification of the closed
//! `swarm-enrollment-change-v2` frame only. This module owns no storage, no
//! SQLite, no filesystem, no hooks, no transaction, no guarded signer, no
//! business adapter, no service and no CLI; it never observes or performs a
//! head, CAS or database commit, and it grants no authority, permission,
//! freshness or admission. [`crate::current::VerifiedProposal::next_head`] is a PREDICTED
//! value; nothing is recorded anywhere by this module.
//!
//! Building blocks are exclusively the existing primitives: the public
//! reexport `swarm_enrollment_config::AuthorityPin` (the `authority_pin`
//! module itself stays private), `swarm_hybrid_signature` for the mandatory
//! Ed25519 + ML-DSA-65 dual signature, `swarm-wire-json` for the Go-JSON
//! typed encoding, and the locked `sha3` crate for the two SHA3-512 domain
//! hashes. This codec does not reinterpret any legacy v1 frame. The separate
//! storage layer may harden shared SQLite handling without changing v1 wire
//! signatures or hashes; its qualification is distinct from this pure codec.
//!
//! Every function is pure: no IO, no clock, no randomness, no threads, no
//! callbacks. [`Error`] diagnostics are fixed labels; the typed underlying
//! causes (serde JSON, base64, hybrid) stay reachable through
//! [`std::error::Error::source`] for authorized inspection and may contain
//! input text; this wrapper neither formats nor mirrors them.

#![forbid(unsafe_code)]

mod wire;

pub use wire::{sign_change, verify_change};

use sha3::{Digest, Sha3_512};
use std::fmt;
use swarm_enrollment_config::AuthorityPin;
use swarm_hybrid_signature::{Error as HybridError, VerifyingKey as HybridVerifyingKey};

/// Exact protocol label of the only frame this codec produces or accepts.
///
/// A frame labelled `swarm-enrollment-change-v1` or anything else is
/// refused as [`Error::Context`] after canonicality and before any
/// cryptographic work. Protocol constants are protocol facts, never
/// operator choices, suites or negotiation lists.
pub const PROTOCOL: &str = "swarm-enrollment-change-v2";

/// SHA3-512 domain prefix of the authority key identifier:
/// `key_id = SHA3-512(b"swarm-enrollment-key-v2\0" || full_public_bytes)`,
/// rendered as 128 lowercase hex digits. A key-id equality is an identifier
/// match only; it never proves authorship and never grants a right.
const KEY_ID_DOMAIN: &[u8] = b"swarm-enrollment-key-v2\0";

/// Lowercase hex rendering; the only hex form this codec accepts or emits.
fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Exactly `len` lowercase hex digits: 64 for the project digest text of a
/// 32-byte project, 128 for a SHA3-512 rendering.
fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Key identifier of a full hybrid public key (see [`KEY_ID_DOMAIN`]).
fn key_id_hex(public: &[u8]) -> String {
    let mut hasher = Sha3_512::new();
    hasher.update(KEY_ID_DOMAIN);
    hasher.update(public);
    hex_lower(&hasher.finalize())
}

/// Why a pure current-codec operation refused.
///
/// Refusal stages run in a fixed order and the first failure is the only
/// error reported: 1) typed JSON decode ([`Error::Json`]), 2) canonical
/// re-encode byte equality ([`Error::NonCanonical`]), 3) protocol/field
/// context ([`Error::Context`], including the authority-key-id and
/// project-digest bindings), 4) body/signature base64 and hybrid signature
/// shape ([`Error::Base64`], [`Error::SignatureCapacity`] for the fixed
/// protocol buffer, and [`Error::Crypto`] with the malformed-shape cause), 5) exactly one dual Ed25519 + ML-DSA-65 verification
/// ([`Error::Crypto`]), 6) chain comparison against the independent base
/// head, never run before the signature ([`Error::Head`], including base
/// extension overflow). Signing additionally refuses a key whose full
/// public bytes do not match the expected pin
/// ([`Error::AuthorityMismatch`]) and a pin the hybrid primitive rejects
/// ([`Error::AuthorityKey`]).
///
/// Every variant's [`Display`](fmt::Display), [`Debug`](fmt::Debug) and
/// [`code`](Error::code) output is a fixed label carrying no caller text,
/// no frame byte, no key and no identity. The typed underlying causes stay
/// reachable through [`std::error::Error::source`] for authorized
/// diagnostic callers; those causes may contain input text and this
/// wrapper deliberately neither formats nor mirrors them. No retry, delay,
/// timeout or event-cap policy exists anywhere in this codec.
pub enum Error {
    /// JSON decode (or encode) failed. The typed `serde_json::Error` cause
    /// is retained in `source`; its own text may quote input values.
    /// Ordinary diagnostics of this wrapper do not format that cause.
    Json(serde_json::Error),
    /// A body or signature string failed base64url decoding. The typed
    /// `base64::DecodeError` cause is retained in `source`.
    Base64(base64::DecodeError),
    /// Signature decoding exceeded the fixed protocol representation buffer.
    /// Retains the complete decoder capacity cause; no operator limit is added.
    SignatureCapacity(base64::DecodeSliceError),
    /// The JSON parsed, but re-encoding it canonically does not reproduce
    /// the submitted bytes byte for byte: member order, whitespace or
    /// alternate spellings were seen (serde's derived implementation
    /// already refuses duplicate and unknown members at parse time). A
    /// pure byte-comparison invariant: no cause.
    NonCanonical,
    /// The frame failed protocol or field validation in the fixed order:
    /// protocol label (v1 refused here), authority-key-id format and
    /// binding to the expected authority, project-digest format and
    /// binding to the expected project, sequence positivity, previous-head
    /// shape, operation, revocation-empty-body and the v1 identifier rule.
    /// No cause.
    Context,
    /// The raw signing key's full public bytes do not equal the expected
    /// authority pin; signing refused before anything was signed. No cause.
    AuthorityMismatch,
    /// The authority pin bytes were rejected by the hybrid primitive. The
    /// typed hybrid cause is retained in `source`.
    AuthorityKey(HybridError),
    /// The dual signature has the wrong hybrid shape or does not verify;
    /// the typed hybrid cause (e.g. `SignatureMalformed`,
    /// `SignatureInvalid`) is retained in `source`. Which half failed is
    /// never reported.
    Crypto(HybridError),
    /// The base head cannot be extended (overflow) or the
    /// cryptographically verified frame does not extend it. No cause.
    Head,
}

impl Error {
    /// Stable diagnostic code. Purpose: a machine-readable refusal class
    /// for safe logs. Input: none. Output: one fixed token per variant; no
    /// input, key, frame or identity data can ever appear here. Errors:
    /// none. No IO; no authority semantics.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Json(_) => "enrollment-current-json",
            Self::Base64(_) => "enrollment-current-base64",
            Self::SignatureCapacity(_) => "enrollment-current-signature-capacity",
            Self::NonCanonical => "enrollment-current-noncanonical",
            Self::Context => "enrollment-current-context",
            Self::AuthorityMismatch => "enrollment-current-authority-mismatch",
            Self::AuthorityKey(_) => "enrollment-current-authority-key",
            Self::Crypto(_) => "enrollment-current-signature",
            Self::Head => "enrollment-current-head",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Json(_) => "frame JSON refused",
            Self::Base64(_) => "frame base64url refused",
            Self::SignatureCapacity(_) => "signature exceeds its fixed protocol representation",
            Self::NonCanonical => "frame is not the canonical byte encoding",
            Self::Context => "frame refused by protocol or field validation",
            Self::AuthorityMismatch => "signing key does not match the expected authority pin",
            Self::AuthorityKey(_) => "authority pin rejected by the hybrid primitive",
            Self::Crypto(_) => "hybrid signature refused",
            Self::Head => "enrollment head or chain refused",
        };
        write!(f, "enrollment current wire: {label}")
    }
}

// Fixed labels only. The typed causes are deliberately not formatted here;
// they stay available to an authorized caller through `Error::source`.
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CurrentWireError")
            .field("code", &self.code())
            .finish()
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(cause) => Some(cause),
            Self::Base64(cause) => Some(cause),
            Self::SignatureCapacity(cause) => Some(cause),
            Self::AuthorityKey(cause) | Self::Crypto(cause) => Some(cause),
            Self::NonCanonical | Self::Context | Self::AuthorityMismatch | Self::Head => None,
        }
    }
}

/// The pinned enrollment authority of the pure v2 codec.
///
/// Constructed only from an already validated
/// `swarm_enrollment_config::AuthorityPin`; the hybrid verifying key is
/// decoded with the existing `VerifyingKey::from_bytes` and the key
/// identifier is the SHA3-512 key-domain rendering of the full public
/// bytes. Possessing or constructing this value grants no authority,
/// permission or currency: it is validated public data plus its derived
/// identifier. [`Debug`] deliberately prints nothing but the type name.
#[derive(Clone)]
pub struct Authority {
    public_bytes: Vec<u8>,
    key_id: String,
    verifying_key: HybridVerifyingKey,
}

impl Authority {
    /// Build the codec authority from an already validated pin.
    ///
    /// Purpose: bind the pinned hybrid public key into the verification
    /// key and its protocol key identifier. Input: a pin previously parsed
    /// and approved by the caller through the independent channel that
    /// produced it; this constructor re-runs the existing hybrid
    /// `VerifyingKey::from_bytes` on the pin's full public bytes, exactly
    /// as the contract requires. Preconditions: none beyond the pin; no
    /// trust is established here. Output: the authority value. Errors:
    /// [`Error::AuthorityKey`] with the typed hybrid cause if the
    /// primitive rejects the bytes. No IO, no randomness, no clock.
    pub fn new(pin: &AuthorityPin) -> Result<Authority, Error> {
        let public_bytes = pin.public_bytes();
        let verifying_key =
            HybridVerifyingKey::from_bytes(&public_bytes).map_err(Error::AuthorityKey)?;
        let key_id = key_id_hex(&public_bytes);
        Ok(Authority {
            public_bytes,
            key_id,
            verifying_key,
        })
    }

    /// Full hybrid public bytes (Ed25519 half first). Public identity
    /// data, not a secret; possession grants nothing.
    pub fn public_bytes(&self) -> &[u8] {
        &self.public_bytes
    }

    /// 128 lowercase hex key identifier (key-domain SHA3-512 of the full
    /// public bytes). An identifier match never proves authorship and
    /// never grants a right.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }
}

// Safe diagnostics: neither the pin text, nor a key byte, nor the key
// identifier is printed.
impl fmt::Debug for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authority").finish()
    }
}

/// Distinct v2 chain head of the pure codec.
///
/// Shape: sequence 0 with an empty digest (genesis) or a positive sequence
/// with exactly 128 lowercase hex digits. Negative sequences, zero with a
/// non-empty digest and positive sequences without the exact digest shape
/// are refused at construction. There is no conversion, implicit or
/// `From`-based, from the legacy `crate::Head` or from any config type;
/// callers convert explicitly through [`Head::new`] and its validation. A
/// head with sequence `i64::MAX` is representable (it is positive with a
/// valid digest); extending it would overflow and is refused by
/// [`sign_change`] and [`verify_change`] with [`Error::Head`], matching
/// the historical v1 rule. A digest does not establish a public classification;
/// Debug therefore exposes the type only. Authorized callers use the accessor.
#[derive(Clone, PartialEq, Eq)]
pub struct Head {
    sequence: i64,
    digest: String,
}

impl fmt::Debug for Head {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Head { .. }")
    }
}

impl Head {
    /// The genesis head: sequence 0 with an empty digest.
    pub fn genesis() -> Head {
        Head {
            sequence: 0,
            digest: String::new(),
        }
    }

    /// Construct and validate a head.
    ///
    /// Purpose: validate a caller-supplied sequence/digest pair. Input: a sequence
    /// and its digest text. Output: the validated head. Errors:
    /// [`Error::Head`] for a negative sequence, for zero with a non-empty
    /// digest, and for a positive sequence whose digest is not exactly 128
    /// lowercase hex digits. Overflow is not a construction property: a
    /// positive `i64::MAX` head is accepted, and extending it is refused
    /// by the sign/verify paths. No IO; pure.
    pub fn new(sequence: i64, digest: &str) -> Result<Head, Error> {
        if sequence == 0 {
            if digest.is_empty() {
                return Ok(Head::genesis());
            }
            return Err(Error::Head);
        }
        if sequence > 0 && is_lower_hex(digest, 128) {
            return Ok(Head {
                sequence,
                digest: digest.to_string(),
            });
        }
        Err(Error::Head)
    }

    /// Sequence of the head.
    pub fn sequence(&self) -> i64 {
        self.sequence
    }

    /// Digest text of the head (empty for genesis, else 128 lowercase
    /// hex digits).
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

/// A cryptographically verified v2 enrollment change proposal.
///
/// Produced only by [`verify_change`] after the full refusal order has
/// passed. Private fields retain the exact canonical signed frame bytes
/// and every value later storage will need; the documented getters are the
/// only access. This type performs no commit, observes no database, head
/// or CAS state, and proves no permission or freshness;
/// [`VerifiedProposal::next_head`] is a PREDICTED value only. [`Debug`]
/// deliberately prints nothing but the sequence, never the identifier, the
/// payload or any key material.
pub struct VerifiedProposal {
    raw: Vec<u8>,
    authority_key_id: String,
    project_digest: String,
    sequence: i64,
    previous: String,
    operation: String,
    id: String,
    body: Vec<u8>,
    event_digest: String,
}

impl VerifiedProposal {
    /// Exact canonical signed frame bytes for event hashing and later verbatim
    /// storage. Signature verification uses the canonical copy with an EMPTY
    /// signature field, prefixed once by the signature domain; it does not sign
    /// the signature bytes themselves.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// 128 lowercase hex key identifier of the signing authority as bound
    /// in the frame.
    pub fn authority_key_id(&self) -> &str {
        &self.authority_key_id
    }

    /// 64 lowercase hex project digest text as bound in the frame.
    pub fn project_digest(&self) -> &str {
        &self.project_digest
    }

    /// Frame sequence (positive).
    pub fn sequence(&self) -> i64 {
        self.sequence
    }

    /// Previous-head digest text carried by the frame (empty for a first
    /// proposal after genesis).
    pub fn previous(&self) -> &str {
        &self.previous
    }

    /// Operation label: `enroll` or `revoke`.
    pub fn operation(&self) -> &str {
        &self.operation
    }

    /// Identifier as submitted (v1 rule: non-empty after trimming, no
    /// control characters). Never an authenticated human identity.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Decoded body bytes (empty for a revocation).
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// 128 lowercase hex event digest: SHA3-512 over the event domain
    /// followed by the exact canonical signed frame bytes. Hash equality
    /// is a value match only; it never proves authorship and never grants
    /// a right.
    pub fn event_digest(&self) -> &str {
        &self.event_digest
    }

    /// PREDICTED head after applying this proposal: the frame sequence
    /// with the event digest. Pure computation over retained values;
    /// nothing is committed, stored or observed.
    pub fn next_head(&self) -> Head {
        Head {
            sequence: self.sequence,
            digest: self.event_digest.clone(),
        }
    }
}

impl fmt::Debug for VerifiedProposal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedProposal")
            .field("sequence", &self.sequence)
            .finish()
    }
}
