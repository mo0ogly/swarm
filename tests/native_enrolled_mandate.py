"""Owned native tasks approved by a synthetic enrolled human through the CLI.

Run only as the child of the Rust integration test. The private pipe carries
requests and acknowledgements, never passwords. All effects are simulated.
"""
import json
from pathlib import Path
import sys

from native_task_mandate import NativeProcess, Run, command, new_sibling, publish, require


def approve(run, action, scope):
    """Submit one exact approval to the parent and check its recorded identity."""
    document = command('approve-' + action['id'], action_id=action['id'], **{
        key: action[key] for key in ('mandate_id', 'content_digest', 'resource',
                                    'amount_minor', 'currency', 'beneficiary')})
    request = dict(root=str(run.f.root), work=scope['work_id'],
                   revision=run.trust('show')['revision'], document=document)
    print(json.dumps(request), file=sys.__stdout__, flush=True)
    require(sys.stdin.readline() == 'approved\n', 'missing enrolled approval')
    state = json.loads((run.f.root / '.swarm/trust-actions.json').read_bytes())
    proof = state['evidence'][-1]
    require(proof['kind'] == 'approve' and proof['result'] == 'approved'
            and proof['object_id'] == action['id'] and proof['content_digest'] == action['content_digest']
            and proof['identity_context']['principal_kind'] == 'human'
            and proof['identity_context']['assurance']['method'] == 'current_personal_and_enrollment'
            and proof['actor'] == 'approver'
            and proof['identity_context']['principal_id'] == 'operator'
            and proof['identity_context']['attributes']['integrity'] == 2,
            'wrong enrolled principal')
    require(state['actions'][action['id']]['state'] == 'approved'
            and not state['ledger'], 'approval alone must not publish an effect')


def scenario(binary, output, level):
    """Exercise exact A/B mandates or a low-integrity effect on fresh roots."""
    r = Run(binary, output, integrity=level, planned_denials=1)
    actor, = [v for v in r.config['identities'] if v['subject'] == 'approver']
    del actor['token']
    actor['enrollment_principal'] = dict(principal_id='operator', principal_kind='human',
                                         issuer='https://fixture.invalid', subject='stable-person')
    if level == 2:
        other, workspace = new_sibling(r)
    else:
        r.config.update(event_id='enroll-low', expected_revision=r.trust('show')['revision'])
        r.trust('config-apply', r.config, 'admin')
    # Launch inside the operator's preflight window. A barrier gates each
    # simulated worker until the CLI has recorded the enrolled approvals.
    plan = [{'barrier': 'ready-a'}, {'from': 'first.json'}]
    if level == 2:
        plan.extend([{'barrier': 'after-a'}, {'from': 'spare.json'}])
    original = NativeProcess(r, plan)
    try:
        require(not original.barrier('ready-a')['responses'], 'early-A')
        a = r.action('held-a', approve=False)
        if level == 1:
            approve(r, a, r.scope)
            publish(r.f.workspace / 'first.json', r.step('low', a))
            original.release()
            _, final = original.finish()
            reply, = final['responses']
            r.check('enrolled-approval-cannot-raise-I1', reply['ok']
                    and reply['result']['state'] == 'denied'
                    and reply['result']['reason'] == 'service d’effet I2 authentifié requis'
                    and not r.trust('show')['ledger'])
            return
        worker = NativeProcess(r, [{'barrier': 'ready-b'}, {'from': 'wrong.json'},
                                   {'barrier': 'after-refusal'}, {'from': 'own.json'}],
                               'session-b', workspace)
        try:
            require(not worker.barrier('ready-b')['responses'], 'early-B')
            approve(r, a, r.scope)
            b = r.action('held-b', other, approve=False)
            approve(r, b, other)
            spare = r.action('held-spare', approve=False)
            approve(r, spare, r.scope)
            publish(r.f.workspace / 'first.json', r.step('exact-a', a))
            original.release()
            first, = original.barrier('after-a')['responses']
            r.check('enrolled-A-committed', first['ok'] and first['result']['state'] == 'committed')
            before = r.trust('show')['ledger']
            r.check('exact-A-effect', len(before) == 1 and before[0]['action_id'] == a['id'])
            wrong = r.step('wrong-scope', spare)
            publish(workspace / 'wrong.json', wrong)
            worker.release()
            refusal, = worker.barrier('after-refusal')['responses']
            pending = json.loads((r.f.root / '.swarm/trust-actions.json').read_bytes())
            r.check('B-cannot-use-A', refused_without_publication(refusal, wrong['request']['id'])
                    and r.trust('show')['ledger'] == before
                    and pending['actions'][spare['id']]['state'] == 'approved')
            publish(workspace / 'own.json', r.step('exact-b', b))
            worker.release()
            _, final = worker.finish()
            rejected, result = final['responses']
            ledger = r.trust('show')['ledger']
            r.check('B-recovers-with-its-own-mandate', rejected == refusal and result['ok']
                    and result['result']['state'] == 'committed' and len(ledger) == 2
                    and {row['action_id'] for row in ledger} == {a['id'], b['id']})
        finally:
            worker.stop()
        publish(r.f.workspace / 'spare.json', r.step('unused-a', spare))
        original.release()
        _, final = original.finish()
        prior, recovered = final['responses']
        ledger = r.trust('show')['ledger']
        r.check('A-retains-the-refused-action', prior == first and recovered['ok']
                and recovered['result']['state'] == 'committed' and len(ledger) == 3
                and {row['action_id'] for row in ledger} == {a['id'], b['id'], spare['id']})
    finally:
        original.stop()
    effects = [e for e in r.trust('export')['evidence']
               if e['kind'] == 'commit' and e['result'] == 'committed']
    r.check('all-effects-bind-their-native-scope', len(effects) == 3 and all(
        e['object_id'] == action['id'] and e['identity_context']['native_scope'] == expected
        and e['identity_context']['assurance']['method'] == 'native_owned_execution'
        for e, action, expected in zip(effects, [a, b, spare], [r.scope, other, r.scope])))


def refused_without_publication(response, request_id):
    """Match the supervisor's direct authorization refusal, including both IDs.

    The diagnostic family alone does not identify a scope mismatch. The same
    approved action must then succeed on the original owned native execution.
    """
    return (response['type'] == 'swarm.trust.reply' and response['schema_version'] == 1
            and response['id'] == response['request_id'] == request_id
            and response['ok'] is False and response['error'] == 'authorization_required'
            and response['reason'] == 'identité non reconnue ou suspendue'
            and response['publication'] is None and 'result' not in response)


def verify_refusal_oracle():
    """Reject misleading errors and stale or published replies before native work."""
    request = 'oracle-only'
    good = dict(type='swarm.trust.reply', schema_version=1, id=request, request_id=request,
                ok=False, error='authorization_required', reason='identité non reconnue ou suspendue',
                publication=None)
    for change in (dict(error='format'), dict(id='old'), dict(request_id='old'),
                   dict(publication='recorded'), dict(reason='other'), dict(result={})):
        require(refused_without_publication(good, request), 'oracle-control')
        require(not refused_without_publication(dict(good, **change), request), 'oracle-false-positive')
    print('PASS refusal-oracle', file=sys.stderr, flush=True)


if __name__ == '__main__':
    sys.stdout = sys.stderr
    verify_refusal_oracle()
    image, parent = map(Path, sys.argv[1:])
    scenario(image, parent / 'regular', 2)
    scenario(image, parent / 'low', 1)
    print('complete', file=sys.__stdout__, flush=True)
