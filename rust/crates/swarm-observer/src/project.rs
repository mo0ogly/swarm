//! Read one project through the engine's public operations.
//!
//! The caller opens and closes the Root and has checked the reader's right to
//! the Work. Only [`import_scenarios`], [`record_feedback`] and [`change_knowledge`]
//! write, each to its own observer document.
use crate::{
    diagnosis::{
        diagnose, AgentFacts, DiagnosticFact, LaunchFacts, MissionFacts, ModuleLink, Observation, Report, Subject, TaskFacts, WaitFact,
    },
    knowledge::{Change, Feedback, Knowledge, KnowledgeError, LearningCounts, NewFeedback, Rating, Situation},
    logs::{read_logs, LogLine},
    mechanisms::{codes_in, MechanismError},
    scenarios::{ScenarioError, ScenarioRegistry, ScenarioSummary},
};
use std::{collections::BTreeSet, error::Error, fmt};
use swarm_engine::{Agent, AttemptDiagnostic, RootStore, RootStoreError};

/// Failure of an observer operation; the original cause stays reachable.
#[derive(Debug)]
pub enum ObserverError {
    Root(Box<RootStoreError>),
    Scenarios(ScenarioError),
    Mechanisms(&'static MechanismError),
    Modules(Box<swarm_engine::SwlCatalogueError>),
    Knowledge(KnowledgeError),
    /// The connection to reserve cannot be used.
    Connection(Box<RootStoreError>),
    /// The subject of a request has no sheet in this Work.
    UnknownSubject,
    /// The request does not follow its contract.
    Request,
}
impl ObserverError {
    /// Stable code, safe to display.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Root(e) | Self::Connection(e) => e.code(),
            Self::Scenarios(e) => e.code(),
            Self::Mechanisms(e) => e.code(),
            Self::Modules(e) => e.code(),
            Self::Knowledge(e) => e.code(),
            Self::UnknownSubject => "observer-subject-unknown",
            Self::Request => "observer-feedback-invalid",
        }
    }
}
impl fmt::Display for ObserverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root(e) | Self::Connection(e) => e.fmt(f),
            Self::Scenarios(e) => e.fmt(f),
            Self::Mechanisms(e) => e.fmt(f),
            Self::Modules(e) => e.fmt(f),
            Self::Knowledge(e) => e.fmt(f),
            Self::UnknownSubject | Self::Request => f.write_str(self.code()),
        }
    }
}
impl Error for ObserverError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(match self {
            Self::Root(e) | Self::Connection(e) => e.as_ref(),
            Self::Scenarios(e) => e,
            Self::Mechanisms(e) => *e,
            Self::Modules(e) => e.as_ref(),
            Self::Knowledge(e) => e,
            Self::UnknownSubject | Self::Request => return None,
        })
    }
}
fn root(e: RootStoreError) -> ObserverError {
    ObserverError::Root(Box::new(e))
}

/// Imported scenarios with their exact bytes; `None` when none was imported.
/// A damaged document is an error, not an absence.
pub fn scenarios(store: &RootStore) -> Result<Option<(ScenarioRegistry, Vec<u8>)>, ObserverError> {
    let Some(raw) = store.observer_scenarios().map_err(root)? else { return Ok(None) };
    Ok(Some((ScenarioRegistry::parse(&raw).map_err(ObserverError::Scenarios)?, raw)))
}

/// Validate then replace the scenario document. A refused document leaves the
/// previous one in place.
pub fn import_scenarios(store: &RootStore, raw: &[u8]) -> Result<ScenarioSummary, ObserverError> {
    let registry = ScenarioRegistry::parse(raw).map_err(ObserverError::Scenarios)?;
    store.publish_observer_scenarios(raw).map_err(root)?;
    Ok(registry.summary(raw))
}

/// Read and explain one Work. Pass `with_logs` only for a reader allowed to see
/// agent logs: excerpts and the codes found in them are then included.
pub fn report(store: &RootStore, work: &str, with_logs: bool) -> Result<Report, ObserverError> {
    let observation = observe(store, work, with_logs)?;
    let modules: Vec<_> = swarm_engine::swl_catalogue()
        .map_err(|e| ObserverError::Modules(Box::new(e)))?
        .modules
        .iter()
        .map(|m| ModuleLink {
            module: m.id.clone(), case: m.origin.case.clone(), refusals: m.control.iter().flat_map(|c| c.refusals.clone()).collect(),
        })
        .collect();
    let imported = scenarios(store)?;
    let mut report = diagnose(&observation, imported.as_ref().map(|(r, raw)| (r, raw.as_slice())), &modules).map_err(ObserverError::Mechanisms)?;
    let learned = knowledge(store)?;
    let insights = learned.insights();
    report.learning = LearningCounts { pending: insights.pending, accepted: insights.accepted };
    for sheet in &mut report.sheets {
        sheet.lessons = learned.lessons(sheet);
    }
    Ok(report)
}

/// What readers taught the observer; empty before the first feedback. A damaged
/// document is an error, not an absence.
pub fn knowledge(store: &RootStore) -> Result<Knowledge, ObserverError> {
    Knowledge::parse(store.observer_knowledge().map_err(root)?.as_deref()).map_err(ObserverError::Knowledge)
}

/// One reader's rating of a sheet or of an AI answer about it.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackRequest {
    pub schema_version: i64,
    /// Same gesture, same value: it is recorded once.
    pub event_id: String,
    pub work: String,
    pub kind: Subject,
    pub subject: String,
    pub language: String,
    pub rating: Rating,
    /// Model that answered, or null when the sheet itself is rated.
    pub model: Option<String>,
    pub question: String,
    pub answer: String,
    pub comment: String,
    /// Proposed explanation; empty for a plain rating.
    pub lesson: String,
}

/// Record a rating. The mechanism, codes and verdict come from the sheet read
/// now, never from the request. A Work that needs an authorized reader refuses:
/// lessons are read outside it. Returns the recorded entry; no mission changes.
pub fn record_feedback(store: &RootStore, request: FeedbackRequest, with_logs: bool, by: &str, at: &str) -> Result<Feedback, ObserverError> {
    let r = request;
    let named = [&r.event_id, &r.work, &r.subject].iter().all(|v| swarm_identity_contract::name(v.as_bytes()));
    if r.schema_version != 1 || !named || !matches!(r.language.as_str(), "fr" | "en") {
        return Err(ObserverError::Request);
    }
    store.check_observer_share(&r.work).map_err(root)?;
    let report = report(store, &r.work, with_logs)?;
    let sheet = report.sheets.iter().find(|s| s.subject == r.kind && s.id == r.subject).ok_or(ObserverError::UnknownSubject)?;
    let (situation, event) = (Situation::of(sheet, &report.build), r.event_id.clone());
    let new = NewFeedback {
        event_id: r.event_id, at: at.into(), by: by.into(), rating: r.rating, model: r.model, language: r.language, question: r.question,
        answer: r.answer, comment: r.comment, lesson: r.lesson,
    };
    let learned = update(store, |k| k.record(situation, new))?;
    learned.feedback.into_iter().find(|f| f.event_id == event).ok_or(ObserverError::Request)
}

/// Apply one administrator action and return the new state. A dedicated model
/// must name an active connection. A refusal leaves the document unchanged.
pub fn change_knowledge(store: &RootStore, change: Change, by: &str, at: &str) -> Result<Knowledge, ObserverError> {
    if let Change::SetModel { model: Some(m), .. } = &change {
        store.observer_connection(&m.connection).map_err(|e| ObserverError::Connection(Box::new(e)))?;
    }
    update(store, |k| k.apply(change, by, at))
}

/// Read, change and save under the engine's lock; an unchanged document is not
/// written again.
fn update(store: &RootStore, change: impl FnOnce(&mut Knowledge) -> Result<(), KnowledgeError>) -> Result<Knowledge, ObserverError> {
    store
        .change_observer_knowledge(|raw| {
            let mut learned = Knowledge::parse(raw.as_deref())?;
            let before = learned.revision;
            change(&mut learned)?;
            let next = (learned.revision != before).then(|| serde_json::to_vec(&learned)).transpose().map_err(|_| KnowledgeError::encoding())?;
            Ok((next, learned))
        })
        .map_err(root)?
        .map_err(ObserverError::Knowledge)
}

/// Safe codes of a refusal and of its causes; no private message is copied.
fn refusal_codes(error: &RootStoreError) -> String {
    let mut codes = vec![error.code().to_owned()];
    let mut pending: Vec<&(dyn Error + 'static)> = vec![error];
    let mut seen = BTreeSet::new();
    while let Some(cause) = pending.pop() {
        // Pointer guard: a cause may be reachable through several branches.
        if !seen.insert(std::ptr::from_ref(cause).cast::<()>() as usize) {
            continue;
        }
        let links = swarm_engine::native_error_links(cause);
        for label in links.labels {
            if !codes.contains(&label) {
                codes.push(label);
            }
        }
        pending.extend(links.children.into_iter().map(|(_, child)| child));
    }
    codes.join(", ")
}

/// Interpret only the optional control projection after a status refusal.
/// Its validation failures carry safe codes. Preserve mandatory read, storage,
/// cleanup and access errors in full. An absent grant is a successful read.
/// Only the saved consent and control validation codes from mission_controls
/// are recoverable here. Any other refusal still terminates the report.
fn recorded_launch(result: Result<(bool, bool), RootStoreError>, planning_paused: bool) -> Result<LaunchFacts, ObserverError> {
    use swarm_engine::{MissionSupervisionError, WorkEngineError};
    match result {
        Ok((paused, authorized)) => Ok(LaunchFacts::Recorded { paused: paused || planning_paused, authorized }),
        Err(RootStoreError::Mutation(WorkEngineError::Mission(error)))
            if matches!(
                error.as_ref(),
                MissionSupervisionError::Refused(
                    "mission-consent-sequence-invalid" | "mission-consent-actor-invalid"
                    | "mission-controls-autonomy-invalid" | "mission-controls-slots-invalid"
                ) | MissionSupervisionError::Cause { code: "mission-consent-invalid" | "mission-consent-time-invalid", .. }
            ) =>
        {
            Ok(LaunchFacts::Unavailable { planning_paused, code: error.code() })
        }
        Err(error) => Err(root(error)),
    }
}

/// Collect the recorded facts of one Work and of the latest attempt of each
/// task. When the engine status refuses, its codes are kept and the records
/// still answer. A missing Work, a storage failure or an unreadable log is an
/// error, never an empty report. The reads are successive, not one snapshot.
pub fn observe(store: &RootStore, work: &str, with_logs: bool) -> Result<Observation, ObserverError> {
    let saved = store.read_work(work).map_err(root)?;
    let agents = store.list_agents(work).map_err(root)?;
    let operator = swarm_engine::operator_identity().map_err(|e| root(RootStoreError::Runtime(e)))?;
    let (status, status_refusal) = match store.mission_status_historical(work, &operator) {
        Ok(observed) => (Some(observed.status), None),
        Err(error) => (None, Some(refusal_codes(&error))),
    };
    let saved_tasks = saved.tasks.as_deref().unwrap_or_default();
    let launch = match &status {
        Some(s) => LaunchFacts::Recorded { paused: s.paused, authorized: s.authorized },
        None => recorded_launch(store.observer_launch(work), saved.planning.as_ref().is_some_and(|p| p.paused))?,
    };
    let projected = |id: &str| status.as_ref().and_then(|s| s.tasks.as_deref().unwrap_or_default().iter().find(|t| t.id == id));
    let tasks = saved_tasks
        .iter()
        .filter(|t| !t.brainstorm)
        .map(|task| {
            let mut facts = TaskFacts {
                id: task.id.clone(), title: task.title.clone(), status: task.status.clone(), blocker: task.blocker.clone(),
                attempts: task.attempts.as_ref().map_or(0, Vec::len), ..Default::default()
            };
            if let Some(p) = projected(&task.id) {
                facts.situation = p.understanding.situation.clone();
                facts.what = p.understanding.what.clone();
                facts.next_step = p.understanding.next_step.clone();
                facts.actor = p.understanding.actor.clone();
                facts.waits = p.waits.iter().flatten().map(|w| WaitFact { task: w.task.clone(), title: w.title.clone(), reason: w.reason.clone() }).collect();
            } else {
                facts.waits = task.depends.iter().flatten()
                    .filter_map(|id| saved_tasks.iter().find(|t| &t.id == id))
                    .filter(|t| !matches!(t.status.as_str(), "accepted" | "waived"))
                    .map(|t| WaitFact { task: t.id.clone(), title: t.title.clone(), reason: t.status.clone() })
                    .collect();
            }
            facts
        })
        .collect();
    let mut latest: Vec<&Agent> = Vec::new();
    for agent in &agents {
        // The engine lists the newest attempt first.
        if !latest.iter().any(|a| a.task_id == agent.task_id) {
            latest.push(agent);
        }
    }
    let agents = latest
        .into_iter()
        .map(|a| agent_facts(store, a, with_logs, projected(&a.task_id).and_then(|t| t.diagnostic.as_deref())))
        .collect::<Result<_, _>>()?;
    let binary = swarm_engine::binary_version().map(|b| {
        format!("{} · {}", b.version, b.commit.as_deref().map_or("?", String::as_str))
    });
    Ok(Observation {
        work: saved.id.clone(), title: saved.title.clone(), revision: saved.revision, build: binary.unwrap_or_else(|_| "?".into()),
        mission: status.as_ref().map(|s| MissionFacts {
            what: s.understanding.what.clone(), next_step: s.understanding.next_step.clone(), actor: s.understanding.actor.clone(),
            situation: s.understanding.situation.clone(), paused: s.paused, authorized: s.authorized,
        }),
        status_refusal, launch,
        planning_failure: saved.planning.as_ref().map(|p| p.failure.clone()).unwrap_or_default(), tasks, agents,
    })
}

/// Facts of one attempt with its latest retained log page. Prompt, command,
/// workspace, environment and captured output are never copied. From the
/// execution receipt only known refusal codes are kept.
fn agent_facts(store: &RootStore, a: &Agent, with_logs: bool, projected: Option<&AttemptDiagnostic>) -> Result<AgentFacts, ObserverError> {
    let (mut rows, mut partial) = (Vec::new(), false);
    if with_logs {
        rows = store.historical_agent_logs(&a.id, 0).map_err(root)?;
        let oldest = store.observer_log_start(&a.id).map_err(root)?;
        partial = rows.first().is_some_and(|first| oldest.is_some_and(|seq| seq < first.seq));
    }
    let logs = read_logs(&rows.into_iter().map(|r| LogLine { seq: r.seq, at: r.at, kind: r.kind, message: r.message }).collect::<Vec<_>>());
    let recorded = a.diagnostic.items.as_ref().is_some_and(|items| !items.is_empty());
    let diagnostic = if recorded { &a.diagnostic } else { projected.filter(|d| d.agent_id == a.id).unwrap_or(&a.diagnostic) };
    Ok(AgentFacts {
        id: a.id.clone(), task: a.task_id.clone(), provider: a.provider.clone(), role: a.role.clone(), status: a.status.clone(),
        activity: a.activity.clone(), error: receipt_codes(a), started: a.started.clone(), ended: a.ended.clone(),
        errors: a.progress.tool_errors_total.max(diagnostic.observed_errors), repeats: a.progress.tool_repeats_total,
        last_tool: a.progress.last_tool.clone(), pending_tools: a.progress.pending_tools,
        stop_kind: a.stop_kind.clone(), over_time: a.progress.time_threshold_exceeded, over_tool_time: a.progress.tool_time_threshold_exceeded,
        limit_reached: diagnostic.limit_reached, limit_reason: diagnostic.limit_reason.clone(),
        diagnostics: diagnostic.items.iter().flatten().map(|d| DiagnosticFact {
            category: d.category.clone(), count: d.count, cause: d.cause.clone(), consequence: d.consequence.clone(), action: d.action.clone(),
        }).collect(),
        logs: with_logs.then_some(logs), logs_partial: partial,
    })
}

/// Known codes of the execution receipt, without the provider's captured text:
/// a code quoted by a model is not a refusal of the engine.
fn receipt_codes(a: &Agent) -> String {
    let mut codes = vec![];
    if let Some(serde_json::Value::Object(mut receipt)) =
        a.native_execution_result.as_ref().and_then(|raw| serde_json::from_str(raw.0.get()).ok())
    {
        receipt.remove("capture");
        codes = codes_in(&serde_json::Value::Object(receipt).to_string());
    }
    codes.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarm_engine::{MissionSupervisionError, WorkEngineError};

    #[test]
    fn optional_control_failures_are_distinct_from_absent_decisions() {
        let failed = |error| Err(RootStoreError::Mutation(WorkEngineError::Mission(Box::new(error))));
        let invalid = MissionSupervisionError::Refused("mission-controls-autonomy-invalid");
        assert!(matches!(recorded_launch(failed(invalid), true),
            Ok(LaunchFacts::Unavailable { planning_paused: true, code: "mission-controls-autonomy-invalid" })));
        let malformed = MissionSupervisionError::Cause {
            code: "mission-consent-invalid", cause: Box::new(std::io::Error::other("private parse detail")),
        };
        assert!(matches!(recorded_launch(failed(malformed), false),
            Ok(LaunchFacts::Unavailable { planning_paused: false, code: "mission-consent-invalid" })));
        assert!(matches!(recorded_launch(Ok((false, false)), false),
            Ok(LaunchFacts::Recorded { paused: false, authorized: false })));
        let unknown = MissionSupervisionError::Refused("other-refusal");
        assert!(matches!(recorded_launch(failed(unknown), false), Err(ObserverError::Root(_))));
        let failure = MissionSupervisionError::Cleanup {
            primary: Box::new(MissionSupervisionError::Refused("mission-controls-autonomy-invalid")),
            cleanup: Box::new(MissionSupervisionError::Refused("cleanup")),
        };
        assert!(matches!(recorded_launch(failed(failure), false), Err(ObserverError::Root(_))));
    }
}
