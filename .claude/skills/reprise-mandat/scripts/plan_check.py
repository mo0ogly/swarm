"""Private comparison of an explicitly linked project plan and a session ledger.

A plan is a discovery aid. It cannot grant permissions, create decisions,
consume reminders or issue commands. Hooks receive only aggregate guidance.
"""
import json
import os
from pathlib import Path
import sqlite3
import stat

from reviews import review_checks


class PlanError(ValueError):
    """The supplied plan cannot justify waiting. Messages contain no document data."""


def unique(pairs):
    """Reject duplicate object keys before JSON can silently overwrite them."""
    result = {}
    for key, value in pairs:
        if key in result:
            raise PlanError("duplicate key")
        result[key] = value
    return result


def read_plan(filename, scope):
    """Read one versioned block from an explicitly chosen private local Markdown note.

    Require a stable regular owner-controlled file and the exact project/session.
    Reject malformed or repeated rows. Do not follow links or interpret prose.
    """
    path = Path(filename)
    if not path.is_absolute() or path.suffix != ".md" or path.resolve(strict=True) != path:
        raise PlanError("expected a canonical Markdown path")
    fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o022:
            raise PlanError("expected an owner-controlled regular file")
        lines = stream.read().decode("utf-8").splitlines()
        after = path.stat(follow_symlinks=False)
        if (not os.path.samestat(info, after) or info.st_mtime_ns != after.st_mtime_ns
                or info.st_ctime_ns != after.st_ctime_ns or info.st_size != after.st_size):
            raise PlanError("plan changed during read")
    marker = "```reprise-plan"
    if lines.count(marker) != 1:
        raise PlanError("expected one plan block")
    start = lines.index(marker) + 1
    end = lines.index("```", start)
    plan = json.loads("\n".join(lines[start:end]), object_pairs_hook=unique)
    if (not isinstance(plan, dict) or set(plan) != {"version", "project", "session", "actions"}
            or type(plan["version"]) is not int or plan["version"] != 1
            or (plan["project"], plan["session"]) != scope
            or not isinstance(plan["actions"], list) or not plan["actions"]):
        raise PlanError("incomplete or foreign plan")
    actions = {}
    for row in plan["actions"]:
        if (not isinstance(row, dict) or set(row) != {"task", "revision", "state", "owner", "trigger"}
                or type(row["revision"]) is not int or not 1 <= row["revision"] < 2**63
                or not all(isinstance(row[k], str) and row[k].strip() == row[k] and row[k]
                           and row[k].isprintable() for k in ("task", "owner", "trigger"))
                or row["state"] not in ("candidate", "human", "external")
                or row["task"] in actions):
            raise PlanError("invalid or duplicate plan action")
        actions[row["task"]] = row
    return actions


def bind_plan(db, scope, filename, previous=None):
    """Bind an already checked plan path once, comparing the old path on replacement.

    Scope is the resolved working directory and exact session. Only this link
    changes. Invalid input or a concurrent change must preserve the prior link.
    """
    if not scope[1].strip():
        raise PlanError("missing session")
    read_plan(filename, scope)
    with db:
        db.execute("BEGIN IMMEDIATE")
        db.execute("CREATE TABLE IF NOT EXISTS project_plans (project TEXT NOT NULL, "
                   "session TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(project,session))")
        old = db.execute("SELECT path FROM project_plans WHERE project=? AND session=?", scope).fetchone()
        if old == (filename,):
            return
        if (old[0] if old else None) != previous:
            raise PlanError("plan binding changed")
        db.execute("INSERT OR REPLACE INTO project_plans VALUES (?,?,?)", (*scope, filename))


def compare_plan(db, scope):
    """Compare open actions in both directions inside the caller's read snapshot.

    Preserve candidate IDs in private output only. Never infer that an omitted
    task is ready. Missing, unreadable and outdated plans cannot justify waiting.
    """
    absent = {"status": "unbound", "checks": [], "wait_allowed": False}
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='project_plans'").fetchone():
        return absent
    binding = db.execute("SELECT path FROM project_plans WHERE project=? AND session=?", scope).fetchone()
    if not binding:
        return absent
    try:
        plan = read_plan(binding[0], scope)
    except (OSError, ValueError, TypeError, RuntimeError):
        return {**absent, "status": "unreadable_or_invalid"}
    rows = {task: (rev, state) for task, rev, state in db.execute(
        "SELECT task,rev,state FROM tasks WHERE project=? AND session=?", scope)}
    checks = []
    waiting = []
    for task, action in plan.items():
        revision, state = action["revision"], action["state"]
        current = rows.get(task)
        if current is None:
            reason = "check_assignment" if state == "candidate" else "missing_decision"
        elif current == (revision, "ready") and state == "candidate":
            reason = "review_ready"
        elif current != (revision, state):
            reason = "reconcile_revision_or_state"
        else:
            waiting.append({"task": task, "revision": revision, "state": state})
            continue
        checks.append({"task": task, "revision": revision, "check": reason})
    for task, (rev, state) in rows.items():
        if task not in plan and state not in ("delivered", "withdrawn"):
            checks.append({"task": task, "revision": rev, "check": "missing_from_plan"})
    reviews = review_checks(db, scope, plan, rows)
    # A claim supersedes the generic ready hint, never a conflicting plan state.
    reserved = {r["task"] for r in reviews if r["check"] == "check_owner_turn_no_resend"}
    checks = [r for r in checks if r["check"] != "review_ready" or r["task"] not in reserved]
    checks.extend(reviews)
    return {"status": "review" if checks else "matched_waits", "checks": checks,
            "waiting": waiting, "wait_allowed": bool(waiting) and not checks}


def plan_hint(view):
    """Give the hook a count and a mandatory procedure, never plan text or IDs."""
    n = len(view["checks"])
    reasons = {item["check"] for item in view["checks"]}
    if "missing_review_in_both" in reasons:
        result = ("Revue attendue absente du plan et des tâches. Le coordinateur vérifie le mandat, "
                  "le reçu et le dernier tour du destinataire puis utilise reserve-review. "
                  "Sur réservation neuve uniquement, transmettre la revue exacte, suivre et intégrer la réponse.")
    elif view["status"] == "unbound":
        result = "Plan non lié. Recenser les suites du plan, les responsables et les déclencheurs, puis utiliser bind-plan."
    elif view["status"] == "unreadable_or_invalid":
        result = "Plan illisible ou incohérent. Vérifier la fiche et les attributions manuellement."
    elif n:
        result = f"{n} action(s) à identifier ou à rapprocher dans le plan."
    else:
        result = "Attentes concordantes dans le périmètre déclaré. Vérifier aussi les nouveaux faits."
    if "reconcile_owner_before_reserving" in reasons:
        result += (" Revue en attente du même destinataire. Vérifier la réservation précédente "
                   "et le reçu dans son fil avant toute nouvelle attribution. "
                   "Poursuivre les autres suites indépendantes autorisées.")
    if "check_owner_turn_no_resend" in reasons:
        result += " Attribution déjà réservée. Retrouver son tour et sa remise, aucun second envoi."
    return (" " + result + " Avant de conclure à une attente, vérifier pending --next --require-wait. "
            "En cas de refus, lire plan_check.checks et rechercher chaque suite indépendante dans le mandat. "
            "Vérifier propriétaire, droits, révision, preuves et absence de doublon puis poursuivre toute action admissible. "
            "Un écart ne donne aucun droit. Ne pas répéter le rappel.")
