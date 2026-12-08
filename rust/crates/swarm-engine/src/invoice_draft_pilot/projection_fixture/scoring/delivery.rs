//! In-memory effect boundary for an authorized synthetic review decision.

pub mod cadence;
pub mod history;
pub mod observation;
pub mod session;

use super::{
    Grant, Policy, Projected, ProjectionRefusal, ReviewDecision, ScoredSource, ScoringAuthority,
};
use crate::invoice_draft_pilot::artifact::RestitutionChecked;
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use std::{error::Error, fmt, io};
use swarm_confidentiality::ConfidentialityError;

/// A negotiated fixture endpoint, distinct from other endpoints with its name.
pub struct Endpoint {
    name: String,
}

impl Endpoint {
    /// Give an in-memory endpoint the name expected by the fixture authority.
    /// The name is compared again when the decision is taken.
    pub fn for_fixture(name: String) -> Self {
        Self { name }
    }
}

/// A decision whose approved endpoint and issuing authority are borrowed.
/// This value can be consumed without copying its protected association.
pub struct Delivery<'approval, 'scope> {
    authority: &'approval ScoringAuthority<'scope>,
    endpoint: &'approval Endpoint,
    payload: Projected<RestitutionChecked>,
}

impl<'scope> ScoringAuthority<'scope> {
    /// Project checked input to one named fixture endpoint, retaining the exact
    /// endpoint instance for the final effect check.
    pub fn authorize_delivery<'approval>(
        &'approval self,
        source: ScoredSource<'_, RestitutionChecked>,
        grant: &Grant<'_, '_>,
        endpoint: &'approval Endpoint,
        policy: &Policy,
        revision: u64,
    ) -> Result<Delivery<'approval, 'scope>, ProjectionRefusal> {
        let payload = self.project(source, grant, &endpoint.name, policy, revision)?;
        Ok(Delivery {
            authority: self,
            endpoint,
            payload,
        })
    }
}

/// Guard failures at the in-memory receiving boundary. No refusal records a
/// decision or reveals the source data.
#[derive(PartialEq, Eq)]
pub enum DeliveryRefusal {
    WrongAuthority,
    WrongEndpoint,
    ChangedRevision,
    AlreadyReceived,
    Domain(ConfidentialityError),
}

impl fmt::Display for DeliveryRefusal {
    /// Keep every refusal indistinguishable in the existing operator message.
    /// The typed cause is available separately to trusted Rust callers.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("delivery-refused-in-fixture")
    }
}

impl fmt::Debug for DeliveryRefusal {
    /// Format the outer refusal without disclosing its trusted cause.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

impl Error for DeliveryRefusal {
    /// Expose a confidentiality cause to trusted error handling without
    /// including it in the formatted journal or console message.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Domain(cause) => Some(cause),
            _ => None,
        }
    }
}

impl DeliveryRefusal {
    /// Write the same fixed refusal code to trusted journal and console sinks.
    /// The caller must be authorized to report this outcome. The typed cause
    /// stays available in process. Each sink error is returned independently.
    /// This does not retry delivery, report a receipt, or change receiver state.
    pub fn write_operator_diagnostics(
        &self,
        journal: &mut impl io::Write,
        console: &mut impl io::Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("WARN biba-delivery", self, journal, console)
    }
}

/// In-memory receiver configured with a fixture authority and endpoint.
pub struct Receiver<'receiver, 'scope> {
    authority: &'receiver ScoringAuthority<'scope>,
    endpoint: &'receiver Endpoint,
    decision: Option<ReviewDecision>,
}

impl<'receiver, 'scope> Receiver<'receiver, 'scope> {
    /// Create an empty receiver fixed to the supplied fixture instances.
    pub fn for_fixture(
        authority: &'receiver ScoringAuthority<'scope>,
        endpoint: &'receiver Endpoint,
    ) -> Self {
        Self {
            authority,
            endpoint,
            decision: None,
        }
    }

    /// Consume the authorized decision and append only after rechecking the
    /// actual identities and current policy. A refusal preserves the decisions.
    pub fn receive(
        &mut self,
        delivery: Delivery<'_, '_>,
        policy: &Policy,
        revision: u64,
    ) -> Result<(), DeliveryRefusal> {
        let scope = &self.authority.authority;
        if !std::ptr::eq(self.authority, delivery.authority) {
            return Err(DeliveryRefusal::WrongAuthority);
        }
        if !std::ptr::eq(self.endpoint, delivery.endpoint) || self.endpoint.name != scope.recipient
        {
            return Err(DeliveryRefusal::WrongEndpoint);
        }
        if revision != scope.revision {
            return Err(DeliveryRefusal::ChangedRevision);
        }
        scope
            .domain
            .check_output(policy, revision, Some(scope.domain.output_classification()))
            .map_err(DeliveryRefusal::Domain)?;
        if self.decision.is_some() {
            return Err(DeliveryRefusal::AlreadyReceived);
        }
        self.decision = Some(delivery.payload.decision());
        Ok(())
    }

    /// Observe the single in-memory effect.
    pub fn decisions(&self) -> &[ReviewDecision] {
        self.decision.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A late diagnostic failure in one sink does not suppress the other.
    #[test]
    fn direct_delivery_refusal_attempts_both_operator_sinks() {
        use io::{Read, Seek};

        struct FlushFails(Vec<u8>);

        impl io::Write for FlushFails {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.extend_from_slice(data);
                Ok(data.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }
        }

        let refusal = DeliveryRefusal::Domain(ConfidentialityError::PolicyChanged);
        let mut journal = tempfile::tempfile().unwrap();
        let mut console = FlushFails(Vec::new());
        let errors = refusal.write_operator_diagnostics(&mut journal, &mut console);
        assert!(errors.journal.is_none());
        assert_eq!(errors.console.unwrap().kind(), io::ErrorKind::BrokenPipe);
        journal.rewind().unwrap();
        let mut logged = Vec::new();
        journal.read_to_end(&mut logged).unwrap();
        assert_eq!(logged, b"WARN biba-delivery: delivery-refused-in-fixture\n");
        assert_eq!(console.0, b"delivery-refused-in-fixture\n");

        let mut journal = FlushFails(Vec::new());
        let mut console = Vec::new();
        let errors = refusal.write_operator_diagnostics(&mut journal, &mut console);
        assert_eq!(errors.journal.unwrap().kind(), io::ErrorKind::BrokenPipe);
        assert!(errors.console.is_none());
        assert_eq!(console, b"delivery-refused-in-fixture\n");
    }

    #[test]
    fn refusal_display_keeps_the_same_code_without_losing_the_typed_cause() {
        for (refusal, expected_cause) in [
            (DeliveryRefusal::WrongAuthority, None),
            (DeliveryRefusal::WrongEndpoint, None),
            (DeliveryRefusal::ChangedRevision, None),
            (DeliveryRefusal::AlreadyReceived, None),
            (
                DeliveryRefusal::Domain(ConfidentialityError::PolicyChanged),
                Some(&ConfidentialityError::PolicyChanged),
            ),
            (
                DeliveryRefusal::Domain(ConfidentialityError::AccessDenied),
                Some(&ConfidentialityError::AccessDenied),
            ),
        ] {
            assert_eq!(refusal.to_string(), "delivery-refused-in-fixture");
            assert_eq!(format!("{refusal:?}"), "delivery-refused-in-fixture");
            assert_eq!(format!("{refusal:#?}"), "delivery-refused-in-fixture");
            let mut journal = Vec::new();
            let mut console = Vec::new();
            let errors = refusal.write_operator_diagnostics(&mut journal, &mut console);
            assert!(errors.journal.is_none() && errors.console.is_none());
            assert_eq!(journal, b"WARN biba-delivery: delivery-refused-in-fixture\n");
            assert_eq!(console, b"delivery-refused-in-fixture\n");
            assert_eq!(
                refusal.source().map(|cause| {
                    cause
                        .downcast_ref::<ConfidentialityError>()
                        .expect("typed cause")
                }),
                expected_cause,
            );
        }
    }
}
