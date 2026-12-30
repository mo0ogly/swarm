//! Why is this blocked? Read-only answers for the operator and the error analyst.
//!
//! The crate owns knowledge and rules, never effects: it opens no Root, calls no
//! provider and grants nothing. Its callers supply recorded observations.
mod diagnosis;
mod logs;
mod mechanisms;
mod scenarios;

pub use diagnosis::{
    diagnose, dossier, AgentFacts, DiagnosticFact, Fact, MissionFacts, ModuleLink, Observation, Report, ScenarioLink,
    ScenarioRelation, Sheet, Subject, TaskFacts, WaitFact,
};
pub use logs::{read_logs, LogFindings, LogLine, RepeatedMessage};
pub use mechanisms::{
    catalogue_sha256, codes_in, explain_code, families, known_codes, Basis, CodeExplanation, Family, MechanismError, Text,
    Verdict,
};
pub use scenarios::{Scenario, ScenarioError, ScenarioRegistry, ScenarioSummary, SourceText};
