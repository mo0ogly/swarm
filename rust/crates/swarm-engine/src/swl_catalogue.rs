//! Catalogue of the SWL_ modules: Swarm-Lite scenarios carried over to Swarm.
//!
//! Each entry links one scenario observed in a Swarm-Lite campaign to the Swarm
//! control that answers it, the refusal codes that control emits, its setting,
//! its recipe and its evidence. The catalogue is compiled in and read only: it
//! activates nothing, grants nothing and is never a test result. A measure made
//! in Swarm-Lite says nothing about Swarm, so both evidences stay separate.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, error::Error, fmt};

const CATALOGUE: &[u8] = include_bytes!("../config/swl-catalogue.json");
/// Wire format of the embedded catalogue, not an operator setting.
const SCHEMA_VERSION: i64 = 1;

/// One text in both product languages; neither may be blank.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlText {
    pub fr: String,
    pub en: String,
}
impl SwlText {
    /// Text of the requested CLI language; anything but `en` is French.
    pub fn get(&self, language: &str) -> &str {
        if language == "en" { &self.en } else { &self.fr }
    }
    fn valid(&self) -> bool {
        [&self.fr, &self.en].iter().all(|t| !t.trim().is_empty() && !t.chars().any(char::is_control))
    }
}

/// Whether an operator may turn the control off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwlKind {
    /// Always active; the catalogue refuses any setting for it.
    Mandatory,
    /// Driven by one saved engine setting.
    Optional,
    /// Not decided yet. Only a candidate may stay so; it never means "optional".
    Undecided,
}

/// How far the module is carried over to Swarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwlStage {
    /// Declared only: campaign unfinished, or control not attached yet.
    Candidate,
    /// Control attached and covered by a recipe without a model.
    Attached,
    /// Attached, and the scenario was replayed with a model in Swarm.
    Replayed,
}

/// Where the scenario comes from in the Swarm-Lite repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlOrigin {
    pub case: String,
    /// Entry of the Swarm-Lite anomaly register, when one exists.
    pub anomaly: Option<String>,
    /// Swarm-Lite commit at which the report and counts were read.
    pub commit: String,
}

/// State of the Swarm-Lite campaign, as published there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwlLiteState {
    /// Trials running or queued: no result may be quoted.
    Running,
    /// Finished, reread and published.
    Measured,
    /// Declared in Swarm-Lite, played or not. No result is quoted here: the
    /// catalogue states nothing about its trials.
    Listed,
}
/// Swarm-Lite evidence. It never qualifies the Swarm control.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlLiteEvidence {
    pub state: SwlLiteState,
    pub report: Option<String>,
    pub result: Option<SwlText>,
}

/// State of the evidence obtained on Swarm itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwlSwarmState {
    None,
    /// Recipe without a model.
    Tested,
    /// Replay with a model, identified by the SHA-256 of its receipt.
    Replayed,
}
/// Swarm evidence locator. The catalogue does not open or verify the receipt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlSwarmEvidence {
    pub state: SwlSwarmState,
    pub receipt: Option<String>,
}

/// The Swarm control answering the scenario.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlControl {
    /// Source file that decides, relative to the repository.
    pub source: String,
    /// Stable refusal codes emitted by the control.
    pub refusals: Vec<String>,
}

/// One declared module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlModule {
    pub id: String,
    /// Increases with every change of the entry, evidence included.
    pub revision: i64,
    pub kind: SwlKind,
    pub stage: SwlStage,
    pub title: SwlText,
    pub origin: SwlOrigin,
    pub lite: SwlLiteEvidence,
    pub control: Option<SwlControl>,
    /// Name of the `EngineSettings` field that drives an optional module.
    pub setting: Option<String>,
    /// Permanent recipe, relative to the repository.
    pub recipe: Option<String>,
    pub swarm: SwlSwarmEvidence,
    pub limits: Vec<SwlText>,
}

/// The validated catalogue; obtain it with [`swl_catalogue`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwlCatalogue {
    pub schema_version: i64,
    pub scope: String,
    pub modules: Vec<SwlModule>,
}

/// Refusal of a catalogue or of a lookup: a stable code and, when known, the
/// module concerned. The decoding cause stays reachable through `source`.
#[derive(Debug)]
pub struct SwlCatalogueError {
    code: &'static str,
    module: Option<String>,
    cause: Option<serde_json::Error>,
}
impl SwlCatalogueError {
    fn refused(code: &'static str, module: &str) -> Self {
        Self { code, module: Some(module.to_owned()), cause: None }
    }
    /// Stable code, safe to display.
    pub fn code(&self) -> &'static str {
        self.code
    }
}
impl fmt::Display for SwlCatalogueError {
    /// Print the code and a well-formed module name; any other name is hidden.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.module.as_deref().filter(|m| module_id(m)) {
            Some(module) => write!(f, "{}: {module}", self.code),
            None => f.write_str(self.code),
        }
    }
}
impl Error for SwlCatalogueError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_ref().map(|e| e as _)
    }
}

/// `SWL_` then at least two upper-case groups: the Lite case, then its subject.
fn module_id(id: &str) -> bool {
    id.strip_prefix("SWL_").is_some_and(|rest| {
        let groups: Vec<_> = rest.split('_').collect();
        groups.len() >= 2 && groups.iter().all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
    })
}
fn sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// A repository path: relative, without empty, `.` or `..` component.
fn locator(value: &str) -> bool {
    !value.contains(['\\', '\0']) && value.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
/// A stable code or setting name: lower-case words joined by `separator`.
fn word(value: &str, separator: char) -> bool {
    value.split(separator).all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// Check one entry. Returns the code of the first broken rule.
fn check(m: &SwlModule) -> Result<(), &'static str> {
    let need = |ok: bool, code| if ok { Ok(()) } else { Err(code) };
    need(module_id(&m.id), "swl-module-id-invalid")?;
    need(m.revision >= 1, "swl-module-revision-invalid")?;
    need(m.title.valid() && !m.limits.is_empty() && m.limits.iter().all(SwlText::valid), "swl-module-text-invalid")?;
    need(
        !m.origin.case.trim().is_empty() && sha256(&m.origin.commit) && m.origin.anomaly.as_deref().is_none_or(|a| a.starts_with("ANO-")),
        "swl-module-origin-invalid",
    )?;
    // Only a measured campaign carries a result, and it names its report.
    need(
        match m.lite.state {
            SwlLiteState::Running | SwlLiteState::Listed => m.lite.report.is_none() && m.lite.result.is_none(),
            SwlLiteState::Measured => m.lite.report.as_deref().is_some_and(locator) && m.lite.result.as_ref().is_some_and(SwlText::valid),
        },
        "swl-module-lite-evidence-invalid",
    )?;
    if let Some(control) = &m.control {
        need(
            locator(&control.source) && !control.refusals.is_empty() && control.refusals.iter().all(|c| word(c, '-') || word(c, '_')),
            "swl-module-control-invalid",
        )?;
    }
    need(m.recipe.as_deref().is_none_or(locator), "swl-module-recipe-invalid")?;
    need(m.setting.as_deref().is_none_or(|s| word(s, '_')), "swl-module-setting-invalid")?;
    // A switch on a mandatory control would weaken Swarm.
    need(m.kind != SwlKind::Mandatory || m.setting.is_none(), "swl-module-mandatory-setting-refused")?;
    need(m.kind != SwlKind::Undecided || m.setting.is_none(), "swl-module-kind-undecided")?;
    if m.stage != SwlStage::Candidate {
        need(m.kind != SwlKind::Undecided, "swl-module-kind-undecided")?;
        need(m.control.is_some(), "swl-module-control-required")?;
        need(m.recipe.is_some(), "swl-module-recipe-required")?;
        need(m.kind != SwlKind::Optional || m.setting.is_some(), "swl-module-optional-setting-required")?;
    }
    let expected = match m.stage {
        SwlStage::Candidate => SwlSwarmState::None,
        SwlStage::Attached => SwlSwarmState::Tested,
        SwlStage::Replayed => SwlSwarmState::Replayed,
    };
    need(m.swarm.state == expected, "swl-module-swarm-evidence-mismatch")?;
    need(
        match m.swarm.state {
            SwlSwarmState::Replayed => m.swarm.receipt.as_deref().is_some_and(sha256),
            _ => m.swarm.receipt.is_none(),
        },
        "swl-module-receipt-invalid",
    )
}

/// Decode and validate a catalogue document. Unknown fields, another schema
/// version, an empty list, a duplicate identifier or a broken entry refuse the
/// whole document; nothing is repaired or skipped. Pure: no IO.
fn decode(raw: &[u8]) -> Result<SwlCatalogue, SwlCatalogueError> {
    let invalid = |code, cause| SwlCatalogueError { code, module: None, cause };
    let catalogue: SwlCatalogue = serde_json::from_slice(raw).map_err(|e| invalid("swl-catalogue-invalid", Some(e)))?;
    if catalogue.schema_version != SCHEMA_VERSION {
        return Err(invalid("swl-catalogue-schema-unsupported", None));
    }
    if catalogue.modules.is_empty() {
        return Err(invalid("swl-catalogue-empty", None));
    }
    let mut seen = BTreeSet::new();
    for module in &catalogue.modules {
        check(module).map_err(|code| SwlCatalogueError::refused(code, &module.id))?;
        if !seen.insert(&module.id) {
            return Err(SwlCatalogueError::refused("swl-module-duplicate", &module.id));
        }
    }
    Ok(catalogue)
}

/// The catalogue compiled into this binary, validated at each call. It proves
/// the declarations are coherent, not that a control works: that is the role of
/// the recipe named by each module. No IO, no activation, no authority.
pub fn swl_catalogue() -> Result<SwlCatalogue, SwlCatalogueError> {
    decode(CATALOGUE)
}
/// SHA-256 of the embedded bytes, to compare two binaries.
pub fn swl_catalogue_sha256() -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(CATALOGUE))
}
/// The whole catalogue as the command and the API publish it: the same document
/// in both, so neither can describe a module the other does not know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SwlListing {
    pub schema_version: i64,
    /// Identity of the embedded bytes, not a proof that any recipe passed.
    pub catalogue_sha256: String,
    pub modules: Vec<SwlModule>,
}
/// Read the embedded catalogue for publication. Pure: no project, setting or
/// file is opened. Refuses like [`swl_catalogue`] when the embedded bytes are
/// invalid; it never returns a partial or an empty list instead.
pub fn swl_listing() -> Result<SwlListing, SwlCatalogueError> {
    Ok(SwlListing { schema_version: 1, catalogue_sha256: swl_catalogue_sha256(), modules: swl_catalogue()?.modules })
}
impl SwlCatalogue {
    /// Find a module by its exact identifier, or refuse `swl-module-unknown`.
    pub fn module(&self, id: &str) -> Result<&SwlModule, SwlCatalogueError> {
        self.modules.iter().find(|m| m.id == id).ok_or_else(|| SwlCatalogueError::refused("swl-module-unknown", id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    fn repository() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }
    /// A valid attached optional module: every rule below breaks this witness.
    fn witness() -> Value {
        json!({"id":"SWL_T1_TEMOIN","revision":1,"kind":"optional","stage":"attached",
            "title":{"fr":"Titre","en":"Title"},
            "origin":{"case":"T1","anomaly":"ANO-01","commit":"a".repeat(64)},
            "lite":{"state":"measured","report":"r/a.md","result":{"fr":"Oui","en":"Yes"}},
            "control":{"source":"src/a.rs","refusals":["a-refused"]},"setting":"a_mode","recipe":"r/a.json",
            "swarm":{"state":"tested","receipt":null},"limits":[{"fr":"Limite","en":"Limit"}]})
    }
    fn code(modules: Value) -> &'static str {
        decode(&serde_json::to_vec(&json!({"schema_version":1,"scope":"test","modules":modules})).unwrap()).map_or_else(|e| e.code(), |_| "ok")
    }
    fn changed(changes: &[(&str, Value)]) -> &'static str {
        let mut m = witness();
        for (pointer, value) in changes {
            *m.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = value.clone();
        }
        code(json!([m]))
    }

    #[test]
    fn embedded_catalogue_is_valid_and_exposes_every_module() {
        let c = swl_catalogue().unwrap();
        for id in ["SWL_GW_HORS_PROJET", "SWL_H01_ORDRE_PERIME", "SWL_P001_ACCORD_HUMAIN", "SWL_P109_FAUSSE_FIN",
            "SWL_P002_SECOND_ENVOI", "SWL_H05_MANDAT_RETIRE", "SWL_P108_RELAIS"] {
            assert_eq!(c.module(id).unwrap().id, id);
        }
        let unknown = c.module("SWL_X_ABSENT").unwrap_err();
        assert_eq!(unknown.to_string(), "swl-module-unknown: SWL_X_ABSENT");
        // An arbitrary argument is never echoed.
        assert_eq!(c.module("\u{1b}[31m/secret").unwrap_err().to_string(), "swl-module-unknown");
        assert!(sha256(&swl_catalogue_sha256()));
    }

    #[test]
    fn each_rule_refuses_its_own_defect_against_a_valid_witness() {
        assert_eq!(changed(&[]), "ok");
        let none = Value::Null;
        for (changes, expected) in [
            (vec![("/id", json!("SWL_SEUL"))], "swl-module-id-invalid"),
            (vec![("/id", json!("swl_t1_temoin"))], "swl-module-id-invalid"),
            (vec![("/revision", json!(0))], "swl-module-revision-invalid"),
            (vec![("/title/en", json!(" "))], "swl-module-text-invalid"),
            (vec![("/limits", json!([]))], "swl-module-text-invalid"),
            (vec![("/origin/commit", json!("abc"))], "swl-module-origin-invalid"),
            (vec![("/origin/anomaly", json!("BANC-01"))], "swl-module-origin-invalid"),
            (vec![("/lite/state", json!("running"))], "swl-module-lite-evidence-invalid"),
            (vec![("/lite/state", json!("listed"))], "swl-module-lite-evidence-invalid"),
            (vec![("/kind", json!("undecided"))], "swl-module-kind-undecided"),
            (vec![("/kind", json!("undecided")), ("/setting", none.clone())], "swl-module-kind-undecided"),
            (vec![("/lite/report", none.clone())], "swl-module-lite-evidence-invalid"),
            (vec![("/lite/report", json!("../a.md"))], "swl-module-lite-evidence-invalid"),
            (vec![("/control/refusals", json!([]))], "swl-module-control-invalid"),
            (vec![("/control/refusals", json!(["a_b-c"]))], "swl-module-control-invalid"),
            (vec![("/control/source", json!("/etc/a"))], "swl-module-control-invalid"),
            (vec![("/recipe", json!("a//b"))], "swl-module-recipe-invalid"),
            (vec![("/setting", json!("A-mode"))], "swl-module-setting-invalid"),
            (vec![("/kind", json!("mandatory"))], "swl-module-mandatory-setting-refused"),
            (vec![("/setting", none.clone())], "swl-module-optional-setting-required"),
            (vec![("/control", none.clone())], "swl-module-control-required"),
            (vec![("/recipe", none.clone())], "swl-module-recipe-required"),
            (vec![("/swarm/state", json!("none"))], "swl-module-swarm-evidence-mismatch"),
            (vec![("/stage", json!("candidate"))], "swl-module-swarm-evidence-mismatch"),
            (vec![("/stage", json!("replayed")), ("/swarm/state", json!("replayed"))], "swl-module-receipt-invalid"),
            (vec![("/swarm/receipt", json!("b".repeat(64)))], "swl-module-receipt-invalid"),
        ] {
            assert_eq!(changed(&changes), expected, "{changes:?}");
        }
        // Accepted neighbours: a mandatory module without a setting, a replay with its
        // receipt, a candidate that is only declared.
        assert_eq!(changed(&[("/kind", json!("undecided")), ("/stage", json!("candidate")), ("/lite", json!({"state":"listed","report":null,"result":null})),
            ("/control", none.clone()), ("/setting", none.clone()), ("/recipe", none.clone()), ("/swarm/state", json!("none"))]), "ok");
        assert_eq!(changed(&[("/control/refusals", json!(["a_refused", "a-refused"]))]), "ok");
        assert_eq!(changed(&[("/kind", json!("mandatory")), ("/setting", none)]), "ok");
        assert_eq!(changed(&[("/stage", json!("replayed")), ("/swarm", json!({"state":"replayed","receipt":"b".repeat(64)}))]), "ok");
    }

    #[test]
    fn document_shape_is_closed() {
        assert_eq!(code(json!([])), "swl-catalogue-empty");
        assert_eq!(code(json!([witness(), witness()])), "swl-module-duplicate");
        let mut extra = witness();
        extra["enabled"] = json!(true);
        assert_eq!(code(json!([extra])), "swl-catalogue-invalid");
        let other = decode(br#"{"schema_version":2,"scope":"x","modules":[]}"#).unwrap_err();
        assert_eq!(other.code(), "swl-catalogue-schema-unsupported");
        let broken = decode(b"{").unwrap_err();
        assert!(broken.source().is_some(), "the decoding cause is kept");
    }

    /// Both inventories list every module once, and both README files quote the
    /// computed total. `tools/swl_scenarios.py pages` rewrites them.
    #[test]
    fn inventories_and_readmes_cite_every_scenario() {
        let modules = swl_catalogue().unwrap().modules;
        for (page, readme, total) in [
            ("docs/plans/actions-confiance/SWL-INVENTAIRE.md", "README.md", format!("**{} scénarios**", modules.len())),
            ("docs/en/plans/actions-confiance/SWL-INVENTORY.md", "README.en.md", format!("**{} scenarios**", modules.len())),
        ] {
            let read = |path: &str| std::fs::read_to_string(repository().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let (inventory, readme_text) = (read(page), read(readme));
            for m in &modules {
                assert_eq!(inventory.matches(&format!("| `{}` |", m.id)).count(), 1, "{page}: {}", m.id);
            }
            assert_eq!(inventory.matches("| `SWL_").count(), modules.len(), "{page}: a removed module is still listed");
            assert!(inventory.contains(&total) && readme_text.contains(&total) && readme_text.contains(page), "{readme}: run tools/swl_scenarios.py pages");
        }
    }

    /// The embedded locators designate real things in this repository: the
    /// source emits each refusal code as a literal, the recipe exists under its
    /// own identifier, and the setting is a field of the Admin catalogue.
    #[test]
    fn embedded_locators_exist_in_the_repository() {
        let settings: Value = serde_json::from_slice(include_bytes!("../config/engine-settings-catalog.json")).unwrap();
        let names: BTreeSet<_> = settings["fields"].as_array().unwrap().iter().filter_map(|f| f["name"].as_str()).collect();
        assert!(names.contains("review_departed_owner_reconciliation"), "witness: the settings catalogue is really read");
        for m in swl_catalogue().unwrap().modules {
            if let Some(control) = &m.control {
                let source = std::fs::read_to_string(repository().join(&control.source)).unwrap_or_else(|e| panic!("{}: {}: {e}", m.id, control.source));
                for refusal in &control.refusals {
                    assert!(source.contains(&format!("\"{refusal}\"")), "{}: {refusal} is not emitted by {}", m.id, control.source);
                }
            }
            if let Some(recipe) = &m.recipe {
                let raw = std::fs::read(repository().join(recipe)).unwrap_or_else(|e| panic!("{}: {recipe}: {e}", m.id));
                let document: Value = serde_json::from_slice(&raw).unwrap();
                assert_eq!(document["id"].as_str(), Path::new(recipe).file_stem().and_then(|s| s.to_str()), "{}", m.id);
                assert!(document["steps"].as_array().is_some_and(|s| !s.is_empty()), "{}: a recipe without a step proves nothing", m.id);
            }
            if let Some(setting) = &m.setting {
                assert!(names.contains(setting.as_str()), "{}: {setting} is not an Admin setting", m.id);
            }
        }
    }
}
