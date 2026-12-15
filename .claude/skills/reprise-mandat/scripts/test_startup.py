"""Bounded preflight and first-event checks in a disposable profile only."""
import os
import unittest

from reprise import hook, record
import test_criteria as cases
import wait_watch


class Startup(unittest.TestCase):
    """Model a waiting lab with no receipt or authority to run anything."""
    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        """Create a dedicated immutable input and separate activation step."""
        cases.CriteriaTests.setUp(self)
        self.log = self.root / "private-journal"
        self.log.write_text("armed")
        self.base = dict(self.a, result="private-result", proof="authenticated_desktop",
                         watch=wait_watch.capture([self.log], [os.getpid()]))
        self.need = dict(phase="needs_operator", operator="private-person", event="private-marker")
        self.shown = dict(self.need, notice="private-message")

    def require(self, code):
        """Query the supported command without changing any reminder."""
        return self.cli("pending", "--next", "--require-wait", code=code)

    def test_start_decision(self):
        """A missing start phase or unaddressed manual step blocks silent waiting."""
        self.contract(dict(self.base, startup=self.shown))
        digest = self.pin()["criteria_sha256"]
        self.assertEqual(self.require(0)["plan_check"]["status"], "awaiting_start")
        self.contract(self.base)
        digest = self.pin("--previous-sha256", digest)["criteria_sha256"]
        self.assertIn("result_start_unclassified", str(self.require(3)))
        self.contract(dict(self.base, startup=self.need))
        self.pin("--previous-sha256", digest)
        self.assertIn("result_start_notice_missing", str(self.require(3)))
        self.assertIn("déjà", str(hook(self.path, self.stop)))

    def test_notice_not_delivery(self):
        """No repeat or leak. A changed journal takes priority over an old notice."""
        self.contract(dict(self.base, startup=self.shown))
        self.pin()
        v = self.require(0)
        self.assertEqual(v["continuation"], "await_initial_event_no_resend")
        self.assertEqual(v["next_checks"][0]["check"], "check_first_event_no_resend")
        for event in ("UserPromptSubmit", "Stop"):
            reply = str(hook(self.path, dict(self.stop, turn_id="T", hook_event_name=event)))
            self.assertIn("Démarrage non confirmé", reply)
            self.assertNotIn("private-", reply)
        self.assertFalse(hook(self.path, dict(self.stop, turn_id="T")))
        self.log.write_text("first observation")
        v = self.require(3)
        self.assertEqual(v["next_checks"][0]["check"], "reconcile_producer_and_receipt")
        self.assertNotIn("awaiting_start", v["plan_check"])
        self.assertEqual(v["plan_check"]["desktop_open"], ["private-A"])

    def test_independent(self):
        """Ready work is never deferred behind an operator action."""
        self.contract(dict(self.base, startup=self.shown))
        self.pin()
        self.require(0)
        record(self.db, *self.scope, "independent", 1, "ready", "mandate")
        v = self.require(3)
        self.assertEqual(v["continuation"], "review_ready_now")
        self.assertEqual(v["next_checks"][0]["task"], "independent")

    def test_report_and_malformed(self):
        """A reported start is not a verified recovery. Invalid declarations never bind."""
        self.contract(dict(self.base, startup=dict(phase="started", event="first", evidence="trace")))
        digest = self.pin()["criteria_sha256"]
        pc = self.require(0)["plan_check"]
        self.assertEqual(pc["start_reported"][0]["revision"], 1)
        self.assertEqual(pc["desktop_open"], ["private-A"])
        for bad in (None, {}, dict(self.shown, operator=" "), dict(self.shown, notice=True),
                    dict(phase="started", event="first"), dict(self.shown, phase="started")):
            self.contract(dict(self.base, startup=bad))
            self.pin("--previous-sha256", digest, code=1)
            self.assertFalse(self.check()["wait_allowed"])
