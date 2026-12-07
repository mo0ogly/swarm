#!/usr/bin/env python3
"""Qualify stdin-only planner transport on an already-owned failed fixture.

No engine edit, SQL write, account, budget change, retry loop or watchdog. The
caller supplies a frozen normal image, archived sources/inventory and the real
fixture birth marker. That marker prevents mixups, never authenticates an actor.
Only a new public activation after corrected fixture inputs is attempted. The
original failed activation and all reservations remain in the same Work.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sys
import traceback

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'tests'))
from rust_agent_model_route import publish, digest
from rust_native_task_validation import invoke


def build_program(prefixes):
    """Freeze two version-specific frames and all fixture decisions before exec.

    Output is an inert standalone program: strict whole-suffix JSON, no Root
    reads, no socket, no security authority. It proposes one delegate/task only
    in the observed corresponding scope and acknowledges only delivered events.
    Duplicate keys, nonfinite constants, unknown prefix/scope and wrong shapes
    fail rather than falling back to a scan for braces or a guessed proposal.
    """
    text = '''#!/usr/bin/python3
import hashlib,json,os,sys
PREFIXES=json.loads(%r)
def unique(pairs):
 result={}
 for key,value in pairs:
  if key in result:raise ValueError('duplicate-json-key')
  result[key]=value
 return result
def nonfinite(value):raise ValueError('nonfinite-json')
raw=sys.stdin.buffer.read()
matches=[(role,p.encode()) for role,p in PREFIXES.items() if raw.startswith(p.encode())]
if len(matches)!=1:raise ValueError('exact-planner-frame-required')
role,prefix=matches[0]
body=json.loads(raw[len(prefix):].decode('utf-8'),object_pairs_hook=unique,parse_constant=nonfinite)
if not isinstance(body,dict) or not isinstance(body.get('events'),list) or not isinstance(body.get('scope'),dict):raise ValueError('context-shape')
scope=body['scope']['id']
if (role,scope) not in [('planner','root'),('subplanner','child')]:raise ValueError('fixture-scope')
events=[e['id'] for e in body['events']]
if any(not isinstance(e,str) for e in events) or len(set(events))!=len(events):raise ValueError('event-shape')
operations=[]
if body.get('historical_only') is not True:
 if scope=='root':operations=[dict(kind='delegate',id='child',title='OWN-SCOPE',next='Produce only the owned requirement',requirements=['req-1'],max_tasks=1,max_activations=3)]
 elif not body.get('tasks'):operations=[dict(kind='task',id='task',title='OWN-TASK',next='Produce the actual local handoff',requirements=['req-1'],deliverable='handoff.md',criteria=['OWN-CRITERION'])]
fd=os.open('transport-invocation.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'w') as stream:
 json.dump(dict(pid=os.getpid(),ppid=os.getppid(),cwd=os.getcwd(),stdin_sha256=hashlib.sha256(raw).hexdigest(),scope=scope,input_events=events),stream);stream.flush();os.fsync(stream.fileno())
print(json.dumps(dict(type='result',structured_output=dict(input_events=events,reason='Owned inert transport fixture; no human acceptance',operations=operations),usage=dict(input_tokens=7,output_tokens=8))),flush=True)
''' % json.dumps(prefixes)
    compile(text, '<owned-stdin-planner>', 'exec')
    return text.encode()


def main():
    """Retain before/after state and the true I0 witnesses of two public steps.

    Preconditions: explicit matching normal image/source bytes, owned inactive
    Root, remaining previously saved capacity. Errors retain partial outputs;
    no failed Work is reset, no limit is raised, and the original program is
    saved rather than restored over a possibly newly admitted execution.
    PASS covers planner transport only, never the worker/control/review nominal,
    identity authentication, BLP, complete Biba confinement or S01 acceptance.
    """
    ap = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'birth', 'root', 'output']:
        ap.add_argument('--' + name, type=Path, required=True)
    ap.add_argument('--work', required=True)
    ap.add_argument('--expected-binary-sha256', required=True)
    a = ap.parse_args()
    binary, root, out = a.binary.resolve(strict=True), a.root.resolve(strict=True), a.output.resolve()
    assert digest(binary.read_bytes()) == a.expected_binary_sha256
    birth = json.loads(a.birth.read_bytes())
    assert birth['root'] == str(root) and birth['binary_sha256'] == a.expected_binary_sha256
    out.mkdir(mode=0o700, exist_ok=False)
    try:
        environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home'))
        def ok(label, args):
            """Require retained public success with exact cause on any refusal."""
            code, value = invoke(binary, root, out, label, args, environment=environment)
            assert code == 0, (label, value)
            return value
        before = ok('before', ['work', 'show', a.work])['work']
        assert not before.get('tasks') and not before['planning'].get('paused')
        material = 'rust/crates/swarm-engine/src/planning_run_material.rs'
        inventory = json.loads(a.source_inventory.read_bytes())
        raw = (a.sources / material).read_bytes()
        assert digest(raw) == inventory[material]
        source = raw.decode()
        start = 'const INSTRUCTIONS: &str = r#"'
        assert source.count(start) == 1
        instructions = source.split(start, 1)[1].split('"#;', 1)[0]
        assert 'INSTRUCTIONS.as_bytes()' in source
        prefixes = {}
        for role in ['planner', 'subplanner']:
            frame = ok(role + '-workflow', ['agent-workflow', role])
            assert digest(frame['prompt'].encode()) == frame['prompt_sha256']
            prefixes[role] = frame['prompt'] + '\n\n' + instructions + '\n\n'
        program = build_program(prefixes)
        publish(out / 'previous-program.py', (root / 'codex').read_bytes())
        publish(out / 'program.py', program)
        publish(out / 'inputs.json', dict(binary_sha256=a.expected_binary_sha256,
            material_sha256=inventory[material], program_sha256=digest(program),
            prefixes_sha256={k:digest(v.encode()) for k,v in prefixes.items()},
            work=a.work, root=str(root), global_watchdog=None))
        publish(root / 'codex', program)
        (root / 'codex').chmod(0o700)
        observed = []
        for label in ['root-step', 'child-step']:
            step = ok(label, ['planning', 'step', a.work])['run']
            assert step['decision_applied']
            leaf = root / '.swarm/biba-i0/planning' / step['claim_id']
            assert leaf.resolve().parent == (root / '.swarm/biba-i0/planning').resolve()
            marker = json.loads((leaf / 'transport-invocation.json').read_bytes())
            assert marker['cwd'] == str(leaf) and marker['pid'] > 0
            observed.append(dict(claim=step['claim_id'], marker=marker))
        after = ok('after', ['work', 'show', a.work])['work']
        assert after['planning']['activations'] == before['planning']['activations'] + 2
        assert after['planning']['decisions'] == before['planning']['decisions'] + 2
        assert after['planning']['max_activations'] == before['planning']['max_activations']
        assert after['tasks'][0]['id'] == 'task' and after['tasks'][0]['scope_id'] == 'child'
        assert (root / 'codex').read_bytes() == program
        publish(out / 'result.json', dict(status='PASS_PLANNER_TRANSPORT_ONLY', observations=observed,
            failed_activation_preserved=before['planning']['activations'], max_activations_unchanged=True,
            root=str(root), work=a.work, task_created=True, worker_or_reviewer_started=False,
            identity_blp_qualification=False, global_watchdog=None))
        print('PASS planner stdin transport; same Work, original failure and limits preserved')
    except BaseException:
        publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
