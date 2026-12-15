"""Plan discovery and wait refusal on disposable project/session ledgers."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from reprise import bind_plan, connect, handoff, hook, pending, record


class PlanTests(unittest.TestCase):
    def setUp(self):
        """Keep the plan, CLI home and ledger isolated from any operator session."""
        # The launcher admits the volume and holds it for the whole recipe.
        # Passing dir explicitly prevents Python from searching local alternatives.
        base = Path(os.environ["TMPDIR"])
        self.assertTrue(base.is_absolute(), "an explicit absolute TMPDIR is required")
        self.assertEqual(base.resolve(strict=True), base, "TMPDIR must be canonical")
        self.assertNotEqual(base.stat().st_dev, os.stat("/").st_dev, "external TMPDIR required")
        tmp = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.path = self.root / ".local/state/swarm-continuity/decisions.sqlite3"
        self.db = connect(self.path)
        self.addCleanup(self.db.close)
        self.scope = (str(self.root), "local")
        self.note = self.root / "Plan de contrôle.md"
        self.stop = dict(cwd=str(self.root), session_id="local", hook_event_name="Stop",
                         stop_hook_active=False)
        self.a = dict(task="private-A", revision=1, state="external", owner="owner-A", trigger="proof-A")
        self.b = dict(task="private-B", revision=1, state="candidate", owner="owner-B", trigger="proof-B")

    def write(self, *rows):
        """Publish the declared actions in a realistic note with unrelated prose."""
        plan = dict(project=self.scope[0], session=self.scope[1], version=1, actions=rows)
        self.note.write_text("Intro\n```reprise-plan\n" + json.dumps(plan) + "\n```\nEnd\n")
        self.note.chmod(0o600)

    def cli(self, mode, *args, code=0):
        """Check status, private diagnostics and return JSON for each fresh process."""
        run = subprocess.run([sys.executable, "-IB", str(Path(__file__).with_name("reprise.py")),
                              mode, "--expect-project", self.scope[0], "--session", "local", *args],
                             env={**os.environ, "HOME": str(self.root)}, cwd=self.root,
                             text=True, capture_output=True)
        self.assertEqual(run.returncode, code, run.stderr)
        for token in ("owner-A", "proof-B", "proof-A"):
            self.assertNotIn(token, run.stdout + run.stderr)
        return json.loads(run.stdout) if run.stdout else None

    def check(self):
        """Observe the private discovery view with a read-only connection."""
        return pending(self.path, *self.scope, expect_project=self.scope[0], discover=True)["plan_check"]

    def test_wait_then_independent_action(self):
        """An added independent action blocks waiting without creating authority."""
        record(self.db, *self.scope, "private-A", 1, "external", "proof-A")
        args = ["--next", "--require-wait"]
        self.assertEqual(self.cli("pending", *args, code=3)["plan_check"]["status"], "unbound")
        self.write(self.a)
        self.assertTrue(self.cli("bind-plan", "--file", str(self.note))["bound"])
        self.assertTrue(self.cli("pending", *args)["plan_check"]["wait_allowed"])
        self.write(self.a, self.b)
        before = self.path.read_bytes()
        result = self.cli("pending", *args, code=3)
        self.assertEqual(before, self.path.read_bytes())
        self.assertEqual(result["ready"], [])
        self.assertEqual(result["continuation"], "identify_plan_actions")
        self.assertEqual(result["plan_check"]["checks"], [
            dict(task="private-B", revision=1, check="check_assignment")])
        self.assertIsNone(self.cli("pending", "--require-wait", code=2))
        record(self.db, *self.scope, "private-B", 1, "ready", "verified authority")
        self.assertFalse(self.check()["wait_allowed"])
        self.assertEqual(hook(self.path, self.stop)["decision"], "block")
        self.assertFalse(self.check()["wait_allowed"])

    def test_first_stop_and_submit_private(self):
        """External history alone must not hide a candidate or rearm a repeated Stop."""
        record(self.db, *self.scope, "private-A", 1, "external", "proof-A")
        self.write(self.a, self.b)
        bind_plan(self.db, self.scope, str(self.note))
        for event in (self.stop, self.stop | dict(hook_event_name="UserPromptSubmit", turn_id="next"),
                      self.stop | dict(turn_id="next")):
            reply = json.dumps(hook(self.path, event), ensure_ascii=False)
            self.assertIn("1 action(s)", reply)
            self.assertIn("--require-wait", reply)
            for token in ("private-", "proof-", "owner-"):
                self.assertNotIn(token, reply)
            self.assertEqual(hook(self.path, event), {})
        self.assertEqual(hook(self.path, self.stop | dict(stop_hook_active=True)), {})

    def test_no_decision_and_wrong_scope(self):
        """A bound plan can expose missing work before the first recorded decision."""
        self.write(self.b)
        bind_plan(self.db, self.scope, str(self.note))
        self.assertEqual(self.check()["checks"][0]["task"], "private-B")
        with self.assertRaises(ValueError):
            bind_plan(self.db, (str(self.root), "foreign"), str(self.note))
        with self.assertRaises(ValueError):
            bind_plan(self.db, (str(self.root.parent), "local"), str(self.note))
        self.assertEqual(hook(self.path, self.stop | dict(turn_id="t"))["decision"], "block")

    def test_drift_withdrawal_and_unlisted(self):
        """Refuse a stale action and an omitted decision without reviving either."""
        self.write(self.a, self.b)
        bind_plan(self.db, self.scope, str(self.note))
        record(self.db, *self.scope, "private-A", 2, "external", "new")
        record(self.db, *self.scope, "private-B", 2, "withdrawn", "stop")
        record(self.db, *self.scope, "hidden", 1, "human", "decision")
        view = self.check()
        self.assertEqual(sorted(i["check"] for i in view["checks"]),
                         ["missing_from_plan", "reconcile_revision_or_state", "reconcile_revision_or_state"])
        self.assertFalse(view["wait_allowed"])
        self.assertEqual(self.db.execute("SELECT state FROM tasks WHERE task='private-B'").fetchone(),
                         ("withdrawn",))

    def test_invalid_inputs_and_recovery(self):
        """Reject damaged, empty, foreign, duplicate, dangling and writable plans."""
        self.write(self.a)
        record(self.db, *self.scope, "private-A", 1, "external", "proof-A")
        bind_plan(self.db, self.scope, str(self.note))
        original = self.note.read_text()
        for malformed in ("", original*2, original.replace('"version": 1','"version": 1, "version": 1'),
                          original.replace("local","other"), original.replace("owner-A","")):
            self.note.write_text(malformed)
            self.assertEqual(self.check()["status"], "unreadable_or_invalid")
        for actions in ((), (self.a, self.a), (self.a | dict(revision=True),)):
            self.write(*actions)
            self.assertFalse(self.check()["wait_allowed"])
        self.write(self.a)
        self.note.chmod(0o666)
        self.assertFalse(self.check()["wait_allowed"])
        self.note.unlink()
        self.assertFalse(self.check()["wait_allowed"])
        self.note.symlink_to(self.path)
        self.assertFalse(self.check()["wait_allowed"])
        self.note.unlink()
        self.write(self.a)
        self.assertTrue(self.check()["wait_allowed"])

    def test_handoff_and_replacement(self):
        """Preserve another candidate on delivery and reject a silent path replacement."""
        self.write(self.b)
        bind_plan(self.db, self.scope, str(self.note))
        other = self.root / "other.md"
        other.write_bytes(self.note.read_bytes())
        other.chmod(0o600)
        with self.assertRaises(ValueError):
            bind_plan(self.db, self.scope, str(other))
        scope = (str(Path.cwd()), "independent")
        other.write_text(other.read_text().replace(self.scope[0], scope[0]).replace("local", "independent"))
        bind_plan(self.db, scope, str(other))
        record(self.db, *scope, "A", 1, "external", "original")
        r = handoff(self.path, *scope, "A", 1, "receipt")
        self.assertEqual(r["continuation"], "identify_plan_actions")
        self.assertEqual(r["plan_check"]["checks"][0]["task"], "private-B")
