"""Refusal guards for SDK build records; no Cargo, Root or provider execution."""
import copy
import json
from pathlib import Path
import sys
import tempfile
from fixture_area import fixture_area
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools/verification'))
import verify_sdk_example as example


class InvocationTests(unittest.TestCase):
    """A valid invocation reaches source validation; faults stop before it."""

    def test_invocation_refusal_and_same_input_recovery(self):
        """Assert args, wrapper and profile faults against a valid-shape witness.

        The witness deliberately lacks a source snapshot and must reach that
        exact boundary, not PASS. This checks record validation only; actual
        SDK feature/source qualification remains a separate retained build.
        """
        with tempfile.TemporaryDirectory(prefix='sdk-invocation-', dir=fixture_area()) as directory:
            root = Path(directory)
            keys = ['RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTC_WRAPPER',
                    'RUSTC_WORKSPACE_WRAPPER', 'CARGO_BUILD_TARGET', 'RUSTUP_TOOLCHAIN', 'CARGO_HOME']
            valid = dict(argv=['cargo', 'build', '--manifest-path', str(root / 'rust/Cargo.toml'),
                              '--offline', '--locked', '-p', 'swarm-cli', '--example', 'worker',
                              '--message-format=json'], cwd=str(root),
                         ambient_override_presence={key: False for key in keys},
                         profile_environment=dict(CARGO_PROFILE_DEV_DEBUG='0',
                                                  CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0'))
            record = root / 'invocation.json'

            def attempt(data, name, expected=None):
                """Use fresh output; preserve each refused qualification locally."""
                record.write_text(json.dumps(data))
                if expected:
                    with self.assertRaisesRegex(ValueError, expected):
                        example.qualify(root, root / 'cargo', root, 'worker', root / name, record)
                else:
                    with self.assertRaises(FileNotFoundError) as failure:
                        example.qualify(root, root / 'cargo', root, 'worker', root / name, record)
                    self.assertEqual(Path(failure.exception.filename), root / 'sdk-source-snapshot.json')

            attempt(valid, 'witness')
            invalid = copy.deepcopy(valid)
            invalid['argv'].append('--all-features')
            attempt(invalid, 'arguments', 'example-invocation-arguments')
            invalid = copy.deepcopy(valid)
            invalid['ambient_override_presence']['RUSTC_WRAPPER'] = True
            attempt(invalid, 'wrapper', 'example-ambient-compiler-override')
            invalid = copy.deepcopy(valid)
            invalid['profile_environment']['CARGO_INCREMENTAL'] = '1'
            attempt(invalid, 'profile', 'example-profile-environment')
            external=copy.deepcopy(valid)
            external['ambient_override_presence']['CARGO_HOME']=True
            mount=root/'mount'
            external['storage_admission']={'mode':'registered-external','held_directory_fds':True,
                                           'mount':{'target':str(mount),'uuid':'fixture'},'anchor_device':1}
            external['cargo_home_admission']={'path':str(mount/'cache'),'mountpoint':str(mount),'uuid':'fixture',
                                              'device':1,'inode':2,'config_absent':['config','config.toml'],
                                              'ancestor_config_directories':[str(parent/'.cargo') for parent in root.parents]}
            attempt(external,'external-witness')
            altered=copy.deepcopy(external);altered['cargo_home_admission']['uuid']='wrong'
            attempt(altered,'external-wrong-uuid','example-ambient-compiler-override')
            attempt(external,'external-recovery')
            attempt(valid, 'recovery')
            # After snapshot admission, a matching home reaches Cargo-log reading.
            (root/'sdk-source-snapshot.json').write_text(json.dumps({'snapshot':str(root)}))
            (root/'result.json').write_text(json.dumps({'cargo_home_admission':external['cargo_home_admission']}))
            def identity_attempt(data,name,expected=None):
                record.write_text(json.dumps(data))
                if expected:
                    with self.assertRaisesRegex(ValueError,expected):
                        example.qualify(root,root/'cargo',root,'worker',root/name,record)
                else:
                    with self.assertRaises(FileNotFoundError) as failure:
                        example.qualify(root,root/'cargo',root,'worker',root/name,record)
                    self.assertEqual(Path(failure.exception.filename),root/'cargo')
            identity_attempt(external,'matching-cache')
            altered=copy.deepcopy(external);altered['cargo_home_admission']['inode']=3
            identity_attempt(altered,'different-cache','example-cargo-home-differs-from-normal')
            identity_attempt(valid,'missing-cache','example-cargo-home-differs-from-normal')
            identity_attempt(external,'cache-recovered')
            (root/'result.json').write_text('{}')
            identity_attempt(valid,'legacy-cache')


if __name__ == '__main__':
    unittest.main()
