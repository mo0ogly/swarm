//! Versioned strict post-quantum public evidence contract (`ML-DSA-65`, FIPS 204).
//! Public pins must be acquired separately; signatures establish bytes, never
//! external time, collection or WORM storage. Classical (`ed25519`) and hybrid
//! (`ed25519+ml-dsa-65`) anchors are explicitly refused as active authority while
//! historical key records and their `key_id` digests remain readable in `Registry`.
use super::{
    digest, encoded, hash,
    proof::{self, ProofExport},
    TrustError as E,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ml_dsa::{
    signature::{Signer as _, Verifier as _},
    KeyInit as _, Keypair as _, MlDsa65,
};
use serde::de::{Error as _, MapAccess, SeqAccess, Visitor};

struct Unique;
impl<'de> Deserialize<'de> for Unique {
    /// Inspect each object before a map can erase duplicate keys. The stacked
    /// decoder supplies recursion protection; this pass stores no event payload.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("strict JSON")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
                let mut seen = std::collections::BTreeSet::new();
                while let Some(k) = a.next_key::<String>()? {
                    if !seen.insert(k) {
                        return Err(A::Error::custom("duplicate public evidence field"));
                    }
                    a.next_value::<Unique>()?;
                }
                Ok(Unique)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
                while a.next_element::<Unique>()?.is_some() {}
                Ok(Unique)
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Unique, E> {
                Ok(Unique)
            }
        }
        d.deserialize_any(V)
    }
}
/// Decode only the new public-evidence contract: strict UTF8/Unicode and unique
/// keys at every depth, within the existing command transport bound. No Go
/// replacement normalization is applied; historical HMAC decoding is unchanged.
pub(crate) fn decode<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, E> {
    if raw.len() > crate::COMMAND_INPUT_MAX_BYTES {
        return Err(E::Invalid("trust-public-input-size"));
    }
    fn parse<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, E> {
        let mut d = serde_json::Deserializer::from_slice(raw);
        d.disable_recursion_limit();
        let result = T::deserialize(serde_stacker::Deserializer::new(&mut d))?;
        d.end()?;
        Ok(result)
    }
    let _: Unique = parse(raw)?;
    parse(raw)
}
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::OffsetDateTime;

/// Operator policy using the existing block name. All fields explicit; positive
/// TTL in seconds even when disabled. Omission is handled by configuration.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SigningPolicy {
    pub enabled: bool,
    pub key_ttl_seconds: i64,
}
impl SigningPolicy {
    /// Enforce the historical Go duration representation, never a business cap.
    pub fn validate(&self) -> Result<(), E> {
        if !(1..=9_223_372_036).contains(&self.key_ttl_seconds) {
            return Err(E::Invalid("trust-signing-key-ttl"));
        }
        Ok(())
    }
}
/// Persisted public key record, not private material or an acquired trust pin.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublicKey {
    pub key_id: String,
    pub public_key: String,
    pub status: String,
    pub prepared_by: String,
    pub prepared_at: String,
    pub expires_at: String,
    pub configuration_revision: i64,
    pub activated_by: Option<String>,
    pub activated_at: Option<String>,
    pub activated_registry_revision: Option<u64>,
    pub retired_at: Option<String>,
    pub revoked_at: Option<String>,
}
/// Public registry. Private availability is intentionally a separate observation.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registry {
    pub schema_version: u8,
    pub revision: u64,
    pub keys: BTreeMap<String, PublicKey>,
}
impl Registry {
    /// Construct an unconfigured public registry; creates no key or authority.
    pub fn empty() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            keys: BTreeMap::new(),
        }
    }
    /// Validate persisted names, chronology and exclusive active/candidate slots.
    pub fn validate(&self) -> Result<(), E> {
        if self.schema_version != 1 {
            return Err(E::Integrity("trust-public-registry-schema"));
        }
        if self.revision==0&&!self.keys.is_empty(){return Err(E::Integrity("trust-public-registry-empty-revision"));}
        let mut active = 0;
        let mut prepared = 0;
        for (id, key) in &self.keys {
            key.validate()?;
            if id != &key.key_id
                || key
                    .activated_registry_revision
                    .is_some_and(|v| v > self.revision)
            {
                return Err(E::Integrity("trust-public-key-id"));
            }
            active += u32::from(key.status == "active");
            prepared += u32::from(key.status == "prepared");
        }
        if active > 1 || prepared > 1 {
            return Err(E::Integrity("trust-public-registry-slots"));
        }
        Ok(())
    }
    /// Checked protocol revision; exhaustion refuses before any mutation.
    pub fn next(&self) -> Result<u64, E> {
        self.revision
            .checked_add(1)
            .ok_or(E::Integrity("trust-public-registry-revision"))
    }
}
/// UTC serialization of an observed server clock, not third-party time.
pub(crate) fn stamp(now: OffsetDateTime) -> Result<String, E> {
    now.to_offset(time::UtcOffset::UTC)
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| E::Invalid("trust-public-clock"))
}
fn date(raw: &str) -> Result<OffsetDateTime, E> {
    swarm_wire_json::go_rfc3339::parse(raw).map_err(|_| E::Integrity("trust-public-date"))
}
/// Canonical algorithm label for strict post-quantum public evidence (`FIPS 204`).
pub(crate) const ALGORITHM: &str = "ml-dsa-65";
/// Protocol invariant: exact `ML-DSA-65` (FIPS 204) encoded verifying key length.
pub(crate) const PUBLIC_KEY_BYTES: usize = 1952;
/// Protocol invariant: exact `ML-DSA-65` (FIPS 204) encoded signature length.
pub(crate) const SIGNATURE_BYTES: usize = 3309;
/// Historical pre-rule Ed25519 public key length retained only to keep
/// persisted `Registry` records and `key_id` digests readable without rights.
const HISTORICAL_CLASSICAL_PUBLIC_KEY_BYTES: usize = 32;
/// Historical pre-rule hybrid (`ed25519+ml-dsa-65`) public key length retained
/// only to keep persisted `Registry` records and `key_id` digests readable without rights.
const HISTORICAL_HYBRID_PUBLIC_KEY_BYTES: usize = 32 + PUBLIC_KEY_BYTES;

/// The public key shapes a persisted `PublicKey` record may hold.
/// Only `PostQuantum` (`ML-DSA-65`, 1952 bytes) is permitted to activate, sign,
/// or verify anchors. `HistoricalClassical` (32 B) and `HistoricalHybrid` (1984 B)
/// exist solely so persisted registries and historical `key_id` digests remain
/// intact without deleting keys or data and without conferring any current right.
enum RecordKey {
    /// Pure `ML-DSA-65` (FIPS 204, 1952 bytes): the only active/verifiable shape.
    PostQuantum(ml_dsa::VerifyingKey<MlDsa65>),
    /// Historical Ed25519-only key record (32 bytes): zero signing or verification right.
    HistoricalClassical,
    /// Historical hybrid `ed25519+ml-dsa-65` key record (1984 bytes): zero signing or verification right.
    HistoricalHybrid,
}
/// Decode a record's public key by its exact protocol length. Active `ML-DSA-65`
/// keys (1952 bytes) are cryptographically validated; historical classical (32 B)
/// and hybrid (1984 B) records remain decodable only for registry preservation
/// and are refused at every signing, activation, and verification boundary.
fn record_key(raw: &str) -> Result<(Vec<u8>, RecordKey), E> {
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| E::Integrity("trust-public-key-encoding"))?;
    let key = match bytes.len() {
        PUBLIC_KEY_BYTES => RecordKey::PostQuantum(
            ml_dsa::VerifyingKey::<MlDsa65>::new_from_slice(&bytes)
                .map_err(|_| E::Integrity("trust-public-key-invalid"))?,
        ),
        HISTORICAL_CLASSICAL_PUBLIC_KEY_BYTES => RecordKey::HistoricalClassical,
        HISTORICAL_HYBRID_PUBLIC_KEY_BYTES => RecordKey::HistoricalHybrid,
        _ => return Err(E::Integrity("trust-public-key-size")),
    };
    Ok((bytes, key))
}

impl PublicKey {
    /// Whether this record holds a valid pure `ML-DSA-65` (FIPS 204) public key.
    /// Historical classical (32 B) and hybrid (1984 B) records return `false`:
    /// they cannot activate, sign, or verify anchors under the strict PQ rule.
    pub fn is_post_quantum(&self) -> bool {
        matches!(record_key(&self.public_key), Ok((_, RecordKey::PostQuantum(_))))
    }
    /// Check the independently pinned record before trusting its public bytes.
    /// Revocation rejects historical signatures; retired keys retain their period.
    pub fn validate(&self) -> Result<(), E> {
        let (key, _) = record_key(&self.public_key)?;
        if self.public_key != URL_SAFE_NO_PAD.encode(&key)
            || self.key_id != hash(&key)
            || self.configuration_revision < 1
            || !swarm_identity_contract::name(self.prepared_by.as_bytes())
        {
            return Err(E::Integrity("trust-public-key-record"));
        }
        let prepared = date(&self.prepared_at)?;
        let expires = date(&self.expires_at)?;
        if expires <= prepared {
            return Err(E::Integrity("trust-public-key-period"));
        }
        let activated = match (
            &self.activated_by,
            &self.activated_at,
            self.activated_registry_revision,
        ) {
            (None, None, None) => None,
            (Some(by), Some(at), Some(rev))
                if by != &self.prepared_by
                    && swarm_identity_contract::name(by.as_bytes())
                    && rev > 0 =>
            {
                let at = date(at)?;
                if at < prepared || at >= expires {
                    return Err(E::Integrity("trust-public-key-activation"));
                }
                Some(at)
            }
            _ => return Err(E::Integrity("trust-public-key-activation")),
        };
        if let Some(raw) = &self.retired_at {
            let retired = date(raw)?;
            if activated.is_none_or(|at| retired < at)
                || self
                    .revoked_at
                    .as_ref()
                    .is_some_and(|raw| date(raw).map_or(true, |revoked| revoked < retired))
            {
                return Err(E::Integrity("trust-public-retirement"));
            }
        }
        if let Some(raw) = &self.revoked_at {
            let revoked = date(raw)?;
            if revoked < prepared || activated.is_some_and(|at| revoked < at) {
                return Err(E::Integrity("trust-public-revocation"));
            }
        }
        match self.status.as_str() {
            "prepared"
                if activated.is_none()
                    && self.retired_at.is_none()
                    && self.revoked_at.is_none() => {}
            "active"
                if activated.is_some()
                    && self.retired_at.is_none()
                    && self.revoked_at.is_none() => {}
            "retired"
                if activated.is_some()
                    && self
                        .retired_at
                        .as_ref()
                        .is_some_and(|v| date(v).is_ok_and(|at| Some(at) >= activated))
                    && self.revoked_at.is_none() => {}
            "revoked"
                if self
                    .revoked_at
                    .as_ref()
                    .is_some_and(|v| date(v).is_ok_and(|at| at >= prepared)) => {}
            _ => return Err(E::Integrity("trust-public-key-status")),
        }
        Ok(())
    }
}
/// New Rust contract, distinct from historical HMAC schema1 and Go schema3.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublicAnchor {
    pub schema_version: u8,
    pub domain: String,
    pub key_id: String,
    pub registry_revision: u64,
    pub configuration_revision: i64,
    pub sequence: i64,
    pub hash: String,
    pub export_digest: String,
    pub signed_at: String,
    pub signature: String,
}
/// Domain of historical classical Ed25519-only anchors (schema 1): always refused.
const DOMAIN_CLASSICAL: &str = "swarm-rust-public-evidence-v1";
/// Domain of historical hybrid `ed25519+ml-dsa-65` anchors (schema 2): always refused.
const DOMAIN_HYBRID: &str = "swarm-rust-public-evidence-v2";
/// Domain of strict post-quantum `ML-DSA-65` (FIPS 204) anchors (schema 3).
const DOMAIN: &str = "swarm-rust-public-evidence-v3";
/// Fixed field order and wire codec define this contract's signed bytes. This
/// is not RFC8785; no signature field participates in its own preimage.
fn preimage(anchor: &PublicAnchor) -> Result<Vec<u8>, E> {
    #[derive(Serialize)]
    struct Signed<'a> {
        domain: &'a str,
        schema_version: u8,
        key_id: &'a str,
        registry_revision: u64,
        configuration_revision: i64,
        sequence: i64,
        hash: &'a str,
        export_digest: &'a str,
        signed_at: &'a str,
    }
    encoded(&Signed {
        domain: &anchor.domain,
        schema_version: anchor.schema_version,
        key_id: &anchor.key_id,
        registry_revision: anchor.registry_revision,
        configuration_revision: anchor.configuration_revision,
        sequence: anchor.sequence,
        hash: &anchor.hash,
        export_digest: &anchor.export_digest,
        signed_at: &anchor.signed_at,
    })
}
/// Sign an already verified complete export with the exact active pure `ML-DSA-65`
/// key (`schema_version: 3`, `swarm-rust-public-evidence-v3`). The storage owner
/// must first verify current principal, policy, Root and revision. Any historical
/// classical or hybrid key record refuses authorization with zero side effects.
pub(crate) fn sign(
    export: &ProofExport,
    key: &PublicKey,
    registry_revision: u64,
    private: &ml_dsa::SigningKey<MlDsa65>,
    now: OffsetDateTime,
) -> Result<PublicAnchor, E> {
    proof::verify_chain(export)?;
    key.validate()?;
    if key.status != "active"
        || now >= date(&key.expires_at)?
        || key
            .activated_at
            .as_ref()
            .is_none_or(|v| date(v).map_or(true, |at| now < at))
        || !key.is_post_quantum()
        || URL_SAFE_NO_PAD.encode(private.verifying_key().encode()) != key.public_key
    {
        return Err(E::Authorization);
    }
    let last = export
        .evidence
        .last()
        .ok_or(E::Invalid("aucune preuve à ancrer"))?;
    let mut anchor = PublicAnchor {
        schema_version: 3,
        domain: DOMAIN.into(),
        key_id: key.key_id.clone(),
        registry_revision,
        configuration_revision: key.configuration_revision,
        sequence: last.sequence,
        hash: last.hash.clone(),
        export_digest: digest(export)?,
        signed_at: stamp(now)?,
        signature: String::new(),
    };
    let message = preimage(&anchor)?;
    let signature = private
        .try_sign(&message)
        .map_err(|_| E::Integrity("trust-public-signing"))?;
    anchor.signature = URL_SAFE_NO_PAD.encode(signature.encode());
    Ok(anchor)
}

/// An anchor and its separately acquired trusted public record. Neither becomes
/// trusted merely because it appears in the same verification input document.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    anchor: PublicAnchor,
    trusted_key: PublicKey,
}
fn checkpoint<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Checkpoint>, D::Error> {
    Checkpoint::deserialize(d).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyInput {
    export: ProofExport,
    anchor: PublicAnchor,
    trusted_key: PublicKey,
    #[serde(default, deserialize_with = "checkpoint")]
    trusted_checkpoint: Option<Checkpoint>,
}
/// Verify bytes, exact key/registry binding and historical signing period using
/// only the caller's trusted pin. This never consults a Root or current clock.
/// Strict post-quantum enforcement: only pure `ML-DSA-65` (`schema_version: 3`,
/// `swarm-rust-public-evidence-v3`) is accepted. Classical (`v1` / 32-byte key)
/// refuses `trust-public-anchor-prequantum-refused`, hybrid (`v2` / 1984-byte
/// key) refuses `trust-public-anchor-hybrid-refused`, and any other mismatch
/// refuses `trust-public-anchor-binding`.
fn verify_anchor(export: &ProofExport, a: &PublicAnchor, key: &PublicKey) -> Result<(), E> {
    proof::verify_chain(export)?;
    key.validate()?;
    let last = export
        .evidence
        .last()
        .ok_or(E::Integrity("trust-public-empty-export"))?;
    let at = date(&a.signed_at)?;
    let (_, public) = record_key(&key.public_key)?;
    let public = match (public, a.schema_version, a.domain.as_str()) {
        (RecordKey::PostQuantum(vk), 3, DOMAIN) => vk,
        (RecordKey::HistoricalClassical, _, _) | (_, 1, _) | (_, _, DOMAIN_CLASSICAL) => {
            return Err(E::Integrity("trust-public-anchor-prequantum-refused"));
        }
        (RecordKey::HistoricalHybrid, _, _) | (_, 2, _) | (_, _, DOMAIN_HYBRID) => {
            return Err(E::Integrity("trust-public-anchor-hybrid-refused"));
        }
        _ => return Err(E::Integrity("trust-public-anchor-binding")),
    };
    if a.key_id != key.key_id
        || a.configuration_revision != key.configuration_revision
        || a.registry_revision < key.activated_registry_revision.unwrap_or(u64::MAX)
        || a.sequence != last.sequence
        || a.hash != last.hash
        || a.export_digest != digest(export)?
        || !matches!(key.status.as_str(), "active" | "retired")
        || at >= date(&key.expires_at)?
        || key
            .activated_at
            .as_ref()
            .is_none_or(|v| date(v).map_or(true, |start| at < start))
        || key
            .retired_at
            .as_ref()
            .is_some_and(|v| date(v).map_or(true, |end| at > end))
    {
        return Err(E::Integrity("trust-public-anchor-binding"));
    }
    let signature = URL_SAFE_NO_PAD
        .decode(&a.signature)
        .map_err(|_| E::Integrity("trust-public-signature-encoding"))?;
    if URL_SAFE_NO_PAD.encode(&signature) != a.signature {
        return Err(E::Integrity("trust-public-signature-canonical"));
    }
    if signature.len() != SIGNATURE_BYTES {
        return Err(E::Integrity("trust-public-signature-size"));
    }
    let decoded = ml_dsa::Signature::<MlDsa65>::try_from(signature.as_slice())
        .map_err(|_| E::Integrity("trust-public-signature-size"))?;
    let message = preimage(a)?;
    public
        .verify(&message, &decoded)
        .map_err(|_| E::Integrity("trust-public-signature"))?;
    Ok(())
}
/// Pure public verification. A separate checkpoint authenticates an exact prefix
/// and rejects authentic rollback/divergence. Only strict post-quantum `ML-DSA-65`
/// (`schema_version: 3`) anchors and checkpoints are accepted; classical (`v1`)
/// and hybrid (`v2`) chains refuse without effect. Omission explicitly reports
/// `checkpoint_verified: false`; null/incomplete checkpoints refuse. No external
/// service or time is inferred.
pub fn verify(raw: &[u8]) -> Result<Vec<u8>, E> {
    verify_input(decode(raw)?)
}

/// Verify a signed export against a mandatory, separately acquired strict
/// post-quantum `ML-DSA-65` checkpoint. Absence refuses with a stable integrity
/// reason. Malformed input, classical/hybrid anchors, and checkpoint mismatches
/// propagate their typed errors. This read-only operation trusts the caller's
/// pins and never consults Root, network or time.
pub fn verify_checkpoint(raw: &[u8]) -> Result<Vec<u8>, E> {
    let input: VerifyInput = decode(raw)?;
    if input.trusted_checkpoint.is_none() {
        return Err(E::Integrity("trust-public-checkpoint-required"));
    }
    verify_input(input)
}

/// Exact content-free event commitment expected by the protected caller.
/// The caller independently obtains the trusted checkpoint and current key.
pub(crate) struct ExpectedCheckpointEvent<'a> {
    pub kind: &'a str,
    pub object_id: &'a str,
    pub content_digest: &'a str,
    pub original_digest: &'a str,
}

/// Verify an exact event in a separately acquired strict post-quantum `ML-DSA-65`
/// checkpoint prefix. A later export cannot provide the missing proof of
/// inclusion. Bind the supplied public pins to the verification input, verify
/// both `ML-DSA-65` signatures (refusing classical and hybrid anchors), and
/// reject duplicate events or digest substitutions. No Root IO, key discovery,
/// freshness, custody or authority is established by this pure operation.
pub(crate) fn verify_checkpoint_event(
    raw: &[u8], trusted_checkpoint: &[u8], trusted_key: &[u8],
    expected: &ExpectedCheckpointEvent<'_>,
) -> Result<(), E> {
    let input: VerifyInput = decode(raw)?;
    let checkpoint: Checkpoint = decode(trusted_checkpoint)?;
    let key: PublicKey = decode(trusted_key)?;
    let supplied = input.trusted_checkpoint.as_ref()
        .ok_or(E::Integrity("trust-public-checkpoint-required"))?;
    if encoded(&supplied.anchor)? != encoded(&checkpoint.anchor)?
        || encoded(&supplied.trusted_key)? != encoded(&checkpoint.trusted_key)?
        || encoded(&input.trusted_key)? != encoded(&key)?
    {
        return Err(E::Integrity("trust-public-checkpoint-pin-mismatch"));
    }
    verify_anchor(&input.export, &input.anchor, &key)?;
    verify_prefix(&input.export, input.anchor.sequence, &checkpoint)?;
    let mut matching = input.export.evidence.iter().filter(|event| {
        event.kind == expected.kind && event.object_id == expected.object_id
    });
    let event = matching.next().ok_or(E::Integrity("trust-public-checkpoint-event-missing"))?;
    if matching.next().is_some()
        || event.sequence > checkpoint.anchor.sequence
        || event.content_digest != expected.content_digest
        || event.original_digest != expected.original_digest
    {
        return Err(E::Integrity("trust-public-checkpoint-event-mismatch"));
    }
    Ok(())
}

/// Reconstruct and verify the exact complete strict post-quantum prefix
/// represented by an older checkpoint. A longer export cannot replace the
/// retained prefix.
fn verify_prefix(export: &ProofExport, latest_sequence: i64, old: &Checkpoint) -> Result<(), E> {
    if old.anchor.sequence < 1 || old.anchor.sequence > latest_sequence {
        return Err(E::Integrity("trust-public-checkpoint-rollback"));
    }
    let length = usize::try_from(old.anchor.sequence)
        .map_err(|_| E::Integrity("trust-public-prefix-size"))?;
    let mut prefix = export.clone();
    prefix.evidence.truncate(length);
    prefix
        .originals
        .retain(|key, _| prefix.evidence.iter().any(|e| &e.original_digest == key));
    verify_anchor(&prefix, &old.anchor, &old.trusted_key)
}

/// A successful retention outcome. Replays retain the first checkpoint for the
/// sequence and do not replace its key or signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointUpdate {
    Advanced,
    Unchanged,
}

/// In-process retention of the latest verified strict post-quantum checkpoint.
/// The owner must acquire its trusted keys independently and protect this value.
/// This type does no storage, scheduling, key discovery, or independent custody
/// verification.
#[derive(Default)]
pub struct PublicCheckpointRetention {
    latest: Option<Checkpoint>,
}

impl PublicCheckpointRetention {
    /// Report the retained sequence. An empty value has never accepted a checkpoint.
    pub fn sequence(&self) -> Option<i64> {
        self.latest.as_ref().map(|value| value.anchor.sequence)
    }

    /// Retain a verified pure `ML-DSA-65` export only if it preserves the retained
    /// prefix. The separately supplied key must exactly match the proof's public
    /// record. Classical (`v1`) and hybrid (`v2`) anchors or checkpoints refuse
    /// and leave the retained checkpoint untouched. A same-sequence replay leaves
    /// the first retained checkpoint in place and reports `Unchanged`.
    pub fn retain(&mut self, raw: &[u8], trusted_key: &[u8]) -> Result<CheckpointUpdate, E> {
        let input: VerifyInput = decode(raw)?;
        let key: PublicKey = decode(trusted_key)?;
        if encoded(&key)? != encoded(&input.trusted_key)? {
            return Err(E::Integrity("trust-public-retention-key-mismatch"));
        }
        verify_anchor(&input.export, &input.anchor, &key)?;
        if let Some(supplied) = &input.trusted_checkpoint {
            verify_prefix(&input.export, input.anchor.sequence, supplied)?;
        }
        if let Some(retained) = &self.latest {
            verify_prefix(&input.export, input.anchor.sequence, retained)?;
            if retained.anchor.sequence == input.anchor.sequence {
                return Ok(CheckpointUpdate::Unchanged);
            }
        }
        self.latest = Some(Checkpoint {
            anchor: input.anchor,
            trusted_key: key,
        });
        Ok(CheckpointUpdate::Advanced)
    }
}

/// Verify the current strict post-quantum anchor and any checkpoint against the
/// same export bytes. A supplied checkpoint always participates in the verdict.
/// Accepted verdicts always report `signature_algorithm: "ml-dsa-65"` and
/// `post_quantum: true`; classical and hybrid anchors refuse without effect.
fn verify_input(input: VerifyInput) -> Result<Vec<u8>, E> {
    verify_anchor(&input.export, &input.anchor, &input.trusted_key)?;
    let checkpoint_verified = if let Some(c) = &input.trusted_checkpoint {
        verify_prefix(&input.export, input.anchor.sequence, c)?;
        true
    } else {
        false
    };
    encoded(
        &serde_json::json!({"schema_version":1,"verified":true,"signature_verified":true,"signature_algorithm":ALGORITHM,"post_quantum":true,"checkpoint_verified":checkpoint_verified,"sequence":input.anchor.sequence.to_string(),"hash":input.anchor.hash,"key_id":input.anchor.key_id,"simulation":true,"third_party_time_verified":false,"physical_immutability_verified":false}),
    )
}

#[cfg(test)]
mod pq_strict_tests {
    //! Strict post-quantum `ML-DSA-65` unit checks: positive v3 signing and
    //! checkpoint verification, preservation of historical classical/hybrid
    //! `Registry` records without active rights, and zero-effect refusals of
    //! classical, hybrid, relabelled, and downgraded chains.
    use super::*;
    use ed25519_dalek::Signer as _;

    fn at(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1792880000 + seconds).unwrap()
    }
    /// A key record active from the fixture instant for one hour.
    fn record(public: &[u8]) -> PublicKey {
        PublicKey {
            key_id: hash(public),
            public_key: URL_SAFE_NO_PAD.encode(public),
            status: "active".into(),
            prepared_by: "preparer".into(),
            prepared_at: stamp(at(0)).unwrap(),
            expires_at: stamp(at(3600)).unwrap(),
            configuration_revision: 1,
            activated_by: Some("activator".into()),
            activated_at: Some(stamp(at(1)).unwrap()),
            activated_registry_revision: Some(1),
            retired_at: None,
            revoked_at: None,
        }
    }
    fn pq_key() -> (ml_dsa::SigningKey<MlDsa65>, PublicKey) {
        let private = ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from([7; 32]));
        let public = record(&private.verifying_key().encode());
        (private, public)
    }
    fn classical_anchor(export: &ProofExport, now: OffsetDateTime) -> (PublicAnchor, PublicKey) {
        let private = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let key = record(&private.verifying_key().to_bytes());
        let last = export.evidence.last().unwrap();
        let mut anchor = PublicAnchor {
            schema_version: 1,
            domain: DOMAIN_CLASSICAL.into(),
            key_id: key.key_id.clone(),
            registry_revision: 1,
            configuration_revision: 1,
            sequence: last.sequence,
            hash: last.hash.clone(),
            export_digest: digest(export).unwrap(),
            signed_at: stamp(now).unwrap(),
            signature: String::new(),
        };
        anchor.signature =
            URL_SAFE_NO_PAD.encode(private.sign(&preimage(&anchor).unwrap()).to_bytes());
        (anchor, key)
    }
    fn hybrid_anchor(export: &ProofExport, now: OffsetDateTime) -> (PublicAnchor, PublicKey) {
        let private = swarm_hybrid_signature::SigningKey::from_seeds(&[11; 32], &[111; 32]);
        let key = record(&private.verifying_key().to_bytes());
        let last = export.evidence.last().unwrap();
        let mut anchor = PublicAnchor {
            schema_version: 2,
            domain: DOMAIN_HYBRID.into(),
            key_id: key.key_id.clone(),
            registry_revision: 1,
            configuration_revision: 1,
            sequence: last.sequence,
            hash: last.hash.clone(),
            export_digest: digest(export).unwrap(),
            signed_at: stamp(now).unwrap(),
            signature: String::new(),
        };
        anchor.signature = URL_SAFE_NO_PAD.encode(
            private
                .sign(b"", &preimage(&anchor).unwrap())
                .unwrap()
                .to_bytes(),
        );
        (anchor, key)
    }
    fn export() -> ProofExport {
        proof::export(&proof::tests::fixture()).unwrap()
    }
    fn verdict(
        export: &ProofExport,
        anchor: &PublicAnchor,
        key: &PublicKey,
        checkpoint: Option<Checkpoint>,
    ) -> Result<serde_json::Value, E> {
        let raw = verify_input(VerifyInput {
            export: export.clone(),
            anchor: anchor.clone(),
            trusted_key: key.clone(),
            trusted_checkpoint: checkpoint,
        })?;
        Ok(serde_json::from_slice(&raw).unwrap())
    }

    /// Exercise a real strict post-quantum signed prefix with a later authentic
    /// event. Only the checkpointed pure `ML-DSA-65` prefix satisfies the event
    /// contract; classical and hybrid anchors refuse.
    #[test]
    fn bf25_checkpoint_event_requires_exact_independent_pq_prefix() {
        let export = export();
        assert!(export.evidence.len() > 1);
        let mut prefix = export.clone();
        prefix.evidence.truncate(1);
        prefix
            .originals
            .retain(|key, _| prefix.evidence.iter().any(|e| &e.original_digest == key));
        let (private, key) = pq_key();
        let checkpoint = sign(&prefix, &key, 1, &private, at(10)).unwrap();
        let anchor = sign(&export, &key, 1, &private, at(11)).unwrap();
        let part = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        let key_raw = encoded(&key).unwrap();
        let pin = format!(
            r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&checkpoint).unwrap()),
            part(key_raw.clone())
        )
        .into_bytes();
        let input = format!(
            r#"{{"export":{},"anchor":{},"trusted_key":{},"trusted_checkpoint":{}}}"#,
            part(encoded(&export).unwrap()),
            part(encoded(&anchor).unwrap()),
            part(key_raw.clone()),
            part(pin.clone())
        )
        .into_bytes();
        let first = &export.evidence[0];
        let last = export.evidence.last().unwrap();
        let wanted = ExpectedCheckpointEvent {
            kind: &first.kind,
            object_id: &first.object_id,
            content_digest: &first.content_digest,
            original_digest: &first.original_digest,
        };
        verify_checkpoint_event(&input, &pin, &key_raw, &wanted).unwrap();
        let later = ExpectedCheckpointEvent {
            kind: &last.kind,
            object_id: &last.object_id,
            content_digest: &last.content_digest,
            original_digest: &last.original_digest,
        };
        assert!(matches!(
            verify_checkpoint_event(&input, &pin, &key_raw, &later),
            Err(E::Integrity("trust-public-checkpoint-event-mismatch"))
        ));
        let changed = ExpectedCheckpointEvent {
            content_digest: "substituted",
            ..wanted
        };
        assert!(matches!(
            verify_checkpoint_event(&input, &pin, &key_raw, &changed),
            Err(E::Integrity("trust-public-checkpoint-event-mismatch"))
        ));
        let later_pin = format!(
            r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&anchor).unwrap()),
            part(key_raw.clone())
        )
        .into_bytes();
        assert!(matches!(
            verify_checkpoint_event(&input, &later_pin, &key_raw, &wanted),
            Err(E::Integrity("trust-public-checkpoint-pin-mismatch"))
        ));
        // Classical and hybrid checkpoint events MUST be refused.
        let (hyb_cp, hyb_key) = hybrid_anchor(&prefix, at(10));
        let (hyb_cur, _) = hybrid_anchor(&export, at(11));
        let hyb_key_raw = encoded(&hyb_key).unwrap();
        let hyb_pin = format!(
            r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&hyb_cp).unwrap()),
            part(hyb_key_raw.clone())
        )
        .into_bytes();
        let hyb_input = format!(
            r#"{{"export":{},"anchor":{},"trusted_key":{},"trusted_checkpoint":{}}}"#,
            part(encoded(&export).unwrap()),
            part(encoded(&hyb_cur).unwrap()),
            part(hyb_key_raw.clone()),
            part(hyb_pin.clone())
        )
        .into_bytes();
        assert!(matches!(
            verify_checkpoint_event(&hyb_input, &hyb_pin, &hyb_key_raw, &wanted),
            Err(E::Integrity("trust-public-anchor-hybrid-refused"))
        ));
        let (cls_cp, cls_key) = classical_anchor(&prefix, at(10));
        let (cls_cur, _) = classical_anchor(&export, at(11));
        let cls_key_raw = encoded(&cls_key).unwrap();
        let cls_pin = format!(
            r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&cls_cp).unwrap()),
            part(cls_key_raw.clone())
        )
        .into_bytes();
        let cls_input = format!(
            r#"{{"export":{},"anchor":{},"trusted_key":{},"trusted_checkpoint":{}}}"#,
            part(encoded(&export).unwrap()),
            part(encoded(&cls_cur).unwrap()),
            part(cls_key_raw.clone()),
            part(cls_pin.clone())
        )
        .into_bytes();
        assert!(matches!(
            verify_checkpoint_event(&cls_input, &cls_pin, &cls_key_raw, &wanted),
            Err(E::Integrity("trust-public-anchor-prequantum-refused"))
        ));
        verify_checkpoint_event(&input, &pin, &key_raw, &wanted).unwrap();
    }

    #[test]
    fn new_anchors_are_strict_ml_dsa_65_and_say_so() {
        let export = export();
        let (private, key) = pq_key();
        assert!(key.is_post_quantum());
        assert_eq!(
            URL_SAFE_NO_PAD.decode(&key.public_key).unwrap().len(),
            PUBLIC_KEY_BYTES
        );
        let anchor = sign(&export, &key, 1, &private, at(10)).unwrap();
        assert_eq!((anchor.schema_version, anchor.domain.as_str()), (3, DOMAIN));
        assert_eq!(
            URL_SAFE_NO_PAD.decode(&anchor.signature).unwrap().len(),
            SIGNATURE_BYTES
        );
        let v = verdict(&export, &anchor, &key, None).unwrap();
        assert_eq!(
            (
                v["verified"].clone(),
                v["signature_algorithm"].clone(),
                v["post_quantum"].clone()
            ),
            (true.into(), ALGORITHM.into(), true.into())
        );
    }

    #[test]
    fn historical_classical_and_hybrid_records_stay_readable_in_registry_without_rights() {
        let export = export();
        let (classical, mut classical_key) = classical_anchor(&export, at(10));
        let (hybrid, mut hybrid_key) = hybrid_anchor(&export, at(10));
        let (private, pq_record) = pq_key();

        assert!(!classical_key.is_post_quantum());
        assert!(!hybrid_key.is_post_quantum());
        assert!(pq_record.is_post_quantum());

        // Neither historical classical nor historical hybrid can sign.
        assert!(matches!(
            sign(&export, &classical_key, 1, &private, at(10)),
            Err(E::Authorization)
        ));
        assert!(matches!(
            sign(&export, &hybrid_key, 1, &private, at(10)),
            Err(E::Authorization)
        ));

        // Neither historical classical nor historical hybrid verifies as active authority.
        assert!(matches!(
            verdict(&export, &classical, &classical_key, None),
            Err(E::Integrity("trust-public-anchor-prequantum-refused"))
        ));
        assert!(matches!(
            verdict(&export, &hybrid, &hybrid_key, None),
            Err(E::Integrity("trust-public-anchor-hybrid-refused"))
        ));

        // Persisted Registry preserves retired historical records and their key_id digests.
        classical_key.status = "retired".into();
        classical_key.retired_at = Some(stamp(at(5)).unwrap());
        hybrid_key.status = "retired".into();
        hybrid_key.retired_at = Some(stamp(at(6)).unwrap());
        let mut keys = BTreeMap::new();
        keys.insert(classical_key.key_id.clone(), classical_key.clone());
        keys.insert(hybrid_key.key_id.clone(), hybrid_key.clone());
        keys.insert(pq_record.key_id.clone(), pq_record.clone());
        let registry = Registry {
            schema_version: 1,
            revision: 3,
            keys,
        };
        registry.validate().unwrap();
        assert_eq!(registry.keys.len(), 3);
        assert!(registry.keys.contains_key(&classical_key.key_id));
        assert!(registry.keys.contains_key(&hybrid_key.key_id));
        assert!(registry.keys.contains_key(&pq_record.key_id));
    }

    #[test]
    fn schema_and_key_shape_cannot_be_mixed_or_downgraded() {
        let export = export();
        let (private, pq_record) = pq_key();
        let pq_anchor = sign(&export, &pq_record, 1, &private, at(10)).unwrap();
        let (classical, classical_record) = classical_anchor(&export, at(10));
        let (hybrid, hybrid_record) = hybrid_anchor(&export, at(10));

        let mut classical_relabelled = classical.clone();
        classical_relabelled.schema_version = 3;
        classical_relabelled.domain = DOMAIN.into();
        assert!(matches!(
            verdict(&export, &classical_relabelled, &classical_record, None),
            Err(E::Integrity("trust-public-anchor-prequantum-refused"))
        ));

        let mut hybrid_relabelled = hybrid.clone();
        hybrid_relabelled.schema_version = 3;
        hybrid_relabelled.domain = DOMAIN.into();
        assert!(matches!(
            verdict(&export, &hybrid_relabelled, &hybrid_record, None),
            Err(E::Integrity("trust-public-anchor-hybrid-refused"))
        ));

        let mut downgraded_v2 = pq_anchor.clone();
        downgraded_v2.schema_version = 2;
        downgraded_v2.domain = DOMAIN_HYBRID.into();
        assert!(matches!(
            verdict(&export, &downgraded_v2, &pq_record, None),
            Err(E::Integrity("trust-public-anchor-hybrid-refused"))
        ));

        let mut downgraded_v1 = pq_anchor.clone();
        downgraded_v1.schema_version = 1;
        downgraded_v1.domain = DOMAIN_CLASSICAL.into();
        assert!(matches!(
            verdict(&export, &downgraded_v1, &pq_record, None),
            Err(E::Integrity("trust-public-anchor-prequantum-refused"))
        ));

        // Classical and hybrid checkpoints cannot bridge into a PQ anchor.
        let classical_cp = Checkpoint {
            anchor: classical,
            trusted_key: classical_record,
        };
        let hybrid_cp = Checkpoint {
            anchor: hybrid,
            trusted_key: hybrid_record,
        };
        assert!(matches!(
            verdict(&export, &pq_anchor, &pq_record, Some(classical_cp)),
            Err(E::Integrity("trust-public-anchor-prequantum-refused"))
        ));
        assert!(matches!(
            verdict(&export, &pq_anchor, &pq_record, Some(hybrid_cp)),
            Err(E::Integrity("trust-public-anchor-hybrid-refused"))
        ));
    }
}
