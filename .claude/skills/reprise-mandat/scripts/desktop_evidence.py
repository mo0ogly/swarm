"""Structural checks for independently reviewed graphical evidence. Never start a client."""
import re
from reviews import known

KIND = "authenticated_desktop"


def check(ok):
    """Refuse inconsistent evidence without leaking account, file or thread data."""
    if not ok:
        raise ValueError("incomplete or inconsistent Desktop evidence")


def reference(value):
    """Require a nonempty printable reference, not a coerced ID or padded value."""
    return isinstance(value, str) and value and value.isprintable() and value == value.strip()


def positive(value):
    """Timestamps, revisions and process IDs are positive integers, never booleans."""
    return type(value) is int and value > 0


def validate(row):
    """Reconcile two observed generations and a unique public receipt on a delivered row.

    The caller validates plain row fields. This pure check raises ValueError on
    uncorrelated data. Only an independent review of originals can establish truth.
    """
    # Legacy traces remain readable. Only handoff opens a new witness, never a hook.
    t = row['trace']
    if type(t) is dict and "checkpoint" in t:
        t = {name: value for name, value in t.items() if name != "checkpoint"}
    check(type(t) is dict and set(t) == {
        'task', 'revision', 'thread', 'before', 'after', 'first', 'second', 'input_sha256',
        'archive_sha256', 'review', 'messages', 'visible', 'source', 'previous_group_empty',
        'complete_trace', 'human', 'stop'})
    check(t['task'] == row['task'] and positive(t['revision']) and t['revision'] + 1 == row['revision'])
    ids = [t[k] for k in ('thread', 'before', 'after', 'review')] + [row['receipt']]
    check(all(map(reference, ids)) and len(set(ids)) == len(ids))
    check(all(isinstance(t[k], str) and re.fullmatch('[a-f0-9]{64}', t[k])
              for k in ('archive_sha256', 'input_sha256')))
    check(t['messages'] == [row['receipt']] and t['visible'] is True)
    check(t['complete_trace'] is True and t['previous_group_empty'] is True
          and t['source'] == 'automatic' and t['human'] is False and t['stop'] is False)
    for gen, turn in ((t['first'], t['before']), (t['second'], t['after'])):
        check(type(gen) is dict and set(gen) == {
            'client', 'server', 'worker', 'ancestry', 'start', 'authenticated',
            'thread', 'profile', 'input_sha256', 'turn'})
        check(gen['authenticated'] is True and gen['turn'] == turn and gen['thread'] == t['thread']
              and gen['input_sha256'] == t['input_sha256'] and reference(gen['profile']))
        check(all(positive(gen[k]) for k in ('client', 'server', 'worker', 'start')))
        chain = gen['ancestry']
        check(type(chain) is list and all(map(positive, chain)) and len(chain) == len(set(chain))
              and len(chain) >= 3 and chain[0] == gen['worker'] and chain[-1] == gen['client']
              and gen['server'] in chain[1:-1])
    check(t['second']['start'] > t['first']['start'] and t['first']['profile'] == t['second']['profile'])


def protected(db, scope):
    """Return only scoped contract IDs, including those whose current file is unreadable."""
    if not known(db, "desktop_contracts"):
        return set()
    return {r[0] for r in db.execute(
        'SELECT task FROM desktop_contracts WHERE project=? AND session=?', scope)}


def bind(db, scope, rows):
    """Remember opt-in under the criteria transaction. Reject silently removing protection.

    A withdrawn decision need not stay in the document. Its ID remains protected if reused.
    """
    current = {task for task, row in rows.items() if row.get('proof') == KIND}
    previous = protected(db, scope)
    for task in previous - current:
        check(task not in rows and db.execute(
            'SELECT state FROM tasks WHERE project=? AND session=? AND task=?',
            (*scope, task)).fetchone() == ('withdrawn',))
    if current - previous:
        db.execute('CREATE TABLE IF NOT EXISTS desktop_contracts (project TEXT NOT NULL, '
                   'session TEXT NOT NULL, task TEXT NOT NULL, PRIMARY KEY(project,session,task))')
        db.executemany('INSERT INTO desktop_contracts VALUES (?,?,?)',
                       [(*scope, task) for task in current - previous])
