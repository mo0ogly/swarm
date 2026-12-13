"""Issue one review reminder per ready task revision at Stop. No project actions or network."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import sys

STATES = ('ready', 'human', 'external', 'withdrawn', 'delivered')
REMINDER = ("Relire le dernier mandat et la fiche Obsidian du projet. Une tâche avait été "
            "déclarée prête. Vérifier sa révision, les droits et les préconditions avant "
            "de reprendre. Une suspension ou un retrait plus récent prévaut.")

def state_path():
    """Return a private per-user ledger location; never derive paths from event text or repository files."""
    return Path.home()/'.local/state/swarm-continuity/decisions.sqlite3'

def connect(path):
    """Open the local transactional register, creating it privately on first use."""
    path.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    conn=sqlite3.connect(path)
    conn.execute('CREATE TABLE IF NOT EXISTS tasks (project TEXT, session TEXT, task TEXT, rev INTEGER, state TEXT, evidence TEXT, available INTEGER, PRIMARY KEY(project,session,task))')
    return conn

def record(db, project, session, task, rev, state, evidence):
    """Record a coordinator decision. Replays are inert. Reject conflicting or out-of-order revisions."""
    if not all(isinstance(v,str) and v.strip() for v in (project,session,task,evidence)) or type(rev) is not int or rev<1 or state not in STATES:
        raise ValueError('Invalid task, session, revision, state or evidence reference')
    with db:
        db.execute('BEGIN IMMEDIATE')
        key=(project,session,task)
        old=db.execute('SELECT rev,state,evidence FROM tasks WHERE project=? AND session=? AND task=?',key).fetchone()
        if old==(rev,state,evidence):return
        if old and old[0]>=rev:raise ValueError('Stale or conflicting revision')
        db.execute('INSERT OR REPLACE INTO tasks VALUES (?,?,?,?,?,?,?)',(*key,rev,state,evidence,int(state=='ready')))

def hook(path, payload):
    """Return a fixed recheck prompt once per ready revision. A user turn invalidates old readiness."""
    event=payload.get('hook_event_name')
    session=payload.get('session_id');cwd=payload.get('cwd')
    if not path.exists() or not isinstance(session,str) or not session or not isinstance(cwd,str) or not Path(cwd).is_absolute():return {}
    if event not in ('Stop','UserPromptSubmit'):return {}
    project=str(Path(cwd).resolve())
    db=connect(path)
    try:
        with db:
            db.execute('BEGIN IMMEDIATE')
            if event=='UserPromptSubmit':
                db.execute('UPDATE tasks SET available=0 WHERE project=? AND session=? AND available=1',(project,session))
                return {}
            if payload.get('stop_hook_active') is not False:return {}
            row=db.execute("SELECT task FROM tasks WHERE project=? AND session=? AND available=1 AND state='ready' ORDER BY task LIMIT 1",(project,session)).fetchone()
            if row is None:return {}
            db.execute('UPDATE tasks SET available=0 WHERE project=? AND session=? AND task=?',(project,session,row[0]))
            return {'decision':'block','reason':REMINDER}
    finally:db.close()

def main():
    """Accept hook JSON on stdin or persist an explicit coordinator record for the current directory."""
    os.umask(0o077)
    parser=argparse.ArgumentParser(description=__doc__)
    sub=parser.add_subparsers(dest='mode',required=True)
    sub.add_parser('hook')
    p=sub.add_parser('record')
    for key in ('session','task','evidence'):p.add_argument('--'+key,required=True)
    p.add_argument('--revision',required=True,type=int);p.add_argument('--state',required=True,choices=STATES)
    a=parser.parse_args()
    if a.mode=='record':
        db=connect(state_path())
        try:record(db,str(Path.cwd().resolve()),a.session,a.task,a.revision,a.state,a.evidence)
        finally:db.close()
    else:print(json.dumps(hook(state_path(),json.load(sys.stdin)),ensure_ascii=False))
if __name__=='__main__':main()
