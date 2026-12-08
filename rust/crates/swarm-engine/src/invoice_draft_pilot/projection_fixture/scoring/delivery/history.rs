//! One correlated attempt history for a trusted fixture host.

use super::observation::{DeliveryReport, PublicReceipt};
use super::{Delivery, DeliveryRefusal, Endpoint, Grant, Policy, Receiver, ReviewDecision};
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use std::io::Write;

/// One in-memory record associated with its bound receiving instance. No
/// history, identifiers or authority are persisted outside the fixture.
pub struct AttemptHistory<'receiver, 'scope> {
    receiver: Receiver<'receiver, 'scope>,
    recorded: Option<DeliveryReport>,
}

impl<'receiver, 'scope> AttemptHistory<'receiver, 'scope> {
    /// Start an empty attempt around one fixture receiver.
    pub fn for_fixture(receiver: Receiver<'receiver, 'scope>) -> Self {
        Self {
            receiver,
            recorded: None,
        }
    }

    /// Retain the report before handing the coarse receipt to the host. A
    /// second submission cannot rerun the effect. Use replay to read the
    /// original receipt after any response loss.
    pub fn record(
        &mut self,
        delivery: Delivery<'_, '_>,
        policy: &Policy,
        revision: u64,
    ) -> Option<PublicReceipt> {
        if self.recorded.is_some() {
            return None;
        }
        let report = self.receiver.receive_report(delivery, policy, revision);
        let receipt = report.receipt;
        self.recorded = Some(report);
        Some(receipt)
    }

    /// Read the original coarse receipt for the exact endpoint and current
    /// policy. An unauthorized or absent record yields the same empty result.
    pub fn replay(
        &self,
        endpoint: &Endpoint,
        policy: &Policy,
        revision: u64,
    ) -> Option<PublicReceipt> {
        if !std::ptr::eq(self.receiver.endpoint, endpoint) || !self.is_current(policy, revision) {
            return None;
        }
        self.recorded.as_ref().map(|report| report.receipt)
    }

    /// Read the original cause using the bound authority's current grant.
    /// No diagnostic is released for a foreign grant or changed policy.
    pub fn operator_diagnostic(
        &self,
        grant: &Grant<'_, '_>,
        policy: &Policy,
        revision: u64,
    ) -> Option<&Result<(), DeliveryRefusal>> {
        if !std::ptr::eq(&self.receiver.authority.authority, grant.0)
            || !self.is_current(policy, revision)
        {
            return None;
        }
        self.recorded.as_ref().map(|report| &report.diagnostic)
    }

    /// Write the retained outcome to caller-authorized operator outputs.
    /// Empty history or a refused read writes nothing. The two sink failures
    /// are independent and reporting leaves the receipt and effect unchanged.
    #[must_use]
    pub fn write_operator_diagnostics(
        &self,
        grant: &Grant<'_, '_>,
        policy: &Policy,
        revision: u64,
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> Option<ToolWriteDiagnosticErrors> {
        self.write_operator_diagnostics_with_headers(
            grant,
            policy,
            revision,
            ("INFO biba-attempt-history", "WARN biba-attempt-history"),
            journal,
            console,
        )
    }

    /// Keep the calling boundary's fixed journal labels after authorizing
    /// the history read. The console uses the same fixed outcome codes.
    pub(super) fn write_operator_diagnostics_with_headers(
        &self,
        grant: &Grant<'_, '_>,
        policy: &Policy,
        revision: u64,
        (recorded, refused): (&'static str, &'static str),
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> Option<ToolWriteDiagnosticErrors> {
        let diagnostic = self.operator_diagnostic(grant, policy, revision)?;
        Some(match diagnostic {
            Ok(()) => {
                write_tool_diagnostics(recorded, "delivery-recorded-in-fixture", journal, console)
            }
            Err(refusal) => write_tool_diagnostics(refused, refusal, journal, console),
        })
    }

    /// Observe the receiver effect through this trusted fixture handle.
    pub fn decisions(&self) -> &[ReviewDecision] {
        self.receiver.decisions()
    }

    /// Use the same fixed scope and current domain policy for both readers.
    fn is_current(&self, policy: &Policy, revision: u64) -> bool {
        let scope = &self.receiver.authority.authority;
        revision == scope.revision
            && self.receiver.endpoint.name == scope.recipient
            && scope
                .domain
                .check_output(policy, revision, Some(scope.domain.output_classification()))
                .is_ok()
    }
}
