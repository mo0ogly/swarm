#!/usr/bin/env python3
"""Unit tests for recipe.check_portability against tracked and untracked files."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tests'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from fixture_area import fixture_area
import recipe


def _init_repo(root: Path):
    subprocess.run(['git', 'init', '-q'], cwd=root, check=True)
    (root / 'src').mkdir()
    (root / 'src/app.rs').write_text('fn main() {}\n', encoding='utf-8')
    (root / 'tools').mkdir()
    (root / 'tools/tracked_script.py').write_text('print("ok")\n', encoding='utf-8')
    (root / 'tools/local_only.py').write_text('print("local")\n', encoding='utf-8')
    (root / 'local.json').write_text('{}\n', encoding='utf-8')
    subprocess.run(['git', 'add', 'src/app.rs', 'tools/tracked_script.py'], cwd=root, check=True)


class RecipePortabilityTests(unittest.TestCase):
    """Verify check_portability accepts tracked manifests and refuses untracked deps."""

    def test_accepts_portable_recipe_including_root_placeholder_and_dot_slash(self):
        area = fixture_area()
        with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-ok-') as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            manifest = root / 'portable.json'
            manifest.write_text(json.dumps({
                'schema_version': 1,
                'id': 'portable-sample',
                'inputs': ['src/*.rs', 'tools/tracked_script.py'],
                'environment': {},
                'steps': [
                    {
                        'id': 'cargo-unit',
                        'command': ['cargo', 'test'],
                        'expected_exit': 0,
                        'required_stdout': ['ok'],
                        'required_stderr': [],
                    },
                    {
                        'id': 'root-placeholder',
                        'command': ['python3', '-B', '{root}/tools/tracked_script.py'],
                        'expected_exit': 0,
                        'required_stdout': ['ok'],
                        'required_stderr': [],
                    },
                    {
                        'id': 'dot-slash',
                        'command': ['python3', '-B', './tools/tracked_script.py'],
                        'expected_exit': 0,
                        'required_stdout': ['ok'],
                        'required_stderr': [],
                    },
                ],
            }), encoding='utf-8')
            result = recipe.check_portability(root, manifest)
            self.assertEqual(result['status'], 'PASS')
            self.assertEqual(result['inputs_checked'], 2)
            self.assertEqual(result['steps_checked'], 3)

    def test_refuses_untracked_input_and_untracked_command_script(self):
        area = fixture_area()
        with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-bad-') as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            bad_input = root / 'bad-input.json'
            bad_input.write_text(json.dumps({
                'schema_version': 1,
                'id': 'bad-input',
                'inputs': ['src/*.rs', 'local.json'],
                'environment': {},
                'steps': [{
                    'id': 'unit',
                    'command': ['cargo', 'test'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'untracked-or-empty-inputs=local.json'):
                recipe.check_portability(root, bad_input)

            bad_cmd = root / 'bad-cmd.json'
            bad_cmd.write_text(json.dumps({
                'schema_version': 1,
                'id': 'bad-cmd',
                'inputs': ['src/*.rs'],
                'environment': {},
                'steps': [{
                    'id': 'unit',
                    'command': ['python3', '-B', '{root}/tools/local_only.py'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            with self.assertRaisesRegex(ValueError, r'untracked-command-scripts=unit:\{root\}/tools/local_only.py'):
                recipe.check_portability(root, bad_cmd)

    def test_cli_exits_zero_on_portable_and_two_on_untracked(self):
        area = fixture_area()
        with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-cli-') as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            good = root / 'good.json'
            good.write_text(json.dumps({
                'schema_version': 1,
                'id': 'cli-good',
                'inputs': ['src/*.rs'],
                'environment': {},
                'steps': [{
                    'id': 'unit',
                    'command': ['cargo', 'test'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            ok = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--recipe', str(good)],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)
            self.assertEqual(json.loads(ok.stdout)['status'], 'PASS')

            bad = root / 'bad.json'
            bad.write_text(json.dumps({
                'schema_version': 1,
                'id': 'cli-bad',
                'inputs': ['local.json'],
                'environment': {},
                'steps': [{
                    'id': 'unit',
                    'command': ['cargo', 'test'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            refused = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--recipe', str(bad)],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(refused.returncode, 2, refused.stdout + refused.stderr)
            self.assertEqual(json.loads(refused.stdout)['status'], 'REFUSED')


if __name__ == '__main__':
    unittest.main()
