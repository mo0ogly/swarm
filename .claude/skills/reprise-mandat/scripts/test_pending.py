"""Check read-only recovery via the CLI using disposable SQLite registers."""
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

from reprise import connect, record


class PendingCommand(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.project = self.root / "projet 'été'"
        self.project.mkdir()
        self.ledger = self.root / ".local/state/swarm-continuity/decisions.sqlite3"

    def invoke(self, session="current"):
        """Execute the user CLI with only its home lookup redirected."""
        script = Path(__file__).with_name("reprise.py")
        wrapper = (
            "import runpy,sys; from pathlib import Path; "
            "root=Path(sys.argv.pop(1)); Path.home=classmethod(lambda cls: root); "
            "runpy.run_path(sys.argv.pop(1),run_name='__main__')"
        )
        return subprocess.run(
            [sys.executable, "-I", "-B", "-c", wrapper, str(self.root), str(script),
             "pending", "--session", session],
            cwd=self.project, text=True, capture_output=True,
        )

    def test_absence_does_not_create_register(self):
        """A missing database and parent directory produce an empty stable result."""
        result = self.invoke()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout),
                         {"register": "absent", "ready": [], "human": [], "external": []})
        self.assertFalse((self.root / ".local").exists())

    def test_recovers_consumed_ready_without_writes(self):
        """Simulate interruption after consumption and preserve all current decisions."""
        db = connect(self.ledger)
        self.addCleanup(db.close)
        for task, revision, state in (
            ("z", 1, "ready"), ("recover", 2, "ready"), ("pause", 3, "human"),
            ("wait", 4, "external"), ("done", 5, "delivered"),
            ("removed", 1, "ready"), ("removed", 2, "withdrawn"),
        ):
            record(db, str(self.project), "current", task, revision, state, "private evidence")
        record(db, str(self.project), "other", "other-session", 1, "ready", "private evidence")
        record(db, str(self.root), "current", "other-project", 1, "ready", "private evidence")
        with db:
            db.execute("UPDATE tasks SET available=0 WHERE task='recover'")
        record(db, str(self.project), "current", "recover", 2, "ready", "private evidence")

        before = {p.name: p.read_bytes() for p in self.ledger.parent.iterdir()}
        first = self.invoke()
        second = self.invoke()
        self.assertEqual(first.returncode, 0, first.stderr)
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(first.stdout, second.stdout)
        self.assertNotIn("private evidence", first.stdout)
        self.assertEqual(json.loads(first.stdout), {
            "register": "present",
            "ready": [
                {"task": "recover", "revision": 2, "available": False},
                {"task": "z", "revision": 1, "available": True},
            ],
            "human": [{"task": "pause", "revision": 3, "available": False}],
            "external": [{"task": "wait", "revision": 4, "available": False}],
        })
        self.assertEqual({p.name: p.read_bytes() for p in self.ledger.parent.iterdir()}, before)

    def test_corruption_and_incompatible_schema_fail(self):
        """Corrupt or unreadable schemas fail with stderr and no JSON."""
        self.ledger.parent.mkdir(parents=True)
        self.ledger.write_bytes(b"not sqlite")
        corrupt = self.invoke()
        self.assertEqual(corrupt.returncode, 1)
        self.assertEqual(corrupt.stdout, "")
        self.assertIn("invalid SQLite header", corrupt.stderr)
        self.assertEqual(self.ledger.read_bytes(), b"not sqlite")
        self.ledger.unlink()
        db = sqlite3.connect(self.ledger)
        db.execute("CREATE TABLE unrelated (value TEXT)")
        db.close()
        incompatible = self.invoke()
        self.assertEqual(incompatible.returncode, 1)
        self.assertEqual(incompatible.stdout, "")
        self.assertIn("no such table: tasks", incompatible.stderr)

    def test_wal_rejected_without_sidecars(self):
        """Refuse an unsupported journal format without creating sidecars."""
        db = connect(self.ledger)
        self.assertEqual(db.execute("PRAGMA journal_mode=WAL").fetchone(), ("wal",))
        db.close()
        before = {p.name: p.read_bytes() for p in self.ledger.parent.iterdir()}
        result = self.invoke()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, "")
        self.assertIn("unsupported SQLite journal format", result.stderr)
        self.assertEqual({p.name: p.read_bytes() for p in self.ledger.parent.iterdir()}, before)

    def test_non_file_and_blank_session_fail(self):
        """Report a filesystem access error and reject a blank session ID."""
        self.ledger.mkdir(parents=True)
        invalid_path = self.invoke()
        self.assertEqual(invalid_path.returncode, 1)
        self.assertEqual(invalid_path.stdout, "")
        self.assertIn("cannot read register", invalid_path.stderr)
        invalid_session = self.invoke(" ")
        self.assertEqual(invalid_session.returncode, 2)
        self.assertEqual(invalid_session.stdout, "")
        self.assertIn("--session", invalid_session.stderr)
