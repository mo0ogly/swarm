#!/usr/bin/env python3
"""Exercise real enrollment transports on isolated Linux fixtures.

Require an explicit evidence destination and external build environment.
Browser credentials travel through stdin. The source snapshot supplements
compiler provenance and grants no installation or independent acceptance.
"""
import argparse
import hashlib
import json
import os
import subprocess
import tempfile
from pathlib import Path

from trust_enrollment_checks import ROOT, command, verify
from trust_enrollment_recipe import admission


def snapshot():
    """Hash declared recipe inputs before and after the steps. Propagate read errors."""
    recipe = ROOT / 'tools/verification/recipes/trust-enrollment-transport-rust.json'
    patterns = json.loads(recipe.read_bytes())['inputs']
    return {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest()
            for pattern in patterns for p in ROOT.glob(pattern) if p.is_file()}


def main():
    """Retain fresh per-target streams, fail on drift or a missing browser verdict."""
    parser = argparse.ArgumentParser(description=__doc__)
    destination = parser.add_mutually_exclusive_group()
    destination.add_argument('--output', type=Path)
    destination.add_argument('--output-parent', type=Path)
    args = parser.parse_args()
    parent = args.output.parent if args.output else (
        args.output_parent or os.environ.get('SWARM_ENROLLMENT_OUTPUT'))
    if not parent:
        parser.error('set SWARM_ENROLLMENT_OUTPUT or provide an explicit destination')
    with admission(parent):
        if args.output:
            out = args.output
            out.mkdir(mode=0o700, exist_ok=False)
        else:
            out = Path(tempfile.mkdtemp(prefix='trust-transport-', dir=parent))
        run_transport(out)


def run_transport(out):
    """Run on a newly admitted directory. Preserve partial streams on any failure."""
    before = snapshot()
    env = dict(os.environ, CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0',
               CARGO_INCREMENTAL='0', SWARM_BIBA_BROWSER_OUTPUT=str(out / 'browser'))
    keys = ['web', 'call', 'cli', 'engine']
    commands = [command(key) for key in keys]
    (out / 'invocation.json').write_text(json.dumps({
        'commands': commands, 'sources_before': before, 'global_watchdog': None,
        'fixture_features': False}, indent=2) + '\n')
    results = []
    for index, (key, argv) in enumerate(zip(keys, commands)):
        stdout = out / f'{index}.stdout'
        print('RUN', key, out, flush=True)
        with stdout.open('xb') as stream, (out / f'{index}.stderr').open('xb') as err:
            code = subprocess.run(argv, cwd=ROOT, env=env, stdout=stream, stderr=err).returncode
        names = verify(key, code, stdout.read_text())
        results.append({'step': index, 'target': key, 'exit': code,
                        'expected_named_tests': len(names), 'observed_named_passes': len(names),
                        'names': names})
        print('ENROLLMENT_VERIFIED', key, len(names), flush=True)
    if snapshot() != before:
        raise ValueError('declared source changed')
    browser = json.loads((out / 'browser/result.json').read_bytes())
    if (browser['status'] != 'PASS' or not browser['checks'] or browser['errors']
            or browser['assertions'] != len(browser['checks']) or browser['intercepted'] is not False):
        raise ValueError('browser evidence incomplete')
    (out / 'result.json').write_text(json.dumps({
        'status': 'PASS', 'steps': results, 'browser_assertions': browser['assertions'],
        'sources_before_after': before, 'independent_acceptance': False}, indent=2) + '\n')
    print('TRANSPORT_PASS', flush=True)


if __name__ == '__main__':
    main()
