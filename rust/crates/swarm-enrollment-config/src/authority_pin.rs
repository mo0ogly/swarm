//! Bounded H3-P1: the canonical public hybrid authority pin, as data only.
//!
//! [`AuthorityPin`] holds exactly one hybrid public key (Ed25519 and
//! ML-DSA-65 together, per `swarm-hybrid-signature`) as raw bytes, with its canonical
//! base64url text computed on demand. Parsing is syntax checking
//! plus primitive key validation through the existing
//! `swarm_hybrid_signature::VerifyingKey::from_bytes`; nothing else.
//!
//! A value that parses is never an approval, a trust decision, an
//! authentication or a designation of a current authority, whatever its
//! contents. It does not convert from, and does not touch, the legacy
//! [`crate::Pins`]; it carries no serialization, no signature endpoint, no
//! IO, no key generation, no randomness, no clock, no KDF, and no new
//! domain, suite or wire schema. Callers must obtain the pin text from an
//! independently approved channel and compare it themselves; this type only
//! makes the comparison exact.

#![forbid(unsafe_code)]

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::fmt;
use swarm_hybrid_signature::{Error as HybridError, VerifyingKey, PUBLIC_KEY_BYTES};

/// Why [`AuthorityPin::parse`] refused a candidate pin.
///
/// Checks run in a fixed order and the first failure is the only error
/// reported; later checks do not run: 1) fixed-capacity base64 decode, 2) exact
/// [`PUBLIC_KEY_BYTES`] length, 3) canonical re-encode comparison, 4)
/// primitive validation. The order is part of the contract: a canonical but
/// short input reports [`Error::Length`]. The current strict decoder already
/// rejects non-canonical spellings at step 1; step 3 is a defensive consistency
/// guard, not a separately reachable refusal with this decoder configuration.
/// Decode capacity is the protocol key size, never an operator policy. An
/// oversized input may therefore report Capacity before malformed bytes are
/// examined. No allocation proportional to candidate input occurs. Only
/// well-formed full-length text reaches the hybrid check.
///
/// Every variant's [`Display`](fmt::Display), [`Debug`](fmt::Debug) and
/// [`code`](Error::code) output is a fixed label carrying no caller text, no
/// key byte and no identity. The typed underlying causes stay reachable
/// through [`std::error::Error::source`] for authorized diagnostic callers;
/// this type adds nothing to them.
pub enum Error {
    /// Check 1 failed: the text is not decodable canonical unpadded
    /// base64url. The typed decoder cause is retained in `source`; per the
    /// decoder contract, the cause may retain an offending byte/offset,
    /// never the whole pin.
    /// Ordinary diagnostics of this wrapper do not format that cause.
    Base64(base64::DecodeError),
    /// Bounded decoding refused before allocating an input-sized buffer. Its
    /// original capacity error remains available through source(). This may
    /// precede syntax checks on later bytes of an oversized input.
    Capacity(base64::DecodeSliceError),
    /// Check 2 failed: the decoded byte length differs from
    /// [`PUBLIC_KEY_BYTES`]. An empty input decodes to zero bytes and is
    /// refused here, before the canonical check can run.
    Length,
    /// Check 3 failed: the decoded bytes re-encode to a different string, so
    /// the text is not canonical base64url without padding. Defensive
    /// consistency guard: the current strict decoder already rejects altered
    /// spellings, padding and whitespace before reaching this branch.
    NonCanonical,
    /// Check 4 failed: the hybrid primitive rejected the key bytes (wrong
    /// internal shape, undecodable half, or weak Ed25519 half). The typed
    /// hybrid cause, e.g. `swarm_hybrid_signature::Error::KeyInvalid`, is
    /// retained in `source`.
    Key(HybridError),
}

impl Error {
    /// Stable diagnostic code. Purpose: a machine-readable refusal class for
    /// safe logs. Input: none. Preconditions: none. Output: one fixed token
    /// per variant; no input, key or identity data can ever appear here.
    /// Errors: none. No IO; no authority semantics.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Base64(_) => "authority-pin-base64",
            Self::Capacity(_) => "authority-pin-capacity",
            Self::Length => "authority-pin-length",
            Self::NonCanonical => "authority-pin-noncanonical",
            Self::Key(_) => "authority-pin-key-invalid",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Base64(_) => "base64url decode failed",
            Self::Capacity(_) => "input exceeds the hybrid public key decode capacity",
            Self::Length => "input does not have the exact hybrid public key length",
            Self::NonCanonical => "encoding is not canonical base64url without padding",
            Self::Key(_) => "hybrid public key rejected",
        };
        write!(f, "authority pin: {label}")
    }
}

// Fixed labels only. The typed causes are deliberately not formatted here;
// they stay available to an authorized caller through `Error::source`.
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorityPinError")
            .field("code", &self.code())
            .finish()
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Base64(cause) => Some(cause),
            Self::Capacity(cause) => Some(cause),
            Self::Key(cause) => Some(cause),
            Self::Length | Self::NonCanonical => None,
        }
    }
}

/// Canonical public hybrid authority pin: validated data, nothing more.
///
/// Purpose: hold one hybrid public key exactly as raw bytes and expose its
/// canonical base64url text, so a future consumer can compare it byte-exactly against a
/// pin approved through an independent channel. Input (of
/// [`AuthorityPin::parse`]): candidate text. Preconditions: none beyond the
/// text; no configuration, storage or authority state is read, and the
/// caller remains responsible for the pin's provenance and approval, because
/// syntax and primitive validity here prove nothing else. Output: an owned
/// value exposing only its canonical string ([`AuthorityPin::canonical`])
/// and its full public bytes ([`AuthorityPin::public_bytes`]). Errors:
/// [`Error`], first failing check of the fixed order. No IO, no key
/// generation, no randomness, no clock.
///
/// The pinned bytes are public identity: they are not secret, no erasure is
/// claimed, and holding this value grants no right. This type is never an
/// approved trust anchor, never an authentication and never the current
/// authority; no implicit conversion exists from the legacy [`crate::Pins`].
#[derive(Clone, PartialEq, Eq)]
pub struct AuthorityPin {
    // Exactly `PUBLIC_KEY_BYTES` hybrid public key bytes, Ed25519 half
    // first, as accepted by `VerifyingKey::from_bytes`. Public identity
    // data, not a secret; no erasure is claimed or required.
    bytes: Vec<u8>,
}

impl AuthorityPin {
    /// Parse and validate one candidate pin string.
    ///
    /// Purpose: turn pin text into the canonical value, or explain the
    /// refusal with the first failing check. Input: the candidate `&str`.
    /// Preconditions: the caller supplies the text from its own approved
    /// channel; this function checks syntax and primitive validity only.
    /// Checks run in this fixed order and the first failure decides:
    /// 1. base64url decode into a fixed [`PUBLIC_KEY_BYTES`] buffer; capacity
    ///    failure is [`Error::Capacity`] with its typed cause, possibly before invalid trailing bytes
    ///    are examined. Other [`base64::DecodeError`] causes are kept in
    ///    `source`. No input-proportional allocation is performed;
    /// 2. decoded length equals [`PUBLIC_KEY_BYTES`], the protocol constant,
    ///    never a copied literal;
    /// 3. re-encoding the decoded bytes reproduces the input exactly; this
    ///    is a defensive consistency guard; the strict decoder already rejects
    ///    non-canonical spellings at step 1, without echoing the full input;
    /// 4. `swarm_hybrid_signature::VerifyingKey::from_bytes` accepts the
    ///    bytes; the typed hybrid cause (e.g. `Error::KeyInvalid`) is kept
    ///    in `source`, and the parsed key itself is dropped, because this
    ///    type offers no signature endpoint and records acceptance only.
    ///
    /// Output: the pin value. Errors: [`Error`] as above; its Display, Debug
    /// and code are fixed labels that never reflect the input, the key bytes
    /// or any identity. No IO, no key generation, no randomness. Accepting
    /// text never means approval, trust, authentication or currency of
    /// authority.
    pub fn parse(text: &str) -> Result<Self, Error> {
        // The fixed protocol-sized buffer prevents an untrusted text length
        // from selecting an allocation size. Capacity failure is a length
        // refusal with its cause; decoder failures preserve their typed cause.
        let mut decoded = [0u8; PUBLIC_KEY_BYTES];
        let length =
            URL_SAFE_NO_PAD
                .decode_slice(text, &mut decoded)
                .map_err(|cause| match cause {
                    base64::DecodeSliceError::DecodeError(cause) => Error::Base64(cause),
                    cause @ base64::DecodeSliceError::OutputSliceTooSmall => Error::Capacity(cause),
                })?;
        if length != PUBLIC_KEY_BYTES {
            return Err(Error::Length);
        }
        // 3. Canonical form: the input must be exactly the re-encoding.
        if URL_SAFE_NO_PAD.encode(&decoded) != text {
            return Err(Error::NonCanonical);
        }
        // 4. Primitive validation with the existing hybrid decoder.
        if let Err(cause) = VerifyingKey::from_bytes(&decoded) {
            return Err(Error::Key(cause));
        }
        Ok(Self {
            bytes: decoded.to_vec(),
        })
    }

    /// Canonical string form of the pinned key.
    ///
    /// Purpose: give future consumers the exact canonical text. Input: none.
    /// Preconditions: none. Output: a fresh `String`, byte-identical to the
    /// text [`AuthorityPin::parse`] accepted (canonical base64url, no
    /// padding); a pure function of the stored bytes. Errors: none. No IO.
    /// The value is public identity, not a secret, and grants no authority.
    pub fn canonical(&self) -> String {
        URL_SAFE_NO_PAD.encode(&self.bytes)
    }

    /// Full public key bytes of the pinned key.
    ///
    /// Purpose: hand future consumers the complete hybrid public key, e.g.
    /// to decode their own `VerifyingKey` from it. Input: none.
    /// Preconditions: none. Output: a fresh owned copy of exactly
    /// [`PUBLIC_KEY_BYTES`] bytes, Ed25519 half first, equal to the bytes
    /// [`AuthorityPin::parse`] validated. Errors: none. No IO. The bytes are
    /// public identity: not secret, no erasure claimed, and possessing them
    /// grants no authority.
    pub fn public_bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

// Safe diagnostics: neither the canonical text nor any key byte is printed.
// The bytes are public identity, but diagnostics need not carry them.
impl fmt::Debug for AuthorityPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorityPin")
            .field("public_key_bytes", &PUBLIC_KEY_BYTES)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;
    use swarm_hybrid_signature::{SigningKey, ED25519_PUBLIC_BYTES, ML_DSA_PUBLIC_BYTES};

    // Test-only synthetic material. The seeds are fixed bytes, not entropy:
    // `SigningKey::from_seeds` draws no randomness, so every fixture is
    // deterministic without filesystem, network or clock.
    const SEED_BYTES: usize = 32;
    const ED_SEED: u8 = 0x5A;
    const ML_SEED: u8 = 0xA5;

    /// Deterministic test fixture: a real hybrid key from the synthetic
    /// seeds, its full public bytes, and the canonical pin text. Test-only.
    fn fixture() -> (String, Vec<u8>) {
        let key = SigningKey::from_seeds(&[ED_SEED; SEED_BYTES], &[ML_SEED; SEED_BYTES]);
        let bytes = key.verifying_key().to_bytes();
        assert_eq!(bytes.len(), PUBLIC_KEY_BYTES);
        assert_eq!(bytes.len() - ED25519_PUBLIC_BYTES, ML_DSA_PUBLIC_BYTES);
        (URL_SAFE_NO_PAD.encode(&bytes), bytes)
    }

    /// Control: the fixture pin parses successfully.
    fn valid_pin() -> AuthorityPin {
        let (text, _) = fixture();
        AuthorityPin::parse(&text).expect("synthetic full key must parse")
    }

    /// Display and Debug of the error and of every cause in its source
    /// chain. The base64 crate's own error exposes, by its documented
    /// contract, an offset, length or offending byte value. These tests
    /// check that the full supplied fixture text and canonical identity
    /// do not appear in the formatted source chain; they are not a proof
    /// for every possible diagnostic substring.
    fn diagnostics_of(err: &Error) -> String {
        let mut diagnostic = format!("{err} | {err:?}");
        let mut current = err.source();
        while let Some(cause) = current {
            diagnostic.push_str(&format!(" | {cause} | {cause:?}"));
            current = cause.source();
        }
        diagnostic
    }

    /// One refusal round. Control first: the fixture still parses and equals
    /// the baseline. Then the refusal, with a diagnostics-safety check across
    /// the whole source chain. Then recovery: the fixture parses again,
    /// unchanged. Returns the refusal error for variant and cause checks.
    fn refuse(baseline: &AuthorityPin, bad_text: &str, identity: Option<&str>) -> Error {
        assert_eq!(valid_pin(), *baseline, "control parse before refusal");
        let err = AuthorityPin::parse(bad_text)
            .err()
            .expect("refused fixture must produce an error");
        let diagnostic = diagnostics_of(&err);
        // An empty refused input has no substring to search for.
        if !bad_text.is_empty() {
            assert!(
                !diagnostic.contains(bad_text),
                "raw input reflected: {diagnostic}"
            );
        }
        if let Some(identity) = identity {
            assert!(
                !diagnostic.contains(identity),
                "canonical identity reflected: {diagnostic}"
            );
        }
        assert_eq!(valid_pin(), *baseline, "recovery parse after refusal");
        err
    }

    /// Checks full canonical bytes, safe diagnostics and both signatures using synthetic keys only.
    #[test]
    fn real_full_key_roundtrips_and_bytes_equal_the_original() {
        let (text, raw) = fixture();
        let pin = AuthorityPin::parse(&text).expect("real full key must parse");
        assert_eq!(
            pin.canonical(),
            text,
            "canonical getter returns the input text"
        );
        assert_eq!(
            pin.public_bytes(),
            raw,
            "owned bytes equal the original key bytes"
        );
        let reparsed = AuthorityPin::parse(&pin.canonical()).expect("canonical output reparses");
        assert_eq!(reparsed, pin, "canonical roundtrip is stable");
        // Safe Debug of the success type: no canonical text, no key bytes.
        let debug = format!("{pin:?}");
        assert!(debug.contains("AuthorityPin"), "{debug}");
        assert!(
            !debug.contains(&text),
            "canonical identity in Debug: {debug}"
        );
        assert!(!debug.contains(&format!("{raw:?}")), "key bytes in Debug");
        // Optional: the pinned bytes are the real hybrid key of the fixture
        // and verify a fresh signature. Test-side use of the existing hybrid
        // crate only; the pin type itself offers no signature endpoint.
        let message = b"bounded-h3-p1";
        let signature = SigningKey::from_seeds(&[ED_SEED; SEED_BYTES], &[ML_SEED; SEED_BYTES])
            .sign(b"test-domain\0", message)
            .expect("deterministic signing of a real key cannot fail");
        let verifying = VerifyingKey::from_bytes(&pin.public_bytes())
            .expect("pinned bytes decode as the hybrid key");
        verifying
            .verify(b"test-domain\0", message, &signature)
            .expect("pinned bytes verify the fixture signature");
    }

    /// Checks empty, single-half and wrong-sized representations with valid controls and recovery.
    #[test]
    fn decodable_but_wrong_length_is_refused_before_canonical_and_primitive() {
        let baseline = valid_pin();
        let (text, raw) = fixture();
        let empty = String::new();
        // An Ed25519 key alone is never a hybrid key.
        let classical_only = URL_SAFE_NO_PAD.encode(&raw[..ED25519_PUBLIC_BYTES]);
        // An ML-DSA-65 key alone is never a hybrid key either.
        let post_quantum_only = URL_SAFE_NO_PAD.encode(&raw[ED25519_PUBLIC_BYTES..]);
        // Encode a genuinely short key canonically. Cutting encoded text
        // can leave nonzero unused final bits and test decoder syntax instead.
        let truncated = URL_SAFE_NO_PAD.encode(&raw[..PUBLIC_KEY_BYTES - 1]);
        // One extra alphabet character: one extra decoded byte.
        let appended = format!("{text}A");
        for (bad, label) in [
            (&empty, "empty"),
            (&classical_only, "ed25519-only"),
            (&post_quantum_only, "ml-dsa-only"),
            (&truncated, "truncated"),
        ] {
            let err = refuse(&baseline, bad, None);
            assert!(matches!(err, Error::Length), "{label}: {err}");
        }
        let error = refuse(&baseline, &appended, None);
        assert!(matches!(error, Error::Capacity(_)));
        assert!(error
            .source()
            .unwrap()
            .downcast_ref::<base64::DecodeSliceError>()
            .is_some());
    }

    /// Checks oversized valid base64 is refused at protocol capacity and a valid pin still parses.
    #[test]
    fn oversized_decoding_is_bounded_by_protocol_capacity_then_recovers() {
        let baseline = valid_pin();
        let (_, raw) = fixture();
        let oversized = URL_SAFE_NO_PAD.encode([raw.as_slice(), raw.as_slice()].concat());
        let mut bounded_output = [0u8; PUBLIC_KEY_BYTES];
        assert!(matches!(
            URL_SAFE_NO_PAD.decode_slice(&oversized, &mut bounded_output),
            Err(base64::DecodeSliceError::OutputSliceTooSmall)
        ));
        let error = refuse(&baseline, &oversized, None);
        assert!(matches!(error, Error::Capacity(_)));
        assert!(matches!(
            error
                .source()
                .unwrap()
                .downcast_ref::<base64::DecodeSliceError>(),
            Some(base64::DecodeSliceError::OutputSliceTooSmall)
        ));
    }

    /// Checks decoder causes and bounded-length refusals before canonical and primitive validation.
    #[test]
    fn error_ordering_is_decode_then_length_then_canonical_then_primitive() {
        let baseline = valid_pin();
        let (text, raw) = fixture();
        // Check 1 wins over everything: '+' lies outside the URL-safe
        // alphabet even though the rest is a perfect canonical pin.
        let mut undecodable = text.clone();
        undecodable.replace_range(..1, "+");
        let err = refuse(&baseline, &undecodable, Some(&text));
        assert!(matches!(err, Error::Base64(_)), "{err}");
        assert!(err.source().is_some(), "typed base64 cause retained");
        // Check 2 wins over checks 3 and 4: a canonical spelling of a
        // one-byte-short prefix of the real key is well-formed and
        // canonical, but has the wrong length.
        let short = URL_SAFE_NO_PAD.encode(&raw[..PUBLIC_KEY_BYTES - 1]);
        assert!(matches!(refuse(&baseline, &short, None), Error::Length));
        // Nonzero discarded tail bits spell the same represented byte(s)
        // non-canonically. The strict engine rejects them during decode,
        // before our defensive re-encode guard. Changing an interior symbol
        // would instead create different bytes in a canonical spelling.
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut altered = text.as_bytes().to_vec();
        let last = altered.len() - 1;
        let index = alphabet.iter().position(|b| *b == altered[last]).unwrap();
        assert_ne!(
            PUBLIC_KEY_BYTES % 3,
            0,
            "fixture must have unused tail bits"
        );
        assert_eq!(index & 1, 0, "canonical unused tail bit is zero");
        altered[last] = alphabet[index | 1];
        let altered = String::from_utf8(altered).unwrap();
        let err = refuse(&baseline, &altered, Some(&text));
        assert!(
            matches!(
                &err,
                Error::Base64(base64::DecodeError::InvalidLastSymbol(_, _))
            ),
            "{err}"
        );
        assert!(err
            .source()
            .unwrap()
            .downcast_ref::<base64::DecodeError>()
            .is_some());
        // Check 4 is reached only after checks 1-3 pass. The defensive
        // NonCanonical branch is unreachable with the strict engine; see
        // weak_ed25519_half_with_valid_pq_suffix_is_the_typed_hybrid_key_error.
    }

    /// Checks the real primitive rejects a weak classical half and preserves its typed cause.
    #[test]
    fn weak_ed25519_half_with_valid_pq_suffix_is_the_typed_hybrid_key_error() {
        let baseline = valid_pin();
        let (_, raw) = fixture();
        // Test-only crafted bytes: a known-weak classical half (all zero, as
        // in the hybrid crate's own refusal tests) in front of the real
        // ML-DSA-65 half. Right length and canonical spelling, so the fixed
        // order must reach check 4 and report the typed hybrid cause.
        let mut crafted = vec![0u8; ED25519_PUBLIC_BYTES];
        crafted.extend_from_slice(&raw[ED25519_PUBLIC_BYTES..]);
        assert_eq!(crafted.len(), PUBLIC_KEY_BYTES);
        let text = URL_SAFE_NO_PAD.encode(&crafted);
        let err = refuse(&baseline, &text, Some(&text));
        match &err {
            Error::Key(cause) => {
                assert_eq!(*cause, HybridError::KeyInvalid);
                assert_eq!(cause.code(), HybridError::KeyInvalid.code());
            }
            other => panic!("expected the typed hybrid key error, got {other:?}"),
        }
        // The typed cause is retained and downcastable through `source`.
        let cause = err.source().expect("hybrid cause retained");
        let downcast = cause
            .downcast_ref::<HybridError>()
            .expect("cause keeps the hybrid error type");
        assert!(matches!(downcast, HybridError::KeyInvalid));
        assert_eq!(downcast.code(), HybridError::KeyInvalid.code());
    }

    /// Checks padding, whitespace and alternate alphabets preserve decoder errors without identity disclosure.
    #[test]
    fn invalid_base64_spellings_are_base64_errors_with_typed_source() {
        let baseline = valid_pin();
        let (text, _) = fixture();
        // Deterministic fixture precondition for the translated spelling.
        assert!(
            text.contains('-') || text.contains('_'),
            "fixture must contain URL-safe-specific characters",
        );
        // Padded spelling of the same bytes.
        let padded = format!("{text}==");
        // Leading and trailing whitespace.
        let spaced = format!(" {text} ");
        // Standard-alphabet spelling: translate the URL-safe-only characters
        // to '+' and '/', which the URL-safe alphabet refuses.
        let translated: String = text
            .chars()
            .map(|c| match c {
                '-' => '+',
                '_' => '/',
                other => other,
            })
            .collect();
        assert_ne!(translated, text, "fixture precondition");
        for bad in [&padded, &spaced, &translated] {
            let err = refuse(&baseline, bad, Some(&text));
            assert!(matches!(err, Error::Base64(_)), "{err}");
            let cause = err.source().expect("typed base64 cause retained");
            assert!(
                cause.downcast_ref::<base64::DecodeError>().is_some(),
                "cause keeps the decoder error type",
            );
        }
    }

    /// Checks fixed public diagnostics and source presence; no storage or authority state is touched.
    #[test]
    fn error_labels_are_fixed_and_causes_are_typed() {
        let expected: [(Error, &str, &str, bool); 5] = [
            (
                Error::Base64(base64::DecodeError::InvalidPadding),
                "authority pin: base64url decode failed",
                "authority-pin-base64",
                true,
            ),
            (
                Error::Capacity(base64::DecodeSliceError::OutputSliceTooSmall),
                "authority pin: input exceeds the hybrid public key decode capacity",
                "authority-pin-capacity",
                true,
            ),
            (
                Error::Length,
                "authority pin: input does not have the exact hybrid public key length",
                "authority-pin-length",
                false,
            ),
            (
                Error::NonCanonical,
                "authority pin: encoding is not canonical base64url without padding",
                "authority-pin-noncanonical",
                false,
            ),
            (
                Error::Key(HybridError::KeyInvalid),
                "authority pin: hybrid public key rejected",
                "authority-pin-key-invalid",
                true,
            ),
        ];
        for (err, display, code, has_source) in expected {
            assert_eq!(err.to_string(), display);
            assert_eq!(err.code(), code);
            assert!(format!("{err:?}").contains(code), "{err:?}");
            assert_eq!(err.source().is_some(), has_source);
        }
    }
}
