//! Closed score-based decision for the in-memory fixture.

pub mod delivery;

use super::{Authority, DomainBound, ExecutionDomain, Grant, Policy, Projected};
use super::{ProjectionRefusal, Protected, ReviewDecision};

/// The fixture score is outside the permitted representation or its thresholds
/// are reversed, equal or outside that representation.
#[derive(Debug, PartialEq, Eq)]
pub enum ScoreRefusal {
    InvalidScore,
    InvalidThresholds,
}

/// Ordered thresholds supplied by the fixture when its authority is created.
pub struct Thresholds {
    review_from: u8,
    refuse_from: u8,
}

impl Thresholds {
    /// Require ordered cutoffs in the 0–100 representation. No default
    /// thresholds are inferred. Values below the first cutoff are approved.
    pub fn new(review_from: u8, refuse_from: u8) -> Result<Self, ScoreRefusal> {
        if review_from == 0 || review_from >= refuse_from || refuse_from > 100 {
            return Err(ScoreRefusal::InvalidThresholds);
        }
        Ok(Self {
            review_from,
            refuse_from,
        })
    }

    /// Convert a validated score to one of the three allowed decisions.
    fn decide(&self, score: u8) -> ReviewDecision {
        if score < self.review_from {
            ReviewDecision::Approve
        } else if score < self.refuse_from {
            ReviewDecision::ReviewRequired
        } else {
            ReviewDecision::Refuse
        }
    }
}

/// A typed source consumed with its explicitly supplied synthetic fixture score.
pub struct ScoredSource<'domain, I> {
    source: Protected<DomainBound<'domain>, I>,
    score: u8,
}

impl<'domain, I> ScoredSource<'domain, I> {
    /// Bind the host-supplied fixture score to the owned source, preserving the
    /// domain and integrity marker. Production score attribution is external.
    pub fn for_fixture(
        source: Protected<DomainBound<'domain>, I>,
        score: u8,
    ) -> Result<Self, ScoreRefusal> {
        if score > 100 {
            return Err(ScoreRefusal::InvalidScore);
        }
        Ok(Self { source, score })
    }
}

/// A fixture authority whose decision thresholds are fixed for its grants.
pub struct ScoringAuthority<'scope> {
    authority: Authority<'scope>,
    thresholds: Thresholds,
}

impl<'scope> ScoringAuthority<'scope> {
    /// Bind one decision configuration to the source domain, recipient and
    /// revision used by the existing scoped authority.
    pub fn for_fixture(
        domain: &'scope ExecutionDomain,
        recipient: &'scope str,
        revision: u64,
        thresholds: Thresholds,
    ) -> Result<Self, ProjectionRefusal> {
        Ok(Self {
            authority: Authority::for_fixture(domain, recipient, revision)?,
            thresholds,
        })
    }

    /// Issue an opaque grant that borrows this authority and its fixed scope.
    pub fn grant(&self) -> Grant<'_, 'scope> {
        self.authority.grant()
    }

    /// Consume the source after validating the existing scope and policy.
    /// The output carries only the authorized decision and original marker.
    pub fn project<I>(
        &self,
        source: ScoredSource<'_, I>,
        grant: &Grant<'_, '_>,
        recipient: &str,
        policy: &Policy,
        revision: u64,
    ) -> Result<Projected<I>, ProjectionRefusal> {
        let mut output =
            self.authority
                .project(&source.source, grant, recipient, policy, revision)?;
        output.decision = self.thresholds.decide(source.score);
        Ok(output)
    }
}
