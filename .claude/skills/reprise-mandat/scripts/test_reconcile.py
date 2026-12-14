"""Exercise scoped recovery without calling providers, live hooks or active registries."""
from contextlib import closing
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import sqlite3
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import test_launch
from launch import RecoveryError, control, inspect, run, write_json
from reprise import connect, hook, record


class ScopeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.project = self.root / "projet délégué"
        self.project.mkdir()
        self.db = self.root / ".local/state/swarm-continuity/decisions.sqlite3"

    def query(self, directory, session="current", strict=True, extra=()):
        """Read a disposable home through the actual CLI and return both streams."""
        argv = [sys.executable, "-I", "-B", str(Path(__file__).with_name("reprise.py")),
                "pending", "--session", session]
        if strict:
            argv += ["--expect-project", str(self.project)]
        return subprocess.run(argv + list(extra), cwd=directory, env={**os.environ, "HOME": str(self.root)},
                              text=True, capture_output=True)

    def test_exact_revision_or_no_result(self):
        """A different task or stale revision cannot prove the expected handback."""
        with closing(connect(self.db)) as db:
            for name, state in [("review", "external"), ("other", "ready")]:
                record(db, str(self.project), "current", name, 1, state, "PRIVATE")
            args = ["--expect-task", "review", "--expect-revision", "1"]
            answer = self.query(self.project, extra=args)
            self.assertEqual(answer.returncode, 0, answer.stderr)
            self.assertEqual(json.loads(answer.stdout)["expected_state"], "external")
            record(db, str(self.project), "current", "review", 2, "withdrawn", "PRIVATE")
        for bad in [args, ["--expect-task", "missing", "--expect-revision", "1"]]:
            fail = self.query(self.project, extra=bad)
            self.assertEqual((fail.returncode, fail.stdout), (1, ""))
            self.assertNotIn("PRIVATE", fail.stderr)
        self.assertEqual(self.query(self.project, extra=args[:2]).returncode, 2)
        new = self.query(self.project, extra=args[:-1] + ["2"])
        self.assertEqual(json.loads(new.stdout)["expected_state"], "withdrawn")
        self.assertNotIn("PRIVATE", new.stdout)

    def test_scoped_read(self):
        """Missing or foreign scope must not resemble a completed mandate."""
        missing = self.query(self.project)
        self.assertNotEqual(missing.returncode, 0)
        self.assertFalse(self.db.exists())
        with closing(connect(self.db)) as db:
            record(db, str(self.project), "current", "review", 1, "external", "PRIVATE")
            record(db, str(self.root), "current", "PRIVATE", 1, "human", "PRIVATE")
        snapshot = self.db.read_bytes()
        valid = self.query(self.project)
        self.assertEqual(valid.returncode, 0, valid.stderr)
        self.assertEqual(json.loads(valid.stdout)["external"][0]["task"], "review")
        for result in (self.query(self.root), self.query(self.project, "unknown")):
            self.assertEqual(result.returncode, 1)
            self.assertEqual(result.stdout, "")
            self.assertNotIn("PRIVATE", result.stderr)
        self.assertEqual(self.db.read_bytes(), snapshot)
        with closing(connect(self.db)) as db:
            record(db, str(self.project), "current", "review", 2, "delivered", "PRIVATE")
        self.assertEqual(json.loads(self.query(self.project).stdout)["external"], [])

    def test_reject_inconsistent_rows(self):
        """Bad rows in this scope cannot silently disappear or become available."""
        with closing(connect(self.db)) as db:
            record(db, str(self.project), "current", "review", 1, "external", "PRIVATE")
            self.assertEqual(self.query(self.project, strict=False).returncode, 0)
            for state, rev, available in [("unknown", 1, 0), ("external", 2, 1),
                                          ("ready", 0, 0), ("ready", 3, 2)]:
                with db:
                    db.execute("UPDATE tasks SET state=?,rev=?,available=?", (state, rev, available))
                with self.subTest(state=state, rev=rev):
                    bad = self.query(self.project, strict=False)
                    self.assertEqual(bad.returncode, 1)
                    self.assertFalse(bad.stdout)
                    self.assertNotIn("PRIVATE", bad.stderr)


class ReturnTests(unittest.TestCase):
    """Reconcile a verified external handback with other outstanding work."""

    def setUp(self):
        """Create disposable assignments whose evidence must never be echoed."""
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.project = Path(temp.name).resolve()
        self.path = self.project / ".local/state/swarm-continuity/decisions.sqlite3"
        self.db = connect(self.path)
        self.addCleanup(self.db.close)
        for task,state in [("transport","external"), ("review","ready"),
                           ("owner","human"), ("closed","withdrawn"), ("ci","external")]:
            record(self.db, str(self.project), "scope", task, 1, state, "private assignment")
        with self.db:
            self.db.execute("UPDATE tasks SET available=0")

    def finish(self, task="transport", reference="verified private receipt", cwd=None):
        """Submit one fixture acknowledgement through the real CLI."""
        return subprocess.run(
            [sys.executable, "-I", "-B", str(Path(__file__).with_name("reprise.py")),
             "handoff", "--session", "scope", "--expect-project", str(self.project),
             "--task", task, "--revision", "1", "--receipt", reference],
            cwd=cwd or self.project, env={**os.environ, "HOME": str(self.project)},
            capture_output=True, text=True)

    def test_return_link(self):
        """Check exact recorded transition without exposing evidence or replaying it."""
        self.assertEqual(self.finish().returncode, 0)
        def inspect_link(task="transport", rev=2):
            """Read this fixture with the installed-style strict CLI."""
            return subprocess.run(
                [sys.executable, "-IB", str(Path(__file__).with_name("reprise.py")),
                 "pending", "--session", "scope", "--expect-project", str(self.project),
                 "--expect-task", task, "--expect-revision", str(rev), "--from-handoff", "--next"],
                cwd=self.project, env={**os.environ, "HOME": str(self.project)},
                capture_output=True, text=True)
        before = self.path.read_bytes()
        good = inspect_link()
        self.assertEqual(good.returncode, 0, good.stderr)
        view = json.loads(good.stdout)
        self.assertEqual(view["handoff_from_revision"], 1)
        self.assertEqual(view["expected_state"], "delivered")
        self.assertIn("review", [r["task"] for r in view["next_checks"]])
        self.assertNotIn("private", good.stdout)
        self.assertEqual(self.path.read_bytes(), before)
        record(self.db, str(self.project), "scope", "ci", 2, "delivered", "manual")
        for bad in [inspect_link("ci"), inspect_link(rev=1), inspect_link("review",1)]:
            self.assertEqual((bad.returncode,bad.stdout), (1,""))
        with self.db:
            self.db.execute("UPDATE verified_returns SET receipt='private mismatch'")
        bad = inspect_link()
        self.assertEqual((bad.returncode,bad.stdout), (1,""))
        self.assertNotIn("private", bad.stderr)

    def test_return_and_replay(self):
        """Show independent tasks even with consumed reminders, preserving the original."""
        first = self.finish()
        self.assertEqual(first.returncode, 0, first.stderr)
        report = json.loads(first.stdout)
        self.assertEqual(report["delivered_revision"], 2)
        self.assertEqual({(item["task"], item["check"]) for item in report["next_checks"]},
                         {("review","recheck_authority_and_effects"), ("ci","read_owner_receipt"),
                          })
        self.assertEqual(report["deferred"], [{"task":"owner", "revision":1}])
        self.assertNotIn("private", first.stdout)
        self.assertEqual(self.db.execute("SELECT available FROM tasks WHERE task='review'").fetchone(), (0,))
        self.assertEqual(self.db.execute("SELECT prior_evidence FROM verified_returns").fetchall(),
                         [("private assignment",)])
        before = self.path.read_bytes()
        for ret in [self.finish(), self.finish(reference="different"), self.finish("owner"),
                    self.finish("closed"), self.finish("ci", cwd=self.project.parent)]:
            self.assertEqual((ret.returncode, ret.stdout), (1, ""))
            self.assertNotIn("private", ret.stderr)
        self.assertEqual(self.path.read_bytes(), before)

    def test_defer_then_independent_return_and_later_decision(self):
        """A waits, B finishes, no duplicate prompt, only a new decision reopens A."""
        for task in ("transport", "ci"):
            record(self.db, str(self.project), "scope", task, 2, "delivered", "verified")
        stop = dict(hook_event_name="Stop", cwd=str(self.project), session_id="scope",
                    turn_id="current", stop_hook_active=False)
        argv = [sys.executable, "-I", "-B", str(Path(__file__).with_name("reprise.py")),
                "pending", "--session", "scope", "--expect-project", str(self.project),
                "--expect-task", "owner", "--expect-revision", "1", "--defer"]
        def plan():
            """Query only this temporary assignment through the CLI."""
            return subprocess.run(argv, cwd=self.project, env={**os.environ,"HOME":str(self.project)},
                                  text=True, capture_output=True)
        snapshot = self.path.read_bytes()
        skipped = plan()
        self.assertEqual(skipped.returncode, 0, skipped.stderr)
        self.assertEqual(self.path.read_bytes(), snapshot)
        view = json.loads(skipped.stdout)
        self.assertEqual([x["task"] for x in view["next_checks"]], ["review"])
        self.assertEqual(view["deferred"], [{"task":"owner","revision":1}])
        self.assertIn("Passer", hook(self.path,stop)["reason"])
        self.assertEqual(hook(self.path, stop), {})
        closed = json.loads(self.finish("review").stdout)
        self.assertFalse(closed["next_checks"])
        self.assertEqual(closed["deferred"], view["deferred"])
        self.assertEqual(hook(self.path, stop), {})
        record(self.db, str(self.project), "scope", "owner", 2, "ready", "new decision revalidated")
        self.assertEqual(plan().returncode, 1)
        argv[-2] = "2"
        self.assertEqual(plan().returncode, 1)
        self.assertEqual(self.db.execute("SELECT task,rev FROM tasks WHERE available=1").fetchall(),
                         [("owner",2)])

    def test_refuse_newer_decision_and_broken_scope(self):
        """Late receipts and incomplete next steps cannot consume an assignment."""
        record(self.db, str(self.project), "scope", "transport", 2, "withdrawn", "withdrawal")
        self.assertEqual(self.finish().returncode, 1)
        with self.db:
            self.db.execute("UPDATE tasks SET state='broken' WHERE task='review'")
        self.assertEqual(self.finish("ci").returncode, 1)
        self.assertEqual(self.db.execute("SELECT state,rev FROM tasks WHERE task='ci'").fetchone(),
                         ("external", 1))

    def test_one_concurrent_return_and_late_error_rollback(self):
        """Rollback a late write error, then let only one of two operators win."""
        with self.db:
            self.db.execute("DROP TABLE late_ready")
        failed = self.finish()
        self.assertEqual((failed.returncode, failed.stdout), (1, ""))
        self.assertEqual(self.db.execute("SELECT state,rev FROM tasks WHERE task='transport'").fetchone(),
                         ("external", 1))
        self.assertIsNone(self.db.execute(
            "SELECT name FROM sqlite_master WHERE name='verified_returns'").fetchone())
        with closing(connect(self.path)):
            pass
        with ThreadPoolExecutor(2) as pool:
            outcomes = list(pool.map(lambda ref: self.finish(reference=ref), ["first", "second"]))
        self.assertEqual(sorted(r.returncode for r in outcomes), [0, 1])
        self.assertEqual(self.db.execute("SELECT count(*) FROM verified_returns").fetchone(), (1,))
        self.assertEqual(self.db.execute("SELECT state,rev FROM tasks WHERE task='transport'").fetchone(),
                         ("delivered", 2))


class HookTests(unittest.TestCase):
    def setUp(self):
        """Create a valid two-task control plus a foreign session, all disposable."""
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name) / "ledger"
        self.conn = connect(self.db)
        self.addCleanup(self.conn.close)
        self.stop = dict(hook_event_name="Stop", session_id="s", cwd=temp.name,
                         turn_id="first", stop_hook_active=False)
        self.submit = self.stop | dict(hook_event_name="UserPromptSubmit")
        for task, state in [("private-a", "ready"), ("private-b", "external")]:
            record(self.conn, temp.name, "s", task, 1, state, "secret")
        record(self.conn, temp.name, "other", "private-c", 1, "ready", "secret")

    def test_submit_and_stop_keep_all_open_work_visible(self):
        """Summarize pending decisions before and after consuming one reminder."""
        reply = hook(self.db, self.submit)["hookSpecificOutput"]["additionalContext"]
        self.assertIn("1 prête(s), 0 en attente humaine, 1 en attente externe", reply)
        self.assertEqual(hook(self.db, self.submit), {})
        record(self.conn, self.stop["cwd"], "s", "private-d", 1, "ready", "secret")
        stop = hook(self.db, self.stop)["reason"]
        self.assertIn("2 prête(s)", stop)
        for text in (reply, stop):
            self.assertIn("pending --next", text)
            self.assertIn("autre mandat", text)
            self.assertIn("--from-handoff", text)
        self.assertIn("rappel disponible après contrôle : 0", stop)
        for token in ("secret", "private-"):
            self.assertNotIn(token, reply + stop)
        self.assertEqual(hook(self.db, self.stop), {})

    def test_decision_guidance_and_duplicate_handback(self):
        """Check human escalation guidance on fresh and delegated turns without re-sending."""
        for event in [self.stop,
                      self.stop | dict(hook_event_name="PostToolUse", tool_name="Agent",
                                       tool_use_id="child", tool_response="private_result")]:
            with self.subTest(event=event["hook_event_name"]):
                result = hook(self.db, event)
                self.assertIn("gates.py show", str(result))
                self.assertIn("sans fait nouveau", str(result))
                self.assertNotIn("private_result", str(result))
                self.assertEqual(hook(self.db, event), {})

    def test_inconsistent_scope_preserves_stop_and_human_invalidation(self):
        """A new prompt still invalidates readiness, an invalid Stop spends nothing."""
        with self.conn:
            self.conn.execute("UPDATE tasks SET state='broken' WHERE task='private-b'")
        reply = hook(self.db, self.submit)["hookSpecificOutput"]["additionalContext"]
        self.assertIn("Registre incohérent", reply)
        self.assertEqual(self.conn.execute("SELECT available FROM tasks WHERE task='private-a'").fetchone(), (0,))
        record(self.conn, self.stop["cwd"], "s", "private-d", 1, "ready", "secret")
        with self.assertRaisesRegex(sqlite3.DatabaseError, "inconsistent decision"):
            hook(self.db, self.stop)
        self.assertEqual(self.conn.execute("SELECT available FROM tasks WHERE task='private-d'").fetchone(), (1,))
        self.assertEqual(self.conn.execute("SELECT pending FROM identified_turns").fetchone(), (1,))
        record(self.conn, self.stop["cwd"], "s", "private-b", 2, "withdrawn", "fixed")
        self.assertEqual(hook(self.db, self.stop)["decision"], "block")
        self.assertFalse(hook(self.db, self.stop))


class ReconciliationTests(unittest.TestCase):
    def setUp(self):
        fx = test_launch.LaunchTests()
        fx.setUp()
        self.addCleanup(fx.doCleanups)
        self.job = fx.register()
        self.trace = self.job / "initial.jsonl"
        session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
        self.raw = (json.dumps({"type":"thread.started", "thread_id":session}) +
                    '\n{"type":"turn.started"}\n').encode()
        self.trace.write_bytes(self.raw)
        self.sha = hashlib.sha256(self.raw).hexdigest()
        self.status = dict(phase="awaiting_reconciliation", session=session,
                           initial_exit=-9, initial_sha256=self.sha)
        write_json(self.job / "status.json", self.status)
        self.assertEqual(inspect(self.job)["next_check"], "reconcile_initial_trace")

    def test_confirmation_transition(self):
        """An existing confirmation waits for the worker and never requests a second one."""
        control(self.job, "confirm", self.sha, "independent fixture")
        self.assertEqual(inspect(self.job)["next_check"], "check_supervisor")
        self.trace.write_bytes(self.raw + b"\n")
        with self.assertRaises(RecoveryError):
            inspect(self.job)
        self.trace.write_bytes(self.raw)
        with self.assertRaises(RecoveryError):
            control(self.job, "confirm", self.sha, "repeat")
        control(self.job, "withdrawn")
        self.assertEqual(inspect(self.job)["next_check"], "respect_operator_decision")

    def test_check_before_confirmation(self):
        """Refuse ambiguous claims before mutating the decision, then allow repaired input."""
        before = (self.job / "control.json").read_bytes()
        for bad in [dict(initial_exit=0), dict(initial_exit=True), dict(session="wrong"),
                    dict(initial_sha256="0"*64), dict(extra=1), {}]:
            with self.subTest(bad=bad):
                self.trace.write_bytes(self.raw if bad else self.raw + b"\n")
                write_json(self.job / "status.json", self.status | bad)
                with self.assertRaises(RecoveryError):
                    inspect(self.job)
                with self.assertRaises(RecoveryError):
                    control(self.job, "confirm", self.sha, "fixture")
                self.assertEqual((self.job / "control.json").read_bytes(), before)
                self.assertFalse((self.job / "attempts.sqlite").exists())
        self.trace.write_bytes(self.raw)
        control(self.job, "confirm", self.sha, "fresh fixture review")
        self.assertEqual(inspect(self.job)["decision"], "confirmed")


class FinalTraceTests(unittest.TestCase):
    def test_receipt_requires_initial_bytes(self):
        """A valid final stream cannot cover a lost or altered initial trace."""
        fx = test_launch.LaunchTests()
        fx.setUp()
        self.addCleanup(fx.doCleanups)
        job = fx.register()

        def confirm(*_):
            """Supply the fixture operator decision when the child exits."""
            status = json.loads((job / "status.json").read_text())
            control(job, "confirm", status["initial_sha256"], "fixture")

        with patch("launch.select.select", side_effect=confirm):
            run(job, launcher=fx.fixture(9))
        self.assertEqual(inspect(job)["delivery"], "received")
        initial = job / "initial.jsonl"
        original = initial.read_bytes()
        initial.write_bytes(original + b"\n")
        with self.assertRaises(RecoveryError):
            inspect(job)
        initial.write_bytes(original)
        self.assertEqual(inspect(job)["delivery"], "received")
        self.assertEqual(len(fx.launches), 2)
