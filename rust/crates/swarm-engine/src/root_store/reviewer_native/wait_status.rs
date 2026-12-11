//! Read-only description of what the review role of a mission is waiting for.
//!
//! One source for the selector's journal event, the conductor's announcement,
//! the CLI and the task card: the state of each retained review, the stable
//! cause of the wait and the recovery that can actually succeed. Nothing here
//! grants, writes, journals or probes more than the automatic selector does.
use super::{guard, journal, progress, store};
use crate::root_store::{RootStore, RootStoreError as E};
use serde::Serialize;

/// Refusal of the automatic selector, or of a claim, while a running review
/// must be reconciled first. Protocol vocabulary shared with the conductor.
pub const REVIEW_HOLD: &str = "review-running-state-requires-reconciliation";
/// Refusal of the automatic selector while a still publishable favourable
/// managed opinion awaits its publication.
pub const REVIEW_AWAITED: &str = "review-awaits-managed-publication";
/// Recovery: publish the reviewed task (`task publish`).
pub const RECOVERY_PUBLISH: &str = "publish-reviewed-task";
/// Recovery: apply the recorded original (`task review-reconcile`).
pub const RECOVERY_RECONCILE: &str = "reconcile-current-review";
/// Recovery: retire the review as stale (`task review-retire-stale`).
pub const RECOVERY_RETIRE_STALE: &str = "retire-stale-review";
/// Recovery: retire a claim that never started (`task review-retire-unstarted`).
pub const RECOVERY_RETIRE_UNSTARTED: &str = "retire-unstarted-review";
/// Recovery: none for the operator yet; the review's owner is not confirmed gone.
pub const RECOVERY_WAIT_OWNER: &str = "wait-for-review-owner";
/// Every recovery code this module can announce, for label coverage tests.
pub const RECOVERIES: [&str; 5] = [
    RECOVERY_PUBLISH,
    RECOVERY_RECONCILE,
    RECOVERY_RETIRE_STALE,
    RECOVERY_RETIRE_UNSTARTED,
    RECOVERY_WAIT_OWNER,
];

/// Progress register of a retained review, as an operator fact.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Register {
    /// The job predates the register: nothing is proven about its publication.
    Historical,
    AwaitingOriginal,
    Ready,
    Committed,
    Final,
}
impl Register {
    fn text(self) -> &'static str {
        match self {
            Register::Historical => "historical",
            Register::AwaitingOriginal => "awaiting_original",
            Register::Ready => "ready",
            Register::Committed => "publication_committed",
            Register::Final => "final",
        }
    }
}
/// Local observation of the review's owner process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Owner {
    Departed,
    Present,
    /// Another host, or an observation that failed: never treated as departed.
    Unknown,
}
/// The stored original of the review, as far as it can be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Original {
    /// Absent or unreadable; the two are not told apart here.
    Unavailable,
    Failed,
    Complete,
}

/// Choose the recovery that can succeed for one retained running review.
///
/// Pure decision over observed facts. While the owner is not confirmed
/// departed nothing may be applied or retired. A committed intention is
/// continued in its own mode. Without an original only the unstarted
/// retirement applies. A failed original is archived by the reconciliation
/// whatever the settings. A complete original is a verdict only under the
/// settings revision of its claim; under another revision the verdict would
/// be refused and the stale retirement is the way out.
pub(super) fn recovery(
    register: Register,
    intent_mode: Option<&str>,
    owner: Owner,
    original: Original,
    settings_current: bool,
) -> &'static str {
    if owner != Owner::Departed {
        return RECOVERY_WAIT_OWNER;
    }
    if register == Register::Committed {
        match intent_mode {
            Some("stale-original") => return RECOVERY_RETIRE_STALE,
            Some("unstarted") => return RECOVERY_RETIRE_UNSTARTED,
            Some("failed-original") => return RECOVERY_RECONCILE,
            _ => {}
        }
    }
    match original {
        Original::Unavailable if register == Register::AwaitingOriginal => RECOVERY_RETIRE_UNSTARTED,
        Original::Unavailable | Original::Failed => RECOVERY_RECONCILE,
        Original::Complete if settings_current => RECOVERY_RECONCILE,
        Original::Complete => RECOVERY_RETIRE_STALE,
    }
}

/// One wait of the review role, for display. Engine identifiers and stable
/// codes only: no path, host, process or provider fact.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ReviewWait {
    pub schema_version: i64,
    pub task_id: String,
    pub review_id: String,
    /// `reconciliation` for a retained running review, `publication` for a
    /// favourable opinion awaiting `task publish`.
    pub kind: &'static str,
    /// Progress register state; absent for a publication wait.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub register: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent_mode: Option<String>,
    /// `departed`, `present` or `unknown`; absent for a publication wait.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<&'static str>,
    /// Whether the saved settings revision is still the one of the claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_current: Option<bool>,
    /// Whether the conductor would reconcile this review itself (saved mode).
    pub automatic: bool,
    pub cause: &'static str,
    pub recovery: &'static str,
}

/// Observe one retained running review. Reads the register, the owner
/// process through the existing guard and the stored original; writes nothing.
fn observe(root: &RootStore, job: &store::Job, settings_revision: i64) -> Result<(Register, Option<String>, Owner, Original, bool), E> {
    let (register, intent_mode) = match progress::membership(&root.db, &job.id).map_err(|e| E::Launch(Box::new(e)))? {
        progress::Membership::Historical => (Register::Historical, None),
        progress::Membership::Enrolled(row) => (
            match row.state {
                progress::State::AwaitingOriginal => Register::AwaitingOriginal,
                progress::State::Ready => Register::Ready,
                progress::State::PublicationCommitted => Register::Committed,
                progress::State::Final => Register::Final,
            },
            row.intent_mode,
        ),
    };
    let owner = match guard::departed(job) {
        Ok(()) => Owner::Departed,
        Err(E::Refused("review-guard-owner-still-present")) => Owner::Present,
        Err(_) => Owner::Unknown,
    };
    let original = match journal::read(root, &job.id) {
        Ok((receipt, _)) if receipt.failed => Original::Failed,
        Ok(_) => Original::Complete,
        Err(_) => Original::Unavailable,
    };
    Ok((register, intent_mode, owner, original, settings_revision == job.settings_revision))
}

/// Recovery to announce for a retained running review the selector stops on.
/// Same observation and decision as [`RootStore::review_waits`]. A read
/// failure is returned; the caller keeps its own refusal.
pub(super) fn hold_recovery(root: &RootStore, job: &store::Job) -> Result<&'static str, E> {
    let settings = root.read_settings()?;
    let (register, intent_mode, owner, original, current) = observe(root, job, settings.revision.0)?;
    Ok(recovery(register, intent_mode.as_deref(), owner, original, current))
}

impl RootStore {
    /// Describe what the review role of `work_id` is waiting for.
    ///
    /// One entry per task whose review is running (a retained review to
    /// reconcile, retire or leave to its owner) and one per task whose
    /// favourable managed opinion still awaits its publication. Empty when
    /// the role waits for nothing. Read-only: no claim, journal event,
    /// reconciliation or provider call; the owner observation is the same
    /// local process check the selector performs. The announced recovery is
    /// advice computed from these facts: the operation it names repeats every
    /// guard and may still refuse. A running review without its ledger row is
    /// refused with `review-running-job-ledger-missing`, as the selector does.
    /// Unknown Work, SQL, settings or register errors are returned.
    pub fn review_waits(&self, work_id: &str) -> Result<Vec<ReviewWait>, E> {
        let work = self.read_work(work_id)?;
        let settings = self.read_settings()?;
        let mut waits = Vec::new();
        for task in work.tasks.iter().flatten() {
            let Some(review) = task.independent_review.as_deref() else { continue };
            if review.state == "running" {
                let job = store::job(&self.db, &review.id)
                    .map_err(|e| E::Launch(Box::new(e)))?
                    .ok_or(E::Refused("review-running-job-ledger-missing"))?;
                let (register, intent_mode, owner, original, current) = observe(self, &job, settings.revision.0)?;
                waits.push(ReviewWait {
                    schema_version: 1,
                    task_id: task.id.clone(),
                    review_id: review.id.clone(),
                    kind: "reconciliation",
                    register: Some(register.text()),
                    recovery: recovery(register, intent_mode.as_deref(), owner, original, current),
                    intent_mode,
                    owner: Some(match owner {
                        Owner::Departed => "departed",
                        Owner::Present => "present",
                        Owner::Unknown => "unknown",
                    }),
                    settings_current: Some(current),
                    automatic: self.departed_owner_reconcilable(&job).unwrap_or(false),
                    cause: REVIEW_HOLD,
                });
            } else if crate::planning_scope_context::task_awaits_publishable_managed_review(&work, task) {
                waits.push(ReviewWait {
                    schema_version: 1,
                    task_id: task.id.clone(),
                    review_id: review.id.clone(),
                    kind: "publication",
                    register: None,
                    intent_mode: None,
                    owner: None,
                    settings_current: None,
                    automatic: false,
                    cause: REVIEW_AWAITED,
                    recovery: RECOVERY_PUBLISH,
                });
            }
        }
        Ok(waits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REGISTERS: [Register; 5] = [Register::Historical, Register::AwaitingOriginal, Register::Ready, Register::Committed, Register::Final];
    const ORIGINALS: [Original; 3] = [Original::Unavailable, Original::Failed, Original::Complete];
    const MODES: [Option<&str>; 5] = [None, Some("verdict"), Some("stale-original"), Some("failed-original"), Some("unstarted")];

    /// Whatever else holds, nothing is announced as applicable while the
    /// owner is present or unknown.
    #[test]
    fn no_recovery_is_offered_while_the_owner_is_not_departed() {
        for register in REGISTERS {
            for original in ORIGINALS {
                for mode in MODES {
                    for current in [false, true] {
                        for owner in [Owner::Present, Owner::Unknown] {
                            assert_eq!(recovery(register, mode, owner, original, current), RECOVERY_WAIT_OWNER);
                        }
                    }
                }
            }
        }
    }
    /// Departed owner: the full decision table, and every result is a known code.
    #[test]
    fn departed_owner_recovery_follows_register_original_and_settings() {
        let d = Owner::Departed;
        // A complete original is a verdict only under the settings of its claim.
        for register in [Register::Historical, Register::Ready] {
            assert_eq!(recovery(register, None, d, Original::Complete, true), RECOVERY_RECONCILE);
            assert_eq!(recovery(register, None, d, Original::Complete, false), RECOVERY_RETIRE_STALE);
        }
        // An engaged verdict follows the same rule (ET-07: the stale retirement may complete it).
        assert_eq!(recovery(Register::Committed, Some("verdict"), d, Original::Complete, true), RECOVERY_RECONCILE);
        assert_eq!(recovery(Register::Committed, Some("verdict"), d, Original::Complete, false), RECOVERY_RETIRE_STALE);
        // Any other committed intention is continued in its own mode, whatever the settings.
        for current in [false, true] {
            for original in ORIGINALS {
                assert_eq!(recovery(Register::Committed, Some("stale-original"), d, original, current), RECOVERY_RETIRE_STALE);
                assert_eq!(recovery(Register::Committed, Some("unstarted"), d, original, current), RECOVERY_RETIRE_UNSTARTED);
                assert_eq!(recovery(Register::Committed, Some("failed-original"), d, original, current), RECOVERY_RECONCILE);
            }
            // A failed original is archived by the reconciliation whatever the settings.
            assert_eq!(recovery(Register::Ready, None, d, Original::Failed, current), RECOVERY_RECONCILE);
            // No original yet: only the unstarted retirement applies.
            assert_eq!(recovery(Register::AwaitingOriginal, None, d, Original::Unavailable, current), RECOVERY_RETIRE_UNSTARTED);
        }
        for register in REGISTERS {
            for original in ORIGINALS {
                for mode in MODES {
                    for current in [false, true] {
                        assert!(RECOVERIES.contains(&recovery(register, mode, d, original, current)));
                    }
                }
            }
        }
    }
}
