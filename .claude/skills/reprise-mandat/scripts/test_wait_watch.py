"""Regression cases for one-shot external wait checks in a disposable home."""
import copy
import os
import subprocess
import sys
import unittest

import test_criteria as cases
import wait_watch
from reprise import hook, record


class Watch(unittest.TestCase):
    """Use a dedicated private ledger and no live agent sessions."""
    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        """Create a stable witness for a registered external task."""
        cases.CriteriaTests.setUp(self)
        self.log = self.root / "private-journal"
        self.log.write_text("armed")
        self.base = dict(self.a, result="private-result")
        self.watch = wait_watch.capture([self.log], [os.getpid()])

    def bind(self, watch):
        """Check the positive control under the actual project and session."""
        self.contract(dict(self.base, watch=watch))
        self.pin()
        v = self.cli("pending", "--next", "--require-wait")
        self.assertTrue(v["plan_check"]["wait_allowed"])
        self.assertEqual(v["plan_check"]["observed_waits"], [self.a["task"]])

    def refused(self, *expected):
        """Verify public refusal with exact reasons and a scoped next step."""
        v = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertFalse(v["plan_check"]["wait_allowed"])
        self.assertEqual({c["check"] for c in v["plan_check"]["checks"]}, set(expected))
        self.assertEqual(v["next_checks"][0]["check"], "reconcile_producer_and_receipt")
        self.assertNotIn(str(self.log), str(v))

    def test_child_reaped(self):
        """Synchronize on readiness and EOF without a signal or wall-clock timeout."""
        before = len(os.listdir("/proc/self/fd"))
        with subprocess.Popen([sys.executable, "-IBu", "-c",
                               "import sys; print('ready'); sys.stdin.read()"],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
            self.assertEqual(child.stdout.readline().strip(), b"ready")
            self.bind(wait_watch.capture([self.log], [child.pid]))
            child.communicate()
            self.assertEqual(child.returncode, 0)
        self.refused("result_producer_lost")
        self.assertEqual(len(os.listdir("/proc/self/fd")), before)

    def test_hook_and_changed_receipt(self):
        """One stale wait invalidates the plan without exposing the private witness."""
        self.bind(self.watch)
        self.log.write_text("other")
        self.refused("result_journal_changed")
        for event in ("UserPromptSubmit", "Stop"):
            r = hook(self.path, dict(self.stop, turn_id="T", hook_event_name=event))
            self.assertIn("Attente invalidée", str(r))
            self.assertNotIn("private-", str(r))
        self.assertEqual(hook(self.path, dict(self.stop, turn_id="T")), {})
        self.assertEqual(hook(self.path, dict(self.stop, turn_id="U", stop_hook_active=True)), {})
        record(self.db, *self.scope, "independent", 1, "ready", "mandate")
        v = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertEqual(v["continuation"], "review_ready_now")

    def test_lost_and_changed(self):
        """A missing producer never hides a receipt written before exit."""
        with subprocess.Popen([sys.executable, "-IB", "-c", "import sys; sys.stdin.read()"],
                              stdin=subprocess.PIPE) as child:
            self.bind(wait_watch.capture([self.log], [child.pid]))
            self.log.write_text("receipt")
            child.communicate()
        self.refused("result_journal_changed", "result_producer_lost")

    def test_replacement_and_loss(self):
        """Refuse even same-byte replacement, disappearance and symlink substitution."""
        self.bind(self.watch)
        old = self.log.with_suffix(".old")
        self.log.rename(old)
        self.refused("result_journal_unavailable")
        self.log.symlink_to(old)
        self.refused("result_journal_unavailable")
        self.log.unlink()
        self.log.write_text(old.read_text())
        self.refused("result_journal_changed")

    def test_binding_and_identity(self):
        """Deny untrusted inputs, stale start ticks and a foreign boot domain."""
        self.bind(self.watch)
        for key in ("producers", "journals"):
            bad = copy.deepcopy(self.watch)
            bad[key].append(bad[key][0])
            self.contract(dict(self.base, watch=bad))
            self.pin("--previous-sha256", self.check()["criteria_sha256"], code=1)
        for key in ("domain", "producers"):
            bad = copy.deepcopy(self.watch)
            if key == "domain":
                bad[key] = "0"*64
            else:
                bad[key][0][1] += 1
            self.assertEqual(wait_watch.changes(bad), ["result_producer_lost"])
            self.contract(dict(self.base, watch=bad))
            self.pin("--previous-sha256", self.check()["criteria_sha256"], code=1)
        self.contract(dict(self.base, watch=self.watch))
        self.assertTrue(self.check()["wait_allowed"])
