"""Portable checks of durable subprocess receipts and attempt exclusivity."""
import contextlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import detached


class DetachedTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

        @contextlib.contextmanager
        def admitted(_):
            fd = os.open(self.root, os.O_RDONLY | os.O_DIRECTORY)
            try:
                yield fd, self.root
            finally:
                os.close(fd)

        patched = patch.object(detached, "volume", admitted)
        patched.start()
        self.addCleanup(patched.stop)

    def test_receipt_and_output(self):
        """Keep separate output streams and the actual nonzero exit."""
        command = [sys.executable, "-B", "-c",
                   "import sys; print('ok'); print('cause', file=sys.stderr); sys.exit(7)"]
        self.assertEqual(detached.work(None, command), 7)
        self.assertEqual((self.root / "worker.stdout").read_text(), "ok\n")
        self.assertEqual((self.root / "worker.stderr").read_text(), "cause\n")
        receipt = json.loads((self.root / "worker-result.json").read_text())
        self.assertEqual(receipt, {"returncode": 7})

    def test_already_started(self):
        """An existing attempt prevents child creation and preserves evidence."""
        started = self.root / "worker-started.json"
        started.write_text("original")
        with patch.object(detached.subprocess, "run") as process:
            with self.assertRaises(FileExistsError):
                detached.work(None, [sys.executable, "-V"])
            process.assert_not_called()
        self.assertEqual(started.read_text(), "original")
        self.assertFalse((self.root / "worker-result.json").exists())
