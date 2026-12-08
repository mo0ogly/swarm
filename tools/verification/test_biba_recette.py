"""Regression controls for the per-entry BIBA acceptance runner.

Pure functions only: no Cargo process is started and no file is written. The
cases keep the two defects found by the review of the first runner: a Cargo
failure hidden behind green named tests, and a homonym credited to the
expected test.
"""
import importlib.util
from pathlib import Path
import unittest

SOURCE = Path(__file__).with_name('biba_recette.py')
spec = importlib.util.spec_from_file_location('biba_recette', SOURCE)
recette = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recette)

KEY = ('rust/Cargo.toml', 'swarm-engine', 'lib')
ROW = {'position': 1, 'key': 'E1', 'id': 'biba-1',
       'cargo': [{'manifest': KEY[0], 'package': KEY[1], 'target': KEY[2], 'tests': ['a::tests::guard']}]}


class ParseTests(unittest.TestCase):
    """Attribution of libtest lines to requested full paths."""

    def test_witness_full_path_is_credited(self):
        """A valid line with the same preconditions as the fault cases passes."""
        self.assertEqual(recette.parse_log('test a::tests::guard ... ok\n', {'a::tests::guard'}),
                         {'a::tests::guard': 'ok'})

    def test_homonym_in_another_module_is_not_credited(self):
        """Only the full path counts; the last segment alone proves nothing."""
        self.assertEqual(recette.parse_log('test b::tests::guard ... ok\n', {'a::tests::guard'}), {})

    def test_failure_wins_over_pass(self):
        """A repeated name keeps its failure."""
        log = 'test a::tests::guard ... ok\ntest a::tests::guard ... FAILED\ntest a::tests::guard ... ok\n'
        self.assertEqual(recette.parse_log(log, {'a::tests::guard'}), {'a::tests::guard': 'FAILED'})

    def test_outcome_on_a_later_line_is_attached(self):
        """A test printing on stdout reports its outcome on a following line."""
        log = 'noise test a::tests::guard ... child output\nok\n'
        self.assertEqual(recette.parse_log(log, {'a::tests::guard'}), {'a::tests::guard': 'ok'})


    def test_outcome_after_foreign_output_on_the_same_line_is_attached(self):
        """Another thread may print between the name and the outcome (pass 4, T3.05)."""
        log = 'test a::tests::guard ... q03-receiver-returned: verify the receiver outcomeok\n'
        self.assertEqual(recette.parse_log(log, {'a::tests::guard'}), {'a::tests::guard': 'ok'})


class VerdictTests(unittest.TestCase):
    """Entry verdicts and overall failure flag."""

    def test_witness_green_target_passes(self):
        """Exit 0 and a passed named test give a passed entry."""
        report, bad = recette.verdicts([ROW], {(KEY, 'a::tests::guard'): 'ok'}, {KEY: 0})
        self.assertEqual((report[0]['verdict'], bad), ('passed', False))

    def test_cargo_failure_behind_green_named_tests_is_a_target_error(self):
        """A non-zero Cargo exit is never hidden by green named tests."""
        report, bad = recette.verdicts([ROW], {(KEY, 'a::tests::guard'): 'ok'}, {KEY: 101})
        self.assertEqual((report[0]['verdict'], report[0]['target_errors'], bad),
                         ('target-error', ['/'.join(KEY)], True))

    def test_named_failure_explains_the_exit_for_other_entries(self):
        """An entry whose own tests passed keeps its verdict; the run still fails."""
        other = {'position': 2, 'key': 'E2', 'id': 'biba-2',
                 'cargo': [{'manifest': KEY[0], 'package': KEY[1], 'target': KEY[2], 'tests': ['a::tests::other']}]}
        observed = {(KEY, 'a::tests::guard'): 'ok', (KEY, 'a::tests::other'): 'FAILED'}
        report, bad = recette.verdicts([ROW, other], observed, {KEY: 101})
        self.assertEqual(([e['verdict'] for e in report], bad), (['passed', 'failed'], True))

    def test_unobserved_test_fails_the_entry(self):
        """A requested test absent from the log is a failure, not a pass."""
        report, bad = recette.verdicts([ROW], {}, {KEY: 0})
        self.assertEqual((report[0]['verdict'], bad), ('failed', True))


class CommandTests(unittest.TestCase):
    """Selection and serial execution are visible on the command line."""

    def test_exact_selection_is_always_requested(self):
        """Partial filtering would run and hide unrelated tests."""
        command = recette.command_for(KEY, {'a::tests::guard'}, False, False)
        self.assertIn('--exact', command)
        self.assertNotIn('--test-threads=1', command)

    def test_serial_target_runs_single_threaded(self):
        """Targets sharing one retained fixture never run their tests together."""
        command = recette.command_for(KEY, {'a::tests::guard'}, True, True)
        self.assertEqual(command[command.index('--') + 1:],
                         ['--exact', '--include-ignored', '--test-threads=1', 'a::tests::guard'])


if __name__ == '__main__':
    unittest.main()
