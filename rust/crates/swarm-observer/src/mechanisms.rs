//! Engine mechanisms: which one emits a refusal code, and what that means.
//!
//! Codes and places come from the sources at build time (`build.rs`). Families
//! are written by hand in `config/mechanism-families.json`. A family explains a
//! role; it does not prove that a given refusal is right.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, collections::BTreeSet, error::Error, fmt, sync::OnceLock};

const FAMILIES: &str = include_str!("../config/mechanism-families.json");
/// Table written by `build.rs`, in parts; unused parts are absent.
const CODES: [Option<&str>; 12] = [
    option_env!("SWARM_REFUSAL_CODES_0"), option_env!("SWARM_REFUSAL_CODES_1"), option_env!("SWARM_REFUSAL_CODES_2"),
    option_env!("SWARM_REFUSAL_CODES_3"), option_env!("SWARM_REFUSAL_CODES_4"), option_env!("SWARM_REFUSAL_CODES_5"),
    option_env!("SWARM_REFUSAL_CODES_6"), option_env!("SWARM_REFUSAL_CODES_7"), option_env!("SWARM_REFUSAL_CODES_8"),
    option_env!("SWARM_REFUSAL_CODES_9"), option_env!("SWARM_REFUSAL_CODES_10"), option_env!("SWARM_REFUSAL_CODES_11"),
];
/// The whole table; built once and kept for the life of the process.
fn table() -> &'static str {
    static TABLE: OnceLock<String> = OnceLock::new();
    TABLE.get_or_init(|| CODES.into_iter().flatten().collect())
}

/// One text in both product languages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    pub fr: String,
    pub en: String,
}
impl Text {
    /// Text of the requested language; anything but `en` is French.
    pub fn get(&self, language: &str) -> &str {
        if language == "en" { &self.en } else { &self.fr }
    }
    fn valid(&self) -> bool {
        [&self.fr, &self.en].iter().all(|t| !t.trim().is_empty() && !t.chars().any(char::is_control))
    }
}

/// Closed set of conclusions. `ProbableDefect` is never a confirmed bug: only
/// reading the code confirms one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Finished, or work under way as expected.
    NotBlocked,
    NormalWait,
    HumanDecision,
    IntendedProtection,
    EnvironmentOrSetting,
    ProbableDefect,
    NotEstablished,
}
impl Verdict {
    /// Reader-facing label.
    pub fn label(self, language: &str) -> &'static str {
        let (fr, en) = match self {
            Self::NotBlocked => ("Rien ne bloque", "Nothing is blocked"),
            Self::NormalWait => ("Attente normale", "Normal wait"),
            Self::HumanDecision => ("Décision humaine attendue", "Human decision expected"),
            Self::IntendedProtection => ("Protection voulue", "Intended protection"),
            Self::EnvironmentOrSetting => ("Environnement ou réglage", "Environment or setting"),
            Self::ProbableDefect => ("Anomalie probable", "Probable defect"),
            Self::NotEstablished => ("Non établi", "Not established"),
        };
        if language == "en" { en } else { fr }
    }
}

/// What a verdict rests on, so that a reader can weigh it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Recorded state of the mission, task or agent.
    ObservedState,
    /// Wording of the refusal code, by a rule of [`verdict_of_code`].
    CodeWording,
    /// Usual meaning of the mechanism.
    FamilyDefault,
    /// Nothing usable.
    None,
}

/// One engine mechanism.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Family {
    pub id: String,
    pub title: Text,
    /// Where it stands between the actors.
    pub place: Text,
    /// What enters the mechanism, and what it opens: the ends of the drawing.
    pub before: Text,
    pub after: Text,
    pub role: Text,
    /// Safe way forward; it never suggests bypassing a control.
    pub unblock: Text,
    pub default_verdict: Verdict,
    /// Beginnings of codes, whole words; the longest match wins.
    pub prefixes: Vec<String>,
    /// Beginnings of source paths, used when no prefix matches.
    pub paths: Vec<String>,
    /// Themes of the Swarm-Lite registry close to this mechanism. A shared theme
    /// suggests reading; it establishes no cause.
    pub scenario_themes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: i64,
    families: Vec<Family>,
}

/// Refusal of the embedded family file: a stable code, and the entry concerned.
#[derive(Debug)]
pub struct MechanismError {
    code: &'static str,
    entry: String,
}
impl MechanismError {
    /// Stable code, safe to display.
    pub fn code(&self) -> &'static str {
        self.code
    }
}
impl fmt::Display for MechanismError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.entry)
    }
}
impl Error for MechanismError {}

/// Parse and check a family file. Every refusal names the first broken entry.
fn parse(raw: &str) -> Result<Vec<Family>, MechanismError> {
    let refuse = |code, entry: &str| MechanismError { code, entry: entry.to_owned() };
    let document: Document = serde_json::from_str(raw).map_err(|e| refuse("mechanism-families-invalid", &e.to_string()))?;
    if document.schema_version != 1 {
        return Err(refuse("mechanism-families-schema-unsupported", &document.schema_version.to_string()));
    }
    let (mut ids, mut keys) = (BTreeSet::new(), BTreeSet::new());
    for f in &document.families {
        if !ids.insert(&f.id) || f.id.is_empty() {
            return Err(refuse("mechanism-family-duplicate", &f.id));
        }
        if ![&f.title, &f.place, &f.before, &f.after, &f.role, &f.unblock].iter().all(|t| t.valid()) {
            return Err(refuse("mechanism-family-text-invalid", &f.id));
        }
        for key in f.prefixes.iter().chain(&f.paths) {
            if key.is_empty() || !keys.insert(key) {
                return Err(refuse("mechanism-family-key-ambiguous", key));
            }
        }
    }
    Ok(document.families)
}

/// The embedded families, checked once.
pub fn families() -> Result<&'static [Family], &'static MechanismError> {
    static PARSED: OnceLock<Result<Vec<Family>, MechanismError>> = OnceLock::new();
    PARSED.get_or_init(|| parse(FAMILIES)).as_ref().map(Vec::as_slice)
}

/// Every extracted code with its `path:line` places.
pub fn known_codes() -> &'static BTreeMap<&'static str, Vec<&'static str>> {
    static TABLE: OnceLock<BTreeMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut entries = table().split('|');
        let paths: Vec<_> = entries.next().unwrap_or_default().split(' ').collect();
        // Kept for the process, like the table: `path:line` is not stored as such.
        let place = |p: &str| -> Option<&'static str> {
            let (path, line) = p.split_once(':')?;
            Some(String::leak(format!("{}:{line}", paths.get(path.parse::<usize>().ok()?)?)))
        };
        entries.filter_map(|e| e.split_once(' ')).map(|(code, places)| (code, places.split(' ').filter_map(place).collect())).collect()
    })
}

/// Known codes quoted in a text, in order and without repetition. Only exact
/// codes of the sources count: an ordinary hyphenated word is ignored.
pub fn codes_in(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for word in text.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')) {
        if let Some((code, _)) = known_codes().get_key_value(word) {
            if !found.contains(code) {
                found.push(*code);
            }
        }
    }
    found
}

/// SHA-256 of the families and codes compiled into this binary.
pub fn catalogue_sha256() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| format!("{:x}", Sha256::new().chain_update(FAMILIES).chain_update([0]).chain_update(table()).finalize()))
}

/// Whether `code` begins with the whole words of `prefix`.
fn begins(code: &str, prefix: &str) -> bool {
    code.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Family of a code: longest code prefix, else longest source path.
fn family_of<'a>(families: &'a [Family], code: &str, places: &[&str]) -> Option<&'a Family> {
    let longest = |keys: fn(&Family) -> &Vec<String>, matches: &dyn Fn(&str) -> bool| {
        families
            .iter()
            .flat_map(|f| keys(f).iter().map(move |k| (k, f)))
            .filter(|(k, _)| matches(k))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, f)| f)
    };
    longest(|f| &f.prefixes, &|k| begins(code, k)).or_else(|| longest(|f| &f.paths, &|k| places.iter().any(|p| p.starts_with(k))))
}

/// Verdict carried by the wording of a code, when it is explicit.
///
/// These words are the engine's own naming conventions. A code outside them
/// keeps the default of its family.
fn verdict_of_code(code: &str) -> Option<Verdict> {
    let has = |words: &[&str]| words.iter().any(|w| contains_words(code, w));
    // These words also name settings (`…-busy-timeout-…`): final position only.
    let ends = |word: &str| code.strip_suffix(word).is_some_and(|head| head.ends_with('-'));
    if has(&["unported", "not-ported", "outcome-unknown", "effect-uncertain", "commit-uncertain"]) {
        Some(Verdict::ProbableDefect)
    } else if ends("busy") || has(&["waiting", "in-progress"]) {
        Some(Verdict::NormalWait)
    } else if has(&["decision-required", "confirmation-required", "approval-required", "consent-required", "exhausted"]) {
        Some(Verdict::HumanDecision)
    } else if has(&["stale", "denied", "mismatch", "conflict", "revoked", "forbidden", "read-only", "not-admitted"]) {
        Some(Verdict::IntendedProtection)
    } else if has(&["unavailable", "not-configured", "disabled", "insufficient"]) || ends("storage") || ends("timeout") {
        Some(Verdict::EnvironmentOrSetting)
    } else {
        None
    }
}

/// Whether the whole words of `words` appear in `code`, at any place.
fn contains_words(code: &str, words: &str) -> bool {
    code.match_indices(words).any(|(at, _)| (at == 0 || code[..at].ends_with('-')) && begins(&code[at..], words))
}

/// What the catalogue knows about one code.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CodeExplanation {
    pub code: String,
    /// Whether this binary's sources contain the code.
    pub catalogued: bool,
    pub family: Option<&'static Family>,
    pub verdict: Verdict,
    pub basis: Basis,
    /// `path:line` places, relative to `rust/crates`.
    pub places: Vec<&'static str>,
}

/// Explain one code. An unknown code keeps `catalogued: false` and never
/// borrows a family from its spelling: the verdict is then `NotEstablished`.
pub fn explain_code(code: &str) -> Result<CodeExplanation, &'static MechanismError> {
    let families = families()?;
    let Some(places) = known_codes().get(code) else {
        return Ok(CodeExplanation {
            code: code.to_owned(), catalogued: false, family: None,
            verdict: Verdict::NotEstablished, basis: Basis::None, places: Vec::new(),
        });
    };
    let family = family_of(families, code, places);
    let (verdict, basis) = match (verdict_of_code(code), family) {
        (Some(v), _) => (v, Basis::CodeWording),
        (None, Some(f)) => (f.default_verdict, Basis::FamilyDefault),
        (None, None) => (Verdict::NotEstablished, Basis::None),
    };
    Ok(CodeExplanation { code: code.to_owned(), catalogued: true, family, verdict, basis, places: places.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(id: &str, prefixes: &[&str], paths: &[&str]) -> String {
        let t = r#"{"fr":"x","en":"x"}"#;
        format!(
            r#"{{"id":"{id}","title":{t},"place":{t},"before":{t},"after":{t},"role":{t},"unblock":{t},"default_verdict":"not_established","prefixes":{prefixes:?},"paths":{paths:?},"scenario_themes":[]}}"#
        )
    }
    fn document(families: &[String]) -> String {
        format!(r#"{{"schema_version":1,"families":[{}]}}"#, families.join(","))
    }

    /// The gate of the catalogue: a new refusal must be given a mechanism.
    #[test]
    fn every_extracted_code_has_a_family() {
        let families = families().unwrap();
        assert!(known_codes().len() > 1000, "extraction collected {}", known_codes().len());
        assert!(known_codes().values().all(|places| !places.is_empty()), "every code keeps its place");
        let missing: Vec<_> = known_codes()
            .iter()
            .filter(|(code, places)| family_of(families, code, places).is_none())
            .map(|(code, places)| format!("{code} ({})", places[0]))
            .collect();
        assert!(missing.is_empty(), "{} codes without a mechanism family:\n{}", missing.len(), missing.join("\n"));
    }

    /// A key that matches nothing is a stale description.
    #[test]
    fn every_family_key_is_used() {
        let all: Vec<_> = known_codes().iter().collect();
        for f in families().unwrap() {
            for p in &f.prefixes {
                assert!(all.iter().any(|(code, _)| begins(code, p)), "unused prefix {p} in {}", f.id);
            }
            for p in &f.paths {
                assert!(all.iter().any(|(_, places)| places.iter().any(|x| x.starts_with(p.as_str()))), "unused path {p} in {}", f.id);
            }
        }
    }

    #[test]
    fn a_real_code_is_located_and_an_unknown_one_is_not_guessed() {
        let known = explain_code("cockpit-planning-projection-unported").unwrap();
        assert!(known.catalogued);
        assert_eq!((known.verdict, known.basis), (Verdict::ProbableDefect, Basis::CodeWording));
        assert!(known.places.iter().any(|p| p.starts_with("swarm-engine/src/root_store/cockpit_snapshot.rs:")));
        // Same first word as a real family, yet absent from the sources.
        let unknown = explain_code("cockpit-invented-by-a-model").unwrap();
        assert!(!unknown.catalogued && unknown.family.is_none() && unknown.places.is_empty());
        assert_eq!((unknown.verdict, unknown.basis), (Verdict::NotEstablished, Basis::None));
    }

    #[test]
    fn wording_rules_match_whole_words_only() {
        assert_eq!(verdict_of_code("agent-storage-busy"), Some(Verdict::NormalWait));
        assert_eq!(verdict_of_code("agent-execution-context-stale"), Some(Verdict::IntendedProtection));
        assert_eq!(verdict_of_code("reviewer-budget-exhausted"), Some(Verdict::HumanDecision));
        assert_eq!(verdict_of_code("work-storage"), Some(Verdict::EnvironmentOrSetting));
        assert_eq!(verdict_of_code("agent-staleness-report"), None);
        assert_eq!(verdict_of_code("settings-sqlite-busy-timeout-representation"), None);
        assert_eq!(verdict_of_code("agent-document-invalid"), None);
    }

    #[test]
    fn longest_prefix_wins_and_path_is_the_fallback() {
        let raw = document(&[family("a", &["task"], &["engine/src/gate"]), family("b", &["task-budget"], &[])]);
        let families = parse(&raw).unwrap();
        let of = |code: &str, place: &str| family_of(&families, code, &[place]).map(|f| f.id.clone());
        assert_eq!(of("task-missing", "z").as_deref(), Some("a"));
        assert_eq!(of("task-budget-low", "z").as_deref(), Some("b"));
        assert_eq!(of("tasks-missing", "z"), None);
        assert_eq!(of("weight-invalid", "engine/src/gate_evaluation.rs:4").as_deref(), Some("a"));
    }

    #[test]
    fn a_family_file_is_refused_for_its_own_defect() {
        assert_eq!(parse(&document(&[family("a", &["x"], &[])])).unwrap().len(), 1);
        for (raw, code) in [
            ("{}".to_owned(), "mechanism-families-invalid"),
            (document(&[]).replace(":1,", ":2,"), "mechanism-families-schema-unsupported"),
            (document(&[family("a", &["x"], &[]), family("a", &["y"], &[])]), "mechanism-family-duplicate"),
            (document(&[family("a", &["x"], &[]), family("b", &["x"], &[])]), "mechanism-family-key-ambiguous"),
            (document(&[family("a", &["x"], &[]).replacen(r#""fr":"x""#, r#""fr":" ""#, 1)]), "mechanism-family-text-invalid"),
        ] {
            assert_eq!(parse(&raw).unwrap_err().code(), code);
        }
    }
}
