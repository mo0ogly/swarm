//! Ownership boundary for a one-shot, in-memory delivery session.

use super::history::AttemptHistory;
use super::observation::PublicReceipt;
use super::{Delivery, Policy, Receiver};

/// Failure to open a new fixture session with an already used receiver.
#[derive(Debug, PartialEq, Eq)]
pub struct ReceiverAlreadyUsed;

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
    /// Borrow the history for the same existing read authorization checks.
    /// The caller cannot obtain a mutable reference to rerun delivery.
    pub fn history(&self) -> &AttemptHistory<'receiver, 'scope> {
        &self.history
    }
}
