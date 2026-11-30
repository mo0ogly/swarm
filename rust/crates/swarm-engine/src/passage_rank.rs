//! Defensive prefilter for scoring attributed passages within a fixed domain.

use crate::{BibaAccess, Integrity, check_biba};
use std::num::NonZeroUsize;
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Policy};
use time::OffsetDateTime;

/// An attributed passage from the trusted caller's current source snapshot.
/// The payload may be an embedding or a fragment. A missing classification
/// leaves the passage ineligible.
pub struct Passage<T> {
    pub classification: Option<Classification>,
    pub integrity: Integrity,
    pub expires_at: OffsetDateTime,
    pub payload: T,
}

/// Relevant inputs from one authenticated read snapshot. The caller obtains
/// the current policy and identity independently and owns snapshot freshness.
pub struct PassageReadSnapshot<'a> {
    pub domain: &'a ExecutionDomain,
    pub current_policy: &'a Policy,
    pub revision: u64,
    pub subject_integrity: Integrity,
    pub decision_time: OffsetDateTime,
}

impl PassageReadSnapshot<'_> {
    /// Build the complete admissible set before scoring. A stale policy or
    /// invalid label aborts before any score callback. Expired, unclassified and
    /// denied rows do not reach the callback. Equal scores keep input order.
    /// This read-only algorithm does not provide external snapshot isolation
    /// or validate the caller's attribution. Revalidate at the delivery boundary.
    pub fn rank<'a, T>(
        &self,
        passages: &'a [Passage<T>],
        limit: NonZeroUsize,
        mut score: impl FnMut(&T) -> i64,
    ) -> Result<Vec<&'a T>, ConfidentialityError> {
        self.domain
            .check_current(self.current_policy, self.revision)?;
        let mut eligible = Vec::new();
        for passage in passages {
            if self.permits(
                passage.classification.as_ref(),
                passage.integrity,
                passage.expires_at,
            )? {
                eligible.push(&passage.payload);
            }
        }
        let mut ranked: Vec<_> = eligible
            .into_iter()
            .map(|payload| (score(payload), payload))
            .collect();
        ranked.sort_by(|left, right| right.0.cmp(&left.0));
        Ok(ranked
            .into_iter()
            .take(limit.get())
            .map(|(_, payload)| payload)
            .collect())
    }
    /// Check attributed metadata after checking policy freshness for this snapshot.
    /// Missing labels and expiry refuse. Invalid policy data propagates its cause.
    pub(crate) fn permits(
        &self,
        classification: Option<&Classification>,
        integrity: Integrity,
        expires_at: OffsetDateTime,
    ) -> Result<bool, ConfidentialityError> {
        let Some(label) = classification else {
            return Ok(false);
        };
        if expires_at <= self.decision_time {
            return Ok(false);
        }
        match self.domain.check_input(Some(label)) {
            Ok(()) => Ok(check_biba(self.subject_integrity, integrity, BibaAccess::Read).is_ok()),
            Err(ConfidentialityError::AccessDenied) => Ok(false),
            Err(cause) => Err(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use swarm_confidentiality::Level;
    use time::Duration;

    /// Construct a fixture label. The initial domain is always one compartment.
    fn label(compartment: &str) -> Classification {
        Classification {
            level: "private".into(),
            compartments: vec![compartment.into()],
        }
    }

    /// The actor can read both compartments, but the fixed domain holds only a.
    fn setup() -> (Policy, ExecutionDomain) {
        let policy = Policy {
            schema_version: 1,
            levels: vec![Level {
                id: "private".into(),
                name_fr: "Privé".into(),
                name_en: "Private".into(),
            }],
            compartments: vec!["a".into(), "b".into()],
            clearances: BTreeMap::from([(
                "worker".into(),
                Classification {
                    level: "private".into(),
                    compartments: vec!["a".into(), "b".into()],
                },
            )]),
            preparation_quarantine: false,
            provider_internet_denied: false,
        };
        let domain = ExecutionDomain::prepare(&policy, 1, "worker", &[Some(label("a"))]).unwrap();
        (policy, domain)
    }

    #[test]
    fn ranking_only_scores_live_attributed_passages_in_the_current_domain() {
        let (policy, domain) = setup();
        let now = OffsetDateTime::UNIX_EPOCH;
        let mut query = PassageReadSnapshot {
            domain: &domain,
            current_policy: &policy,
            revision: 1,
            subject_integrity: Integrity::I2,
            decision_time: now,
        };
        let row = |payload, classification, integrity, expires_at| Passage {
            classification,
            integrity,
            expires_at,
            payload,
        };
        let future = now + Duration::seconds(1);
        let mut passages = vec![
            row(("outside", 99), Some(label("b")), Integrity::I3, future),
            row(("expired", 99), Some(label("a")), Integrity::I3, now),
            row(("low", 99), Some(label("a")), Integrity::I1, future),
            row(("missing", 99), None, Integrity::I3, future),
            row(
                ("admitted-first", 7),
                Some(label("a")),
                Integrity::I2,
                future,
            ),
            row(("admitted-top", 9), Some(label("a")), Integrity::I3, future),
            row(("admitted-tie", 7), Some(label("a")), Integrity::I3, future),
        ];
        let limit = NonZeroUsize::new(2).unwrap();
        let mut scored = Vec::new();
        let answer = query
            .rank(&passages, limit, |(name, value)| {
                scored.push(*name);
                *value
            })
            .unwrap();
        assert_eq!(scored, ["admitted-first", "admitted-top", "admitted-tie"]);
        assert_eq!(answer, [&("admitted-top", 9), &("admitted-first", 7)]);
        query.revision = 2;
        assert!(matches!(
            query.rank(&passages, limit, |_| panic!("stale candidate scored")),
            Err(ConfidentialityError::PolicyChanged)
        ));
        query.revision = 1;
        passages.push(row(
            ("invalid", 99),
            Some(label("unknown")),
            Integrity::I3,
            future,
        ));
        assert!(
            query
                .rank(&passages, limit, |_| panic!(
                    "partial scoring before failed validation"
                ))
                .is_err()
        );
    }
}
