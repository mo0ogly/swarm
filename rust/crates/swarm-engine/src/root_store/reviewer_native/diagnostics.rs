//! Safe observations in the producer's existing mission journal.
use super::{
    store::Job,
    transaction::{self, Change},
};
use crate::{RootStore, RootStoreError as E};
use serde::Serialize;
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

/// Collected safe observation failures, separate from CLI and provider streams.
pub(super) type Failures = RefCell<Vec<&'static str>>;

/// Numeric observations only. Missing values were not measured. A null limit
/// in a populated limit set denotes the existing unlimited setting.
#[derive(Default, Serialize)]
pub(in crate::root_store) struct Sizes {
    pub source_bytes: Option<usize>,
    pub source_count: Option<usize>,
    pub prompt_bytes: Option<usize>,
    pub effective_file_limit: Option<usize>,
    limits: Option<Limits>,
}

#[derive(Serialize)]
struct Limits {
    source_count: Option<usize>,
    source_bytes: Option<usize>,
    prompt_bytes: Option<usize>,
    deliveries: Option<usize>,
}

impl Sizes {
    /// Preserve the effective configured caps without interpreting absent limits
    /// as measurements or changing the byte checks.
    pub(in crate::root_store) fn limits(
        &mut self,
        files: Option<usize>,
        sources: Option<usize>,
        prompt: Option<usize>,
        deliveries: Option<usize>,
    ) {
        self.limits = Some(Limits {
            source_count: files,
            source_bytes: sources,
            prompt_bytes: prompt,
            deliveries,
        });
    }
}

/// Scope taken exclusively from the authenticated producer evidence already
/// verified by the review snapshot. No caller supplied filename or event text.
struct Scope {
    agent: String,
    work: String,
    revision: i64,
    producer_attempt: String,
    cap: Option<i64>,
}

/// Collect preflight observations without any SQL writes while the review
/// transaction is live. Logging occurs after commit or rollback.
#[derive(Default)]
pub(super) struct Preflight {
    scope: Option<Scope>,
    policy_unavailable: bool,
    pub sizes: Sizes,
    ended: Option<(Instant, u128, Option<&'static str>)>,
    last_phase: Cell<Option<&'static str>>,
}

impl Preflight {
    /// Bind to a verified producer before context assembly. If the log policy
    /// cannot be read, omit the event and let the business path report its cause.
    pub(super) fn bind(
        &mut self,
        preview: &crate::TaskReviewPreview,
        settings: &crate::EngineSettingsDocument,
    ) {
        match settings.values.agent_execution_policy() {
            Ok(policy) => {
                self.scope = Some(Scope {
                    agent: preview.producer_agent_id.clone(),
                    work: preview.work_id.clone(),
                    revision: preview.work_revision,
                    producer_attempt: preview.attempt_id.clone(),
                    cap: policy.log_message_max_bytes.0.map(|v| v.0),
                })
            }
            Err(_) => self.policy_unavailable = true,
        }
    }

    /// Record only the elapsed time and stable code, leaving the original result
    /// and error tree with the business caller.
    pub(super) fn finish<T>(&mut self, start: Instant, result: &Result<T, E>) {
        let ended = Instant::now();
        self.ended = Some((
            ended,
            ended.duration_since(start).as_millis(),
            result.as_ref().err().map(|error| match error {
                E::Context(error) => error.reason(),
                _ => error.code(),
            }),
        ));
    }

    /// Return the observed end of preflight for reservation timing.
    pub(super) fn ended_at(&self) -> Option<Instant> {
        self.ended.map(|(ended, _, _)| ended)
    }

    /// Join the safe events on the digest of the decoded request intent, scoped
    /// separately by the verified producer agent. Replay creates no new event.
    pub(super) fn attempt<'a>(
        &'a self,
        correlation: &'a str,
        failures: &'a Failures,
    ) -> Option<Attempt<'a>> {
        Some(Attempt {
            scope: self.scope.as_ref()?,
            last_phase: &self.last_phase,
            correlation,
            failures,
            resume: None,
        })
    }

    /// Emit one completed preflight observation. Return its outcome so a
    /// preflight refusal is never also reported as a failed reservation.
    pub(super) fn emit(&self, root: &RootStore, correlation: &str, failures: &Failures) -> bool {
        if self.policy_unavailable {
            failures
                .borrow_mut()
                .push("review-diagnostic-policy-unavailable");
        }
        let (Some(attempt), Some((_, duration, cause))) =
            (self.attempt(correlation, failures), self.ended)
        else {
            return false;
        };
        attempt.emit_elapsed(root, "preflight", duration, cause, &self.sizes);
        cause.is_none()
    }
}

impl Preflight {
    /// Record the terminal result after the controller releases its sources.
    /// Without a verified producer scope no mission journal is written. Exact
    /// replay has no preflight and creates no summary; the sink deduplicates
    /// repeated identical outcomes without changing business state.
    pub(super) fn summarize(
        &self,
        root: &RootStore,
        correlation: &str,
        failures: &Failures,
        started: Instant,
        automatic: bool,
        result: &Result<super::TaskReviewOutcome, E>,
    ) {
        let Some(attempt) = self.attempt(correlation, failures) else {
            return;
        };
        let version = match crate::binary_version() {
            Ok(value) => Some(value),
            Err(_) => {
                failures
                    .borrow_mut()
                    .push("review-diagnostic-build-identity");
                None
            }
        };
        let success = result.as_ref().ok();
        let recorded_revision = match result {
            Ok(value) => Some(value.work.revision),
            Err(error) => error.recorded_work().map(|(_, revision)| revision),
        };
        attempt.emit(
            root,
            "summary",
            started,
            result.as_ref().err().map(primary_code),
            serde_json::json!({
                "last_phase": self.last_phase.get(),
                "automatic": automatic,
                "review_id": success.map(|value| &value.review_id),
                "review_recorded": success.map(|value| value.review_recorded),
                "verdict_applicable": success.map(|value| value.verdict_applicable),
                "task_accepted": success.map(|value| value.task_accepted),
                "recorded_revision": recorded_revision,
                "source_count": self.sizes.source_count,
                "source_bytes": self.sizes.source_bytes,
                "prompt_bytes": self.sizes.prompt_bytes,
                "build": version,
            }),
        );
    }
}

/// Project the primary stable code through recorded state and compound cleanup
/// wrappers. The business error separately retains the full typed cause graph.
fn primary_code(mut error: &E) -> &'static str {
    loop {
        match error {
            E::WorkRecorded { primary, .. }
            | E::Cleanup {
                primary: Some(primary),
                ..
            } => {
                error = primary;
            }
            E::Context(context) => return context.reason(),
            _ => return error.code(),
        }
    }
}

/// Restricted writer for one exact intent in an already bound mission scope.
pub(super) struct Attempt<'a> {
    scope: &'a Scope,
    last_phase: &'a Cell<Option<&'static str>>,
    correlation: &'a str,
    failures: &'a Failures,
    /// Recovery computed by the caller for this event; otherwise the table
    /// of known causes ([`recovery`]) applies.
    resume: Option<&'static str>,
}

#[derive(Serialize)]
struct Event<'a, T> {
    review_attempt: &'a str,
    phase: &'static str,
    cause: Option<&'static str>,
    component: &'static str,
    family: &'static str,
    operation: &'static str,
    level: &'static str,
    outcome: &'static str,
    work_revision: i64,
    producer_attempt: &'a str,
    elapsed_ms: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    resume: Option<&'static str>,
    facts: T,
}

/// Preserve a JSON writer cause internally while exposing a stable sink code.
fn encoding(error: serde_json::Error) -> E {
    E::Launch(Box::new(crate::AgentLaunchError::caused(
        "review-diagnostic-encode",
        error,
    )))
}

/// Project known preparation/recovery conditions. Unknown causes deliberately
/// supply no recovery instruction and never authorize a retry.
fn recovery(code: &str) -> Option<&'static str> {
    match code {
        "review-context-bytes-exceeded"
        | "review-source-bytes-exceeded"
        | "review-context-files-exceeded"
        | "review-delivery-files-exceeded"
        | "source-exceeds-configured-cap" => Some("resolve-effective-review-limit"),
        "review-call-budget-exhausted" => Some("review-call-budget-availability"),
        "review-job-active" | "review-running-state-requires-reconciliation" => {
            Some("reconcile-current-review")
        }
        "review-awaits-managed-publication" => Some("publish-reviewed-task"),
        _ => None,
    }
}

impl Attempt<'_> {
    /// Append a phase using a monotonic start and already projected facts. This
    /// observation cannot replace the authoritative review result.
    pub(super) fn emit<T: Serialize>(
        &self,
        root: &RootStore,
        phase: &'static str,
        start: Instant,
        cause: Option<&'static str>,
        facts: T,
    ) {
        self.emit_elapsed(root, phase, start.elapsed().as_millis(), cause, facts);
    }

    /// Use the existing exact agent-log emitter and transaction. Check current
    /// agent ownership and suppress phase duplicates under the same write lock.
    /// Never truncate structured data or modify review/customer state on error.
    fn emit_elapsed<T: Serialize>(
        &self,
        root: &RootStore,
        phase: &'static str,
        elapsed_ms: u128,
        cause: Option<&'static str>,
        facts: T,
    ) {
        let severity_phase = if phase == "summary" {
            self.last_phase.get().unwrap_or(phase)
        } else {
            self.last_phase.set(Some(phase));
            phase
        };
        let (level, outcome) = match (severity_phase, cause) {
            (_, None) => ("info", "observed"),
            ("preflight" | "reservation" | "reply" | SELECTOR_HOLD | SELECTOR_AWAIT, Some(_)) => ("warn", "refused"),
            // A completed retirement, not a refusal: Warn because a verdict
            // intention ended without its verdict.
            (INTENT_COMPLETED_STALE, Some(_)) => ("warn", "observed"),
            (_, Some(_)) => ("error", "failed"),
        };
        let event = Event {
            review_attempt: self.correlation,
            phase,
            cause,
            component: "swarm-engine",
            family: "review",
            operation: "task-review",
            level,
            outcome,
            work_revision: self.scope.revision,
            producer_attempt: &self.scope.producer_attempt,
            elapsed_ms,
            resume: self.resume.or_else(|| cause.and_then(recovery)),
            facts,
        };
        let result = (|| {
            let message = serde_json::to_string(&event).map_err(encoding)?;
            if self
                .scope
                .cap
                .is_some_and(|cap| i64::try_from(message.len()).map_or(true, |length| length > cap))
            {
                return Err(E::Refused("review-diagnostic-log-cap"));
            }
            let cause_json = serde_json::to_string(&cause).map_err(encoding)?;
            let prefix = format!(
                "{{\"review_attempt\":\"{}\",\"phase\":\"{}\",\"cause\":{},",
                self.correlation, phase, cause_json,
            );
            let at = crate::system_timestamp().map_err(E::Runtime)?;
            crate::root_store::material_path::with_material_operation(root, || {
                transaction::apply(root, |tx| {
                    let agent = crate::read_agent(tx, &self.scope.agent).map_err(E::Agent)?;
                    crate::agent_store::verify_agent_ownership(tx, &agent).map_err(E::Agent)?;
                    if agent.work_id != self.scope.work {
                        return Err(E::Refused("review-diagnostic-scope-changed"));
                    }
                    let seen: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM main.agent_logs WHERE agent_id=?1 AND kind IN ('review-info','review-warn','review-error') AND substr(message,1,length(?2))=?2)",
                    rusqlite::params![self.scope.agent,prefix], |row| row.get(0),
                ).map_err(E::Sql)?;
                    if seen {
                        return Ok(Change::Observe(()));
                    }
                    let kind = match level {
                        "info" => "review-info",
                        "warn" => "review-warn",
                        _ => "review-error",
                    };
                    crate::agent_execution_store::insert_log(
                        tx,
                        &self.scope.agent,
                        &at,
                        kind,
                        &message,
                    )
                    .map_err(|error| E::Launch(Box::new(error)))?;
                    Ok(Change::Mutate(()))
                })
            })
        })();
        if let Err(error) = result {
            self.failures.borrow_mut().push(error.code());
        }
    }
}

/// Phase of the one event recording that the automatic selector passed over
/// a retained running review. Event vocabulary, not operator policy.
const SELECTOR_PASS: &str = "selector-pass";
/// Phase of the one event recording that the automatic selector stopped on a
/// retained running review that requires explicit reconciliation.
const SELECTOR_HOLD: &str = "selector-hold";
/// Phase of the one event recording that the automatic selector itself starts
/// the reconciliation of a retained review whose owner has departed (v55 mode).
const SELECTOR_RECONCILE: &str = "selector-reconcile";
/// Phase of the one event recording that the automatic selector opens no new
/// review because this favourable managed opinion still awaits publication.
const SELECTOR_AWAIT: &str = "selector-await";

/// Record the automatic selector's decision about one retained running review
/// in its producer's mission journal, through the same restricted emitter as
/// the review's own phases.
///
/// `job` is the retained review's ledger row: its producer agent, Work,
/// revision and attempt form the scope, and its request digest is the
/// correlation, so the event joins that review's earlier events. `cause` is
/// `None` when the review was passed over (Info) and the stable refusal code
/// when the selector stopped on it (Warn, with the known recovery). Facts name
/// only the engine review id and task id. The emitter deduplicates on
/// (correlation, phase, cause): a watch that meets the same review at every
/// cycle writes one event per decision, not one per cycle.
///
/// Never changes the decision. An unreadable log policy, a changed agent
/// scope, the size cap or any sink error is pushed to `failures` as a stable
/// code and nothing is written; a failed write is attempted again at the next
/// selection because no event marks it as seen.
///
/// `resume` is the recovery computed for this review by `wait_status`; `None`
/// keeps the table's default. The deduplication ignores it: a review already
/// journaled as held is not journaled again when only its recovery changes.
pub(super) fn selector(root: &RootStore, job: &Job, cause: Option<&'static str>, resume: Option<&'static str>, failures: &Failures) {
    let phase = if cause.is_none() { SELECTOR_PASS } else { SELECTOR_HOLD };
    selector_event(root, job, phase, cause, resume, serde_json::json!({
        "review_id": job.id, "task_id": job.task_id,
        "passed_over": cause.is_none(), "reconciliation_required": true,
    }), failures);
}

/// Record, once, that the automatic selector starts reconciling this retained
/// review itself because the saved mode allows it and its owner has departed.
/// Same scope, correlation, deduplication and failure handling as
/// [`selector`]; Info, no cause. The reconciliation's own outcome is reported
/// by its publication events, not by this one.
pub(super) fn selector_reconcile(root: &RootStore, job: &Job, failures: &Failures) {
    selector_event(root, job, SELECTOR_RECONCILE, None, None, serde_json::json!({
        "review_id": job.id, "task_id": job.task_id,
        "passed_over": false, "reconciliation_required": true, "reconciliation_started": true,
    }), failures);
}

/// Record, once, that the automatic selector opens no new review because the
/// favourable opinion of `job` (a recorded, still publishable managed review)
/// awaits its publication. Warn, with the stable cause and its recovery
/// (`publish-reviewed-task`), in the scope of that review so it joins its
/// earlier events. Same deduplication and failure handling as [`selector`]:
/// one event per decision, never one per pass; it changes no decision.
pub(super) fn selector_await(root: &RootStore, job: &Job, cause: &'static str, failures: &Failures) {
    selector_event(root, job, SELECTOR_AWAIT, Some(cause), None, serde_json::json!({
        "review_id": job.id, "task_id": job.task_id,
        "passed_over": false, "reconciliation_required": false, "publication_awaited": true,
    }), failures);
}

/// Phase of the one event recording that a committed verdict intention was
/// completed by the stale retirement instead of its verdict.
const INTENT_COMPLETED_STALE: &str = "intent-completed-stale";
/// Stable cause of that event: the verdict it had engaged was not published.
const VERDICT_NOT_PUBLISHED: &str = "review-verdict-intention-retired-stale";

/// Record, once, that the stale retirement of `job` finalized a publication
/// intention committed for a verdict: Warn, stable cause, facts limited to the
/// engine review, task and intention identifiers. Written after the
/// retirement's transaction committed, through the same restricted emitter,
/// scope and deduplication as the selector events; a failed write is pushed to
/// `failures` and changes nothing. The durable trace does not depend on it:
/// the final register row keeps the verdict mode beside a refused job. The
/// caller observes the engaged verdict before the retirement and outside its
/// transaction, so under a concurrent change this event may be missing or
/// superfluous; it is a diagnostic, never the record. Outcome `observed`: the
/// retirement succeeded, the cause names what did not happen.
pub(super) fn intent_completed_stale(root: &RootStore, job: &Job, intent: &str, failures: &Failures) {
    selector_event(root, job, INTENT_COMPLETED_STALE, Some(VERDICT_NOT_PUBLISHED), None, serde_json::json!({
        "review_id": job.id, "task_id": job.task_id, "intent_id": intent,
        "intent_mode": "verdict", "completed_as": "stale-original", "verdict_published": false,
    }), failures);
}

/// Shared emitter of the selector's events about one retained review.
fn selector_event(root: &RootStore, job: &Job, phase: &'static str, cause: Option<&'static str>, resume: Option<&'static str>, facts: serde_json::Value, failures: &Failures) {
    let cap = match root.settings().and_then(|settings| {
        settings.values.agent_execution_policy().map_err(|_| E::Refused("review-diagnostic-policy-unavailable"))
    }) {
        Ok(policy) => policy.log_message_max_bytes.0.map(|v| v.0),
        Err(_) => {
            failures.borrow_mut().push("review-diagnostic-policy-unavailable");
            return;
        }
    };
    let scope = Scope {
        agent: job.producer_id.clone(),
        work: job.work_id.clone(),
        revision: job.work_revision,
        producer_attempt: job.attempt_id.clone(),
        cap,
    };
    let last_phase = Cell::new(None);
    let attempt = Attempt { scope: &scope, last_phase: &last_phase, correlation: &job.request_sha256, failures, resume };
    attempt.emit_elapsed(root, phase, 0, cause, facts);
}

/// Reservation fields from the committed Work and job, with no provider or
/// account identifiers. The review id is engine-generated.
pub(super) fn reservation(job: &Job, work: &crate::Work) -> impl Serialize {
    let reviewer = work
        .planning
        .as_deref()
        .and_then(|planning| planning.reviewer.as_deref());
    serde_json::json!({
        "review_id": job.id, "recorded_revision": work.revision,
        "calls": reviewer.map(|value| value.calls), "max_calls": reviewer.map(|value| value.max_calls),
    })
}

/// The helper's wire code is untrusted text at the parent boundary. Only match
/// exact stable codes with a known origin in the review gate.
pub(super) fn gate_cause(code: &str) -> Option<&'static str> {
    Some(match code {
        "review-gate-child-changed" => "review-gate-child-changed",
        "review-gate-peer-user-changed" => "review-gate-peer-user-changed",
        "review-gate-identity-or-permission" => "review-gate-identity-or-permission",
        "review-gate-parent-changed" => "review-gate-parent-changed",
        "review-gate-release-invalid" => "review-gate-release-invalid",
        "biba-landlock-unavailable" => "biba-landlock-unavailable",
        "biba-ruleset" => "biba-ruleset",
        "biba-workspace-instance-changed" => "biba-workspace-instance-changed",
        "biba-workspace-overlaps-private-root" => "biba-workspace-overlaps-private-root",
        _ => return None,
    })
}
