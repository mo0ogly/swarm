"""In-memory protocol regressions only. No Desktop, volume or historical replay."""
import hashlib
import json
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import pq01_readback as review


class Readback(unittest.TestCase):
    """Check independent expected totals, pair integrity and witness attribution."""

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
        actual = review.cases()
        self.assertEqual(list(actual), ["desktop-reader", "desktop-bridge", "desktop-pipeline"])
        self.assertEqual([(len(rows), sum(flag for _, flag in rows)) for rows in actual.values()],
                         [(16, 16), (9, 0), (40, 26)])
        self.assertIn(("reader-lost", True), actual["desktop-reader"])
        self.assertIn(("controller-before", False), actual["desktop-pipeline"])
        self.assertIn(("sources-cancel-source", True), actual["desktop-pipeline"])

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
