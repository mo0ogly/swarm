"""Private operator ledger for explicit, scoped waivers of human gates only.

The coordinator verifies the human instruction, jurisdiction and prerequisites
outside this process. No signature, permission, test result or client launch is
created by recording a decision here. Use separate stable scopes per mandate.
"""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import sys

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from reprise import InvalidDecision, scoped_tasks, state_path


def require(condition):
    """Refuse inconsistent operator input without printing private references."""
    if not condition:
        raise InvalidDecision("scope, decision or prerequisite does not match")


def initialize(db):
    """Create private history and applications within the caller's transaction."""
    db.execute("""CREATE TABLE IF NOT EXISTS human_policies (
        project TEXT, mandate TEXT, author TEXT, version INTEGER, scope TEXT,
        decision TEXT, instruction_ref TEXT, authority_ref TEXT,
        PRIMARY KEY(project,mandate,author,version),
        UNIQUE(project,mandate,author,instruction_ref))""")
    db.execute("""CREATE TABLE IF NOT EXISTS human_waivers (
        project TEXT, mandate TEXT, author TEXT, version INTEGER, scope TEXT,
        session TEXT, task TEXT, rev INTEGER, gate_ref TEXT, next_state TEXT,
        conditions_ref TEXT, PRIMARY KEY(project,session,task,rev),
        UNIQUE(project,mandate,author,version,gate_ref))""")


def latest(db, key):
    """Load the newest decision for this project, mandate and owner, never a fallback."""
    row = db.execute(
        "SELECT version,scope,decision FROM human_policies WHERE project=? AND mandate=? "
        "AND author=? ORDER BY version DESC LIMIT 1", key).fetchone()
    if row is None:
        return 0, None, "absent"
    version, scope, decision = row
    require(type(version) is int and version > 0 and isinstance(scope, str)
            and scope.strip() and decision in ("allow", "revoke"))
    return row


def policy(db, key, current, args):
    """Replace one policy with a new verified instruction, preserving history.

    Suspend only still-current ready or waiting applications of the previous
    version. Later independent decisions and deliveries remain untouched. This
    cannot stop running work or undo effects. Reconcile those independently.
    """
    version, scope, decision = current
    require(args.previous == version and args.previous >= 0)
    if args.action == "revoke":
        require(decision == "allow" and scope == args.scope)
    db.execute("INSERT INTO human_policies VALUES (?,?,?,?,?,?,?,?)",
               (*key, version+1, args.scope, args.action, args.instruction_ref, args.authority_ref))
    suspended = 0
    for session, task, rev, gate, state in db.execute(
            "SELECT session,task,rev,gate_ref,next_state FROM human_waivers "
            "WHERE project=? AND mandate=? AND author=? AND version=?", (*key, version)):
        require(state in ("ready", "external"))
        identity = (key[0],session,task)
        changed = db.execute(
            "UPDATE tasks SET state='human',rev=?,available=0,evidence=? "
            "WHERE project=? AND session=? AND task=? AND rev=? AND state=?",
            (rev+2,gate,*identity,rev+1,state))
        if changed.rowcount:
            db.execute("DELETE FROM late_ready WHERE project=? AND session=? AND task=?",identity)
            suspended += 1
    return {"decision":args.action,"version":version+1,"suspended":suspended}


def apply_gate(db, key, current, args):
    """Apply the latest matching human decision to one existing gate once.

    Match the prior gate reference and revision. An outstanding technical
    prerequisite keeps the task external. A ready decision is advisory and
    requires revalidation before effects, including after any interruption.
    """
    version, scope, decision = current
    require(decision == "allow" and args.scope == scope and args.revision > 0)
    identity = (key[0],args.session,args.task)
    view,_ = scoped_tasks(db,identity[:2],(args.task,args.revision))
    require(view["expected_state"] == "human")
    state = "ready" if args.checks_ref else "external"
    proof = args.checks_ref or args.blocked_ref
    require(proof != args.gate_ref)
    db.execute("INSERT INTO human_waivers VALUES (?,?,?,?,?,?,?,?,?,?,?)",
               (*key, version,scope,args.session,args.task,args.revision,args.gate_ref,state,proof))
    revision = args.revision + 1
    changed = db.execute(
        "UPDATE tasks SET state=?,rev=?,evidence=?,available=? WHERE project=? AND session=? "
        "AND task=? AND rev=? AND state='human' AND evidence=?",
        (state,revision,proof,int(state=="ready"),*identity,args.revision,args.gate_ref))
    require(changed.rowcount == 1)
    db.execute("DELETE FROM late_ready WHERE project=? AND session=? AND task=?",identity)
    if state == "ready":
        db.execute("INSERT INTO late_ready SELECT ?,?,?,? FROM turn_checks "
                   "WHERE project=? AND session=? AND pending=0",(*identity,revision,*identity[:2]))
    return {"version":version,"state":state,"revision":revision}

def main():
    """Record, inspect or apply scoped instructions in an existing local ledger.

    Require references verified by the operator. Reject ambiguous inputs and
    stale policy versions atomically. Lost output requires a fresh read.
    """
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__,allow_abbrev=False)
    actions = parser.add_subparsers(dest="action",required=True)
    for name in ("allow","revoke","show","skip"):
        cmd = actions.add_parser(name,allow_abbrev=False)
        for field in ("expect-project","mandate","author"):
            cmd.add_argument("--"+field,required=True)
        if name != "show":
            cmd.add_argument("--scope",required=True)
        if name in ("allow","revoke"):
            cmd.add_argument("--previous",required=True,type=int)
            cmd.add_argument("--instruction-ref",required=True)
            cmd.add_argument("--authority-ref",required=True)
        if name == "skip":
            for field in ("session","task","gate-ref"):
                cmd.add_argument("--"+field,required=True)
            cmd.add_argument("--revision",type=int,required=True)
            remaining = cmd.add_mutually_exclusive_group(required=True)
            remaining.add_argument("--checks-ref")
            remaining.add_argument("--blocked-ref")
    args = parser.parse_args()
    try:
        require(all(v.strip() and v == v.strip() for v in vars(args).values() if isinstance(v,str)))
        path = state_path()
        project = Path(args.expect_project)
        require(project.is_absolute() and project.resolve(strict=True)==Path.cwd().resolve()
                and path.is_file() and not path.is_symlink())
        key = (str(Path.cwd().resolve()),args.mandate,args.author)
        mode = "ro" if args.action=="show" else "rw"
        with closing(sqlite3.connect(path.as_uri()+"?mode="+mode,uri=True)) as db, db:
            if args.action == "show":
                exists = db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='human_policies'").fetchone()
                version,scope,decision = latest(db,key) if exists else (0,None,"absent")
                result = {"version":version,"scope":scope,"decision":decision}
            else:
                db.execute("BEGIN IMMEDIATE")
                initialize(db)
                current = latest(db,key)
                if args.action == "skip":
                    result = apply_gate(db,key,current,args)
                else:
                    result = policy(db,key,current,args)
    except (OSError, sqlite3.Error, OverflowError) as error:
        parser.exit(1,f"gates: {type(error).__name__}. Check scope, instruction and revision before retry.\n")
    print(json.dumps(result,ensure_ascii=False))


if __name__ == "__main__":
    main()
