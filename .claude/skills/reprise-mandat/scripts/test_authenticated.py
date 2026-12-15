"""Contrat de livraison Desktop sur données inventées et registre jetable."""
import unittest
from reprise import hook, record
import test_criteria as cases


class Desktop(unittest.TestCase):
    """No client, user account, connection or trigger outside the temporary scope."""
    cli, write, check = cases.CriteriaTests.cli, cases.CriteriaTests.write, cases.CriteriaTests.check
    contract, pin = cases.CriteriaTests.contract, cases.CriteriaTests.pin

    def setUp(self):
        cases.CriteriaTests.setUp(self)
        self.row=dict(self.a, proof='authenticated_desktop', result='private result')
        self.contract(self.row)
        self.pin()
        self.trace=dict(thread='observed-thread', before='turn1', after='turn2',
                        revision=1, task=self.row['task'], input_sha256='a'*64,
                        archive_sha256='b'*64, review='independent-review',
                        stop=False, human=False, complete_trace=True,
                        source='automatic', previous_group_empty=True,
                        messages=['desktop-message'], visible=True)
        for key,t in [('first',1),('second',20)]:
            self.trace[key]=dict(client=8,server=13,worker=16,ancestry=[16,14,13,8],
                start=t,authenticated=True,thread='observed-thread',profile='test-profile',
                input_sha256='a'*64, turn='turn1' if t==1 else 'turn2')
        import os, desktop_witness
        self.folder = self.root / "private-observer"
        self.folder.mkdir(mode=0o700)
        fd = os.open(self.folder,os.O_DIRECTORY | os.O_RDONLY)
        try:
            ack = desktop_witness.publish(fd, task=self.row["task"], revision=1,
                  first=self.trace["first"], attempt="attempt-one", step="read",
                  domain="c"*64, ticks=[5,4,3,1])
        finally:
            os.close(fd)
        self.trace["checkpoint"] = dict(ack, directory=str(self.folder))
        self.delivery=dict(self.row,revision=2,state='delivered',receipt='desktop-message',trace=self.trace)

    def back(self, code, receipt='desktop-message'):
        return self.cli('handoff','--task',self.a['task'],'--revision','1','--receipt',receipt,code=code)

    def test_scoped_wait_and_private_hooks(self):
        view=self.cli('pending','--next','--require-wait')
        self.assertTrue(view['plan_check']['wait_allowed'])
        self.assertEqual(view['next_checks'][0]['check'],'verify_authenticated_desktop')
        for event in ('UserPromptSubmit','Stop'):
            out=str(hook(self.path,dict(self.stop,hook_event_name=event,turn_id='T')))
            self.assertIn('fenêtre authentifiée',out)
            for hidden in ('private-A','private result','owner-A','proof-A'):self.assertNotIn(hidden,out)
        self.assertFalse(hook(self.path,dict(self.stop,turn_id='T')))

    def test_missing_receipt_and_unrelated_work(self):
        self.back(1,'merely-a-fixture')
        self.assertEqual(self.check()['waiting'][0]['revision'],1)
        record(self.db,*self.scope,'other',1,'ready','mandate')
        self.cli('handoff','--task','other','--revision','1','--receipt','other-proof')
        with self.assertRaises(ValueError):
            record(self.db,*self.scope,self.a['task'],2,'delivered','generic proof')

    def test_valid_return_and_drift(self):
        old=self.check()['criteria_sha256']
        self.contract(self.delivery)
        self.pin('--previous-sha256',old)
        self.back(1,'wrong')
        self.contract(self.row)
        self.back(1)
        self.contract(self.delivery)
        self.back(0)
        self.back(1)
        self.assertFalse(any(c['check']=='result_receipt_mismatch' for c in self.check()['checks']))

    def test_cli_status_is_not_a_receipt(self):
        """Refuse a direct status change through the CLI with a safe diagnostic."""
        import os, subprocess, sys
        from pathlib import Path
        run=subprocess.run([sys.executable,'-IB',str(Path(__file__).with_name('reprise.py')),
            'record','--session','local','--task',self.a['task'],'--revision','2',
            '--state','delivered','--evidence','private receipt'],cwd=self.root,
            env={**os.environ,'HOME':str(self.root)},capture_output=True,text=True)
        self.assertEqual(run.returncode,1)
        self.assertIn('verified Desktop receipt',run.stderr)
        self.assertNotIn('Traceback',run.stderr)
        self.assertNotIn('private receipt',run.stderr)
        self.assertEqual(self.check()['waiting'][0]['revision'],1)

    def test_partial_or_assisted(self):
        old=self.check()['criteria_sha256']
        for field,bad in [('human',True),('stop',None),('visible',1),('source','manual'),
                          ('complete_trace',False),('previous_group_empty',False),('before','turn2'),
                          ('messages',['desktop-message']*2),('review','desktop-message'),
                          ('revision',True),('archive_sha256','bad'),('task','other')]:
            with self.subTest(field=field):
                self.contract(dict(self.delivery,trace=dict(self.trace,**{field:bad})))
                self.pin('--previous-sha256',old,code=1)
        for field,bad in [('server',9),('worker',True),('thread','other'),('authenticated',False),
                          ('start',1),('profile','other'),('ancestry',[16,13,13,8]),('input_sha256','c'*64)]:
            with self.subTest(field=field):
                self.contract(dict(self.delivery,trace=dict(self.trace,second=dict(self.trace['second'],**{field:bad}))))
                self.pin('--previous-sha256',old,code=1)

    def test_no_downgrade(self):
        old=self.check()['criteria_sha256']
        self.contract(dict(self.a,result='ordinary'))
        self.pin('--previous-sha256',old,code=1)
        self.back(1)

    def test_missing_durable_witness(self):
        """A consistent later trace alone must not deliver the task."""
        old = self.check()['criteria_sha256']
        self.contract(dict(self.delivery, trace={k:v for k,v in self.trace.items() if k != 'checkpoint'}))
        self.pin('--previous-sha256',old)
        self.back(1)
        self.assertEqual(self.check()['waiting'][0]['revision'],1)

    def test_changed_source_before_delivery(self):
        """A reviewed note replaced before handoff requires reconciliation."""
        import json, wait_watch
        ref = self.root / 'external.md'
        ref.write_text('reviewed')
        ref.chmod(0o600)
        old = self.check()['criteria_sha256']
        self.contract(self.delivery)
        lines = self.criteria.read_text().splitlines()
        lines[1] = json.dumps(dict(json.loads(lines[1]),sources={str(ref):wait_watch.identity(str(ref))}))
        self.criteria.write_text('\n'.join(lines)+'\n')
        self.pin('--previous-sha256',old)
        ref.write_text('changed')
        self.back(1)

    def test_removed_after_review(self):
        """Refuse a lost file, retain the original revision, then verify its recovery."""
        old = self.check()['criteria_sha256']
        self.contract(self.delivery)
        self.pin('--previous-sha256', old)
        file = self.folder / "desktop-first.json"
        moved = file.rename(self.folder / 'retained')
        self.back(1)
        file.symlink_to(moved)
        self.back(1)
        file.unlink()
        moved.rename(file)
        self.back(0)

    def test_mismatch_and_recovery(self):
        """A switched observation or attempt cannot deliver or consume a revision."""
        old = self.check()['criteria_sha256']
        for field, value in [('attempt', 'alternate'), ('ticks', [6,4,3,1]), ('sha256', 'd'*64)]:
            proof = dict(self.trace['checkpoint'], **{field:value})
            self.contract(dict(self.delivery, trace=dict(self.trace, checkpoint=proof)))
            old = self.pin('--previous-sha256',old)['criteria_sha256']
            self.back(1)
        self.contract(self.delivery)
        self.pin('--previous-sha256',old)
        self.back(0)
