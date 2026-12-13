//! Candidate-only validation for the Slice subset of BF25 attributions.
//! No persistence, policy cutover, automatic conversion or authority grant.
use crate::{root_store::preparation_read::cause, RootStoreError as E};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::HashMap;
use swarm_confidentiality::{Classification, Policy};
use swarm_protection_contract::{DigestDomain, DigestReference};
use time::OffsetDateTime;

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Wire<'a> {
    attribution_version: u32,
    #[serde(borrow)]
    canonical_reference: &'a RawValue,
    project_path: Vec<u8>,
    policy_revision: u64,
    level: String,
    compartments: Vec<String>,
    actor: String,
    at: String,
    reason: String,
}

/// Validate one bounded protected record against its enclosing policy.
/// Reject invalid provenance, ambiguous fields and foreign domains. Private
/// causes may contain input and must never be rendered as public diagnostics.
fn decode(
    raw: &[u8],
    policy: &Policy,
    revision: u64,
) -> Result<(DigestReference, Vec<u8>, Classification), E> {
    let invalid = || E::Refused("blp-history-invalid");
    if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
        return Err(invalid());
    }
    let item: Wire<'_> =
        serde_json::from_slice(raw).map_err(|e| cause("blp-history-invalid", e))?;
    if item.attribution_version != 2
        || revision == 0
        || item.policy_revision != revision
        || !item.canonical_reference.get().starts_with('{')
        || !item.project_path.starts_with(b"/")
        || item.project_path.contains(&0)
        || !swarm_identity_contract::name(item.actor.as_bytes())
        || item.reason.trim().is_empty()
        || item.reason.chars().any(char::is_control)
    {
        return Err(invalid());
    }
    std::str::from_utf8(&item.project_path).map_err(|e| cause("blp-history-invalid", e))?;
    OffsetDateTime::parse(&item.at, &time::format_description::well_known::Rfc3339)
        .map_err(|e| cause("blp-history-invalid", e))?;
    let reference = DigestReference::from_json_for_domain(
        item.canonical_reference.get().as_bytes(),
        DigestDomain::Slice,
    )
    .map_err(|e| cause("blp-history-invalid", e))?;
    let label = Classification {
        level: item.level,
        compartments: item.compartments,
    };
    if !policy
        .dominates(&label, &label)
        .map_err(|e| cause("blp-history-invalid", e))?
    {
        return Err(invalid());
    }
    Ok((reference, item.project_path, label))
}

/// Labels for a single verified catalogue snapshot. Distinct from a live
/// policy record. The caller owns custody, freshness and transition checks.
pub(crate) struct SliceIndex<'a> {
    policy: &'a Policy,
    revision: u64,
    labels: HashMap<DigestReference, HashMap<Vec<u8>, Classification>>,
}

impl<'a> SliceIndex<'a> {
    /// Index the complete protected slice list for one revision. Refuse any
    /// duplicate (including identical labels) before exposing any result.
    /// No implicit carry-forward or classification inferred from clearance.
    fn read<'b>(
        policy: &'a Policy,
        revision: u64,
        rows: impl IntoIterator<Item = &'b [u8]>,
    ) -> Result<Self, E> {
        policy
            .validate()
            .map_err(|e| cause("blp-policy-invalid", e))?;
        if revision == 0 {
            return Err(E::Refused("blp-history-invalid"));
        }
        let mut index = Self {
            policy,
            revision,
            labels: HashMap::new(),
        };
        for raw in rows {
            let (reference, path, label) = decode(raw, policy, revision)?;
            if index
                .labels
                .entry(reference)
                .or_default()
                .insert(path, label)
                .is_some()
            {
                return Err(E::Refused("blp-attribution-conflict"));
            }
        }
        Ok(index)
    }

    /// Validate the complete ordered slice projection, starting at revision
    /// one. Keep prior labels for downgrade checks even across empty revisions.
    /// Return only the last entry's labels. The caller must independently
    /// verify completeness, Trust revisions, cross-format mappings and actors.
    pub(crate) fn history<'b>(
        entries: impl IntoIterator<Item = (&'a Policy, u64, &'b [&'b [u8]])>,
    ) -> Result<Self, E> {
        let mut current: Option<Self> = None;
        let mut previous: HashMap<(DigestReference, Vec<u8>), Classification> = HashMap::new();
        for (policy, revision, rows) in entries {
            let prior = current.as_ref().map_or(0, |index| index.revision);
            if prior.checked_add(1) != Some(revision) {
                return Err(E::Refused("blp-history-invalid"));
            }
            if let Some(index) = &current {
                index
                    .policy
                    .validate_successor(policy)
                    .map_err(|e| cause("blp-catalog-history-invalid", e))?;
            }
            let next = Self::read(policy, revision, rows.iter().copied())?;
            for (reference, projects) in &next.labels {
                for (path, label) in projects {
                    if let Some(old) = previous.insert((*reference, path.clone()), label.clone()) {
                        if !policy
                            .dominates(label, &old)
                            .map_err(|e| cause("blp-history-invalid", e))?
                        {
                            return Err(E::Refused("blp-attribution-history-downgrade"));
                        }
                    }
                }
            }
            current = Some(next);
        }
        current.ok_or(E::Refused("blp-history-invalid"))
    }

    /// Look up the exact typed reference and protected project. Require the
    /// same borrowed policy and revision. Missing or stale data never defaults.
    pub(crate) fn resolve(
        &self,
        policy: &Policy,
        revision: u64,
        path: &[u8],
        reference: &DigestReference,
    ) -> Result<Classification, E> {
        if self.revision != revision || self.policy != policy {
            return Err(E::Refused("blp-policy-stale"));
        }
        self.labels
            .get(reference)
            .and_then(|projects| projects.get(path))
            .cloned()
            .ok_or(E::Refused("blp-classification-required"))
    }
}

/// Recompute both keys on exactly one historical slice. Never use this for
/// new admissions. No key proves historical custody or a right to disclose.
fn map_bytes(raw: &[u8]) -> Result<(String, DigestReference), E> {
    use swarm_protection_contract::digest;
    let domain = DigestDomain::Slice;
    let typed = digest(domain, &[raw]).map_err(|e| cause("preparation-bf25-digest-invalid", e))?;
    Ok((
        crate::trust::hash(raw),
        DigestReference::from_parts(domain, typed),
    ))
}

/// Private projection tied to the exact borrowed historical policy entries.
/// No public constructor or deserializer may accept expected rows from storage.
/// The caller still owes independent custody of the original record and inputs.
pub(crate) struct HistoricalPreview<'a> {
    history: &'a super::Record,
    rows: Vec<Vec<Vec<u8>>>,
}

impl<'a> HistoricalPreview<'a> {
    /// Borrow the expected private rows in revision and original entry order.
    /// No publication, authorization, logging or storage access.
    pub(crate) fn rows(&self) -> &[Vec<Vec<u8>>] {
        &self.rows
    }

    /// Check bounded candidate rows against the reconstructed bytes, including
    /// empty revisions and all actor metadata, before indexing. Never accept
    /// a supplied policy or infer current access from a past classification.
    /// This proves equality within the supplied projection, not authenticity.
    pub(crate) fn verify(&self, candidate: &[Vec<Vec<u8>>]) -> Result<SliceIndex<'a>, E> {
        if candidate.len() != self.history.history.len() || candidate != self.rows.as_slice() {
            return Err(E::Refused("blp-attribution-projection-mismatch"));
        }
        let rows: Vec<Vec<&[u8]>> = candidate
            .iter()
            .map(|group| group.iter().map(Vec::as_slice).collect())
            .collect();
        let history: &'a super::Record = self.history;
        SliceIndex::history(
            history
                .history
                .iter()
                .zip(&rows)
                .map(|(entry, group)| (&entry.policy, entry.revision, group.as_slice())),
        )
    }
}
/// Build a private, ordered preview for a verified historical prompt only.
/// Caller supplies all verified producer slices, protected project and record.
/// Duplicate bytes coalesce. Refuse ambiguous mappings, malformed history
/// and any slice with no attribution in any revision. No current authority,
/// writes, or implicit transfer of a withdrawn label to a later revision.
pub(crate) fn project<'a, 'h>(
    history: &'h super::Record,
    project: &[u8],
    slices: impl IntoIterator<Item = &'a [u8]>,
) -> Result<HistoricalPreview<'h>, E> {
    history.validate().map_err(|e| E::Trust(Box::new(e)))?;
    let mut keys = HashMap::new();
    let mut targets = HashMap::new();
    for bytes in slices {
        if bytes.is_empty() {
            return Err(E::Refused("blp-history-invalid"));
        }
        let (old, new) = map_bytes(bytes)?;
        if keys
            .insert(old, (new, bytes))
            .is_some_and(|(_, prior)| prior != bytes)
            || targets
                .insert(new, bytes)
                .is_some_and(|prior| prior != bytes)
        {
            return Err(E::Refused("blp-attribution-conflict"));
        }
    }
    if keys.is_empty() {
        return Err(E::Refused("blp-classification-required"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in &history.history {
        let mut rows = Vec::new();
        for a in &entry.attributions {
            if a.project_path != project {
                continue;
            }
            let Some((new, _)) = keys.get(&a.canonical_digest) else {
                continue;
            };
            let reference = RawValue::from_string(new.to_json())
                .map_err(|e| cause("blp-history-invalid", e))?;
            let wire = Wire {
                attribution_version: 2,
                canonical_reference: &reference,
                project_path: a.project_path.clone(),
                policy_revision: a.policy_revision,
                level: a.level.clone(),
                compartments: a.compartments.clone(),
                actor: a.actor.clone(),
                at: a.at.clone(),
                reason: a.reason.clone(),
            };
            let encoded = serde_json::to_vec(&wire).map_err(|e| cause("blp-history-invalid", e))?;
            decode(&encoded, &entry.policy, entry.revision)?;
            seen.insert(*new);
            rows.push(encoded);
        }
        out.push(rows);
    }
    if seen.len() != keys.len() {
        return Err(E::Refused("blp-classification-required"));
    }
    Ok(HistoricalPreview { history, rows: out })
}

#[test]
fn historical_mapping_preserves_exact_bytes() {
    let (hex, reference) = map_bytes(b"abc").unwrap();
    assert!(hex == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert!(
        reference
            == DigestReference::from_parts(
                DigestDomain::Slice,
                swarm_protection_contract::digest(DigestDomain::Slice, &[b"abc"]).unwrap()
            )
    );
    let (a, b) = map_bytes(b"abc\r\n").unwrap();
    let (c, d) = map_bytes(b"abc\n").unwrap();
    assert!(a != c && b != d);
}
