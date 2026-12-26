"""Private acceptance criteria remain independent of the two operational lists."""
import json
import unittest
from reprise import hook, record
import test_plan_check as plans


def review_wait(case, task, receipt, child=None):
    """Supply a separate scoped documentary assessment for an old fixture.

    Keep the original refusal and success checks. This helper only handles
    synthetic review assignments and never calls a client.
    """
    state = case.check()
    case.assertFalse(state["wait_allowed"])
    case.assertIn(state["checks"][0]["check"], ("apex_review_missing", "apex_review_stale"))
    case.assertEqual(state["apex_return"], {"task": task, "revision": 2})
    delivery = dict(mode="local", task=task, revision=2, receipt=receipt)
    if child:
        delivery.update(mode="delegated", thread=child, turn="private-turn",
                        protection="PARENT-SUITE v1", ack="fixture ack", application="fixture diff")
    report = dict(snapshot=state["apex_snapshot"], analysis="fixture", plan="review",
                  delivery=delivery, stages={
                      name: dict(state="excluded", evidence="document review only")
                      for name in ("source", "recipe", "installation", "observation")})
    data = case.criteria.read_text().splitlines()
    data[1] = json.dumps(dict(json.loads(data[1]), apex=report))
    case.criteria.write_text("\n".join(data)+"\n")
    case.cli("bind-criteria", "--file", str(case.criteria),
             "--previous-sha256", state["criteria_sha256"])


class CriteriaTests(unittest.TestCase):
    """Use a disposable home and the CLI, without calling a live client."""
    cli, write, check = plans.PlanTests.cli, plans.PlanTests.write, plans.PlanTests.check

    def setUp(self):
        plans.PlanTests.setUp(self)
        self.write(self.a)
        record(self.db,*self.scope,'private-A',1,'external','owner evidence')
        self.cli('bind-plan','--file',str(self.note))
        self.criteria = self.root / "private-criteria.md"
        self.row = dict(self.b, task="private-criterion", state="required", result="private result")
        self.contract(self.row)

    def contract(self,*rows):
        """Keep expected outcomes outside the action plan, on the same project and session."""
        data = dict(version=1,project=self.scope[0],session=self.scope[1],criteria=rows)
        self.criteria.write_text("```reprise-criteria\n"+json.dumps(data)+"\n```\n")
        self.criteria.chmod(0o600)

    def pin(self, *args, code=0):
        """Commit a reviewed criteria block only via the public command."""
        return self.cli("bind-criteria","--file",str(self.criteria),*args,code=code)

    def test_missing_and_hooks(self):
        """Require APEX even on a matching wait before any handoff or open criterion."""
        before = self.cli("pending", "--next", "--require-wait")
        self.assertTrue(before["plan_check"]["wait_allowed"])
        self.assertIn("APEX", before["apex_check"])
        self.assertIn("PARENT-SUITE v1", before["apex_check"])
        self.assertNotIn("private-A", before["apex_check"])
        self.pin()
        v=self.cli('pending','--next','--require-wait',code=3)
        self.assertIn('result_not_planned',str(v['plan_check']))
        self.assertEqual(v['continuation'],'review_open_results')
        for event in ('UserPromptSubmit','Stop'):
            reply=str(hook(self.path,dict(self.stop,hook_event_name=event,turn_id='case')))
            self.assertIn('résultat attendu',reply)
            for s in ('private-criterion','private result','owner-B','proof-B'):
                self.assertNotIn(s,reply)
        self.assertFalse(hook(self.path,dict(self.stop,turn_id='case')))

    def test_return_requires_receipt(self):
        self.pin()
        record(self.db,*self.scope,self.row['task'],1,'ready','mandate')
        self.cli('handoff','--task',self.row['task'],'--revision','1','--receipt','actual')
        self.assertFalse(self.check()['wait_allowed'])
        self.contract(dict(self.row,state="delivered",receipt="wrong"))
        self.pin("--previous-sha256",self.check()["criteria_sha256"],code=1)
        self.contract(dict(self.row,state="delivered",revision=2,receipt="wrong"))
        self.pin('--previous-sha256',self.check()['criteria_sha256'])
        self.assertIn('result_receipt_mismatch',str(self.check()))
        self.contract(dict(self.row,state="delivered",revision=2,receipt="actual"))
        self.pin('--previous-sha256',self.check()['criteria_sha256'])
        review_wait(self, self.row["task"], "actual")
        self.assertTrue(self.check()['wait_allowed'])

    def test_source_drift_keeps_independent_graph_receipts(self):
        """A missing or changed note blocks waiting, even when the graph is complete."""
        from wait_watch import identity

        source = self.root / "linked.md"
        source.write_text("original")
        unit = dict(role="worker", input="source", output="proof", scope="fixture",
                    check="receipt", impact="contained", requires=[], verdict="pass",
                    first_action="read", evidence="trace")
        producer = dict(self.row, state="delivered", revision=2, receipt="actual", unit=unit)
        edge = dict(task=producer["task"], revision=2, output="proof")
        consumer = dict(producer, task="consumer", receipt="second",
                        unit=dict(unit, requires=[edge]))
        for row in (producer, consumer):
            record(self.db, *self.scope, row["task"], 1, "ready", "mandate")
            self.cli("handoff", "--task", row["task"], "--revision", "1",
                     "--receipt", row["receipt"])

        def bind(first, *args):
            """Pin the same linked note alongside the two fixture deliveries."""
            self.contract(dict(self.a, result="outside"), first, consumer)
            lines = self.criteria.read_text().splitlines()
            lines[1] = json.dumps(dict(json.loads(lines[1]), sources={str(source): identity(str(source))}))
            self.criteria.write_text("\n".join(lines) + "\n")
            return self.pin(*args)["criteria_sha256"]

        pin = bind(dict(producer, receipt="wrong"))
        self.assertEqual(self.check()["graph"]["accepted"], 0)
        self.assertIn("graph_wait_input", str(self.check()["checks"]))
        bind(producer, "--previous-sha256", pin)
        self.assertEqual(self.check()["graph"]["accepted"], 2)

        for change, reason in ((lambda: source.write_text("updated note"), "result_input_changed"),
                               (source.unlink, "result_input_unavailable")):
            change()
            view = self.cli("pending", "--next", "--require-wait", code=3)
            check = view["plan_check"]
            self.assertEqual(check["graph"], dict(declared=2, accepted=2, review=0))
            self.assertEqual(check["checks"], [dict(source_index=1, check=reason)])
            self.assertFalse(check["wait_allowed"])
            self.assertEqual(view["coordination"]["sources"], [1])
            self.assertEqual(view["ready"], [])

    def test_no_wait_on_substituted_hold(self):
        """A matching external dependency cannot silently replace a required result."""
        self.contract(dict(self.a, state="required", result="independent proof"))
        self.pin()
        v=self.cli("pending","--next","--require-wait",code=3)
        self.assertIn("result_unconfirmed", str(v["plan_check"]))
        self.assertFalse(v["ready"])

    def test_external_only_if_exact(self):
        self.contract(dict(self.a,result='outside'))
        self.pin()
        self.assertTrue(self.check()['wait_allowed'])
        for key in ('trigger','owner'):
            self.write(dict(self.a,**{key:'drift'}))
            self.assertIn('result_dependency_mismatch',str(self.check()))
        self.write(self.a)
        self.assertTrue(self.check()['wait_allowed'])

    def test_loss_or_revision_change(self):
        old=self.pin()['criteria_sha256']
        self.contract(dict(self.a,result='outside'))
        self.assertFalse(self.check()['wait_allowed'])
        self.pin(code=1)
        self.pin('--previous-sha256','a'*64,code=1)
        self.pin('--previous-sha256',old)
        self.assertTrue(self.check()['wait_allowed'])
        self.criteria.unlink()
        self.assertFalse(self.check()['wait_allowed'])

    def test_malformed_or_foreign(self):
        for rows in [(self.row,self.row), (dict(self.row,revision=True),), (dict(self.row,result=' '),), ()]:
            self.contract(*rows)
            self.pin(code=1)
        self.contract(self.row)
        self.criteria.write_text(self.criteria.read_text().replace('"local"', '"another"'))
        self.pin(code=1)

    def test_missing_successor(self):
        """Show work absent in both lists and remove the hint on exact assignment."""
        from plan_check import plan_hint
        self.pin()
        v=self.cli("pending","--next","--require-wait",code=3)
        check=dict(task=self.row["task"],revision=1,check="verify_missing_assignment_no_dispatch")
        self.assertIn(check,v["next_checks"])
        hint=plan_hint(v["plan_check"])
        self.assertIn("suite omise",hint)
        self.assertNotIn(check["task"],hint)
        self.write(self.a,dict(self.b,task=check["task"]))
        record(self.db,*self.scope,check["task"],1,"ready","mandate")
        current=self.cli("pending","--next","--require-wait",code=3)
        self.assertEqual([x["check"] for x in current["next_checks"] if x["task"]==check["task"]],
                         ["recheck_authority_and_effects"])

    def test_orphan_candidate(self):
        """A criterion with a plan candidate but no decision needs just one check."""
        self.pin()
        self.write(self.a,dict(self.b,task=self.row["task"]))
        v=self.cli("pending","--next","--require-wait",code=3)
        self.assertEqual([x for x in v["next_checks"] if x["task"]==self.row["task"]],
                         [dict(task=self.row["task"],revision=1,check="verify_missing_assignment_no_dispatch")])
        self.assertEqual(v["ready"],[])

    def test_idle_turns_without_submit(self):
        """Suppress only unchanged waits, keeping new user and child events visible."""
        self.contract(dict(self.a, result="outside"))
        self.pin()
        self.assertTrue(self.check()["wait_allowed"])
        def stop(turn):
            return hook(self.path, dict(self.stop, turn_id=turn))
        self.assertEqual(stop("first")["decision"], "block")
        self.assertEqual(stop("second"), {})
        self.assertEqual(stop("second"), {})
        self.assertEqual(stop("third"), {})
        hook(self.path, dict(self.stop, hook_event_name="UserPromptSubmit", turn_id="user"))
        self.assertEqual(stop("late"), {})
        self.assertEqual(stop("user")["decision"], "block")
        self.assertEqual(stop("after-user")["decision"], "block")
        self.assertEqual(stop("quiet"), {})
        child = dict(self.stop, hook_event_name="SubagentStop", agent_type="review",
                     agent_id="child", turn_id="child-turn")
        self.assertEqual(hook(self.path, child)["decision"], "block")
        self.assertEqual(stop("after-child")["decision"], "block")
        self.assertEqual(stop("unchanged"), {})
        self.assertFalse(self.check()["checks"])

    def test_wait_drift_and_new_ready(self):
        """Keep missing criteria, changed decisions and even consumed ready tasks visible."""
        def stop(turn):
            return hook(self.path, dict(self.stop, turn_id=turn))
        for turn in ("unpinned", "still-unpinned"):
            self.assertEqual(stop(turn)["decision"], "block")
        self.contract(dict(self.a, result="outside"))
        self.pin()
        self.assertEqual(stop("baseline")["decision"], "block")
        self.assertEqual(stop("stable"), {})
        self.write(dict(self.a, owner="other"))
        self.assertEqual(stop("drift")["decision"], "block")
        self.write(self.a)
        self.assertEqual(stop("recovery")["decision"], "block")
        self.assertEqual(stop("confirmed"), {})
        record(self.db, *self.scope, "new", 1, "ready", "mandate")
        self.assertIn("déclarée prête", stop("work")["reason"])
        self.assertEqual(stop("work"), {})
        self.assertEqual(stop("unresolved")["decision"], "block")
        self.assertFalse(self.check()["wait_allowed"])

    def test_idle_wait_process_and_policy(self):
        """Use real JSON stdin in separate processes and notice a policy revision."""
        import os
        import subprocess
        import sys
        from pathlib import Path
        from gates import initialize

        self.contract(dict(self.a, result="outside"))
        self.pin()
        def stop(turn):
            event = dict(self.stop, turn_id=turn)
            result = subprocess.run(
                [sys.executable, "-IB", str(Path(__file__).with_name("reprise.py")), "hook"],
                env={**os.environ, "HOME": str(self.root)}, cwd=self.root,
                text=True, capture_output=True, input=json.dumps(event), check=True)
            self.assertEqual(result.stderr, "")
            self.assertNotIn("private-A", result.stdout)
            return json.loads(result.stdout)
        self.assertEqual(stop("before")["decision"], "block")
        self.assertEqual(stop("again"), {})
        with self.db:
            initialize(self.db)
            self.db.execute("INSERT INTO human_policies VALUES(?,?,?,?,?,?,?,?)",
                            (self.scope[0], "plan", "owner", 1, "test", "allow", "ref", "proof"))
        self.assertEqual(stop("changed")["decision"], "block")
        self.assertEqual(stop("same"), {})

    def test_wait_is_not_completion(self):
        """A legitimate external wait keeps the residual-work reminder private."""
        from plan_check import plan_hint
        self.contract(dict(self.a,result="outside"))
        self.pin()
        v=self.cli("pending","--next","--require-wait")
        self.assertTrue(v["plan_check"]["wait_allowed"])
        hint=plan_hint(v["plan_check"])
        self.assertIn("dernière remise",hint)
        self.assertNotIn("owner-A",hint)
        self.assertEqual([x["task"] for x in v["next_checks"]],[self.a["task"]])
