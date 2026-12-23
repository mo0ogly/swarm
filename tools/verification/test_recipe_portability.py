#!/usr/bin/env python3
"""Unit tests for recipe.check_portability against tracked and untracked files."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import recipe


def _init_repo(root: Path):
    subprocess.run(['git', 'init', '-q'], cwd=root, check=True)
    (root / 'src').mkdir()
    (root / 'src/app.rs').write_text('fn main() {}\n', encoding='utf-8')
    (root / 'tools').mkdir()
    (root / 'tools/local_only.py').write_text('print("local")\n', encoding='utf-8')
    (root / 'local.json').write_text('{}\n', encoding='utf-8')
    subprocess.run(['git', 'add', 'src/app.rs'], cwd=root, check=True)


class RecipePortabilityTests(unittest.TestCase):
    """Verify check_portability accepts tracked manifests and refuses untracked deps."""

    def test_accepts_portable_recipe_using_tracked_inputs_and_cargo(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            manifest = root / 'portable.json'
            manifest.write_text(json.dumps({
                'schema_version': 1,
                'id': 'portable-sample',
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
            result = recipe.check_portability(root, manifest)
            self.assertEqual(result['status'], 'PASS')
            self.assertEqual(result['inputs_checked'], 1)
            self.assertEqual(result['steps_checked'], 1)

    def test_refuses_untracked_input_and_untracked_command_script(self):
        with tempfile.TemporaryDirectory() as raw:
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
                    'command': ['python3', '-B', 'tools/local_only.py'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'untracked-command-scripts=unit:tools/local_only.py'):
                recipe.check_portability(root, bad_cmd)

    def test_cli_exits_zero_on_portable_and_two_on_untracked(self):
        with tempfile.TemporaryDirectory() as raw:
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
