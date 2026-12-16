"""Private APEX return checks. Use disposable plans, no live clients or sends."""
import json
import unittest

import test_criteria as cases
from reprise import follow_up, hook, record


class ReturnAudit(unittest.TestCase):
    """Exercise the CLI between a delivered packet and a still-open objective."""
    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        """Start with a genuine external wait and a reviewed, unrelated return."""
        cases.CriteriaTests.setUp(self)
        self.wait = dict(self.a, result="window")
        self.contract(self.wait)
        self.pin()
        self.assertTrue(self.check()["wait_allowed"])
        record(self.db, *self.scope, "packet", 1, "ready", "original")
        receipt = self.cli("handoff", "--task", "packet", "--revision", "1", "--receipt", "private-receipt")
        self.assertIn("APEX", receipt["apex_check"])
        empty = follow_up(dict(ready=[], external=[], human=[]))
        self.assertEqual(empty["apex_check"], receipt["apex_check"])
        self.assertEqual(empty["next_checks"], [])
        self.assertNotIn("private-receipt", receipt["apex_check"])
        self.back = dict(self.row, task="packet", state="delivered", revision=2, receipt="private-receipt")
        digest = self.check()["criteria_sha256"]
        self.contract(self.wait, self.back)
        self.pin("--previous-sha256", digest)

    def report(self):
        """Tie the reviewed caller and child evidence to this snapshot only."""
        return dict(snapshot=self.check()["apex_snapshot"], analysis="need", plan="bound scope",
                    delivery=dict(task="packet", revision=2, receipt="private-receipt", mode="delegated",
                                  thread="child", turn="private-turn", protection="PARENT-SUITE v1",
                                  ack="private-ack", application="private-diff"),
                    stages=dict(source=dict(state="verified", evidence="diff", caller="public entry"),
                                recipe=dict(state="verified", evidence="report"),
                                installation=dict(state="excluded", evidence="sources only"),
                                observation=dict(state="blocked", task=self.a["task"], revision=1,
                                                 owner=self.a["owner"], evidence="requires a window")))

    def publish(self, report, code=0):
        """Pin the reviewed note without changing the action list or decisions."""
        digest = self.check()["criteria_sha256"]
        lines = self.criteria.read_text().splitlines()
        lines[1] = json.dumps(dict(json.loads(lines[1]), apex=report))
        self.criteria.write_text("\n".join(lines)+"\n")
        return self.pin("--previous-sha256", digest, code=code)

    def test_matched_lists_never_discharge_return(self):
        """Legacy false positive: all lists agree and omit the actual caller."""
        before = self.path.read_bytes()
        v = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertEqual(self.path.read_bytes(), before)
        self.assertFalse(v["ready"])
        self.assertIn("apex_review_missing", str(v["plan_check"]))
        self.assertEqual(v["next_checks"][0]["check"], "review_apex_before_wait")
        for event in ("UserPromptSubmit", "SubagentStop", "Stop"):
            payload = dict(self.stop, hook_event_name=event, turn_id="t", agent_id="c", agent_type="worker")
            out = str(hook(self.path, payload))
            self.assertIn("APEX", out)
            self.assertIn("PARENT-SUITE v1", out)
            self.assertNotIn("private-", out)
            self.assertEqual(hook(self.path, payload), {})

    def test_concrete_missing_successor(self):
        """A missing step is visible even if the plan, ledger and criteria omit it."""
        report = self.report()
        report["stages"]["source"] = dict(state="todo", task="reader", revision=1,
                                          owner="child", evidence="only a test calls it")
        self.publish(report)
        view = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertIn(dict(task="reader", revision=1, check="verify_missing_assignment_no_dispatch"),
                      view["next_checks"])
        self.assertEqual(view["ready"], [])
        self.assertNotIn("reader", str(hook(self.path, self.stop)))

    def test_new_delivery_invalidates_review(self):
        """A verified old report must not excuse a new return absent from all notes."""
        self.publish(self.report())
        self.assertTrue(self.cli("pending", "--next", "--require-wait")["plan_check"]["wait_allowed"])
        record(self.db, *self.scope, "second", 1, "ready", "mandate")
        self.cli("handoff", "--task", "second", "--revision", "1", "--receipt", "second-return")
        self.assertIn("apex_review_stale", str(self.cli("pending", "--next", "--require-wait", code=3)))

    def test_child_ack_is_not_application(self):
        """Start valid, then reject absent, malformed or aliased child evidence."""
        valid = self.report()
        self.publish(valid)
        self.assertTrue(self.check()["wait_allowed"])
        for change in (dict(ack=""), dict(application="private-ack"), dict(protection="old"),
                       dict(revision=True), dict(thread=self.scope[1])):
            broken = dict(valid, delivery=dict(valid["delivery"], **change))
            self.publish(broken, code=1)
            self.assertFalse(self.check()["wait_allowed"])
            self.publish(valid)
            self.assertTrue(self.check()["wait_allowed"])
        broken = dict(valid, stages=dict(valid["stages"], source=dict(state="verified", evidence="tests")))
        self.publish(broken, code=1)
        self.assertFalse(self.check()["wait_allowed"])

    def test_wrong_owner_or_revision_cannot_hide_work(self):
        """The hold must match both the original decision and its assigned owner."""
        report = self.report()
        for change in (dict(owner="someone else"), dict(revision=2)):
            different = dict(report["stages"]["observation"], **change)
            self.publish(dict(report, stages=dict(report["stages"], observation=different)))
            self.assertIn("apex_dependency_mismatch", str(self.check()["checks"]))
            self.assertFalse(self.check()["wait_allowed"])
        self.publish(report)
        self.assertTrue(self.check()["wait_allowed"])

    def test_execution_hold_never_hides_preparation(self):
        """Refuse the old false wait, identify independent work and recover."""
        report = self.report()
        self.publish(report)
        self.assertTrue(self.check()["wait_allowed"])
        stages = report["stages"]
        stages["recipe"] = dict(stages["observation"], evidence="execution deferred")
        self.publish(report)
        view = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertIn("apex_preparation_missing", str(view["plan_check"]["checks"]))
        self.assertEqual(view["next_checks"][0]["check"], "review_preparation_before_wait")
        self.assertNotIn("private-", str(hook(self.path, self.stop)))
        stages["preparation"] = dict(state="verified", evidence="reviewed selection")
        self.publish(report)
        self.assertTrue(self.check()["wait_allowed"])
        stages["preparation"] = dict(state="todo", task="selection", revision=1,
                                     owner="parent", evidence="missing independent case")
        self.publish(report)
        view = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertIn(dict(task="selection", revision=1, check="verify_missing_assignment_no_dispatch"),
                      view["next_checks"])
        self.assertFalse(view["ready"])
        stages["preparation"] = dict(state="verified", evidence="selection tied to source")
        self.publish(report)
        self.assertTrue(self.check()["wait_allowed"])
        stages["preparation"] = dict(stages["recipe"])
        self.publish(report)
        self.assertFalse(self.check()["wait_allowed"])
        stages["preparation"]["evidence"] = "same hold explicitly covers preparation"
        self.publish(report)
        self.assertTrue(self.check()["wait_allowed"])
