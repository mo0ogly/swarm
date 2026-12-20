"""Regression controls for the per-entry BIBA acceptance runner.

Pure functions and mocked Git observations: no subprocess or file writes. The
cases keep the two defects found by the review of the first runner: a Cargo
failure hidden behind green named tests, and a homonym credited to the
expected test.
"""
import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

SOURCE = Path(__file__).with_name('biba_recette.py')
spec = importlib.util.spec_from_file_location('biba_recette', SOURCE)
recette = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recette)

KEY = ('rust/Cargo.toml', 'swarm-engine', 'lib')
ROW = {'position': 1, 'key': 'E1', 'id': 'biba-1',
       'cargo': [{'manifest': KEY[0], 'package': KEY[1], 'target': KEY[2], 'tests': ['a::tests::guard']}]}


N = 'a::tests::guard'
TOTAL_ONE = 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n'


class ParseTests(unittest.TestCase):
    """Attribution of libtest lines to requested full paths."""

    def test_witness_full_path_is_credited(self):
        """A valid adjacent line with the same preconditions as the fault cases passes."""
        self.assertEqual(recette.parse_log(f'test {N} ... ok\n' + TOTAL_ONE, {N}, 0), ({N: 'ok'}, set()))

    def test_homonym_in_another_module_is_not_credited(self):
        """Only the full path counts; the last segment alone proves nothing."""
        self.assertEqual(recette.parse_log('test b::tests::guard ... ok\n' + TOTAL_ONE, {N}, 0)[0], {})

    def test_failure_wins_over_pass(self):
        """A repeated name keeps its failure."""
        log = f'test {N} ... ok\ntest {N} ... FAILED\ntest {N} ... ok\n'
        self.assertEqual(recette.parse_log(log, {N}, 101)[0], {N: 'FAILED'})

    def test_ignored_line_with_its_reason_is_credited_as_ignored(self):
        """libtest appends the ignore reason after the outcome."""
        log = (f'test {N} ... ignored, requires explicit retained native source fixture\n'
               'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 9 filtered out\n')
        self.assertEqual(recette.parse_log(log, {N}, 0), ({N: 'ignored'}, set()))

    def test_ordinary_line_never_produces_a_pass(self):
        """`setup ok` after an announced test is foreign output, not a verdict (second review)."""
        log = f'test {N} ... \nsetup ok\n'
        self.assertEqual(recette.parse_log(log, {N}, 0), ({}, set()))
        self.assertEqual(recette.parse_log(log, {N}, 101), ({}, set()))

    def test_separated_outcome_is_reconciled_by_exit_code_and_totals(self):
        """Foreign output between name and outcome (pass 4, T3.05): totals decide."""
        log = f'test {N} ... q03-receiver-returned: verify the receiver outcomeok\n' + TOTAL_ONE
        self.assertEqual(recette.parse_log(log, {N}, 0), ({N: 'ok'}, {N}))

    def test_reconciliation_is_refused_when_totals_do_not_match(self):
        """A total that does not account for exactly the requested names credits nothing."""
        log = f'test {N} ... noise\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n'
        self.assertEqual(recette.parse_log(log, {N}, 0), ({}, set()))
        two = f'test {N} ... noise\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n'
        self.assertEqual(recette.parse_log(two, {N}, 0), ({}, set()))

    def test_reconciliation_is_refused_on_cargo_failure(self):
        """A non-zero exit never reconciles an announced test."""
        self.assertEqual(recette.parse_log(f'test {N} ... noise\n' + TOTAL_ONE, {N}, 101), ({}, set()))

    def test_failures_list_names_a_failed_test_without_adjacent_outcome(self):
        """The libtest failures list is an unambiguous identity."""
        log = (f'test {N} ... noise\nFAILED\n\nfailures:\n\n---- {N} stdout ----\npanic\n\nfailures:\n    {N}\n\n'
               'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 9 filtered out\n')
        self.assertEqual(recette.parse_log(log, {N}, 101), ({N: 'FAILED'}, set()))


class SourceTests(unittest.TestCase):
    """Which working-tree states forbid binding a verdict to HEAD."""

    def test_witness_clean_tree_with_foreign_notes_does_not_block(self):
        """Untracked non-source files remain visible without blocking."""
        status = bytes(1).join((b"?? handoff.md", b"?? deploy/build.json", b""))
        self.assertEqual(recette.source_changes(status), ([], ["deploy/build.json", "handoff.md"]))

    def test_modified_tracked_file_blocks(self):
        """A tracked rename consumes both raw paths and remains blocking."""
        status = bytes(1).join((b"R  new.rs", b"old.rs", b"?? notes.md", b""))
        self.assertEqual(recette.source_changes(status), (["R  new.rs <- old.rs"], ["notes.md"]))

    def test_untracked_rust_or_cargo_file_blocks(self):
        """Raw tab or newline in a path never hides its source suffix."""
        status = bytes(1).join((b"?? rust/with"+bytes([9])+b"tab.rs", b"?? rust/Cargo.lock", b""))
        blocking, other = recette.source_changes(status)
        self.assertEqual(blocking, ["?? rust/with"+chr(9)+"tab.rs", "?? rust/Cargo.lock"])
        self.assertEqual(other, [])

    def test_git_failure_refuses_source_state(self):
        """A failed status cannot be mistaken for an empty working tree."""
        with patch.object(recette.subprocess, "run", return_value=subprocess.CompletedProcess([], 128, stdout=b"", stderr=b"denied")):
            with self.assertRaises(SystemExit) as stopped:
                recette.source_state(".", "base")
        self.assertEqual(stopped.exception.code, 2)

    def test_only_ancestry_exit_one_is_a_valid_negative(self):
        """A valid non-ancestor verdict remains distinct from Git failure."""
        good = [subprocess.CompletedProcess([], 0, stdout=data) for data in (b"", b"head", b"tree")]
        with patch.object(recette.subprocess, "run", side_effect=[*good, subprocess.CompletedProcess([], 1)]):
            self.assertFalse(recette.source_state(".", "base")["base_is_ancestor"])
        with patch.object(recette.subprocess, "run", side_effect=[*good, subprocess.CompletedProcess([], 128)]):
            with self.assertRaises(SystemExit):
                recette.source_state(".", "base")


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


    def test_example_uses_cargo_example_and_exact_names(self):
        key = ("rust/Cargo.toml", "swarm-protection-contract", "example:paea_json_conformance")
        name = "tests::bundled_vectors_report_seventy_checks"
        command = recette.command_for(key, {name}, False, False)
        self.assertEqual(command[command.index("-p") + 2:],
                         ["--example", "paea_json_conformance", "--", "--exact", name])

    def test_legacy_targets_keep_their_shape(self):
        for target, expected in (("lib", ["--lib"]), ("bins", ["--bins"]),
                                 ("a_fixture", ["--test", "a_fixture"])):
            with self.subTest(target=target):
                argv = recette.command_for((KEY[0], KEY[1], target), {N}, False, False)
                self.assertEqual(argv[argv.index("-p") + 2:argv.index("--")], expected)


if __name__ == '__main__':
    unittest.main()
