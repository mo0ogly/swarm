//! Closed signature contract for the opt-in metered validator.

use crate::Failure;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;

const DOMAIN: &[u8] = b"swarm-wasm-module-signed-metered-v1\0";

/// Verify the exact module digest and ABI domain with the caller's independent
/// public key. Inputs are fixed-length hexadecimal key and signature. Errors
/// disclose neither material. The caller retains the checked module bytes.
pub(super) fn verify(module: &[u8], key: &OsStr, signature: &OsStr) -> Result<(), Failure> {
    let binary = |text: &OsStr, length| {
        let text = text.to_str().ok_or(Failure::ModuleSignature)?;
        if text.len() != length {
            return Err(Failure::ModuleSignature);
        }
        hex::decode(text).map_err(|_| Failure::ModuleSignature)
    };
    let key: [u8; 32] = binary(key, 64)?
        .try_into()
        .map_err(|_| Failure::ModuleSignature)?;
    let signature =
        Signature::from_slice(&binary(signature, 128)?).map_err(|_| Failure::ModuleSignature)?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| Failure::ModuleSignature)?;
    let mut message = Vec::with_capacity(DOMAIN.len() + 32);
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(&Sha256::digest(module));
    key.verify_strict(&message, &signature)
        .map_err(|_| Failure::ModuleSignature)
}
