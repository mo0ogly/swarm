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

    def test_changed_since_and_all_modes_reject_new_untracked_and_invalid_refs(self):
        area = fixture_area()
        with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-batch-') as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            subprocess.run(['git', 'config', 'user.name', 'Test'], cwd=root, check=True)
            subprocess.run(['git', 'config', 'user.email', 'test@example.invalid'], cwd=root, check=True)
            recipes_dir = root / 'tools/verification/recipes'
            recipes_dir.mkdir(parents=True)
            # Pre-existing legacy non-portable recipe committed in base.
            legacy = recipes_dir / 'legacy-nonportable.json'
            legacy.write_text(json.dumps({
                'schema_version': 1,
                'id': 'legacy-nonportable',
                'inputs': ['local.json'],
                'environment': {},
                'steps': [{'id': 's', 'command': ['cargo', 'test'], 'expected_exit': 0, 'required_stdout': ['ok'], 'required_stderr': []}],
            }), encoding='utf-8')
            subprocess.run(['git', 'add', str(legacy)], cwd=root, check=True)
            subprocess.run(['git', 'commit', '-q', '-m', 'base'], cwd=root, check=True)
            base_sha = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()

            # --all fails because legacy-nonportable is non-portable.
            all_bad = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--all'],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(all_bad.returncode, 2)
            self.assertIn('legacy-nonportable.json', json.loads(all_bad.stdout)['cause'])

            # --changed-since base_sha with zero changed recipes passes.
            zero = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--changed-since', base_sha],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(zero.returncode, 0, zero.stdout + zero.stderr)
            self.assertEqual(json.loads(zero.stdout)['recipes_checked'], 0)

            # Invalid base ref MUST refuse (never silent empty PASS).
            bad_ref = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--changed-since', 'nonexistent-ref-000'],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(bad_ref.returncode, 2)
            self.assertIn('recipe-portability-invalid-base-ref', json.loads(bad_ref.stdout)['cause'])

            # Adding a new portable recipe passes --changed-since even while legacy exists.
            added_good = recipes_dir / 'new-portable.json'
            added_good.write_text(json.dumps({
                'schema_version': 1,
                'id': 'new-portable',
                'inputs': ['src/*.rs'],
                'environment': {},
                'steps': [{'id': 's', 'command': ['cargo', 'test'], 'expected_exit': 0, 'required_stdout': ['ok'], 'required_stderr': []}],
            }), encoding='utf-8')
            subprocess.run(['git', 'add', str(added_good)], cwd=root, check=True)
            subprocess.run(['git', 'commit', '-q', '-m', 'add portable'], cwd=root, check=True)
            ok_changed = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--changed-since', base_sha],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(ok_changed.returncode, 0, ok_changed.stdout + ok_changed.stderr)
            payload = json.loads(ok_changed.stdout)
            self.assertEqual(payload['recipes_checked'], 1)
            self.assertEqual(payload['recipes'], ['new-portable'])

            # Adding a new non-portable recipe fails --changed-since.
            added_bad = recipes_dir / 'new-broken.json'
            added_bad.write_text(json.dumps({
                'schema_version': 1,
                'id': 'new-broken',
                'inputs': ['local.json'],
                'environment': {},
                'steps': [{'id': 's', 'command': ['cargo', 'test'], 'expected_exit': 0, 'required_stdout': ['ok'], 'required_stderr': []}],
            }), encoding='utf-8')
            subprocess.run(['git', 'add', str(added_bad)], cwd=root, check=True)
            subprocess.run(['git', 'commit', '-q', '-m', 'add broken'], cwd=root, check=True)
            fail_changed = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--changed-since', base_sha],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(fail_changed.returncode, 2)
            self.assertIn('new-broken.json', json.loads(fail_changed.stdout)['cause'])

            # Renaming a pre-existing legacy non-portable recipe MUST also be caught (ACMR).
            subprocess.run(['git', 'rm', '-q', str(added_bad)], cwd=root, check=True)
            renamed = recipes_dir / 'legacy-renamed.json'
            subprocess.run(['git', 'mv', str(legacy), str(renamed)], cwd=root, check=True)
            subprocess.run(['git', 'commit', '-q', '-m', 'rename legacy'], cwd=root, check=True)
            fail_renamed = subprocess.run(
                [sys.executable, '-B', str(Path(__file__).resolve().parent / 'recipe.py'),
                 'check-portability', '--root', str(root), '--changed-since', base_sha],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(fail_renamed.returncode, 2)
            self.assertIn('legacy-renamed.json', json.loads(fail_renamed.stdout)['cause'])

            # Tracked symlink escaping root MUST refuse containment check.
            with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-outside-') as outside_raw:
                outside_file = Path(outside_raw).resolve() / 'secret.txt'
                outside_file.write_text('outside\n', encoding='utf-8')
                escape_link = root / 'src/escape.rs'
                escape_link.symlink_to(outside_file)
                subprocess.run(['git', 'add', str(escape_link)], cwd=root, check=True)
                escape_recipe = root / 'escape.json'
                escape_recipe.write_text(json.dumps({
                    'schema_version': 1,
                    'id': 'escape-symlink',
                    'inputs': ['src/escape.rs'],
                    'environment': {},
                    'steps': [{'id': 's', 'command': ['cargo', 'test'], 'expected_exit': 0, 'required_stdout': ['ok'], 'required_stderr': []}],
                }), encoding='utf-8')
                with self.assertRaisesRegex(ValueError, 'untracked-or-empty-inputs=src/escape.rs'):
                    recipe.check_portability(root, escape_recipe)

    def test_refuses_hardcoded_workstation_temp_paths_and_parent_escapes(self):
        area = fixture_area()
        with tempfile.TemporaryDirectory(dir=area, prefix='recipe-port-leak-') as raw:
            root = Path(raw).resolve()
            _init_repo(root)
            cases = [
                (
                    'home-cmd',
                    {'command': ['python3', '/home/alice/local.py'], 'environment': {}},
                    r'machine-local-paths=s:/home/alice/local.py',
                ),
                (
                    'media-flag',
                    {'command': ['cargo', 'test', '--target-dir=/run/media/alice/DISK/cargo'], 'environment': {}},
                    r'machine-local-paths=s:--target-dir=/run/media/alice/DISK/cargo',
                ),
                (
                    'tmp-env',
                    {'command': ['cargo', 'test'], 'environment': {'TMPDIR': '/tmp/swarm-bad'}},
                    r'machine-local-paths=env:TMPDIR',
                ),
                (
                    'root-escape',
                    {'command': ['python3', '{root}/../outside.py'], 'environment': {}},
                    r'machine-local-paths=s:\{root\}/\.\./outside\.py',
                ),
                (
                    'rel-escape',
                    {'command': ['python3', '../outside.py'], 'environment': {}},
                    r'machine-local-paths=s:\.\./outside\.py',
                ),
                (
                    'flag-escape',
                    {'command': ['cargo', 'test', '--manifest-path=../outside/Cargo.toml'], 'environment': {}},
                    r'machine-local-paths=s:--manifest-path=\.\./outside/Cargo\.toml',
                ),
                (
                    'flag-root-escape',
                    {'command': ['cargo', 'test', '--manifest-path={root}/../outside/Cargo.toml'], 'environment': {}},
                    r'machine-local-paths=s:--manifest-path=\{root\}/\.\./outside/Cargo\.toml',
                ),
                (
                    'env-escape',
                    {'command': ['cargo', 'test'], 'environment': {'CARGO_TARGET_DIR': '{root}/../outside'}},
                    r'machine-local-paths=env:CARGO_TARGET_DIR',
                ),
                (
                    'tilde-home',
                    {'command': ['python3', '~/local.py'], 'environment': {}},
                    r'machine-local-paths=s:~/local\.py',
                ),
            ]
            for name, cfg, pattern in cases:
                manifest = root / f'{name}.json'
                manifest.write_text(json.dumps({
                    'schema_version': 1,
                    'id': name,
                    'inputs': ['src/*.rs'],
                    'environment': cfg['environment'],
                    'steps': [{
                        'id': 's',
                        'command': cfg['command'],
                        'expected_exit': 0,
                        'required_stdout': ['ok'],
                        'required_stderr': [],
                    }],
                }), encoding='utf-8')
                with self.assertRaisesRegex(ValueError, pattern, msg=name):
                    recipe.check_portability(root, manifest)

            # Benign git ranges (a..b) and {output} placeholders MUST stay accepted.
            benign = root / 'benign.json'
            benign.write_text(json.dumps({
                'schema_version': 1,
                'id': 'benign-range',
                'inputs': ['src/*.rs'],
                'environment': {'CARGO_TERM_COLOR': 'never'},
                'steps': [{
                    'id': 's',
                    'command': ['git', 'diff', 'HEAD~1..HEAD', '--output={output}/diff.txt'],
                    'expected_exit': 0,
                    'required_stdout': ['ok'],
                    'required_stderr': [],
                }],
            }), encoding='utf-8')
            self.assertEqual(recipe.check_portability(root, benign)['status'], 'PASS')


if __name__ == '__main__':
    unittest.main()
