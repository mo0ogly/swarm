"""Regression for a verified handback followed by an independently authorized step."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest

from reprise import connect, handoff, hook, record, InvalidDecision


class ChainTests(unittest.TestCase):
    def setUp(self):
        """Create only synthetic assignments in a private ledger."""
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root = Path(home.name)
        self.project = str(Path.cwd().resolve())
        self.path = self.root / ".local/state/swarm-continuity/decisions.sqlite3"
        self.db = connect(self.path)
        self.addCleanup(self.db.close)
        self.scope = (self.project, "local")
        self.stop = dict(hook_event_name="Stop", cwd=self.project, session_id="local",
                         stop_hook_active=False)
        for task, state in [("A", "external"), ("D", "human"), ("X", "external")]:
            record(self.db, *self.scope, task, 1, state, "private assignment")

    def finish(self, task="B"):
        """Attempt one atomic handback with a distinct fresh successor."""
        return handoff(self.path, *self.scope, "A", 1, "private receipt",
                       follow_task=task, follow_evidence="private mandate")

    def test_delivery_survives_lost_output(self):
        """Recover B from the CLI even after a consumed Stop, without exposing evidence."""
        hook(self.path, self.stop | {"hook_event_name": "UserPromptSubmit"})
        self.assertEqual(hook(self.path, self.stop)["decision"], "block")
        self.finish()
        view = subprocess.run(
            [sys.executable, "-IB", str(Path(__file__).with_name("reprise.py")),
             "pending", "--session", "local", "--expect-project", self.project,
             "--expect-task", "A", "--expect-revision", "2", "--from-handoff", "--next"],
            env={**os.environ, "HOME": str(self.root)}, capture_output=True, text=True, check=True)
        self.assertNotIn("private", view.stdout)
        data = json.loads(view.stdout)
        self.assertEqual(data["handoff_from_revision"], 1)
        self.assertEqual(data["successor"], {"task":"B","revision":1,"current_revision":1,"state":"ready"})
        self.assertEqual(data["next_checks"][0]["task"], "B")
        self.assertEqual(hook(self.path, self.stop | {"stop_hook_active":True}), {})
        reply = hook(self.path, self.stop)
        self.assertEqual(reply["decision"], "block")
        self.assertNotIn("private", reply["reason"])
        self.assertIn("handoff --follow-task", reply["reason"])
        self.assertEqual(hook(self.path, self.stop), {})
        with self.assertRaises(InvalidDecision):
            self.finish("C")

    def test_existing_or_withdrawn_never_rearmed(self):
        """Protect every existing task, including withdrawals and the original."""
        record(self.db, *self.scope, "B", 2, "withdrawn", "pause")
        for task in ("B","D","X","A"," "):
            with self.assertRaises(InvalidDecision):
                self.finish(task)
        self.assertEqual(self.db.execute("SELECT rev,state FROM tasks WHERE task='A'").fetchone(),
                         (1,"external"))
        self.assertEqual(self.db.execute("SELECT rev,state FROM tasks WHERE task='B'").fetchone(),
                         (2,"withdrawn"))

    def test_failure_after_return_rolls_back(self):
        """A late fault must not strand a delivery without its assigned successor."""
        self.db.execute("CREATE TRIGGER reject_b BEFORE INSERT ON tasks WHEN NEW.task='B' "
                        "BEGIN SELECT RAISE(ABORT, 'fixture'); END")
        with self.assertRaises(sqlite3.IntegrityError):
            self.finish()
        self.assertEqual(self.db.execute("SELECT rev,state FROM tasks WHERE task='A'").fetchone(),
                         (1,"external"))
        self.db.execute("DROP TRIGGER reject_b")
        self.assertEqual(self.finish()["delivered_revision"],2)

    def test_concurrent_handoff(self):
        """Only one actor can append a new next step to an assignment."""
        with ThreadPoolExecutor(2) as pool:
            jobs=[pool.submit(self.finish,task) for task in ("B","C")]
        self.assertEqual(sum(f.exception() is None for f in jobs),1)
        self.assertEqual(sum(isinstance(f.exception(),InvalidDecision) for f in jobs),1)
        self.assertEqual(self.db.execute("SELECT count(*) FROM tasks WHERE state='ready'").fetchone(),(1,))

    def test_strict_cli_and_withdrawal(self):
        """Refuse incomplete option pairs and never revive a withdrawn child."""
        script = str(Path(__file__).with_name("reprise.py"))
        def run(*args):
            """Invoke the CLI against only the synthetic HOME, retaining both streams."""
            return subprocess.run([sys.executable, "-IB", script, *args, "--session", "local",
                                   "--expect-project", self.project], capture_output=True,
                                  env={**os.environ, "HOME": str(self.root)}, text=True)
        args = ["handoff", "--task", "A", "--revision", "1", "--receipt", "private receipt"]
        bad = run(*args, "--follow-task", "B")
        self.assertEqual((bad.returncode,bad.stdout),(2,""))
        ok = run(*args, "--follow-task", "B", "--follow-evidence", "private mandate")
        self.assertEqual(ok.returncode,0,ok.stderr)
        self.assertEqual(json.loads(ok.stdout)["continuation"], "review_ready_now")
        self.assertNotIn("private", ok.stdout)
        record(self.db,*self.scope,"B",2,"withdrawn","pause")
        pending = ["pending","--expect-task","A","--expect-revision","2","--from-handoff","--next"]
        read = run(*pending)
        self.assertEqual(read.returncode,0,read.stderr)
        snapshot = json.loads(read.stdout)
        self.assertEqual(snapshot["successor"]["state"],"withdrawn")
        self.assertEqual(snapshot["successor"]["current_revision"],2)
        self.assertEqual(snapshot["continuation"],"compare_plan_and_assignments")
        self.assertNotIn("B",[item["task"] for item in snapshot["next_checks"]])
        with self.db:
            self.db.execute("UPDATE handoff_links SET child='absent'")
        broken = run(*pending)
        self.assertEqual((broken.returncode,broken.stdout),(1,""))

    def query(self, *args, code=0):
        """Read a disposable scope through a fresh CLI and enforce private diagnostics."""
        run = subprocess.run(
            [sys.executable, "-IB", str(Path(__file__).with_name("reprise.py")),
             "pending", "--session", "local", "--expect-project", self.project, "--next", *args],
            env={**os.environ, "HOME": str(self.root)}, capture_output=True, text=True)
        self.assertNotIn("private", run.stdout + run.stderr)
        self.assertEqual(run.returncode, code, run.stderr)
        if code:
            self.assertEqual(run.stdout, "")
            return None
        return json.loads(run.stdout)

    def test_find_parent_after_context_loss(self):
        """Recover an open chain without remembering the parent or consuming reminders."""
        self.assertEqual(self.query()["open_links"], [])
        self.finish()
        record(self.db, self.project, "other", "F", 1, "ready", "foreign")
        handoff(self.path, self.project, "other", "F", 1, "private receipt",
                follow_task="G", follow_evidence="foreign")
        before = self.path.read_bytes()
        self.assertEqual(self.query()["open_links"], [
            dict(parent="A", delivery=2, child="B", current_revision=1,
                 state="ready", parent_current=True)])
        self.assertEqual(before, self.path.read_bytes())
        record(self.db, *self.scope, "A", 3, "withdrawn", "pause")
        self.assertFalse(self.query()["open_links"][0]["parent_current"])
        record(self.db, *self.scope, "B", 2, "withdrawn", "pause")
        self.assertEqual(self.query()["open_links"], [])

    def test_pin_receipt_and_successor(self):
        """Reject a substituted link even if it points to another valid ready task."""
        self.finish()
        args = ["--expect-task", "A", "--expect-revision", "2", "--from-handoff"]
        pins = ["--expect-receipt", "private receipt", "--expect-follow-task", "B"]
        before = self.path.read_bytes()
        self.assertTrue(self.query(*args, *pins)["receipt_matched"])
        self.query(*args, "--expect-receipt", "private other", code=1)
        self.query(*args, "--expect-follow-task", "B", code=2)
        self.query(*pins, code=2)
        self.assertEqual(before, self.path.read_bytes())
        record(self.db, *self.scope, "C", 1, "ready", "another assignment")
        with self.db:
            self.db.execute("UPDATE handoff_links SET child='C'")
        self.query(*args, *pins, code=1)
        with self.db:
            self.db.execute("DELETE FROM handoff_links")
        self.query(*args, *pins, code=1)
        self.assertNotIn("successor", self.query(*args))

    def test_dangling_and_consumed(self):
        """Consumed reminders remain discoverable, broken pointers cannot yield success."""
        self.finish()
        response = hook(self.path, self.stop)
        self.assertIn("open_links", response["reason"])
        self.assertNotIn("private", response["reason"])
        view = self.query()
        self.assertFalse(view["ready"][0]["available"])
        self.assertEqual(view["open_links"][0]["child"], "B")
        with self.db:
            self.db.execute("UPDATE handoff_links SET child='missing'")
        self.query(code=1)
