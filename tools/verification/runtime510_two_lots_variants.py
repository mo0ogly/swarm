#!/usr/bin/env python3
"""Exercise the altered-input and neighbour-acceptance variants on the two-lot Work.

Continues the retained Work of ``runtime510_two_lots`` (both lots controlled
and really reviewed, none accepted). No provider, review call, SQL write, SDK
or engine edit is used: only public previews and one public publication.

Order, each fault after a valid witness under the same preconditions:

1. Witness: the publication preview of each lot verifies its original and
   current candidate.
2. I-02, altered consumed input: one control input of lot A is changed in
   place inside lot A's own candidate copy. Lot A's publication must refuse and
   leave the Work unchanged; lot B's preview must still verify. The original
   bytes and timestamps are restored and lot A's preview must verify again.
3. I-03, neighbour acceptance: lot B is published through the public operation.
   Lot A is then observed: its publication preview is expected to refuse
   because its reviewed cohort no longer matches. Lot A's publication is
   attempted only if that preview refused, to confirm the refusal path; a
   preview that still verifies is reported as a contradicted expectation and
   nothing further is published.

Lot B's acceptance is an irreversible state of this fictitious Work and the
purpose of the variant. PASS covers these observations only: it proves neither
S01-A selection, nor quiescence, nor recovery of lot A, nor global BLP.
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
from rust_native_task_validation import invoke
from rust_native_reviewer import finance
import runtime510_two_lots as bench


def failure_codes(reply):
    """Return the stable refusal code and causes of one public failure reply."""
    failure = reply.get('failure') or {}
    return dict(code=failure.get('code'), causes=failure.get('causes'))


def alter_in_place(path, replacement):
    """Overwrite one owned file keeping its inode; return what restores it.

    The returned tuple holds the original bytes and nanosecond timestamps.
    Size changes are allowed. Write, flush and fsync errors propagate.
    """
    stat = path.stat(); original = path.read_bytes()
    with open(path, 'r+b') as stream:
        stream.seek(0); stream.write(replacement); stream.truncate(); stream.flush(); os.fsync(stream.fileno())
    assert path.stat().st_ino == stat.st_ino
    return original, (stat.st_atime_ns, stat.st_mtime_ns)


def restore_in_place(path, saved):
    """Put back the bytes and timestamps captured by :func:`alter_in_place`."""
    original, times = saved
    with open(path, 'r+b') as stream:
        stream.seek(0); stream.write(original); stream.truncate(); stream.flush(); os.fsync(stream.fileno())
    os.utime(path, ns=times)
    assert path.read_bytes() == original


def main():
    """Run the two variants on the retained Work and publish the observations.

    Inputs: the same qualified image, the evidence directory of the successful
    two-lot run (locators only; every fact is reread through the CLI) and a
    fresh output directory. A refusal where success is required, or a success
    where refusal is required, stops the run with ``failure.json``. The altered
    file is restored in a ``finally`` block even on failure.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PASS_TWO_MANAGED_LOTS_SEQUENTIAL_ONLY' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    candidates = json.loads((previous / 'candidates-observed.json').read_bytes())
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    try:
        def call(label, args, value=None, success=True):
            """Retain one public call and require the announced success or refusal."""
            code, reply = invoke(binary, root, out, label, args, value, environment=environment)
            assert (code == 0) == success, (label, code, reply)
            return reply

        def show(label):
            """Read the real Work through its normal CLI."""
            return call(label, ['work', 'show', work])['work']

        def task(state, name):
            """Select one task of a public Work reply by its exact ID."""
            return next(t for t in state['tasks'] if t['id'] == name)

        def intent(event, name, state):
            """Bind one intent for a task to a given public Work revision."""
            return dict(schema_version=1, event_id=event, expected_revision=state['revision'], task_id=name)

        def state():
            """Return the comparable public and financial state of the Work."""
            reads.append(None)
            return dict(work=show('state-' + str(len(reads))), finance=finance(root, work),
                        trust=fixture.digest((root / '.swarm/trust-actions.json').read_bytes()))

        reads = []

        def verified(label, name, current):
            """Require a verifying publication preview for one lot."""
            reply = call(label, ['task', 'publication-preview', work], intent('variants-' + label, name, current))
            assert reply['native_original_verified'] and reply['current_candidate_verified'] and reply['opinion_state'] == 'passed', reply
            return reply

        start = state(); current = start['work']
        assert all(task(current, n)['status'] == 'submitted' and task(current, n)['independent_review']['state'] == 'passed' for n in lots.values())
        calls_start = current['planning']['reviewer']['calls']
        reviews = {l: task(current, n)['independent_review'] for l, n in lots.items()}

        # 1. Valid witness for both lots, without mutation.
        for letter, name in lots.items():
            verified('witness-' + letter, name, current)
        assert state() == start

        # 2. I-02: alter one consumed input inside lot A's own candidate copy.
        target = Path(candidates['a']['workspace']) / candidates['a']['inputs'][1]
        snapshot = json.loads(target.read_bytes()); snapshot['treasury_cents'] = 1
        kept = alter_in_place(target, json.dumps(snapshot).encode())
        try:
            refused_preview = call('i02-a-preview-altered', ['task', 'publication-preview', work], intent('variants-i02-a-preview', lots['a'], current), success=False)
            refused_publish = call('i02-a-publish-altered', ['task', 'publish', work], intent('variants-i02-a-publish', lots['a'], current), success=False)
            neighbour = verified('i02-b-preview-during', lots['b'], current)
            during = state()
        finally:
            restore_in_place(target, kept)
        assert during == start, 'a refusal must leave Work, ledger and Trust journal unchanged'
        verified('i02-a-preview-restored', lots['a'], current)
        assert state() == start
        i02 = dict(altered=str(target), a_preview_refusal=failure_codes(refused_preview), a_publish_refusal=failure_codes(refused_publish),
                   b_preview_still_verified=bool(neighbour['current_candidate_verified']), restored_and_verified=True, state_unchanged=True)
        fixture.publish(out / 'i02.json', i02)

        # 3. I-03: accept lot B publicly, then observe lot A.
        published = call('i03-b-publish', ['task', 'publish', work], intent('variants-i03-b-publish', lots['b'], current))
        assert published['task_accepted'] and not published['replayed'] and not published['provider_started'], published
        after_b = state(); moved = after_b['work']
        assert task(moved, lots['b'])['status'] == 'accepted' and task(moved, lots['a'])['status'] == 'submitted'
        assert moved['planning']['repository']['candidate_commit'] == reviews['b']['candidate_commit']
        assert task(moved, lots['a'])['independent_review'] == reviews['a'], 'lot A review record must be retained as recorded'
        assert after_b['finance'] == start['finance'] and moved['planning']['reviewer']['calls'] == calls_start

        code, a_preview = invoke(binary, root, out, 'i03-a-preview-after-b', ['task', 'publication-preview', work],
                                 intent('variants-i03-a-preview', lots['a'], moved), environment=environment)
        code_inputs, a_inputs = invoke(binary, root, out, 'i03-a-review-inputs-after-b', ['task', 'review-inputs', work],
                                       intent('variants-i03-a-inputs', lots['a'], moved), environment=environment)
        i03 = dict(b_accepted=True, candidate_commit_is_b=True, a_review_record_retained=True, review_calls_unchanged=True,
                   a_preview_exit=code, a_preview=failure_codes(a_preview) if code else dict(
                       native_original_verified=a_preview.get('native_original_verified'),
                       current_candidate_verified=a_preview.get('current_candidate_verified'), opinion_state=a_preview.get('opinion_state')),
                   a_review_inputs_exit=code_inputs,
                   a_review_inputs=failure_codes(a_inputs) if code_inputs else dict(
                       cohort=[t['task'] for t in a_inputs['managed_protocol']['context']['tasks']],
                       protocol_sha256=bench.stable(a_inputs['managed_protocol']),
                       protocol_before_b=saved['reviews']['a']['protocol_sha256']))
        fixture.publish(out / 'i03.json', i03)
        assert state() == after_b, 'observing lot A must not change the Work'
        assert code != 0, ('expected refusal contradicted: lot A still previews as publishable after lot B acceptance', i03)
        refused = call('i03-a-publish-after-b', ['task', 'publish', work], intent('variants-i03-a-publish', lots['a'], moved), success=False)
        final = state()
        assert final == after_b and task(final['work'], lots['a'])['status'] == 'submitted'
        i03['a_publish_refusal'] = failure_codes(refused); i03['state_unchanged_after_refusals'] = True
        fixture.publish(out / 'i03.json', i03)
        fixture.publish(out / 'result.json', dict(status='PASS_VARIANTS_I02_I03_OBSERVED', root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], i02=i02, i03=i03, review_calls_used=calls_start,
            lot_b_accepted_in_fixture=True, lot_a_recovery_exercised=False, S01_A_selection_qualified=False,
            paid_provider=False, sdk_used=False, global_watchdog=None))
        print('PASS variants: altered input refuses lot A only and restores; lot B accepted; lot A publication refuses afterwards')
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
