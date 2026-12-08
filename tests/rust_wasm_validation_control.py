#!/usr/bin/env python3
"""Exercise a Wasm result through Swarm's managed validation gate on inert roots."""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

from rust_agent_model_route import digest, publish
from rust_native_task_validation import invoke
import rust_managed_auto_worker as managed


# (module (func (export "check") (param i32) (result i32)
#   local.get 0 i32.const 7 i32.eq))
MODULE = bytes.fromhex(
    "0061736d01000000 01060160017f017f 03020100 "
    "07090105636865636b0000 0a0901070020004107460b"
)


def input_file_scenario(program, directory):
    """Check exact CLI outcomes with a regular module and the Linux FIFO contract.

    Use an owned fixture directory and no FIFO peer. Persist the observed exit
    codes and streams in the caller's result. An unexpected outcome fails the
    fixture before managed validation.
    """
    module = directory / 'rule.wasm'
    module.write_bytes(MODULE)
    results = {}

    def observe(case, value, expected):
        """Require the exact exit, stdout and stderr from one control invocation."""
        result = subprocess.run([program, module, value, '100'], capture_output=True)
        observed = (result.returncode, result.stdout, result.stderr)
        assert observed == expected, (case, observed)
        results[case] = dict(exit_code=result.returncode,
                             stdout=result.stdout.decode('ascii'),
                             stderr=result.stderr.decode('ascii'))

    passed = (0, b'WASM_CONTROL_PASS\n', b'')
    refused = (1, b'', b'wasm-control-refused\n')
    observe('regular', '7', passed)
    observe('business_refusal', '8', refused)
    if sys.platform == 'linux':
        module.unlink()
        os.mkfifo(module, 0o600)
        observe('fifo_without_writer', '7', (2, b'', b'wasm-control-input-file\n'))
        module.unlink()
        module.write_bytes(MODULE)
        observe('restored', '7', passed)
    return results


def scenario(binary, profile, out, settings):
    """Exercise one module against two genuinely submitted managed candidates."""
    out.mkdir()
    control = dict(id='wasm-decision',
                   command=['python3', '-c',
                            "import os; from pathlib import Path; "
                            "value = '8' if Path('docs/task-2.md').is_file() else '7'; "
                            "os.execvp('swarm-wasm-validation', "
                            "['swarm-wasm-validation', 'rule.wasm', value, '100'])"],
                   criteria=[1], inputs=['rule.wasm'], review_output=True,
                   justification='Verify one deterministic Wasm predicate under the native gate')
    workers = out / 'workers'
    managed.worker.subreaper_scope(
        lambda: managed.run(binary, profile, workers, controls=[control],
                            source_entries={'rule.wasm': MODULE},
                            settings_values=settings, check_fifo=False),
        lambda error: None, managed.parent_death.subreaper,
    )
    birth = json.loads((workers / 'fixture.json').read_bytes())
    root, work_id = Path(birth['root']), birth['work']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home'))

    def call(label, args, data=None):
        return invoke(binary, root, out, label, args, data, environment=environment)

    def show(label):
        code, response = call(label, ['work', 'show', work_id])
        assert code == 0, response
        return response['work']

    def resume(operation, event):
        state = show(event + '-before')
        code, response = call(event, [operation, 'resume', work_id], {
            'schema_version': 1, 'event_id': event, 'expected_revision': state['revision'],
            'reason': 'Owned fixture Wasm validation',
        })
        assert code == 0, response

    code, mission = call('mission', ['mission', 'show', work_id])
    assert code == 0, mission
    if mission['paused']:
        resume('mission', 'wasm-mission-resume')
    if show('planning-state')['planning'].get('paused'):
        resume('planning', 'wasm-planning-resume')

    results = {}
    for case, task_id, expected_exit in [('nominal', 'task', 0), ('refused', 'task-2', 1)]:
        before = show(case + '-before')
        request = dict(schema_version=1, event_id='wasm-control-' + case,
                       expected_revision=before['revision'], task_id=task_id)
        code, result = call(case + '-validate', ['task', 'validate', work_id], request)
        if expected_exit == 0:
            assert code == 0 and result['controls_passed'] and not result['task_accepted'], result
        else:
            assert code != 0 and 'task-validation-controls-failed' in str(result), result
        after = show(case + '-after')
        original, current = (next(t for t in view['tasks'] if t['id'] == task_id)
                             for view in (before, after))
        receipt = current['automatic_validation']
        run = receipt['controls'][0]
        assert run['executed'] and run['exit_code'] == expected_exit, run
        assert run['passed'] == (expected_exit == 0), run
        assert current['status'] == ('submitted' if expected_exit == 0 else 'blocked'), current['status']
        assert current['attempts'] == original['attempts']
        assert [t for t in before['tasks'] if t['id'] != task_id] == [
            t for t in after['tasks'] if t['id'] != task_id
        ]
        results[case] = dict(state=receipt['state'], status=current['status'], control=run)
        print('WASMTIME_NATIVE_' + case.upper() + '_PASS', flush=True)
    return results


def main():
    """Bind the qualified engine, profile receipt and control to both cases.

    Preserve their identities through the run. A changed input refuses before
    a PASS receipt is written. This exercises an isolated graph and accepts
    no task or deployment.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('binary', 'profile', 'control', 'output'):
        parser.add_argument('--' + name, required=True, type=Path)
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(mode=0o700)
    binary, profile, control = (
        args.binary.resolve(), args.profile.resolve(), args.control.resolve()
    )
    binary_sha = digest(binary.read_bytes())
    profile_bytes = profile.read_bytes()
    profile_sha = digest(profile_bytes)
    qualified = json.loads(profile_bytes)
    if (
        qualified.get('status') != 'VERIFIED_DEFAULT_NATIVE_PROFILE'
        or qualified.get('no_fixture_feature') is not True
        or qualified.get('sha256') != binary_sha
    ):
        raise ValueError('managed-wasm-engine-profile-mismatch')
    control_sha = digest(control.read_bytes())
    publish(out / 'inputs.json', dict(
        swarm_sha256=binary_sha,
        profile_sha256=profile_sha,
        control_sha256=control_sha,
        module_sha256=digest(MODULE),
    ))
    # The fixture authorizes the basename by the normal settings operation.
    # Use an owned local executable directory, never a path on removable media.
    from fixture_area import fixture_root
    tools = fixture_root('wasm-control-tools-')
    program = tools / 'swarm-wasm-validation'
    shutil.copyfile(control, program)
    program.chmod(0o700)
    if digest(program.read_bytes()) != control_sha:
        raise ValueError('managed-wasm-control-copy-mismatch')
    original_path = os.environ.get('PATH')
    os.environ['PATH'] = str(tools) + os.pathsep + (original_path or os.defpath)
    try:
        input_files = input_file_scenario(program, tools)
        settings = dict(validation_allowed_programs=[
            'cargo', 'git', 'go', 'node', 'npm', 'pytest', 'python', 'python3', 'rustc',
            'swarm-wasm-validation',
        ])
        results = scenario(binary, profile, out / 'managed', settings)
        if (
            digest(binary.read_bytes()) != binary_sha
            or digest(profile.read_bytes()) != profile_sha
            or digest(control.read_bytes()) != control_sha
            or digest(program.read_bytes()) != control_sha
        ):
            raise ValueError('managed-wasm-input-changed')
        publish(out / 'result.json', dict(
            status='PASS', **results, accepted_task=False,
            swarm_sha256=binary_sha, profile_sha256=profile_sha,
            control_sha256=control_sha, module_sha256=digest(MODULE),
        ))
    finally:
        if original_path is None:
            os.environ.pop('PATH', None)
        else:
            os.environ['PATH'] = original_path


if __name__ == '__main__':
    main()
