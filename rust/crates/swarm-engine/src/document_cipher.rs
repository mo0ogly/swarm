//! Authenticated process-local document encryption for trusted engine callers.

use crate::ephemeral_keys::{EphemeralKeyVault, KeyError, KeyHandle};
use crate::models::{MemoryReference, Retex, Work};
use crate::project_memory::{MemoryError, resolve_memory_version};
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use crate::{
    Integrity,
    passage_rank::{PassageReadSnapshot, rank_scored, register_ranked_memory},
};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, TryReserveError},
    fmt,
    io::Write,
    num::NonZeroUsize,
};
use swarm_confidentiality::{Classification, ConfidentialityError};
use time::OffsetDateTime;
use zeroize::Zeroizing;

/// Ciphertext, authentication tag and the opaque handle to one ephemeral key.
/// The contents can only be opened by the cipher instance that sealed them.
pub struct SealedDocument {
    key: KeyHandle,
    ciphertext: Vec<u8>,
}

/// Object attributes obtained by the trusted producer before sealing. The
/// consumer must still provide authoritative policy and the current version.
pub struct DocumentAttribution {
    pub object_id: Vec<u8>,
    pub generation: u64,
    pub classification: Classification,
    pub integrity: Integrity,
    pub expires_at: OffsetDateTime,
}

/// An immutable in-process association between a sealed document and its
/// producer attribution. This value confers no authority to open its content.
pub struct AttributedDocument {
    attribution: DocumentAttribution,
    sealed: SealedDocument,
}

/// Read labels and lifetime from the trusted producer of a memory document.
/// Object identity and generation come from the verified memory reference.
pub struct MemoryDocumentAttribution {
    pub classification: Classification,
    pub integrity: Integrity,
    pub expires_at: OffsetDateTime,
}

/// A process-local ciphertext and the exact memory version used at sealing.
/// The private fields prevent callers from rebinding a ciphertext to a new source.
pub struct SealedMemory {
    reference: MemoryReference,
    document: AttributedDocument,
}

/// Failures exposed to the trusted caller without document or key bytes.
pub enum DocumentCipherError {
    /// The buffer and authentication tag could not be allocated.
    Allocation(TryReserveError),
    /// The key vault could not issue or access the requested transient key.
    Key(KeyError),
    /// The AEAD did not accept the inputs or authenticate the ciphertext.
    Authentication,
    /// The current confidentiality snapshot or the attributed label is invalid.
    Policy(ConfidentialityError),
    /// The exact memory or its verified provenance could not be resolved.
    Memory(MemoryError),
    /// The requested version or read authority does not admit this operation.
    AccessDenied,
    /// Sealing failed and the subsequent withdrawal did not succeed.
    SealCleanup {
        /// The original failure before attempting withdrawal.
        primary: DocumentSealFailure,
        /// The vault error returned by withdrawal.
        cleanup: KeyError,
    },
}

/// Primary failure of a seal operation after the key was issued.
/// This cause remains available if withdrawal also fails.
#[derive(Debug)]
pub enum DocumentSealFailure {
    /// The vault did not provide the issued key for encryption.
    Key(KeyError),
    /// Authenticated encryption rejected the operation.
    Authentication,
}

impl DocumentSealFailure {
    /// Keep a typed primary and secondary failure for trusted callers.
    /// Successful withdrawal preserves the same error as sealing alone.
    fn with_cleanup(self, cleanup: Result<(), KeyError>) -> DocumentCipherError {
        match cleanup {
            Ok(()) => match self {
                Self::Key(cause) => DocumentCipherError::Key(cause),
                Self::Authentication => DocumentCipherError::Authentication,
            },
            Err(cleanup) => DocumentCipherError::SealCleanup {
                primary: self,
                cleanup,
            },
        }
    }
}

impl DocumentCipherError {
    /// Write only the stage code to two protected operator sinks.
    ///
    /// Callers must be authorized to distinguish cipher errors. Invoke this
    /// after a decision and keep both sinks outside requester-visible output.
    /// Write or flush errors are returned per sink. This does not inspect the
    /// typed cause, retry an operation, or access the cipher or its keys.
    pub fn write_operator_diagnostics(
        &self,
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("WARN biba-document-cipher", self.code(), journal, console)
    }

    /// Return a stable stage code for trusted callers' diagnostics. The code
    /// contains no object identity or key data and does not authorize retries.
    /// Callers may inspect the retained typed cause inside their trust boundary.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Allocation(_) => "document-cipher-allocation",
            Self::Key(_) => "document-cipher-key",
            Self::Authentication => "document-cipher-authentication",
            Self::Policy(_) => "document-cipher-policy",
            Self::Memory(_) => "document-cipher-memory-provenance",
            Self::AccessDenied => "document-cipher-access-denied",
            Self::SealCleanup { .. } => "document-cipher-seal-cleanup",
        }
    }
}

impl fmt::Debug for DocumentCipherError {
    /// Keep diagnostic formatting content-free without discarding the cause.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl fmt::Display for DocumentCipherError {
    /// Describe the failed stage without including input material.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Allocation(_) => "document cipher buffer allocation failed",
            Self::Key(_) => "document cipher key unavailable",
            Self::Authentication => "document cipher authentication failed",
            Self::Policy(_) => "document cipher policy revalidation failed",
            Self::AccessDenied => "document cipher open denied",
            Self::Memory(_) => "document cipher memory provenance failed",
            Self::SealCleanup { .. } => "document sealing failed and its key cleanup failed",
        })
    }
}

impl std::error::Error for DocumentCipherError {
    /// Preserve the typed cause, including the withdrawal error on a compound
    /// failure. Its primary failure remains available on the named field.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Allocation(cause) => Some(cause),
            Self::Key(cause) | Self::SealCleanup { cleanup: cause, .. } => Some(cause),
            Self::Policy(cause) => Some(cause),
            Self::Memory(cause) => Some(cause),
            Self::Authentication | Self::AccessDenied => None,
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
    /// provides the trusted object ID and generation. A vault capacity or
    /// sequence refusal precedes scratch allocation. If encryption fails
    /// after key issuance, the buffer is zeroized and withdrawal is attempted.
    /// If withdrawal
    /// also fails, the error preserves both causes without claiming key removal.
    pub fn seal(
        &mut self,
        object_id: &[u8],
        generation: u64,
        plaintext: &[u8],
    ) -> Result<SealedDocument, DocumentCipherError> {
        self.vault
            .next_key_sequence()
            .map_err(DocumentCipherError::Key)?;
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
                let primary = match failure {
                    Err(cause) => DocumentSealFailure::Key(cause),
                    _ => DocumentSealFailure::Authentication,
                };
                Err(primary.with_cleanup(self.vault.revoke(&key)))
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

    /// Seal a trusted producer's document and retain its attribution with the
    /// handle. This does not discover or authenticate attribution. Failures
    /// retain the underlying sealing cause and publish no document.
    pub fn seal_attributed(
        &mut self,
        attribution: DocumentAttribution,
        plaintext: &[u8],
    ) -> Result<AttributedDocument, DocumentCipherError> {
        let sealed = self.seal(&attribution.object_id, attribution.generation, plaintext)?;
        Ok(AttributedDocument {
            attribution,
            sealed,
        })
    }

    /// Check snapshot freshness, exact identity and generation, expiry,
    /// confidentiality and integrity before requesting any DEK or plaintext.
    /// A caller must bind the current policy and identity as for passage reads.
    /// Exclusive revocation on this instance cannot overlap the open operation.
    pub fn open_attributed(
        &self,
        query: &PassageReadSnapshot<'_>,
        object_id: &[u8],
        generation: u64,
        document: &AttributedDocument,
    ) -> Result<Zeroizing<Vec<u8>>, DocumentCipherError> {
        check_attributed_read(query, object_id, generation, document)?;
        self.open(object_id, generation, &document.sealed)
    }

    /// Seal the body of an exact verified memory with its own local DEK.
    /// The trusted producer supplies the classification, integrity and expiry.
    /// Provenance failure occurs before a key is allocated. The canonical
    /// reference and its version bind the sealed body as authenticated data.
    pub fn seal_memory(
        &mut self,
        work: &Work,
        reference: &MemoryReference,
        project_hash: &str,
        verified_source: &dyn Fn(&Work, &Retex) -> Result<(), MemoryError>,
        attribution: MemoryDocumentAttribution,
    ) -> Result<SealedMemory, DocumentCipherError> {
        let version = resolve_memory_version(work, reference, project_hash, verified_source)
            .map_err(DocumentCipherError::Memory)?;
        let generation =
            u64::try_from(reference.version).map_err(|_| DocumentCipherError::AccessDenied)?;
        let object_id = crate::encode_model(reference)
            .map_err(|cause| DocumentCipherError::Memory(MemoryError::Row(cause)))?;
        let document = self.seal_attributed(
            DocumentAttribution {
                object_id,
                generation,
                classification: attribution.classification,
                integrity: attribution.integrity,
                expires_at: attribution.expires_at,
            },
            version.body.as_bytes(),
        )?;
        Ok(SealedMemory {
            reference: reference.clone(),
            document,
        })
    }

    /// Open a sealed memory under current read authority and current source
    /// provenance. Refusals precede key access. The caller owns the freshness of
    /// the supplied snapshots and any plaintext returned in the zeroizing buffer.
    pub fn open_memory(
        &self,
        query: &PassageReadSnapshot<'_>,
        work: &Work,
        reference: &MemoryReference,
        project_hash: &str,
        verified_source: &dyn Fn(&Work, &Retex) -> Result<(), MemoryError>,
        memory: &SealedMemory,
    ) -> Result<Zeroizing<Vec<u8>>, DocumentCipherError> {
        if reference != &memory.reference {
            return Err(DocumentCipherError::AccessDenied);
        }
        let document = &memory.document;
        let metadata = &document.attribution;
        check_attributed_read(query, &metadata.object_id, metadata.generation, document)?;
        self.open_verified_memory(work, project_hash, verified_source, memory)
    }

    /// Recheck a policy-admitted memory's provenance and authenticate the
    /// ciphertext before returning the locally owned plaintext buffer.
    fn open_verified_memory(
        &self,
        work: &Work,
        project_hash: &str,
        verified_source: &dyn Fn(&Work, &Retex) -> Result<(), MemoryError>,
        memory: &SealedMemory,
    ) -> Result<Zeroizing<Vec<u8>>, DocumentCipherError> {
        resolve_memory_version(work, &memory.reference, project_hash, verified_source)
            .map_err(DocumentCipherError::Memory)?;
        let document = &memory.document;
        let metadata = &document.attribution;
        self.open(&metadata.object_id, metadata.generation, &document.sealed)
    }

    /// Rank sealed memories in one caller-owned policy and Work snapshot.
    ///
    /// Denied or expired candidates are skipped before source or key access.
    /// A duplicate eligible memory or a broken source, label or key stops the
    /// batch before scoring. The scorer borrows each plaintext before its
    /// buffer is zeroized on drop. Ranking retains only scores and references.
    /// The caller bounds its candidate collection and rechecks before delivery
    /// when a subsequent operation may see a changed snapshot.
    pub fn rank_sealed_memories<'a>(
        &self,
        query: &PassageReadSnapshot<'_>,
        work: &Work,
        project_hash: &str,
        verified_source: &dyn Fn(&Work, &Retex) -> Result<(), MemoryError>,
        candidates: &'a [SealedMemory],
        limit: NonZeroUsize,
        mut score: impl FnMut(&[u8]) -> i64,
    ) -> Result<Vec<&'a MemoryReference>, DocumentCipherError> {
        query
            .domain
            .check_current(query.current_policy, query.revision)
            .map_err(DocumentCipherError::Policy)?;
        let mut eligible = Vec::new();
        let mut seen = BTreeSet::new();
        for candidate in candidates {
            let metadata = &candidate.document.attribution;
            if query
                .permits(
                    Some(&metadata.classification),
                    metadata.integrity,
                    metadata.expires_at,
                )
                .map_err(DocumentCipherError::Policy)?
            {
                let plaintext =
                    self.open_verified_memory(work, project_hash, verified_source, candidate)?;
                register_ranked_memory(&mut seen, &candidate.reference)
                    .map_err(DocumentCipherError::Memory)?;
                eligible.push((&candidate.reference, plaintext));
            }
        }
        let scored = eligible.into_iter().map(|(reference, bytes)| {
            let value = score(&bytes);
            (value, reference)
        });
        Ok(rank_scored(scored, limit))
    }

    /// Destroy this memory ciphertext's local key. Other versions keep their
    /// own keys. Already returned plaintext and external copies are unaffected.
    pub fn revoke_memory(&mut self, memory: &SealedMemory) -> Result<(), DocumentCipherError> {
        self.revoke_attributed(&memory.document)
    }

    /// Withdraw the key on this attributed document without releasing its
    /// attribution or plaintext. Subsequent authorized opens fail at the vault.
    pub fn revoke_attributed(
        &mut self,
        document: &AttributedDocument,
    ) -> Result<(), DocumentCipherError> {
        self.revoke(&document.sealed)
    }

    /// Withdraw this document's DEK. Future opens fail; prior plaintext copies
    /// and material outside the vault remain under their owners' control.
    pub fn revoke(&mut self, sealed: &SealedDocument) -> Result<(), DocumentCipherError> {
        self.vault
            .revoke(&sealed.key)
            .map_err(DocumentCipherError::Key)
    }
}

/// Check the exact object and the current confidentiality/integrity snapshot
/// before acquiring any key or issuing plaintext.
fn check_attributed_read(
    query: &PassageReadSnapshot<'_>,
    object_id: &[u8],
    generation: u64,
    document: &AttributedDocument,
) -> Result<(), DocumentCipherError> {
    query
        .domain
        .check_current(query.current_policy, query.revision)
        .map_err(DocumentCipherError::Policy)?;
    let metadata = &document.attribution;
    if metadata.object_id != object_id
        || metadata.generation != generation
        || !query
            .permits(
                Some(&metadata.classification),
                metadata.integrity,
                metadata.expires_at,
            )
            .map_err(DocumentCipherError::Policy)?
    {
        return Err(DocumentCipherError::AccessDenied);
    }
    Ok(())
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
    fn preserves_sealing_and_withdrawal_causes_independently() {
        use std::error::Error;

        // Nominal control: withdrawal success preserves the existing outcome.
        assert!(matches!(
            DocumentSealFailure::Key(KeyError::Capacity).with_cleanup(Ok(())),
            DocumentCipherError::Key(KeyError::Capacity)
        ));
        assert!(matches!(
            DocumentSealFailure::Authentication.with_cleanup(Ok(())),
            DocumentCipherError::Authentication
        ));

        // Compound failure: both typed causes survive with distinct diagnoses.
        let primary = DocumentSealFailure::Authentication;
        let failure = primary.with_cleanup(Err(KeyError::Unavailable));
        assert_eq!(failure.code(), "document-cipher-seal-cleanup");
        assert_eq!(
            failure.to_string(),
            "document sealing failed and its key cleanup failed"
        );
        assert_eq!(format!("{failure:?}"), "document-cipher-seal-cleanup");
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let written = failure.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
        assert!(written.journal.is_none() && written.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-document-cipher: document-cipher-seal-cleanup\n"
        );

        let mut closed_journal: &mut [u8] = &mut [];
        let mut console = Vec::new();
        let written = failure.write_operator_diagnostics(&mut closed_journal, &mut console);
        assert_eq!(written.journal.unwrap().kind(), std::io::ErrorKind::WriteZero);
        assert!(written.console.is_none());
        assert_eq!(console, b"document-cipher-seal-cleanup\n");
        assert!(matches!(
            failure
                .source()
                .and_then(|cause| cause.downcast_ref::<KeyError>()),
            Some(KeyError::Unavailable)
        ));
        assert!(matches!(
            failure,
            DocumentCipherError::SealCleanup {
                primary: DocumentSealFailure::Authentication,
                cleanup: KeyError::Unavailable,
            }
        ));

        // A key-vault primary is retained separately from the cleanup cause.
        let primary = DocumentSealFailure::Key(KeyError::Capacity);
        let failure = primary.with_cleanup(Err(KeyError::Unavailable));
        assert!(matches!(
            failure,
            DocumentCipherError::SealCleanup {
                primary: DocumentSealFailure::Key(KeyError::Capacity),
                cleanup: KeyError::Unavailable,
            }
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
        let Err(refusal) = cipher.seal(b"document-a", 2, b"replacement") else {
            panic!("a full vault must refuse sealing");
        };
        assert!(matches!(
            &refusal,
            DocumentCipherError::Key(KeyError::Capacity)
        ));
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let emitted =
            refusal.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
        assert!(emitted.journal.is_none() && emitted.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-document-cipher: document-cipher-key\n",
        );
        assert_eq!(
            &*cipher.open(b"document-a", 1, &sealed).unwrap(),
            b"example"
        );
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

    #[test]
    fn checks_attribution_and_current_policy_before_opening_a_document() {
        use std::collections::BTreeMap;
        use swarm_confidentiality::{ExecutionDomain, Level, Policy};
        let now = OffsetDateTime::UNIX_EPOCH;
        let classification = Classification {
            level: "private".into(),
            compartments: vec!["x".into()],
        };
        let policy = Policy {
            schema_version: 1,
            levels: vec![Level {
                id: "private".into(),
                name_fr: "Privé".into(),
                name_en: "Private".into(),
            }],
            compartments: vec!["x".into()],
            clearances: BTreeMap::from([("worker".into(), classification.clone())]),
            preparation_quarantine: false,
            provider_internet_denied: false,
        };
        let domain =
            ExecutionDomain::prepare(&policy, 1, "worker", &[Some(classification.clone())])
                .unwrap();
        let mut query = PassageReadSnapshot {
            domain: &domain,
            current_policy: &policy,
            revision: 1,
            subject_integrity: Integrity::I3,
            decision_time: now,
        };
        let mut cipher = DocumentCipher::new(NonZeroUsize::MIN);
        let mut document = cipher
            .seal_attributed(
                DocumentAttribution {
                    object_id: b"expected".to_vec(),
                    generation: 1,
                    classification,
                    integrity: Integrity::I2,
                    expires_at: now + time::Duration::seconds(1),
                },
                b"protected",
            )
            .unwrap();
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        query.subject_integrity = Integrity::I2;
        assert_eq!(
            &*cipher
                .open_attributed(&query, b"expected", 1, &document)
                .unwrap(),
            b"protected"
        );
        assert!(matches!(
            cipher.open_attributed(&query, b"other", 1, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 2, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        document.sealed.ciphertext[0] ^= 1;
        query.revision = 2;
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::Policy(
                ConfidentialityError::PolicyChanged
            ))
        ));
        query.revision = 1;
        query.decision_time = document.attribution.expires_at;
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        query.decision_time = now;
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::Authentication)
        ));
        cipher.revoke_attributed(&document).unwrap();
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::Key(KeyError::Unavailable))
        ));

        // The same unavailable key must not determine a denied read's result.
        let Err(denied) = cipher.open_attributed(&query, b"other", 1, &document) else {
            panic!("a different object must not be opened");
        };
        assert!(matches!(denied, DocumentCipherError::AccessDenied));
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let written = denied.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
        assert!(written.journal.is_none() && written.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-document-cipher: document-cipher-access-denied\n"
        );
        let mut closed_journal: &mut [u8] = &mut [];
        let mut console = Vec::new();
        let written = denied.write_operator_diagnostics(&mut closed_journal, &mut console);
        assert_eq!(written.journal.unwrap().kind(), std::io::ErrorKind::WriteZero);
        assert!(written.console.is_none());
        assert_eq!(console, b"document-cipher-access-denied\n");
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 2, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        query.decision_time = document.attribution.expires_at;
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::AccessDenied)
        ));
        query.decision_time = now;
        query.revision = 2;
        assert!(matches!(
            cipher.open_attributed(&query, b"expected", 1, &document),
            Err(DocumentCipherError::Policy(
                ConfidentialityError::PolicyChanged
            ))
        ));
    }
}
