//! Operator-invoked review-artifact receiver. Only the operator chooses the private
//! receiver directory; candidate bytes and signed requests never choose paths.
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fmt, fs,
    io::{Read, Write},
    os::unix::{fs::MetadataExt, io::AsRawFd},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, ReviewFailure>;
const DOMAIN: &str = "swarm-review-artifact-mandate-v1";
const PREDICATE: &str = "approved-artifact-sha256-v1";

/// A public receiver code and an optional cause for trusted callers. Both
/// formatting modes omit the cause because it can contain protected data.
struct ReviewFailure {
    code: &'static str,
    cause: Option<Box<dyn Error>>,
}

impl ReviewFailure {
    /// Retain the original cause of a failed stage without using it as output.
    fn caused(code: &'static str, cause: impl Error + 'static) -> Self {
        Self {
            code,
            cause: Some(Box::new(cause)),
        }
    }
}

impl From<&'static str> for ReviewFailure {
    fn from(code: &'static str) -> Self {
        Self { code, cause: None }
    }
}

impl fmt::Display for ReviewFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code)
    }
}

impl fmt::Debug for ReviewFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

impl Error for ReviewFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref()
    }
}

impl From<std::io::Error> for ReviewFailure {
    fn from(cause: std::io::Error) -> Self {
        Self::caused("review-artifact-io", cause)
    }
}

impl From<serde_json::Error> for ReviewFailure {
    fn from(cause: serde_json::Error) -> Self {
        Self::caused("review-artifact-encoding", cause)
    }
}

impl From<rusqlite::Error> for ReviewFailure {
    fn from(cause: rusqlite::Error) -> Self {
        Self::caused("receiver-storage-failed", cause)
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Classification {
    level: u32,
    compartments: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    revision: String,
    authority_public_key: String,
    reference_sha256: String,
    module_sha256: String,
    fuel: u64,
    max_artifact_bytes: u32,
    max_grant_bytes: u32,
    input_integrity: u32,
    classification: Classification,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mandate {
    domain: String,
    predicate: String,
    policy_revision: String,
    operation: String,
    attempt: String,
    receiver_key: String,
    candidate_sha256: String,
    module_sha256: String,
    input_integrity: u32,
    endorsed_integrity: u32,
    classification: Classification,
    valid_from: u64,
    valid_until: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    mandate: Mandate,
    signature: String,
}

/// Hash the exact bytes, returning canonical lowercase hex.
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Read at most the operator's permitted byte count from one regular file. An
/// extra byte proves overflow. A read error cannot become an empty artifact.
fn bounded(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    let file = super::open_input(path)?;
    if !file.metadata()?.is_file() {
        return Err("regular-file-required".into());
    }
    let mut data = Vec::new();
    file.take(maximum + 1).read_to_end(&mut data)?;
    if data.len() as u64 > maximum {
        return Err("artifact-too-large".into());
    }
    Ok(data)
}

/// Read the provisioned policy from an opened regular file. Provisioning
/// controls its size and holds the exclusive receiver lock on replacement.
fn read_policy(root: &Path) -> Result<Vec<u8>> {
    let mut file = super::open_input(&root.join("policy.json"))?;
    if !file.metadata()?.is_file() {
        return Err("regular-policy-required".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Open the operator-selected, private Linux receiver directory and retain its identity
/// for all relative file and SQLite opens. Its contents must be provisioned only
/// by the trusted receiver operator. Returning the handle pins it through commit.
fn receiver(path: &Path) -> Result<(fs::File, PathBuf)> {
    let file = super::open_input(path)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 || meta.uid() != fs::metadata("/proc/self")?.uid()
    {
        return Err("receiver-private-owner-required".into());
    }
    let held = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    Ok((file, held))
}

/// Validate the signed, typed terms and the live time window under the receiver
/// transaction. Policy, receiver key and operation coordinates come from the
/// trusted invocation. No candidate-provided label or claimed name grants authority.
fn authorize(
    grant: &Grant,
    policy: &Policy,
    signer: &SigningKey,
    op: &str,
    attempt: &str,
    hash: &str,
) -> Result<Vec<u8>> {
    let m = &grant.mandate;
    let terms = serde_json::to_vec(m)?;
    let authority = VerifyingKey::from_bytes(
        &hex::decode(&policy.authority_public_key)
            .map_err(|e| ReviewFailure::caused("authority-key-encoding", e))?
            .try_into()
            .map_err(|_| "authority-key-length")?,
    )
    .map_err(|e| ReviewFailure::caused("authority-key-invalid", e))?;
    let signature = hex::decode(&grant.signature)
        .map_err(|e| ReviewFailure::caused("grant-signature-encoding", e))?;
    let signature = Signature::from_slice(&signature)
        .map_err(|e| ReviewFailure::caused("grant-signature-length", e))?;
    authority
        .verify_strict(&terms, &signature)
        .map_err(|e| ReviewFailure::caused("grant-signature-invalid", e))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| ReviewFailure::caused("receiver-clock-invalid", e))?
        .as_secs();
    if m.domain != DOMAIN
        || m.predicate != PREDICATE
        || m.policy_revision != policy.revision
        || m.policy_revision.is_empty()
        || op.is_empty()
        || attempt.is_empty()
        || m.operation != op
        || m.attempt != attempt
        || m.receiver_key != hex::encode(signer.verifying_key().as_bytes())
        || m.candidate_sha256 != hash
        || m.module_sha256 != policy.module_sha256
        || m.input_integrity != policy.input_integrity
        || m.endorsed_integrity <= m.input_integrity
        || m.classification != policy.classification
        || m.classification.compartments.iter().any(String::is_empty)
        || !m
            .classification
            .compartments
            .windows(2)
            .all(|p| p[0] < p[1])
        || now < m.valid_from
        || now >= m.valid_until
    {
        return Err("refused-mandate-terms".into());
    }
    if hash != policy.reference_sha256 {
        return Err("refused-approved-artifact-sha256-v1".into());
    }
    Ok(terms)
}

/// Run the approved module over the candidate byte length. A normal missing
/// result, explicit refusal and trap terminate before receiver publication.
fn validate(module: &[u8], length: i32, fuel: u64) -> Result<()> {
    match super::invoke(module, length, fuel) {
        Ok(1) => Ok(()),
        Ok(0) => Err("refused-validator".into()),
        Ok(2) => Err("missing-validator-result".into()),
        Ok(_) => Err("refused-invalid-validator-verdict".into()),
        Err(super::Failure::Execution) => Err("interrupted-validator".into()),
        Err(e) => Err(e.code().into()),
    }
}

/// Commit one object and its signed receipt in a single SQLite row. An exact
/// replay verifies the whole stored pair. A conflicting operation, partial
/// storage error or failed acknowledgement never triggers automatic publication.
fn run(args: Vec<std::ffi::OsString>) -> Result<Vec<u8>> {
    let [dir, grant_path, artifact_path, operation, attempt] = args.as_slice() else {
        return Err("expected RECEIVER GRANT ARTIFACT OPERATION ATTEMPT".into());
    };
    let (held, root) = receiver(Path::new(dir))?;
    held.lock_shared()?;
    let policy_bytes = read_policy(&root)?;
    let policy: Policy = serde_json::from_slice(&policy_bytes)
        .map_err(|e| ReviewFailure::caused("invalid-receiver-policy", e))?;
    if policy.fuel == 0 || policy.max_artifact_bytes > i32::MAX as u32 {
        return Err("invalid-receiver-policy".into());
    }
    let grant: Grant = serde_json::from_slice(&bounded(
        Path::new(grant_path),
        u64::from(policy.max_grant_bytes),
    )?)
    .map_err(|e| ReviewFailure::caused("invalid-review-grant", e))?;
    let artifact = bounded(
        Path::new(artifact_path),
        u64::from(policy.max_artifact_bytes),
    )?;
    let bytes = super::load(&root.join("validator.wasm")).map_err(|e| e.code())?;
    if digest(&bytes) != policy.module_sha256 {
        return Err("validator-digest-conflict".into());
    }
    let length = i32::try_from(artifact.len())
        .map_err(|e| ReviewFailure::caused("artifact-too-large", e))?;
    validate(&bytes, length, policy.fuel)?;
    let seed: [u8; 32] = bounded(&root.join("endorser.seed"), 32)?
        .try_into()
        .map_err(|_| "endorser-seed-length")?;
    let signer = SigningKey::from_bytes(&seed);
    let op = operation.to_str().ok_or("invalid-operation")?;
    let attempt = attempt.to_str().ok_or("invalid-attempt")?;
    let hash = digest(&artifact);
    authorize(&grant, &policy, &signer, op, attempt, &hash)?;
    let mut db = Connection::open(root.join("objects.sqlite3"))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if read_policy(&root)? != policy_bytes {
        return Err("receiver-policy-changed".into());
    }
    let terms = authorize(&grant, &policy, &signer, op, attempt, &hash)?;
    let object = serde_json::to_vec(&serde_json::json!({
        "domain":"swarm-reviewed-artifact-v1","content_sha256":hash,"operation":op,
        "integrity":grant.mandate.endorsed_integrity,"classification":grant.mandate.classification
    }))?;
    let attestation = serde_json::to_vec(&serde_json::json!({
        "domain":"swarm-review-attestation-v1","mandate":grant.mandate,
        "mandate_sha256":digest(&terms),"authority_signature":grant.signature,
        "authority_public_key":policy.authority_public_key,"object_sha256":digest(&object)
    }))?;
    let receipt = serde_json::to_vec(&serde_json::json!({
        "attestation":serde_json::from_slice::<serde_json::Value>(&attestation)?,
        "signature":hex::encode(signer.sign(&attestation).to_bytes())
    }))?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS reviewed_artifacts(operation TEXT PRIMARY KEY NOT NULL, artifact BLOB NOT NULL, object BLOB NOT NULL, receipt BLOB NOT NULL)")?;
    let existing: Option<(Vec<u8>, Vec<u8>, Vec<u8>)> = tx
        .query_row(
            "SELECT artifact,object,receipt FROM reviewed_artifacts WHERE operation=?1",
            [op],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some(pair) = existing {
        if pair.0 != artifact || pair.1 != object || pair.2 != receipt {
            return Err("receiver-decision-conflict".into());
        }
    } else {
        tx.execute(
            "INSERT INTO reviewed_artifacts(operation,artifact,object,receipt) VALUES(?1,?2,?3,?4)",
            rusqlite::params![op, artifact, object, receipt],
        )?;
    }
    authorize(&grant, &policy, &signer, op, attempt, &hash)?;
    tx.commit()
        .map_err(|e| ReviewFailure::caused("receiver-commit-outcome-unconfirmed", e))?;
    Ok(receipt)
}

/// Invoke the public receiver path and flush the resulting receipt. Failure to
/// deliver stdout can follow a successful commit; recover with the exact grant.
pub(super) fn command() -> ExitCode {
    let result = run(std::env::args_os().skip(2).collect()).and_then(|receipt| {
        let mut out = std::io::stdout().lock();
        out.write_all(&receipt)
            .and_then(|_| out.write_all(b"\n"))
            .and_then(|_| out.flush())
            .map_err(|e| ReviewFailure::caused("receipt-committed-output-failed", e))?;
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let mut diagnostic = std::io::stderr().lock();
            // A broken diagnostic channel cannot change the exit status or
            // turn an already committed receipt into a retryable refusal.
            let _ = writeln!(diagnostic, "review-artifact: {e}").and_then(|_| diagnostic.flush());
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_observes_absence_refusal_candidate_and_trap() {
        for (instruction, expected) in [
            ("i32.const 1", None),
            ("i32.const 2", Some("missing-validator-result")),
            ("i32.const 0", Some("refused-validator")),
            ("i32.const 3", Some("refused-invalid-validator-verdict")),
            ("unreachable", Some("interrupted-validator")),
        ] {
            let wasm = wat::parse_str(format!(
                "(module (func (export \"check\") (param i32) (result i32) {instruction}))"
            ))
            .unwrap();
            assert_eq!(
                validate(&wasm, 12, 100)
                    .err()
                    .map(|e| e.to_string())
                    .as_deref(),
                expected
            );
        }
    }

    #[test]
    fn grant_requires_the_authority_signature_labels_reference_and_attempt() {
        let authority = SigningKey::from_bytes(&[3; 32]);
        let endorser = SigningKey::from_bytes(&[7; 32]);
        let m = Mandate {
            domain: DOMAIN.into(),
            predicate: PREDICATE.into(),
            policy_revision: "v3".into(),
            operation: "review".into(),
            attempt: "work-2".into(),
            receiver_key: hex::encode(endorser.verifying_key().to_bytes()),
            candidate_sha256: digest(b"artifact"),
            module_sha256: digest(b"module"),
            input_integrity: 1,
            endorsed_integrity: 2,
            classification: Classification {
                level: 2,
                compartments: vec!["review".into()],
            },
            valid_from: 0,
            valid_until: u64::MAX,
        };
        let mut policy = Policy {
            revision: m.policy_revision.clone(),
            authority_public_key: hex::encode(authority.verifying_key().to_bytes()),
            reference_sha256: m.candidate_sha256.clone(),
            module_sha256: m.module_sha256.clone(),
            fuel: 25,
            max_artifact_bytes: 4096,
            max_grant_bytes: 4096,
            input_integrity: 1,
            classification: Classification {
                level: 2,
                compartments: vec!["review".into()],
            },
        };
        let signature = hex::encode(authority.sign(&serde_json::to_vec(&m).unwrap()).to_bytes());
        let mut grant = Grant {
            mandate: m,
            signature,
        };
        let verify = |g: &Grant, p: &Policy, attempt: &str| {
            authorize(g, p, &endorser, "review", attempt, &digest(b"artifact"))
        };
        assert!(verify(&grant, &policy, "work-2").is_ok());
        assert!(verify(&grant, &policy, "other").is_err());
        policy.reference_sha256 = digest(b"other");
        assert_eq!(
            verify(&grant, &policy, "work-2").unwrap_err().to_string(),
            "refused-approved-artifact-sha256-v1"
        );
        policy.reference_sha256 = digest(b"artifact");
        grant.mandate.classification.compartments.clear();
        assert!(verify(&grant, &policy, "work-2").is_err());
    }
}
