//! Journal des décisions `task.submit` — quatre kinds stables, deux canaux.
//! EN: `task.submit` decision journal — four stable kinds, two channels.
//!
//! `task.submit.applied` et `task.submit.resumed` sont écrits DANS la
//! transaction de [`crate::task_report::apply`] : visibles seulement après
//! commit ; un rollback les détruit avec la mutation — la trace suit l'état.
//! `task.submit.refused` et `task.submit.failed` sont écrits APRÈS le rollback
//! opéré par `WorkEngine::execute_external`, sur la connexion racine en
//! autocommit (INSERT unique = atomique, durable au retour) : tout INSERT fait
//! dans la transaction pour un refus serait annulé par ce rollback
//! (work_engine.rs, bras `Err`). Producteur : moteur. Consommateur : lecteur
//! d'historique d'agent (`RootStore::historical_agent_logs`) puis API
//! `/api/v1/agent-logs` et console Admin ; filtrage kind par égalité.
//!
//! EN: `task.submit.applied` and `task.submit.resumed` are written INSIDE the
//! apply transaction: visible only after commit; a rollback destroys them with
//! the mutation — the trace follows the state. `task.submit.refused` and
//! `task.submit.failed` are written AFTER the rollback performed by
//! `WorkEngine::execute_external`, on the root connection in autocommit
//! (single INSERT = atomic, durable on return): any refusal INSERT made in the
//! transaction would be erased by that rollback (work_engine.rs, `Err` arm).
//! Producer: engine. Consumer: agent-history reader
//! (`RootStore::historical_agent_logs`) then `/api/v1/agent-logs` and the Admin
//! console; kind filtering by equality.
//!
//! Invariants (FR/EN) :
//! - Le journal n'annule jamais l'état de mutation : tout échec d'écriture est
//!   tu ; l'erreur primaire de la mutation est retournée inchangée (seam T8).
//!   Journaling never cancels mutation state: every write failure is silenced;
//!   the primary mutation error is returned unchanged (seam T8).
//! - Aucun chemin, aucun secret : messages composés d'identifiants et de codes
//!   stables ; (applied/resumed seulement) le sha256 du rapport, même
//!   exposition que `ExchangeArtifact` dans les événements planning. Jamais de
//!   `Display`/`Debug` d'erreur (un message SQL peut embarquer du contexte).
//!   No path, no secret: messages carry ids and stable codes; (applied/resumed
//!   only) the report sha256, same exposure as `ExchangeArtifact` in planning
//!   events. Never an error `Display`/`Debug` (an SQL message may carry
//!   context).
//! - Une décision = au plus une ligne ; un rejeu (`replayed`) n'écrit rien —
//!   la ligne de la décision originale fait foi.
//!   One decision = at most one row; a replayed outcome writes nothing — the
//!   original decision's row prevails.
//! - Une ligne refused/failed référence l'identifiant d'agent RÉCLAMÉ par la
//!   requête ; sa présence n'est pas une preuve d'existence de l'agent (pas de
//!   FK `agent_logs`→`agents`) et le texte enregistré n'est ni authentification
//!   ni permission (doc-comment `HistoricalAgentLog`).
//!   A refused/failed row references the agent id CLAIMED by the request; its
//!   presence is not proof the agent exists (no `agent_logs`→`agents` FK) and
//!   recorded text is neither authentication nor permission
//!   (`HistoricalAgentLog` doc-comment).
//! - Limites assumées : (1) crash du processus entre rollback et INSERT =>
//!   trace refused/failed perdue, état de mutation correct ; (2) l'ordre `seq`
//!   (AUTOINCREMENT) est un ordre d'insertion, pas un ordre de décision sous
//!   refus concurrents ; chaque ligne porte `at` + ids, aucun lecteur ne doit
//!   déduire un ordre inter-décisions de `seq` seul.
//!   Accepted limits: (1) a process crash between rollback and INSERT loses
//!   the refused/failed trace, mutation state stays correct; (2) `seq` order
//!   (AUTOINCREMENT) is insertion order, not decision order under concurrent
//!   refusals; each row carries `at` + ids, no reader may infer an
//!   inter-decision order from `seq` alone.

use rusqlite::{params, Connection, Transaction};

/// Borne de taille d'un message de journal (octets). Les champs sont composés
/// par le moteur ; seul l'identifiant d'agent réclamé par une requête refusée
/// est non borné a priori, d'où la troncature sur frontière de caractère.
/// EN: Journal message size bound (bytes). Fields are engine-composed; only
/// the agent id claimed by a refused request is unbounded a priori, hence
/// char-boundary truncation.
const JOURNAL_MESSAGE_MAX_BYTES: usize = 512;

/// Kinds stables du journal `task.submit`. Le filtre Admin `log-kind` est un
/// input texte libre (`web/index.html`), les quatre littéraux passent sans
/// changement d'interface.
/// EN: Stable `task.submit` journal kinds. The Admin `log-kind` filter is a
/// free-text input (`web/index.html`); all four literals pass without UI
/// change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubmitJournalKind {
    Applied,
    Resumed,
    Refused,
    Failed,
}

impl SubmitJournalKind {
    /// Littéral de kind tel qu'inséré en base et filtré par l'Admin.
    /// EN: Kind literal as stored and filtered by the Admin.
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Applied => "task.submit.applied",
            Self::Resumed => "task.submit.resumed",
            Self::Refused => "task.submit.refused",
            Self::Failed => "task.submit.failed",
        }
    }
}

/// Compose le message mono-ligne `key=value` du journal. Champs présents
/// seulement s'ils sont connus ; jamais de chemin ni de secret. Assainissement
/// terminal par la même primitive que les écrivains de production
/// (`agent_terminal_text::terminal_text`).
/// EN: Composes the single-line `key=value` journal message. Fields present
/// only when known; never a path nor a secret. Terminal sanitization via the
/// same primitive as production writers
/// (`agent_terminal_text::terminal_text`).
fn compose_message(
    work_id: Option<&str>,
    task_id: Option<&str>,
    attempt_id: Option<&str>,
    report_sha256: Option<&str>,
    code: Option<&str>,
) -> String {
    let mut fields: Vec<(&str, &str)> = Vec::new();
    if let Some(value) = work_id {
        fields.push(("work", value));
    }
    if let Some(value) = task_id {
        fields.push(("task", value));
    }
    if let Some(value) = attempt_id {
        fields.push(("attempt", value));
    }
    if let Some(value) = report_sha256 {
        fields.push(("report_sha256", value));
    }
    if let Some(value) = code {
        fields.push(("code", value));
    }
    let joined = fields
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" ");
    crate::agent_terminal_text::terminal_text(&joined)
}

/// Tronque sur frontière de caractère — même sémantique que
/// `agent_execution_store::append_log`.
/// EN: Truncates on a char boundary — same semantics as
/// `agent_execution_store::append_log`.
fn cap_message(mut message: String) -> String {
    if message.len() > JOURNAL_MESSAGE_MAX_BYTES {
        let mut end = JOURNAL_MESSAGE_MAX_BYTES;
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
    }
    message
}

/// Écrit `task.submit.applied` ou `task.submit.resumed` DANS la transaction de
/// `apply`. Visible pour les lecteurs seulement après commit ; si
/// `execute_external` rollback (erreur, rejeu), la ligne disparaît avec la
/// mutation — invariant voulu (la trace suit l'état). Best-effort : tout
/// échec est tu, la décision de `apply` prime (le journal n'annule jamais la
/// mutation). Refused/failed ne passent JAMAIS ici — le rollback les
/// annulerait.
/// EN: Writes `task.submit.applied` or `task.submit.resumed` INSIDE the apply
/// transaction. Visible to readers only after commit; if `execute_external`
/// rolls back (error, replay), the row disappears with the mutation —
/// intended invariant (the trace follows the state). Best-effort: any failure
/// is silenced, the apply decision prevails (journaling never cancels the
/// mutation). Refused/failed NEVER go through here — rollback would erase
/// them.
pub(crate) fn record_in_tx(
    tx: &Transaction<'_>,
    kind: SubmitJournalKind,
    agent_id: &str,
    at: &str,
    work_id: &str,
    task_id: &str,
    attempt_id: Option<&str>,
    report_sha256: Option<&str>,
) {
    if !matches!(kind, SubmitJournalKind::Applied | SubmitJournalKind::Resumed) {
        return;
    }
    let message = cap_message(compose_message(
        Some(work_id),
        Some(task_id),
        attempt_id,
        report_sha256,
        None,
    ));
    let _ = tx.execute(
        "INSERT INTO main.agent_logs(agent_id,at,kind,message) VALUES(?,?,?,?)",
        params![agent_id, at, kind.as_str(), message],
    );
}

/// Écrit `task.submit.refused` ou `task.submit.failed` APRÈS le rollback de
/// `execute_external`, sur la connexion racine en autocommit (INSERT unique =
/// atomique, durable au retour). Ne doit JAMAIS être appelé avec une
/// transaction encore ouverte sur la même connexion (emprunt `&mut` exclusif
/// ; et le rollback l'annulerait). L'identifiant d'agent est celui RÉCLAMÉ par
/// la requête — sa présence en journal n'est pas une preuve d'existence de
/// l'agent. Retourne l'erreur SQL brute pour le test de seam ; le point
/// d'entrée moteur est [`record_after_rollback_best_effort`].
/// EN: Writes `task.submit.refused` or `task.submit.failed` AFTER
/// `execute_external`'s rollback, on the root connection in autocommit
/// (single INSERT = atomic, durable on return). MUST NEVER be called with a
/// transaction still open on the same connection (exclusive `&mut` borrow;
/// and the rollback would erase it). The agent id is the one CLAIMED by the
/// request — its journal presence is not proof the agent exists. Returns the
/// raw SQL error for the seam test; the engine entry point is
/// [`record_after_rollback_best_effort`].
pub(crate) fn record_after_rollback(
    db: &Connection,
    kind: SubmitJournalKind,
    agent_id: Option<&str>,
    at: &str,
    work_id: Option<&str>,
    task_id: Option<&str>,
    code: &str,
) -> Result<(), rusqlite::Error> {
    if !matches!(kind, SubmitJournalKind::Refused | SubmitJournalKind::Failed) {
        return Ok(());
    }
    let message = cap_message(compose_message(work_id, task_id, None, None, Some(code)));
    db.execute(
        "INSERT INTO main.agent_logs(agent_id,at,kind,message) VALUES(?,?,?,?)",
        params![agent_id.unwrap_or(""), at, kind.as_str(), message],
    )?;
    Ok(())
}

/// Variante best-effort, point d'entrée unique pour `execute_external` : toute
/// erreur de journalisation est tuée ; l'appelant retourne ensuite son erreur
/// primaire INCHANGÉE. `attempt` volontairement absent des lignes
/// refused/failed (résoluble a posteriori via le work ; trace minimale).
/// EN: Best-effort variant, single entry point for `execute_external`: any
/// journaling error is silenced; the caller then returns its primary error
/// UNCHANGED. `attempt` deliberately absent from refused/failed rows
/// (resolvable later via the work; minimal trace).
pub(crate) fn record_after_rollback_best_effort(
    db: &Connection,
    kind: SubmitJournalKind,
    agent_id: Option<&str>,
    at: &str,
    work_id: Option<&str>,
    task_id: Option<&str>,
    code: &str,
) {
    let _ = record_after_rollback(db, kind, agent_id, at, work_id, task_id, code);
}

/// Kind de journal pour une erreur `task_report` : `Refused` si refus
/// déterministe, `Failed` sinon (SQL, stockage, commit).
/// EN: Journal kind for a `task_report` error: `Refused` for a deterministic
/// refusal, `Failed` otherwise (SQL, storage, commit).
pub(crate) fn submit_journal_kind(error: &crate::AgentLaunchError) -> SubmitJournalKind {
    match error {
        crate::AgentLaunchError::Refused(_) => SubmitJournalKind::Refused,
        _ => SubmitJournalKind::Failed,
    }
}

/// Code stable racine d'une erreur `task_report`, sans payload ni `Display`
/// (invariant : jamais de chemin ni de secret dans le journal failed).
/// Réutilise le `code()` public de l'erreur.
/// EN: Root stable code of a `task_report` error, no payload, no `Display`
/// (invariant: never a path nor a secret in the failed journal). Reuses the
/// error's public `code()`.
pub(crate) fn submit_journal_code(error: &crate::AgentLaunchError) -> String {
    error.code().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compose/cap : champs sûrs seulement, troncature sur frontière de
    /// caractère, pas de contrôle.
    #[test]
    fn compose_and_cap_are_safe() {
        let message = compose_message(
            Some("w-x"),
            Some("task"),
            Some("attempt"),
            Some(&"a".repeat(64)),
            None,
        );
        assert_eq!(message, "work=w-x task=task attempt=attempt report_sha256=".to_string() + &"a".repeat(64));
        let long = cap_message(format!("code={}", "é".repeat(600)));
        assert!(long.len() <= JOURNAL_MESSAGE_MAX_BYTES + 3);
        assert!(long.is_char_boundary(long.len()));
        assert_eq!(compose_message(None, None, None, None, Some("task-report-x")), "code=task-report-x");
    }

    /// record_in_tx refuse les kinds refused/failed (le rollback les
    /// annulerait) ; record_after_rollback refuse applied/resumed.
    #[test]
    fn channels_reject_wrong_kinds() {
        // record_in_tx avec Refused ne doit rien tenter : la fonction
        // retourne tôt ; vérifiable seulement par absence d'insertion, via
        // une vraie base — couvert par les tests d'intégration. Ici : la
        // classification des kinds.
        assert_eq!(submit_journal_kind(&crate::AgentLaunchError::Refused("task-report-empty")), SubmitJournalKind::Refused);
        let caused = crate::AgentLaunchError::caused("task-report-clock", std::io::Error::other("x"));
        assert_eq!(submit_journal_kind(&caused), SubmitJournalKind::Failed);
        assert_eq!(submit_journal_code(&caused), "task-report-clock");
        assert_eq!(submit_journal_code(&crate::AgentLaunchError::Refused("task-report-empty")), "task-report-empty");
    }
}
