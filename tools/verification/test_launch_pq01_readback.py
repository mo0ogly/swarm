"""In-memory checks for the dedicated launcher. No real mount, process or archive."""
import json
import unittest
from unittest.mock import patch

import launch_pq01_readback as launcher


class Launch(unittest.TestCase):
    """Keep admission and uncertain returns distinct from a qualified real run."""

    def test_refused_storage(self):
        """A syntactically valid request must stop before creation or process start."""
        args = ["--profile", launcher.review.READERS,
                str(launcher.review.EVIDENCE / "example"), "a"*64, "b"*32]
        with patch.object(launcher.review, "admission", side_effect=ValueError) as admit, \
             patch.object(launcher.os, "mkdir") as mkdir, \
             patch.object(launcher.os, "open") as opened, \
             patch.object(launcher.subprocess, "run") as run:
            self.assertEqual(launcher.main(args), 2)
            admit.assert_called_once_with(launcher.review.READERS)
            mkdir.assert_not_called()
            opened.assert_not_called()
            run.assert_not_called()

    def test_completed(self):
        """Only the independently pinned complete source-stable result is eligible."""
        record = dict(schema_version=1, recipe=launcher.review.READERS, status="PASS",
                      failure=None, source_stable=True, evidence_failures=[],
                      fixture_area_proof_required=True,
                      steps=[dict(id=key, exit=0, expected_exit=0)
                             for key in launcher.review.cases(launcher.review.READERS)])

        def check(value, pin=None, profile=launcher.review.READERS):
            """Supply immutable result bytes without opening an actual directory."""
            raw = json.dumps(value).encode()
            with patch.object(launcher.review.witness, "private"), \
                 patch.object(launcher.review, "read_file", return_value=(raw, None)):
                launcher.completed(7, pin or launcher.review.recipe.digest(raw), profile)

        failed = [dict(record["steps"][0], exit=1), *record["steps"][1:]]
        for change in (dict(status="FAIL"), dict(source_stable=False), dict(steps=failed),
                       dict(steps=[]), dict(evidence_failures=["lost"]), dict(schema_version=True)):
            check(record)
            with self.assertRaises(ValueError):
                check(dict(record, **change))
        check(record)
        with self.assertRaises(ValueError):
            check(record, "0"*64)
        with patch.dict(launcher.os.environ):
            launcher.os.environ.pop(launcher.review.desktop_capture.PQ01_HOST, None)
            targeted = dict(record, recipe=launcher.review.MEASURE,
                            steps=[dict(id="desktop-measure", exit=0, expected_exit=0)])
            for value, wrong in ((targeted, record), (record, targeted)):
                check(value, profile=value["recipe"])
                with self.assertRaises(ValueError):
                    check(wrong, profile=value["recipe"])
                with self.assertRaises(ValueError):
                    check(dict(value, steps=wrong["steps"]), profile=value["recipe"])

    def test_explicit_profile(self):
        """Neither entry point may discover the profile from evidence or inherit a waiver."""
        review = launcher.review
        args = [str(review.EVIDENCE / "example"), "a"*64, "b"*32]
        with patch.object(review, "admission") as admit, patch.dict(launcher.os.environ):
            launcher.os.environ.pop(review.desktop_capture.PQ01_HOST, None)
            self.assertEqual(review.arguments(["--profile", review.MEASURE, *args]),
                             (review.MEASURE, args))
            for prefix in ([], ["--profile", "auto"], ["--profile", "../measure"]):
                self.assertEqual(launcher.main(prefix + args), 2)
                with self.assertRaises(ValueError):
                    review.main(prefix + args[:2])
            launcher.os.environ[review.desktop_capture.PQ01_HOST] = "4294967296"
            self.assertEqual(launcher.main(["--profile", review.MEASURE, *args]), 2)
            with self.assertRaises(ValueError):
                review.main(["--profile", review.MEASURE, *args[:2]])
            admit.assert_not_called()

    def test_uncertain_return(self):
        """Reject a lost, contradictory, malformed or misattributed success."""
        pin = "f"*64
        expected = dict(recipe=launcher.review.READERS, attempts=65, retained=42, empty=23,
                        result_sha256=pin)

        def wire(**changes):
            """Encode a candidate summary without writing a capture."""
            return (json.dumps(dict(expected, **changes)) + "\n").encode()

        ok = wire()
        for args in ((2, ok, b""), (-1, ok, b""), (0, ok, b"warning"),
                     (0, b"", b""), (0, ok[:-1], b""), (0, ok + ok, b""),
                     (0, wire(result_sha256="1"*64), b""), (0, wire(attempts=65.0), b""),
                     (0, wire(retained=41), b""), (0, wire(empty=24), b""),
                     (0, wire(extra=True), b""), (0, b'{"empty":23,' + ok[1:], b"")):
            self.assertEqual(launcher.summary(0, ok, b"", pin, launcher.review.READERS), expected)
            with self.assertRaises(ValueError):
                launcher.summary(*args, pin, launcher.review.READERS)
        with patch.dict(launcher.os.environ):
            launcher.os.environ.pop(launcher.review.desktop_capture.PQ01_HOST, None)
            profile = launcher.review.MEASURE
            small = dict(recipe=profile, attempts=10, retained=8, empty=2)
            for wrong in (ok, wire(recipe=profile), wire(**dict(small, empty=3)),
                          wire(**small, result_sha256="a"*64), wire(**dict(small, attempts=10.0))):
                self.assertEqual(launcher.summary(0, wire(**small), b"", pin, profile),
                                 dict(small, result_sha256=pin))
                with self.assertRaises(ValueError):
                    launcher.summary(0, wrong, b"", pin, profile)
            with self.assertRaises(ValueError):
                launcher.summary(0, wire(**small), b"", pin, launcher.review.READERS)
