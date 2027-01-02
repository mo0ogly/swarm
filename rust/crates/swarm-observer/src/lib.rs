//! Why is this blocked? Read-only answers for the operator and the error analyst.
//!
//! The crate owns knowledge and rules, never effects: it changes no mission,
//! calls no provider and grants nothing. The rules are pure; only `project`
//! reads an already opened Root.
mod advice;
mod causes;
mod diagnosis;
mod knowledge;
mod logs;
mod mechanisms;
#[cfg(target_os = "linux")]
mod project;
mod scenarios;

pub use advice::{advice_request, read_advice, Advice, AdviceError, AdviceRequest, Sourced};
pub use diagnosis::{
    diagnose, dossier, AgentFacts, DiagnosticFact, Fact, LaunchFacts, MissionFacts, ModuleLink, Observation, Report, ScenarioLink,
    ScenarioRelation, Sheet, Subject, TaskFacts, WaitFact,
};
pub use knowledge::{
    Change, DedicatedModel, Feedback, Insight, Insights, Knowledge, KnowledgeError, LearningCounts, Lesson, LessonStatus, NewFeedback, Rating,
    Situation,
};
pub use logs::{read_logs, LogFindings, LogLine, RepeatedMessage};
pub use mechanisms::{
    catalogue_sha256, codes_in, explain_code, families, known_codes, Basis, CodeExplanation, Family, MechanismError, Text,
    Verdict,
};
#[cfg(target_os = "linux")]
pub use project::{
    change_knowledge, import_scenarios, knowledge, observe, record_feedback, report, scenarios, FeedbackRequest, ObserverError,
};
pub use scenarios::{Scenario, ScenarioError, ScenarioRegistry, ScenarioSummary, SourceText};
