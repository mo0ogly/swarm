"""Regression examples for the exact enrollment test oracle. No Cargo invocation."""
import unittest
import re
from pathlib import Path

from trust_enrollment_checks import CASES, verify


def transcript(key):
    """Build a successful single-target libtest transcript from the reviewed names."""
    names = CASES[key]
    return ''.join(f'test {name} ... ok\n' for name in names) + (
        f'test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; '
        f'{int(key == "call")} filtered out; finished in 0.01s\n')


class EnrollmentChecks(unittest.TestCase):
    def test_exact_names_then_faults_then_recovery(self):
        for key, names in CASES.items():
            text = transcript(key)
            self.assertEqual(verify(key, 0, text), names)
            first = text.splitlines(keepends=True)[0]
            faults = [text.replace(first, ''), text + first, text + text,
                      text.replace(names[0], names[1]), text.replace(names[0], 'another'),
                      text.replace('... ok', '... ignored', 1), text.replace('0 failed', '1 failed'),
                      text.replace(f'{len(names)} passed', f'1{len(names)} passed'),
                      text.split('test result:')[0], '']
            if key != 'call':
                faults.append(text.replace('0 filtered out', '1 filtered out'))
            for index, bad in enumerate(faults):
                with self.subTest(key=key, fault=index), self.assertRaises(ValueError):
                    verify(key, 0, bad)
            with self.assertRaises(ValueError):
                verify(key, 1, text)
            self.assertEqual(verify(key, 0, text), names)

    def test_authority_default_profile(self):
        """Check the Linux default projection independently of the expected list."""
        root = Path(__file__).resolve().parents[1]
        src = (root / 'rust/crates/swarm-enrollment-authority/tests/authenticated_startup.rs').read_text()
        gated = re.findall(r'#\[cfg\(feature = "test-fixtures"\)\]\s*#\[test\]\s*fn (\w+)', src)
        self.assertCountEqual(gated, ['authenticated_startup_primary_business_refusal_and_actual_personal_close_fault_both_survive', 'personal_lifecycle_exact_pending_recovers_after_each_durable_phase', 'personal_lifecycle_consuming_close_keeps_actual_error_and_known_effect_on_reopen'])
        tests = re.findall(r'#\[test\]\s*fn (\w+)', src)
        self.assertCountEqual(CASES['authority'], [n for n in tests if n not in gated])

    def test_capability_requires_the_named_compile_failure(self):
        text = ('test src/control/trust_action.rs - control::trust_action::Identity (line 105) - compile fail ... ok\n'
                'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 0.01s')
        self.assertEqual(verify('capability', 0, text), ['trust_action::Identity'])
        for bad in [text.replace('1 passed', '11 passed'), text.replace('Identity', 'Request'),
                    text.replace(' - compile fail', ''),
                    text.replace('trust_action.rs', 'trust_actionXrs'),
                    'test trust_action::Identity ... ok\n' + text.split('\n')[1], text + '\n' + text]:
            with self.assertRaises(ValueError):
                verify('capability', 0, bad)

    def test_missing_target_fails_before_provisioning(self):
        """A missing target must fail before the potentially creating Cargo admission."""
        from unittest.mock import patch
        import os
        import trust_enrollment_recipe as runner
        target = runner.ROOT / 'tests' / 'trust_enrollment_checks.py' / 'impossible'
        with patch.dict(os.environ, CARGO_TARGET_DIR=str(target)), \
                patch.object(runner.build_storage, 'admitted') as provision:
            with self.assertRaisesRegex(ValueError, 'existing enrollment target required'):
                with runner.admission(runner.ROOT):
                    self.fail('unexpected admission')
            provision.assert_not_called()

    def test_old_substring_counterexample(self):
        text = 'test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'
        self.assertIn('3 passed; 0 failed', text)
        with self.assertRaises(ValueError):
            verify('web', 0, text)


if __name__ == '__main__':
    unittest.main()
