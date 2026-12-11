//! Normal reviewer orchestration: one private gated process, original, result.
use super::{archive, capture, claim, diagnostics, gate, guard, journal, process, progress, publication, store, transaction::{self, Change}};
use std::time::Instant;
use crate::{
    root_store::{finished, task_validation, RootStore, RootStoreError as E},
    AgentLaunchError as A,
};
use std::{convert::Infallible, io, os::unix::net::UnixStream, path::Path, process::Command};

/// Public recorded result acknowledgement, never task acceptance or fresh exec.
/// Work is current at the result transaction; replay describes a historical
/// outcome, which may be an error/stale non-verdict rather than an applicable view.
#[derive(serde::Serialize)]
pub struct TaskReviewOutcome {
    pub schema_version: i64,
    pub review_id: String,
    pub review_recorded: bool,
    pub verdict_applicable: bool,
    pub task_accepted: bool,
    pub replayed: bool,
    /// Safe independent log sink failures. The review outcome is unchanged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review_diagnostic_failures: Vec<&'static str>,
    pub work: crate::Work,
}
impl From<publication::Outcome> for TaskReviewOutcome {
    fn from(v: publication::Outcome) -> Self {
        Self {
            schema_version: v.schema_version,
            review_id: v.review_id,
            review_recorded: v.review_recorded,
            verdict_applicable: v.verdict_applicable,
            task_accepted: v.task_accepted,
            replayed: v.replayed,
            review_diagnostic_failures: Vec::new(),
            work: v.work,
        }
    }
}
/// Preserve exact typed failures behind safe static boundaries, without provider text.
fn caused(code: &'static str, error: impl std::error::Error + Send + Sync + 'static) -> E {
    E::Launch(Box::new(A::caused(code, error)))
}
/// Preserve every independent failure; this neither retries nor infers rollback.
fn accumulate(target: &mut Option<E>, error: E) {
    *target = Some(match target.take() {
        None => error,
        Some(primary) => E::Cleanup {
            primary: Some(Box::new(primary)),
            cleanup: Box::new(error),
        },
    });
}
/// Recover original/caller boundary from actual OS identity, never a request PID.
/// A different live owner/host/uncertain observation refuses; no adoption/signal.
fn owner(job: &store::Job) -> Result<publication::OwnerBoundary, E> {
    let current =
        crate::SupervisorIdentity::current().map_err(|e| caused("review-recovery-self", e))?;
    if job.owner_pid == current.pid()
        && job.owner_stamp == current.process_stamp()
        && job.owner_host == current.host()
    {
        Ok(publication::OwnerBoundary::CurrentOriginal)
    } else {
        guard::departed(job)?;
        Ok(publication::OwnerBoundary::ConfirmedDeparted)
    }
}
/// Explicit result action, not a runtime policy/default or a new provider permission.
enum Recovery {
    ApplyOriginal,
    RetireStale,
}
/// Reconcile one retained original under exact current/departed ownership. Missing,
/// legacy, unknown-wait and live-child evidence stays an error; never rerun. Terminal
/// replay uses its immutable result directly, without claiming current owner identity.
fn recover(root: &RootStore, id: &str, action: Recovery) -> Result<TaskReviewOutcome, E> {
    if !root.writable {
        return Err(E::Refused("root-read-only"));
    }
    if !swarm_identity_contract::name(id.as_bytes()) {
        return Err(E::Refused("review-recovery-id-invalid"));
    }
    let job = store::job(&root.db, id)
        .map_err(|e| E::Launch(Box::new(e)))?
        .ok_or(E::Refused("review-recovery-job-required"))?;
    #[cfg(target_os = "linux")]
    if job.phase == store::Phase::Refused && job.permission == 0 && job.child_pid.is_none() {
        if let Some(retirement) = super::unstarted::replay_if_retired(root, &job)? {
            return Ok(retirement);
        }
    }
    if matches!(job.phase, store::Phase::Recorded | store::Phase::Refused) {
        return publication::record(root, id).map(Into::into);
    }
    let boundary = owner(&job)?;
    // A stale retirement may complete a committed verdict intention (ET-07
    // exception, departed owner only); observed here to report it afterwards.
    let completes_verdict = matches!(action, Recovery::RetireStale) && publication::verdict_engaged(root, id)?;
    let (original, _) = journal::read(root, id)?;
    let mode = match action {
        Recovery::RetireStale => publication::Mode::StaleOriginal,
        Recovery::ApplyOriginal => {
            if journal::no_grant_original(&original) {
                publication::Mode::Unstarted
            } else if original.failed {
                publication::Mode::FailedOriginal
            } else {
                publication::Mode::Verdict
            }
        }
    };
    let mut outcome: TaskReviewOutcome = publication::record_mode(
        root,
        id,
        mode,
        boundary,
        crate::root_store::native_review_context::CertificateFormat::ContentV2,
    )?
    .into();
    if completes_verdict && !outcome.replayed {
        let failures = diagnostics::Failures::default();
        let intent = match progress::membership(&root.db, id) {
            Ok(progress::Membership::Enrolled(row)) => row.intent_id.unwrap_or_default(),
            _ => String::new(),
        };
        diagnostics::intent_completed_stale(root, &job, &intent, &failures);
        outcome.review_diagnostic_failures.extend(failures.into_inner());
        outcome.review_diagnostic_failures.sort_unstable();
        outcome.review_diagnostic_failures.dedup();
    }
    Ok(outcome)
}
/// Collect runtime/decode failures only after their original observations were
/// projected into a receipt. No status0/EOF/empty response is made successful.
fn invocation_errors(
    observed: process::Observation,
    reply: Result<super::reply::Output, A>,
    facts_error: Option<A>,
) -> Option<E> {
    let mut errors = None;
    match observed.process {
        Err(e) => accumulate(&mut errors, caused("review-runtime-process", e)),
        Ok(p) if !p.usage.status.success() => {
            accumulate(&mut errors, E::Refused("review-provider-exit-unsuccessful"))
        }
        Ok(_) => {}
    }
    for e in observed.transport_errors {
        accumulate(&mut errors, e);
    }
    if let Some(e) = observed.interruption {
        accumulate(&mut errors, e);
    }
    if observed.gate.is_some() {
        accumulate(&mut errors, E::Refused("review-private-gate-refused"));
    }
    if let Err(e) = reply {
        accumulate(&mut errors, E::Launch(Box::new(e)));
    }
    if let Some(e) = facts_error {
        accumulate(&mut errors, E::Launch(Box::new(e)));
    }
    errors
}
/// Run only a newly committed claim using the actual current-image private entry.
/// The decoder consumes exact provider stdout while raw retention follows saved
/// combined caps; no SDK header filter, tee or extra policy exists here. Known
/// runner failures retain wait/transport/parser/facts causes before publication.
/// Setup failures before spawn remain explicit; absent grant/wait evidence is
/// never synthesized, retried or called completed. Caller preserves known Work.
fn execute(
    root: &RootStore,
    staged: claim::Staged,
    helper: std::path::PathBuf,
    diag: Option<&diagnostics::Attempt<'_>>,
) -> Result<TaskReviewOutcome, E> {
    execute_using(root,staged,helper,None,diag)
}
/// Same decoder/capture/original/publication with engine-only borrowed mission
/// authority. A terminal readback never enters this process path; known Work,
/// monetary reserves and all original error trees remain intact.
fn execute_using(root:&RootStore,staged:claim::Staged,helper:std::path::PathBuf,lease:Option<&crate::MissionLease>,diag:Option<&diagnostics::Attempt<'_>>)->Result<TaskReviewOutcome,E>{
    if let Some(diag) = diag {
        diag.emit(root, "execution", Instant::now(), None, serde_json::json!({
            "review_id": staged.job.id,
            "settings_revision": staged.material.settings.revision.0,
        }));
    }
    let originals: Vec<_> = staged
        .material
        .inputs
        .materials
        .iter()
        .map(|s| crate::ReviewQuoteOriginal {
            name: &s.name,
            kind: &s.quote_kind,
            content: &s.content,
        })
        .collect();
    let managed_snapshot=crate::managed_review_record::Snapshot::capture(&staged.material.inputs,&staged.material.settings.values)
        .map_err(|e|E::Launch(Box::new(e)))?;
    let protocol=super::reply::protocol(&staged.material.inputs)?;
    let decoder = super::reply::Stream::new(
        &staged.material.settings.values,
        staged.material.inputs.preview.criterion_count,
        &originals,protocol.as_ref(),
    )
    .map_err(|e| E::Launch(Box::new(e)))?;
    let policy = staged
        .material
        .settings
        .values
        .agent_execution_policy()
        .map_err(E::Settings)?;
    let transport = capture::Transport::new_domain(policy, decoder).map_err(|e| E::Launch(Box::new(e)))?;
    let mut command = Command::new(helper);
    command
        .arg("_reviewer_gate")
        .arg(&staged.job.id)
        .arg("--root")
        .arg(&root.root)
        .arg("--json");
    let process_start = Instant::now();
    let observed = {
        let (mut stdout, mut stderr) = transport.sinks();
        process::run_using(root, &staged.job, &staged.material, command, &mut stdout, &mut stderr, lease, diag)
    };
    let observed = observed.inspect_err(|error| {
        if let Some(diag) = diag {
            diag.emit(root, "process", process_start, Some(error.code()), ());
        }
    })?;
    let local_stop_transport_complete=matches!(observed.interruption.as_ref(),Some(E::Refused("review-execution-interrupted")))
        && observed.process.as_ref().is_ok_and(|p|!p.timed_out&&!p.output_drain_timed_out&&crate::execution_interrupt::stopped_status(&p.usage.status))
        && observed.grant_attempted && observed.channel_closed && !observed.duration_expired && !observed.drain_expired
        && observed.gate.is_none() && observed.gate_bytes.is_empty() && observed.transport_errors.is_empty();
    let valid_transport = observed
        .process
        .as_ref()
        .is_ok_and(|p| p.usage.status.success() && !p.timed_out && !p.output_drain_timed_out)
        && observed.interruption.is_none()
        && !observed.duration_expired
        && !observed.drain_expired
        && observed.transport_errors.is_empty()
        && observed.gate.is_none()
        && observed.gate_bytes.is_empty()
        && observed.grant_attempted
        && observed.channel_closed;
    if let Some(diag) = diag {
        let cause = if valid_transport { None } else {
            observed.gate.as_ref().map(|gate| gate.code.as_str()).and_then(diagnostics::gate_cause)
                .or(Some("review-provider-transport-incomplete"))
        };
        diag.emit(root, "process", process_start, cause, serde_json::json!({
            "helper_registered": observed.job.child_pid.is_some(),
            "gate_permission_recorded": observed.job.permission == 1,
            "grant_attempted": observed.grant_attempted,
            "channel_closed": observed.channel_closed,
            "duration_expired": observed.duration_expired,
            "drain_expired": observed.drain_expired,
            "interrupted": observed.interruption.is_some(),
            "transport_error_count": observed.transport_errors.len(),
        }));
    }
    let reply_start = Instant::now();
    let (raw, mut stream) = transport.into_parts();
    if !valid_transport {
        stream.incomplete_transport();
    }
    let reply = stream.finish();
    let original_reply = reply
        .as_ref()
        .ok()
        .map(|r| r.transport.response.as_slice())
        .or_else(|| stream.retained_reply());
    let (facts, facts_error) = match stream.provider_facts() {
        Ok(f) => (f, None),
        Err(e) => (crate::GoRaw::default(), Some(e)),
    };
    // Null facts here means encoding unavailable, never empty successful facts or
    // cost0: the actual encoding error makes the original failed and is retained.
    let mut receipt = journal::observe(
        &observed,
        original_reply,
        facts,
        reply.as_ref().err().or(facts_error.as_ref()),
        crate::system_timestamp().map_err(E::Runtime)?,
        raw,
    )?;
    if let Some(diag) = diag {
        let cause = reply.as_ref().err().or(facts_error.as_ref()).map(A::code);
        let raw = receipt.raw_capture.as_ref();
        diag.emit(root, "reply", reply_start, cause, serde_json::json!({
            "exit_code": receipt.exit_code,
            "output_complete": receipt.output_complete,
            "opinion": reply.as_ref().ok().map(|decoded| decoded.state),
            "stdout_bytes": raw.map(|capture| capture.stdout.observed_bytes),
            "stderr_bytes": raw.map(|capture| capture.stderr.observed_bytes),
            "truncated": raw.map(|capture| capture.stdout.truncated || capture.stderr.truncated),
        }));
    }
    receipt.managed_review=managed_snapshot;
    if reply.is_err() {
        if let Some(e) = &facts_error {
            receipt.causes.extend(crate::native_diagnostics::project(e));
        }
    }
    let local_stop_complete=local_stop_transport_complete && receipt.original_reply.is_none() && receipt.raw_capture.as_ref().is_some_and(|raw|!raw.failed) && facts_error.is_none();
    let mut error = invocation_errors(observed, reply, facts_error);
    let receipt_start = Instant::now();
    let persisted = journal::persist(root, &receipt)
        .and_then(|original_sha256| original_ready(root, &receipt.job.id, &original_sha256));
    if let Err(persist) = persisted {
        if let Some(diag) = diag {
            diag.emit(root, "receipt", receipt_start, Some(persist.code()), ());
        }
        if let Some(primary) = error {
            return Err(E::Cleanup {
                primary: Some(Box::new(primary)),
                cleanup: Box::new(persist),
            });
        }
        return Err(persist);
    }
    if let Some(diag) = diag {
        diag.emit(root, "receipt", receipt_start, None, serde_json::json!({
            "review_id": receipt.job.id,
            "failed": receipt.failed,
            "waited": receipt.waited,
        }));
    }
    if receipt.failed {
        let primary = error
            .take()
            .unwrap_or(E::Refused("review-call-failed-original-retained"));
        let publication_start = Instant::now();
        let settled = if journal::waited_before_grant(&receipt) {
            publication::record_mode(
                root, &receipt.job.id, publication::Mode::Unstarted,
                publication::OwnerBoundary::CurrentOriginal,
                crate::root_store::native_review_context::CertificateFormat::ContentV2,
            )
        } else {
            publication::reconcile_failed(root, &receipt.job.id)
        };
        if let Some(diag) = diag {
            let cause = settled.as_ref().err().map(E::code);
            diag.emit(root, "publication", publication_start, cause, serde_json::json!({
                "review_recorded": settled.as_ref().ok().map(|outcome| outcome.review_recorded),
                "verdict_applicable": settled.as_ref().ok().map(|outcome| outcome.verdict_applicable),
            }));
        }
        return match settled {
            Ok(v) => Err(E::WorkRecorded {
                primary: Box::new(if local_stop_complete{crate::execution_interrupt::completed(crate::execution_interrupt::InterruptedRole::Reviewer,primary)}else{primary}),
                work: v.work.id,
                revision: v.work.revision,
            }),
            Err(publish) => Err(E::Cleanup {
                primary: Some(Box::new(primary)),
                cleanup: Box::new(publish),
            }),
        };
    }
    if let Some(error) = error {
        return Err(error);
    }
    let publication_start = Instant::now();
    let result = publication::record(root, &receipt.job.id);
    if let Some(diag) = diag {
        let outcome = result.as_ref().ok();
        diag.emit(root, "publication", publication_start, result.as_ref().err().map(E::code), serde_json::json!({
            "review_recorded": outcome.map(|value| value.review_recorded),
            "verdict_applicable": outcome.map(|value| value.verdict_applicable),
            "task_accepted": outcome.map(|value| value.task_accepted),
            "recorded_revision": outcome.map(|value| value.work.revision),
        }));
    }
    result.map(Into::into)
}
impl RootStore {
    /// Execute the configured native reviewer after genuine current worker/control
    /// evidence. The bounded request has the task-validation envelope, never argv,
    /// PID, actor or grant. Claim/call/estimate commit before spawn; exact event replay
    /// only reads/reconciles an original. Managed execution retains actual
    /// candidate custody outside snapshots, validates the full cohort and freezes
    /// its protocol/policy in the original journal. No accepted baseline or task
    /// acceptance is inferred. The host binary must provide the native
    /// private helper entry. Failed calls record explicit error only with known
    /// wait/grant evidence and still return an error; no acceptance/refund/extra exec.
    /// Every later failure retains the known claim Work and original typed causes.
    pub fn run_task_review(&self, work: &str, raw: &[u8]) -> Result<TaskReviewOutcome, E> {
        self.run_task_review_using(work,raw,None)
    }
    /// Engine-only optional mission entry. Caller must maintain its owning cycle
    /// heartbeat. Fresh claim/permission carry the actual lease; exact terminal
    /// replay only reads the original. No request actor, refund or auto-accept.
    fn run_task_review_using(&self,work:&str,raw:&[u8],lease:Option<&crate::MissionLease>)->Result<TaskReviewOutcome,E>{
        let failures = diagnostics::Failures::default();
        let result = self.run_task_review_observed(work, raw, lease, &failures);
        let mut failures = failures.into_inner();
        failures.sort_unstable();
        failures.dedup();
        match result {
            Ok(mut outcome) => {
                outcome.review_diagnostic_failures = failures;
                Ok(outcome)
            }
            Err(primary) if failures.is_empty() => Err(primary),
            Err(primary) => Err(E::ReviewDiagnostics { primary: Box::new(primary), failures }),
        }
    }

    /// Execute the normal reviewer contract and collect optional journal failures
    /// separately, without writing to process response streams or retrying.
    fn run_task_review_observed(
        &self, work: &str, raw: &[u8], lease: Option<&crate::MissionLease>,
        failures: &diagnostics::Failures,
    ) -> Result<TaskReviewOutcome, E> {
        if !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        let request = task_validation::decode(raw).map_err(|e| E::Launch(Box::new(e)))?;
        let helper = std::env::current_exe().map_err(|e| caused("review-runtime-self-image", e))?;
        let mut known=None;
        let intent = crate::encode_model(&request).map_err(E::Encode)?;
        let correlation = crate::provider_configuration::configuration_digest(&intent);
        let started = Instant::now();
        let mut preflight = diagnostics::Preflight::default();
        let result=super::sources::request(self,work,&request,|source| {
        let reservation_start = Instant::now();
        let staged = claim::record_using_candidate(self, work, &request, lease, source, &mut preflight);
        let reservation_start = preflight.ended_at().unwrap_or(reservation_start);
        let preflight_passed = preflight.emit(self, &correlation, failures);
        let diag = preflight.attempt(&correlation, failures);
        if let Some(diag) = &diag {
            match &staged {
                Ok(claim::Recorded::New(staged)) => diag.emit(
                    self, "reservation", reservation_start, None,
                    diagnostics::reservation(&staged.job, &staged.work),
                ),
                Err(error) if preflight_passed => diag.emit(
                    self, "reservation", reservation_start, Some(error.code()), (),
                ),
                _ => {}
            }
        }
        let staged = staged?;
        let (job_work, revision) = match &staged {
            claim::Recorded::New(v) => (v.work.id.clone(), v.work.revision),
            claim::Recorded::Replay(j) => (j.work_id.clone(), j.work_revision),
        };
        known=Some((job_work,revision));
        match staged {
            claim::Recorded::New(v) => match lease {None=>execute(self,*v,helper,diag.as_ref()),Some(lease)=>execute_using(self,*v,helper,Some(lease),diag.as_ref())},
            claim::Recorded::Replay(j) => recover(self, &j.id, Recovery::ApplyOriginal),
        }
        });
        let result = result.map_err(|primary| {
            if primary.recorded_work().is_some() || known.is_none() {
                primary
            } else {
                E::WorkRecorded {
                    primary: Box::new(primary),
                    work: known.as_ref().unwrap().0.clone(),
                    revision: known.as_ref().unwrap().1,
                }
            }
        });
        preflight.summarize(self, &correlation, failures, started, lease.is_some(), &result);
        result
    }
    /// Reconcile a known reviewer original without any new invocation. Exact current
    /// owner or confirmed-departed owner is required before nonterminal application;
    /// terminal replay is historical. Missing/unknown evidence and live foreign
    /// owners refuse, retaining original cause and reservations. No task acceptance.
    pub fn reconcile_task_review(&self, id: &str) -> Result<TaskReviewOutcome, E> {
        recover(self, id, Recovery::ApplyOriginal)
    }
    /// Explicitly retire a successful original only after an observed dependency
    /// change. Same ownership/wait/financial/atomic guards; no stale result is guessed
    /// from arbitrary IO errors and no current favorable verdict is produced.
    pub fn retire_stale_task_review(&self, id: &str) -> Result<TaskReviewOutcome, E> {
        recover(self, id, Recovery::RetireStale)
    }

    /// Archive a recorded terminal managed process failure without clearing its
    /// financial reservation, replacing its candidate or creating a verdict.
    pub fn archive_failed_task_review(&self, id: &str) -> Result<TaskReviewOutcome, E> {
        archive::record(self, id).map(Into::into)
    }

    /// Verify an explicit managed failure archive before a new claim uses
    /// existing producer evidence. Ordinary non-archived errors retain their
    /// recovery rules. Verification does not authorize any execution.
    pub(in crate::root_store) fn archived_failed_task_review(&self, tx: &rusqlite::Transaction<'_>,
        work: &crate::Work, task: &str, review: &crate::IndependentReview) -> Result<bool, E> {
        archive::verified(self, tx, work, task, review)
    }

    /// Recognize the verified archived no-grant review in a current snapshot.
    /// It carries no provider failure and grants no retry by itself.
    pub(in crate::root_store) fn archived_unstarted_review(&self, tx: &rusqlite::Transaction<'_>, work: &str, task: &str, id: &str) -> Result<bool, E> {
        #[cfg(target_os = "linux")]
        if let Some(job) = store::job(tx, id).map_err(|e| E::Launch(Box::new(e)))? {
            if job.work_id == work && job.task_id == task
                && super::unstarted::verified_retirement(self, tx, &job)?.is_some()
            {
                return Ok(true);
            }
        }
        publication::verified_unstarted(self, tx, work, task, id)
    }
}
/// Private current-image helper: require an actual Unix socket before reporting
/// anything into it, duplicate CLOEXEC stdin, then use the shared kernel-peer/
/// parent-death/grant/source/host/sealed-exec gate. A regular file is never written
/// as a diagnostic socket. Success replaces this process exactly once. Failure
/// retains primary and close/report errors; no new model identity is authenticated.
pub fn execute_review_gate(root: &Path, id: &str) -> Result<Infallible, E> {
    if !swarm_identity_contract::name(id.as_bytes()) {
        return Err(E::Refused("review-gate-id-invalid"));
    }
    let fd = rustix::io::fcntl_dupfd_cloexec(io::stdin(), 3)
        .map_err(|e| caused("review-gate-channel-duplicate", e))?;
    let channel = UnixStream::from(fd);
    if let Err(e) = channel.peer_addr() {
        return finished(
            Err(caused("review-gate-channel-kind", e)),
            nix::unistd::close(channel).map_err(|e| caused("review-gate-channel-close", e)),
        );
    }
    gate::execute_reported(root, id, channel)
}

/// E1 ET-01: record that this enrolled job's complete original is durable.
///
/// Runs after the original was written and synchronized, in its own committed
/// transaction, before any publication. `original_sha256` is the hash returned
/// by that write. A historical job is left untouched. An enrolled job that is
/// not awaiting its original refuses: one original per job. Failure is returned
/// to the caller like a failed original write; the job then stays without a
/// ready witness, which only ever prevents a later local selection. This
/// records a fact about the original, not that its owner has stopped.
fn original_ready(root: &RootStore, id: &str, original_sha256: &str) -> Result<(), E> {
    crate::agent_storage_retry::execute_borrowed(&root.db, &root.directory, false, |_, _| {
        transaction::apply(root, |tx| {
            match progress::membership(tx, id).map_err(|e| E::Launch(Box::new(e)))? {
                progress::Membership::Historical => Ok(Change::Observe(())),
                progress::Membership::Enrolled(current) if current.state == progress::State::AwaitingOriginal => {
                    progress::ready(tx, &current, original_sha256)
                        .map(|_| Change::Mutate(()))
                        .map_err(|e| E::Launch(Box::new(e)))
                }
                progress::Membership::Enrolled(_) => Err(E::Refused("review-progress-original-already-recorded")),
            }
        })
    })
}

impl RootStore {
    /// Decide whether one running review may be passed over by the selector.
    ///
    /// `passable` is true only when all hold for `job`: phase permitted with its
    /// permission; enrolled, ready and with no publication intention (E1); the
    /// stored original matches the recorded hash and is a complete, waited,
    /// non-failed call with a reply; and the existing guards confirm the
    /// original owner departed and its child absent. `false` for a live or
    /// unconfirmed owner, an engaged, awaiting or terminal register, or an
    /// incomplete original. Errors (unreadable original, historical or missing
    /// enrollment) are returned for the caller to attach to its refusal.
    /// Nothing is written, reconciled, refunded or restarted; the claim of the
    /// later task rechecks the register in its own transaction. Remote
    /// providers and escaped descendants are outside this proof.
    fn ready_departed_review(&self,job:&store::Job)->Result<bool,E>{
        if job.phase!=store::Phase::Permitted || job.permission!=1{return Ok(false);}
        // A job older than the register proves nothing about its publication:
        // never passed over, and a normal hold rather than a failure (a Root
        // upgraded while a review was running must not end its watch).
        if matches!(progress::membership(&self.db,&job.id).map_err(|e|E::Launch(Box::new(e)))?,progress::Membership::Historical){return Ok(false);}
        let Some(row)=progress::ready_unengaged(&self.db,&job.id).map_err(|e|E::Launch(Box::new(e)))? else{return Ok(false)};
        let (original,hash)=journal::read(self,&job.id)?;
        if row.receipt_sha256.as_deref()!=Some(hash.as_str()) || original.failed || !original.waited
            || !original.output_complete || original.original_reply.is_none(){return Ok(false);}
        Ok(publication::quiescent(job,publication::OwnerBoundary::ConfirmedDeparted).is_ok())
    }
    /// Decide whether the selector may itself reconcile one retained review.
    ///
    /// True only when all hold: the saved settings select the automatic mode
    /// (`review_departed_owner_reconciliation` = 1, v55; absence is manual);
    /// the saved settings revision is still the one the review was claimed
    /// under (otherwise its publication would be refused as stale, as on
    /// image 74b1f5bf where a settings change made after the claim left the
    /// review engaged and ended the watch);
    /// the job is permitted with its permission; it is enrolled in the
    /// progress register in state `ready` or `publication_committed`, so a
    /// complete original is recorded; and the existing guard confirms its
    /// owner departed and its child absent. False for the manual mode, a
    /// historical job, an awaiting or terminal register, or a live or
    /// unconfirmed owner. Settings and register read errors are returned.
    /// Nothing is written here; the reconciliation itself re-checks ownership
    /// and applies the recorded original without any reviewer call.
    pub(super) fn departed_owner_reconcilable(&self,job:&store::Job)->Result<bool,E>{
        let settings=self.read_settings()?;
        if !settings.values.review_departed_owner_reconciliation_automatic().map_err(E::Settings)?{return Ok(false);}
        // A review is bound to the settings revision of its claim and its
        // publication refuses under any other (`review-guard-generation-changed`).
        // Reconciling it would engage a publication that cannot complete: leave
        // it to the manual path (pass-over, hold, or an explicit stale retirement).
        if settings.revision.0!=job.settings_revision{return Ok(false);}
        if job.phase!=store::Phase::Permitted || job.permission!=1{return Ok(false);}
        let progress::Membership::Enrolled(row)=progress::membership(&self.db,&job.id).map_err(|e|E::Launch(Box::new(e)))? else{return Ok(false)};
        if !matches!(row.state,progress::State::Ready|progress::State::PublicationCommitted){return Ok(false);}
        Ok(publication::quiescent(job,publication::OwnerBoundary::ConfirmedDeparted).is_ok())
    }
    /// Select one fresh automatic review after real current controls. Requires
    /// the actual owning mission lease and an active caller-maintained cycle
    /// heartbeat. Saved reviewer/budget/provider/source guards remain authoritative;
    /// no public request can supply automatic rights or reset consumption.
    /// Returns None for explicitly paused/unconfigured planning or no new task;
    /// an existing same-attempt result is not automatically retried or declared
    /// fresh. A retained running review requires explicit reconciliation, except
    /// in the one locally proven case of [`Self::ready_departed_review`], which is
    /// passed over without touching it so that a later task can be examined.
    /// Either decision about a retained running review is recorded once in its
    /// producer's mission journal (`selector-pass` Info, `selector-hold` Warn);
    /// a failed journal write never changes the decision and is reported with
    /// the later review's diagnostic failures when one runs.
    /// When the saved settings select the automatic mode (v55) and a retained
    /// review's owner is confirmed departed with a recorded original, the
    /// selector reconciles that review itself through the existing
    /// reconciliation, records one `selector-reconcile` journal event and
    /// returns its outcome; no reviewer is called. In the manual mode, the
    /// default, the behaviour above is unchanged.
    /// In a managed Work no new review is opened while another task holds a
    /// favourable opinion awaiting its publication (`task publish`): that
    /// publication makes the other candidates stale, so the review would have
    /// to be repeated and its call would be spent for nothing. The pass then
    /// refuses with `review-awaits-managed-publication`, a normal wait whose
    /// recovery is to publish the reviewed task; it is recorded once in the
    /// awaited review's mission journal (`selector-await`, Warn) and mission
    /// status shows that task as `review_awaiting_publication`. Only an opinion that can still
    /// be published counts: one made on a candidate whose parent is no longer
    /// the repository's current candidate is stale and blocks nothing.
    /// Retained running reviews are still examined first, in task order.
    /// Runs foreground; no task acceptance or whole-mission completion follows.
    /// Errors preserve actual claim/result Work and original cleanup/IO causes.
    pub fn run_next_mission_review(&self,lease:&crate::MissionLease)->Result<Option<TaskReviewOutcome>,E>{
        const HOLD:&str=super::wait_status::REVIEW_HOLD;
        const AWAITED:&str=super::wait_status::REVIEW_AWAITED;
        let id=crate::root_store::mission_supervision_store::bound_mission_work(self,lease)
            .map_err(|e|caused("mission-review-lease",e))?.to_owned();
        let work=self.read_work(&id)?;
        let Some(planning)=work.planning.as_ref() else{return Ok(None)};
        if planning.paused || !planning.failure.is_empty() || planning.reviewer.is_none(){return Ok(None)}
        let observed=diagnostics::Failures::default();
        for task in work.tasks.iter().flatten().filter(|t|t.status=="submitted" && t.automatic_validation.is_some()){
            let Some(attempt)=task.attempts.as_ref().and_then(|a|a.last()) else{continue};
            if attempt.status!="completed"{continue;}
            if let Some(review)=task.independent_review.as_ref().filter(|r|r.attempt==attempt.id){
                if review.state=="running"{
                    // Without a ledger row there is no verified producer scope:
                    // the refusal stands and no journal event can be attributed.
                    // A running review without its ledger row is an anomaly, not a
                    // wait: the refusal carries that cause so no caller can treat
                    // it as the normal hold.
                    let job=store::job(&self.db,&review.id).map_err(|e|E::Launch(Box::new(e)))?
                        .ok_or_else(||E::Cleanup{primary:Some(Box::new(E::Refused(HOLD))),cleanup:Box::new(E::Refused("review-running-job-ledger-missing"))})?;
                    // Saved automatic mode: reconcile the departed owner's review
                    // here instead of passing it over or waiting for an operator.
                    match self.departed_owner_reconcilable(&job){
                        Ok(true)=>{
                            diagnostics::selector_reconcile(self,&job,&observed);
                            let observed=observed.into_inner();
                            return match self.reconcile_task_review(&review.id){
                                Ok(mut outcome)=>{
                                    outcome.review_diagnostic_failures.extend(observed);
                                    outcome.review_diagnostic_failures.sort_unstable();
                                    outcome.review_diagnostic_failures.dedup();
                                    Ok(Some(outcome))
                                }
                                Err(error)=>Err(selector_observed(error,observed)),
                            };
                        }
                        Ok(false)=>{}
                        Err(cause)=>return Err(selector_observed(E::Cleanup{primary:Some(Box::new(E::Refused(HOLD))),cleanup:Box::new(cause)},observed.into_inner())),
                    }
                    let decision=self.ready_departed_review(&job);
                    // The announced recovery is computed from the same facts the
                    // operator reads (`review_waits`); unreadable facts keep the default.
                    let held=!matches!(decision,Ok(true));
                    diagnostics::selector(self,&job,held.then_some(HOLD),if held{super::wait_status::hold_recovery(self,&job).ok()}else{None},&observed);
                    match decision{
                        Ok(true)=>continue,
                        Ok(false)=>return Err(selector_observed(E::Refused(HOLD),observed.into_inner())),
                        Err(cause)=>return Err(selector_observed(E::Cleanup{primary:Some(Box::new(E::Refused(HOLD))),cleanup:Box::new(cause)},observed.into_inner())),
                    }
                }
                continue;
            }
            // Managed candidates are cumulative: publishing a favourable opinion
            // makes every other candidate stale, so a review opened before that
            // publication has to be done again. Open none while a still
            // publishable one is awaited; a stale opinion awaits nothing.
            if let Some(awaited)=work.tasks.iter().flatten().find(|other|crate::planning_scope_context::task_awaits_publishable_managed_review(&work,other)){
                // Journal the wait in the scope of the awaited review when its
                // ledger row exists; without it the refusal stands unjournaled.
                if let Some(job)=awaited.independent_review.as_deref()
                    .map(|review|store::job(&self.db,&review.id)).transpose().map_err(|e|E::Launch(Box::new(e)))?.flatten(){
                    diagnostics::selector_await(self,&job,AWAITED,&observed);
                }
                return Err(selector_observed(E::Refused(AWAITED),observed.into_inner()));
            }
            let request=task_validation::Request{schema_version:1,event_id:crate::generate_identifier("mission-review-").map_err(E::Runtime)?,expected_revision:work.revision,task_id:task.id.clone()};
            let raw=serde_json::to_vec(&request).map_err(|e|caused("mission-review-request",e))?;
            let observed=observed.into_inner();
            return match self.run_task_review_using(&id,&raw,Some(lease)){
                Ok(mut outcome)=>{
                    outcome.review_diagnostic_failures.extend(observed);
                    outcome.review_diagnostic_failures.sort_unstable();
                    outcome.review_diagnostic_failures.dedup();
                    Ok(Some(outcome))
                }
                Err(error)=>Err(selector_observed(error,observed)),
            };
        }
        Ok(None)
    }
}

/// Attach the selector's own journal failures to an error without replacing
/// it. No failure returns the error unchanged; an error that already carries
/// review diagnostic failures receives the additional codes, sorted and
/// deduplicated; any other error becomes the primary of a diagnostics wrapper,
/// whose stable code and recorded-Work projection remain those of the primary.
fn selector_observed(error:E,mut observed:Vec<&'static str>)->E{
    if observed.is_empty(){return error;}
    match error{
        E::ReviewDiagnostics{primary,mut failures}=>{
            failures.append(&mut observed);
            failures.sort_unstable();
            failures.dedup();
            E::ReviewDiagnostics{primary,failures}
        }
        primary=>{
            observed.sort_unstable();
            observed.dedup();
            E::ReviewDiagnostics{primary:Box::new(primary),failures:observed}
        }
    }
}
