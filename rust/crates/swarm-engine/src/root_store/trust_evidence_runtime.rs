//! Process-owned mandatory hybrid (`Ed25519 + ML-DSA-65`, FIPS 204) signing
//! material, bound to retained datastore descriptors. No private key
//! file/import, single-algorithm signer, provider call or fallback to the HMAC
//! key.
use super::{finished, RootBinding, RootStore, RootStoreError as R};
use crate::trust::{
    self,
    public_evidence::{self, PublicKey, Registry, SigningPolicy},
    state::State,
    TrustError as E,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
};
use swarm_hybrid_signature::SigningKey;
use time::OffsetDateTime;
use zeroize::Zeroizing;

struct RuntimeKey {
    binding: RootBinding,
    key: SigningKey,
    scope: super::RootInstanceIdentity,
}
static KEYS: OnceLock<Mutex<BTreeMap<String, RuntimeKey>>> = OnceLock::new();
fn failure(e: E) -> R {
    R::Trust(Box::new(e))
}
/// Lock process-owned capabilities; poisoned state refuses without a fallback.
fn keys() -> Result<std::sync::MutexGuard<'static, BTreeMap<String, RuntimeKey>>, R> {
    KEYS.get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map_err(|_| R::Refused("trust-signing-memory-unavailable"))
}
/// Decode the persisted signing block and enforce its duration representation.
/// Missing/invalid configuration refuses; this never synthesizes enabled rights.
fn policy(st: &State) -> Result<SigningPolicy, R> {
    let controls = st.controls().map_err(failure)?;
    let raw = controls
        .get("evidence_signing")
        .ok_or(R::Refused("trust-signing-policy-missing"))?;
    let policy: SigningPolicy =
        swarm_wire_json::decode(raw.raw().as_bytes()).map_err(|e| failure(e.into()))?;
    policy.validate().map_err(failure)?;
    Ok(policy)
}
/// Observe key availability only after matching owned Root and DB descriptors.
/// Public lifecycle and private process availability are intentionally distinct.
pub(super) fn view(store: &RootStore, st: &State) -> Result<serde_json::Value, R> {
    prune(store, st)?;
    let keys = keys()?;
    let mut available = BTreeMap::new();
    if let Some(registry) = &st.public_evidence_registry {
        for id in registry.keys.keys() {
            available.insert(
                id.clone(),
                match keys.get(id) {
                    Some(k) => k.binding.matches(store)?,
                    None => false,
                },
            );
        }
    }
    Ok(
        json!({"private_available":available,"private_storage":"process-memory-only","restart_requires_new_key":true,"same_uid_isolation_qualified":false}),
    )
}
/// Drop capabilities made stale by another process, configuration change or
/// expiry. This changes process memory only; preserve explicit close failures.
fn prune(store: &RootStore, st: &State) -> Result<(), R> {
    let scope = store.instance()?;
    let now = OffsetDateTime::now_utc();
    let mut keys = keys()?;
    let mut remove = Vec::new();
    for (id, runtime) in keys.iter() {
        if runtime.scope != scope {
            continue;
        }
        let retain = if let Some(record) = st
            .public_evidence_registry
            .as_ref()
            .and_then(|r| r.keys.get(id))
        {
            let expires = swarm_wire_json::go_rfc3339::parse(&record.expires_at)
                .map_err(|_| failure(E::Integrity("trust-key-expiration")))?;
            matches!(record.status.as_str(), "active" | "prepared")
                && record.is_hybrid()
                && record.configuration_revision == st.revision
                && now < expires
        } else {
            false
        };
        if !retain {
            remove.push(id.clone());
        }
    }
    for id in remove {
        if let Some(runtime) = keys.remove(&id) {
            drop(runtime.key);
            runtime
                .binding
                .close()
                .map_err(|primary| R::TrustPublished {
                    primary: Box::new(primary),
                    publication: "signing-material-removed",
                })?;
        }
    }
    Ok(())
}
/// Remove one owned private capability and explicitly close its retained handles.
/// Foreign-instance material is left untouched. Local removal occurs even if
/// close fails; callers must retain that observable loss.
fn remove(store: &RootStore, id: &str) -> Result<(), R> {
    let mut keys = keys()?;
    if let Some(k) = keys.get(id) {
        if !k.binding.matches(store)? {
            return Ok(());
        }
    }
    if let Some(k) = keys.remove(id) {
        drop(k.key);
        k.binding.close().map_err(|primary| R::TrustPublished {
            primary: Box::new(primary),
            publication: "signing-material-removed",
        })?;
    }
    Ok(())
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Change {
    schema_version: u8,
    event_id: String,
    expected_registry_revision: u64,
    reason: String,
    #[serde(default)]
    key_id: String,
}

/// Execute an attributed key decision under the caller's exclusive reservation.
/// Current I3/admin authority is required even locally; replay returns current
/// public lifecycle, not a claim that lost private material was reconstructed.
pub(super) fn change(
    store: &RootStore,
    st: &mut State,
    op: &str,
    raw: &[u8],
    token: crate::trust::authentication::Source<'_>,
    now: OffsetDateTime,
) -> Result<Vec<u8>, R> {
    let c: Change = public_evidence::decode(raw).map_err(failure)?;
    if c.schema_version != 1
        || !swarm_identity_contract::name(c.event_id.as_bytes())
        || c.reason.trim().len() < 8
        || c.reason.len() > 2000
    {
        return Err(failure(E::Invalid("trust-key-command")));
    }
    let actor = trust::operations::authenticated(st, token).map_err(failure)?;
    if actor.integrity != 3 || !actor.roles.iter().any(|r| r == "admin") {
        return Err(failure(E::Authorization));
    }
    let fingerprint = trust::digest(&json!({"domain":"trust-public-key-change-v1","operation":op,"command":c,"actor":actor.subject})).map_err(failure)?;
    prune(store, st)?;
    if let Some(prior) = st.event_digests.get(&c.event_id) {
        if prior != &fingerprint {
            return Err(failure(E::Conflict("event_conflict")));
        }
        return trust::encoded(&json!({"schema_version":1,"replayed":true,"registry":st.public_evidence_registry,"runtime":view(store,st)?})).map_err(failure);
    }
    let mut registry = st
        .public_evidence_registry
        .clone()
        .unwrap_or_else(Registry::empty);
    if registry.revision != c.expected_registry_revision {
        return Err(failure(E::Conflict("revision_conflict")));
    }
    let next = registry.next().map_err(failure)?;
    let at = public_evidence::stamp(now).map_err(failure)?;
    let signing = policy(st)?;
    if op != "evidence-key-revoke" {
        st.require_supported().map_err(failure)?;
        if !signing.enabled {
            return Err(failure(E::Authorization));
        }
    }
    let id = match op {
        "evidence-key-prepare" => {
            prepare(store, st, &mut registry, &c, &actor.subject, now, &signing)?
        }
        "evidence-key-activate" => activate(store, st, &mut registry, &c, &actor.subject, now)?,
        "evidence-key-revoke" => {
            let key = registry
                .keys
                .get_mut(&c.key_id)
                .ok_or_else(|| failure(E::Invalid("trust-key-absent")))?;
            if key.status == "revoked" {
                return Err(failure(E::Conflict("trust-key-already-revoked")));
            }
            remove(store, &c.key_id)?;
            key.status = "revoked".into();
            key.revoked_at = Some(at);
            c.key_id.clone()
        }
        _ => return Err(failure(E::Unsupported("trust-key-operation"))),
    };
    let completed = (|| {
        registry.revision = next;
        registry.validate().map_err(failure)?;
        let status = registry
            .keys
            .get(&id)
            .ok_or_else(|| failure(E::Integrity("trust-key-record-missing")))?
            .status
            .clone();
        let content = trust::digest(&registry).map_err(failure)?;
        st.public_evidence_registry = Some(registry);
        let mut cmd: trust::command::Command =
            swarm_wire_json::decode(b"{}").map_err(|e| failure(e.into()))?;
        cmd.event_id = c.event_id.clone();
        trust::operations::append(
            st, op, &cmd, &actor, &id, &content, &status, &c.reason, raw, now, None,
        )
        .map_err(failure)?;
        let bytes = trust::encoded(&json!({"schema_version":1,"replayed":false,"key_id":id,"registry":st.public_evidence_registry,"runtime":view(store,st)?})).map_err(failure)?;
        st.event_digests.insert(c.event_id.clone(), fingerprint);
        st.event_replies.insert(
            c.event_id,
            trust::json::CompactJson::new(
                std::str::from_utf8(&bytes)
                    .map_err(|_| failure(E::Integrity("trust-key-reply-utf8")))?,
            )
            .map_err(|e| failure(e.into()))?,
        );
        Ok(bytes)
    })();
    match completed {
        Ok(bytes) => Ok(bytes),
        Err(primary) if op == "evidence-key-prepare" => finished(Err(primary), remove(store, &id)),
        Err(primary) => Err(R::TrustPublished {
            primary: Box::new(primary),
            publication: "signing-capability-changed",
        }),
    }
}
/// Generate once into zeroizing memory after enforcing process nondumpability.
/// Retained handles prevent inode reuse; lost memory is never regenerated by ID.
fn prepare(
    store: &RootStore,
    st: &State,
    registry: &mut Registry,
    c: &Change,
    actor: &str,
    now: OffsetDateTime,
    p: &SigningPolicy,
) -> Result<String, R> {
    if !c.key_id.is_empty() || registry.keys.values().any(|k| k.status == "prepared") {
        return Err(failure(E::Conflict("trust-key-candidate-exists")));
    }
    nix::sys::prctl::set_dumpable(false).map_err(|e| {
        R::Launch(Box::new(crate::AgentLaunchError::caused(
            "trust-signing-nondumpable",
            e,
        )))
    })?;
    if nix::sys::prctl::get_dumpable().map_err(|e| {
        R::Launch(Box::new(crate::AgentLaunchError::caused(
            "trust-signing-nondumpable-read",
            e,
        )))
    })? {
        return Err(R::Refused("trust-signing-dumpable"));
    }
    // Two independent 32-byte system entropy seeds, one per half of the
    // mandatory hybrid Ed25519 + ML-DSA-65 key; zeroized on drop and never
    // persisted.
    let mut seeds = Zeroizing::new([[0u8; 32]; 2]);
    for seed in seeds.iter_mut() {
        getrandom::getrandom(seed).map_err(|e| {
            R::Launch(Box::new(crate::AgentLaunchError::caused(
                "trust-signing-entropy",
                e,
            )))
        })?;
    }
    let key = SigningKey::from_seeds(&seeds[0], &seeds[1]);
    let public = key.verifying_key().to_bytes();
    let id = trust::hash(&public);
    if registry.keys.contains_key(&id) {
        return Err(failure(E::Conflict("trust-key-collision")));
    }
    let expires = now
        .checked_add(time::Duration::seconds(p.key_ttl_seconds))
        .ok_or_else(|| failure(E::Invalid("trust-key-expiration")))?;
    let record = PublicKey {
        key_id: id.clone(),
        public_key: URL_SAFE_NO_PAD.encode(&public),
        status: "prepared".into(),
        prepared_by: actor.into(),
        prepared_at: public_evidence::stamp(now).map_err(failure)?,
        expires_at: public_evidence::stamp(expires).map_err(failure)?,
        configuration_revision: st.revision,
        activated_by: None,
        activated_at: None,
        activated_registry_revision: None,
        retired_at: None,
        revoked_at: None,
    };
    record.validate().map_err(failure)?;
    let mut keys = keys()?;
    let scope = store.instance()?;
    let binding = store.bind_root()?;
    if keys.contains_key(&id) {
        return finished(
            Err(failure(E::Conflict("trust-key-collision"))),
            binding.close(),
        );
    }
    keys.insert(
        id.clone(),
        RuntimeKey {
            binding,
            key,
            scope,
        },
    );
    registry.keys.insert(id.clone(), record);
    Ok(id)
}

/// Activate an exact fresh mandatory hybrid candidate by a distinct current
/// administrator. Rotate the prior active key to a historical record and drop
/// its private capability.
fn activate(
    store: &RootStore,
    st: &State,
    registry: &mut Registry,
    c: &Change,
    actor: &str,
    now: OffsetDateTime,
) -> Result<String, R> {
    let candidate = registry
        .keys
        .get(&c.key_id)
        .ok_or_else(|| failure(E::Invalid("trust-key-absent")))?;
    if candidate.status != "prepared"
        || !candidate.is_hybrid()
        || candidate.configuration_revision != st.revision
        || candidate.prepared_by == actor
    {
        return Err(failure(E::Authorization));
    }
    if st.role_separation.as_ref().is_some_and(|p| {
        p.enabled && p.principals.get(actor) == p.principals.get(&candidate.prepared_by)
    }) {
        return Err(failure(E::Authorization));
    }
    if !st.identities.iter().any(|i| {
        i.subject == candidate.prepared_by
            && !i.disabled
            && i.integrity == 3
            && i.roles.iter().any(|r| r == "admin")
    }) {
        return Err(failure(E::Authorization));
    }
    let expires = swarm_wire_json::go_rfc3339::parse(&candidate.expires_at)
        .map_err(|_| failure(E::Integrity("trust-key-expiration")))?;
    let prepared = swarm_wire_json::go_rfc3339::parse(&candidate.prepared_at)
        .map_err(|_| failure(E::Integrity("trust-key-prepared-at")))?;
    if now < prepared {
        return Err(R::Refused("trust-signing-clock-regressed"));
    }
    if now >= expires {
        return Err(R::Refused("trust-signing-key-expired"));
    }
    {
        let keys = keys()?;
        let key = keys
            .get(&c.key_id)
            .ok_or(R::Refused("trust-signing-private-unavailable"))?;
        if !key.binding.matches(store)? {
            return Err(R::Refused("trust-signing-root-mismatch"));
        }
    }
    let at = public_evidence::stamp(now).map_err(failure)?;
    let next = registry.next().map_err(failure)?;
    let old: Vec<_> = registry
        .keys
        .iter()
        .filter(|(_, k)| k.status == "active")
        .map(|(id, _)| id.clone())
        .collect();
    for id in old {
        remove(store, &id)?;
        let key = registry
            .keys
            .get_mut(&id)
            .ok_or(R::Refused("trust-key-registry-changed"))?;
        key.status = "retired".into();
        key.retired_at = Some(at.clone());
    }
    let key = registry
        .keys
        .get_mut(&c.key_id)
        .ok_or(R::Refused("trust-key-registry-changed"))?;
    key.status = "active".into();
    key.activated_by = Some(actor.into());
    key.activated_at = Some(at);
    key.activated_registry_revision = Some(next);
    Ok(c.key_id.clone())
}
/// Sign the current full export only under fresh I3/admin, enabled policy, exact
/// configuration and process-owned mandatory hybrid private material. Never
/// persist the seeds.
pub(super) fn anchor(
    store: &RootStore,
    st: &State,
    raw: &[u8],
    token: crate::trust::authentication::Source<'_>,
    now: OffsetDateTime,
) -> Result<Vec<u8>, R> {
    let body: serde_json::Value = swarm_wire_json::decode(raw).map_err(|e| failure(e.into()))?;
    if !body.as_object().is_some_and(|o| o.is_empty()) {
        return Err(failure(E::Invalid("trust-public-anchor-body")));
    }
    st.require_supported().map_err(failure)?;
    let actor = trust::operations::authenticated(st, token).map_err(failure)?;
    if actor.integrity != 3 || !actor.roles.iter().any(|r| r == "admin") || !policy(st)?.enabled {
        return Err(failure(E::Authorization));
    }
    prune(store, st)?;
    let registry = st
        .public_evidence_registry
        .as_ref()
        .ok_or(R::Refused("trust-signing-key-absent"))?;
    let key = registry
        .keys
        .values()
        .find(|k| k.status == "active" && k.configuration_revision == st.revision)
        .ok_or(R::Refused("trust-signing-key-inactive"))?;
    if !key.is_hybrid() {
        return Err(failure(E::Authorization));
    }
    let keys = keys()?;
    let runtime = keys
        .get(&key.key_id)
        .ok_or(R::Refused("trust-signing-private-unavailable"))?;
    if !runtime.binding.matches(store)? {
        return Err(R::Refused("trust-signing-root-mismatch"));
    }
    let export = trust::proof::export(st).map_err(failure)?;
    let anchor = public_evidence::sign(&export, key, registry.revision, &runtime.key, now)
        .map_err(failure)?;
    let export_bytes = trust::encoded(&export).map_err(failure)?;
    let anchor_bytes = trust::encoded(&anchor).map_err(failure)?;
    trust::encoded(&json!({"schema_version":1,"kind":"trust-public-anchor-bundle-v1","anchor":anchor,"export_base64":URL_SAFE_NO_PAD.encode(export_bytes),"anchor_base64":URL_SAFE_NO_PAD.encode(anchor_bytes),"simulation":true})).map_err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SystemEnvironment;

    fn historical_record(public_bytes: &[u8], status: &str, now: OffsetDateTime) -> PublicKey {
        let prepared_at = public_evidence::stamp(now - time::Duration::seconds(60)).unwrap();
        let activated_at = (status == "active")
            .then(|| public_evidence::stamp(now - time::Duration::seconds(30)).unwrap());
        PublicKey {
            key_id: trust::hash(public_bytes),
            public_key: URL_SAFE_NO_PAD.encode(public_bytes),
            status: status.into(),
            prepared_by: "admin".into(),
            prepared_at,
            expires_at: public_evidence::stamp(now + time::Duration::seconds(3600)).unwrap(),
            configuration_revision: 1,
            activated_by: (status == "active").then(|| "second-admin".into()),
            activated_at,
            activated_registry_revision: (status == "active").then_some(1),
            retired_at: None,
            revoked_at: None,
        }
    }

    fn setup_state(root: &std::path::Path) -> (RootStore, State) {
        let store = RootStore::initialize(root, &mut SystemEnvironment).unwrap();
        let cfg = json!({
            "schema_version": 1,
            "event_id": "rt-hybrid-config",
            "expected_revision": 0,
            "reason": "Mandatory hybrid runtime historical preservation test",
            "policy": {
                "mandate_ttl_seconds": 3600,
                "unknown_reconcile_seconds": 0,
                "evidence_retention_days": 365,
                "require_separation": true
            },
            "identities": [
                {"subject": "requester", "token": "fixture-requester-token", "integrity": 1, "roles": ["requester"]},
                {"subject": "approver", "token": "fixture-approver-token", "integrity": 2, "roles": ["approver"]},
                {"subject": "executor", "token": "fixture-executor-token", "integrity": 2, "roles": ["effect"]},
                {"subject": "admin", "token": "fixture-admin-token", "integrity": 3, "roles": ["admin"]},
                {"subject": "second-admin", "token": "fixture-second-admin-token", "integrity": 3, "roles": ["admin"]}
            ],
            "evidence_signing": {"enabled": true, "key_ttl_seconds": 3600}
        });
        store
            .trust("config-apply", &serde_json::to_vec(&cfg).unwrap(), "")
            .unwrap();
        let st_raw = std::fs::read(root.join(".swarm/trust-actions.json")).unwrap();
        let st = State::decode(&st_raw).unwrap();
        (store, st)
    }

    /// Historical `ML-DSA-65`-only (1952 B, from the superseded morning 28 Dec
    /// build) and classical `Ed25519`-only (32 B) records remain preserved in
    /// the persisted registry with their exact `key_id` digests, cannot be
    /// activated or used to sign anchors, can be revoked cleanly, and can be
    /// rotated out by preparing and activating a mandatory hybrid
    /// `Ed25519 + ML-DSA-65` key (1984 B).
    #[test]
    fn pq_hybrid_runtime_preserves_historical_records_refuses_rights_and_rotates_to_hybrid() {
        let root = crate::fixture_root("trust-pq-hybrid-runtime-");
        let (store, mut st) = setup_state(&root);
        let now = OffsetDateTime::now_utc();

        // 1. Historical ML-DSA-65-only (1952 B) prepared candidate: activate
        //    refuses Authorization without mutating state; revoke succeeds and
        //    preserves record + key_id.
        let legacy_mldsa_pub = vec![0x5a; swarm_hybrid_signature::ML_DSA_PUBLIC_BYTES];
        let legacy_mldsa = historical_record(&legacy_mldsa_pub, "prepared", now);
        let legacy_mldsa_id = legacy_mldsa.key_id.clone();
        let mut keys_map = BTreeMap::new();
        keys_map.insert(legacy_mldsa_id.clone(), legacy_mldsa);
        st.public_evidence_registry = Some(Registry {
            schema_version: 1,
            revision: 1,
            keys: keys_map,
        });
        let before_registry = trust::encoded(&st.public_evidence_registry).unwrap();
        let act_cmd = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "try-activate-mldsa-only",
            "expected_registry_revision": 1,
            "reason": "Must refuse activating historical ML-DSA-65-only candidate",
            "key_id": legacy_mldsa_id
        }))
        .unwrap();
        let err = change(
            &store,
            &mut st,
            "evidence-key-activate",
            &act_cmd,
            crate::trust::authentication::Source::Local("fixture-second-admin-token"),
            now,
        )
        .unwrap_err();
        assert!(matches!(err, R::Trust(ref t) if matches!(**t, E::Authorization)));
        assert_eq!(
            trust::encoded(&st.public_evidence_registry).unwrap(),
            before_registry
        );

        let rev_cmd = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "revoke-legacy-mldsa-only",
            "expected_registry_revision": 1,
            "reason": "Revoke historical ML-DSA-65-only candidate without deleting record",
            "key_id": legacy_mldsa_id
        }))
        .unwrap();
        change(
            &store,
            &mut st,
            "evidence-key-revoke",
            &rev_cmd,
            crate::trust::authentication::Source::Local("fixture-admin-token"),
            now,
        )
        .unwrap();
        let reg = st.public_evidence_registry.as_ref().unwrap();
        assert_eq!(reg.keys[&legacy_mldsa_id].status, "revoked");
        assert_eq!(reg.keys[&legacy_mldsa_id].key_id, legacy_mldsa_id);

        // 2. Historical classical active record (32 B): anchor refuses
        //    Authorization; prepare + activate of a mandatory hybrid key
        //    rotates it to retired while preserving BOTH historical records and
        //    their key_id digests.
        let legacy_classical_pub = [0x3c; swarm_hybrid_signature::ED25519_PUBLIC_BYTES];
        let legacy_classical = historical_record(&legacy_classical_pub, "active", now);
        let legacy_classical_id = legacy_classical.key_id.clone();
        st.public_evidence_registry
            .as_mut()
            .unwrap()
            .keys
            .insert(legacy_classical_id.clone(), legacy_classical);

        let anchor_err = anchor(
            &store,
            &st,
            b"{}",
            crate::trust::authentication::Source::Local("fixture-admin-token"),
            now,
        )
        .unwrap_err();
        assert!(matches!(anchor_err, R::Trust(ref t) if matches!(**t, E::Authorization)));

        let prep_cmd = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "prepare-mandatory-hybrid",
            "expected_registry_revision": 2,
            "reason": "Prepare mandatory hybrid Ed25519+ML-DSA-65 key",
            "key_id": ""
        }))
        .unwrap();
        let prep_out: serde_json::Value = serde_json::from_slice(
            &change(
                &store,
                &mut st,
                "evidence-key-prepare",
                &prep_cmd,
                crate::trust::authentication::Source::Local("fixture-admin-token"),
                now,
            )
            .unwrap(),
        )
        .unwrap();
        let hybrid_id = prep_out["key_id"].as_str().unwrap().to_string();

        let act_hybrid = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "activate-mandatory-hybrid",
            "expected_registry_revision": 3,
            "reason": "Activate mandatory hybrid Ed25519+ML-DSA-65 key",
            "key_id": hybrid_id
        }))
        .unwrap();
        change(
            &store,
            &mut st,
            "evidence-key-activate",
            &act_hybrid,
            crate::trust::authentication::Source::Local("fixture-second-admin-token"),
            now,
        )
        .unwrap();

        let reg = st.public_evidence_registry.as_ref().unwrap();
        assert_eq!(reg.keys.len(), 3);
        assert_eq!(reg.keys[&legacy_mldsa_id].status, "revoked");
        assert_eq!(reg.keys[&legacy_classical_id].status, "retired");
        assert_eq!(reg.keys[&hybrid_id].status, "active");
        assert!(reg.keys[&hybrid_id].is_hybrid());

        let bundle: serde_json::Value = serde_json::from_slice(
            &anchor(
                &store,
                &st,
                b"{}",
                crate::trust::authentication::Source::Local("fixture-admin-token"),
                now,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(bundle["anchor"]["schema_version"], 2);
        assert_eq!(bundle["anchor"]["domain"], "swarm-rust-public-evidence-v2");
        assert_eq!(bundle["anchor"]["key_id"], hybrid_id);
        let sig_raw = URL_SAFE_NO_PAD
            .decode(bundle["anchor"]["signature"].as_str().unwrap())
            .unwrap();
        assert_eq!(sig_raw.len(), public_evidence::SIGNATURE_BYTES);

        remove(&store, &hybrid_id).unwrap();
        store.close().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
