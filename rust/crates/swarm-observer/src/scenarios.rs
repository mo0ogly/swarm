//! Swarm-Lite scenarios, supplied as a document at run time.
//!
//! The registry script exports the document from the Swarm-Lite repository; the
//! operator imports it. Nothing here states how many scenarios exist: the number
//! is the length of the imported list, so a new campaign needs no build.
//!
//! A scenario shows where agents went wrong on the Swarm-Lite bench. It proves
//! nothing about Swarm.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, collections::BTreeSet, error::Error, fmt};

/// French text, with its English version when the source has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceText {
    pub fr: String,
    pub en: Option<String>,
}
impl SourceText {
    /// English when asked for and available, else French.
    pub fn get(&self, language: &str) -> &str {
        self.en.as_deref().filter(|_| language == "en").unwrap_or(&self.fr)
    }
    fn valid(&self) -> bool {
        let clean = |t: &str| !t.trim().is_empty() && !t.chars().any(char::is_control);
        clean(&self.fr) && self.en.as_deref().is_none_or(clean)
    }
}

/// One scenario of the registry. `series` and `state` stay open words: a new
/// series must not require a new Swarm version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String,
    pub series: String,
    pub parent: Option<String>,
    pub family: Option<String>,
    /// State of the Swarm-Lite study, as declared there.
    pub state: Option<String>,
    pub title: SourceText,
    pub rule: Option<SourceText>,
    pub defect: Option<SourceText>,
    pub limits: Option<SourceText>,
    /// Swarm-Lite anomaly identifiers.
    pub anomalies: Vec<String>,
    /// SWL modules of Swarm that carry this scenario over.
    pub modules: Vec<String>,
}

/// The imported document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioRegistry {
    pub schema: String,
    pub schema_version: i64,
    pub source: String,
    /// Swarm-Lite commit from which the scenarios were read.
    pub revision: String,
    pub scenarios: Vec<Scenario>,
}

/// Refusal of a document: a stable code and the entry concerned.
#[derive(Debug)]
pub struct ScenarioError {
    code: &'static str,
    entry: String,
}
impl ScenarioError {
    /// Stable code, safe to display.
    pub fn code(&self) -> &'static str {
        self.code
    }
}
impl fmt::Display for ScenarioError {
    /// The entry is printed without control characters: it comes from a file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.entry.chars().filter(|c| !c.is_control()).collect::<String>())
    }
}
impl Error for ScenarioError {}

/// Identity of an imported document, shown with every answer that uses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScenarioSummary {
    pub total: usize,
    pub by_series: BTreeMap<String, usize>,
    pub revision: String,
    pub sha256: String,
}

impl ScenarioRegistry {
    /// Decode and check a whole document; the first broken rule refuses it all.
    pub fn parse(raw: &[u8]) -> Result<Self, ScenarioError> {
        let refuse = |code, entry: &str| Err(ScenarioError { code, entry: entry.to_owned() });
        let registry: Self = match serde_json::from_slice(raw) {
            Ok(registry) => registry,
            Err(e) => return refuse("scenario-registry-invalid", &e.to_string()),
        };
        if registry.schema != "swarm-scenarios" || registry.schema_version != 1 {
            return refuse("scenario-registry-schema-unsupported", &registry.schema);
        }
        let hex = |v: &str| matches!(v.len(), 40 | 64) && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !hex(&registry.revision) {
            return refuse("scenario-registry-revision-invalid", &registry.revision);
        }
        if registry.scenarios.is_empty() {
            return refuse("scenario-registry-empty", &registry.source);
        }
        let mut ids = BTreeSet::new();
        for s in &registry.scenarios {
            if s.id.trim().is_empty() || !ids.insert(s.id.as_str()) {
                return refuse("scenario-id-duplicate-or-empty", &s.id);
            }
            if !s.title.valid() || [&s.rule, &s.defect, &s.limits].into_iter().flatten().any(|t| !t.valid()) {
                return refuse("scenario-text-invalid", &s.id);
            }
        }
        if let Some(s) = registry.scenarios.iter().find(|s| s.parent.as_deref().is_some_and(|p| !ids.contains(p))) {
            return refuse("scenario-parent-missing", &s.id);
        }
        Ok(registry)
    }

    /// Count and identity of the document whose exact bytes are `raw`.
    pub fn summary(&self, raw: &[u8]) -> ScenarioSummary {
        let mut by_series = BTreeMap::new();
        for s in &self.scenarios {
            *by_series.entry(s.series.clone()).or_default() += 1;
        }
        ScenarioSummary {
            total: self.scenarios.len(), by_series, revision: self.revision.clone(), sha256: format!("{:x}", Sha256::digest(raw)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scenario(id: &str, parent: &str) -> String {
        format!(
            r#"{{"id":"{id}","series":"case","parent":{parent},"family":null,"state":null,"title":{{"fr":"Titre","en":null}},"rule":null,"defect":null,"limits":null,"anomalies":[],"modules":[]}}"#
        )
    }
    fn document(scenarios: &[String]) -> String {
        format!(
            r#"{{"schema":"swarm-scenarios","schema_version":1,"source":"s","revision":"{}","scenarios":[{}]}}"#,
            "a".repeat(64), scenarios.join(",")
        )
    }

    /// The count follows the document: nothing to rebuild when it grows.
    #[test]
    fn total_is_the_length_of_the_document() {
        for n in [1, 111, 112] {
            let raw = document(&(0..n).map(|i| scenario(&format!("S{i}"), "null")).collect::<Vec<_>>());
            let registry = ScenarioRegistry::parse(raw.as_bytes()).unwrap();
            assert_eq!(registry.summary(raw.as_bytes()).total, n);
        }
    }

    #[test]
    fn english_falls_back_to_the_source_language() {
        let text = SourceText { fr: "fr".into(), en: None };
        assert_eq!(text.get("en"), "fr");
        assert_eq!(SourceText { en: Some("en".into()), ..text }.get("en"), "en");
    }

    #[test]
    fn each_broken_rule_refuses_the_whole_document() {
        let witness = document(&[scenario("A", "null"), scenario("B", "\"A\"")]);
        assert!(ScenarioRegistry::parse(witness.as_bytes()).is_ok());
        for (raw, code) in [
            (witness.replace("\"source\"", "\"other\""), "scenario-registry-invalid"),
            (witness.replace("swarm-scenarios", "else"), "scenario-registry-schema-unsupported"),
            (witness.replace("\"schema_version\":1", "\"schema_version\":2"), "scenario-registry-schema-unsupported"),
            (witness.replace(&"a".repeat(64), "main"), "scenario-registry-revision-invalid"),
            (document(&[]), "scenario-registry-empty"),
            (document(&[scenario("A", "null"), scenario("A", "null")]), "scenario-id-duplicate-or-empty"),
            (witness.replacen("Titre", " ", 1), "scenario-text-invalid"),
            (witness.replace("\"parent\":\"A\"", "\"parent\":\"Z\""), "scenario-parent-missing"),
        ] {
            assert_eq!(ScenarioRegistry::parse(raw.as_bytes()).unwrap_err().code(), code);
        }
    }
}
