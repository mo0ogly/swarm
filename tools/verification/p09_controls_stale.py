#!/usr/bin/env python3
"""P-09: a controls recheck must not end the watch because another role moved the Work.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls`` with
the same candidate binary: two managed lots really controlled, no review yet,
planner inputs still pending. The real ``mission watch`` runs under ``gdb`` in
non-stop mode with the unchanged qualified image:

1. Its controls thread is stopped entering ``managed_execution::acquire_job``:
   it has read the Work and is about to recheck a lot's recorded controls. No
   SQL transaction is open at that point.
2. While it is held, the Work's public revision is read, then every thread
   is resumed with a breakpoint, for the controls thread only, on
   ``review_evidence::recorded_evidence`` (reached only once the source was
   recomputed without refusal). The hold lets the watch's other roles reach
   their own next write first: on resume the planner records a new revision
   while the controls thread is still pinning its candidate.
3. The revision is read again at the outcome. A run in which the Work did not
   move between the two reads proves nothing and fails as inconclusive.

Two earlier designs are retained as failed runs: waiting inside gdb for the
other roles to move the Work (gdb does not service their fork events while
its helper runs, so they froze), and moving it with an external
``planning step`` (refused ``root-storage-busy`` while the watch was held).

``--expect conflict`` (image before the fix): the watch must exit by itself
with ``task-validation-revision-conflict``. ``--expect recheck`` (fixed
image): the controls thread must reach the evidence check, the watch is then
killed, and that refusal must appear nowhere.

No wait loop and no timeout. No SQL write, SDK, engine
test hook, paid model or global watchdog. Covers the recheck of already
recorded managed controls only: a first controls run claimed on a stale
revision, ordinary Works and other roles' refusals are not covered.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import traceback

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / 'tests'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_agent_model_route as fixture
from rust_planning_worker_public_flow import pending
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import provider_program
import runtime510_masked_baseline as base
from s01a_candidate_bench import watch_program

HELD = 'swarm_engine::root_store::task_validation::managed_execution::acquire_job'
REACHED = 'swarm_engine::root_store::task_validation::review_evidence::recorded_evidence'
CONFLICT = 'task-validation-revision-conflict'

DRIVER = r'''
import gdb, subprocess
for command in ('set confirm off', 'set pagination off', 'set non-stop on', 'set follow-fork-mode parent', 'set detach-on-fork on'):
    gdb.execute(command)
gdb.execute('tbreak %(held)s')
gdb.execute('run')
# In non-stop mode the selected thread stays the running main thread; the
# thread that hit the breakpoint is the only stopped one (first run retained).
stopped = [t for t in gdb.selected_inferior().threads() if t.is_valid() and t.is_stopped()]
if len(stopped) != 1:
    print('P09-MARK not-held stopped=%%d' %% len(stopped)); gdb.execute('kill') if gdb.selected_inferior().pid else None
else:
    held = stopped[0]; held.switch()
    print('P09-MARK held thread=%%d' %% held.num)
    done = subprocess.run(['sh', %(wait)r, 'revision-held'])
    print('P09-MARK read exit=%%d' %% done.returncode)
    gdb.execute('break %(reached)s thread %%d' %% held.num)
    gdb.execute('continue -a')
    if gdb.selected_inferior().pid:
        done = subprocess.run(['sh', %(wait)r, 'revision-reached'])
        print('P09-MARK reached-evidence read=%%d' %% done.returncode); gdb.execute('kill')
    else:
        print('P09-MARK exited')
'''


def main():
    """Run the held-controls journey and retain every observation.

    Inputs: the qualified binary, its restored sources and inventory (planner
    framing), the prepared two-lot evidence directory, a fresh output
    directory and the expected outcome. A different outcome stops with
    ``failure.json``. The fixture Work is left as the stopped watch left it.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--expect', choices=['conflict', 'recheck'], required=True)
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    try:
        def call(label, args):
            """Retain one successful public call."""
            code, reply = invoke(binary, root, out, label, args, None, environment=environment)
            assert code == 0, (label, code, reply)
            return reply

        start = call('start', ['work', 'show', work])['work']
        assert all(next(t for t in start['tasks'] if t['id'] == n)['status'] == 'submitted' for n in lots.values())
        waiting = sum(len(pending(start, s['id'])) for s in start['planning']['scopes'])
        # Precondition of the rendezvous: another role has something to record.
        assert waiting > 0 and not start['planning'].get('paused'), ('no pending planner input', waiting)
        workflow = call('reviewer-workflow', ['agent-workflow', 'reviewer'])
        prefixes = base.planner_prefixes(a.sources, a.source_inventory, call)
        program = watch_program(prefixes, workflow['prompt'], provider_program(dict(case='pass', source='', marker_event='p09-watch-review')))
        fixture.publish(root / 'codex', program); (root / 'codex').chmod(0o700)

        show = [str(binary), 'work', 'show', work, '--root', str(root), '--json']
        wait = out / 'wait-moved.sh'
        reader = "python3 -c 'import json,sys; print(json.load(sys.stdin)[\"work\"][\"revision\"])'"
        fixture.publish(wait, ("set -eu\n" + " ".join("'" + part + "'" for part in show) + " | " + reader
            + " > '" + str(out) + "/'\"$1\"\n").encode())
        driver = out / 'driver.py'
        fixture.publish(driver, (DRIVER % dict(held=HELD, reached=REACHED, wait=str(wait))).encode())
        argv = ['gdb', '-q', '-batch', '-x', str(driver), '--args', str(binary), 'mission', 'watch', work, '--root', str(root), '--json']
        fixture.publish(out / 'command.json', dict(argv=argv, global_watchdog=None))
        done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
        fixture.publish(out / 'watch.stdout', done.stdout); fixture.publish(out / 'watch.stderr', done.stderr)
        text = done.stdout.decode(errors='replace'); stderr = done.stderr.decode(errors='replace')
        marks = re.findall(r'^P09-MARK (.*)$', text, re.M)
        held = int((out / 'revision-held').read_text())
        final = call('final', ['work', 'show', work])['work']['revision']
        reached = int((out / 'revision-reached').read_text()) if (out / 'revision-reached').exists() else None
        observed = dict(expect=a.expect, marks=marks, revision_held=held, revision_at_evidence=reached, revision_final=final,
            conflict_seen=CONFLICT in stderr or CONFLICT in text, exit=re.findall(r'exited with code (\d+)', text))
        fixture.publish(out / 'observed.json', observed)
        assert marks[0].startswith('held thread=') and marks[1] == 'read exit=0', observed
        if a.expect == 'conflict':
            assert marks[2:] == ['exited'] and observed['conflict_seen'] and observed['exit'] == ['02'], observed
            assert final > held, ('inconclusive: the Work did not move', observed)
        else:
            assert marks[2:] == ['reached-evidence read=0'] and not observed['conflict_seen'], observed
            assert reached is not None and reached > held, ('inconclusive: the Work did not move before the evidence check', observed)
        fixture.publish(out / 'result.json', dict(status='PASS_P09_CONTROLS_' + a.expect.upper(), root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], pending_planner_inputs=waiting, paid_provider=False, sdk_used=False,
            global_watchdog=None, **observed))
        print('PASS controls held over a moved Work: ' + a.expect)
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
