"""Request one mandate check at Stop, independently of task readiness."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import stat
import sys

if __name__ == "__main__":
    # -I omits the trusted sibling directory. Never import from the project cwd.
    # Configured hooks use -I without -B. Keep transient bytecode off the host.
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import desktop_evidence as desktop
import turn_continuity as continuity
import return_relay as relay
from plan_check import bind_criteria, bind_plan, compare_plan, plan_hint, require_desktop_return
from reviews import known as table_exists, review
from return_audit import PROTECTION

STATES = ('ready', 'human', 'external', 'withdrawn', 'delivered')
REMINDER = ("Relire le dernier mandat et la fiche Obsidian du projet. Une tâche avait été "
            "déclarée prête. Vérifier sa révision, les droits et les préconditions avant "
            "de reprendre. Une suspension ou un retrait plus récent prévaut.")

APEX_CHECK = (
    f"{PROTECTION}. Toujours vérifier APEX dans le périmètre attribué. Relire la méthode du projet "
    "ou appliquer analyse, plan, réalisation autorisée et vérification. Vérifier le véritable appelant "
    "hors test. Distinguer source, recette, installation et observation. Pour chaque discussion fille, "
    "transmettre les protections applicables au prochain mandat, vérifier réception puis application. "
    "Côté fille, confirmer la révision, appliquer les protections et rendre preuve, limites, suite et responsable. "
    "Aucun réveil pour la seule diffusion de consignes. "
    "Pour une transmission inter-fils autorisée, ouvrir relay avant l’envoi unique, "
    "lier le tour réel et lire inbox dans pending --next. Voir references/revues.md. "
    "Côté producteur, inclure le bloc RETOUR confié dans la première remise. "
    "BOUCLES-GRAPHE v1. Lire references/boucles-graphe.md de reprise-mandat. "
    "Définir le refus avant production. Découper par impact, nommer les entrées consommées, "
    "isoler les revues, fusionner par code et décider sur preuves. Traiter les branches indépendantes. "
    "Renvoyer uniquement unité, verdict, cause, preuve et périmètre au producteur. "
    "Replan dès écart, contrôler le budget, aucun rejeu incertain. Irréversible réservé à l’humain. "
    "Réinjecter la contrainte vérifiée au prochain découpage. Mesurer le chemin et la première action. "
)
RECONCILE = APEX_CHECK + (
    "Pour une discussion de travail, avant de rendre la main, même avec un registre vide, "
    "retrouver dans le fil le dernier mandat et sa portée. Depuis Accueil.md du coffre "
    "Pilotage des projets, ouvrir uniquement la fiche de ce mandat. Rapprocher les "
    "attributions de cette discussion des reçus de même révision. Poursuivre maintenant "
    "chaque suite permise et rendre son résultat au demandeur. Respecter les arrêts, "
    "retraits, budgets, échéances et propriétaires. Une note seule ne donne aucun droit. "
    "Avant tout bilan, examiner les prochaines actions que la réponse allait proposer à Fabrice. "
    "Exécuter soi-même toute action déjà attribuée, autorisée et possible, et rendre le résultat. "
    "Après chaque résultat, actualiser la décision et examiner la suite dans ce même tour. "
    "Une validation de lot ne vaut pas clôture du projet. Une validation humaine finale "
    "attendue ne suspend pas la préparation autorisée. "
    "Une preuve externe manquante bloque seulement la tâche qui en dépend. "
    "Pour une suite neuve déjà autorisée et vérifiée, utilise handoff --follow-task "
    "avec --follow-evidence lors de la remise. Relis la décision actuelle avant tout effet. "
    "Si tout est livré ou bloqué, indiquer le responsable et le fait qui permettra la reprise."
)


def state_path():
    """Return a private per-user ledger location; never derive paths from event text or repository files."""
    return Path.home()/'.local/state/swarm-continuity/decisions.sqlite3'

def connect(path):
    """Return an open local ledger with its core schema initialized atomically.

    Create the private parent if missing. Roll back incomplete initialization,
    close the connection on failure and propagate the original SQLite error.
    The caller owns the returned connection and starts its own transaction.
    """
    path.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    conn=sqlite3.connect(path)
    try:
        # One commit for cold start, including concurrent first hook calls.
        with conn:
            conn.execute("BEGIN IMMEDIATE")
            conn.execute('CREATE TABLE IF NOT EXISTS tasks (project TEXT, session TEXT, task TEXT, rev INTEGER, state TEXT, evidence TEXT, available INTEGER, PRIMARY KEY(project,session,task))')
            conn.execute(
                "CREATE TABLE IF NOT EXISTS turn_checks ("
                "project TEXT, session TEXT, pending INTEGER NOT NULL, PRIMARY KEY(project,session))"
            )
            conn.execute(
                "CREATE TABLE IF NOT EXISTS identified_turns ("
                "project TEXT, session TEXT, turn_id TEXT, pending INTEGER NOT NULL, "
                "PRIMARY KEY(project,session,turn_id))"
            )
            conn.execute(
                "CREATE UNIQUE INDEX IF NOT EXISTS one_pending_identified_turn "
                "ON identified_turns(project,session) WHERE pending=1"
            )
            conn.execute(
                "CREATE TABLE IF NOT EXISTS wait_notices ("
                "project TEXT, session TEXT, digest TEXT NOT NULL, PRIMARY KEY(project,session))"
            )
            conn.execute(
                "CREATE TABLE IF NOT EXISTS late_ready ("
                "project TEXT, session TEXT, task TEXT, rev INTEGER NOT NULL, "
                "PRIMARY KEY(project,session,task))"
            )
    except BaseException:
        conn.close()
        raise
    return conn

def mark_late_ready(db, key, revision):
    """Mark a new ready decision after a consumed check, within the caller's transaction."""
    db.execute(
        "INSERT INTO late_ready SELECT ?,?,?,? FROM turn_checks "
        "WHERE project=? AND session=? AND pending=0",
        (*key, revision, *key[:2]),
    )


def record(db, project, session, task, rev, state, evidence):
    """Persist an explicit decision and mark a new ready revision after a check.

    Replays leave the task and its marker alone. Reject conflicts and stale
    revisions. A superseding decision removes the previous marker atomically.
    A protected Desktop delivery needs a reviewed handoff, never a status edit.
    """
    if not all(isinstance(v,str) and v.strip() for v in (project,session,task,evidence)) or type(rev) is not int or rev<1 or state not in STATES:
        raise ValueError('Invalid task, session, revision, state or evidence reference')
    with db:
        db.execute('BEGIN IMMEDIATE')
        key=(project,session,task)
        old=db.execute('SELECT rev,state,evidence FROM tasks WHERE project=? AND session=? AND task=?',key).fetchone()
        if old==(rev,state,evidence):return
        if state == "delivered" and any(x["task"] == task for x in relay.inbox(db, key[:2])):
            raise ValueError("Use handoff for a routed receipt")
        if state == "delivered" and task in desktop.protected(db, key[:2]):
            raise ValueError("Use handoff with the verified Desktop receipt")
        if old and old[0]>=rev:raise ValueError('Stale or conflicting revision')
        db.execute('INSERT OR REPLACE INTO tasks VALUES (?,?,?,?,?,?,?)',(*key,rev,state,evidence,int(state=='ready')))
        db.execute("DELETE FROM late_ready WHERE project=? AND session=? AND task=?", key)
        if state == "ready":
            mark_late_ready(db, key, rev)
            continuity.capture(db, key[:2])



SKIP_DECISIONS = (
    " Passer / skip : retrouve la décision explicite dans gates.py show. Vérifie le périmètre, "
    "le titulaire et les retraits. Applique une dispense valable sans redemander confirmation, "
    "puis poursuis si les autres contrôles passent. Ne contourne aucun droit de tiers. "
    "Tranche dans ton mandat. Diffère toute décision hors mandat "
    "avec son responsable et sa condition de retour. Suspends seulement la suite dépendante. "
    "Poursuis les travaux indépendants autorisés. Sans autre suite, termine le tour sans "
    "exiger une réponse. Ne sollicite pas à nouveau sans fait nouveau. Aucun accord implicite."
)
CHILD_CHECK = APEX_CHECK + (
    "Contrôle de la tâche déléguée. Vérifie uniquement le mandat reçu et son résultat. "
    "Si une étape autorisée reste inachevée, poursuis-la maintenant et rends le résultat "
    "final au parent. Respecte pause, retrait, limites et droits. Ne redélègue pas, "
    "ne répète aucun effet. Après chaque résultat, vérifie la prochaine action de ton mandat. "
    "Une suspension locale laisse avancer les autres tâches indépendantes autorisées. "
    "Si tout est livré ou bloqué, indique la preuve ou le fait qui permettra la reprise."
) + SKIP_DECISIONS
PARENT_CHECK = (
    "En cas de délégation, vérifie la remise avant de conclure. Une étape intermédiaire "
    "ne clôt pas la tâche. Si nécessaire, poursuis toi-même la suite autorisée avec "
    "les éléments disponibles, sans relancer le délégué ni répéter un effet. "
    "Distingue accusé, remise vérifiée et fin de l'objectif. Dès que la remise est vérifiée, "
    "rapproche la prochaine action de ses préconditions et engage-la si elle est autorisée. "
    "Respecte toute pause, tout retrait et les limites du mandat. "
    "Si une suite est déjà attribuée, vérifie son état sans créer de doublon. "
) + SKIP_DECISIONS


def delegation_check(db, scope, event, payload, turn_id):
    """Claim one native child/return check inside the caller's transaction.

    Key by resolved project, session, event, turn if supplied, and native ID.
    No prompt, response, transcript or parent task is read or changed. SQLite
    errors propagate. The first handback is withheld once per agent and
    replays of that same call remain denied. A claim proves a decision, not delivery or permission.
    """
    early = event == "PreToolUse"
    child = early or event == "SubagentStop"
    if early:
        call = payload.get("tool_use_id")
        if (payload.get("tool_name") != "SubagentHandback"
                or not isinstance(call, str) or not call.strip()):
            return {}
    elif child:
        kind = payload.get("agent_type")
        if not isinstance(kind, str) or not kind.strip():
            return {}
    elif payload.get("tool_name") != "Agent":
        return {}
    identity = payload.get("agent_id" if child else "tool_use_id")
    if not isinstance(identity, str) or not identity.strip():
        return {}
    db.execute(
        "CREATE TABLE IF NOT EXISTS delegation_checks ("
        "project TEXT NOT NULL, session TEXT NOT NULL, event TEXT NOT NULL, "
        "turn TEXT NOT NULL, identity TEXT NOT NULL, "
        "PRIMARY KEY(project,session,event,turn,identity))"
    )
    # Handback precedes Stop in Claude auto mode. Share one child check.
    key = (*scope, "SubagentStop" if early else event, turn_id or "", identity)
    claimed = db.execute(
        "INSERT INTO delegation_checks VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
        key,
    )
    if claimed.rowcount == 1:
        db.execute("DELETE FROM wait_notices WHERE project=? AND session=?", scope)
    if early:
        attempt = (*scope, event, turn_id or "", json.dumps([identity, call]))
        if claimed.rowcount == 1:
            db.execute("INSERT INTO delegation_checks VALUES(?,?,?,?,?)", attempt)
        elif not db.execute(
            "SELECT 1 FROM delegation_checks WHERE project=? AND session=? AND event=? "
            "AND turn=? AND identity=?", attempt,
        ).fetchone():
            return {}
        return {"hookSpecificOutput": {
            "hookEventName": event, "permissionDecision": "deny",
            "permissionDecisionReason": CHILD_CHECK + " Ce premier envoi est retenu avant "
            "livraison. Vérifie chaque tâche indépendante, y compris si une autre est "
            "suspendue, puis rends le bilan final par un nouvel appel SubagentHandback.",
        }}
    if claimed.rowcount != 1:
        return {}
    if child:
        return {"decision": "block", "reason": CHILD_CHECK}
    return {"hookSpecificOutput": {"hookEventName": event,
                                   "additionalContext": APEX_CHECK + PARENT_CHECK + plan_hint(compare_plan(db, scope))}}


class InvalidDecision(sqlite3.DatabaseError):
    """One local decision violates the writer contract. Never include its contents."""


def scoped_tasks(db, scope, expected=None):
    """Read and validate one project/session without reading evidence text.

    Return the public pending view and whether even a closed row exists.
    If given a task/revision pair, return its state in the same snapshot,
    including closed decisions. Reject missing matches and inconsistent rows.
    """
    result = {"register": "present", "ready": [], "human": [], "external": []}
    rows = db.execute(
        "SELECT task,rev,state,available FROM tasks WHERE project=? AND session=? "
        "ORDER BY task",
        scope,
    )
    seen = set()
    for task, revision, state, available in rows:
        if (not isinstance(task, str) or not task.strip() or task in seen
                or type(revision) is not int or revision < 1 or state not in STATES
                or type(available) is not int or available not in (0, 1)
                or (available and state != "ready")):
            raise InvalidDecision("inconsistent decision in current scope")
        seen.add(task)
        if expected == (task, revision):
            result["expected_state"] = state
        if state in ("withdrawn", "delivered"):
            continue
        result[state].append({
            "task": task, "revision": revision, "available": bool(available)
        })
    if expected is not None and "expected_state" not in result:
        raise InvalidDecision("expected task revision not found in current scope")
    return result, bool(seen)


def repeated_wait(db, scope, plan, eligible):
    """Deduplicate consecutive idle checks inside the Stop transaction.

    Only identified turns without a submission qualify. Require pinned criteria,
    a successful plan and return audit and no unresolved successor. Include
    closed revisions and project policy versions. A new signal clears the
    comparison. Store only a digest, never infer authority or completion.
    SQLite failures propagate and roll back the turn claim.
    """
    previous = db.execute(
        "SELECT digest FROM wait_notices WHERE project=? AND session=?", scope
    ).fetchone()
    if (not eligible or plan["status"] != "matched_waits" or not plan["wait_allowed"]
            or not plan.get("criteria_sha256") or plan["checks"] or open_links(db, scope)):
        if previous:
            db.execute("DELETE FROM wait_notices WHERE project=? AND session=?", scope)
        return False
    rows = db.execute(
        "SELECT task,rev,state FROM tasks WHERE project=? AND session=? ORDER BY task", scope
    ).fetchall()
    policies = []
    if table_exists(db, "human_policies"):
        policies = db.execute(
            "SELECT mandate,author,version,scope,decision FROM human_policies "
            "WHERE project=? ORDER BY mandate,author,version", (scope[0],)
        ).fetchall()
    raw = json.dumps([PROTECTION, plan, rows, policies], sort_keys=True, separators=(",", ":"))
    digest = hashlib.sha256(raw.encode()).hexdigest()
    if previous == (digest,):
        return True
    db.execute("INSERT OR REPLACE INTO wait_notices VALUES(?,?,?)", (*scope, digest))
    return False


def outstanding_summary(db, scope, plan=None):
    """Return post-control counts without task IDs or proof text.

    Direct known sessions to private scoped checks. Include ready decisions without reminders. Propagate read errors so a
    failed Stop cannot silently claim work. This function performs no writes.
    """
    tasks, known = scoped_tasks(db, scope)
    count = sum(item["available"] for item in tasks["ready"])
    context = "" if known else " Aucune décision trouvée pour ce répertoire et cette session. Vérifie le périmètre attribué."
    if known:
        context = (
            " Ces comptes peuvent concerner un autre mandat. Lis pending --next avec "
            "--expect-project et --session. Retrouve la remise via open_links. "
            "Vérifie --from-handoff avec --expect-task, --expect-revision de livraison, "
            "--expect-receipt et, si prévue, --expect-follow-task à partir du mandat original. "
            "Un lien seul ne vaut pas preuve. Sans changement, ne répète ni effet ni bilan."
        )
    if tasks["ready"]:
        context += " Traite les suites prêtes après vérification, même si le rappel est consommé."
    elif tasks["external"] or tasks["human"]:
        context += (" Vérifie chez le demandeur la dernière remise et les tâches indépendantes "
                    "omises avant de conclure. Ne répète pas un contrôle inchangé.")
    return (
        f" Registre de cette discussion : {len(tasks['ready'])} prête(s), "
        f"{len(tasks['human'])} en attente humaine, "
        f"{len(tasks['external'])} en attente externe. "
        f"Nombre de tâches avec rappel disponible après contrôle : {count}. "
        "Rapproche toutes les tâches ouvertes de leurs reçus, même sans rappel. "
        "Ne relance pas une action dont le résultat reste incertain." + context
        + plan_hint(compare_plan(db, scope) if plan is None else plan)
    )


def hook(path, payload):
    """Handle a native event for an absolute cwd and nonempty session ID.

    A submission invalidates old readiness and schedules one mandate check.
    Submit preserves invalidation even if an inconsistent decision requires
    manual review. Stop validates the scope before claiming a ready revision.
    An empty scope without a submission gets one initial check. Invalid and
    already-continued events leave the database alone. SQLite errors propagate.
    Identified events reject replay and a Stop for a different pending turn.
    A fresh identified Stop may consume a new ready revision without a
    submission or request one check without a task. Child and Agent return
    events have their own replay protection. Without a turn ID, only a new decision recorded after a
    consumed check can open another reminder. The reply carries guidance
    only and confers no authority. Open decisions or a bound plan require
    a first reconciliation even when no ready reminder is available.
    Consecutive identical verified waits without a submission may then pass.
    """
    event = payload.get("hook_event_name")
    session = payload.get("session_id")
    cwd = payload.get("cwd")
    if not isinstance(session, str) or not session.strip():
        return {}
    if not isinstance(cwd, str) or not Path(cwd).is_absolute():
        return {}
    if event not in ("Stop", "UserPromptSubmit", "SubagentStop", "PostToolUse", "PreToolUse"):
        return {}
    if event in ("Stop", "SubagentStop") and payload.get("stop_hook_active") is not False:
        return {}

    turn_id = payload.get("turn_id")
    if turn_id is not None and (not isinstance(turn_id, str) or not turn_id.strip()):
        return {}
    scope = (str(Path(cwd).resolve()), session)
    db = connect(path)
    try:
        with db:
            db.execute("BEGIN IMMEDIATE")
            if event in ("SubagentStop", "PostToolUse", "PreToolUse"):
                return delegation_check(db, scope, event, payload, turn_id)
            identified = None
            if turn_id is not None:
                identified = db.execute(
                    "SELECT pending FROM identified_turns "
                    "WHERE project=? AND session=? AND turn_id=?",
                    (*scope, turn_id),
                ).fetchone()
            if event == "UserPromptSubmit":
                if identified is not None:
                    return {}
                db.execute("DELETE FROM wait_notices WHERE project=? AND session=?", scope)
                db.execute(
                    "UPDATE identified_turns SET pending=0 "
                    "WHERE project=? AND session=? AND pending=1", scope,
                )
                if turn_id is not None:
                    db.execute("INSERT INTO identified_turns VALUES (?,?,?,1)", (*scope, turn_id))
                try:
                    scoped_tasks(db, scope)
                except InvalidDecision:
                    # Human instructions supersede reminders even during reconciliation.
                    summary = " Registre incohérent. Vérifie manuellement le mandat et les reçus avant toute reprise."
                else:
                    summary = None
                db.execute(
                    "UPDATE tasks SET available=0 WHERE project=? AND session=? AND available=1 AND state='ready'",
                    scope,
                )
                db.execute(
                    "INSERT INTO turn_checks VALUES (?,?,1) "
                    "ON CONFLICT(project,session) DO UPDATE SET pending=1",
                    scope,
                )
                db.execute("DELETE FROM late_ready WHERE project=? AND session=?", scope)
                return {"hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit",
                    "additionalContext": RECONCILE + SKIP_DECISIONS + (summary or outstanding_summary(db, scope))
                                         + ("" if summary else continuity.submit(db, scope, turn_id))
                                         + relay.notice(db, scope)
                }}

            check = db.execute(
                "SELECT pending FROM turn_checks WHERE project=? AND session=?", scope
            ).fetchone()
            pending_turn = db.execute(
                "SELECT turn_id FROM identified_turns WHERE project=? AND session=? AND pending=1",
                scope,
            ).fetchone()
            if identified == (0,) or (pending_turn is not None and pending_turn != (turn_id,)):
                return {}
            view, known = scoped_tasks(db, scope)  # Validate even a consumed Stop.
            if turn_id is None and check == (0,):
                task = db.execute(
                    "SELECT tasks.task FROM late_ready JOIN tasks USING (project,session,task,rev) "
                    "WHERE late_ready.project=? AND late_ready.session=? "
                    "AND tasks.available=1 AND tasks.state='ready' ORDER BY tasks.task LIMIT 1",
                    scope,
                ).fetchone()
            else:
                task = db.execute(
                    "SELECT task FROM tasks WHERE project=? AND session=? "
                    "AND available=1 AND state='ready' ORDER BY task LIMIT 1",
                    scope,
                ).fetchone()
            if turn_id is None and task is None and check == (0,):
                return {}
            if turn_id is None and task is None and check is None:
                # Only a wholly closed, unbound history may skip the initial check.
                if (known and not any(view[key] for key in ("ready", "human", "external"))
                        and compare_plan(db, scope)["status"] == "unbound"):
                    return {}

            db.execute(
                "INSERT INTO turn_checks VALUES (?,?,0) "
                "ON CONFLICT(project,session) DO UPDATE SET pending=0",
                scope,
            )
            if turn_id is not None:
                db.execute(
                    "INSERT INTO identified_turns VALUES (?,?,?,0) "
                    "ON CONFLICT(project,session,turn_id) DO UPDATE SET pending=0",
                    (*scope, turn_id),
                )
            db.execute("DELETE FROM late_ready WHERE project=? AND session=?", scope)
            if task is not None:
                db.execute(
                    "UPDATE tasks SET available=0 WHERE project=? AND session=? AND task=?",
                    (*scope, task[0]),
                )
            plan = compare_plan(db, scope)
            hint = continuity.stop(db, scope, turn_id, payload.get("last_assistant_message"))
            if relay.deposit(db, scope, turn_id, payload.get("last_assistant_message")):
                hint += " Retour déposé dans le registre du demandeur. Aucun renvoi."
            hint += relay.notice(db, scope)
            idle = (turn_id is not None and pending_turn is None and check != (1,)
                    and task is None and not view["ready"])
            if repeated_wait(db, scope, plan, idle):
                return {}
            summary = outstanding_summary(db, scope, plan)
            prefix = REMINDER if task is not None else "Contrôle de fin de tour."
            return {"decision": "block", "reason": prefix + " " + RECONCILE + " " + PARENT_CHECK + summary + hint}
    finally:
        db.close()


def handoff_origin(db, scope, expected, state, expected_receipt=None):
    """Check a recorded N to N+1 handoff in the caller's read transaction.

    Return only the assignment revision. Missing, replaced or inconsistent
    links fail closed. Optionally compare an independently supplied reference
    exactly, without echoing it. This does not authenticate the receipt itself.
    """
    task, revision = expected
    if state != "delivered" or revision < 2:
        raise InvalidDecision("expected a current delivered revision")
    rows = db.execute(
        "SELECT h.prior_state,h.prior_evidence,h.receipt,t.evidence "
        "FROM verified_returns h JOIN tasks t USING(project,session,task) "
        "WHERE h.project=? AND h.session=? AND h.task=? AND h.rev=? AND t.rev=?",
        (*scope, task, revision - 1, revision),
    ).fetchall()
    if len(rows) != 1:
        raise InvalidDecision("expected one recorded handoff")
    prior, original, receipt, current = rows[0]
    if (prior not in ("ready", "external") or receipt != current
            or not all(isinstance(v, str) and v.strip() for v in (original, receipt))
            or original.strip() == receipt.strip()):
        raise InvalidDecision("inconsistent recorded handoff")
    if expected_receipt is not None and receipt != expected_receipt:
        raise InvalidDecision("unexpected handoff receipt reference")
    return revision - 1


def open_links(db, scope):
    """Locate open successors after context loss in the caller's read snapshot.

    Only return scoped IDs and revisions. Mark superseded parents for manual
    reconciliation. These pointers never prove a receipt or authorize a retry.
    Legacy ledgers have no links. Reject malformed or dangling rows.
    """
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='handoff_links'").fetchone():
        return []
    links = []
    rows = db.execute(
        "SELECT h.task,h.delivery,h.child,p.rev,p.state,c.rev,c.state "
        "FROM handoff_links h LEFT JOIN tasks p ON p.project=h.project "
        "AND p.session=h.session AND p.task=h.task LEFT JOIN tasks c "
        "ON c.project=h.project AND c.session=h.session AND c.task=h.child "
        "WHERE h.project=? AND h.session=? ORDER BY h.task,h.delivery", scope)
    for parent, delivery, child, rev, state, current, child_state in rows:
        if (type(delivery) is not int or delivery < 2 or rev is None or rev < delivery
                or current is None or parent == child or (current == 1 and child_state != "ready")
                or (rev == delivery and state != "delivered")):
            raise InvalidDecision("inconsistent handoff link")
        if child_state in ("withdrawn", "delivered"):
            continue
        links.append({"parent": parent, "delivery": delivery, "child": child,
                      "current_revision": current, "state": child_state,
                      "parent_current": rev == delivery})
    return links


def observe_turn(db, scope, turn):
    """Report only the exact turn marker in this read snapshot.

    An absent or legacy row requires manual reconciliation. A cleared marker
    may also mean supersession. No marker proves a Stop or work resumption.
    Never disclose another session or manufacture an event.
    """
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='identified_turns'").fetchone():
        return "unobserved"
    rows = db.execute("SELECT pending FROM identified_turns WHERE project=? AND session=? AND turn_id=?",
                      (*scope, turn)).fetchall()
    if not rows:
        return "unobserved"
    if len(rows) != 1 or type(rows[0][0]) is not int or rows[0][0] not in (0, 1):
        raise InvalidDecision("inconsistent turn marker")
    return "pending" if rows[0][0] else "cleared_or_superseded"


def pending(path, project, session, *, expect_project=None, expected=None, from_handoff=False,
            expected_receipt=None, expected_child=None, discover=False, expect_turn=None):
    """Read outstanding decisions for one resolved cwd and exact session.

    Return a point-in-time view without evidence text. A missing register is
    an empty view only for discovery. With an assigned absolute project,
    require matching cwd and at least one decision, even if already closed.
    An optional exact task/revision requires this strict scope and returns
    expected_state. With from_handoff verify its recorded predecessor in
    the same snapshot. Discovery also compares a bound plan to all open tasks.
    Strict recovery can pin a receipt and a successor from
    the original request. Discovery returns private open links in a known scope.
    With expect_turn, expose the exact marker independently of task readiness.
    Missing attribution requires reconciliation and cannot justify waiting.
    Reject inconsistent scoped rows and WAL without writing.
    """
    if expect_turn is not None and (not discover or not isinstance(expect_turn, str)
                                    or not expect_turn or not expect_turn.isprintable()
                                    or expect_turn.strip() != expect_turn):
        raise InvalidDecision("exact turn requires discovery and a nonempty ID")
    if from_handoff and expected is None:
        raise InvalidDecision("handoff requires an exact delivered revision")
    if discover and expect_project is None:
        raise InvalidDecision("link discovery requires an assigned project")
    if expected_receipt is not None or expected_child is not None:
        if (not from_handoff or not isinstance(expected_receipt, str) or not expected_receipt.strip()
                or (expected_child is not None and
                    (not isinstance(expected_child, str) or not expected_child.strip()))):
            raise InvalidDecision("strict recovery requires a receipt and a recorded handoff")
    if expected is not None and expect_project is None:
        raise InvalidDecision("exact revision requires an assigned project")
    if expect_project is not None:
        assigned_project = Path(expect_project)
        if not assigned_project.is_absolute() or str(assigned_project.resolve(strict=True)) != project:
            raise sqlite3.DatabaseError("unexpected project directory")
    result = {"register": "absent", "ready": [], "human": [], "external": []}
    try:
        if not stat.S_ISREG(path.stat().st_mode):
            raise sqlite3.DatabaseError("register is not a regular file")
        with path.open("rb") as source:
            header = source.read(20)
    except FileNotFoundError:
        # A dangling symlink is an inaccessible register, not an empty scope.
        if path.is_symlink() or expect_project is not None:
            raise
        return result

    if header[:16] != b"SQLite format 3\x00" or len(header) != 20:
        raise sqlite3.DatabaseError("invalid SQLite header")
    if header[18:20] != b"\x01\x01":
        raise sqlite3.DatabaseError("unsupported SQLite journal format for read-only inspection")
    db = sqlite3.connect(path.absolute().as_uri() + "?mode=ro", uri=True)
    try:
        db.execute("BEGIN")
        result, known = scoped_tasks(db, (project, session), expected)
        if from_handoff:
            result["handoff_from_revision"] = handoff_origin(
                db, (project, session), expected, result["expected_state"], expected_receipt)
            result.update(successor(db, (project, session), *expected))
            if expected_child is not None and result.get("successor", {}).get("task") != expected_child:
                raise InvalidDecision("unexpected or absent handoff successor")
            if expected_receipt is not None:
                result["receipt_matched"] = True
        if discover:
            result["inbox"] = relay.inbox(db, (project, session))
            result["continuity"] = continuity.inspect(db, (project, session), expect_turn)
            result["open_links"] = open_links(db, (project, session))
            result["plan_check"] = compare_plan(db, (project, session))
            known = known or result["plan_check"]["status"] != "unbound"
            if expect_turn is not None:
                marker = observe_turn(db, (project, session), expect_turn)
                result["turn_marker"] = marker
                if marker == "unobserved":
                    view = result["plan_check"]
                    view["checks"].append({"check": "reconcile_unobserved_turn"})
                    view.update(status="review", wait_allowed=False)
        if expect_project is not None and not known:
            raise sqlite3.DatabaseError("no decision for the assigned project and session")
    finally:
        db.close()
    return result


def coordination(view):
    """Describe only this directory/session snapshot for the private CLI.

    Use validated plan checks, never the text of associated notes. Surface
    changed or unavailable inputs by position, without hiding other work.
    This pure projection cannot infer receipt, permission or project status.
    """
    plan = view.get("plan_check", {})
    sources = [item["source_index"] for item in plan.get("checks", [])
               if item["check"] in ("result_input_changed", "result_input_unavailable")]
    if sources:
        action = "reconcile_linked_sources"
    elif view["ready"] or view.get("open_links") or not plan.get("wait_allowed"):
        action = "review_assignments_and_receipts"
    else:
        action = "verify_requester_and_independent_work"
    return {"scope": "project_session", "project_status": "not_established",
            "next": action, "sources": sources}


def follow_up(view):
    """Partition a validated snapshot into checks and deferred decisions.

    Every ready task remains visible after reminder consumption. Deferring a
    human choice neither mutates it nor establishes dependency independence.
    No client is launched. Report omissions and reconcile existing claims without resending.
    Flag changed live witnesses before interpreting a receipt. Distinguish an
    announced external start dependency from a live receipt or a ready action.
    Scope waits to this session and surface linked source changes before
    ordinary waits. Always return the APEX instruction, including when there
    are no open items. It reports no verdict. Surface outdated assessments
    without echoing evidence.
    Retain reserved or ready work and private omission checks. Surface a
    missing independent preparation review without disclosing its evidence.
    An omission never grants execution. The operator must review the mandate,
    actual owners, effects and receipts even when every declared wait matches.
    """
    checks = {"ready": "recheck_authority_and_effects", "external": "read_owner_receipt"}
    reserved = {r["task"]: r["check"] for r in view.get("plan_check", {}).get("checks", [])
                if r["check"] == "check_owner_turn_no_resend"}
    plan = view.get("plan_check", {})
    external = {task: "verify_authenticated_desktop" for task in plan.get("desktop_open", [])}
    for ref in plan.get("awaiting_start", []):
        external[ref["task"]] = "check_first_event_no_resend"
    for item in plan.get("checks", []):
        if item["check"] in ("result_start_unclassified", "result_start_notice_missing"):
            external[item["task"]] = "reconcile_start_and_notice"
        elif item["check"] in ("result_producer_lost", "result_journal_changed", "result_journal_unavailable"):
            external[item["task"]] = "reconcile_producer_and_receipt"
    missing = []
    for item in plan.get("checks", []):
        if item["check"] in ("result_not_planned", "check_assignment", "apex_assignment_missing"):
            missing.append(dict(task=item["task"], revision=item["revision"],
                                check="verify_missing_assignment_no_dispatch"))
        elif item["check"] == "apex_preparation_missing":
            missing.append({**item, "check": "review_preparation_before_wait"})
        elif item["check"].startswith("apex_"):
            missing.append({**item, "check": "review_apex_before_wait"})
    local = coordination(view)
    blocked = {item["task"]: item["check"] for item in plan.get("checks", [])
               if item["check"].startswith("graph_")}
    active = {row["task"] for group in checks for row in view[group]}
    missing.extend(item for item in plan.get("checks", [])
                   if item.get("task") in blocked and item["task"] not in active
                   and item["check"].startswith("graph_"))
    for packet in view.get("inbox", []):
        reserved.setdefault(packet["task"], "verify_relay_receipt" if packet["state"] == "received"
                            else "reconcile_relay_no_resend")
    gaps = {row["task"] for row in view.get("continuity", {}).get("unresolved", [])}
    reconcile = gaps.difference(reserved, blocked)
    unclaimed = any(row["task"] not in reserved and row["task"] not in blocked for row in view["ready"])
    return {
        "coordination": local,
        "next_checks": missing + [
            {"task": row["task"], "revision": row["revision"],
             "check": reserved.get(row["task"], blocked.get(row["task"],
                      external.get(row["task"], check) if group == "external" else
                      "reconcile_turn_before_resume" if row["task"] in reconcile else check))}
            for group, check in checks.items() for row in view[group]
        ],
        "deferred": [{"task": row["task"], "revision": row["revision"]} for row in view["human"]],
        "continuation": ("reconcile_turn_before_resume" if reconcile else
                         "review_ready_now" if unclaimed else "reconcile_reserved_review" if reserved
                         else "review_graph_before_wait" if blocked
                         else "reconcile_linked_sources" if local["sources"]
                         else "review_apex_before_wait" if any(item["check"].startswith("apex_")
                             for item in plan.get("checks", []))
                         else "review_open_results" if any(item["check"].startswith("result_")
                             for item in view.get("plan_check", {}).get("checks", []))
                         else "identify_plan_actions"
                         if plan.get("checks") else "await_initial_event_no_resend"
                         if plan.get("awaiting_start") else "compare_plan_and_assignments"),
        "apex_check": APEX_CHECK,
        "final_check": "reconcile_project_and_requester",
    }


def successor(db, scope, task, revision):
    """Read the recorded successor of a delivery in the same scope and snapshot.

    Older deliveries can have no link. Refuse orphaned or contradictory links.
    Report current state separately so that withdrawal always wins.
    """
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='handoff_links'").fetchone():
        return {}
    rows = db.execute(
        "SELECT h.child,t.rev,t.state FROM handoff_links h LEFT JOIN tasks t ON "
        "t.project=h.project AND t.session=h.session AND t.task=h.child "
        "WHERE h.project=? AND h.session=? AND h.task=? AND h.delivery=?",
        (*scope, task, revision),
    ).fetchall()
    if not rows:
        return {}
    if len(rows) != 1:
        raise InvalidDecision("ambiguous successor")
    child, current, state = rows[0]
    if (not isinstance(child, str) or not child.strip() or child == task
            or type(current) is not int or current < 1 or state not in STATES
            or (current == 1 and state != "ready")):
        raise InvalidDecision("inconsistent successor")
    return {"successor": {"task": child, "revision": 1,
                          "current_revision": current, "state": state}}


def append_successor(db, scope, task, delivery, child, mandate):
    """Append a fresh, explicitly assigned action inside the handoff transaction.

    Never overwrite another decision, infer authorization, run work or commit.
    Revision one is the initial record for a new ID. A failed insert aborts
    the caller's transaction, including its receipt and any reminder.
    """
    if db.execute("SELECT 1 FROM tasks WHERE project=? AND session=? AND task=?",
                  (*scope, child)).fetchone():
        raise InvalidDecision("successor already exists, reconcile its current decision")
    db.execute("CREATE TABLE IF NOT EXISTS handoff_links ("
               "project TEXT NOT NULL, session TEXT NOT NULL, task TEXT NOT NULL, "
               "delivery INTEGER NOT NULL, child TEXT NOT NULL, "
               "PRIMARY KEY(project,session,task,delivery), UNIQUE(project,session,child))")
    db.execute("INSERT INTO handoff_links VALUES(?,?,?,?,?)", (*scope, task, delivery, child))
    db.execute("INSERT INTO tasks VALUES(?,?,?,1,'ready',?,1)", (*scope, child, mandate))
    continuity.capture(db, scope)
    mark_late_ready(db, (*scope, child), 1)
    if successor(db, scope, task, delivery).get("successor") != {
            "task": child, "revision": 1, "current_revision": 1, "state": "ready"}:
        raise InvalidDecision("new successor not recorded")


def handoff(path, expected_project, session, task, revision, receipt, *,
            follow_task=None, follow_evidence=None, relay_sha256=None):
    """Record an operator-verified handback and return outstanding checks.

    Requires a previously inspected private ledger and a ready or external
    revision in this exact directory. Under a writer reservation archive the
    prior assignment and advance once. Require the exact packet digest for a
    routed assignment. Reject stale, duplicate or ambiguous
    input, rolling back all writes. The reference is an operator assertion,
    not proof of receipt authenticity, acceptance or authority to run work.
    Optional follow_task and follow_evidence must identify a fresh and
    separately authorized next action. Both changes commit or neither does.
    When Desktop evidence is required, validate its reviewed pin and message
    before writing either change. Failure leaves the prior decision intact.
    """
    project = str(Path.cwd().resolve())
    target = Path(expected_project)
    if (not target.is_absolute() or str(target.resolve(strict=True)) != project
            or not all(isinstance(s, str) and s.strip() for s in (session, task, receipt))
            or type(revision) is not int or not 1 <= revision < 2**63 - 1
            or path.is_symlink() or not path.is_file()):
        raise InvalidDecision("invalid handback scope or input")
    if follow_task is not None or follow_evidence is not None:
        if (not all(isinstance(s, str) and s.strip() and s == s.strip()
                    for s in (follow_task, follow_evidence))
                or follow_task == task.strip() or follow_evidence == receipt.strip()):
            raise InvalidDecision("expected a fresh task and a separate mandate reference")
    key = (project, session, task)
    db = sqlite3.connect(path.absolute().as_uri() + "?mode=rw", uri=True)
    try:
        with db:
            db.execute("BEGIN IMMEDIATE")
            view, _ = scoped_tasks(db, key[:2], (task, revision))
            if not relay.verified(db, key, revision, relay_sha256):
                raise InvalidDecision("missing or mismatched relay receipt")
            state = view["expected_state"]
            if state not in ("ready", "external"):
                raise InvalidDecision("current decision does not permit handback")
            try:
                require_desktop_return(db, key, revision, receipt)
            except (OSError, ValueError, TypeError, RuntimeError) as error:
                raise InvalidDecision("Check pinned authenticated Desktop evidence") from error
            prior, = db.execute(
                "SELECT evidence FROM tasks WHERE project=? AND session=? AND task=?", key
            ).fetchone()
            if not isinstance(prior, str) or not prior.strip() or prior.strip() == receipt.strip():
                raise InvalidDecision("a distinct handback reference is required")
            db.execute(
                "CREATE TABLE IF NOT EXISTS verified_returns (project TEXT, session TEXT, "
                "task TEXT, rev INTEGER, prior_state TEXT, prior_evidence TEXT, receipt TEXT, "
                "PRIMARY KEY(project,session,task,rev))"
            )
            db.execute("INSERT INTO verified_returns VALUES (?,?,?,?,?,?,?)",
                       (*key, revision, state, prior, receipt))
            changed = db.execute(
                "UPDATE tasks SET state='delivered',rev=?,evidence=?,available=0 "
                "WHERE project=? AND session=? AND task=? AND rev=? AND state=?",
                (revision + 1, receipt, *key, revision, state),
            )
            if changed.rowcount != 1:
                raise InvalidDecision("handback did not match exactly one task")
            db.execute("DELETE FROM late_ready WHERE project=? AND session=? AND task=?", key)
            if follow_task is not None:
                append_successor(db, key[:2], task, revision + 1, follow_task, follow_evidence)
            after, _ = scoped_tasks(db, key[:2], (task, revision + 1))
            if after["expected_state"] != "delivered":
                raise InvalidDecision("handback did not persist")
            after["inbox"] = relay.inbox(db, key[:2])
            after["plan_check"] = compare_plan(db, key[:2])
            return {"delivered_revision": revision + 1, "plan_check": after["plan_check"], **follow_up(after),
                    **successor(db, key[:2], task, revision + 1)}
    finally:
        db.close()


def main():
    """Dispatch hooks, decisions, explicit plan binding or scoped read-only inspection.

    --require-wait emits the private comparison and exits 3 on unresolved work.
    Relay commands reserve or pin a return and accept an explicit producer fallback.
    This never starts a task or infers permission from the plan.
    """
    os.umask(0o077)
    parser=argparse.ArgumentParser(description=__doc__)
    sub=parser.add_subparsers(dest='mode',required=True)
    sub.add_parser('hook')
    relay.commands(sub)
    link = sub.add_parser("bind-plan", help="link an explicit Markdown plan to this session")
    for field in ("expect-project", "session", "file"):
        link.add_argument("--" + field, required=True)
    link.add_argument("--previous", help="exact previously bound path when replacing it")
    criteria = sub.add_parser("bind-criteria", help="pin reviewed result criteria separately from the action plan")
    for field in ("expect-project", "session", "file"):
        criteria.add_argument("--" + field, required=True)
    criteria.add_argument("--previous-sha256", help="prior result contract digest required for replacement")
    inquiry = sub.add_parser("pending", help="inspect decisions for the current directory")
    inquiry.add_argument("--session", required=True, help="exact launcher session ID")
    inquiry.add_argument("--expect-project", help="require assigned absolute cwd and known session")
    inquiry.add_argument("--expect-message", help="check the public message supplied on stdin against this turn")
    inquiry.add_argument("--expect-turn", help="compare only the assigned turn marker, without claiming a Stop")
    inquiry.add_argument("--expect-task", help="require the assigned task and revision")
    inquiry.add_argument("--expect-receipt", help="compare a non-secret original handoff reference")
    inquiry.add_argument("--expect-follow-task", help="also require the originally assigned successor")
    inquiry.add_argument("--expect-revision", type=int, help="exact positive decision revision")
    inquiry.add_argument("--next", action="store_true", help="show checks separately from deferred decisions")
    inquiry.add_argument("--require-wait", action="store_true",
                         help="return 3 unless every planned and open task is accounted for and waiting")
    inquiry.add_argument("--from-handoff", action="store_true",
                         help="require the exact current delivery and its recorded handoff")
    inquiry.add_argument("--defer", action="store_true", help="defer an exact human decision without mutation")
    returned = sub.add_parser("handoff", help="record an independently verified receipt once")
    for field in ("expect-project", "session", "task", "receipt"):
        returned.add_argument("--" + field, required=True)
    returned.add_argument("--revision", type=int, required=True, help="current assignment revision")
    returned.add_argument("--relay-sha256", help="pin the verified inbox packet")
    returned.add_argument("--follow-task", help="new ID of an explicitly authorized next action")
    returned.add_argument("--follow-evidence", help="distinct non-secret reference to its mandate")
    p=sub.add_parser('record')
    for key in ('session','task','evidence'):p.add_argument('--'+key,required=True)
    p.add_argument('--revision',required=True,type=int);p.add_argument('--state',required=True,choices=STATES)
    for operation in ("expect-review", "reserve-review"):
        entry = sub.add_parser(operation, help="pin or exclusively reserve a missing, authorized review")
        for field in ("expect-project", "session", "task", "owner", "after-task",
                      "after-receipt", "mandate", "request-sha256"):
            entry.add_argument("--" + field, required=True)
        for field in ("revision", "after-revision"):
            entry.add_argument("--" + field, required=True, type=int)
        if operation == "reserve-review":
            entry.add_argument("--idle-turn", required=True, help="last checked completed owner turn")
    a=parser.parse_args()
    if a.mode in ("expect-review", "reserve-review", "relay", "relay-return"):
        try:
            scope = (str(Path.cwd().resolve()), a.session)
            if a.expect_project != scope[0] or not a.session.strip():
                parser.error("exact project and session required")
            db = sqlite3.connect(state_path().absolute().as_uri() + "?mode=rw", uri=True)
            try:
                result = (relay.route(db, scope, a) if a.mode in ("relay", "relay-return")
                          else review(db, scope, a, compare_plan))
            finally:
                db.close()
        except (OSError, sqlite3.Error, ValueError, RuntimeError) as error:
            parser.exit(1, f"{a.mode}: {type(error).__name__}. Check mandate, owner, receipt and current state. Do not resend.\n")
        print(json.dumps(result), flush=True)
    elif a.mode == "bind-criteria":
        try:
            scope = (str(Path.cwd().resolve()), a.session)
            if a.expect_project != scope[0] or not a.session.strip():
                criteria.error("exact project and session required")
            db = sqlite3.connect(state_path().absolute().as_uri() + "?mode=rw", uri=True)
            try:
                digest = bind_criteria(db, scope, a.file, a.previous_sha256)
            finally:
                db.close()
        except (OSError, sqlite3.Error, ValueError, RuntimeError) as error:
            parser.exit(1, f"bind-criteria: {type(error).__name__}. Check scope, plan, outcome source and prior digest.\n")
        print(json.dumps({"criteria_sha256": digest}), flush=True)
    elif a.mode == "bind-plan":
        try:
            scope = (str(Path.cwd().resolve()), a.session)
            if a.expect_project != scope[0] or not a.session.strip():
                link.error("exact project and session required")
            db = connect(state_path())
            try:
                bind_plan(db, scope, a.file, a.previous)
            finally:
                db.close()
        except (OSError, sqlite3.Error, ValueError, RuntimeError) as error:
            parser.exit(1, f"bind-plan: {type(error).__name__}. Check scope, path, owner, block and prior binding.\n")
        print(json.dumps({"bound": True}))
    elif a.mode=='record':
        db=connect(state_path())
        try:
            record(db,str(Path.cwd().resolve()),a.session,a.task,a.revision,a.state,a.evidence)
        except ValueError as error:
            parser.exit(1, f"record: {error}. Check the revision and the required handoff.\n")
        finally:
            db.close()
    elif a.mode == "handoff":
        try:
            if (a.follow_task is None) != (a.follow_evidence is None):
                returned.error("provide both --follow-task and --follow-evidence")
            result = handoff(state_path(), a.expect_project, a.session, a.task, a.revision, a.receipt,
                             follow_task=a.follow_task, follow_evidence=a.follow_evidence,
                             relay_sha256=a.relay_sha256)
        except (OSError, sqlite3.Error) as error:
            reason = str(error) if isinstance(error, InvalidDecision) else type(error).__name__
            parser.exit(1, f"handoff: {reason}. Reconcile before any retry.\n")
        print(json.dumps(result, ensure_ascii=False))
    elif a.mode == "pending":
        if not a.session.strip():
            inquiry.error("--session must contain a session ID")
        expected = None
        if a.expect_task is not None or a.expect_revision is not None:
            if (not a.expect_project or not (a.expect_task or "").strip()
                    or a.expect_revision is None or a.expect_revision < 1):
                inquiry.error("provide --expect-project, --expect-task and positive --expect-revision together")
            expected = (a.expect_task, a.expect_revision)
        if a.from_handoff and (expected is None or a.defer):
            inquiry.error("--from-handoff requires an exact delivery without --defer")
        if a.expect_receipt is not None and (not a.from_handoff or not a.expect_receipt.strip()):
            inquiry.error("--expect-receipt requires --from-handoff and a nonempty reference")
        if a.expect_follow_task is not None and (a.expect_receipt is None or not a.expect_follow_task.strip()):
            inquiry.error("--expect-follow-task requires --expect-receipt and a nonempty task")
        if a.defer and expected is None:
            inquiry.error("--defer requires the assigned project, task and revision")
        if a.next and not a.expect_project:
            inquiry.error("--next requires --expect-project")
        if a.expect_turn is not None and (not a.next or not a.expect_turn.strip()):
            inquiry.error("--expect-turn requires --next and a nonempty turn ID")
        if a.expect_message is not None and (not a.expect_turn or not a.expect_message.strip()
                or (a.from_handoff and a.expect_receipt != a.expect_message)):
            inquiry.error("--expect-message requires an exact turn and matching receipt for handoffs")
        if a.require_wait and not a.next:
            inquiry.error("--require-wait requires --next")
        try:
            result = pending(state_path(), str(Path.cwd().resolve()), a.session,
                             expect_project=a.expect_project, expected=expected, from_handoff=a.from_handoff,
                             expected_receipt=a.expect_receipt, expected_child=a.expect_follow_task,
                             discover=a.next, expect_turn=a.expect_turn)
            if a.defer and result.get("expected_state") != "human":
                raise InvalidDecision("only a current human decision can be deferred")
            if a.next or a.defer:
                result.update(follow_up(result))
            if a.expect_message is not None:
                result["report"] = continuity.audit(sys.stdin, a.session, a.expect_turn,
                                                     a.expect_message, result["continuity"]["draft"])
        except (OSError, sqlite3.Error) as error:
            reason = error.strerror if isinstance(error, OSError) else str(error)
            parser.exit(1, f"pending: cannot read register: {reason}\n")
        print(json.dumps(result, ensure_ascii=False))
        if "report" in result and result["report"].get("missing") != []:
            parser.exit(3, "pending: invalid or incomplete report. Check the original public item.\n")
        if a.require_wait and not result["plan_check"]["wait_allowed"]:
            parser.exit(3, "pending: waiting not established. Reconcile plan_check and independent work.\n")
    else:print(json.dumps(hook(state_path(),json.load(sys.stdin)),ensure_ascii=False))
if __name__=='__main__':main()
