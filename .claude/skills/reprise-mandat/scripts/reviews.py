"""Private, explicitly mandated follow-up reviews, independent of both work lists.

This module never contacts a client. Only the coordinator can verify the public
owner turn and authority, send a reserved review and validate the handback.
"""
import re


def require(value):
    """Reject an unbound decision without echoing private inputs."""
    if not value:
        raise ValueError("review binding or current decision mismatch")


def known(db, name):
    """Check optional tables without migrating old ledgers on a read."""
    return db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (name,)).fetchone()


def delivered(db, scope, task, rev, receipt=None):
    """Check a current handoff at the stated delivery revision, not a status alone."""
    if not known(db, "verified_returns"):
        return False
    row = db.execute(
        "SELECT h.receipt,h.prior_evidence,h.prior_state FROM verified_returns h "
        "JOIN tasks t USING(project,session,task) WHERE t.project=? AND t.session=? "
        "AND t.task=? AND t.rev=? AND h.rev=t.rev-1 AND t.state='delivered' "
        "AND h.receipt=t.evidence", (*scope, task, rev)).fetchone()
    return bool(row and row[2] in ("ready", "external") and
                all(isinstance(s, str) and s.strip() for s in row[:2]) and
                row[0].strip() != row[1].strip() and (receipt is None or receipt == row[0]))


def occupied_owners(db, scope):
    """Return owners whose prior reservation still needs reconciliation.

    Read the current transaction only. A missing row or an unverified label
    cannot release an owner. A current withdrawal ends this mandate, without
    proving remote inactivity. The coordinator must still check the real turn.
    Propagate database errors so they never become an empty set of owners.
    """
    occupied = set()
    for owner, task, rev, version, state in db.execute(
            "SELECT o.owner,o.task,o.rev,t.rev,t.state FROM review_obligations o "
            "LEFT JOIN tasks t USING(project,session,task) "
            "WHERE o.project=? AND o.session=? AND o.claimed_turn IS NOT NULL", scope):
        if version is not None and version >= rev and state == "withdrawn":
            continue
        if state == "delivered" and version > rev and delivered(db, scope, task, version):
            continue
        occupied.add(owner)
    return occupied


def review_checks(db, scope, plan, rows):
    """Discover omissions and unconfirmed sends without returning the private route.

    A human or external hold must still match the plan. A reserved review can
    never silently become eligible for a second send, even after lost output.
    """
    if not known(db, "review_obligations"):
        return []
    checks = []
    occupied = occupied_owners(db, scope)
    for task, rev, parent, delivery, receipt, claimed, owner in db.execute(
            "SELECT task,rev,parent,delivery,receipt,claimed_turn,owner FROM review_obligations "
            "WHERE project=? AND session=? ORDER BY task", scope):
        current = rows.get(task)
        if current:
            version, state = current
            if version >= rev and state in ("withdrawn", "external", "human"):
                continue
            if state == "delivered" and version > rev and delivered(db, scope, task, version):
                continue
            if claimed is not None and state == "ready":
                code = "check_owner_turn_no_resend"
            elif state == "ready" and version >= rev:
                continue  # The ordinary plan check already reports this work.
            else:
                code = "reconcile_review_receipt"
        elif claimed is not None:
            code = "check_owner_turn_no_resend"
        elif task in plan:
            continue  # Existing plan assignment must be reconciled first.
        elif not delivered(db, scope, parent, delivery, receipt):
            code = "reconcile_predecessor"
        elif owner in occupied:
            code = "reconcile_owner_before_reserving"
        else:
            code = "missing_review_in_both"
        checks.append(dict(task=task, revision=rev, check=code))
    return checks


def review(db, scope, args, compare):
    """Register a review intent or reserve the unique absent review transactionally.

    Require a prechecked predecessor, immutable owner, mandate and request hash.
    Only a successful first reservation returns a route. If output is lost,
    reconcile the last observed owner turn, never infer that sending failed.
    The caller owns the connection. No hook or Markdown can authorize sending.
    """
    values = (args.task, args.owner, args.after_task, args.after_receipt, args.mandate)
    require(all(v and v.strip() == v and v.isprintable() for v in values))
    require(args.owner != scope[1] and args.task != args.after_task)
    require(args.mandate != args.after_receipt and 1 <= args.revision < 2**63-1
            and 2 <= args.after_revision < 2**63 and re.fullmatch('[a-f0-9]{64}', args.request_sha256))
    key = (*scope, args.task)
    pins = (args.revision, args.owner, args.after_task, args.after_revision,
            args.after_receipt, args.mandate, args.request_sha256)
    with db:
        db.execute("BEGIN IMMEDIATE")
        db.execute("CREATE TABLE IF NOT EXISTS review_obligations (project TEXT NOT NULL, "
                   "session TEXT NOT NULL, task TEXT NOT NULL, rev INTEGER NOT NULL, "
                   "owner TEXT NOT NULL, parent TEXT NOT NULL, delivery INTEGER NOT NULL, "
                   "receipt TEXT NOT NULL, mandate TEXT NOT NULL, request_hash TEXT NOT NULL, "
                   "claimed_turn TEXT, PRIMARY KEY(project,session,task), "
                   "UNIQUE(project,session,parent,delivery,owner,request_hash))")
        old = db.execute("SELECT rev,owner,parent,delivery,receipt,mandate,request_hash,claimed_turn "
                         "FROM review_obligations WHERE project=? AND session=? AND task=?", key).fetchone()
        require(old is None or old[:-1] == pins)
        if args.mode == "expect-review":
            if old is None:
                require(delivered(db, scope, args.after_task, args.after_revision, args.after_receipt))
                require(not db.execute("SELECT 1 FROM tasks WHERE project=? AND session=? AND task=?", key).fetchone())
                db.execute("INSERT INTO review_obligations VALUES(?,?,?,?,?,?,?,?,?,?,NULL)", (*key, *pins))
            return {"expected": True, "created": old is None}
        require(old is not None and args.idle_turn and args.idle_turn.strip() == args.idle_turn
                and args.idle_turn.isprintable())
        if old[-1] is not None:
            return {"reserved": False, "action": "reconcile_only", "prior_turn": old[-1]}
        view = compare(db, scope)
        require(dict(task=args.task, revision=args.revision, check="missing_review_in_both")
                in view["checks"])
        # Recheck under the write lock even if a caller supplied a stale comparison.
        require(args.owner not in occupied_owners(db, scope))
        changed = db.execute("UPDATE review_obligations SET claimed_turn=? WHERE project=? "
                             "AND session=? AND task=? AND claimed_turn IS NULL", (args.idle_turn, *key))
        require(changed.rowcount == 1)
        db.execute("INSERT INTO tasks VALUES(?,?,?,?,?,?,0)", (*key, args.revision, "ready", args.mandate))
        return {"reserved": True, "task": args.task, "revision": args.revision,
                "owner": args.owner, "prior_turn": args.idle_turn, "request_sha256": args.request_sha256}
