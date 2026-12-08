#!/usr/bin/env python3
"""Continue the same owned 510 fixture through the real public worker boundary.

No SQL write, paid provider, receipt fabrication, acceptance or watchdog. Retain
the actual worker handoff in its I0 workspace; never copy it to a Root path to
make an incompatible control succeed. Any control/review precondition refusal
remains an incomplete nominal. Public Trust/BLP readbacks establish only what
they actually report, never a new identity, permission or confidentiality proof.
"""
import argparse
import json
import os
from pathlib import Path
import sys
import traceback

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'tests'))
from rust_agent_model_route import publish, digest
from rust_native_task_validation import invoke
from rust_manual_mission import PROGRAM


def main():
    """Use explicit retained fixture inputs and public optimistic operations.

    Caller supplies the existing birth, Work, normal image/SHA and new output.
    The first worker budget uses the existing public-flow fixture's declared
    USD10/reserve1 input only if no budget exists; no limit is raised/refunded.
    Replace only the owned inert executable before this new preflight, after
    planner operations finished. Preserve old/new bytes. Refusals are retained
    and read back, never bypassed. PASS_WORKER_ONLY is not full nominal PASS.
    """
    ap = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'birth', 'root', 'output']:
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
        env = dict(os.environ, CODEX_HOME=str(root / 'codex-home'))
        def call(label, args, value=None):
            """Retain real public channels with no retry or error suppression."""
            return invoke(binary, root, out, label, args, value, environment=env)
        def ok(label, args, value=None):
            """Require success with exact retained refusal when it fails."""
            code, reply = call(label, args, value)
            assert code == 0, (label, reply)
            return reply
        def show(label):
            """Reread the actual Work, never infer rollback from an error."""
            return ok(label, ['work', 'show', a.work])['work']
        before = show('before')
        assert before['tasks'][0]['id'] == 'task' and before['tasks'][0]['status'] == 'todo'
        assert not before.get('budget'), 'Existing budget needs its own review, never overwrite it'
        budget = dict(schema_version=1,event_id='public-worker-budget',expected_revision=before['revision'],
            budget=dict(limit_usd=10,reserve_per_launch_usd=1,
                estimate_source='Owned inert integration fixture, not measured pricing',reference_date='2026-10-21'))
        ok('initial-worker-budget', ['budget','apply',a.work], budget)
        publish(out / 'previous-program.py', (root/'codex').read_bytes())
        program = PROGRAM.encode()
        publish(out / 'worker-program.py', program)
        publish(root/'codex', program)
        (root/'codex').chmod(0o700)
        current = show('before-preview')
        request = dict(schema_version=1,event_id='session',expected_revision=current['revision'],
            task_id='task',provider='fixture',capture_output=True,workspace=str(root/'i0-workspace'))
        preview = ok('worker-preview',['agent','preview',a.work],request)
        assert preview['preview_only'] and not preview['process_started']
        request['model_policy_hash'] = preview['agent']['model_route']['policy_hash']
        prepared = ok('worker-prepare',['agent','prepare',a.work],request)
        run = ok('worker-run',['agent','run','session'])
        assert run['agent']['status']=='completed' and not run['task_accepted']
        marker=json.loads((root/'i0-workspace/model-received.json').read_bytes())
        assert marker['pid']==run['agent']['child_pid'] and marker['ppid']==run['agent']['supervisor_pid']
        assert marker['stdin_sha256']==digest(prepared['agent']['prompt'].encode())
        report=root/'i0-workspace/handoff.md'
        assert marker['stdin_sha256'].encode() in report.read_bytes()
        assert not (root/'handoff.md').exists()
        current=show('before-submit')
        ok('submit',['task','submit',a.work],dict(schema_version=1,event_id='submit-real-i0-report',
            expected_revision=current['revision'],id='task',agent_id='session',
            report_path='i0-workspace/handoff.md',report_sha256=digest(report.read_bytes())))
        current=show('before-controls')
        code, control=call('controls',['task','validate',a.work],dict(schema_version=1,
            event_id='native-validation',expected_revision=current['revision'],task_id='task'))
        after=show('after-controls')
        for label,args in [('trust-show',['trust','show']),('blp-show',['trust','blp-show']),('budget-after',['budget','show',a.work])]:
            call(label,args,{} if label=='blp-show' else None)
        publish(out/'result.json',dict(status='PASS_WORKER_ONLY' if code else 'PARTIAL_CONTROLS_PASSED_REVIEW_NOT_RUN',
            binary_sha256=a.expected_binary_sha256,root=str(root),work=a.work,
            worker_started=True,worker_completed=True,actual_report='i0-workspace/handoff.md',
            controls_exit=code,controls_failure=control.get('failure'),
            task_status=after['tasks'][0]['status'],reviewer_started=False,full_nominal_qualified=False,
            identity_blp_qualification=False,global_watchdog=None))
        print('OBSERVED worker completed; control outcome retained; nominal not qualified')
    except BaseException:
        publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
        raise


if __name__ == '__main__':
    main()
