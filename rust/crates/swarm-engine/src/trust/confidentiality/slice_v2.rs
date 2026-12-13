//! Candidate-only validation for the Slice subset of BF25 attributions.
//! No persistence, policy cutover, historical conversion or authority grant.
use crate::{root_store::preparation_read::cause, RootStoreError as E};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::HashMap;
use swarm_confidentiality::{Classification, Policy};
use swarm_protection_contract::{DigestDomain, DigestReference};
use time::OffsetDateTime;

#[derive(Deserialize)]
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
