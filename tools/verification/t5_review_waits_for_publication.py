#!/usr/bin/env python3
"""T5: the watch opens no new managed review while an opinion awaits publication.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls`` with
the same candidate binary: two managed lots really controlled, no review yet.

Journey:

1. Pending planner inputs are acknowledged, then lot A is really reviewed
   through the public ``task review`` (inert reviewer, verdict passed). Lot A
   stays ``submitted``: its candidate is not published. One reviewer call.
2. The real ``mission watch`` runs under ``gdb`` (non-stop, unchanged image)
   with a breakpoint on the automatic review selector,
   ``RootStore::run_next_mission_review``. Its first entry is let through. At
   its second entry the first pass is over: whatever that pass decided is
   recorded. The Work is read there and the watch is killed.

``--expect reviews`` (image before the rule): by then the first pass has
really reviewed lot B, two reviewer calls. ``--expect waits`` (image with the
rule): lot B carries no review, the reviewer call count is still one, and the
watch has announced that wait once (``mission-review-waiting``, reason
``review-awaits-managed-publication``, recovery ``publish-reviewed-task``)
and recorded it once in lot A's mission journal (``selector-await``, Warn).

Publishing lot A makes lot B's candidate stale (cumulative managed
candidates), so the call spent on lot B before that publication is lost; this
journey only shows whether it is spent. No SQL write, SDK, engine test hook,
paid model or global watchdog; no wait loop. Not covered: what happens to
lot B after lot A is published, and ordinary Works (the rule is managed only).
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
from rust_mission_report_relay import rows
from types import SimpleNamespace
from rust_planning_worker_public_flow import pending
from rust_native_task_validation import invoke
from runtime510_managed_nominal import view_environment
from rust_native_managed_reviewer import provider_program
import runtime510_masked_baseline as base
from s01a_candidate_bench import watch_program

AWAITED = 'review-awaits-managed-publication'
SELECTOR = '<swarm_engine::root_store::RootStore>::run_next_mission_review'

DRIVER = r'''
import gdb, subprocess
for command in ('set confirm off', 'set pagination off', 'set non-stop on', 'set follow-fork-mode parent', 'set detach-on-fork on'):
    gdb.execute(command)
gdb.Breakpoint("'%(selector)s'")
gdb.execute('run')
if not gdb.selected_inferior().pid:
    print('T5-MARK exited-before-first-pass')
else:
    print('T5-MARK first-pass-entered')
    gdb.execute('continue -a')
    if gdb.selected_inferior().pid:
        done = subprocess.run(['sh', %(read)r])
        print('T5-MARK second-pass-entered read=%%d' %% done.returncode); gdb.execute('kill')
    else:
        print('T5-MARK exited')
'''


def main():
    """Run the journey and retain every observation.

    Inputs: the qualified binary, its restored sources and inventory (planner
    framing), the prepared two-lot evidence directory, a fresh output
    directory and the expected outcome. A different outcome stops with
    ``failure.json``. The fixture Work is left as the stopped watch left it.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--expect', choices=['reviews', 'waits'], required=True)
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    try:
        def call(label, args, value=None):
            """Retain one successful public call."""
            code, reply = invoke(binary, root, out, label, args, value, environment=view_environment(args, environment))
            assert code == 0, (label, code, reply)
            return reply

        def show(label):
            """Read the real Work through its normal CLI."""
            return call(label, ['work', 'show', work])['work']

        def task(state, name):
            """Select one task of a public Work reply by its exact ID."""
            return next(t for t in state['tasks'] if t['id'] == name)

        def install(program):
            """Publish the owned inert provider program used by the next role call."""
            fixture.publish(root / 'codex', program); (root / 'codex').chmod(0o700)

        start = show('start')
        assert all(task(start, n)['status'] == 'submitted' and not task(start, n).get('independent_review') for n in lots.values())
        assert start['planning']['repository'] and not start['planning'].get('paused') and start['planning']['reviewer'].get('calls', 0) == 0
        workflow = call('reviewer-workflow', ['agent-workflow', 'reviewer'])
        prefixes = base.planner_prefixes(a.sources, a.source_inventory, call)
        ack = base.ack_program(prefixes, workflow['prompt']); install(ack)
        drained = 0
        while True:
            current = show('drain-before-%d' % drained)
            waiting = sum(len(pending(current, s['id'])) for s in current['planning']['scopes'])
            if not waiting:
                break
            step = call('drain-%d' % drained, ['planning', 'step', work])
            assert step['run']['decision_applied'], step
            left = sum(len(pending(x, s['id'])) for x in [show('drain-after-%d' % drained)] for s in x['planning']['scopes'])
            assert left < waiting, ('planner drain made no progress', waiting, left)
            drained += 1

        intent = dict(schema_version=1, event_id='t5-review-a', expected_revision=show('a-before-inputs')['revision'], task_id=lots['a'])
        call('a-inputs', ['task', 'review-inputs', work], intent)
        install(provider_program(dict(case='pass', source='', marker_event=intent['event_id'])))
        intent['expected_revision'] = show('a-before-review')['revision']
        reviewed = call('a-review', ['task', 'review', work], intent)
        assert reviewed['review_recorded'] and reviewed['verdict_applicable'] and not reviewed['task_accepted'], reviewed
        awaiting = show('a-reviewed'); review = task(awaiting, lots['a'])['independent_review']
        assert review['state'] == 'passed' and task(awaiting, lots['a'])['status'] == 'submitted'
        assert not task(awaiting, lots['b']).get('independent_review') and awaiting['planning']['reviewer']['calls'] == 1

        install(watch_program(prefixes, workflow['prompt'], provider_program(dict(case='pass', source='', marker_event='t5-watch-review'))))
        read = out / 'read-work.sh'
        fixture.publish(read, ("set -eu\n" + " ".join("'" + part + "'" for part in [str(binary), 'work', 'show', work, '--root', str(root), '--json'])
            + " > '" + str(out / 'work-at-second-pass.json') + "'\n").encode())
        driver = out / 'driver.py'
        fixture.publish(driver, (DRIVER % dict(selector=SELECTOR, read=str(read))).encode())
        argv = ['gdb', '-q', '-batch', '-x', str(driver), '--args', str(binary), 'mission', 'watch', work, '--root', str(root), '--json']
        fixture.publish(out / 'command.json', dict(argv=argv, global_watchdog=None))
        done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
        fixture.publish(out / 'watch.stdout', done.stdout); fixture.publish(out / 'watch.stderr', done.stderr)
        text = done.stdout.decode(errors='replace')
        marks = re.findall(r'^T5-MARK (.*)$', text, re.M)
        records = [json.loads(line) for line in text.splitlines() if line.startswith('{')]
        seen = json.loads((out / 'work-at-second-pass.json').read_bytes())['work'] if (out / 'work-at-second-pass.json').exists() else None
        later = (task(seen, lots['b']).get('independent_review') or {}) if seen else {}
        observed = dict(expect=a.expect, marks=marks, events=[r.get('event') for r in records], revision_reviewed=awaiting['revision'],
            revision_at_second_pass=seen['revision'] if seen else None, reviewer_calls=seen['planning']['reviewer']['calls'] if seen else None,
            lot_a=(task(seen, lots['a'])['status'], task(seen, lots['a'])['independent_review']['state']) if seen else None,
            lot_b_review_state=later.get('state'), lot_b_review_id=later.get('id'), exit=re.findall(r'exited with code (\d+)', text))
        fixture.publish(out / 'observed.json', observed)
        assert marks == ['first-pass-entered', 'second-pass-entered read=0'] and not observed['exit'], observed
        assert observed['lot_a'] == ('submitted', 'passed'), observed
        if a.expect == 'reviews':
            assert observed['lot_b_review_state'] == 'passed' and observed['reviewer_calls'] == 2, observed
        else:
            assert observed['lot_b_review_state'] is None and observed['reviewer_calls'] == 1, observed
            waits = [r for r in records if r.get('event') == 'mission-review-waiting']
            assert len(waits) == 1 and waits[0]['reason'] == AWAITED and waits[0]['recovery'] == 'publish-reviewed-task' \
                and waits[0]['review_started'] is False and waits[0]['watch_continues'] is True, (observed, waits)
            # Read-only evidence from the producer's mission journal, never authority.
            journal = [json.loads(message) for (message,) in rows(SimpleNamespace(root=root, work=work),
                "SELECT message FROM agent_logs WHERE kind LIKE 'review-%' ORDER BY seq", ())]
            awaits = [e for e in journal if e.get('phase') == 'selector-await']
            fixture.publish(out / 'journal-await.json', awaits)
            assert len(awaits) == 1 and awaits[0]['cause'] == AWAITED and awaits[0]['level'] == 'warn' and awaits[0]['outcome'] == 'refused' \
                and awaits[0]['resume'] == 'publish-reviewed-task' and awaits[0]['facts']['review_id'] == review['id'] \
                and awaits[0]['facts']['publication_awaited'] is True, awaits
        fixture.publish(out / 'result.json', dict(status='PASS_T5_WATCH_' + a.expect.upper(), root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], planner_drain_steps=drained, review_id=review['id'], paid_provider=False,
            sdk_used=False, global_watchdog=None, **observed))
        print('PASS watch with a favourable managed opinion awaiting publication: ' + a.expect)
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
