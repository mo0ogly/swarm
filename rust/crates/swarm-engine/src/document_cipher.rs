//! Authenticated process-local document encryption for trusted engine callers.

use crate::ephemeral_keys::{EphemeralKeyVault, KeyError, KeyHandle};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use sha2::{Digest, Sha256};
use std::{collections::TryReserveError, fmt, num::NonZeroUsize};
use zeroize::Zeroizing;

/// Ciphertext, authentication tag and the opaque handle to one ephemeral key.
/// The contents can only be opened by the cipher instance that sealed them.
pub struct SealedDocument {
    key: KeyHandle,
    ciphertext: Vec<u8>,
}

/// Failures exposed to the trusted caller without document or key bytes.
#[derive(Debug)]
pub enum DocumentCipherError {
    /// The buffer and authentication tag could not be allocated.
    Allocation(TryReserveError),
    /// The key vault could not issue or access the requested transient key.
    Key(KeyError),
    /// The AEAD did not accept the inputs or authenticate the ciphertext.
    Authentication,
    /// Authentication failed and cleanup of the newly issued key also failed.
    SealCleanup(KeyError),
}

impl fmt::Display for DocumentCipherError {
    /// Describe the failed stage without including input material.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Allocation(_) => "document cipher buffer allocation failed",
            Self::Key(_) => "document cipher key unavailable",
            Self::Authentication => "document cipher authentication failed",
            Self::SealCleanup(_) => "document sealing failed and its key cleanup failed",
        })
    }
}

impl std::error::Error for DocumentCipherError {
    /// Preserve the allocation or key vault cause where one is available.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Allocation(cause) => Some(cause),
            Self::Key(cause) | Self::SealCleanup(cause) => Some(cause),
            Self::Authentication => None,
        }
    }
}

/// Process-local custody for document ciphertext. The trusted caller owns
/// document IDs and generations, current authorization and any returned plaintext.
/// Dropping the cipher releases all owned DEKs, so ciphertext cannot survive a
/// process restart as a readable document.
pub struct DocumentCipher {
    vault: EphemeralKeyVault,
}

impl DocumentCipher {
    /// Create an empty cipher with the caller's capacity for simultaneously live DEKs.
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            vault: EphemeralKeyVault::new(capacity),
        }
    }

    /// Issue one fresh 256-bit DEK and seal the given bytes once. The caller
    /// provides the trusted object ID and generation. On failure the new key
    /// is withdrawn and the owned buffer is zeroized before return.
    pub fn seal(
        &mut self,
        object_id: &[u8],
        generation: u64,
        plaintext: &[u8],
    ) -> Result<SealedDocument, DocumentCipherError> {
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(plaintext.len().saturating_add(AES_256_GCM.tag_len()))
            .map_err(DocumentCipherError::Allocation)?;
        let key = self.vault.generate().map_err(DocumentCipherError::Key)?;
        bytes.extend_from_slice(plaintext);
        let result = self.vault.with_key(&key, |secret| {
            let aead = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, secret)?);
            aead.seal_in_place_append_tag(
                document_nonce(),
                Aad::from(document_binding(object_id, generation)),
                &mut *bytes,
            )
        });
        match result {
            Ok(Ok(())) => Ok(SealedDocument {
                key,
                ciphertext: std::mem::take(&mut *bytes),
            }),
            failure => {
                self.vault
                    .revoke(&key)
                    .map_err(DocumentCipherError::SealCleanup)?;
                match failure {
                    Err(cause) => Err(DocumentCipherError::Key(cause)),
                    _ => Err(DocumentCipherError::Authentication),
                }
            }
        }
    }

    /// Authenticate and decrypt in a zeroizing owned buffer for the supplied
    /// object and generation. A different vault, withdrawn DEK, mismatch or
    /// modified ciphertext produces an error without returning plaintext.
    pub fn open(
        &self,
        object_id: &[u8],
        generation: u64,
        sealed: &SealedDocument,
    ) -> Result<Zeroizing<Vec<u8>>, DocumentCipherError> {
        self.vault
            .with_key(&sealed.key, |secret| {
                let mut bytes = Zeroizing::new(Vec::new());
                bytes
                    .try_reserve_exact(sealed.ciphertext.len())
                    .map_err(DocumentCipherError::Allocation)?;
                bytes.extend_from_slice(&sealed.ciphertext);
                let aead = LessSafeKey::new(
                    UnboundKey::new(&AES_256_GCM, secret)
                        .map_err(|_| DocumentCipherError::Authentication)?,
                );
                let plaintext_len = aead
                    .open_in_place(
                        document_nonce(),
                        Aad::from(document_binding(object_id, generation)),
                        &mut bytes,
                    )
                    .map_err(|_| DocumentCipherError::Authentication)?
                    .len();
                bytes.truncate(plaintext_len);
                Ok(bytes)
            })
            .map_err(DocumentCipherError::Key)?
    }

    /// Withdraw this document's DEK. Future opens fail; prior plaintext copies
    /// and material outside the vault remain under their owners' control.
    pub fn revoke(&mut self, sealed: &SealedDocument) -> Result<(), DocumentCipherError> {
        self.vault
            .revoke(&sealed.key)
            .map_err(DocumentCipherError::Key)
    }
}

/// Each fresh DEK is used by exactly one sealing invocation and is private to
/// this component. The fixed nonce is used for that sole encryption and its opens.
fn document_nonce() -> Nonce {
    Nonce::assume_unique_for_key([0; ring::aead::NONCE_LEN])
}

/// Bind the canonical generation and complete object identifier to this AEAD
/// use. The domain separator and fixed-width generation make framing unambiguous.
fn document_binding(object_id: &[u8], generation: u64) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"swarm-document-cipher-v1\0");
    digest.update(generation.to_be_bytes());
    digest.update(object_id);
    digest.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticates_document_generation_and_ciphertext() {
        let mut cipher = DocumentCipher::new(NonZeroUsize::MIN);
        let mut sealed = cipher.seal(b"document-a", 1, b"example").unwrap();
        assert_eq!(
            &*cipher.open(b"document-a", 1, &sealed).unwrap(),
            b"example"
        );
        assert!(matches!(
            cipher.open(b"document-b", 1, &sealed),
            Err(DocumentCipherError::Authentication)
        ));
        assert!(matches!(
            cipher.open(b"document-a", 2, &sealed),
            Err(DocumentCipherError::Authentication)
        ));
        sealed.ciphertext[0] ^= 1;
        assert!(matches!(
            cipher.open(b"document-a", 1, &sealed),
            Err(DocumentCipherError::Authentication)
        ));
    }

    #[test]
    fn rejects_foreign_and_revoked_keys_and_recovers_capacity() {
        let mut cipher = DocumentCipher::new(NonZeroUsize::MIN);
        let foreign = DocumentCipher::new(NonZeroUsize::MIN);
        let sealed = cipher.seal(b"document-a", 1, b"example").unwrap();
        assert!(matches!(
            foreign.open(b"document-a", 1, &sealed),
            Err(DocumentCipherError::Key(KeyError::Unavailable))
        ));
        assert!(matches!(
            cipher.seal(b"document-a", 2, b"replacement"),
            Err(DocumentCipherError::Key(KeyError::Capacity))
        ));
        cipher.revoke(&sealed).unwrap();
        let replacement = cipher.seal(b"document-a", 2, b"replacement").unwrap();
        assert_eq!(
            &*cipher.open(b"document-a", 2, &replacement).unwrap(),
            b"replacement"
        );
        assert!(matches!(
            cipher.open(b"document-a", 1, &sealed),
            Err(DocumentCipherError::Key(KeyError::Unavailable))
        ));
    }
}
