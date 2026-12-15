"""Exercise missed work and single reservation without a real client or sender."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

import test_plan_check as plans
import test_criteria as cases
from reprise import bind_plan, record


class ReviewTests(unittest.TestCase):
    """Reuse the portable private ledger and CLI fixtures, never the active profile."""
    cli = plans.PlanTests.cli
    write = plans.PlanTests.write
    check = plans.PlanTests.check

    def setUp(self):
        plans.PlanTests.setUp(self)
        self.write(self.a)
        bind_plan(self.db, self.scope, str(self.note))
        record(self.db, *self.scope, 'private-A', 1, 'external', 'hold')
        record(self.db, *self.scope, 'parent', 1, 'ready', 'source')
        self.cli('handoff', '--task', 'parent', '--revision', '1', '--receipt', 'result')
        self.pins = ['--task', 'missing', '--revision', '1', '--owner', 'private-child',
                     '--mandate', 'instruction', '--after-task', 'parent', '--after-revision', '2',
                     '--after-receipt', 'result', '--request-sha256', 'a'*64]
        self.criteria = self.root / "private-criteria.md"
        cases.CriteriaTests.contract(self, dict(self.a, result="outside"))
        self.cli("bind-criteria", "--file", str(self.criteria))
        cases.review_wait(self, "parent", "result")
        self.assertTrue(self.check()['wait_allowed'])
        self.assertTrue(self.cli('expect-review', *self.pins)['created'])
        self.assertEqual(self.check()['checks'][0]['check'], 'missing_review_in_both')

    def reserve(self, code=0, **changes):
        """Reserve against independent pins in another interpreter."""
        args = list(self.pins)
        for k, v in changes.items():
            args[args.index('--' + k) + 1] = v
        return self.cli('reserve-review', *args, '--idle-turn', 'last', code=code)

    def next_review(self, code, owner="private-child"):
        """Attempt distinct work against the same prior return on the disposable ledger."""
        pins = list(self.pins)
        pins[pins.index("--task")+1] = "second"
        pins[pins.index("--owner")+1] = owner
        pins[pins.index("--request-sha256")+1] = "b"*64
        self.cli("expect-review", *pins)
        return self.cli("reserve-review", *pins, "--idle-turn", "newest", code=code)

    def test_owner_after_return(self):
        self.assertTrue(self.reserve()["reserved"])
        self.cli("handoff", "--task", "missing", "--revision", "1", "--receipt", "delivery")
        self.assertTrue(self.next_review(0)["reserved"])

    def test_owner_after_label(self):
        self.assertTrue(self.reserve()["reserved"])
        record(self.db, *self.scope, "missing", 2, "delivered", "mere label")
        self.next_review(1)
        self.assertIn("reconcile_owner_before_reserving", str(self.check()["checks"]))

        from reprise import hook
        hint = str(hook(self.path, dict(self.stop, hook_event_name="UserPromptSubmit")))
        self.assertIn("réservation précédente", hint)
        self.assertNotIn("private-child", hint)
        self.assertNotIn("reserve-review", hint)

    def test_owner_released_only_after_reconciliation(self):
        self.assertTrue(self.reserve()["reserved"])
        self.next_review(1)
        self.cli("handoff", "--task", "missing", "--revision", "1", "--receipt", "delivery")
        self.assertTrue(self.next_review(0)["reserved"])

    def test_owner_after_withdrawal(self):
        self.assertTrue(self.reserve()["reserved"])
        record(self.db, *self.scope, "missing", 2, "withdrawn", "withdrawal")
        self.assertTrue(self.next_review(0)["reserved"])
        self.assertFalse(self.reserve()["reserved"])

    def test_owner_after_row_loss(self):
        self.assertTrue(self.reserve()["reserved"])
        with self.db:
            self.db.execute("DELETE FROM tasks WHERE project=? AND session=? AND task='missing'", self.scope)
        self.next_review(1)
        self.assertIn("check_owner_turn_no_resend", str(self.check()["checks"]))

    def test_ready_after_claim(self):
        self.assertTrue(self.reserve()["reserved"])
        record(self.db, *self.scope, "missing", 2, "ready", "new evidence")
        self.write(self.a, dict(self.b, task="missing", owner="private-child", revision=2))
        pending = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertEqual(pending["continuation"], "reconcile_reserved_review")
        self.assertNotIn("review_ready", str(pending))
        self.assertTrue(self.next_review(0, "another-child")["reserved"])

    def test_detect_reserve_restore(self):
        self.cli('pending', '--next', '--require-wait', code=3)
        self.assertFalse(self.cli('expect-review', *self.pins)['created'])
        with ThreadPoolExecutor(max_workers=2) as pool:
            outcomes = list(pool.map(lambda _: self.reserve(), range(2)))
        self.assertEqual(sum(r['reserved'] for r in outcomes), 1)
        self.assertFalse(self.reserve()['reserved'])
        self.assertIn('check_owner_turn_no_resend', str(self.check()['checks']))
        self.write(self.a, dict(self.b, task='missing', owner='private-child'))
        pending = self.cli('pending', '--next', '--require-wait', code=3)
        check = [dict(task='missing', revision=1, check='check_owner_turn_no_resend')]
        self.assertEqual(pending['plan_check']['checks'], check)
        self.assertEqual([x for x in pending['next_checks'] if x['task'] == 'missing'], check)
        self.assertEqual(pending['continuation'], 'reconcile_reserved_review')
        self.write(self.a)
        self.cli('handoff', '--task', 'missing', '--revision', '1', '--receipt', 'delivery')
        cases.review_wait(self, "missing", "delivery", "private-child")
        self.assertTrue(self.cli('pending', '--next', '--require-wait')['plan_check']['wait_allowed'])
        self.assertFalse(self.reserve()['reserved'])

    def test_stale_or_foreign(self):
        for k in ('owner', 'revision', 'request-sha256', 'mandate', 'after-receipt', 'after-revision'):
            self.reserve(code=1, **{k: '3' if 'revision' in k else 'b'*64})
        self.assertEqual(self.check()['checks'][0]['check'], 'missing_review_in_both')
        record(self.db, *self.scope, 'parent', 3, 'withdrawn', 'human')
        self.assertEqual(self.check()['checks'][0]['check'], 'reconcile_predecessor')
        self.reserve(code=1)

    def test_hold_and_no_implicit_delivery(self):
        self.write(self.a, dict(self.b, task='missing', state='human'))
        self.reserve(code=1)
        record(self.db, *self.scope, 'missing', 1, 'human', 'hold')
        cases.review_wait(self, "parent", "result")
        self.assertTrue(self.check()['wait_allowed'])
        self.reserve(code=1)
        record(self.db, *self.scope, 'missing', 2, 'delivered', 'mere label')
        self.write(self.a)
        self.assertFalse(self.check()['wait_allowed'])
        self.reserve(code=1)
        record(self.db, *self.scope, 'missing', 3, 'withdrawn', 'withdrawal')
        cases.review_wait(self, "parent", "result")
        self.assertTrue(self.check()['wait_allowed'])
        self.reserve(code=1)

    def test_hooks_private_and_idempotent(self):
        """Exercise actual JSON command on an isolated HOME, with and without turn id."""
        for n, props in enumerate(({}, {'turn_id': 'new'})):
            for event in ('UserPromptSubmit', 'PostToolUse', 'Stop'):
                payload = dict(self.stop, **props, tool_name='Agent', tool_use_id='t'+str(n))
                payload['hook_event_name'] = event
                def invoke():
                    return subprocess.run(
                        [sys.executable, '-I', str(Path(__file__).with_name('reprise.py')), 'hook'],
                        input=json.dumps(payload), check=True, capture_output=True, text=True,
                        cwd=self.root, env={**os.environ, 'HOME': str(self.root)}).stdout
                reply = invoke()
                self.assertIn('reserve-review', reply)
                for private in ('private-child', 'missing', 'a'*64):
                    self.assertNotIn(private, reply)
                if event == 'Stop':
                    self.assertEqual(json.loads(invoke()), {})
                    payload['stop_hook_active'] = True
                    self.assertEqual(json.loads(invoke()), {})
        self.assertTrue(self.reserve()['reserved'])


if __name__ == '__main__':
    unittest.main()
