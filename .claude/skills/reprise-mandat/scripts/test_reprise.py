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
        self.task('build','human');self.task('PR','external');self.task('P7','withdrawn');self.assertEqual(hook(self.path,self.event),{})
        self.task('review','ready');self.assertEqual(hook(self.path,self.event)['decision'],'block')
        self.assertEqual(self.db.execute("SELECT state FROM tasks WHERE task='build'").fetchone(),('human',))
    def test_duplicate_delivery_and_repeated_stop(self):
        self.task('review','ready');hook(self.path,self.event);self.task('review','ready')
        self.assertEqual(hook(self.path,self.event),{})
    def test_new_human_instruction_and_delayed_event(self):
        self.task('review','ready');hook(self.path,self.event|{'hook_event_name':'UserPromptSubmit'})
        self.task('review','ready');self.assertEqual(hook(self.path,self.event),{})
        self.task('review','withdrawn',2)
        with self.assertRaises(ValueError):self.task('review','ready',1)
        with self.assertRaises(ValueError):self.task('review','ready',2)
        self.assertEqual(hook(self.path,self.event),{})
    def test_scope_and_loop(self):
        self.task('review','ready')
        for change in [{'session_id':'other'},{'cwd':'/'},{'stop_hook_active':True},{'hook_event_name':'Interrupt'}]:
            self.assertEqual(hook(self.path,self.event|change),{})
        self.assertIn('decision',hook(self.path,self.event))
    def test_concurrent_consumers_and_reopen(self):
        self.task('review','ready')
        with ThreadPoolExecutor(4) as executor:
            outcomes=list(executor.map(lambda _:hook(self.path,self.event),range(4)))
        self.assertEqual(sum(bool(v) for v in outcomes),1)
        self.assertEqual(hook(self.path,self.event),{})
    def test_absent_store_and_new_revision(self):
        self.assertEqual(hook(self.path.with_name('absent'),self.event),{})
        self.task('review','external');self.assertEqual(hook(self.path,self.event),{})
        self.task('review','ready',2);self.assertIn('decision',hook(self.path,self.event))
if __name__=='__main__':unittest.main(verbosity=2)
