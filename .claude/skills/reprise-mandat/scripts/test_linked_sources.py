"""Private regression checks for handovers outside the plan and the ledger."""
import json
import unittest

import test_criteria as cases
import wait_watch
from plan_check import plan_hint


class LinkedSources(unittest.TestCase):
    """Use a disposable home and the CLI without any active client."""

    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        """Create a valid held task and an independent private source."""
        cases.CriteriaTests.setUp(self)
        self.source = self.root / "private-results.md"
        self.source.write_text("pending")
        self.source.chmod(0o600)
        self.contract(dict(self.a, result="private outcome"))
        self.content = self.criteria.read_text()

    def link(self, sources):
        """Write a proposed source list without approving it."""
        lines = self.content.splitlines()
        lines[1] = json.dumps(dict(json.loads(lines[1]), sources=sources))
        self.criteria.write_text("\n".join(lines) + "\n")

    def snapshot(self):
        """Fingerprint the independent note, never the active plan or criteria."""
        return {str(self.source): wait_watch.identity(str(self.source))}

    def test_change_without_ledger_event(self):
        """A changed reference invalidates waiting without issuing a new task."""
        self.link(self.snapshot())
        pin = self.pin()["criteria_sha256"]
        self.assertTrue(self.check()["wait_allowed"])
        self.source.write_text("private new result")
        view = self.cli("pending", "--next", "--require-wait", code=3)
        check = view["plan_check"]
        self.assertFalse(view["ready"])
        self.assertEqual(check["checks"], [{"source_index": 1, "check": "result_input_changed"}])
        self.assertIn("Fiche associée", plan_hint(check))
        self.assertNotIn(str(self.source), json.dumps(view) + plan_hint(check))
        self.pin(code=1)
        self.link(self.snapshot())
        self.assertFalse(self.check()["wait_allowed"])
        self.pin("--previous-sha256", pin)
        self.assertTrue(self.check()["wait_allowed"])
        self.source.unlink()
        self.assertIn("result_input_unavailable", str(self.check()))

    def test_legacy_and_invalid(self):
        """Reject ambiguous references without silently changing old bindings."""
        pin = self.pin()["criteria_sha256"]
        self.assertTrue(self.check()["wait_allowed"])
        for bad in [{}, [], None, {"relative": [1, 2, 3, 4, 5]},
                    {str(self.source): [True, 1, 2, 3, 4]},
                    {str(self.note): wait_watch.identity(str(self.note))}]:
            self.link(bad)
            self.pin("--previous-sha256", pin, code=1)
            self.assertFalse(self.check()["wait_allowed"])
        self.criteria.write_text(self.content)
        self.assertTrue(self.check()["wait_allowed"])

    def test_exact_turn(self):
        """Other projects, sessions and old turns cannot establish this turn."""
        self.link(self.snapshot())
        self.pin()
        flags = ("--next", "--require-wait", "--expect-turn", "new")
        with self.db:
            self.db.executemany("INSERT INTO identified_turns VALUES (?,?,?,?)", [
                (self.scope[0], "other", "new", 1), ("/other", self.scope[1], "new", 1),
                (*self.scope, "old", 0)])
        missing = self.cli("pending", *flags, code=3)
        self.assertEqual(missing["turn_marker"], "unobserved")
        self.assertIn("reconcile_unobserved_turn", str(missing["plan_check"]))
        with self.db:
            self.db.execute("INSERT INTO identified_turns VALUES (?,?,?,?)", (*self.scope, "new", 1))
        self.assertEqual(self.cli("pending", *flags)["turn_marker"], "pending")
        self.assertEqual(self.cli("pending", *flags[:-1], "old")["turn_marker"], "cleared_or_superseded")
        self.source.write_text("changed")
        self.assertFalse(self.cli("pending", *flags, code=3)["plan_check"]["wait_allowed"])
        self.assertEqual(self.db.execute("SELECT COUNT(*) FROM identified_turns").fetchone()[0], 4)
