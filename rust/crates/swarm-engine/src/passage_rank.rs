//! Defensive prefilter for scoring attributed passages within a fixed domain.

use crate::models::{MemoryReference, MemoryVersion, Retex, Work};
use crate::project_memory::{MemoryError, resolve_memory_version};
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use crate::{BibaAccess, Integrity, check_biba};
use std::{collections::BTreeSet, io::Write, num::NonZeroUsize};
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
        Ok(rank_eligible(eligible, limit, |payload| score(payload)))
    }

    /// Rank exact project-memory references against current Work and policy.
    ///
    /// The caller supplies an authorized snapshot and current RETEX verifier.
    /// The scorer borrows each resolved version from the supplied Work.
    /// Duplicate eligible memories and stale sources abort before any score,
    /// preserving the cause. Recheck at delivery if the snapshot can change.
    pub fn rank_memory<'a>(
        &self,
        work: &Work,
        project_hash: &str,
        passages: &'a [Passage<MemoryReference>],
        limit: NonZeroUsize,
        verified_source: &dyn Fn(&Work, &Retex) -> Result<(), MemoryError>,
        mut score: impl FnMut(&MemoryVersion) -> i64,
    ) -> Result<Vec<&'a MemoryReference>, MemoryRankingError> {
        self.domain
            .check_current(self.current_policy, self.revision)
            .map_err(MemoryRankingError::Policy)?;
        let mut eligible = Vec::new();
        let mut seen = BTreeSet::new();
        for passage in passages {
            if self
                .permits(
                    passage.classification.as_ref(),
                    passage.integrity,
                    passage.expires_at,
                )
                .map_err(MemoryRankingError::Policy)?
            {
                let reference = &passage.payload;
                let version =
                    resolve_memory_version(work, reference, project_hash, verified_source)
                        .map_err(MemoryRankingError::Memory)?;
                register_ranked_memory(&mut seen, reference).map_err(MemoryRankingError::Memory)?;
                eligible.push((reference, version));
            }
        }
        Ok(
            rank_eligible(eligible, limit, |&(_, version)| score(version))
                .into_iter()
                .map(|(reference, _)| reference)
                .collect(),
        )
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

/// The first policy or memory failure prevents scoring for the whole batch.
/// Formatting returns a stable code. In-process callers can inspect the cause.
pub enum MemoryRankingError {
    Policy(ConfidentialityError),
    Memory(MemoryError),
}

impl MemoryRankingError {
    /// Write the fixed refusal code to two protected operator outputs.
    ///
    /// The caller must be authorized to distinguish refusal causes and must
    /// keep both sinks outside requester-visible output. Each sink's write or
    /// flush error is returned separately. Emission does not inspect the cause,
    /// call the scorer, or retry the ranking decision.
    pub fn write_operator_diagnostics(
        &self,
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("WARN biba-memory-ranking", self.code(), journal, console)
    }

    /// Return the originating policy or memory diagnostic code without rendering
    /// the cause or passage data. This does not change the ranking decision.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Policy(cause) => cause.code(),
            Self::Memory(cause) => cause.code(),
        }
    }
}

impl std::fmt::Display for MemoryRankingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::fmt::Debug for MemoryRankingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for MemoryRankingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Policy(cause) => Some(cause),
            Self::Memory(cause) => Some(cause),
        }
    }
}

/// Register a resolved, readable memory once per batch. Only eligible
/// references participate, so an excluded row cannot shadow an eligible one.
pub(crate) fn register_ranked_memory<'a>(
    seen: &mut BTreeSet<(&'a str, &'a str)>,
    reference: &'a MemoryReference,
) -> Result<(), MemoryError> {
    if !seen.insert((&reference.work, &reference.id)) {
        return Err(MemoryError::Refused("project-memory-selected-twice"));
    }
    Ok(())
}

/// Score the checked batch once in input order. Return at most the caller's
/// nonzero limit, highest scores first, with ties in input order.
pub(crate) fn rank_eligible<T>(
    eligible: Vec<T>,
    limit: NonZeroUsize,
    mut score: impl FnMut(&T) -> i64,
) -> Vec<T> {
    let scored = eligible
        .into_iter()
        .map(|payload| (score(&payload), payload));
    rank_scored(scored, limit)
}

/// Select at most the nonzero limit from an already admitted scoring stream.
/// Higher scores win, and ties keep stream order. The stream is exhausted
/// before partitioning. Only the score and supplied payload enter the sort.
pub(crate) fn rank_scored<T>(
    scored: impl IntoIterator<Item = (i64, T)>,
    limit: NonZeroUsize,
) -> Vec<T> {
    let mut ranked: Vec<_> = scored
        .into_iter()
        .enumerate()
        .map(|(ordinal, (score, payload))| (score, ordinal, payload))
        .collect();
    let best_first = |left: &(i64, usize, T), right: &(i64, usize, T)| {
        right.0.cmp(&left.0).then(left.1.cmp(&right.1))
    };
    let limit = limit.get();
    if limit < ranked.len() {
        // The element at the partition index is the first excluded rank.
        ranked.select_nth_unstable_by(limit, best_first);
        ranked.truncate(limit);
    }
    ranked.sort_unstable_by(best_first);
    ranked.into_iter().map(|(_, _, payload)| payload).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use swarm_confidentiality::Level;
    use time::Duration;

    /// Construct a fixture label. The initial domain is always one compartment.
    pub(crate) fn label(compartment: &str) -> Classification {
        Classification {
            level: "private".into(),
            compartments: vec![compartment.into()],
        }
    }

    /// The actor can read both compartments, but the fixed domain holds only a.
    pub(crate) fn setup() -> (Policy, ExecutionDomain) {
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
    fn ranking_diagnostics_preserve_codes_and_typed_causes() {
        use std::error::Error;

        let policy = MemoryRankingError::Policy(ConfidentialityError::PolicyChanged);
        assert_eq!(policy.code(), "blp-policy-changed");
        assert_eq!(policy.to_string(), "blp-policy-changed");
        assert_eq!(format!("{policy:#?}"), "blp-policy-changed");
        assert_eq!(
            policy
                .source()
                .and_then(|cause| cause.downcast_ref::<ConfidentialityError>()),
            Some(&ConfidentialityError::PolicyChanged)
        );

        let source = MemoryRankingError::Memory(MemoryError::Refused("fixture-private-reason"));
        assert_eq!(source.code(), "project-memory-refused");
        assert_eq!(source.to_string(), "project-memory-refused");
        assert_eq!(format!("{source:#?}"), "project-memory-refused");
        assert!(matches!(
            source
                .source()
                .and_then(|cause| cause.downcast_ref::<MemoryError>()),
            Some(MemoryError::Refused("fixture-private-reason"))
        ));
    }

    #[test]
    fn ranking_limited_prefix_matches_stable_full_sort() {
        let scores = [i64::MIN, 7, 7, i64::MAX, 0, i64::MIN, 7, i64::MAX];
        for size in 0..=2 * scores.len() {
            for shift in 0..scores.len() {
                let input: Vec<_> = (0..size)
                    .map(|index| (index, scores[(index + shift) % scores.len()]))
                    .collect();
                for limit in 1..=size + 1 {
                    let mut expected = input.clone();
                    expected.sort_by(|left, right| right.1.cmp(&left.1));
                    expected.truncate(limit);

                    let mut scored = Vec::new();
                    let actual = rank_eligible(
                        input.clone(),
                        NonZeroUsize::new(limit).unwrap(),
                        |payload| {
                            scored.push(*payload);
                            payload.1
                        },
                    );
                    assert_eq!(scored, input, "scorer calls for size={size}, shift={shift}");
                    assert_eq!(
                        actual, expected,
                        "ranking for size={size}, shift={shift}, limit={limit}"
                    );
                }
            }
        }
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
