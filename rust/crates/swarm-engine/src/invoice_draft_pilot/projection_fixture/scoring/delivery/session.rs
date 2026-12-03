//! Ownership boundary for a one-shot, in-memory delivery session.

use super::history::AttemptHistory;
use super::observation::PublicReceipt;
use super::{Delivery, Grant, Policy, Receiver};
pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use std::{error::Error, fmt, io};

/// Failure to open a new fixture session with an already used receiver.
#[derive(Debug, PartialEq, Eq)]
pub struct ReceiverAlreadyUsed;

impl fmt::Display for ReceiverAlreadyUsed {
    /// Return the fixed diagnostic without identifying the receiver.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("delivery-session-receiver-already-used")
    }
}

impl Error for ReceiverAlreadyUsed {}

impl ReceiverAlreadyUsed {
    /// Report a refused open to a journal and console authorized to know
    /// that the receiver had already recorded an effect. Failures of the
    /// two sinks are returned independently. This does not open a session,
    /// publish a receipt, retry, or change any history.
    pub fn write_operator_diagnostics(
        &self,
        journal: &mut impl io::Write,
        console: &mut impl io::Write,
    ) -> ToolWriteDiagnosticErrors {
        write_tool_diagnostics("WARN biba-session-open", self, journal, console)
    }
}

/// A single pending delivery. Closing or running the session consumes it.
pub struct ActiveSession<'receiver, 'scope, 'approval> {
    history: AttemptHistory<'receiver, 'scope>,
    pending: Delivery<'approval, 'scope>,
}

/// Only reconciliation survives session closure. This value contains neither
/// the pending delivery nor an interface for executing the receiver again.
pub struct ClosedSession<'receiver, 'scope> {
    history: AttemptHistory<'receiver, 'scope>,
}

impl<'receiver, 'scope, 'approval> ActiveSession<'receiver, 'scope, 'approval> {
    /// Start with a new receiver, transferring ownership of one pending
    /// delivery. An existing effect prevents reuse as a fresh session.
    pub fn open(
        receiver: Receiver<'receiver, 'scope>,
        pending: Delivery<'approval, 'scope>,
    ) -> Result<Self, ReceiverAlreadyUsed> {
        if !receiver.decisions().is_empty() {
            return Err(ReceiverAlreadyUsed);
        }
        Ok(Self {
            history: AttemptHistory::for_fixture(receiver),
            pending,
        })
    }

    /// Abandon the pending delivery. Only the empty history survives.
    pub fn abort(self) -> ClosedSession<'receiver, 'scope> {
        ClosedSession {
            history: self.history,
        }
    }

    /// Consume the session and perform its one pending delivery. An admitted
    /// or refused receipt remains in the history. The caller must reconcile
    /// through the closed session if it loses the returned receipt.
    pub fn finish(
        self,
        policy: &Policy,
        revision: u64,
    ) -> (ClosedSession<'receiver, 'scope>, Option<PublicReceipt>) {
        let Self {
            mut history,
            pending,
        } = self;
        let receipt = history.record(pending, policy, revision);
        (ClosedSession { history }, receipt)
    }
}

impl<'receiver, 'scope> ClosedSession<'receiver, 'scope> {
    /// Write a closed session's recorded outcome to authorized operator streams.
    /// The same current grant and policy as the history reader are required.
    /// An absent or inaccessible record returns None and writes nothing.
    /// A reported result is only an in-memory observation. Reporting never
    /// calls the receiver or changes its history. Each sink error is returned.
    #[must_use]
    pub fn write_operator_diagnostics(
        &self,
        grant: &Grant<'_, '_>,
        policy: &Policy,
        revision: u64,
        journal: &mut impl std::io::Write,
        console: &mut impl std::io::Write,
    ) -> Option<ToolWriteDiagnosticErrors> {
        let diagnostic = self.history.operator_diagnostic(grant, policy, revision)?;
        Some(match diagnostic {
            Ok(()) => write_tool_diagnostics(
                "INFO biba-closed-session",
                "delivery-recorded-in-fixture",
                journal,
                console,
            ),
            Err(refusal) => {
                write_tool_diagnostics("WARN biba-closed-session", refusal, journal, console)
            }
        })
    }

    /// Borrow the history for the same existing read authorization checks.
    /// The caller cannot obtain a mutable reference to rerun delivery.
    pub fn history(&self) -> &AttemptHistory<'receiver, 'scope> {
        &self.history
    }
}
