"""In-memory protocol regressions only. No Desktop, volume or historical replay."""
import hashlib
import json
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import pq01_readback as review
import launch_pq01_readback as launcher


class Readback(unittest.TestCase):
    """Check independent expected totals, pair integrity and witness attribution."""

    def test_one_invocation(self):
        """Check exact opt-in, stricter policies, child forwarding and default recovery."""
        capture = review.desktop_capture
        key = capture.PQ01_HOST
        low, standard = 4 << 30, 10 << 30
        with patch.dict(review.os.environ):
            review.os.environ.pop(key, None)
            self.assertEqual(capture.pq01_limits(1), (standard, standard))
            with patch.dict(review.os.environ, {key: str(low)}):
                for minimum in (1, low, low + 1, standard, standard + 1):
                    self.assertEqual(capture.pq01_limits(minimum),
                                     (max(minimum, low), max(minimum, standard)))
                env = {}
                options = capture.pq01_child(1, env)
                self.assertEqual(options, ["--pq01-minimum", "1"])
                self.assertEqual(env, {key: str(low)})
                parse = review.controller.desktop_pipeline.arguments
                with patch.dict(review.os.environ, env, clear=True):
                    self.assertEqual(parse(options + ["5"]), ([5], 1))
                    self.assertEqual(parse(["5"]), ([5], None))
                    for bad in ("0", "01", "-1", "+1", "1.0"):
                        with self.assertRaises(ValueError):
                            parse(["--pq01-minimum", bad, "5"])
                self.assertEqual(launcher.child_environment(review.MOUNT, review.READERS)[key], str(low))
                with self.assertRaises(ValueError):
                    launcher.child_environment(review.MOUNT, review.MEASURE)
                generic = {}
                self.assertEqual(capture.pq01_child(None, generic), [])
                self.assertNotIn(key, generic)
                self.assertEqual(capture.floors(standard, None), (standard, standard))
                with self.assertRaises(ValueError):
                    capture.floors(low, 1)
            self.assertEqual(capture.pq01_limits(1), (standard, standard))
            self.assertNotIn(key, launcher.child_environment(review.MOUNT, review.READERS))
            self.assertNotIn(key, launcher.child_environment(review.MOUNT, review.MEASURE))
            for bad in ("", "0", "4294967295", "4294967297", "04294967296",
                        "4294967296 ", "+4294967296", str(standard)):
                self.assertEqual(capture.pq01_limits(1), (standard, standard))
                with patch.dict(review.os.environ, {key: bad}), self.assertRaises(ValueError):
                    capture.pq01_limits(1)

    def test_split_capacity(self):
        """Both validators reject one block below each distinct limit."""
        capture = review.desktop_capture
        host, external = 4 << 30, 10 << 30
        for index in range(3):
            stats = [SimpleNamespace(f_bavail=n // 4096, f_frsize=4096)
                     for n in (host, host, external)]
            with patch.dict(review.os.environ, {capture.PQ01_HOST: str(host)}), \
                 patch.object(review.os, "statvfs", side_effect=lambda path:
                              {"/": stats[0], review.REPO: stats[1]}[path]), \
                 patch.object(review.os, "fstatvfs", return_value=stats[2]):
                capture.check_space(17, external, 1)
                review.capacity(17, external, host=host)
                stats[index].f_bavail -= 1
                with self.assertRaises(OSError):
                    capture.check_space(17, external, 1)
                with self.assertRaises(ValueError):
                    review.capacity(17, external, host=host)

    def test_reserve(self):
        """Validate policy before raising a smaller floor and preserve stricter values."""
        floor = 10 << 30
        for value in (2_000_000_000, floor - 1, floor, floor + 1):
            self.assertEqual(review.reserve(value), max(value, floor))
        for invalid in (False, True, 0, -1, None, "1", 1.0):
            with self.assertRaises(ValueError):
                review.reserve(invalid)

    def test_capacity(self):
        """Check each boundary, including loss after admission and block rounding."""
        for minimum in (2_000_000_000, (10 << 30) + 4096):
            required = review.reserve(minimum)
            for index in range(3):
                stats = [SimpleNamespace(f_bavail=required // 4096, f_frsize=4096)
                         for _ in range(3)]
                with patch.object(review.os, "statvfs", side_effect=lambda p:
                                  {"/": stats[0], review.REPO: stats[1]}[p]), \
                     patch.object(review.os, "fstatvfs", return_value=stats[2]) as held:
                    review.capacity(17, required)
                    held.assert_called_once_with(17)
                    stats[index].f_bavail -= 1
                    with self.assertRaises(ValueError):
                        review.capacity(17, required)
                    stats[index].f_bavail += 1
                    stats[2].f_bavail += 1
                    review.capacity(17, required, 4096)
                    with self.assertRaises(ValueError):
                        review.capacity(17, required, 4097)

    def test_schedule(self):
        """Refuse to silently drop controls or post-publication failures."""
        actual = review.cases(review.READERS)
        self.assertEqual(list(actual), ["desktop-reader", "desktop-bridge", "desktop-pipeline"])
        self.assertEqual([(len(rows), sum(flag for _, flag in rows)) for rows in actual.values()],
                         [(16, 16), (9, 0), (40, 26)])
        self.assertIn(("reader-lost", True), actual["desktop-reader"])
        self.assertIn(("controller-before", False), actual["desktop-pipeline"])
        self.assertIn(("sources-cancel-source", True), actual["desktop-pipeline"])

    def test_measure_schedule(self):
        """Only host sources create attempts. Protocol cases add no directories."""
        with patch.dict(review.os.environ):
            review.os.environ.pop(review.desktop_capture.PQ01_HOST, None)
            actual = review.cases(review.MEASURE)
            self.assertEqual(list(actual), ["desktop-measure"])
            rows = actual["desktop-measure"]
            self.assertEqual(rows[::2], [("sources-ok", True)] * 5)
            self.assertEqual(rows[1::2], [("sources-thread", False), ("sources-oversize", False),
                ("sources-source-loss", True), ("sources-cancel-source", True),
                ("sources-final-mismatch", True)])

    def test_measure_log(self):
        """Reject omitted, additional and foreign tests even with a passing footer."""
        raw = (b"test_host_sources (test_desktop_pipeline.Pipeline.test_host_sources) ... ok\n"
               b"test_source_requests (test_desktop_pipeline.Pipeline.test_source_requests) ... ok\n"
               b"Ran 2 tests in 0.1s\n\nOK\n")
        for bad in (raw.replace(b"Ran 2", b"Ran 4"), raw.replace(b"Pipeline", b"Foreign"),
                    raw.replace(b"test_host_sources", b"test_capture_and_loss"),
                    raw.replace(b" ... ok", b" ... skipped"), raw + raw, raw[:-1]):
            review.validate_measure_log(raw)
            with self.assertRaises(ValueError):
                review.validate_measure_log(bad)

    def test_pinned_inputs(self):
        """A consistent recorded inventory cannot substitute for the selected checkout."""
        manifest = review.HERE / "recipes" / (review.READERS + ".json")
        raw = json.dumps(dict(schema_version=1, id=review.READERS, inputs=["runner.py"],
            environment={}, steps=[dict(id=name, expected_exit=0, command=["python3"],
                required_stdout=[], required_stderr=["OK"]) for name in review.cases(review.READERS)]
        )).encode()
        current = {str(manifest.relative_to(review.REPO)): review.recipe.digest(raw),
                   "tools/verification/recipe.py": "a"*64}
        inventory = json.dumps(current).encode()
        valid = {"recipe.original.json": raw, "inputs.before.json": inventory,
                 "inputs.after.json": inventory}

        def verify(files, runner="a"*64):
            """Pin supplied bytes separately from the mocked checkout inventory."""
            hashes = {name: review.recipe.digest(data) for name, data in files.items()}
            hashes["runner.py"] = runner
            with patch.object(review.Path, "resolve", return_value=manifest), \
                 patch.object(review.Path, "read_bytes", return_value=raw), \
                 patch.object(review.recipe, "snapshot", return_value=current), \
                 patch.object(review, "read_file", side_effect=lambda fd, name: (files[name], None)):
                return review.validate_inputs(7, review.EVIDENCE, {"artifacts": hashes}, review.READERS)

        for key in valid:
            self.assertEqual(verify(valid), current)
            with self.assertRaises(ValueError):
                verify({**valid, key: b"{}"})
        self.assertEqual(verify(valid), current)
        with self.assertRaises(ValueError):
            verify(valid, "b"*64)

    def test_pairs(self):
        """Reject dangling, redirected, repeated and inconsistent stdout seals."""
        start = dict(fixture="reader-ok", directory="swarm-evidence/pq01-example")
        end = dict(start, retained=True, sha256="a"*64)
        expected = [("reader-ok", True)]

        def wire(*rows):
            return b"".join(json.dumps(row).encode() + b"\n" for row in rows)

        valid = wire(start, end)
        for invalid in (b"", wire(start), wire(end, start), valid + valid,
                        wire(start, dict(end, retained=1)), wire(start, dict(start, retained=False)),
                        wire(start, dict(end, fixture="reader-lost")),
                        wire(start, dict(end, directory="swarm-evidence/pq01-other")),
                        wire(start, dict(end, sha256="a"*63)),
                        valid.replace(b"pq01-example", b"pq01-../other"),
                        valid.replace(b'{"fixture"', b'{"fixture":"reader-ok","fixture"', 1)):
            seen = set()
            self.assertEqual(list(review.records(valid, expected, seen)),
                             [("reader-ok", "pq01-example", "a"*64)])
            with self.assertRaises((ValueError, KeyError)):
                list(review.records(invalid, expected, set()))
            with self.assertRaises(ValueError):
                list(review.records(valid, expected, seen))

    def test_empty(self):
        """Only explicit false without a digest seals a pre-publication refusal."""
        start = dict(fixture="controller-before", directory="swarm-evidence/pq01-before")
        expected = [("controller-before", False)]

        def parse(**extra):
            raw = (json.dumps(start) + "\n" + json.dumps(dict(start, **extra)) + "\n").encode()
            return list(review.records(raw, expected, set()))

        for wrong in (dict(retained=0), dict(retained=True, sha256="a"*64),
                      dict(retained=False, sha256="a"*64)):
            self.assertEqual(parse(retained=False), [("controller-before", "pq01-before", None)])
            with self.assertRaises(ValueError):
                parse(**wrong)

    def test_attribution(self):
        """Reject even a matching digest for another attempt or another fixture kind."""
        data = dict(version=1, task="fixture", revision=1, attempt="pq01-example", step="step",
                    domain="b"*64, ticks=[3, 2, 1],
                    first=dict(thread="fixture-thread", turn="turn", profile="fixture-profile",
                               authenticated=True, start=1, input_sha256="a"*64, client=1,
                               server=2, worker=3, ancestry=[3, 2, 1]))
        raw = (json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n").encode()
        digest = hashlib.sha256(raw).hexdigest()
        for case, attempt, pin in (("reader-ok", "pq01-example", digest),
                                   ("controller-ok", "pq01-other", digest),
                                   ("controller-ok", "pq01-example", "0"*64)):
            review.check_payload(raw, "controller-ok", "pq01-example", digest)
            with self.assertRaises(ValueError):
                review.check_payload(raw, case, attempt, pin)
