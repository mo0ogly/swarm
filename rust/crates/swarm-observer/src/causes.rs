//! Causes the engine records as a sentence or a stop origin, not as a code.
//!
//! Only the start of a recorded text counts: a sentence quoted further on, by an
//! agent for example, establishes nothing. Unknown texts stay unexplained.
use crate::mechanisms::Verdict;

/// One known cause. Texts are French then English.
pub struct Cause {
    /// First words of the sentence, or the whole stop origin.
    key: &'static str,
    /// Engine source that still writes it, relative to `rust/crates`; `None`
    /// for the former engine, whose records remain readable.
    #[cfg_attr(not(test), allow(dead_code))]
    source: Option<&'static str>,
    pub verdict: Verdict,
    pub family: &'static str,
    /// Plain description, when the record itself does not describe the cause.
    pub what: Option<(&'static str, &'static str)>,
    pub next: (&'static str, &'static str),
}

const EXAMINE: (&str, &str) = (
    "Examiner les preuves conservées, puis valider le résultat ou demander une reprise.",
    "Examine the retained evidence, then validate the result or request a resume.",
);
const AFTER_LIMIT: (&str, &str) = (
    "Lire ce qui a consommé la limite, puis décider d’une reprise ou d’un autre réglage.",
    "Read what used up the limit, then decide on a resume or another setting.",
);

const SENTENCES: &[Cause] = &[
    Cause {
        key: "Processus terminé ; handoff, preuves et validation requis", source: Some("swarm-engine/src/agent_execution_store.rs"),
        verdict: Verdict::HumanDecision, family: "validation", what: None, next: EXAMINE,
    },
    Cause {
        key: "Processus terminé ; résultat à examiner", source: None,
        verdict: Verdict::HumanDecision, family: "validation", what: None, next: EXAMINE,
    },
    Cause {
        key: "Démarrage annulé avant prise en charge", source: Some("swarm-engine/src/agent_store.rs"),
        verdict: Verdict::HumanDecision, family: "agent", what: None,
        next: ("Décider si la tâche doit être relancée.", "Decide whether the task should be started again."),
    },
    Cause {
        key: "Clôture opérateur : superviseur disparu au redémarrage", source: Some("swarm-engine/src/agent_execution_store.rs"),
        verdict: Verdict::EnvironmentOrSetting, family: "agent", what: None,
        next: ("Le redémarrage a interrompu la tentative. Vérifier la tâche, puis demander une reprise.",
               "The restart interrupted the attempt. Check the task, then request a resume."),
    },
    Cause {
        key: "Limite d'appels d'outils atteinte", source: None,
        verdict: Verdict::HumanDecision, family: "agent", what: None, next: AFTER_LIMIT,
    },
    Cause {
        key: "Limite d'erreurs d'outils consécutives atteinte", source: None,
        verdict: Verdict::HumanDecision, family: "agent", what: None, next: AFTER_LIMIT,
    },
    Cause {
        key: "Budget de temps atteint", source: None,
        verdict: Verdict::HumanDecision, family: "agent", what: None, next: AFTER_LIMIT,
    },
    Cause {
        key: "revue de fragments non favorable", source: None,
        verdict: Verdict::IntendedProtection, family: "review", what: None,
        next: ("Compléter les preuves demandées par la revue, puis la relancer.", "Complete the evidence requested by the review, then run it again."),
    },
    Cause {
        key: "git cat-file :", source: None,
        verdict: Verdict::EnvironmentOrSetting, family: "repository", what: None,
        next: ("Contrôler le dépôt Git de la tâche et restaurer l’objet manquant avant toute reprise.",
               "Check the Git repository of the task and restore the missing object before any resume."),
    },
];

const STOPS: &[Cause] = &[
    Cause {
        key: "operateur", source: Some("swarm-engine/src/agent_supervision.rs"),
        verdict: Verdict::HumanDecision, family: "agent",
        what: Some(("L’arrêt a été demandé par l’opérateur.", "The stop was requested by the operator.")),
        next: ("Décider si la tâche doit être relancée.", "Decide whether the task should be started again."),
    },
    Cause {
        key: "garde", source: Some("swarm-engine/src/agent_supervision.rs"),
        verdict: Verdict::IntendedProtection, family: "agent",
        what: Some(("La garde de Swarm a arrêté la tentative.", "The Swarm guard stopped the attempt.")),
        next: ("Lire le journal pour voir ce que la garde a refusé, le corriger, puis demander une reprise.",
               "Read the log to see what the guard refused, fix it, then request a resume."),
    },
    Cause {
        key: "delai", source: None,
        verdict: Verdict::HumanDecision, family: "agent",
        what: Some(("Le temps accordé à la tentative est épuisé.", "The time allowed for the attempt is used up.")), next: AFTER_LIMIT,
    },
    Cause {
        key: "provider_quota", source: None,
        verdict: Verdict::EnvironmentOrSetting, family: "provider",
        what: Some(("Le fournisseur a refusé l’appel : quota atteint.", "The provider refused the call: quota reached.")),
        next: ("Attendre le retour du quota ou choisir un autre fournisseur, puis demander une reprise.",
               "Wait for the quota to return or choose another provider, then request a resume."),
    },
];

/// Cause of a recorded sentence, from its first words.
pub fn recorded_cause(text: &str) -> Option<&'static Cause> {
    SENTENCES.iter().find(|c| text.starts_with(c.key))
}
/// Cause named by the recorded origin of a stop.
pub fn stop_cause(kind: &str) -> Option<&'static Cause> {
    STOPS.iter().find(|c| c.key == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reworded engine sentence must be updated here, not silently lost.
    #[test]
    fn engine_sources_still_write_these_causes() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let families = crate::families().unwrap();
        for cause in SENTENCES.iter().chain(STOPS) {
            assert!(families.iter().any(|f| f.id == cause.family), "{}", cause.family);
            if let Some(path) = cause.source {
                let text = std::fs::read_to_string(crates.join(path)).unwrap();
                assert!(text.contains(&format!("\"{}", cause.key)), "{path} no longer writes: {}", cause.key);
            }
        }
    }
}
