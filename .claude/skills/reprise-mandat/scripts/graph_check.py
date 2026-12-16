"""Audit declared units in a pinned criteria file. Never dispatch or run plan text."""
from graphlib import TopologicalSorter, CycleError


# Only fixed guidance and aggregate counts can leave the private plan through a hook.
HINTS = {
    "graph_reconcile_no_replay": "Effet incertain. Lire le récepteur et le journal sans renvoi.",
    "graph_return_incomplete": "Compléter le motif et la preuve du refus avant retour.",
    "graph_review_budget": "Retrouver le budget du mandat avant toute correction.",
    "graph_replan": "Budget atteint. Renvoyer le problème au découpage sans nouvel essai.",
    "graph_correct_scope": "Limiter la correction à la branche refusée et contrôler les consommateurs.",
    "graph_human_only": "Décision humaine requise pour un effet difficile à annuler.",
    "graph_missing_verdict": "Retrouver le verdict du contrôle de la remise.",
    "graph_check_receipt": "Rapprocher le reçu original de même révision.",
    "graph_check_action": "Distinguer la première action utile de l’accusé.",
    "graph_review_history": "Vérifier la trajectoire et les retours arrière des composants partagés.",
    "graph_wait_input": "Isoler les consommateurs dont une entrée manque.",
    "graph_missing_lesson": "Retrouver la contrainte vérifiée du producteur avant découpage.",
}


def order(rows):
    """Return producer-first order or refuse malformed, stale or cyclic edges.

    Legacy rows stay outside the graph. Every named input pins a structured
    producer, revision and output. A correction limit is explicit or absent.
    """
    units = {t: r["unit"] for t, r in rows.items() if "unit" in r}
    graph = {}
    for task, unit in units.items():
        required = {"role", "input", "output", "scope", "check", "impact", "requires", "verdict"}
        optional = {"attempts", "limit", "reason", "evidence", "trajectory", "rollback",
                    "decision", "first_action", "lesson", "reuse"}
        if (type(unit) is not dict or not required <= unit.keys() <= required | optional
                or type(unit["requires"]) is not list
                or not all(type(unit[k]) is str and unit[k].isprintable()
                           and unit[k].strip() and unit[k] == unit[k].strip()
                           for k in unit.keys() - {"requires", "attempts", "limit"})
                or unit["role"] not in ("splitter", "worker", "code", "gate")
                or unit["impact"] not in ("contained", "shared", "irreversible")
                or unit["verdict"] not in ("pending", "pass", "fail", "uncertain")):
            raise ValueError("invalid graph unit")
        if "attempts" in unit or "limit" in unit:
            if (type(unit.get("attempts")) is not int or type(unit.get("limit")) is not int
                    or unit["attempts"] < 0 or unit["limit"] <= 0):
                raise ValueError("invalid correction budget")
        upstream = graph[task] = set()
        for edge in unit["requires"]:
            if (type(edge) is not dict or set(edge) != {"task", "revision", "output"}
                    or type(edge["task"]) is not str or edge["task"] not in units
                    or edge["task"] in upstream or type(edge["revision"]) is not int
                    or edge["revision"] != rows[edge["task"]]["revision"]
                    or edge["output"] != units[edge["task"]]["output"]):
                raise ValueError("invalid graph input")
            upstream.add(edge["task"])
        if "reuse" in unit and (unit["role"] != "splitter" or unit["reuse"] not in upstream):
            raise ValueError("learning must come from a named input")
    try:
        return tuple(TopologicalSorter(graph).static_order())
    except CycleError as exc:
        raise ValueError("cyclic graph") from exc


def reason(row, confirmed):
    """Compute one local review route from observations, never a permission.

    Require evidence of the first useful act separately from a receipt.
    Human decisions, trajectory and reversions are references for review.
    """
    u = row["unit"]
    verdict = u["verdict"]
    if verdict == "uncertain":
        return "graph_reconcile_no_replay"
    if (u["impact"] == "irreversible" and "decision" not in u
            and (verdict != "pending" or row["state"] != "human")):
        return "graph_human_only"
    if verdict == "fail":
        if not {"reason", "evidence"} <= u.keys():
            return "graph_return_incomplete"
        if "limit" not in u:
            return "graph_review_budget"
        if u["attempts"] >= u["limit"]:
            return "graph_replan"
        return "graph_correct_scope"
    if verdict == "pending":
        return "graph_missing_verdict" if row["state"] == "delivered" else None
    if row["state"] != "delivered" or not confirmed:
        return "graph_check_receipt"
    if (not {"evidence", "first_action"} <= u.keys()
            or u["first_action"] == row["receipt"]):
        return "graph_check_action"
    if u["impact"] != "contained" and not {"trajectory", "rollback"} <= u.keys():
        return "graph_review_history"
    return None


def audit(rows, confirmed):
    """Return aggregate counts and private task codes without leaking evidence.

    Only accepted producers unlock consumers. Keep independent branches and
    historical receipts intact. Missing learning blocks the requesting split.
    """
    accepted, checks = set(), []
    sequence = order(rows)
    for task in sequence:
        row = rows[task]
        unit = row["unit"]
        code = reason(row, task in confirmed)
        if code not in ("graph_reconcile_no_replay", "graph_human_only"):
            if any(edge["task"] not in accepted for edge in unit["requires"]):
                code = "graph_wait_input"
            elif "reuse" in unit and "lesson" not in rows[unit["reuse"]]["unit"]:
                code = "graph_missing_lesson"
        if code:
            checks.append(dict(task=task, revision=row["revision"], check=code))
        elif unit["verdict"] == "pass":
            accepted.add(task)
    return checks, dict(declared=len(sequence), accepted=len(accepted), review=len(checks))
