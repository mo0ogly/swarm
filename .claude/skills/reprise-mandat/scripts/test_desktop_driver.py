"""Exercise the outer witness boundary without starting a client or a hook."""
import copy
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import desktop_driver as driver
import desktop_witness as witness


class Driver(unittest.TestCase):
    """Use synthetic observations and an independent assignment in a private folder."""

    def setUp(self):
        """Hold an external directory and a known-good first generation for each case."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.fd = os.open(tmp.name, os.O_DIRECTORY | os.O_RDONLY)
        self.addCleanup(os.close, self.fd)
        self.path = self.root / witness.NAME
        first = dict(client=1, server=2, worker=3, ancestry=[3, 2, 1], start=7,
                     authenticated=True, thread="thread", profile="profile",
                     input_sha256="b"*64, turn="turn")
        self.request = dict(task="review", revision=2, attempt="new", step="inspect",
                            first=first, domain="a"*64, ticks=[5, 4, 2])
        self.scope = {k: self.request[k] for k in ("task", "revision", "attempt", "step")}
        self.scope.update({k: first[k] for k in ("thread", "profile", "input_sha256", "turn")})
        self.calls = []

    def capture(self, **overrides):
        """Read twice on separate paths, with no side effects on the Desktop session."""
        def source():
            self.calls.append("source")
            return copy.deepcopy(self.request)

        def fresh():
            self.calls.append("driver")
            self.assertTrue(self.path.is_file())
            return copy.deepcopy(self.request)

        options = dict(assignment=self.scope, observe=source, reread=fresh, still_open=lambda: True)
        return driver.capture(self.fd, **dict(options, **overrides))

    def test_confirm_then_no_replay(self):
        """A valid receipt reconciles, and a duplicate cannot replace its original."""
        ack = self.capture()
        self.assertEqual(self.calls, ["source", "driver"])
        witness.reconcile(dict(self.request, checkpoint=dict(ack, directory=str(self.root))))
        with self.assertRaises(FileExistsError):
            self.capture()
        self.assertEqual(self.calls.count("driver"), 1)

    def test_scope_and_type(self):
        """Even two matching observations must agree with the prior assignment."""
        for bad in [dict(attempt="other"), dict(revision=2.0), dict(thread="other"),
                    dict(turn="other"), dict(step="other"), dict(input_sha256="c"*64)]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.capture(assignment=dict(self.scope, **bad))
            self.assertFalse(self.path.exists())

    def test_duplicate_reader(self):
        """Reusing one reader is not an independent observation."""
        reader = lambda: self.request
        with self.assertRaises(ValueError):
            self.capture(observe=reader, reread=reader)
        self.assertFalse(self.path.exists())

    def test_reused_observation(self):
        """Reject the same object from two callbacks and retain the evidence."""
        with self.assertRaises(ValueError):
            self.capture(observe=lambda: self.request, reread=lambda: self.request)
        self.assertTrue(self.path.exists())

    def test_changed_generation(self):
        """A recycled PID or a different boot must not confirm the first attempt."""
        with self.assertRaises(ValueError):
            self.capture(reread=lambda: dict(self.request, ticks=[6, 4, 2]))
        self.assertTrue(self.path.exists())

    def test_closed_before_observation(self):
        """Unknown or concurrent exit blocks publication."""
        for value in (None, False, 1):
            with self.assertRaises(ValueError):
                self.capture(still_open=lambda: value)
        self.assertFalse(self.path.exists())

    def test_exit_during_confirm(self):
        """No receipt escapes if the client exits during the last disk read."""
        confirm = witness.confirm
        alive = True

        def end(*args, **kwargs):
            nonlocal alive
            result = confirm(*args, **kwargs)
            alive = False
            return result

        with patch.object(witness, "confirm", end), self.assertRaises(ValueError):
            self.capture(still_open=lambda: alive)
        self.assertTrue(self.path.exists())

    def test_lost_reader(self):
        """Keep the original cause and the file if the independent channel dies."""
        def closed():
            raise BrokenPipeError("observer closed")

        with self.assertRaises(BrokenPipeError):
            self.capture(reread=closed)
        self.assertTrue(self.path.exists())

    def test_substitution(self):
        """An equal-byte replacement between reads cannot qualify."""
        def replace():
            self.path.rename(self.root / "old")
            self.path.write_bytes((self.root / "old").read_bytes())
            self.path.chmod(0o600)
            return copy.deepcopy(self.request)

        with self.assertRaises(ValueError):
            self.capture(reread=replace)
