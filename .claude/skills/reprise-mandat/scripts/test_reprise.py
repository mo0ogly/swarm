"""Reproduce the observed pause/ready split and its stale, replay and cross-session boundaries."""
import json
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import tempfile
import unittest
from reprise import connect, record, hook
class Reprise(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.path=Path(self.tmp.name)/'ledger.sqlite'
        self.db=connect(self.path)
        self.event=dict(session_id='s',cwd=self.tmp.name,hook_event_name='Stop',stop_hook_active=False)
    def tearDown(self):
        self.db.close();self.tmp.cleanup()
    def task(self,key,state,rev=1):
        record(self.db,self.tmp.name,'s',key,rev,state,'receipt-'+str(rev))
    def test_build_hold_with_ready_independent_review(self):
        """Check an unbound plan once, then honor only a genuinely new reminder."""
        self.task('build','human');self.task('PR','external');self.task('P7','withdrawn')
        self.assertIn('Plan non lié', hook(self.path,self.event)['reason'])
        self.assertEqual(hook(self.path,self.event),{})
        self.task('review','ready');self.assertEqual(hook(self.path,self.event)['decision'],'block')
        self.assertEqual(self.db.execute("SELECT state FROM tasks WHERE task='build'").fetchone(),('human',))
    def test_stop_reports_outstanding_work_without_leaking_evidence(self):
        """One Stop reports remaining work, including a consumed ready record."""
        self.task("private-ready", "ready")
        self.task("private-human", "human")
        self.task("private-external", "external")
        self.task("private-delivered", "delivered")
        with self.db:
            self.db.execute("UPDATE tasks SET available=0 WHERE task='private-ready'")
        record(self.db, self.tmp.name, "other", "other-task", 1, "ready", "other evidence")
        event = self.event | {"turn_id": "review-turn"}
        reply = hook(self.path, event)
        self.assertEqual(reply["decision"], "block")
        self.assertIn("1 prête(s), 1 en attente humaine, 1 en attente externe", reply["reason"])
        self.assertIn("Dès que la remise est vérifiée", reply["reason"])
        self.assertNotIn("private-", reply["reason"])
        self.assertNotIn("receipt-", reply["reason"])
        self.assertEqual(hook(self.path, event), {})
        self.assertEqual(self.db.execute(
            "SELECT state,available FROM tasks WHERE task='private-ready'"
        ).fetchone(), ("ready", 0))

    def test_duplicate_delivery_and_repeated_stop(self):
        self.task('review','ready');hook(self.path,self.event);self.task('review','ready')
        self.assertEqual(hook(self.path,self.event),{})
    def test_new_human_instruction_and_delayed_event(self):
        self.task('review','ready');hook(self.path,self.event|{'hook_event_name':'UserPromptSubmit'})
        self.task('review','ready');self.assertIn('Contrôle de fin de tour',hook(self.path,self.event)['reason']);self.assertEqual(hook(self.path,self.event),{})
        self.task('review','withdrawn',2)
        with self.assertRaises(ValueError):self.task('review','ready',1)
        with self.assertRaises(ValueError):self.task('review','ready',2)
        self.assertEqual(hook(self.path,self.event),{})
    def test_prompt_supplies_reconciliation_without_a_task(self):
        """An empty or absent register still supplies the documented prompt context."""
        event = self.event | {'hook_event_name': 'UserPromptSubmit'}
        for path in (self.path, self.path.with_name('absent')):
            with self.subTest(path=path):
                result = hook(path, event)['hookSpecificOutput']
                self.assertEqual(result['hookEventName'], 'UserPromptSubmit')
                self.assertIn('dernier mandat', result['additionalContext'])
                self.assertIn('retraits', result['additionalContext'])
                self.assertEqual(set(result), {'hookEventName', 'additionalContext'})
        self.assertTrue(self.path.with_name('absent').exists())

    def test_native_empty_scope_stop(self):
        """An empty scope requests a mandate check, respecting continuation and hold."""
        event = self.event | {'transcript_path': None}
        for path in (self.path, self.path.with_name('absent')):
            self.assertEqual(hook(path, event)['decision'], 'block')
            self.assertEqual(hook(path, event | {'stop_hook_active': True}), {})
        self.task('review', 'human')
        self.assertEqual(hook(self.path, event), {})

    def test_scope_and_loop(self):
        self.task('review','ready')
        for change in [{'session_id':'other'},{'cwd':'/'}]:
            self.assertIn('Contrôle de fin de tour',hook(self.path,self.event|change)['reason'])
        for change in [{'stop_hook_active':True},{'hook_event_name':'Interrupt'}]:
            self.assertEqual(hook(self.path,self.event|change),{})
        self.assertIn('decision',hook(self.path,self.event))
    def test_concurrent_consumers_and_reopen(self):
        self.task('review','ready')
        with ThreadPoolExecutor(4) as executor:
            outcomes=list(executor.map(lambda _:hook(self.path,self.event),range(4)))
        self.assertEqual(sum(bool(v) for v in outcomes),1)
        self.assertEqual(hook(self.path,self.event),{})
    def test_absent_store_and_new_revision(self):
        """Always inspect open dependencies once without unblocking them."""
        self.assertIn('Contrôle de fin de tour',hook(self.path.with_name('absent'),self.event)['reason'])
        self.task('review','external')
        self.assertIn('--require-wait', hook(self.path,self.event)['reason'])
        self.assertEqual(hook(self.path,self.event),{})
        self.task('review','ready',2);self.assertIn('decision',hook(self.path,self.event))
if __name__=='__main__':unittest.main(verbosity=2)
