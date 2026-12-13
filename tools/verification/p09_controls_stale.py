#!/usr/bin/env python3
"""P-09: a controls recheck must not end the watch because another role moved the Work.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls`` with
the same candidate binary: two managed lots really controlled, no review yet,
planner inputs still pending. The real ``mission watch`` runs under ``gdb`` in
non-stop mode with the unchanged qualified image:

1. Its controls thread is stopped entering ``managed_execution::acquire_job``:
   it has read the Work and is about to recheck lot A's recorded controls. No
   SQL transaction is open at that point. The Work's public revision is read.
2. Every thread is resumed, with a breakpoint for the controls thread only on
   ``managed_execution::prepare_for_review``, where the source is recomputed
   and the revision is checked. The first hold lets the watch's other roles
   reach their own next write: the planner records a new revision while the
   controls thread is pinning its candidate. At this second stop the revision
   is read again; a Work that did not move proves nothing and fails the run
   as inconclusive.
3. Every thread is resumed again with a one-shot breakpoint, same thread, on
   the next ``acquire_job``: the controls thread reaches it only if lot A's
   recheck was not refused and it went on to lot B.

``--expect conflict`` (image before the fix): the controls thread never
reaches lot B and the watch exits with ``task-validation-revision-conflict``.
``--expect recheck`` (fixed image): the controls thread reaches lot B; the
watch is then killed.

Those two modes judge the controls thread only. The reviewer role has the same
stale request on a moved Work; on image 913596a9 it still ended the watch
with that code (thread trace and run ``s01-e1-bench-v5/recipe-01``, retained).

``--expect reviewer-deferred`` (image with the reviewer adapter): after the
same first hold, every thread is resumed with a one-shot breakpoint, any
thread, on the reviewer's publication entry. The watch must not exit: it must
emit ``mission-role-observation-stale`` for phase ``reviewer`` with no claim
and no provider attempt, then really review a lot on a later pass and reach
that publication entry, where it is killed. A run without that event proves
nothing and fails as inconclusive.

Earlier designs are retained as failed runs: waiting inside gdb for the other
roles to move the Work (gdb does not service their fork events while its
helper runs), moving it with an external ``planning step`` (refused
``root-storage-busy``), and judging by ``review_evidence::recorded_evidence``
(not called as a separate function on the fixed image) or by the watch's exit
alone (the reviewer role ends it too).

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
from runtime510_managed_nominal import view_environment
from rust_native_managed_reviewer import provider_program
import runtime510_masked_baseline as base
from s01a_candidate_bench import watch_program

HELD = 'swarm_engine::root_store::task_validation::managed_execution::acquire_job'
CHECK = 'swarm_engine::root_store::task_validation::managed_execution::prepare_for_review'
CONFLICT = 'task-validation-revision-conflict'
PUBLICATION = 'swarm_engine::root_store::review_preview::reviewer_candidate::publication::record_mode'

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
    if %(reviewer)r:
        gdb.execute('tbreak %(publication)s')
        gdb.execute('continue -a')
        if gdb.selected_inferior().pid:
            print('P09-MARK reached-publication'); gdb.execute('kill')
        else:
            print('P09-MARK exited')
    else:
        gdb.execute('tbreak %(check)s thread %%d' %% held.num)
        gdb.execute('continue -a')
        if not gdb.selected_inferior().pid:
            print('P09-MARK exited-before-check')
        else:
            done = subprocess.run(['sh', %(wait)r, 'revision-at-check'])
            print('P09-MARK at-check read=%%d' %% done.returncode)
            gdb.execute('tbreak %(held)s thread %%d' %% held.num)
            gdb.execute('continue -a')
            if gdb.selected_inferior().pid:
                print('P09-MARK reached-next-lot'); gdb.execute('kill')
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
    p.add_argument('--expect', choices=['conflict', 'recheck', 'reviewer-deferred'], required=True)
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
            code, reply = invoke(binary, root, out, label, args, None, environment=view_environment(args, environment))
            assert code == 0, (label, code, reply)
            return reply

        def task_reviews(state):
            """Count tasks of a public Work reply that carry a review record."""
            return sum(1 for t in state['tasks'] if t.get('independent_review'))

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
        fixture.publish(driver, (DRIVER % dict(held=HELD, check=CHECK, wait=str(wait), publication=PUBLICATION, reviewer=a.expect == 'reviewer-deferred')).encode())
        argv = ['gdb', '-q', '-batch', '-x', str(driver), '--args', str(binary), 'mission', 'watch', work, '--root', str(root), '--json']
        fixture.publish(out / 'command.json', dict(argv=argv, global_watchdog=None))
        done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
        fixture.publish(out / 'watch.stdout', done.stdout); fixture.publish(out / 'watch.stderr', done.stderr)
        text = done.stdout.decode(errors='replace'); stderr = done.stderr.decode(errors='replace')
        marks = re.findall(r'^P09-MARK (.*)$', text, re.M)
        held = int((out / 'revision-held').read_text())
        final = call('final', ['work', 'show', work])['work']['revision']
        checked = int((out / 'revision-at-check').read_text()) if (out / 'revision-at-check').exists() else None
        observed = dict(expect=a.expect, marks=marks, revision_held=held, revision_at_check=checked, revision_final=final,
            conflict_seen=CONFLICT in stderr or CONFLICT in text, exit=re.findall(r'exited with code (\d+)', text))
        fixture.publish(out / 'observed.json', observed)
        if a.expect == 'reviewer-deferred':
            records = [json.loads(line) for line in text.splitlines() if line.startswith('{')]
            stale = [r for r in records if r.get('event') == 'mission-role-observation-stale' and r.get('phase') == 'reviewer']
            observed['reviewer_stale_events'] = stale; observed['events'] = [r.get('event') for r in records]
            fixture.publish(out / 'observed.json', observed)
            assert marks[0].startswith('held thread=') and marks[1] == 'read exit=0', observed
            assert stale, ('inconclusive: the reviewer met no moved Work', observed)
            assert all(r['claim_recorded'] is False and r['provider_attempted'] is False and r['provider_retry_authorized'] is False
                and r['fresh_observation_required'] is True and CONFLICT in r['causes'] for r in stale), observed
            assert marks[2:] == ['reached-publication'] and not observed['exit'] and final > held, observed
            assert task_reviews(call('final-work', ['work', 'show', work])['work']) >= 1, observed
        else:
            assert marks[0].startswith('held thread=') and marks[1:3] == ['read exit=0', 'at-check read=0'], observed
            assert checked is not None and checked > held, ('inconclusive: the Work did not move before the revision check', observed)
        if a.expect == 'reviewer-deferred':
            pass
        elif a.expect == 'conflict':
            assert marks[3:] == ['exited'] and observed['conflict_seen'] and observed['exit'] == ['02'], observed
        else:
            assert marks[3:] == ['reached-next-lot'], observed
        fixture.publish(out / 'result.json', dict(status='PASS_P09_CONTROLS_' + a.expect.upper(), root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], pending_planner_inputs=waiting, paid_provider=False, sdk_used=False,
            global_watchdog=None, **observed))
        print('PASS controls held over a moved Work: ' + a.expect)  # 'reviewer-deferred' judges the reviewer role
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
