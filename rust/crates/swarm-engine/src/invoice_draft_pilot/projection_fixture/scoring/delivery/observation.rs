//! Closed acknowledgement and trusted observations for the in-memory fixture.

use super::{Delivery, DeliveryRefusal, Policy, Receiver};
use std::time::Duration;

/// The acknowledgement discloses only whether the fixture effect was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicReceipt {
    Recorded,
    Unavailable,
}

impl PublicReceipt {
    /// Encode the two public states with equal representation length. The
    /// value contains no identifiers, detailed status or timing metadata.
    pub fn encode(self) -> [u8; 1] {
        match self {
            Self::Recorded => *b"1",
            Self::Unavailable => *b"0",
        }
    }
}

/// Internal result for the trusted fixture host. Publication uses the
/// distinct PublicReceipt value.
pub struct DeliveryReport {
    pub receipt: PublicReceipt,
    pub diagnostic: Result<(), DeliveryRefusal>,
}

impl Receiver<'_, '_> {
    /// Perform the same receiving operation, separating the public result
    /// from the diagnostic held by the trusted fixture host.
    pub fn receive_report(
        &mut self,
        delivery: Delivery<'_, '_>,
        policy: &Policy,
        revision: u64,
    ) -> DeliveryReport {
        let diagnostic = self.receive(delivery, policy, revision);
        let receipt = if diagnostic.is_ok() {
            PublicReceipt::Recorded
        } else {
            PublicReceipt::Unavailable
        };
        DeliveryReport {
            receipt,
            diagnostic,
        }
    }
}

/// An observation supplied by the fixture monitor after a declared sampling
/// interval. Missing within a complete interval differs from a lost sample.
#[derive(Debug, PartialEq, Eq)]
pub enum Observation {
    Completed {
        receipt: PublicReceipt,
        size_bytes: usize,
        elapsed: Duration,
    },
    Missing {
        observed_for: Duration,
    },
    Incomplete,
}

impl Observation {
    /// Record the public representation and elapsed duration reported by the
    /// observer. This method does no waiting and implies no latency guarantee.
    pub fn completed(receipt: PublicReceipt, elapsed: Duration) -> Self {
        Self::Completed {
            receipt,
            size_bytes: receipt.encode().len(),
            elapsed,
        }
    }
}
