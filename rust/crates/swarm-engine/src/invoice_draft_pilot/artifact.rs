//! Typestate for the isolated invoice pilot. These types bind a prepared
//! confidentiality domain and a host validation verdict through the Rust call.
//! The existing receiver still checks the current policy and mandate.

use super::{InvoiceDraftRefusal, InvoiceDraftTerms};
use std::marker::PhantomData;
use swarm_confidentiality::ExecutionDomain;

/// A candidate without an associated execution domain.
pub struct Unbound;

/// The prepared domain borrowed for the lifetime of this candidate.
/// Authority is checked at the receiving boundary.
pub struct DomainBound<'a>(&'a ExecutionDomain);

/// No successful host restitution check has been recorded.
pub enum Unchecked {}

/// The trusted host returned success for the carried bytes. This marker grants
/// no Biba promotion, declassification or permission to publish.
pub enum RestitutionChecked {}

/// One immutable byte buffer with separate confidentiality and validation states.
/// Out-of-module code cannot construct arbitrary state combinations.
///
/// The validation marker cannot be substituted:
///
/// ```compile_fail,E0308
/// use swarm_engine::invoice_draft_pilot::artifact::{
///     DomainBound, Protected, RestitutionChecked, Unchecked,
/// };
/// fn accept<'a>(_: Protected<DomainBound<'a>, RestitutionChecked>) {}
/// fn skip_validation<'a>(value: Protected<DomainBound<'a>, Unchecked>) {
///     accept(value);
/// }
/// ```
///
/// The domain marker cannot be substituted:
///
/// ```compile_fail,E0308
/// use swarm_engine::invoice_draft_pilot::artifact::{
///     DomainBound, Protected, RestitutionChecked, Unbound,
/// };
/// fn accept<'a>(_: Protected<DomainBound<'a>, RestitutionChecked>) {}
/// fn skip_domain(value: Protected<Unbound, RestitutionChecked>) {
///     accept(value);
/// }
/// ```
///
/// An external caller cannot forge a carrier with a successful marker:
///
/// ```compile_fail,E0451
/// use std::marker::PhantomData;
/// use swarm_engine::invoice_draft_pilot::artifact::{
///     Protected, RestitutionChecked, Unbound,
/// };
/// let _ = Protected::<Unbound, RestitutionChecked> {
///     bytes: vec![], confidentiality: Unbound, integrity: PhantomData,
/// };
/// ```
pub struct Protected<C, I> {
    bytes: Vec<u8>,
    confidentiality: C,
    integrity: PhantomData<I>,
}

impl Protected<Unbound, Unchecked> {
    /// Parse and serialize a transcription without conferring either marker.
    /// A malformed input returns a content-free refusal.
    pub(super) fn from_transcription(text: &str) -> Result<Self, InvoiceDraftRefusal> {
        let terms = InvoiceDraftTerms::from_extracted_fields(text)?;
        let bytes =
            serde_json::to_vec(&terms).map_err(|_| InvoiceDraftRefusal::InvalidCandidate)?;
        Ok(Self {
            bytes,
            confidentiality: Unbound,
            integrity: PhantomData,
        })
    }

    /// Retain the host's attributed domain with the same bytes. This association
    /// leaves the validator state unchanged and does not authorize an effect.
    pub(super) fn bind<'a>(
        self,
        domain: &'a ExecutionDomain,
    ) -> Protected<DomainBound<'a>, Unchecked> {
        Protected {
            bytes: self.bytes,
            confidentiality: DomainBound(domain),
            integrity: PhantomData,
        }
    }
}

impl<'a> Protected<DomainBound<'a>, Unchecked> {
    /// Advance only after the trusted host checks this read-only byte slice.
    /// On refusal, propagate the cause and drop the carrier.
    pub(super) fn validate(
        self,
        verdict: impl FnOnce(&[u8]) -> Result<(), InvoiceDraftRefusal>,
    ) -> Result<Protected<DomainBound<'a>, RestitutionChecked>, InvoiceDraftRefusal> {
        verdict(&self.bytes)?;
        Ok(Protected {
            bytes: self.bytes,
            confidentiality: self.confidentiality,
            integrity: PhantomData,
        })
    }
}

impl<'a> Protected<DomainBound<'a>, RestitutionChecked> {
    /// Consume both markers at the existing receiver checks. The host still
    /// supplies the current policy and revision and the applicable mandate.
    pub(super) fn into_receiver_input(self) -> (Vec<u8>, &'a ExecutionDomain) {
        (self.bytes, self.confidentiality.0)
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl<'a, I> Protected<DomainBound<'a>, I> {
    /// Borrow the bound domain without giving the fixture access to payload bytes.
    pub(super) fn domain(&self) -> &'a ExecutionDomain {
        self.confidentiality.0
    }

    /// Build a projection with the exact validation marker carried by the source.
    /// The projector remains responsible for authorization and the output schema.
    pub(super) fn preserve_integrity(&self) -> PhantomData<I> {
        PhantomData
    }
}
