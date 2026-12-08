//! Process-local custody for ephemeral data-encryption keys on a trusted Rust host.
//! The caller controls business authorization and any copies made during an operation.

pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use std::{
    collections::{HashMap, TryReserveError},
    fmt,
    io::Write,
    num::NonZeroUsize,
    sync::Arc,
};
use zeroize::Zeroizing;

const KEY_BYTES: usize = 32;

/// Opaque reference to one key in the vault that issued it. It carries no key
/// bytes and confers no authority outside the trusted host that holds the vault.
pub struct KeyHandle {
    vault: Arc<()>,
    sequence: u64,
}

/// Failures from generation, lookup or withdrawal. Formatting never exposes
/// keys, handles or details from the entropy source.
pub enum KeyError {
    /// The caller-selected live key limit was reached.
    Capacity,
    /// This vault has used its key sequence and must be replaced.
    SequenceExhausted,
    /// The vault could not reserve space for the key or its entry.
    Allocation(TryReserveError),
    /// The operating system did not supply the requested entropy.
    Entropy(getrandom::Error),
    /// The handle is foreign or no longer identifies a live key.
    Unavailable,
}

impl KeyError {
    /// Write only the fixed key failure code to protected operator outputs.
    ///
    /// The caller must be authorized to distinguish key failures and keep
    /// both sinks outside requester-visible output. Each write or flush error
    /// is returned separately. This does not read key material, render the
    /// underlying cause, or retry the failed vault operation.
    pub fn write_operator_diagnostics(
        &self,
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("WARN biba-ephemeral-key", self.code(), journal, console)
    }

    /// Return the stable code identifying the failure without exposing the
    /// handle, key bytes or underlying OS diagnostic.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Capacity => "ephemeral-key-capacity",
            Self::SequenceExhausted => "ephemeral-key-sequence-exhausted",
            Self::Allocation(_) => "ephemeral-key-allocation",
            Self::Entropy(_) => "ephemeral-key-entropy",
            Self::Unavailable => "ephemeral-key-unavailable",
        }
    }
}

impl fmt::Debug for KeyError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(self.code())
    }
}

impl fmt::Display for KeyError {
    /// Report the failure without exposing key material or live handles.
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Capacity => "ephemeral key vault at capacity",
            Self::SequenceExhausted => "ephemeral key sequence exhausted",
            Self::Allocation(_) => "ephemeral key vault allocation failed",
            Self::Entropy(_) => "ephemeral key generation failed",
            Self::Unavailable => "ephemeral key unavailable",
        })
    }
}

impl std::error::Error for KeyError {
    /// Preserve the allocation or operating-system entropy failure.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Allocation(error) => Some(error),
            Self::Entropy(error) => Some(error),
            _ => None,
        }
    }
}

/// An in-memory vault owned by a trusted Rust host. It does not persist keys
/// or mediate other readers. Destruction zeroizes its remaining owned buffers.
pub struct EphemeralKeyVault {
    identity: Arc<()>,
    sequence: u64,
    capacity: NonZeroUsize,
    keys: HashMap<u64, Zeroizing<Vec<u8>>>,
}

impl EphemeralKeyVault {
    /// Start an empty vault with the caller's maximum number of live keys.
    /// The limit is local to this vault and does not count previously withdrawn keys.
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            identity: Arc::new(()),
            sequence: 0,
            capacity,
            keys: HashMap::new(),
        }
    }

    /// Return the next sequence when the vault can issue a key.
    /// Check live capacity first. This does not allocate, draw entropy or
    /// change the sequence or key set.
    pub(crate) fn next_key_sequence(&self) -> Result<u64, KeyError> {
        if self.keys.len() >= self.capacity.get() {
            return Err(KeyError::Capacity);
        }
        self.sequence
            .checked_add(1)
            .ok_or(KeyError::SequenceExhausted)
    }

    /// Fill a protected fixed-size buffer from the operating system and return
    /// its instance-bound handle. Capacity, sequence, allocation and entropy
    /// failures leave the live keys and sequence unchanged. A partly filled
    /// buffer is zeroized on drop.
    pub fn generate(&mut self) -> Result<KeyHandle, KeyError> {
        let sequence = self.next_key_sequence()?;
        self.keys.try_reserve(1).map_err(KeyError::Allocation)?;
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(KEY_BYTES)
            .map_err(KeyError::Allocation)?;
        bytes.resize(KEY_BYTES, 0);
        getrandom::getrandom(&mut bytes).map_err(KeyError::Entropy)?;
        self.keys.insert(sequence, bytes);
        self.sequence = sequence;
        Ok(KeyHandle {
            vault: Arc::clone(&self.identity),
            sequence,
        })
    }

    /// Run a trusted local operation with a borrowed 32-byte key. A foreign or
    /// withdrawn handle returns Unavailable without running the operation.
    /// The operation owns and must protect any copies or derived material it creates.
    pub fn with_key<T>(
        &self,
        handle: &KeyHandle,
        operation: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, KeyError> {
        let sequence = self.sequence_for(handle)?;
        let bytes = self.keys.get(&sequence).ok_or(KeyError::Unavailable)?;
        Ok(operation(bytes))
    }

    /// Withdraw an instance-bound live key and zeroize the owned allocation
    /// before returning. Existing copies outside this vault are unaffected.
    /// The exclusive borrow prevents overlap with a key operation on this instance.
    pub fn revoke(&mut self, handle: &KeyHandle) -> Result<(), KeyError> {
        let sequence = self.sequence_for(handle)?;
        let bytes = self.keys.remove(&sequence).ok_or(KeyError::Unavailable)?;
        drop(bytes);
        Ok(())
    }

    /// Bind a handle to this allocation identity before inspecting any key entry.
    fn sequence_for(&self, handle: &KeyHandle) -> Result<u64, KeyError> {
        if Arc::ptr_eq(&self.identity, &handle.vault) {
            Ok(handle.sequence)
        } else {
            Err(KeyError::Unavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroize;

    #[test]
    fn revoke_refuses_later_reads_and_allows_a_fresh_key() {
        let mut vault = EphemeralKeyVault::new(NonZeroUsize::MIN);
        let key = vault.generate().unwrap();
        assert_eq!(
            vault.with_key(&key, |bytes| bytes.len()).unwrap(),
            KEY_BYTES
        );
        assert!(matches!(vault.generate(), Err(KeyError::Capacity)));
        vault.revoke(&key).unwrap();
        let refusal = vault
            .with_key::<()>(&key, |_| panic!("reader called after withdrawal"))
            .unwrap_err();
        assert!(matches!(refusal, KeyError::Unavailable));
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let written = refusal.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
        assert!(written.journal.is_none() && written.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-ephemeral-key: ephemeral-key-unavailable\n"
        );
        let mut closed_journal: &mut [u8] = &mut [];
        let mut console = Vec::new();
        let written = refusal.write_operator_diagnostics(&mut closed_journal, &mut console);
        assert_eq!(written.journal.unwrap().kind(), std::io::ErrorKind::WriteZero);
        assert!(written.console.is_none());
        assert_eq!(console, b"ephemeral-key-unavailable\n");
        assert!(matches!(vault.revoke(&key), Err(KeyError::Unavailable)));

        let fresh = vault.generate().unwrap();
        assert_eq!(
            vault.with_key(&fresh, |bytes| bytes.len()).unwrap(),
            KEY_BYTES
        );
        assert!(matches!(
            vault.with_key(&key, |_| panic!("handle was reused")),
            Err(KeyError::Unavailable)
        ));
    }

    #[test]
    fn vault_preflight_checks_capacity_before_sequence_without_consuming_either() {
        let mut vault = EphemeralKeyVault::new(NonZeroUsize::MIN);
        assert_eq!(vault.next_key_sequence().unwrap(), 1);
        assert_eq!(vault.sequence, 0);
        let key = vault.generate().unwrap();
        vault.sequence = u64::MAX;

        assert!(matches!(vault.next_key_sequence(), Err(KeyError::Capacity)));
        assert!(matches!(vault.generate(), Err(KeyError::Capacity)));
        assert_eq!(vault.keys.len(), 1);
        vault.revoke(&key).unwrap();
        assert!(matches!(
            vault.next_key_sequence(),
            Err(KeyError::SequenceExhausted)
        ));
        assert!(matches!(vault.generate(), Err(KeyError::SequenceExhausted)));
        assert_eq!(vault.sequence, u64::MAX);
        assert!(vault.keys.is_empty());
    }

    #[test]
    fn an_identical_sequence_in_another_vault_confers_no_access() {
        let mut issuer = EphemeralKeyVault::new(NonZeroUsize::MIN);
        let first = issuer.generate().unwrap();
        let mut other = EphemeralKeyVault::new(NonZeroUsize::MIN);
        let own = other.generate().unwrap();
        assert_eq!(first.sequence, own.sequence);
        assert!(matches!(
            other.with_key(&first, |_| panic!("foreign handle read")),
            Err(KeyError::Unavailable)
        ));
        assert!(matches!(other.revoke(&first), Err(KeyError::Unavailable)));
        assert_eq!(
            other.with_key(&own, |bytes| bytes.len()).unwrap(),
            KEY_BYTES
        );
    }

    #[test]
    fn diagnostics_hide_entropy_detail_and_keep_the_typed_cause() {
        use std::error::Error;

        let error = KeyError::Entropy(getrandom::Error::UNSUPPORTED);
        assert_eq!(error.code(), "ephemeral-key-entropy");
        assert_eq!(format!("{error:#?}"), "ephemeral-key-entropy");
        assert_eq!(error.to_string(), "ephemeral key generation failed");
        assert_eq!(
            error
                .source()
                .and_then(|cause| cause.downcast_ref::<getrandom::Error>()),
            Some(&getrandom::Error::UNSUPPORTED)
        );
        assert_eq!(KeyError::Capacity.code(), "ephemeral-key-capacity");
        assert_eq!(
            KeyError::SequenceExhausted.code(),
            "ephemeral-key-sequence-exhausted"
        );
        assert_eq!(KeyError::Unavailable.code(), "ephemeral-key-unavailable");
    }

    #[test]
    fn allocation_refusal_preserves_cause_and_reports_to_operator_sinks() {
        use std::error::Error;

        let mut bytes = Vec::<u8>::new();
        let cause = bytes.try_reserve_exact(usize::MAX).unwrap_err();
        let refusal = KeyError::Allocation(cause);
        assert_eq!(format!("{refusal:?}"), "ephemeral-key-allocation");
        assert_eq!(refusal.to_string(), "ephemeral key vault allocation failed");
        assert!(refusal.source().unwrap().is::<TryReserveError>());

        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let emitted =
            refusal.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
        assert!(emitted.journal.is_none() && emitted.console.is_none());
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"WARN biba-ephemeral-key: ephemeral-key-allocation\n",
        );
    }

    #[test]
    fn held_key_buffer_zeroize_overwrites_the_key_and_clears_length() {
        let mut vault = EphemeralKeyVault::new(NonZeroUsize::MIN);
        let key = vault.generate().unwrap();
        let buffer = vault.keys.get_mut(&key.sequence).unwrap();
        buffer.fill(0xa5);
        // Check the initialized key region before the Vec erases its length.
        buffer.as_mut_slice().zeroize();
        assert_eq!(&buffer[..], &[0; KEY_BYTES]);

        buffer.fill(0xa5);
        let allocation = buffer.as_ptr();
        buffer.zeroize();
        assert!(buffer.is_empty());
        assert_eq!(buffer.as_ptr(), allocation);
    }
}
