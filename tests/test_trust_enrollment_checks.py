"""Regression examples for the exact enrollment test oracle. No Cargo invocation."""
import unittest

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

    def test_old_substring_counterexample(self):
        text = transcript('authority')
        self.assertIn('3 passed; 0 failed', text)
        with self.assertRaises(ValueError):
            verify('web', 0, text)


if __name__ == '__main__':
    unittest.main()
