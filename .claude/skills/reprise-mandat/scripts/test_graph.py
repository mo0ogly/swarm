"""Scoped graph decisions through the public CLI and hook, with disposable ledgers."""
import unittest
import test_criteria as cases
from reprise import hook, record


def node(**changes):
    """Make one bounded review with no implicit retry or execution grant."""
    return dict(dict(role="worker", input="source", output="selection", scope="private file",
                     check="test name matches", impact="contained", requires=[], verdict="pending"),
                **changes)


class GraphTests(unittest.TestCase):
    """Exercise the current session only, with no external producer."""
    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        cases.CriteriaTests.setUp(self)
        self.wait = dict(self.a, result="window", unit=node())
        self.edge = dict(task="private-A", revision=1, output="selection")
        self.args = ("pending", "--next", "--require-wait")

    def test_graph_hook(self):
        self.contract(self.wait)
        self.pin()
        self.assertTrue(self.cli(*self.args)["plan_check"]["wait_allowed"])
        self.assertIn("BOUCLES-GRAPHE", str(hook(self.path, dict(self.stop, turn_id="first"))))
        self.change(node(verdict="fail", reason="wrong", evidence="trace", attempts=1, limit=3))
        self.assertIn("graph_correct_scope", str(self.cli(*self.args, code=3)["next_checks"]))
        msg = str(hook(self.path, dict(self.stop, turn_id="second", hook_event_name="UserPromptSubmit")))
        self.assertIn("Limiter la correction à la branche refusée", msg)
        self.assertIn("0 reçu(s) vérifié(s) sur 1", msg)
        self.assertNotIn("private file", msg)
        self.assertNotIn("private-A", msg)

    def change(self, unit):
        """Re-pin an edited criterion against its previous digest."""
        sha = self.check()["criteria_sha256"]
        self.contract(dict(self.wait, unit=unit))
        self.pin("--previous-sha256", sha)

    def test_budget_uncertainty(self):
        self.contract(self.wait)
        self.pin()
        for verdict, budget, code in [
                ("fail", {}, "graph_review_budget"),
                ("fail", dict(attempts=3, limit=3), "graph_replan"),
                ("uncertain", {}, "graph_reconcile_no_replay")]:
            self.change(node(verdict=verdict, reason="lost", evidence="trace", **budget))
            self.assertIn(code, str(self.cli(*self.args, code=3)["next_checks"]))
        self.change(node())
        self.assertTrue(self.cli(*self.args)["plan_check"]["wait_allowed"])

    def test_edge_contract(self):
        self.contract(self.wait, dict(self.row, unit=node(requires=[self.edge])))
        self.pin()
        sha = self.check()["criteria_sha256"]
        for edge in (dict(self.edge, revision=2), dict(self.edge, output="other"),
                     dict(self.edge, task="missing"), dict(self.edge, revision=True)):
            self.contract(self.wait, dict(self.row, unit=node(requires=[edge])))
            self.pin("--previous-sha256", sha, code=1)
        self.contract(dict(self.wait, unit=node(requires=[dict(self.edge, task=self.row["task"])])),
                      dict(self.row, unit=node(requires=[self.edge])))
        self.pin("--previous-sha256", sha, code=1)

    def test_independent_branch(self):
        other = dict(self.row, task="free", unit=node(role="code"))
        self.contract(self.wait, dict(self.row, unit=node(requires=[self.edge])), other)
        self.pin()
        for task in (self.row["task"], "free"):
            record(self.db, *self.scope, task, 1, "ready", "mandate")
        view = self.cli(*self.args, code=3)
        blocked = [r["task"] for r in view["next_checks"] if r["check"] == "graph_wait_input"]
        self.assertEqual(blocked, [self.row["task"]])
        self.assertEqual(view["continuation"], "review_ready_now")
        self.assertEqual({r["task"] for r in view["ready"]}, {"free", self.row["task"]})

    def test_return_and_learning(self):
        record(self.db, *self.scope, self.row["task"], 1, "ready", "mandate")
        self.cli("handoff", "--task", self.row["task"], "--revision", "1", "--receipt", "actual")
        target = dict(self.wait, unit=node(role="splitter", reuse=self.row["task"],
                      requires=[dict(self.edge, task=self.row["task"], revision=2)]))
        producer = dict(self.row, state="delivered", revision=2, receipt="actual")
        def observe(unit, receipt="actual"):
            sha = self.check().get("criteria_sha256")
            self.contract(target, dict(producer, unit=unit, receipt=receipt))
            self.pin(*(["--previous-sha256", sha] if sha else []))
            return self.check()
        good = node(verdict="pass", first_action="read", evidence="trace", lesson="preserve kwargs")
        self.assertEqual(observe(good)["graph"]["accepted"], 1)
        self.assertIn("graph_check_receipt", str(observe(good, "wrong")))
        self.assertIn("graph_check_action", str(observe(dict(good, first_action="actual"))))
        del good["lesson"]
        self.assertIn("graph_missing_lesson", str(observe(good)))

    def test_impact_and_transitive(self):
        from graph_check import audit
        root = node(role="gate", impact="irreversible", verdict="pass", first_action="read",
                    evidence="proof", trajectory="stable", rollback="reviewed")
        rows = {"private-A": dict(self.wait, state="delivered", receipt="ack", unit=root),
                "mid": dict(self.wait, unit=node(requires=[self.edge])),
                "last": dict(self.wait, unit=node(requires=[dict(self.edge, task="mid")]))}
        codes = lambda: [r["check"] for r in audit(rows, {"private-A"})[0]]
        self.assertEqual(codes(), ["graph_human_only", "graph_wait_input", "graph_wait_input"])
        root.update(verdict="fail", reason="wrong", attempts=1, limit=3)
        self.assertEqual(codes()[0], "graph_human_only")
        root.update(verdict="pass")
        root["decision"] = "reference"
        self.assertEqual(codes(), ["graph_wait_input"])
        root.update(impact="shared")
        del root["trajectory"]
        self.assertIn("graph_review_history", codes())
        root.update(verdict="uncertain")
        self.assertIn("graph_reconcile_no_replay", codes())

    def test_invalid_budget_and_claim(self):
        self.contract(self.wait)
        self.pin()
        sha = self.check()["criteria_sha256"]
        for invalid in [dict(attempts=True, limit=3), dict(limit=1), dict(scope=""),
                        dict(confidence=1), dict(reuse="other"), dict(role="execute")]:
            self.contract(dict(self.wait, unit=node(**invalid)))
            self.pin("--previous-sha256", sha, code=1)
        self.contract(self.wait)
        self.assertEqual(self.check()["criteria_sha256"], sha)
