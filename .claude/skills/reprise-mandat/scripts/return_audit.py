"""Reconcile a scoped APEX assessment before a wait after a handoff.

Never start a worker, parse conversation prose or read a path supplied by a
report. References are operator assertions. Only review of the originals can
establish that a child applied the protections or a real caller ran.
"""
import hashlib
import json
import re

from desktop_evidence import positive, reference
from reviews import delivered, known

PROTECTION = "PARENT-SUITE v1"
STAGES = {"source", "recipe", "installation", "observation"}


def require(condition):
    """Reject malformed input without printing private plan data."""
    if not condition:
        raise ValueError("invalid APEX assessment")


def validate(report, scope):
    """Validate an explicit private assessment before pinning the criteria.

    The supervisor distinguishes a local return from a child's return. A
    separate acknowledgement and application reference are required for the
    latter. An outstanding step must name an exact responsible task.
    Legacy reports stay readable. Inspect preparation separately when a
    recipe is on hold so that pending can identify the omitted stage.
    """
    require(type(report) is dict and set(report) == {"snapshot", "analysis", "plan", "delivery", "stages"})
    require(reference(report["snapshot"]) and re.fullmatch("[0-9a-f]{64}", report["snapshot"]))
    require(reference(report["analysis"]) and reference(report["plan"]))
    d = report["delivery"]
    require(type(d) is dict and d.get("mode") in ("local", "delegated"))
    fields = {"task", "revision", "receipt", "mode"}
    if d["mode"] == "delegated":
        fields |= {"thread", "turn", "protection", "ack", "application"}
    require(set(d) == fields and positive(d["revision"]) and 2 <= d["revision"] < 2**63)
    require(all(reference(d[k]) for k in fields - {"revision"}))
    if d["mode"] == "delegated":
        require(d["thread"] != scope[1] and d["protection"] == PROTECTION)
        require(len({d["ack"], d["application"], d["receipt"]}) == 3)
    stages = report["stages"]
    require(type(stages) is dict and set(stages) in (STAGES, STAGES | {"preparation"}))
    for name, stage in stages.items():
        require(type(stage) is dict and reference(stage.get("evidence")))
        status = stage.get("state")
        require(status in ("verified", "excluded", "blocked", "todo"))
        keys = {"state", "evidence"}
        if status in ("blocked", "todo"):
            keys |= {"task", "revision", "owner"}
            require(reference(stage.get("task")) and reference(stage.get("owner")))
            require(positive(stage.get("revision")) and stage["revision"] < 2**63)
            require(stage["task"] != d["task"])
        elif name == "source" and status == "verified":
            keys.add("caller")
            require(reference(stage.get("caller")) and stage["caller"] != stage["evidence"])
        require(set(stage) == keys)


def inspect(db, scope, plan, rows, outcomes, sources, report):
    """Compare the declared work to the handoff history in the caller's snapshot.

    Run before an otherwise matching wait. Cover every handoff, including a
    return omitted from all lists. A changed scope, receipt, decision, plan
    or independent criterion invalidates the previous assessment. Reminder
    consumption alone does not. A blocked recipe requires independent evidence
    of preparation, including any remaining task. Return private diagnostics,
    never permissions, and make no changes to the underlying decisions.
    """
    missing = ([{"check": "apex_history_invalid"}], {}) if report else ([], {})
    if not known(db, "verified_returns"):
        return missing
    history = db.execute(
        "SELECT task,rev,receipt FROM verified_returns WHERE project=? AND session=? ORDER BY rowid",
        scope).fetchall()
    if not history:
        return missing
    # Use insertion order only to select the most recent return. Reordering
    # invalidates the snapshot, never grants a right or authorizes a resend.
    task, revision, receipt = history[-1]
    require(reference(task) and positive(revision) and revision < 2**63 - 1 and reference(receipt))
    current = dict(task=task, revision=revision + 1)
    payload = (PROTECTION, scope, history, plan, rows, outcomes, sources)
    snapshot = hashlib.sha256(json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    info = {"apex_snapshot": snapshot, "apex_return": current}
    if not report:
        return [dict(current, check="apex_review_missing")], info
    d = report["delivery"]
    if (report["snapshot"] != snapshot or (d["task"], d["revision"], d["receipt"])
            != (task, revision + 1, receipt)):
        return [dict(current, check="apex_review_stale")], info
    # Later withdrawals or new holds supersede the decision, not its receipt.
    # A same-revision status label is never a substitute for the return.
    live = rows.get(task)
    replaced = live and live[0] > revision + 1 and live[1] in ("human", "external", "withdrawn")
    if not replaced and not delivered(db, scope, task, revision + 1, receipt):
        return [dict(current, check="apex_return_mismatch")], info
    if known(db, "review_obligations"):
        owner = db.execute(
            "SELECT owner FROM review_obligations WHERE project=? AND session=? AND task=? "
            "AND rev<=? AND claimed_turn IS NOT NULL", (*scope, task, revision)).fetchone()
        if owner and (d["mode"] != "delegated" or owner[0] != d["thread"]):
            return [dict(current, check="apex_delegation_mismatch")], info
    checks = []
    stages = report["stages"]
    # A deferred run proves nothing about preparation. Keep old reports
    # readable but refuse an idle verdict until the supervisor reviews that
    # independent work. Never derive an assignment or replay from a hold.
    if stages["recipe"]["state"] == "blocked":
        preparation = stages.get("preparation")
        if (preparation is None or
                preparation["evidence"].strip() == stages["recipe"]["evidence"].strip()):
            checks.append(dict(current, check="apex_preparation_missing"))
    for stage in stages.values():
        if stage["state"] not in ("todo", "blocked"):
            continue
        name, rev = stage["task"], stage["revision"]
        ref = dict(task=name, revision=rev)
        if stage["state"] == "todo":
            code = ("apex_assignment_missing" if name not in plan and name not in rows
                    else "apex_work_open")
        else:
            action, outcome = plan.get(name, {}), outcomes.get(name, {})
            if (action.get("state") in ("external", "human")
                    and rows.get(name) == (rev, action["state"]) and action.get("owner") == stage["owner"]
                    and all(action.get(k) == outcome.get(k) for k in ("revision", "state", "owner", "trigger"))):
                continue
            code = "apex_dependency_mismatch"
        check = dict(ref, check=code)
        if check not in checks:
            checks.append(check)
    return checks, info
