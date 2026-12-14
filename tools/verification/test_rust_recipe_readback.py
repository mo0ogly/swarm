"""Isolated output-contract checks. Never start a compiler, client or agent."""
import unittest
from rust_recipe_readback import check_tests


class Readback(unittest.TestCase):
    """Use a positive receipt before each change to its names, count or completion."""

    def setUp(self):
        self.step = dict(expected_exit=0, required_stdout=[
            "running 2 tests", "2 passed; 0 failed", "first", "second"])
        self.original = (b"running 2 tests\ntest current::first ... ok\n"
                         b"test current::second ... ok\n"
                         b"test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured\n")
        self.assertEqual(check_tests(self.step, self.original), 2)

    def test_substring_is_not_the_named_case(self):
        changed = self.original.replace(b"::first", b"::first_other")
        self.assertIn(b"first", changed)
        with self.assertRaisesRegex(ValueError, "test-name-mismatch"):
            check_tests(self.step, changed)

    def test_duplicate_is_not_a_second_case(self):
        with self.assertRaisesRegex(ValueError, "test-summary-mismatch"):
            check_tests(self.step, self.original.replace(b"::second", b"::first"))

    def test_partial_run_has_no_receipt(self):
        with self.assertRaisesRegex(ValueError, "test-summary-mismatch"):
            check_tests(self.step, self.original.split(b"test result:")[0])

    def test_extra_summary_prevents_acceptance(self):
        with self.assertRaisesRegex(ValueError, "test-summary-mismatch"):
            check_tests(self.step, self.original + b"test result: FAILED\n")

    def test_wrong_declared_count_refuses(self):
        self.step["required_stdout"][0] = "running 3 tests"
        with self.assertRaisesRegex(ValueError, "invalid-test-contract"):
            check_tests(self.step, self.original)


if __name__ == "__main__":
    unittest.main()
