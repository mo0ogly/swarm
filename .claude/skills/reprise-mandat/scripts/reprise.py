"""Request one mandate check at Stop, independently of task readiness."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import stat
import sys

STATES = ('ready', 'human', 'external', 'withdrawn', 'delivered')
REMINDER = ("Relire le dernier mandat et la fiche Obsidian du projet. Une tâche avait été "
            "déclarée prête. Vérifier sa révision, les droits et les préconditions avant "
            "de reprendre. Une suspension ou un retrait plus récent prévaut.")

RECONCILE = (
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
                "CREATE TABLE IF NOT EXISTS late_ready ("
                "project TEXT, session TEXT, task TEXT, rev INTEGER NOT NULL, "
                "PRIMARY KEY(project,session,task))"
            )
    except BaseException:
        conn.close()
        raise
    return conn

def record(db, project, session, task, rev, state, evidence):
    """Persist an explicit decision and mark a new ready revision after a check.

    Replays leave the task and its marker alone. Reject conflicts and stale
    revisions. A superseding decision removes the previous marker atomically.
    """
    if not all(isinstance(v,str) and v.strip() for v in (project,session,task,evidence)) or type(rev) is not int or rev<1 or state not in STATES:
        raise ValueError('Invalid task, session, revision, state or evidence reference')
    with db:
        db.execute('BEGIN IMMEDIATE')
        key=(project,session,task)
        old=db.execute('SELECT rev,state,evidence FROM tasks WHERE project=? AND session=? AND task=?',key).fetchone()
        if old==(rev,state,evidence):return
        if old and old[0]>=rev:raise ValueError('Stale or conflicting revision')
        db.execute('INSERT OR REPLACE INTO tasks VALUES (?,?,?,?,?,?,?)',(*key,rev,state,evidence,int(state=='ready')))
        db.execute("DELETE FROM late_ready WHERE project=? AND session=? AND task=?", key)
        if state == "ready":
            db.execute(
                "INSERT INTO late_ready SELECT ?,?,?,? FROM turn_checks "
                "WHERE project=? AND session=? AND pending=0",
                (*key, rev, project, session),
            )



CHILD_CHECK = (
    "Contrôle de la tâche déléguée. Vérifie uniquement le mandat reçu et son résultat. "
    "Si une étape autorisée reste inachevée, poursuis-la maintenant et rends le résultat "
    "final au parent. Respecte pause, retrait, limites et droits. Ne redélègue pas, "
    "ne répète aucun effet. Après chaque résultat, vérifie la prochaine action de ton mandat. "
    "Une suspension locale laisse avancer les autres tâches indépendantes autorisées. "
    "Si tout est livré ou bloqué, indique la preuve ou le fait qui permettra la reprise."
)
PARENT_CHECK = (
    "En cas de délégation, vérifie la remise avant de conclure. Une étape intermédiaire "
    "ne clôt pas la tâche. Si nécessaire, poursuis toi-même la suite autorisée avec "
    "les éléments disponibles, sans relancer le délégué ni répéter un effet. "
    "Distingue accusé, remise vérifiée et fin de l'objectif. Dès que la remise est vérifiée, "
    "rapproche la prochaine action de ses préconditions et engage-la si elle est autorisée. "
    "Respecte toute pause, tout retrait et les limites du mandat."
)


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
    return {"hookSpecificOutput": {"hookEventName": event, "additionalContext": PARENT_CHECK}}


def outstanding_summary(db, scope):
    """Summarize outstanding decisions inside the Stop transaction.

    Count ready tasks even after their reminder has been consumed. Return
    counts for this scope only, with no task IDs, private evidence or writes.
    SQLite read errors propagate, leaving the Stop transaction uncommitted.
    """
    counts = dict(db.execute(
        "SELECT state, COUNT(*) FROM tasks WHERE project=? AND session=? "
        "AND state IN ('ready','human','external') GROUP BY state",
        scope,
    ))
    return (
        f" Registre de cette discussion : {counts.get('ready', 0)} prête(s), "
        f"{counts.get('human', 0)} en attente humaine, "
        f"{counts.get('external', 0)} en attente externe. "
        "Les tâches prêtes incluent les rappels déjà consommés. "
        "Le registre ne remplace pas le rapprochement du mandat et des reçus."
    )


def hook(path, payload):
    """Handle a native event for an absolute cwd and nonempty session ID.

    A submission invalidates old readiness and schedules one mandate check.
    Stop claims it transactionally, optionally consuming a ready revision.
    An empty scope without a submission gets one initial check. Invalid and
    already-continued events leave the database alone. SQLite errors propagate.
    Identified events reject replay and a Stop for a different pending turn.
    A fresh identified Stop may consume a new ready revision without a
    submission or request one check without a task. Child and Agent return
    events have their own replay protection. Without a turn ID, only a new decision recorded after a
    consumed check can open another reminder. The reply carries guidance
    only and confers no authority.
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
                db.execute(
                    "UPDATE identified_turns SET pending=0 "
                    "WHERE project=? AND session=? AND pending=1", scope,
                )
                if turn_id is not None:
                    db.execute("INSERT INTO identified_turns VALUES (?,?,?,1)", (*scope, turn_id))
                db.execute(
                    "UPDATE tasks SET available=0 WHERE project=? AND session=? AND available=1",
                    scope,
                )
                db.execute(
                    "INSERT INTO turn_checks VALUES (?,?,1) "
                    "ON CONFLICT(project,session) DO UPDATE SET pending=1",
                    scope,
                )
                db.execute("DELETE FROM late_ready WHERE project=? AND session=?", scope)
                return {"hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit", "additionalContext": RECONCILE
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
                history = db.execute(
                    "SELECT 1 FROM tasks WHERE project=? AND session=? LIMIT 1", scope
                ).fetchone()
                if history is not None:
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
            summary = outstanding_summary(db, scope)
            prefix = REMINDER if task is not None else "Contrôle de fin de tour."
            return {"decision": "block", "reason": prefix + " " + RECONCILE + " " + PARENT_CHECK + summary}
    finally:
        db.close()


def pending(path, project, session):
    """Read outstanding decisions for one resolved cwd and exact session.

    Return a point-in-time view without evidence text. A missing register is
    an empty view; I/O and SQLite errors propagate. The register uses rollback
    journaling. Reject WAL databases to avoid creating or updating sidecars.
    """
    result = {"register": "absent", "ready": [], "human": [], "external": []}
    try:
        if not stat.S_ISREG(path.stat().st_mode):
            raise sqlite3.DatabaseError("register is not a regular file")
        with path.open("rb") as source:
            header = source.read(20)
    except FileNotFoundError:
        # A dangling symlink is an inaccessible register, not an empty scope.
        if path.is_symlink():
            raise
        return result

    if header[:16] != b"SQLite format 3\x00" or len(header) != 20:
        raise sqlite3.DatabaseError("invalid SQLite header")
    if header[18:20] != b"\x01\x01":
        raise sqlite3.DatabaseError("unsupported SQLite journal format for read-only inspection")
    db = sqlite3.connect(path.absolute().as_uri() + "?mode=ro", uri=True)
    try:
        rows = db.execute(
            "SELECT task,rev,state,available FROM tasks WHERE project=? AND session=? "
            "AND state IN ('ready','human','external') ORDER BY task",
            (project, session),
        )
        for task, revision, state, available in rows:
            result[state].append({
                "task": task, "revision": revision, "available": bool(available)
            })
    finally:
        db.close()
    result["register"] = "present"
    return result


def main():
    """Dispatch the hook, decision writer or read-only current-directory inspection."""
    os.umask(0o077)
    parser=argparse.ArgumentParser(description=__doc__)
    sub=parser.add_subparsers(dest='mode',required=True)
    sub.add_parser('hook')
    inquiry = sub.add_parser("pending", help="inspect decisions for the current directory")
    inquiry.add_argument("--session", required=True, help="exact launcher session ID")
    p=sub.add_parser('record')
    for key in ('session','task','evidence'):p.add_argument('--'+key,required=True)
    p.add_argument('--revision',required=True,type=int);p.add_argument('--state',required=True,choices=STATES)
    a=parser.parse_args()
    if a.mode=='record':
        db=connect(state_path())
        try:record(db,str(Path.cwd().resolve()),a.session,a.task,a.revision,a.state,a.evidence)
        finally:db.close()
    elif a.mode == "pending":
        if not a.session.strip():
            inquiry.error("--session must contain a session ID")
        try:
            result = pending(state_path(), str(Path.cwd().resolve()), a.session)
        except (OSError, sqlite3.Error) as error:
            reason = error.strerror if isinstance(error, OSError) else str(error)
            parser.exit(1, f"pending: cannot read register: {reason}\n")
        print(json.dumps(result, ensure_ascii=False))
    else:print(json.dumps(hook(state_path(),json.load(sys.stdin)),ensure_ascii=False))
if __name__=='__main__':main()
