//! Logical receipt slots for a single in-memory fixture channel.

use super::observation::PublicReceipt;
use std::time::Duration;

/// An invalid schedule, temporal ordering or unavailable single slot.
#[derive(Debug, PartialEq, Eq)]
pub enum CadenceRefusal {
    ZeroPeriod,
    RegressedTime,
    Busy,
}

/// An observation of the newest logical slot. Older unobserved slots
/// are explicitly counted and are not replayed.
#[derive(Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: u128,
    pub skipped: u128,
    pub receipt: Option<PublicReceipt>,
}

/// One pending receipt and an explicit monotonic schedule. The host supplies
/// its time observations. This model does not sleep or schedule a process.
pub struct Cadence {
    origin: Duration,
    period_nanos: u128,
    last_time: Duration,
    last_slot: u128,
    pending: Option<(u128, PublicReceipt)>,
}

impl Cadence {
    /// Set the origin and positive period. The first slot falls one period
    /// after origin. There are no default policies.
    pub fn new(origin: Duration, period: Duration) -> Result<Self, CadenceRefusal> {
        if period.is_zero() {
            return Err(CadenceRefusal::ZeroPeriod);
        }
        Ok(Self {
            origin,
            period_nanos: period.as_nanos(),
            last_time: origin,
            last_slot: 0,
            pending: None,
        })
    }

    /// Enqueue for the slot strictly after this observation. Reject a second
    /// queued receipt without discarding the first.
    pub fn enqueue(&mut self, now: Duration, receipt: PublicReceipt) -> Result<(), CadenceRefusal> {
        let slot = self.slot_at(now)?;
        if self.pending.is_some() {
            return Err(CadenceRefusal::Busy);
        }
        self.pending = Some((slot + 1, receipt));
        self.last_time = now;
        Ok(())
    }

    /// Observe only the latest elapsed slot. Empty slots are recorded, and a
    /// repeated observation of the same slot cannot produce another receipt.
    pub fn advance(&mut self, now: Duration) -> Result<Option<Slot>, CadenceRefusal> {
        let slot = self.slot_at(now)?;
        self.last_time = now;
        if slot == self.last_slot {
            return Ok(None);
        }
        let skipped = slot - self.last_slot - 1;
        self.last_slot = slot;
        let receipt = self
            .pending
            .take_if(|(eligible, _)| *eligible <= slot)
            .map(|(_, receipt)| receipt);
        Ok(Some(Slot {
            index: slot,
            skipped,
            receipt,
        }))
    }

    /// Drop the pending receipt before its logical publication. This cannot
    /// undo observations already returned.
    pub fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// Translate a caller time without changing state on invalid input.
    fn slot_at(&self, now: Duration) -> Result<u128, CadenceRefusal> {
        if now < self.last_time {
            return Err(CadenceRefusal::RegressedTime);
        }
        Ok((now - self.origin).as_nanos() / self.period_nanos)
    }
}
