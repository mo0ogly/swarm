//! Handoff submission binds current native agent/attempt and report bytes.
//! Stored consistency is not actor/model authentication or independent acceptance.
use crate::{
    model_wire::{Fields, Kind},
    AgentLaunchError as E, Work,
};
use serde::{Deserialize, Serialize};
/// Native version1 submission request. The command derives submitted status;
/// no caller origin/actor/conductor grant or arbitrary Task patch is accepted.
/// Private fields keep consumers on the checked decoder and canonical intent.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct TaskReportRequest {
    pub(crate) schema_version: i64,
    pub(crate) event_id: String,
    pub(crate) expected_revision: i64,
    pub(crate) id: String,
    pub(crate) agent_id: String,
    pub(crate) report_path: String,
    pub(crate) report_sha256: String,
    pub(crate) status: String,
}
/// Command fields use the common scalar/null/case/merge projection; this is a
/// native envelope around Go's report operation, not a serialized actor claim.
fn shape() -> Fields {
    &[
        ("schema_version", Kind::Int64),
        ("event_id", Kind::String),
        ("expected_revision", Kind::Int64),
        ("id", Kind::String),
        ("agent_id", Kind::String),
        ("report_path", Kind::String),
        ("report_sha256", Kind::String),
        ("status", Kind::String),
    ]
}
/// Strictly decode one report request. Require valid IDs/revision/hash, a relative
/// nonempty terminal-safe path and only empty/submitted status. Unknown fields,
/// types/multiple JSON and origin/actor assertions refuse with retained causes.
/// Normalizing status supplies the existing task.submit active-agent guard;
/// it grants no execution/review identity. No IO or state changes occur.
pub fn decode_task_report_request(raw: &[u8]) -> Result<TaskReportRequest, E> {
    let mut r: TaskReportRequest = crate::work::decode_mode(raw, shape(), true)
        .map_err(|e| E::caused("task-report-request-invalid", e))?;
    if r.schema_version != 1
        || r.expected_revision < 1
        || [&r.event_id, &r.id, &r.agent_id]
            .iter()
            .any(|v| !swarm_identity_contract::name(v.as_bytes()))
        || !crate::provider_configuration::configuration_digest_valid(&r.report_sha256)
        || r.report_path.trim().is_empty()
        || std::path::Path::new(&r.report_path).is_absolute()
        || crate::agent_terminal_text::terminal_text(&r.report_path) != r.report_path
        || !matches!(r.status.as_str(), "" | "submitted")
    {
        return Err(E::Refused("task-report-request-invalid"));
    }
    r.status = "submitted".into();
    Ok(r)
}
/// Re-read the actual worker and normalized ownership for this task's latest
/// completed attempt. Shared by submission and later validation preparation;
/// callers own task status, authorization, transaction and report-byte guards.
/// Returns the stored producer without mutating it or granting execution/review
/// identity. Missing, stale, non-native or incomplete records refuse with typed
/// causes; absence of process evidence never becomes a successful completion.
pub(crate) fn completed_producer(
    db: &rusqlite::Connection,
    work_id: &str,
    task: &crate::Task,
    agent_id: &str,
) -> Result<crate::Agent, E> {
    let agent =
        crate::read_agent(db, agent_id).map_err(|e| E::caused("task-report-agent-invalid", e))?;
    crate::agent_store::verify_agent_ownership(db, &agent)
        .map_err(|e| E::caused("task-report-agent-ownership", e))?;
    let attempt = task
        .attempts
        .as_ref()
        .and_then(|a| a.last())
        .ok_or(E::Refused("task-report-completed-attempt-required"))?;
    if agent.work_id != work_id
        || agent.task_id != task.id
        || agent.role != "worker"
        || agent.status != "completed"
        || !agent.desired.is_empty()
        || agent.exit_code.as_deref() != Some(&0)
        || agent.ended.is_empty()
        || agent.attempt_id != attempt.id
        || attempt.status != "completed"
        || attempt.ended.is_empty()
    {
        return Err(E::Refused("task-report-current-completed-agent-required"));
    }
    let snapshot = agent
        .native_execution
        .as_ref()
        .ok_or(E::Refused("task-report-native-agent-required"))?;
    let snapshot = crate::decode_agent_execution_snapshot(snapshot.0.get().as_bytes())
        .map_err(|e| E::caused("task-report-native-snapshot-invalid", e))?;
    if snapshot.phase != crate::AgentExecutionPhase::PermissionRecorded
        || snapshot.context_sha256
            != crate::provider_configuration::configuration_digest(agent.prompt.as_bytes())
        || agent.native_execution_result.is_none()
    {
        return Err(E::Refused("task-report-native-completion-inconsistent"));
    }
    Ok(agent)
}
/// Issue d'un `task.submit` au point de durabilité. `Applied` : cet appel a
/// rendu l'intention durable (mutation fraîche + handoff + ligne de journal
/// `task.submit.applied` dans la transaction). `Reconciled` : une intention
/// identique est déjà durable (reprise après perte de réponse) ; aucune
/// mutation planning, ligne `task.submit.resumed` dans la transaction. Les
/// deux variantes sont des `Ok` ordinaires (`replayed=false`) et passent par
/// le commit de l'appelant ; le bras `replayed` de `execute_external`
/// rollbacke — ne pas y router `Reconciled`.
/// EN: Outcome of a `task.submit` at the durability point. `Applied`: this
/// call made the intent durable (fresh mutation + handoff + a
/// `task.submit.applied` journal row in the transaction). `Reconciled`: an
/// identical intent is already durable (lost-response resume); no planning
/// mutation, a `task.submit.resumed` row in the transaction. Both variants are
/// plain `Ok`s (`replayed=false`) and go through the caller's commit;
/// `execute_external`'s `replayed` arm rolls back — never route `Reconciled`
/// there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskReportOutcome {
    Applied,
    Reconciled,
}

/// Porte managée extraite telle quelle de l'inline historique (comportement et
/// codes inchangés) pour être réutilisée par le chemin de reprise : revalide le
/// worker (`WorkerCheck::Observe`), le résultat retenu et la cohérence des
/// termes réclamés avec le dépôt managé.
/// EN: Managed gate extracted verbatim from the historical inline (behavior
/// and codes unchanged) so the resume path can reuse it: revalidates the
/// worker (`WorkerCheck::Observe`), the retained result and the coherence of
/// the claimed terms with the managed repository.
fn managed_report_gate(
    root: &std::path::Path,
    db: &rusqlite::Connection,
    w: &Work,
    agent: &crate::Agent,
    settings: &crate::EngineSettingsDocument,
    r: &TaskReportRequest,
) -> Result<(), E> {
    crate::managed_repository::verify_worker(
        root,
        db,
        w,
        agent,
        settings,
        crate::managed_repository::WorkerCheck::Observe,
    )?;
    let retained = crate::managed_repository::verify_result(root, w, agent, settings)?;
    if retained.report_path != r.report_path || retained.report_sha256 != r.report_sha256 {
        return Err(E::Refused("task-report-managed-result-mismatch"));
    }
    Ok(())
}

/// Porte mandat pour les works SANS dépôt managé (comblement du trou : la
/// porte managée ne couvrait que `planning.repository.is_some()`). Lecture
/// seule, aucun stockage géré requis :
/// - `operateur` sans mission : l'autorité opérateur est établie à la création
///   de l'agent, `task_report` ne peut pas la re-dériver ; rien à revalider,
///   accepté. Cohérence des octets de launch request enregistrés s'ils
///   existent (origine `""`/`operateur`, `conductor_id` vide) ; la colonne
///   `main.agents.request` étant nullable, l'absence est tolérée.
/// - `operateur` avec mission native, ou `conducteur` : revalidation du
///   binding mission via `mission_agent::inspect(Check::Original)`, comme
///   `verify_worker` côté managé ; `Ok(None)` défensif => refus.
/// - toute autre origine => refus.
/// EN: Mandate gate for works WITHOUT a managed repository (gap fill: the
/// managed gate only covered `planning.repository.is_some()`). Read-only, no
/// managed storage required:
/// - `operateur` without mission: operator authority is established at agent
///   creation, `task_report` cannot re-derive it; nothing to revalidate,
///   accepted. Coherence of the recorded launch request bytes when present
///   (origin `""`/`operateur`, empty `conductor_id`); the
///   `main.agents.request` column is nullable, so absence is tolerated.
/// - `operateur` with a native mission, or `conducteur`: mission binding
///   revalidation via `mission_agent::inspect(Check::Original)`, as
///   `verify_worker` does on the managed side; defensive `Ok(None)` =>
///   refusal.
/// - any other origin => refusal.
fn verify_unmanaged_worker(
    db: &rusqlite::Connection,
    agent: &crate::Agent,
    settings: &crate::EngineSettingsDocument,
) -> Result<(), E> {
    match agent.origin.as_str() {
        // L'origine vide est traitée comme opérateur : le lancement natif
        // écrit toujours `operateur`/`conducteur` (agent_launch), et le
        // code existant (`agent_launch.rs`, `managed_repository_worker`)
        // assimile déjà `""` à `operateur` pour les requêtes. Les storage
        // doubles legacy sans `origin` restent donc admis.
        // EN: empty origin is treated as operator: native launch always
        // writes `operateur`/`conducteur` (agent_launch), and existing code
        // (`agent_launch.rs`, `managed_repository_worker`) already equates
        // `""` with `operateur` for requests. Legacy storage doubles without
        // `origin` therefore stay admitted.
        "" | "operateur" if agent.native_mission.is_none() => {
            match query_launch_request(db, &agent.id) {
                Ok(None) => Ok(()),
                Ok(Some(bytes)) => {
                    let request = crate::decode_launch(&bytes)
                        .map_err(|e| E::caused("task-report-mandate-request-mismatch", e))?;
                    if !(request.origin.as_str().is_empty() || request.origin == "operateur")
                        || !request.conductor_id.is_empty()
                    {
                        return Err(E::Refused("task-report-mandate-request-mismatch"));
                    }
                    Ok(())
                }
                Err(e) => Err(E::caused("task-report-mandate-request-invalid", e)),
            }
        }
        "operateur" | "" | "conducteur" => {
            // inspect ne retourne Ok(None) que pour un opérateur sans mission —
            // déjà traité ci-dessus ; Ok(None) ici est défensif.
            // EN: inspect returns Ok(None) only for an operator without a
            // mission — handled above; Ok(None) here is defensive.
            match crate::root_store::mission_agent::inspect(
                db,
                agent,
                settings,
                crate::root_store::mission_agent::Check::Original,
            ) {
                Ok(Some(_binding)) => Ok(()),
                Ok(None) => Err(E::Refused("task-report-mandate-binding-required")),
                Err(e) => Err(E::caused("task-report-mandate-binding-invalid", e)),
            }
        }
        _ => Err(E::Refused("task-report-mandate-origin-unknown")),
    }
}

/// Octets de launch request de l'agent ; `Ok(None)` quand la colonne est NULL
/// (tolérance opérateur non managé). La ligne existe forcément
/// (`completed_producer` a déjà lu l'agent).
/// EN: Agent's launch request bytes; `Ok(None)` when the column is NULL
/// (unmanaged operator tolerance). The row necessarily exists
/// (`completed_producer` already read the agent).
fn query_launch_request(
    db: &rusqlite::Connection,
    agent_id: &str,
) -> Result<Option<Vec<u8>>, rusqlite::Error> {
    db.query_row(
        "SELECT request FROM main.agents WHERE id=?1",
        [agent_id],
        |row| row.get::<_, Option<Vec<u8>>>(0),
    )
}

/// Rapprochement de reprise hors managé. La liaison durable est lue dans
/// l'ordre du contrat : (1) `task.revalidation.{report, report_hash}` —
/// écrite par le premier apply dans la même transaction que la transition,
/// présente pour tout work dont la tâche porte une revalidation ; (2) le
/// dernier événement planning `handoff` du (task, attempt) dans
/// `planning.inbox` — appendu par `agent_scope_signals::handoff` dans la même
/// transaction. Ni l'un ni l'autre => `task-report-resume-unverifiable`
/// (issue incertaine conservée, jamais devinée) ; artefact différent =>
/// `task-report-reconcile-artifact-mismatch`. AUCUNE écriture planning ici :
/// seule la ligne `task.submit.resumed` est journalisée (dans la transaction ;
/// commitée car `Reconciled` est un `Ok` ordinaire).
/// EN: Unmanaged resumption reconciliation. The durable binding is read in
/// contract order: (1) `task.revalidation.{report, report_hash}` — written by
/// the first apply in the same transaction as the transition, present for any
/// work whose task carries a revalidation; (2) the last `handoff` planning
/// event for (task, attempt) from `planning.inbox` — appended by
/// `agent_scope_signals::handoff` in the same transaction. Neither =>
/// `task-report-resume-unverifiable` (uncertain outcome retained, never
/// guessed); differing artifact => `task-report-reconcile-artifact-mismatch`.
/// NO planning write here: only the `task.submit.resumed` row is recorded (in
/// the transaction; committed because `Reconciled` is a plain `Ok`).
fn reconcile_submitted_unmanaged(
    tx: &rusqlite::Transaction<'_>,
    w: &Work,
    task: &crate::Task,
    agent: &crate::Agent,
    r: &TaskReportRequest,
    at: &str,
) -> Result<TaskReportOutcome, E> {
    let attempt = task
        .attempts
        .as_ref()
        .and_then(|a| a.last())
        .ok_or(E::Refused("task-report-completed-attempt-required"))?;
    let bound = task
        .revalidation
        .as_ref()
        .filter(|v| !v.report.is_empty() && !v.report_hash.is_empty())
        .map(|v| (v.report.clone(), v.report_hash.clone()))
        .or_else(|| {
            w.planning
                .as_deref()
                .and_then(|p| p.inbox.as_deref())
                .and_then(|inbox| {
                    inbox
                        .iter()
                        .rev()
                        .find(|e| e.kind == "handoff" && e.task == task.id && e.attempt == attempt.id)
                        .and_then(|e| e.handoff.as_deref())
                        .map(|h| (h.path.clone(), h.sha256.clone()))
                })
        })
        .ok_or(E::Refused("task-report-resume-unverifiable"))?;
    if bound.0 != r.report_path || bound.1 != r.report_sha256 {
        return Err(E::Refused("task-report-reconcile-artifact-mismatch"));
    }
    // Une décision = au plus une ligne : une re-émission identique de reprise
    // (l'événement de reprise n'étant pas enregistré — aucune mutation — son
    // event_id ne rejoue pas par le chemin recorded) réconcile sans écrire de
    // seconde ligne resumed.
    // EN: one decision = at most one row: an identical resume re-emission (the
    // resume event is not recorded — no mutation — so its event_id does not
    // replay through the recorded path) reconciles without writing a second
    // resumed row.
    let already_resumed: i64 = tx
        .query_row(
            "SELECT count(*) FROM main.agent_logs WHERE agent_id=?1 AND kind='task.submit.resumed' AND message LIKE '%' || ?2 || '%'",
            rusqlite::params![agent.id, &bound.1],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if already_resumed == 0 {
        crate::task_report_journal::record_in_tx(
            tx,
            crate::task_report_journal::SubmitJournalKind::Resumed,
            &agent.id,
            at,
            &w.id,
            &task.id,
            Some(&attempt.id),
            Some(&bound.1),
        );
    }
    Ok(TaskReportOutcome::Reconciled)
}

/// Stage a manual or scoped operator handoff on a private Work candidate after replay/revision and
/// active-agent guards. Require one current completed native worker attempt and
/// consistent persisted ownership/snapshot; no synthetic attempt or budget edit.
/// Read the real report under saved review-delivery policy, verify exact bytes
/// and revalidation freshness. Scoped submission signals its owning supervisor;
/// managed repository/review/recovery branches, empty/unsafe/
/// changed report and malformed/stale records refuse; original causes survive.
/// This observes report bytes, never authenticates its author/model or accepts
/// quality. Caller owns transaction, event, rollback and later operator/gate choice.
/// FR: reprise — une re-soumission identique d'une tâche déjà `submitted`
/// rapproche l'état durable (`Reconciled`, zéro mutation planning) ou refuse ;
/// une divergence en reprise managée garde le code `task-report-mandate-…` non
/// : `task-report-managed-result-mismatch` (porte d'abord). Le mandat courant
/// est vérifié au point d'effet, avant toute mutation : la porte managée
/// historique couvre les works à dépôt managé, `verify_unmanaged_worker`
/// comble le trou des autres (opérateur sans mission accepté ; conducteur ou
/// mission revalidés par le binding). Le journal (`task_report_journal`)
/// n'annule jamais la mutation ; refused/failed sont écrits après rollback par
/// le propriétaire de la transaction, pas ici.
/// EN: resume — re-submitting an identical request for an already-`submitted`
/// task reconciles the durable state (`Reconciled`, zero planning mutation) or
/// refuses; a managed-resume divergence keeps the existing
/// `task-report-managed-result-mismatch` code (gate first). The current
/// mandate is checked at the point of effect, before any mutation: the
/// historical managed gate covers works with a managed repository, and
/// `verify_unmanaged_worker` fills the gap for the others (operator without
/// mission accepted; conductor or mission revalidated through the binding).
/// The journal (`task_report_journal`) never cancels the mutation;
/// refused/failed are written after rollback by the transaction owner, not
/// here.
pub(crate) fn apply<Ev: crate::WorkEnvironment>(
    tx: &rusqlite::Transaction<'_>,
    root: &std::path::Path,
    w: &mut Work,
    r: &TaskReportRequest,
    settings: &crate::EngineSettingsDocument,
    environment: &mut Ev,
) -> Result<TaskReportOutcome, E> {
    if w.planning.is_some() {
        crate::validate_planning_state(w).map_err(|e| E::caused("task-report-scope-invalid", e))?;
    }
    let mut indices = w
        .tasks
        .iter()
        .flatten()
        .enumerate()
        .filter(|(_, t)| t.id == r.id)
        .map(|(i, _)| i);
    let i = indices
        .next()
        .ok_or(E::Refused("task-report-task-missing"))?;
    if indices.next().is_some() {
        return Err(E::Refused("task-report-task-duplicate"));
    }
    let task = &w
        .tasks
        .as_ref()
        .ok_or(E::Refused("task-report-task-missing"))?[i];
    if !matches!(task.status.as_str(), "blocked" | "todo" | "submitted") {
        return Err(E::Refused("task-report-status-refused"));
    }
    let managed = w.planning.as_deref().is_some_and(|p| p.repository.is_some());
    // La reprise est classée avant toute IO de rapport : le rapprochement lit
    // l'état durable seulement et ne relit jamais l'artefact.
    // EN: resume is classified before any report IO: reconciliation reads
    // durable state only and never re-reads the artifact.
    let resume = task.status == "submitted";
    if task.independent_review.is_some()
        || task.corrective_recovery.is_some()
        || task.recovered_result.is_some()
        || task.review_coordination.is_some()
        || task.batch_review_resume.is_some()
    {
        return Err(E::Refused("task-report-review-recovery-unported"));
    }
    let agent = completed_producer(tx, &w.id, task, &r.agent_id)?;
    if resume {
        // Reprise managée : porte complète repassée (le rapprochement par
        // simple comparaison d'artefact accepterait un stockage managé dérivé),
        // puis Reconciled sans ré-append de handoff. En reprise managée
        // divergente, le code existant `task-report-managed-result-mismatch`
        // prime.
        // EN: managed resume: full gate re-run (artifact-only reconciliation
        // would accept a derived managed store), then Reconciled without a
        // second handoff append. A managed-resume divergence keeps the
        // existing `task-report-managed-result-mismatch` code.
        if managed {
            managed_report_gate(root, tx, w, &agent, settings, r)?;
            let at = environment
                .timestamp()
                .map_err(|e| E::caused("task-report-clock", e))?;
            let attempt = task
                .attempts
                .as_ref()
                .and_then(|a| a.last())
                .ok_or(E::Refused("task-report-completed-attempt-required"))?;
            // Une décision = au plus une ligne (voir le chemin non managé).
            // EN: one decision = at most one row (see the unmanaged path).
            let already_resumed: i64 = tx
                .query_row(
                    "SELECT count(*) FROM main.agent_logs WHERE agent_id=?1 AND kind='task.submit.resumed' AND message LIKE '%' || ?2 || '%'",
                    rusqlite::params![agent.id, &r.report_sha256],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            if already_resumed == 0 {
                crate::task_report_journal::record_in_tx(
                    tx,
                    crate::task_report_journal::SubmitJournalKind::Resumed,
                    &agent.id,
                    &at,
                    &w.id,
                    &task.id,
                    Some(&attempt.id),
                    Some(&r.report_sha256),
                );
            }
            return Ok(TaskReportOutcome::Reconciled);
        }
        return reconcile_submitted_unmanaged(tx, w, task, &agent, r, &environment
            .timestamp()
            .map_err(|e| E::caused("task-report-clock", e))?);
    }
    if managed {
        managed_report_gate(root, tx, w, &agent, settings, r)?;
    } else {
        verify_unmanaged_worker(tx, &agent, settings)?;
    }
    let limits = settings
        .values
        .context_policy_limits()
        .map_err(|e| E::caused(e.reason(), e))?;
    let report = crate::read_review_delivery(root, &r.report_path, &limits)
        .map_err(|e| E::caused("task-report-file-invalid", e))?;
    if report.trim().is_empty() {
        return Err(E::Refused("task-report-empty"));
    }
    let actual = crate::provider_configuration::configuration_digest(report.as_bytes());
    if actual != r.report_sha256 {
        return Err(E::Refused("task-report-digest-changed"));
    }
    if task
        .revalidation
        .as_ref()
        .and_then(|v| v.previous_artifacts.as_ref())
        .is_some_and(|a| a.values().any(|h| h == &actual))
    {
        return Err(E::Refused("task-report-revalidation-old-content"));
    }
    let task_id = r.id.clone();
    let task = &mut w
        .tasks
        .as_mut()
        .ok_or(E::Refused("task-report-task-missing"))?[i];
    if let Some(revalidation) = &mut task.revalidation {
        revalidation.report = r.report_path.clone();
        revalidation.report_hash = actual;
    }
    task.status = "submitted".into();
    task.blocker.clear();
    task.next = format!(
        "Évaluer les preuves et la gate delivery ; handoff : {}",
        r.report_path
    );
    drop(task);
    let at = environment
        .timestamp()
        .map_err(|e| E::caused("task-report-clock", e))?;
    if w.planning.is_some() {
        crate::agent_scope_signals::handoff(
            w,
            &task_id,
            &agent.attempt_id,
            crate::ExchangeArtifact {
                path: r.report_path.clone(),
                sha256: r.report_sha256.clone(),
            },
            &at,
        )?;
    }
    // Journal applied DANS la transaction : visible après commit seulement.
    // Best-effort — le journal n'annule jamais la mutation (échec tu).
    // EN: applied journal row INSIDE the transaction: visible after commit
    // only. Best-effort — journaling never cancels the mutation (failure
    // silenced).
    crate::task_report_journal::record_in_tx(
        tx,
        crate::task_report_journal::SubmitJournalKind::Applied,
        &agent.id,
        &at,
        &w.id,
        &task_id,
        Some(&agent.attempt_id),
        Some(&r.report_sha256),
    );
    Ok(TaskReportOutcome::Applied)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// A native explicit report command; content/ownership is checked at Root.
    fn request() -> serde_json::Value {
        serde_json::json!({"schema_version":1,"event_id":"submit","expected_revision":4,"id":"task","agent_id":"session","report_path":"handoff.md","report_sha256":"a".repeat(64)})
    }
    /// Canonical status cannot be used to skip the existing active-agent guard;
    /// scalar null/case behavior follows the shared command projection.
    #[test]
    fn task_report_request_is_strict_and_status_is_derived() {
        let raw = serde_json::to_vec(&request()).unwrap();
        assert_eq!(
            decode_task_report_request(&raw).unwrap().status,
            "submitted"
        );
        let raw = String::from_utf8(raw)
            .unwrap()
            .replace("\"schema_version\"", "\"SCHEMA_VERSION\"");
        assert!(decode_task_report_request(raw.as_bytes()).is_ok());
        for patch in [
            serde_json::json!({"origin":"conductor"}),
            serde_json::json!({"actor":"claimed"}),
            serde_json::json!({"status":"accepted"}),
            serde_json::json!({"report_path":"/outside.md"}),
            serde_json::json!({"report_path":"bad\npath"}),
            serde_json::json!({"report_sha256":"bad"}),
            serde_json::json!({"expected_revision":0}),
        ] {
            let mut r = request();
            r.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(decode_task_report_request(&serde_json::to_vec(&r).unwrap()).is_err());
        }
    }
}
