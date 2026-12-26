"""Private comparison of an explicitly linked project plan and a session ledger.

A plan is a discovery aid. It cannot grant permissions, create decisions,
consume reminders or issue commands. Hooks receive only aggregate guidance.
"""
import desktop_evidence as desktop
import desktop_witness
import graph_check
import return_audit
import wait_watch
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import stat

from reviews import delivered, known, review_checks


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


def read_block(filename, scope, kind):
    """Read one versioned block from an explicitly chosen private local Markdown note.

    Require a stable regular owner-controlled file and the exact project/session.
    Only criteria may carry source metadata. Reject malformed or repeated
    rows. Do not follow links or interpret prose.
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
    marker = "```reprise-" + ("plan" if kind == "actions" else kind)
    if lines.count(marker) != 1:
        raise PlanError("expected one plan block")
    start = lines.index(marker) + 1
    end = lines.index("```", start)
    plan = json.loads("\n".join(lines[start:end]), object_pairs_hook=unique)
    fields = {"version", "project", "session", kind}
    if kind == "criteria" and isinstance(plan, dict):
        fields.update({"sources", "apex"} & plan.keys())
    if (not isinstance(plan, dict) or set(plan) != fields
            or type(plan["version"]) is not int or plan["version"] != 1
            or (plan["project"], plan["session"]) != scope
            or not isinstance(plan[kind], list) or not plan[kind]):
        raise PlanError("incomplete or foreign plan")
    return plan


def validate_start(start):
    """Check the shape of an external startup declaration without accessing its references.

    A notice records presentation only. A start reference remains subject to review.
    No field is a command, permission, delivery receipt or proof of recovery.
    """
    if not isinstance(start, dict):
        raise PlanError("invalid start declaration")
    if start.get("phase") == "needs_operator":
        fields = {"phase", "operator", "event"}
        if "notice" in start:
            fields.add("notice")
    elif start.get("phase") == "started":
        fields = {"phase", "event", "evidence"}
    else:
        raise PlanError("unknown start phase")
    if set(start) != fields or not all(desktop.reference(v) for v in start.values()):
        raise PlanError("invalid start declaration")


def read_criteria(filename, scope):
    """Return validated outcomes, digest, metadata pins and APEX report.

    No referenced path is opened. Invalid input raises ValueError before binding.
    """
    data = read_block(filename, scope, "criteria")
    digest = hashlib.sha256(json.dumps(data, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    criteria = {}
    for row in data["criteria"]:
        fields = {"task", "revision", "owner", "trigger", "state", "result"}
        if isinstance(row, dict) and row.get("state") == "delivered":
            fields.add("receipt")
        if isinstance(row, dict) and row.get("proof") == desktop.KIND:
            fields.add("proof")
            if row.get("state") == "delivered":
                fields.add("trace")
        if isinstance(row, dict) and row.get("state") == "external" and "watch" in row:
            wait_watch.validate(row["watch"])
            fields.add("watch")
            if "startup" in row:
                validate_start(row["startup"])
                fields.add("startup")
        if isinstance(row, dict) and "unit" in row:
            fields.add("unit")
        if (not isinstance(row, dict) or set(row) != fields
                or type(row["revision"]) is not int or not 1 <= row["revision"] < 2**63
                or not all(isinstance(row[k], str) and row[k].strip() == row[k] and row[k]
                           and row[k].isprintable() for k in fields - {"revision", "trace", "watch", "startup", "unit"})
                or row["state"] not in ("required", "delivered", "human", "external")
                or row["task"] in criteria or ("receipt" in row and row["revision"] < 2)):
            raise PlanError("invalid or duplicate outcome")
        if "trace" in fields:
            desktop.validate(row)
        criteria[row["task"]] = row
    graph_check.order(criteria)
    sources = data.get("sources", {})
    if "sources" in data and (type(sources) is not dict or not sources):
        raise PlanError("invalid source list")
    for path, fingerprint in sources.items():
        if (not isinstance(path, str) or not path.isprintable() or not Path(path).is_absolute()
                or str(Path(path)) != path or ".." in Path(path).parts
                or type(fingerprint) is not list or len(fingerprint) != 5
                or any(type(n) is not int for n in fingerprint)):
            raise PlanError("invalid source reference")
    if "apex" in data:
        return_audit.validate(data["apex"], scope)
    return criteria, digest, sources, data.get("apex")


def source_checks(sources):
    """Compare owner-approved local file metadata after pin verification.

    Report private one-based positions without exposing paths. Never read file
    contents, refresh pins, infer completion or authorize a retry.
    """
    checks = []
    for index, path in enumerate(sorted(sources), 1):
        try:
            if wait_watch.identity(path) == sources[path]:
                continue
            reason = "result_input_changed"
        except (OSError, ValueError, RuntimeError, OverflowError):
            reason = "result_input_unavailable"
        checks.append({"source_index": index, "check": reason})
    return checks


def bind_criteria(db, scope, filename, previous):
    """Pin reviewed outcome content by scope. Compare the old pin under a write lock.

    Check the independent sources and producer witnesses before binding.
    Stale pins, invalid input and aliases fail without changing decisions.
    Exact replays do not replace the row.
    """
    with db:
        db.execute("BEGIN IMMEDIATE")
        plan = db.execute("SELECT path FROM project_plans WHERE project=? AND session=?", scope).fetchone()
        if not plan or os.path.samefile(plan[0], filename):
            raise PlanError("independent plan required")
        read_plan(plan[0], scope)
        criteria, digest, sources, _ = read_criteria(filename, scope)
        if source_checks(sources) or any(os.path.samefile(filename, path) or os.path.samefile(plan[0], path)
                                         for path in sources):
            raise PlanError("independent source missing or changed")
        if any(wait_watch.changes(row["watch"]) for row in criteria.values() if "watch" in row):
            raise PlanError("wait witness changed")
        desktop.bind(db, scope, criteria)
        db.execute("CREATE TABLE IF NOT EXISTS result_sources (project TEXT NOT NULL, "
                   "session TEXT NOT NULL, path TEXT NOT NULL, digest TEXT NOT NULL, PRIMARY KEY(project,session))")
        old = db.execute("SELECT path,digest FROM result_sources WHERE project=? AND session=?", scope).fetchone()
        if old != (filename, digest):
            if (old[1] if old else None) != previous:
                raise PlanError("stale criteria binding")
            db.execute("INSERT OR REPLACE INTO result_sources VALUES (?,?,?,?)", (*scope, filename, digest))
    return digest


def require_desktop_return(db, key, revision, receipt):
    """Reopen the durable first step and check linked sources before delivery.

    Require the scoped original review in the handoff transaction. Missing
    or stale inputs propagate a refusal without recording a delivery.
    """
    scope, task = key[:2], key[2]
    if task not in desktop.protected(db, scope):
        return
    binding = db.execute("SELECT path,digest FROM result_sources WHERE project=? AND session=?", scope).fetchone()
    if binding:
        rows, actual, sources, _ = read_criteria(binding[0], scope)
        row = rows.get(task, {})
        if (actual == binding[1] and row.get("proof") == desktop.KIND
                and row.get("state") == "delivered" and row["revision"] == revision + 1
                and row["receipt"] == receipt):
            desktop_witness.reconcile(row["trace"])
            if source_checks(sources):
                raise PlanError("Desktop input changed before handoff")
            return
    raise PlanError("Desktop evidence required")


def result_checks(db, scope, plan_path, plan, rows):
    """Reconcile the pinned outcomes before waiting, independently of dispatch.

    Return checks, diagnostics and scoped inputs for the return audit.
    Never include the third item in CLI or hook output. Changed or missing
    inputs, linked file changes and changed producer identities prevent waiting. They never
    create permission or invalidate verified receipts. A watched Desktop needs an
    explicit start assessment. A changed witness takes priority over an old phase.
    """
    if not known(db, "result_sources"):
        return [], {}, ({}, {}, None)
    pin = db.execute("SELECT path,digest FROM result_sources WHERE project=? AND session=?", scope).fetchone()
    if not pin:
        return [], {}, ({}, {}, None)
    path, digest = pin
    info = {"criteria_sha256": digest}
    try:
        criteria, actual, sources, assessment = read_criteria(path, scope)
        if os.path.samefile(plan_path, path) or digest != actual:
            raise PlanError("review outcome contract change")
    except (OSError, ValueError, TypeError, RuntimeError):
        return [{"check": "result_source_changed"}], info, ({}, {}, None)
    checks = source_checks(sources)
    # Linked notes govern waiting. Only a matching handoff confirms a graph
    # receipt, and graph_check propagates missing inputs along declared edges.
    confirmed = set()
    info["independent_sources"] = len(sources)
    opened = [task for task, row in criteria.items() if row.get("proof") == desktop.KIND
              and not (row["state"] == "delivered" and delivered(db, scope, task, row["revision"], row["receipt"]))]
    if opened:
        info["desktop_open"] = opened
    for task, row in criteria.items():
        revision, state = row["revision"], row["state"]
        if "watch" in row:
            info.setdefault("observed_waits", []).append(task)
            changes = wait_watch.changes(row["watch"])
            checks.extend(dict(task=task, revision=revision, check=reason) for reason in changes)
            start = row.get("startup")
            if not changes and (start or row.get("proof") == desktop.KIND):
                ref = dict(task=task, revision=revision)
                if start is None:
                    checks.append(dict(ref, check="result_start_unclassified"))
                elif start["phase"] == "needs_operator":
                    if "notice" not in start:
                        checks.append(dict(ref, check="result_start_notice_missing"))
                    else:
                        info.setdefault("awaiting_start", []).append(ref)
                else:
                    info.setdefault("start_reported", []).append(ref)
        if state == "delivered":
            if delivered(db, scope, task, revision, row["receipt"]):
                confirmed.add(task)
                continue
            code = "result_receipt_mismatch"
        elif state in ("human", "external"):
            if (rows.get(task) == (revision, state) and task in plan
                    and all(plan[task][k] == row[k] for k in ("revision", "state", "owner", "trigger"))):
                continue
            code = "result_dependency_mismatch"
        else:
            code = "result_not_planned" if task not in plan and task not in rows else "result_unconfirmed"
        checks.append(dict(task=task, revision=revision, check=code))
    if any("unit" in row for row in criteria.values()):
        issues, info["graph"] = graph_check.audit(criteria, confirmed)
        checks.extend(issues)
    return checks, info, (criteria, sources, assessment)


def read_plan(filename, scope):
    """Parse the original action block without accepting invalid or duplicate rows."""
    plan = read_block(filename, scope, "actions")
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
    Before allowing an otherwise consistent wait after a handoff, check the
    independent APEX review against original returns and current scope.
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
    outcomes, info, audit = result_checks(db, scope, binding[0], plan, rows)
    checks.extend(outcomes)
    if waiting and not checks:
        try:
            issues, private = return_audit.inspect(db, scope, plan, rows, *audit)
        except (ValueError, TypeError, OverflowError):
            checks.append({"check": "apex_history_invalid"})
        else:
            checks.extend(issues)
            info.update(private)
    status = "awaiting_start" if info.get("awaiting_start") else "matched_waits"
    return {**info, "status": "review" if checks else status, "checks": checks,
            "waiting": waiting, "wait_allowed": bool(waiting) and not checks}


def plan_hint(view):
    """Give session-scoped hook guidance without identifiers or authority to act."""
    n = len(view["checks"])
    reasons = {item["check"] for item in view["checks"]}
    if any(code.startswith("graph_") for code in reasons):
        result = ("Graphe à revoir. Lire next_checks. Préserver chaque branche indépendante, "
                  "rapprocher tout effet incertain sans rejouer. Vérifier les droits avant correction. ")
    elif "apex_preparation_missing" in reasons:
        result = ("APEX : la recette est bloquée. Vérifier séparément la préparation possible "
                  "et son propriétaire. Engager une seule fois la suite autorisée après contrôle "
                  "du mandat et des reçus. En cas d’effet incertain, rapprocher sans rejouer.")
    elif any(code.startswith("apex_") for code in reasons):
        result = ("Revue APEX des suites manquante, périmée ou incomplète. Relire la remise originale, "
                  "vérifier le vrai appelant, l’application des protections par la fille et les étapes indépendantes. "
                  "Inscrire et traiter la suite oubliée avant l’attente. Ne jamais recopier une empreinte seule.")
    elif "missing_review_in_both" in reasons:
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
        result = "Listes rapprochées. Vérifier les demandes récentes, les résultats encore dus et les nouvelles preuves."
    graph = view.get("graph")
    if graph:
        result += (f" Graphe déclaré, {graph['accepted']} reçu(s) vérifié(s) sur {graph['declared']} unité(s). "
                   "Relire les contraintes apprises avant le prochain découpage.")
    for code, hint in graph_check.HINTS.items():
        if code in reasons:
            result += " " + hint
    if reasons & {"result_not_planned", "check_assignment", "apex_assignment_missing"}:
        result += (" Rechercher la suite omise dans next_checks. Vérifier attribution et effets avant "
                   "toute action, sans renvoi automatique.")
    elif view["status"] in ("matched_waits", "awaiting_start"):
        result += (" Comparer la suite de la dernière remise aux critères et au plan. "
                   "Séparer préparation, installation et preuve réelle. Inscrire et traiter "
                   "chaque étape indépendante autorisée qui manque aux listes.")
    if any(reason.startswith("result_") for reason in reasons):
        result += (" Un résultat attendu manque ou sa preuve est à vérifier. Relire le mandat, "
                   "traiter les suites autorisées et vérifier le reçu exact avant toute attente. "
                   "Une condition modifiée doit être examinée, jamais approuvée automatiquement.")
    elif "criteria_sha256" not in view and view["status"] == "matched_waits":
        result += " Aucun critère indépendant lié. Confronter les demandes du fil aux preuves avant d’attendre."
    if reasons & {"result_input_changed", "result_input_unavailable"}:
        result += (" Fiche associée modifiée ou indisponible. Retrouver la révision, le responsable, "
                   "le travail actif et le reçu avant toute attente. Ne rien renvoyer ni remplacer la référence.")
    elif not view.get("independent_sources"):
        result += (" Les fiches associées ne sont pas suivies automatiquement. Lire leurs dernières "
                   "remises et les travaux en cours même si les listes concordent.")
    if reasons & {"result_journal_changed", "result_producer_lost", "result_journal_unavailable"}:
        result += (" Attente invalidée. Examiner en priorité le journal et le reçu du même tour, "
                   "puis le producteur et ses effets avant toute reprise. Ne pas relancer à l’aveugle.")
    elif view.get("observed_waits"):
        result += (" Producteurs et journaux identifiés sans changement observé. "
                   "Leur présence ne prouve aucune progression. Vérifier le déclencheur et les suites indépendantes.")
    if "result_start_unclassified" in reasons:
        result += (" Démarrage non établi. Vérifier la première action utile et qui peut la réaliser. "
                   "Ne pas confondre le lancement de la fenêtre avec celui de la tâche.")
    if "result_start_notice_missing" in reasons:
        result += (" Vérifier si le geste initial indispensable a déjà été indiqué au titulaire. "
                   "Retrouver sa référence avant tout envoi. Ne pas solliciter une seconde fois.")
    if view.get("awaiting_start"):
        result += (" Démarrage non confirmé. Geste initial déjà indiqué. Vérifier le premier signal "
                   "sans réitérer la demande. Poursuivre les autres suites autorisées.")
    if view.get("desktop_open"):
        result += (" Reprise en fenêtre authentifiée encore à prouver. Exiger le premier témoin relu hors du banc. "
                   "En cas de perte, rapprocher le fil et le récepteur sans rejouer. Vérifier le même fil, "
                   "les deux chaînes client, serveur et commande, la disparition du groupe initial, "
                   "la cause de reprise sans Stop ni relance humaine et le reçu visible unique. "
                   "Ne jamais recopier une session ni interrompre les travaux actifs. "
                   "Poursuivre les autres suites autorisées.")
    if "reconcile_owner_before_reserving" in reasons:
        result += (" Revue en attente du même destinataire. Vérifier la réservation précédente "
                   "et le reçu dans son fil avant toute nouvelle attribution. "
                   "Poursuivre les autres suites indépendantes autorisées.")
    if "check_owner_turn_no_resend" in reasons:
        result += " Attribution déjà réservée. Retrouver son tour et sa remise, aucun second envoi."
    return (" Contrôle de ce fil uniquement. Une file vide ne permet pas de conclure sur le projet. "
            + result + " Avant de conclure à une attente, vérifier pending --next --require-wait. "
            "Lire coordination.sources, contrôler la dernière remise auprès du demandeur et distinguer "
            "ce qui reste au coordinateur. Préciser le responsable et le déclencheur du travail restant. "
            "En cas de refus, lire plan_check.checks et rechercher chaque suite indépendante dans le mandat. "
            "Vérifier propriétaire, droits, révision, preuves et absence de doublon puis poursuivre toute action admissible. "
            "Un écart ne donne aucun droit. Ne pas répéter le rappel.")
