//! `swarm-rust swl`: read the SWL_ catalogue compiled into this binary.
use crate::{json_bytes, write_output, Arguments, CliError};
use serde::Serialize;
use serde_json::json;
use std::io::Write;
use swarm_engine::{swl_catalogue, swl_catalogue_sha256, SwlLiteState, SwlModule, SwlStage, SwlSwarmState};

/// Wire word of a closed enumeration, as it appears in the catalogue.
fn wire(value: impl Serialize) -> Result<String, CliError> {
    let value = serde_json::to_value(value).map_err(|e| CliError::Output(e.into()))?;
    Ok(value.as_str().unwrap_or_default().to_owned())
}

/// Plain text of one module, evidence and limits included.
fn describe(m: &SwlModule, language: &str) -> Result<String, CliError> {
    let say = |fr: &'static str, en: &'static str| if language == "en" { en } else { fr };
    let none = say("aucun", "none").to_owned();
    let lite = match (m.lite.state, &m.lite.result) {
        (SwlLiteState::Measured, Some(result)) => format!("{} ({})", result.get(language), m.lite.report.as_deref().unwrap_or_default()),
        (SwlLiteState::Listed, _) => say("déclaré ; résultats éventuels à lire dans Swarm-Lite", "declared; read any result in Swarm-Lite").into(),
        _ => say("campagne non finie, aucun résultat à citer", "campaign unfinished, no result to quote").into(),
    };
    let swarm = match m.swarm.state {
        SwlSwarmState::None => say("aucune preuve", "no evidence").to_owned(),
        SwlSwarmState::Tested => say("recette sans modèle ; effet sur un modèle non mesuré", "recipe without a model; effect on a model not measured").into(),
        SwlSwarmState::Replayed => format!("{} {}", say("rejoué avec un modèle, reçu", "replayed with a model, receipt"), m.swarm.receipt.as_deref().unwrap_or_default()),
    };
    let control = m.control.as_ref().map_or(none.clone(), |c| format!("{} [{}]", c.source, c.refusals.join(", ")));
    let mut text = format!(
        "{} r{}\n{}\n  {}: {} / {}\n  {}: {}{}\n  {}: {control}\n  {}: {}\n  {}: {}\n  Swarm-Lite: {lite}\n  Swarm: {swarm}\n",
        m.id, m.revision, m.title.get(language),
        say("Type / étape", "Kind / stage"), wire(m.kind)?, wire(m.stage)?,
        say("Origine", "Origin"), m.origin.case, m.origin.anomaly.as_ref().map(|a| format!(", {a}")).unwrap_or_default(),
        say("Contrôle", "Control"),
        say("Réglage", "Setting"), m.setting.as_ref().unwrap_or(&none),
        say("Recette", "Recipe"), m.recipe.as_deref().unwrap_or(say("aucune", "none")),
    );
    for limit in &m.limits {
        text += &format!("  {}: {}\n", say("Limite", "Limit"), limit.get(language));
    }
    Ok(text)
}

const HELP_FR: &str = "swarm-rust swl — scénarios Swarm-Lite portés dans Swarm, lecture seule\n  swarm-rust swl list [--json]\n  swarm-rust swl show ID [--json]\n  swarm-rust swl check [--json]\nLe catalogue est celui de ce binaire. Aucun projet n'est ouvert et aucune recette n'est lancée.\n";
const HELP_EN: &str = "swarm-rust swl — Swarm-Lite scenarios carried over to Swarm, read only\n  swarm-rust swl list [--json]\n  swarm-rust swl show ID [--json]\n  swarm-rust swl check [--json]\nThe catalogue is the one of this binary. No project is opened and no recipe is run.\n";

/// Whether every option given to `swl` is one it uses, each at most once. Works on
/// option names in their order, never on values: a default value is refused too.
pub(crate) fn closed_options(flags: &[String]) -> bool {
    let mut seen = std::collections::HashSet::new();
    flags.iter().all(|flag| {
        let name = if flag == "-h" { "--help" } else { flag.as_str() };
        matches!(name, "--json" | "--lang" | "--help") && seen.insert(name)
    })
}

/// Dispatch `swl list|check` and `swl show ID`, with `--json` and `--lang`.
///
/// Reads only the embedded catalogue: no Root is opened, nothing is written and
/// no module is activated. `check` confirms that the declarations are coherent;
/// it runs no recipe and says so. Any other argument is a usage error; an unknown
/// module refuses `swl-module-unknown`. Options this command does not use are
/// refused by `parse`, before any effect; help prints the usage of `swl` alone. A refusal is reported to the system
/// journal by the shared caller, like that of any other command.
pub(crate) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.help {
        write_output(out, if a.language == "en" { HELP_EN } else { HELP_FR }.as_bytes())?;
        return Ok(0);
    }
    let words: Vec<&str> = a.pos.iter().skip(1).map(String::as_str).collect();
    let refused = |e| CliError::Swl(Box::new(e));
    let catalogue = swl_catalogue().map_err(refused)?;
    let english = a.language == "en";
    let bytes = match words.as_slice() {
        ["list"] if a.json => json_bytes(&json!({"schema_version": 1, "catalogue_sha256": swl_catalogue_sha256(), "modules": catalogue.modules})).map_err(CliError::Output)?,
        ["list"] => {
            let mut text = String::new();
            for m in &catalogue.modules {
                text += &format!("{:<24} {:<10} {:<10} {}\n", m.id, wire(m.kind)?, wire(m.stage)?, m.title.get(&a.language));
            }
            text.into_bytes()
        }
        ["show", id] => {
            let module = catalogue.module(id).map_err(refused)?;
            if a.json {
                json_bytes(&json!({"schema_version": 1, "catalogue_sha256": swl_catalogue_sha256(), "module": module})).map_err(CliError::Output)?
            } else {
                describe(module, &a.language)?.into_bytes()
            }
        }
        ["check"] => {
            let count = |stage| catalogue.modules.iter().filter(|m| m.stage == stage).count();
            let (candidate, attached, replayed) = (count(SwlStage::Candidate), count(SwlStage::Attached), count(SwlStage::Replayed));
            if a.json {
                json_bytes(&json!({"schema_version": 1, "catalogue_sha256": swl_catalogue_sha256(), "declarations": "valid", "recipes": "not_run",
                    "candidate": candidate, "attached": attached, "replayed": replayed})).map_err(CliError::Output)?
            } else if english {
                format!("Declarations valid: {candidate} candidate, {attached} attached, {replayed} replayed. No recipe was run.\n").into_bytes()
            } else {
                format!("Déclarations valides : {candidate} candidats, {attached} rattachés, {replayed} rejoués. Aucune recette n'a été lancée.\n").into_bytes()
            }
        }
        _ => return Err(CliError::Usage),
    };
    write_output(out, &bytes)?;
    Ok(0)
}
