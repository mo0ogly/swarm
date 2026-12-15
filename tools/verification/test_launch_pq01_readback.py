"""In-memory checks for the dedicated launcher. No real mount, process or archive."""
import json
import unittest
from unittest.mock import patch

import launch_pq01_readback as launcher


class Launch(unittest.TestCase):
    """Keep admission and uncertain returns distinct from a qualified real run."""

    def test_refused_storage(self):
        """A syntactically valid request must stop before creation or process start."""
        args = [str(launcher.review.EVIDENCE / "example"), "a"*64, "b"*32]
        with patch.object(launcher.review, "admission", side_effect=ValueError) as admit, \
             patch.object(launcher.os, "mkdir") as mkdir, \
             patch.object(launcher.os, "open") as opened, \
             patch.object(launcher.subprocess, "run") as run:
            self.assertEqual(launcher.main(args), 2)
            admit.assert_called_once_with()
            mkdir.assert_not_called()
            opened.assert_not_called()
            run.assert_not_called()

    def test_completed(self):
        """Only the independently pinned complete source-stable result is eligible."""
        record = dict(schema_version=1, recipe=launcher.RECIPE, status="PASS",
                      failure=None, source_stable=True, evidence_failures=[],
                      fixture_area_proof_required=True,
                      steps=[dict(id=key, exit=0, expected_exit=0) for key in launcher.review.cases()])

        def check(value, pin=None):
            """Supply immutable result bytes without opening an actual directory."""
            raw = json.dumps(value).encode()
            with patch.object(launcher.review.witness, "private"), \
                 patch.object(launcher.review, "read_file", return_value=(raw, None)):
                launcher.completed(7, pin or launcher.review.recipe.digest(raw))

        failed = [dict(record["steps"][0], exit=1), *record["steps"][1:]]
        for change in (dict(status="FAIL"), dict(source_stable=False), dict(steps=failed),
                       dict(steps=[]), dict(evidence_failures=["lost"]), dict(schema_version=True)):
            check(record)
            with self.assertRaises(ValueError):
                check(dict(record, **change))
        check(record)
        with self.assertRaises(ValueError):
            check(record, "0"*64)

    def test_uncertain_return(self):
        """Reject a lost, contradictory, malformed or misattributed success."""
        pin = "f"*64
        expected = dict(recipe=launcher.RECIPE, attempts=65, retained=42, empty=23,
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
            self.assertEqual(launcher.summary(0, ok, b"", pin), expected)
            with self.assertRaises(ValueError):
                launcher.summary(*args, pin)
