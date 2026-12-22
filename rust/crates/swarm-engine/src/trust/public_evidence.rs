//! Versioned public evidence contract. Public pins must be acquired separately;
//! signatures establish bytes, never external time, collection or WORM storage.
use super::{
    digest, encoded, hash,
    proof::{self, ProofExport},
    TrustError as E,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use swarm_hybrid_signature as hybrid;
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
/// The two public key shapes a record may hold. `Classical` exists only so
/// that evidence signed before the hybrid rule stays readable and checkable as
/// history; it can never sign again and never anchors anything new.
enum RecordKey {
    /// Ed25519 followed by ML-DSA-65: the only shape new keys take.
    Hybrid(hybrid::VerifyingKey),
    /// Ed25519 alone, from a record created before the hybrid rule.
    Classical(VerifyingKey),
}
/// Decode a record's key by its exact length. Any other length, a weak or
/// invalid Ed25519 half, or an incomplete hybrid key refuses.
fn record_key(raw: &str) -> Result<(Vec<u8>, RecordKey), E> {
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| E::Integrity("trust-public-key-encoding"))?;
    let key = match bytes.len() {
        hybrid::PUBLIC_KEY_BYTES => RecordKey::Hybrid(
            hybrid::VerifyingKey::from_bytes(&bytes).map_err(|_| E::Integrity("trust-public-key-invalid"))?,
        ),
        32 => {
            let array: [u8; 32] = bytes.as_slice().try_into().map_err(|_| E::Integrity("trust-public-key-size"))?;
            let verifying = VerifyingKey::from_bytes(&array).map_err(|_| E::Integrity("trust-public-key-invalid"))?;
            if verifying.is_weak() {
                return Err(E::Integrity("trust-public-key-weak"));
            }
            RecordKey::Classical(verifying)
        }
        _ => return Err(E::Integrity("trust-public-key-size")),
    };
    Ok((bytes, key))
}

/// How an anchor was signed, reported in every verdict so a reader can never
/// mistake pre-rule history for current assurance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorSignature {
    /// Both Ed25519 and ML-DSA-65 verified.
    Hybrid,
    /// Ed25519 alone verified: an anchor older than the hybrid rule.
    Classical,
}
impl AnchorSignature {
    fn label(self) -> &'static str {
        match self {
            Self::Hybrid => hybrid::ALGORITHM,
            Self::Classical => "ed25519",
        }
    }
}

impl PublicKey {
    /// Whether this record holds a complete hybrid key. A classical record is
    /// history only: it cannot sign and cannot follow a hybrid checkpoint.
    pub fn is_hybrid(&self) -> bool {
        matches!(record_key(&self.public_key), Ok((_, RecordKey::Hybrid(_))))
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
/// Domain and schema of anchors signed with Ed25519 alone, before the hybrid
/// rule. Verified as history; never produced any more.
const DOMAIN_CLASSICAL: &str = "swarm-rust-public-evidence-v1";
/// Domain of anchors carrying the mandatory hybrid signature (schema 2).
const DOMAIN: &str = "swarm-rust-public-evidence-v2";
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
/// Sign an already verified complete export with the exact active key. The
/// storage owner must first verify current principal, policy, Root and revision.
/// Only a hybrid key signs: an active classical record refuses authorization,
/// so no Ed25519-only anchor is produced after the hybrid rule. Signing the
/// current export with a hybrid key is also what bridges a chain whose earlier
/// anchors were classical, since the export digest covers the whole chain.
pub(crate) fn sign(
    export: &ProofExport,
    key: &PublicKey,
    registry_revision: u64,
    private: &hybrid::SigningKey,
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
        || !key.is_hybrid()
        || URL_SAFE_NO_PAD.encode(private.verifying_key().to_bytes()) != key.public_key
    {
        return Err(E::Authorization);
    }
    let last = export
        .evidence
        .last()
        .ok_or(E::Invalid("aucune preuve à ancrer"))?;
    let mut anchor = PublicAnchor {
        schema_version: 2,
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
    let signature = private
        .sign(b"", &preimage(&anchor)?)
        .map_err(|_| E::Integrity("trust-public-signing"))?;
    anchor.signature = URL_SAFE_NO_PAD.encode(signature.to_bytes());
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
/// The anchor's schema and domain must match its key's shape: schema 2 with a
/// hybrid key, or schema 1 with a classical key for pre-rule history. A mixed
/// pair refuses, so a classical signature cannot be presented under the
/// current schema nor a hybrid key be downgraded. Returns how it was signed.
fn verify_anchor(export: &ProofExport, a: &PublicAnchor, key: &PublicKey) -> Result<AnchorSignature, E> {
    proof::verify_chain(export)?;
    key.validate()?;
    let last = export
        .evidence
        .last()
        .ok_or(E::Integrity("trust-public-empty-export"))?;
    let at = date(&a.signed_at)?;
    let (_, public) = record_key(&key.public_key)?;
    let shape = match (&public, a.schema_version, a.domain.as_str()) {
        (RecordKey::Hybrid(_), 2, DOMAIN) => AnchorSignature::Hybrid,
        (RecordKey::Classical(_), 1, DOMAIN_CLASSICAL) => AnchorSignature::Classical,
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
    let message = preimage(a)?;
    match public {
        RecordKey::Hybrid(public) => {
            let signature = hybrid::Signature::from_bytes(&signature)
                .map_err(|_| E::Integrity("trust-public-signature-size"))?;
            public
                .verify(b"", &message, &signature)
                .map_err(|_| E::Integrity("trust-public-signature"))?;
        }
        RecordKey::Classical(public) => {
            let signature = Signature::from_slice(&signature)
                .map_err(|_| E::Integrity("trust-public-signature-size"))?;
            public
                .verify_strict(&message, &signature)
                .map_err(|_| E::Integrity("trust-public-signature"))?;
        }
    }
    Ok(shape)
}
/// Once a hybrid checkpoint is trusted, a classical anchor can no longer be
/// accepted after it: that would be a downgrade to pre-rule assurance.
fn refuse_downgrade(checkpoint: AnchorSignature, current: AnchorSignature) -> Result<(), E> {
    if checkpoint == AnchorSignature::Hybrid && current == AnchorSignature::Classical {
        return Err(E::Integrity("trust-public-anchor-classical-after-hybrid"));
    }
    Ok(())
}
/// Pure public verification. A separate checkpoint authenticates an exact prefix
/// and rejects authentic rollback/divergence. Omission explicitly reports false;
/// null/incomplete checkpoints refuse. No external service or time is inferred.
pub fn verify(raw: &[u8]) -> Result<Vec<u8>, E> {
    verify_input(decode(raw)?)
}

/// Verify a signed export against a mandatory, separately acquired checkpoint.
/// Absence refuses with a stable integrity reason. Malformed input and
/// checkpoint mismatches propagate their existing typed errors. This read-only
/// operation trusts the caller's pins and never consults Root, network or time.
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

/// Verify an exact event in a separately acquired hybrid checkpoint prefix.
/// A later export cannot provide the missing proof of inclusion. Bind the
/// supplied public pins to the verification input, verify both signatures and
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
    let current = verify_anchor(&input.export, &input.anchor, &key)?;
    let retained = verify_prefix(&input.export, input.anchor.sequence, &checkpoint)?;
    if current != AnchorSignature::Hybrid || retained != AnchorSignature::Hybrid {
        return Err(E::Integrity("trust-public-checkpoint-hybrid-required"));
    }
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

/// Reconstruct and verify the exact complete prefix represented by an older
/// checkpoint. A longer export cannot replace the retained prefix.
fn verify_prefix(export: &ProofExport, latest_sequence: i64, old: &Checkpoint) -> Result<AnchorSignature, E> {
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

/// In-process retention of the latest verified checkpoint. The owner must acquire
/// its trusted keys independently and protect this value. This type does no
/// storage, scheduling, key discovery, or independent custody verification.
#[derive(Default)]
pub struct PublicCheckpointRetention {
    latest: Option<Checkpoint>,
}

impl PublicCheckpointRetention {
    /// Report the retained sequence. An empty value has never accepted a checkpoint.
    pub fn sequence(&self) -> Option<i64> {
        self.latest.as_ref().map(|value| value.anchor.sequence)
    }

    /// Retain a verified export only if it preserves the retained prefix.
    /// The separately supplied key must exactly match the proof's public record.
    /// All failures leave the checkpoint untouched. A same sequence necessarily
    /// preserves the exact retained prefix and leaves the first checkpoint in place,
    /// with one exception: a hybrid anchor replaces a retained classical checkpoint
    /// of the same sequence and reports `Advanced`. After a hybrid checkpoint is
    /// retained, a classical anchor refuses `trust-public-anchor-classical-after-hybrid`.
    pub fn retain(&mut self, raw: &[u8], trusted_key: &[u8]) -> Result<CheckpointUpdate, E> {
        let input: VerifyInput = decode(raw)?;
        let key: PublicKey = decode(trusted_key)?;
        if encoded(&key)? != encoded(&input.trusted_key)? {
            return Err(E::Integrity("trust-public-retention-key-mismatch"));
        }
        let current = verify_anchor(&input.export, &input.anchor, &key)?;
        if let Some(supplied) = &input.trusted_checkpoint {
            refuse_downgrade(verify_prefix(&input.export, input.anchor.sequence, supplied)?, current)?;
        }
        if let Some(retained) = &self.latest {
            let retained_signature = verify_prefix(&input.export, input.anchor.sequence, retained)?;
            refuse_downgrade(retained_signature, current)?;
            // A hybrid anchor over the same sequence replaces a classical
            // checkpoint: that is the bridge, and it must take effect at once
            // so a later classical anchor is refused as a downgrade.
            let bridges = retained_signature == AnchorSignature::Classical && current == AnchorSignature::Hybrid;
            if retained.anchor.sequence == input.anchor.sequence && !bridges {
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

/// Verify the current anchor and any checkpoint against the same export bytes.
/// A supplied checkpoint always participates in the verdict. The verdict names
/// the signature algorithm and states `post_quantum`: `false` marks an anchor
/// signed with Ed25519 alone before the hybrid rule, authentic as history but
/// not hybrid assurance. A classical anchor after a hybrid checkpoint refuses.
fn verify_input(input: VerifyInput) -> Result<Vec<u8>, E> {
    let current = verify_anchor(&input.export, &input.anchor, &input.trusted_key)?;
    let checkpoint_verified = if let Some(c) = &input.trusted_checkpoint {
        refuse_downgrade(verify_prefix(&input.export, input.anchor.sequence, c)?, current)?;
        true
    } else {
        false
    };
    encoded(
        &serde_json::json!({"schema_version":1,"verified":true,"signature_verified":true,"signature_algorithm":current.label(),"post_quantum":current==AnchorSignature::Hybrid,"checkpoint_verified":checkpoint_verified,"sequence":input.anchor.sequence.to_string(),"hash":input.anchor.hash,"key_id":input.anchor.key_id,"simulation":true,"third_party_time_verified":false,"physical_immutability_verified":false}),
    )
}

#[cfg(test)]
mod hybrid_bridge_tests {
    //! Pre-rule Ed25519 history next to hybrid anchors: what stays checkable,
    //! what bridges the chain, and what is refused.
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
    fn hybrid_key() -> (hybrid::SigningKey, PublicKey) {
        let private = hybrid::SigningKey::from_seeds(&[7; 32], &[107; 32]);
        let public = record(&private.verifying_key().to_bytes());
        (private, public)
    }
    /// An anchor exactly as the engine produced them before the hybrid rule:
    /// schema 1, the v1 domain, an Ed25519 signature over the same preimage.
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
        anchor.signature = URL_SAFE_NO_PAD.encode(private.sign(&preimage(&anchor).unwrap()).to_bytes());
        (anchor, key)
    }
    fn export() -> ProofExport {
        proof::export(&proof::tests::fixture()).unwrap()
    }
    fn verdict(export: &ProofExport, anchor: &PublicAnchor, key: &PublicKey, checkpoint: Option<Checkpoint>) -> Result<serde_json::Value, E> {
        let raw = verify_input(VerifyInput {
            export: export.clone(),
            anchor: anchor.clone(),
            trusted_key: key.clone(),
            trusted_checkpoint: checkpoint,
        })?;
        Ok(serde_json::from_slice(&raw).unwrap())
    }

    /// Exercise a real signed prefix with a later authentic event. Only the
    /// checkpointed prefix may satisfy the expected event contract.
    #[test]
    fn bf25_checkpoint_event_requires_exact_independent_hybrid_prefix() {
        let export = export();
        assert!(export.evidence.len() > 1);
        let mut prefix = export.clone();
        prefix.evidence.truncate(1);
        prefix.originals.retain(|key, _| prefix.evidence.iter().any(|e| &e.original_digest == key));
        let (private, key) = hybrid_key();
        let checkpoint = sign(&prefix, &key, 1, &private, at(10)).unwrap();
        let anchor = sign(&export, &key, 1, &private, at(11)).unwrap();
        let part = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        let key_raw = encoded(&key).unwrap();
        let pin = format!(r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&checkpoint).unwrap()), part(key_raw.clone())).into_bytes();
        let input = format!(r#"{{"export":{},"anchor":{},"trusted_key":{},"trusted_checkpoint":{}}}"#,
            part(encoded(&export).unwrap()), part(encoded(&anchor).unwrap()),
            part(key_raw.clone()), part(pin.clone())).into_bytes();
        let first = &export.evidence[0];
        let last = export.evidence.last().unwrap();
        let wanted = ExpectedCheckpointEvent {
            kind: &first.kind, object_id: &first.object_id,
            content_digest: &first.content_digest, original_digest: &first.original_digest,
        };
        verify_checkpoint_event(&input, &pin, &key_raw, &wanted).unwrap();
        let later = ExpectedCheckpointEvent {
            kind: &last.kind, object_id: &last.object_id,
            content_digest: &last.content_digest, original_digest: &last.original_digest,
        };
        assert!(matches!(verify_checkpoint_event(&input, &pin, &key_raw, &later),
            Err(E::Integrity("trust-public-checkpoint-event-mismatch"))));
        let changed = ExpectedCheckpointEvent {
            content_digest: "substituted", ..wanted
        };
        assert!(matches!(verify_checkpoint_event(&input, &pin, &key_raw, &changed),
            Err(E::Integrity("trust-public-checkpoint-event-mismatch"))));
        let later_pin = format!(r#"{{"anchor":{},"trusted_key":{}}}"#,
            part(encoded(&anchor).unwrap()), part(key_raw.clone())).into_bytes();
        assert!(matches!(verify_checkpoint_event(&input, &later_pin, &key_raw, &wanted),
            Err(E::Integrity("trust-public-checkpoint-pin-mismatch"))));
        verify_checkpoint_event(&input, &pin, &key_raw, &wanted).unwrap();
    }

    #[test]
    fn new_anchors_are_hybrid_and_say_so() {
        let export = export();
        let (private, key) = hybrid_key();
        assert!(key.is_hybrid());
        let anchor = sign(&export, &key, 1, &private, at(10)).unwrap();
        assert_eq!((anchor.schema_version, anchor.domain.as_str()), (2, DOMAIN));
        assert_eq!(URL_SAFE_NO_PAD.decode(&anchor.signature).unwrap().len(), hybrid::SIGNATURE_BYTES);
        let v = verdict(&export, &anchor, &key, None).unwrap();
        assert_eq!((v["verified"].clone(), v["signature_algorithm"].clone(), v["post_quantum"].clone()), (true.into(), hybrid::ALGORITHM.into(), true.into()));
    }

    #[test]
    fn pre_rule_history_stays_checkable_and_is_labelled_classical() {
        let export = export();
        let (anchor, key) = classical_anchor(&export, at(10));
        assert!(!key.is_hybrid());
        key.validate().unwrap();
        let v = verdict(&export, &anchor, &key, None).unwrap();
        assert_eq!((v["verified"].clone(), v["signature_algorithm"].clone(), v["post_quantum"].clone()), (true.into(), "ed25519".into(), false.into()));
        // History is still protected against tampering.
        let mut altered = anchor.clone();
        altered.sequence += 1;
        assert!(verdict(&export, &altered, &key, None).is_err());
    }

    #[test]
    fn a_classical_key_never_signs_again() {
        let export = export();
        let (_, classical) = classical_anchor(&export, at(10));
        let (private, _) = hybrid_key();
        assert!(matches!(sign(&export, &classical, 1, &private, at(10)), Err(E::Authorization)));
    }

    #[test]
    fn schema_and_key_shape_cannot_be_mixed() {
        let export = export();
        let (private, hybrid_record) = hybrid_key();
        let hybrid_anchor = sign(&export, &hybrid_record, 1, &private, at(10)).unwrap();
        let (classical, classical_record) = classical_anchor(&export, at(10));
        // A classical signature presented under the current schema and domain.
        let mut relabelled = classical.clone();
        relabelled.schema_version = 2;
        relabelled.domain = DOMAIN.into();
        // A hybrid anchor presented as pre-rule history.
        let mut downgraded = hybrid_anchor.clone();
        downgraded.schema_version = 1;
        downgraded.domain = DOMAIN_CLASSICAL.into();
        for (anchor, key) in [(&relabelled, &classical_record), (&downgraded, &hybrid_record), (&classical, &hybrid_record), (&hybrid_anchor, &classical_record)] {
            assert!(verdict(&export, anchor, key, None).is_err());
        }
    }

    #[test]
    fn a_hybrid_anchor_bridges_a_classical_checkpoint_and_closes_the_way_back() {
        let export = export();
        let (old_anchor, old_key) = classical_anchor(&export, at(10));
        let (private, key) = hybrid_key();
        let bridge = sign(&export, &key, 1, &private, at(20)).unwrap();
        let classical_checkpoint = || Checkpoint { anchor: old_anchor.clone(), trusted_key: old_key.clone() };
        let hybrid_checkpoint = || Checkpoint { anchor: bridge.clone(), trusted_key: key.clone() };

        // Bridge: the hybrid anchor is verified against the classical checkpoint.
        let v = verdict(&export, &bridge, &key, Some(classical_checkpoint())).unwrap();
        assert_eq!((v["checkpoint_verified"].clone(), v["post_quantum"].clone()), (true.into(), true.into()));
        // Way back closed: a classical anchor after a hybrid checkpoint refuses.
        let error = verdict(&export, &old_anchor, &old_key, Some(hybrid_checkpoint())).unwrap_err();
        assert!(matches!(error, E::Integrity("trust-public-anchor-classical-after-hybrid")));

        // Same rule through retention.
        // Exact export bytes: passing them through a JSON value would reorder
        // nested raw contexts and change what was signed.
        let input = |anchor: &PublicAnchor, key: &PublicKey| {
            let part = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
            format!(
                "{{\"export\":{},\"anchor\":{},\"trusted_key\":{}}}",
                part(encoded(&export).unwrap()), part(encoded(anchor).unwrap()), part(encoded(key).unwrap())
            )
            .into_bytes()
        };
        let mut retention = PublicCheckpointRetention::default();
        assert_eq!(retention.retain(&input(&old_anchor, &old_key), &encoded(&old_key).unwrap()).unwrap(), CheckpointUpdate::Advanced);
        // Same sequence, yet the hybrid anchor replaces the classical checkpoint.
        assert_eq!(retention.retain(&input(&bridge, &key), &encoded(&key).unwrap()).unwrap(), CheckpointUpdate::Advanced);
        assert_eq!(retention.retain(&input(&bridge, &key), &encoded(&key).unwrap()).unwrap(), CheckpointUpdate::Unchanged);
        let error = retention.retain(&input(&old_anchor, &old_key), &encoded(&old_key).unwrap()).unwrap_err();
        assert!(matches!(error, E::Integrity("trust-public-anchor-classical-after-hybrid")));
    }
}
