//! Mandatory hybrid signatures: Ed25519 and ML-DSA-65 (FIPS 204) together.
//!
//! One key pair is two key pairs, one signature is two signatures over the
//! same bytes, and verification succeeds only when both verify. This crate
//! offers no way to sign or verify with a single algorithm: neither a
//! classical-only nor a post-quantum-only path exists.
//!
//! The ML-DSA half uses the RustCrypto `ml-dsa` crate, whose documentation
//! states that it has never been independently audited. Requiring the Ed25519
//! signature as well is what bounds that risk; conversely a break of Ed25519
//! alone forges nothing.
//!
//! Pure functions: no IO, clock, randomness or policy. A valid signature
//! authenticates bytes under a key. It grants no right, identity or freshness;
//! callers bind the key to a trusted pin and the message to its purpose.
#![forbid(unsafe_code)]
use ed25519_dalek::Signer as _;
use ml_dsa::{KeyInit as _, Keypair as _, MlDsa65};
use sha2::{Digest, Sha256};
use std::{error::Error as StdError, fmt};

/// Name of the only scheme. A protocol constant for wire formats that label
/// their algorithm; never an operator choice or a negotiation list.
pub const ALGORITHM: &str = "ed25519+ml-dsa-65";
/// Ed25519 public key length.
pub const ED25519_PUBLIC_BYTES: usize = 32;
/// ML-DSA-65 public key length (FIPS 204).
pub const ML_DSA_PUBLIC_BYTES: usize = 1952;
/// Encoded hybrid public key length: Ed25519 then ML-DSA-65.
pub const PUBLIC_KEY_BYTES: usize = ED25519_PUBLIC_BYTES + ML_DSA_PUBLIC_BYTES;
/// Ed25519 signature length.
pub const ED25519_SIGNATURE_BYTES: usize = 64;
/// ML-DSA-65 signature length (FIPS 204).
pub const ML_DSA_SIGNATURE_BYTES: usize = 3309;
/// Encoded hybrid signature length: Ed25519 then ML-DSA-65.
pub const SIGNATURE_BYTES: usize = ED25519_SIGNATURE_BYTES + ML_DSA_SIGNATURE_BYTES;

/// Content-free failure. No key, message or signature byte is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Public key bytes are not a complete, valid hybrid key.
    KeyInvalid,
    /// Signature bytes do not have the exact hybrid shape.
    SignatureMalformed,
    /// At least one of the two signatures does not verify.
    SignatureInvalid,
    /// The post-quantum signer reported a failure; nothing was produced.
    SigningFailed,
}
impl Error {
    /// Stable diagnostic code.
    pub fn code(self) -> &'static str {
        match self {
            Self::KeyInvalid => "hybrid-key-invalid",
            Self::SignatureMalformed => "hybrid-signature-malformed",
            Self::SignatureInvalid => "hybrid-signature-invalid",
            Self::SigningFailed => "hybrid-signing-failed",
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl StdError for Error {}

/// Hybrid private key. `Debug` is deliberately not implemented; the two
/// underlying keys zeroize on drop.
pub struct SigningKey {
    ed25519: ed25519_dalek::SigningKey,
    ml_dsa: ml_dsa::SigningKey<MlDsa65>,
}
impl SigningKey {
    /// Derive both key pairs from two independent 32-byte secret seeds. No
    /// randomness is drawn. Supplying the same value twice is a caller error
    /// this function cannot detect as unsafe and does not reject.
    pub fn from_seeds(ed25519: &[u8; 32], ml_dsa: &[u8; 32]) -> Self {
        Self {
            ed25519: ed25519_dalek::SigningKey::from_bytes(ed25519),
            ml_dsa: ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from(*ml_dsa)),
        }
    }
    /// Derive both seeds from one 32-byte secret with two fixed SHA-256 domain
    /// labels, for holders that keep a single seed file. The two derived seeds
    /// differ from each other and from the master seed. The result is exactly
    /// as secret as `master`; nothing here stretches a weak value.
    pub fn from_master_seed(master: &[u8; 32]) -> Self {
        let derive = |label: &[u8]| -> [u8; 32] {
            let mut hasher = Sha256::new();
            hasher.update(label);
            hasher.update(master);
            hasher.finalize().into()
        };
        Self::from_seeds(
            &derive(b"swarm-hybrid-signature-v1\0ed25519\0"),
            &derive(b"swarm-hybrid-signature-v1\0ml-dsa-65\0"),
        )
    }
    /// Extend an existing Ed25519 key into a hybrid key without changing its
    /// classical half: the Ed25519 key pair is exactly the one `ed25519_seed`
    /// already gave, and the ML-DSA seed is derived from it with a fixed
    /// SHA-256 label. This is for holders whose Ed25519 public key is already
    /// pinned and has signed history: the hybrid public key then starts with
    /// that same pinned key, so earlier signatures stay attributable to it
    /// while every new signature requires both halves. The post-quantum half
    /// is only as secret as `ed25519_seed`.
    pub fn from_legacy_ed25519_seed(ed25519_seed: &[u8; 32]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"swarm-hybrid-signature-v1\0legacy-ed25519\0ml-dsa-65\0");
        hasher.update(ed25519_seed);
        let ml_dsa: [u8; 32] = hasher.finalize().into();
        Self::from_seeds(ed25519_seed, &ml_dsa)
    }
    /// Public half.
    pub fn verifying_key(&self) -> VerifyingKey {
        VerifyingKey {
            ed25519: self.ed25519.verifying_key(),
            ml_dsa: self.ml_dsa.verifying_key(),
        }
    }
    /// Sign `domain` followed by `message` with both keys. `domain` separates
    /// purposes sharing a key and must be a fixed, unambiguous prefix chosen
    /// by the caller (for example ending in a NUL byte). The ML-DSA signature
    /// is the deterministic variant with an empty context, so the same inputs
    /// always give the same bytes. Errors: [`Error::SigningFailed`].
    pub fn sign(&self, domain: &[u8], message: &[u8]) -> Result<Signature, Error> {
        let bytes = [domain, message].concat();
        let ed25519 = self.ed25519.sign(&bytes).to_bytes();
        let ml_dsa = ml_dsa::signature::Signer::try_sign(&self.ml_dsa, &bytes)
            .map_err(|_| Error::SigningFailed)?
            .encode()
            .to_vec();
        Ok(Signature { ed25519, ml_dsa })
    }
}

/// Hybrid public key. It verifies and grants nothing else.
#[derive(Clone, Debug, PartialEq)]
pub struct VerifyingKey {
    ed25519: ed25519_dalek::VerifyingKey,
    ml_dsa: ml_dsa::VerifyingKey<MlDsa65>,
}
impl VerifyingKey {
    /// Decode exactly [`PUBLIC_KEY_BYTES`] bytes: Ed25519 then ML-DSA-65. Any
    /// other length, or an invalid or weak Ed25519 half, is
    /// [`Error::KeyInvalid`]. An Ed25519 key alone is never a hybrid key.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, Error> {
        if raw.len() != PUBLIC_KEY_BYTES {
            return Err(Error::KeyInvalid);
        }
        let (classical, post_quantum) = raw.split_at(ED25519_PUBLIC_BYTES);
        let classical: [u8; ED25519_PUBLIC_BYTES] = classical.try_into().map_err(|_| Error::KeyInvalid)?;
        let ed25519 = ed25519_dalek::VerifyingKey::from_bytes(&classical).map_err(|_| Error::KeyInvalid)?;
        if ed25519.is_weak() {
            return Err(Error::KeyInvalid);
        }
        let ml_dsa = ml_dsa::VerifyingKey::<MlDsa65>::new_from_slice(post_quantum).map_err(|_| Error::KeyInvalid)?;
        Ok(Self { ed25519, ml_dsa })
    }
    /// The Ed25519 half alone, for one purpose only: checking signatures made
    /// with that same key before the hybrid rule, as attributable history. It
    /// must never be used to accept a new signature; callers that verify
    /// history with it are responsible for refusing any classical signature
    /// that follows a hybrid one.
    pub fn historical_ed25519(&self) -> [u8; ED25519_PUBLIC_BYTES] {
        self.ed25519.to_bytes()
    }
    /// Encode as [`PUBLIC_KEY_BYTES`] bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.ed25519.to_bytes().to_vec();
        bytes.extend_from_slice(&self.ml_dsa.encode());
        bytes
    }
    /// Verify both signatures over `domain` followed by `message`. Ed25519 is
    /// checked strictly. Both checks always run to completion before the
    /// result is decided; any failure is [`Error::SignatureInvalid`] without
    /// telling which half failed.
    pub fn verify(&self, domain: &[u8], message: &[u8], signature: &Signature) -> Result<(), Error> {
        let bytes = [domain, message].concat();
        let classical = self
            .ed25519
            .verify_strict(&bytes, &ed25519_dalek::Signature::from_bytes(&signature.ed25519))
            .is_ok();
        let post_quantum = ml_dsa::Signature::<MlDsa65>::try_from(signature.ml_dsa.as_slice())
            .is_ok_and(|decoded| ml_dsa::signature::Verifier::verify(&self.ml_dsa, &bytes, &decoded).is_ok());
        if classical & post_quantum {
            Ok(())
        } else {
            Err(Error::SignatureInvalid)
        }
    }
}

/// Hybrid signature: both halves, always.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    ed25519: [u8; ED25519_SIGNATURE_BYTES],
    ml_dsa: Vec<u8>,
}
impl Signature {
    /// Build from the two halves when a wire format stores them separately.
    /// Wrong lengths are [`Error::SignatureMalformed`]; validity is decided
    /// only by [`VerifyingKey::verify`].
    pub fn from_parts(ed25519: &[u8], ml_dsa: &[u8]) -> Result<Self, Error> {
        if ml_dsa.len() != ML_DSA_SIGNATURE_BYTES {
            return Err(Error::SignatureMalformed);
        }
        Ok(Self {
            ed25519: ed25519.try_into().map_err(|_| Error::SignatureMalformed)?,
            ml_dsa: ml_dsa.to_vec(),
        })
    }
    /// Decode exactly [`SIGNATURE_BYTES`] bytes: Ed25519 then ML-DSA-65.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, Error> {
        if raw.len() != SIGNATURE_BYTES {
            return Err(Error::SignatureMalformed);
        }
        let (classical, post_quantum) = raw.split_at(ED25519_SIGNATURE_BYTES);
        Self::from_parts(classical, post_quantum)
    }
    /// Encode as [`SIGNATURE_BYTES`] bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        [self.ed25519.as_slice(), self.ml_dsa.as_slice()].concat()
    }
    /// Ed25519 half, for formats that store the halves separately.
    pub fn ed25519(&self) -> &[u8] {
        &self.ed25519
    }
    /// ML-DSA-65 half, for formats that store the halves separately.
    pub fn ml_dsa(&self) -> &[u8] {
        &self.ml_dsa
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOMAIN: &[u8] = b"test-domain\0";

    fn key(a: u8, b: u8) -> SigningKey {
        SigningKey::from_seeds(&[a; 32], &[b; 32])
    }

    #[test]
    fn valid_witness_round_trips_with_the_declared_sizes() {
        let k = key(7, 107);
        let public = k.verifying_key();
        let signature = k.sign(DOMAIN, b"message").unwrap();
        public.verify(DOMAIN, b"message", &signature).unwrap();
        assert_eq!(signature, k.sign(DOMAIN, b"message").unwrap(), "deterministic");
        assert_eq!(public.to_bytes().len(), PUBLIC_KEY_BYTES);
        assert_eq!(signature.to_bytes().len(), SIGNATURE_BYTES);
        assert_eq!((signature.ed25519().len(), signature.ml_dsa().len()), (ED25519_SIGNATURE_BYTES, ML_DSA_SIGNATURE_BYTES));
        assert_eq!(VerifyingKey::from_bytes(&public.to_bytes()).unwrap(), public);
        assert_eq!(Signature::from_bytes(&signature.to_bytes()).unwrap(), signature);
        assert_eq!(Signature::from_parts(signature.ed25519(), signature.ml_dsa()).unwrap(), signature);
    }

    #[test]
    fn message_domain_and_key_are_all_bound() {
        let k = key(7, 107);
        let public = k.verifying_key();
        let signature = k.sign(DOMAIN, b"message").unwrap();
        assert_eq!(public.verify(DOMAIN, b"other", &signature), Err(Error::SignatureInvalid));
        assert_eq!(public.verify(b"other-domain\0", b"message", &signature), Err(Error::SignatureInvalid));
        assert_eq!(key(8, 108).verifying_key().verify(DOMAIN, b"message", &signature), Err(Error::SignatureInvalid));
    }

    #[test]
    fn one_valid_half_is_never_enough() {
        let pinned = key(7, 107);
        let public = pinned.verifying_key();
        let good = pinned.sign(DOMAIN, b"message").unwrap();
        // Forgers holding exactly one of the two private keys.
        let classical_only = key(7, 108).sign(DOMAIN, b"message").unwrap();
        let post_quantum_only = key(8, 107).sign(DOMAIN, b"message").unwrap();
        assert_eq!(classical_only.ed25519(), good.ed25519());
        assert_eq!(post_quantum_only.ml_dsa(), good.ml_dsa());
        assert_eq!(public.verify(DOMAIN, b"message", &classical_only), Err(Error::SignatureInvalid));
        assert_eq!(public.verify(DOMAIN, b"message", &post_quantum_only), Err(Error::SignatureInvalid));
        // Flipping one bit in either half.
        for index in [0, ED25519_SIGNATURE_BYTES - 1, ED25519_SIGNATURE_BYTES, SIGNATURE_BYTES - 1] {
            let mut bytes = good.to_bytes();
            bytes[index] ^= 1;
            let altered = Signature::from_bytes(&bytes).unwrap();
            assert_eq!(public.verify(DOMAIN, b"message", &altered), Err(Error::SignatureInvalid), "{index}");
        }
    }

    #[test]
    fn incomplete_keys_and_signatures_are_refused_at_decoding() {
        let k = key(7, 107);
        let public = k.verifying_key().to_bytes();
        let signature = k.sign(DOMAIN, b"message").unwrap().to_bytes();
        let weak = [vec![0u8; ED25519_PUBLIC_BYTES], public[ED25519_PUBLIC_BYTES..].to_vec()].concat();
        let long = [public.as_slice(), &[0]].concat();
        for bad in [&public[..ED25519_PUBLIC_BYTES], &public[ED25519_PUBLIC_BYTES..], &public[..PUBLIC_KEY_BYTES - 1], &long[..], &weak[..], &[][..]] {
            assert_eq!(VerifyingKey::from_bytes(bad), Err(Error::KeyInvalid));
        }
        let long = [signature.as_slice(), &[0]].concat();
        for bad in [&signature[..ED25519_SIGNATURE_BYTES], &signature[ED25519_SIGNATURE_BYTES..], &signature[..SIGNATURE_BYTES - 1], &long[..], &[][..]] {
            assert_eq!(Signature::from_bytes(bad), Err(Error::SignatureMalformed));
        }
        assert_eq!(Signature::from_parts(&signature[..63], &signature[64..]), Err(Error::SignatureMalformed));
        assert_eq!(Signature::from_parts(&signature[..64], &signature[65..]), Err(Error::SignatureMalformed));
    }

    #[test]
    fn master_seed_derivation_is_stable_and_separates_the_two_halves() {
        let a = SigningKey::from_master_seed(&[9; 32]);
        let b = SigningKey::from_master_seed(&[9; 32]);
        assert_eq!(a.verifying_key(), b.verifying_key());
        assert_ne!(a.verifying_key(), SigningKey::from_master_seed(&[10; 32]).verifying_key());
        // Neither half is the key the master seed would give directly.
        let direct = SigningKey::from_seeds(&[9; 32], &[9; 32]).verifying_key().to_bytes();
        let derived = a.verifying_key().to_bytes();
        assert_ne!(derived[..ED25519_PUBLIC_BYTES], direct[..ED25519_PUBLIC_BYTES]);
        assert_ne!(derived[ED25519_PUBLIC_BYTES..], direct[ED25519_PUBLIC_BYTES..]);
        let signature = a.sign(DOMAIN, b"m").unwrap();
        b.verifying_key().verify(DOMAIN, b"m", &signature).unwrap();
    }

    #[test]
    fn legacy_extension_keeps_the_pinned_ed25519_key_and_adds_a_distinct_half() {
        let seed = [11u8; 32];
        let legacy = ed25519_dalek::SigningKey::from_bytes(&seed);
        let extended = SigningKey::from_legacy_ed25519_seed(&seed);
        let public = extended.verifying_key();
        // The classical half is exactly the key that was already pinned.
        assert_eq!(public.historical_ed25519(), legacy.verifying_key().to_bytes());
        assert_eq!(public.to_bytes()[..ED25519_PUBLIC_BYTES], legacy.verifying_key().to_bytes());
        // A signature made before the rule is still attributable to that half.
        let old = legacy.sign(b"history");
        ed25519_dalek::VerifyingKey::from_bytes(&public.historical_ed25519()).unwrap().verify_strict(b"history", &old).unwrap();
        // The post-quantum half is derived, stable, and not the seed used directly.
        assert_eq!(public, SigningKey::from_legacy_ed25519_seed(&seed).verifying_key());
        assert_ne!(public.to_bytes()[ED25519_PUBLIC_BYTES..], SigningKey::from_seeds(&seed, &seed).verifying_key().to_bytes()[ED25519_PUBLIC_BYTES..]);
        assert_ne!(public, SigningKey::from_master_seed(&seed).verifying_key());
        // New signatures need both halves, as everywhere else.
        let signature = extended.sign(DOMAIN, b"new").unwrap();
        public.verify(DOMAIN, b"new", &signature).unwrap();
    }

    #[test]
    fn errors_have_stable_codes() {
        let codes: Vec<_> = [Error::KeyInvalid, Error::SignatureMalformed, Error::SignatureInvalid, Error::SigningFailed].iter().map(|e| e.code()).collect();
        assert_eq!(codes, ["hybrid-key-invalid", "hybrid-signature-malformed", "hybrid-signature-invalid", "hybrid-signing-failed"]);
        assert_eq!(Error::KeyInvalid.to_string(), "hybrid-key-invalid");
    }
}
