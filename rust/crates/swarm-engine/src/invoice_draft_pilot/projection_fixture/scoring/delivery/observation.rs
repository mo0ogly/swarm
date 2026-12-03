//! Closed acknowledgement and trusted observations for the in-memory fixture.

use super::{Delivery, DeliveryRefusal, Policy, Receiver};
use std::{error::Error, fmt, time::Duration};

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

/// A malformed public receipt. Formatting never includes received bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidReceiptEncoding;

impl fmt::Display for InvalidReceiptEncoding {
    /// Return the fixed diagnostic for any invalid public receipt encoding.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("delivery-receipt-invalid")
    }
}

impl Error for InvalidReceiptEncoding {}

impl TryFrom<&[u8]> for PublicReceipt {
    type Error = InvalidReceiptEncoding;

    /// Decode exactly one of the two public bytes. Reject other lengths and
    /// values uniformly. A decoded receipt does not authenticate its sender.
    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        match bytes {
            [b'1'] => Ok(Self::Recorded),
            [b'0'] => Ok(Self::Unavailable),
            _ => Err(InvalidReceiptEncoding),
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
    /// Record a completed observation only for a valid received receipt.
    /// Elapsed time is supplied by the monitor. A decoding error is distinct
    /// from no message or a lost sample and confers no delivery assurance.
    pub fn from_wire(bytes: &[u8], elapsed: Duration) -> Result<Self, InvalidReceiptEncoding> {
        let receipt = PublicReceipt::try_from(bytes)?;
        Ok(Self::completed(receipt, elapsed))
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_receipt_decodes_only_the_two_one_byte_encodings() {
        for receipt in [PublicReceipt::Recorded, PublicReceipt::Unavailable] {
            assert_eq!(
                PublicReceipt::try_from(receipt.encode().as_slice()),
                Ok(receipt)
            );
        }
        for byte in 0..=u8::MAX {
            if matches!(byte, b'0' | b'1') {
                continue;
            }
            assert_eq!(
                PublicReceipt::try_from([byte].as_slice()),
                Err(InvalidReceiptEncoding)
            );
        }
        for bytes in [&b""[..], b"10", b"1\n", b"0\0"] {
            let error = PublicReceipt::try_from(bytes).unwrap_err();
            assert_eq!(error.to_string(), "delivery-receipt-invalid");
        }
    }

    #[test]
    fn wire_observation_requires_a_valid_receipt() {
        let elapsed = Duration::from_millis(17);
        for (bytes, receipt) in [
            (&b"1"[..], PublicReceipt::Recorded),
            (&b"0"[..], PublicReceipt::Unavailable),
        ] {
            assert_eq!(
                Observation::from_wire(bytes, elapsed),
                Ok(Observation::Completed {
                    receipt,
                    size_bytes: 1,
                    elapsed
                }),
            );
        }
        assert_eq!(
            Observation::from_wire(b"", elapsed),
            Err(InvalidReceiptEncoding)
        );
    }
}
