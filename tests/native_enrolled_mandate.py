"""Owned native tasks approved by a synthetic enrolled human through the CLI.

Run only as the child of the Rust integration test. The private pipe carries
requests and acknowledgements, never passwords. All effects are simulated.
"""
import json
from pathlib import Path
import sys

from native_task_mandate import NativeProcess, Run, command, new_sibling, require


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
    a = r.action('held-a', approve=False)
    approve(r, a, r.scope)
    if level == 1:
        reply, = r.execute([r.step('low', a)])['responses']
        r.check('enrolled-approval-cannot-raise-I1', reply['ok'] and reply['result']['state'] == 'denied'
                and reply['result']['reason'] == 'service d’effet I2 authentifié requis'
                and not r.trust('show')['ledger'])
        return
    b = r.action('held-b', other, approve=False)
    approve(r, b, other)
    spare = r.action('held-spare', approve=False)
    approve(r, spare, r.scope)
    first, = r.execute([r.step('exact-a', a)])['responses']
    r.check('enrolled-A-committed', first['ok'] and first['result']['state'] == 'committed')
    before = r.trust('show')['ledger']
    r.check('exact-A-effect', len(before) == 1 and before[0]['action_id'] == a['id'])
    worker = NativeProcess(r, [r.step('wrong-scope', spare), {'barrier': 'after-refusal'},
                               r.step('exact-b', b)], 'session-b', workspace)
    try:
        refusal, = worker.barrier('after-refusal')['responses']
        pending = json.loads((r.f.root / '.swarm/trust-actions.json').read_bytes())
        r.check('B-cannot-use-A', refusal['ok'] is False and r.trust('show')['ledger'] == before
                and pending['actions'][spare['id']]['state'] == 'approved')
        worker.release()
        _, final = worker.finish()
        result = final['responses'][-1]
        ledger = r.trust('show')['ledger']
        r.check('B-recovers-with-its-own-mandate', result['ok']
                and result['result']['state'] == 'committed' and len(ledger) == 2
                and {row['action_id'] for row in ledger} == {a['id'], b['id']})
    finally:
        worker.stop()
    effects = [e for e in r.trust('export')['evidence']
               if e['kind'] == 'commit' and e['result'] == 'committed']
    r.check('both-effects-bind-their-native-scope', len(effects) == 2 and all(
        e['object_id'] == action['id'] and e['identity_context']['native_scope'] == expected
        and e['identity_context']['assurance']['method'] == 'native_owned_execution'
        for e, action, expected in zip(effects, [a, b], [r.scope, other])))


if __name__ == '__main__':
    sys.stdout = sys.stderr
    image, parent = map(Path, sys.argv[1:])
    scenario(image, parent / 'regular', 2)
    scenario(image, parent / 'low', 1)
    print('complete', file=sys.__stdout__, flush=True)
