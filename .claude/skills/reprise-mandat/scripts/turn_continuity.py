"""Correlate work and Stop observations in a bound scope. Never dispatch or replay."""
import hashlib
import json
import re

from reviews import known

FIELDS = ("Résultat", "Effet", "Préparation", "Vérification", "Exécution",
          "Blocage", "Décision", "Suite", "Responsable", "Déclencheur")
GUIDE = (" Pour un bilan de travail, une ligne concrète par rubrique, en langage courant. "
         + ", ".join(FIELDS) + ". Décision humaine oui ou non et pourquoi. "
         "Vérifier ensuite le texte visible et le reçu de même révision.")
RECONCILE = (" Travail prêt associé à un tour sans Stop observé. Lire pending --next, "
             "vérifier le tour public, le responsable, la révision, les effets et le reçu. "
             "Ne pas interrompre un tour actif ni rejouer un effet incertain. "
             "Poursuivre les autres suites autorisées.")


def bound(db, scope):
    """Only enable reporting on a registered plan, never infer authority from it."""
    return known(db, "project_plans") and db.execute(
        "SELECT 1 FROM project_plans WHERE project=? AND session=?", scope).fetchone()


def capture(db, scope):
    """In the writer transaction link ready revisions to the pending identified turn."""
    if not bound(db, scope):
        return
    db.execute("CREATE TABLE IF NOT EXISTS work_turns (project TEXT,session TEXT,"
               "turn_id TEXT,task TEXT,rev INTEGER,PRIMARY KEY(project,session,turn_id,task,rev))")
    db.execute("INSERT OR IGNORE INTO work_turns SELECT project,session,turn_id,task,rev "
               "FROM identified_turns JOIN tasks USING(project,session) "
               "WHERE project=? AND session=? AND pending=1 AND state='ready'", scope)


def unresolved(db, scope):
    """Return possible gaps, including live turns, only for still-ready exact revisions."""
    if not known(db, "work_turns"):
        return []
    closed = (" AND NOT EXISTS (SELECT 1 FROM report_stops s WHERE s.project=w.project "
              "AND s.session=w.session AND s.turn_id=w.turn_id)") if known(db, "report_stops") else ""
    rows = db.execute("SELECT task,rev,turn_id FROM work_turns w "
                      "JOIN tasks USING(project,session,task,rev) "
                      "WHERE project=? AND session=? AND state='ready'" + closed +
                      " ORDER BY task,w.rowid", scope)
    return [dict(task=t, revision=r, turn=i) for t, r, i in rows]


def submit(db, scope, turn):
    """Give one scoped prompt before work. Never count the new turn as a prior gap."""
    if not bound(db, scope):
        return ""
    previous = unresolved(db, scope)
    if turn:
        capture(db, scope)
    return (RECONCILE if previous else "") + GUIDE


def gaps(text):
    """Reject missing, duplicate and placeholder fields. Semantics require human review."""
    values = {field: [] for field in FIELDS}
    for line in text.splitlines():
        match = re.fullmatch(r"([^\W\d_]+)\s*(?:[—–:-])\s*(.*)",
                             line.strip().lstrip("-• ").replace("**", ""))
        if match and match[1] in values:
            values[match[1]].append(match[2].strip())
    missing = []
    for field, lines in values.items():
        value = lines[0] if len(lines) == 1 else ""
        if (not re.search(r"[^\W_]", value) or value.casefold() in
                {"à remplir", "à compléter", "todo", "n/a", "tbd"}
                or (field == "Décision" and not re.match(r"(?i)(oui|non)\b.*\w", value))):
            missing.append(field)
    return missing


def digest(text):
    """Fingerprint exact UTF-8 bytes without retaining the report."""
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def stop(db, scope, turn, text):
    """Save only the accepted Stop draft fingerprint and gaps. No extra Stop loop."""
    if not bound(db, scope):
        return ""
    valid = isinstance(text, str) and text.strip() and not re.search(r"[\ud800-\udfff]", text)
    silent = valid and text.lstrip().startswith("<heartbeat>")
    missing = gaps(text) if valid and not silent else []
    status = ("unavailable" if not valid else "silent" if silent else
              "incomplete" if missing else "complete")
    if turn:
        db.execute("CREATE TABLE IF NOT EXISTS report_stops (project TEXT,session TEXT,"
                   "turn_id TEXT,status TEXT,sha TEXT,gaps TEXT,PRIMARY KEY(project,session,turn_id))")
        db.execute("INSERT INTO report_stops VALUES (?,?,?,?,?,?)",
                   (*scope, turn, status, digest(text) if valid and not silent else None,
                    json.dumps(missing)))
    if not valid:
        return " Texte du bilan indisponible au contrôle." + GUIDE
    if missing:
        return (" Bilan incomplet. Pour un bilan de travail, préciser les rubriques suivantes "
                "sans répéter les actions. " + ", ".join(missing) + ".")
    return ""


def inspect(db, scope, turn):
    """Read a scoped snapshot, without migrations, including only a pinned draft."""
    draft = {"status": "unobserved"}
    if turn and known(db, "report_stops"):
        row = db.execute("SELECT status,sha,gaps FROM report_stops WHERE project=? "
                         "AND session=? AND turn_id=?", (*scope, turn)).fetchone()
        if row:
            draft = dict(status=row[0], sha256=row[1], missing=json.loads(row[2]))
    return dict(unresolved=unresolved(db, scope), draft=draft)


def audit(stream, session, turn, message, draft):
    """Compare a caller-supplied public item. This cannot authenticate its origin."""
    bad = {"error": "invalid_item"}
    try:
        row = json.load(stream)
        if not isinstance(row, dict) or row.get("thread_id") != session or row.get("turn_id") != turn:
            return bad
        item = row.get("item")
        if not isinstance(item, dict) or item.get("id") != message or item.get("type") != "agentMessage":
            return bad
        text = item.get("text")
        if not isinstance(text, str) or not text.strip():
            return bad
        sha = digest(text)
    except (ValueError, RecursionError):
        return bad
    prior = draft.get("sha256")
    return dict(sha256=sha, missing=gaps(text), comparison="unobserved" if not prior else
                "same_text" if prior == sha else "different_text")
