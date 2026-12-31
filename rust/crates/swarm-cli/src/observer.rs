//! `swarm-rust observer`: why is this blocked, and what helps?
//!
//! Reads only, except `scenarios import`, `feedback` and `knowledge apply`,
//! which write the observer's own documents.
use crate::{json_bytes, work_reader, write_output, Arguments, CliError};
use std::io::Write;
use swarm_engine::{RootStore, SystemEnvironment, WorkEnvironment};
use swarm_observer::{
    change_knowledge, dossier, explain_code, import_scenarios, record_feedback, report, scenarios, CodeExplanation, ObserverError, Report, Sheet,
};

const HELP_FR: &str = "swarm-rust observer — pourquoi ça bloque ? Lecture seule, sauf « import », « feedback » et « apply »\n  swarm-rust observer explain CODE [--json]                 mécanisme d'un code de refus, sans projet\n  swarm-rust observer diagnose TRAVAIL [SUJET] [--json]     fiches de la mission, des tâches et des agents\n  swarm-rust observer dossier TRAVAIL SUJET                 texte à transmettre à un analyste\n  swarm-rust observer scenarios show [--json]               scénarios Swarm-Lite importés\n  swarm-rust observer scenarios import --input FICHIER      remplace les scénarios après contrôle\n  swarm-rust observer feedback --input FICHIER              avis d'un lecteur, avec ou sans leçon proposée\n  swarm-rust observer knowledge show                        avis, leçons, modèle dédié et statistiques (JSON)\n  swarm-rust observer knowledge apply --input FICHIER       décision sur une leçon ou choix du modèle dédié\nSUJET est l'identifiant du travail, d'une tâche ou d'un agent. Aucune commande n'appelle une IA ni ne débloque une mission.\n";
const HELP_EN: &str = "swarm-rust observer — why is this blocked? Read only, except \"import\", \"feedback\" and \"apply\"\n  swarm-rust observer explain CODE [--json]                 mechanism of a refusal code, no project needed\n  swarm-rust observer diagnose WORK [SUBJECT] [--json]      sheets of the mission, its tasks and agents\n  swarm-rust observer dossier WORK SUBJECT                  text to hand over to an analyst\n  swarm-rust observer scenarios show [--json]               imported Swarm-Lite scenarios\n  swarm-rust observer scenarios import --input FILE         replace the scenarios once checked\n  swarm-rust observer feedback --input FILE                 a reader's rating, with or without a proposed lesson\n  swarm-rust observer knowledge show                        ratings, lessons, dedicated model and figures (JSON)\n  swarm-rust observer knowledge apply --input FILE          decide on a lesson or choose the dedicated model\nSUBJECT is the identifier of the work, of a task or of an agent. No command calls an AI or unblocks a mission.\n";

fn observer(e: ObserverError) -> CliError {
    CliError::Observer(Box::new(e))
}
fn plain(a: &Arguments) -> bool {
    a.output.is_empty() && a.task.is_empty() && a.phase == "delivery" && !a.server
}

/// Help and `explain CODE`: compiled knowledge, no Root. An unknown code is an
/// answer (`catalogued: false`), not a failure.
pub(crate) fn knowledge(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.help {
        write_output(out, if a.language == "en" { HELP_EN } else { HELP_FR }.as_bytes())?;
        return Ok(0);
    }
    let [_, _, code] = a.pos.as_slice() else { return Err(CliError::Usage) };
    if !plain(a) || !a.input.is_empty() {
        return Err(CliError::Usage);
    }
    let explained = explain_code(code).map_err(|e| observer(ObserverError::Mechanisms(e)))?;
    let bytes = if a.json { json_bytes(&explained).map_err(CliError::Output)? } else { describe_code(&explained, &a.language).into_bytes() };
    write_output(out, &bytes)?;
    Ok(0)
}

fn describe_code(c: &CodeExplanation, language: &str) -> String {
    let say = |fr: &'static str, en: &'static str| if language == "en" { en } else { fr };
    if !c.catalogued {
        // The argument is echoed without control characters.
        let code: String = c.code.chars().filter(|c| !c.is_control()).collect();
        return format!("{code}\n  {}\n", say("Code non répertorié dans cette version de Swarm. Aucune cause n'est supposée.", "Code not catalogued in this version of Swarm. No cause is assumed."));
    }
    let mut text = format!("{}\n  Verdict: {}\n", c.code, c.verdict.label(language));
    if let Some(f) = c.family {
        text += &format!(
            "  {}: {} — {}\n  {}: {}\n  {}: {}\n", say("Mécanisme", "Mechanism"), f.title.get(language), f.place.get(language),
            say("Rôle", "Role"), f.role.get(language), say("Pour avancer", "Way forward"), f.unblock.get(language),
        );
    }
    text + &format!("  Source: {}\n", c.places.join(", "))
}

/// Dispatch the project operations. `diagnose` and `dossier` pass the reader
/// check of the Work before reading and again before printing.
pub(crate) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let words: Vec<&str> = a.pos.iter().skip(1).map(String::as_str).collect();
    if !plain(a) || !a.input.is_empty() && !matches!(words.as_slice(), ["scenarios", "import"] | ["knowledge", "apply"] | ["feedback"]) {
        return Err(CliError::Usage);
    }
    match words.as_slice() {
        ["diagnose", work] => work_reader::serve(a, out, work, |store| {
            let report = report(store, work, true).map_err(observer)?;
            if a.json { json_bytes(&report).map_err(CliError::Output) } else { Ok(describe(&report, None, &a.language)?.into_bytes()) }
        }),
        ["diagnose", work, subject] => work_reader::serve(a, out, work, |store| {
            let report = report(store, work, true).map_err(observer)?;
            let sheet = find(&report, subject)?;
            if a.json { json_bytes(sheet).map_err(CliError::Output) } else { Ok(describe(&report, Some(sheet), &a.language)?.into_bytes()) }
        }),
        ["dossier", work, subject] if !a.json => work_reader::serve(a, out, work, |store| {
            let report = report(store, work, true).map_err(observer)?;
            Ok(dossier(&report, find(&report, subject)?, &a.language).into_bytes())
        }),
        ["scenarios", "show"] => with_root(a, false, out, |store| {
            let summary = scenarios(store).map_err(observer)?.map(|(registry, raw)| registry.summary(&raw));
            if a.json {
                return json_bytes(&serde_json::json!({"schema_version": 1, "imported": summary})).map_err(CliError::Output);
            }
            Ok(match summary {
                Some(s) => format!("{} scénarios / scenarios · {} · Swarm-Lite {} · SHA-256 {}\n", s.total,
                    s.by_series.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "), s.revision, s.sha256),
                None if a.language == "en" => "No scenario imported. Use `observer scenarios import --input FILE`.\n".into(),
                None => "Aucun scénario importé. Utiliser `observer scenarios import --input FICHIER`.\n".into(),
            }.into_bytes())
        }),
        ["scenarios", "import"] if !a.input.is_empty() => {
            let raw = swarm_engine::read_command_file(std::path::Path::new(&a.input)).map_err(CliError::CommandInput)?;
            with_root(a, true, out, |store| {
                let summary = import_scenarios(store, &raw).map_err(observer)?;
                json_bytes(&serde_json::json!({"schema_version": 1, "imported": summary})).map_err(CliError::Output)
            })
        }
        ["feedback"] if !a.input.is_empty() => {
            let request = document(&a.input)?;
            with_root(a, true, out, |store| {
                let (by, at) = author()?;
                let entry = record_feedback(store, request, true, &by, &at).map_err(observer)?;
                json_bytes(&serde_json::json!({"schema_version": 1, "recorded": entry})).map_err(CliError::Output)
            })
        }
        ["knowledge", "show"] => with_root(a, false, out, |store| learned(&swarm_observer::knowledge(store).map_err(observer)?)),
        ["knowledge", "apply"] if !a.input.is_empty() => {
            let change = document(&a.input)?;
            with_root(a, true, out, |store| {
                let (by, at) = author()?;
                learned(&change_knowledge(store, change, &by, &at).map_err(observer)?)
            })
        }
        _ => Err(CliError::Usage),
    }
}

/// Bounded JSON document of a command; an unknown or missing key is a usage error.
fn document<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, CliError> {
    let raw = swarm_engine::read_command_file(std::path::Path::new(path)).map_err(CliError::CommandInput)?;
    serde_json::from_slice(&raw).map_err(|_| CliError::Usage)
}
/// Local operator and current time, recorded with each change.
fn author() -> Result<(String, String), CliError> {
    let failed = |e| CliError::Root(Box::new(swarm_engine::RootStoreError::Runtime(e)));
    let mut system = SystemEnvironment;
    Ok((system.operator().map_err(failed)?, system.timestamp().map_err(failed)?))
}
/// Saved knowledge with its figures, as the Admin screen receives it.
fn learned(knowledge: &swarm_observer::Knowledge) -> Result<Vec<u8>, CliError> {
    json_bytes(&serde_json::json!({"schema_version": 1, "knowledge": knowledge, "insights": knowledge.insights()})).map_err(CliError::Output)
}

/// Open, use and close the Root, then print. A close failure is reported even
/// when the operation succeeded.
fn with_root(a: &Arguments, write: bool, out: &mut dyn Write, apply: impl FnOnce(&RootStore) -> Result<Vec<u8>, CliError>) -> Result<u8, CliError> {
    let root = |e| CliError::Root(Box::new(e));
    let store = RootStore::open(std::path::Path::new(&a.root), write).map_err(root)?;
    let result = apply(&store);
    let bytes = match (result, store.close()) {
        (Ok(bytes), Ok(())) => bytes,
        (Ok(_), Err(e)) => return Err(root(e)),
        (Err(e), Ok(())) => return Err(e),
        (Err(primary), Err(cleanup)) => return Err(CliError::RootCleanup { primary: Box::new(primary), cleanup: Box::new(cleanup) }),
    };
    write_output(out, &bytes)?;
    Ok(0)
}

/// Sheet of an exact subject; an unknown subject is a usage error.
fn find<'a>(report: &'a Report, subject: &str) -> Result<&'a Sheet, CliError> {
    report.sheets.iter().find(|s| s.id == subject).ok_or(CliError::Usage)
}

/// Readable text: every sheet in short, or one sheet in full.
fn describe(report: &Report, only: Option<&Sheet>, language: &str) -> Result<String, CliError> {
    let say = |fr: &'static str, en: &'static str| if language == "en" { en } else { fr };
    let mut text = format!("{} · r{} · {}\n", report.work_id, report.revision, report.build);
    text += &match &report.scenarios {
        Some(s) => format!("{} {} · Swarm-Lite {}\n", s.total, say("scénarios importés", "imported scenarios"), &s.revision[..12]),
        None => say("Aucun scénario importé.\n", "No scenario imported.\n").to_owned(),
    };
    for s in report.sheets.iter().filter(|s| only.is_none_or(|o| o.id == s.id && o.subject == s.subject)) {
        text += &format!("\n[{}] {} · {}\n  {}\n", s.verdict.label(language), s.id, s.title, s.what.get(language));
        if let Some(f) = s.mechanism {
            text += &format!("  {}: {} — {}\n", say("Mécanisme", "Mechanism"), f.title.get(language), f.place.get(language));
        }
        text += &format!("  {}: {} · {}\n", say("Qui agit", "Who acts"), s.actor.get(language), s.next_step.get(language));
        for c in &s.codes {
            text += &format!("  Code: {} ({})\n", c.code, c.places.first().copied().unwrap_or("?"));
        }
        if only.is_some() {
            for f in &s.facts {
                text += &format!("  {} {}: {} [{}]\n", f.id, f.name.get(language), f.value, f.source);
            }
            for l in &s.lessons {
                text += &format!("  {} {}: {}\n", say("Leçon", "Lesson"), l.id, l.text);
            }
            for l in &s.scenarios {
                text += &format!("  {}: {} · {}\n", say("Scénario", "Scenario"), l.id, l.title.get(language));
            }
        }
        for l in &s.limits {
            text += &format!("  {}: {}\n", say("Limite", "Limit"), l.get(language));
        }
    }
    Ok(text)
}
