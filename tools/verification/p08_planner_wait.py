#!/usr/bin/env python3
"""P-08: a favourable managed review awaiting publication must not stop the planner.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls`` with
the same candidate binary: two managed lots really controlled, no review yet.
Only public commands are used, with the maintained inert local providers.

Journey:

1. Lot A is really reviewed (``task review``, inert reviewer, verdict passed).
   The task stays ``submitted``: its candidate is not published.
2. ``planning step`` must answer ``idle`` with exit 0, leave the revision
   unchanged and leave lot A's review input undecided. Before the fix this
   exact call refused with ``managed-publication-record-required`` (retained
   under ``swarm-evidence/s01-e1-bench-v3/p08-probe*``).
3. ``task publish`` of lot A publishes and accepts it.
4. ``planning step`` must now apply, consuming exactly lot A's review input,
   through the unchanged strict evidence check.

Lot B is never reviewed and must stay untouched; one reviewer call in total.
No SQL write, SDK, engine test hook, paid model or global watchdog. PASS covers
this fixture journey only: a real supervisor, two favourable reviews at once
(the second candidate becomes stale after the first publication) and the
``changes_requested`` path are not covered.
"""
import argparse
import json
import os
from pathlib import Path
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

REFUSAL = 'managed-publication-record-required'


def main():
    """Run the journey on the prepared Work and retain every public reply.

    Inputs: the qualified binary, its restored effective sources and inventory
    (exact planner framing), the evidence directory of the prepared two-lot run
    and a fresh output directory. Any step that differs from the announced
    outcome stops with ``failure.json``; nothing is retried.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    try:
        def call(label, args, value=None, success=True):
            """Retain one public call and require the announced success or refusal."""
            code, reply = invoke(binary, root, out, label, args, value, environment=view_environment(args, environment))
            assert (code == 0) == success, (label, code, reply)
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

        def undecided(state, kind):
            """Undecided planner inputs of one kind, as (event id, task)."""
            return [(e['id'], e.get('task')) for e in state['planning'].get('inbox') or [] if e['kind'] == kind and not e.get('decision')]

        start = show('start')
        assert all(task(start, n)['status'] == 'submitted' and not task(start, n).get('independent_review') for n in lots.values())
        assert not start['planning'].get('paused') and start['planning']['reviewer'].get('calls', 0) == 0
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
        # Witness with the same preconditions: nothing to do, the planner is idle.
        witness = call('step-witness', ['planning', 'step', work])
        assert witness['status'] == 'idle' and witness['selected_scope'] is None, witness

        intent = dict(schema_version=1, event_id='p08-review-a', expected_revision=show('a-before-inputs')['revision'], task_id=lots['a'])
        call('a-inputs', ['task', 'review-inputs', work], intent)
        install(provider_program(dict(case='pass', source='', marker_event=intent['event_id'])))
        intent['expected_revision'] = show('a-before-review')['revision']
        reviewed = call('a-review', ['task', 'review', work], intent)
        assert reviewed['review_recorded'] and reviewed['verdict_applicable'] and not reviewed['task_accepted'], reviewed
        waiting_state = show('a-reviewed'); review = task(waiting_state, lots['a'])['independent_review']
        assert review['state'] == 'passed' and task(waiting_state, lots['a'])['status'] == 'submitted'
        assert undecided(waiting_state, 'independent_review') == [(review['id'], lots['a'])], waiting_state['planning'].get('inbox')

        # The step under test: favourable opinion, publication not confirmed.
        install(ack)
        code, idle = invoke(binary, root, out, 'step-awaiting-publication', ['planning', 'step', work], None, environment=environment)
        assert REFUSAL not in json.dumps(idle), idle
        assert code == 0 and idle['status'] == 'idle' and idle['selected_scope'] is None and idle['input_event'] is None, (code, idle)
        after_idle = show('after-idle')
        assert after_idle['revision'] == waiting_state['revision'], 'an idle step must not move the Work'
        assert undecided(after_idle, 'independent_review') == [(review['id'], lots['a'])]

        publish = dict(schema_version=1, event_id='p08-publish-a', expected_revision=after_idle['revision'], task_id=lots['a'])
        published = call('a-publish', ['task', 'publish', work], publish)
        assert published['task_accepted'] and not published['replayed'] and not published['provider_started'], published
        accepted = show('a-published')
        assert task(accepted, lots['a'])['status'] == 'accepted' and undecided(accepted, 'independent_review') == [(review['id'], lots['a'])]

        applied = call('step-after-publication', ['planning', 'step', work])
        assert applied['status'] == 'applied' and applied['input_event'] == review['id'], applied
        final = show('final')
        assert undecided(final, 'independent_review') == [], final['planning'].get('inbox')
        assert task(final, lots['b'])['status'] == 'submitted' and not task(final, lots['b']).get('independent_review')
        assert final['planning']['reviewer']['calls'] == 1
        fixture.publish(out / 'result.json', dict(status='PASS_P08_PLANNER_WAITS_FOR_PUBLICATION', root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], planner_drain_steps=drained, review_id=review['id'],
            revision_reviewed=waiting_state['revision'], idle_step=idle, publication=published['publication_event'],
            applied_step=dict(status=applied['status'], input_event=applied['input_event'], selected_scope=applied['selected_scope']),
            revision_final=final['revision'], lot_b_untouched=True, paid_provider=False, sdk_used=False, global_watchdog=None))
        print('PASS planner idle while a favourable managed review awaits publication; applied after task publish')
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
