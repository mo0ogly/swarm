"""Contre-exemples pour une trace isolée fictive. Aucune application lancée."""
import json
import unittest
from desktop_restart import unique, verify


def fixture():
    """Construire un témoin cohérent, avec réutilisation légitime du PID local."""
    task = dict(task='audit', revision=1, step='read', sha256='a'*64)
    pins = dict(desktop='b'*64, server='c'*64, assets='d'*64)
    receipt = dict(**task, recipe='demo', owner='fixture-observer', outcome='PASS')
    def spaces(n):
        return {key: f'{key}:[{n}]' for key in ('pid', 'net', 'ipc', 'mnt', 'user')}
    entries = [dict(event='controller', ns=spaces(1), fresh=True, profile=[1, 2],
                    binaries={'/app/gui': pins['desktop'], '/app/resources/codex': pins['server'],
                              '/app/resources/app.asar': pins['assets']})]
    for seq in (1, 2):
        entries.extend([
            dict(event='isolated', seq=seq, ns=spaces(seq+1)),
            dict(event='started', seq=seq, pid=3),
            dict(event='visible', seq=seq, identity=dict(pid=3, ticks=seq, exe='/app/gui'),
                 servers=[dict(pid=6, ticks=seq, exe='/app/resources/codex')],
                 windows=[dict(id='abc', klass='test')]),
            dict(event='checkpoint', seq=seq, **task) if seq == 1
            else dict(event='receipt', seq=seq, **receipt),
            dict(event='exited', seq=seq, rc=-9 if seq == 1 else 0),
            dict(event='reaped', seq=seq, profile=[1, 2])])
    entries.append(dict(event='complete'))
    for i, event in enumerate(entries, 1):
        event['time'] = i
    return entries, task, pins, receipt, 'demo'


class RestartTest(unittest.TestCase):
    def test_witness(self):
        result = verify(*fixture())
        self.assertTrue(result['desktop_restart'])
        self.assertEqual(result['native_thread'], 'unverified')
        self.assertEqual(result['observer_receipts'], 1)

    def test_refusals(self):
        for name, change in (
            ('empty', lambda e: e.clear()),
            ('lost', lambda e: e.pop(6)),
            ('duplicate', lambda e: e.insert(11, e[10])),
            ('same namespace', lambda e: e[7].update(ns=e[1]['ns'])),
            ('same clock', lambda e: e[9].update(time=e[8]['time'])),
            ('wrong profile', lambda e: e[12].update(profile=[9, 2])),
            ('profile already used', lambda e: e[0].update(fresh=False)),
            ('wrong client', lambda e: e[0]['binaries'].update({'/app/gui': 'e'*64})),
            ('no window', lambda e: e[9].update(windows=[])),
            ('no server', lambda e: e[3].update(servers=[])),
            ('old task', lambda e: e[4].update(revision=2)),
            ('boolean', lambda e: e[4].update(revision=True)),
            ('foreign source', lambda e: e[10].update(sha256='f'*64)),
            ('clean exit', lambda e: e[5].update(rc=0)),
            ('wrong identity', lambda e: e[9]['identity'].update(ticks=1)),
            ('invented author', lambda e: e[10].update(owner='native'))):
            with self.subTest(case=name):
                events, *args = fixture()
                verify(events, *args)
                change(events)
                with self.assertRaises(ValueError):
                    verify(events, *args)
                verify(*fixture())

    def test_receipt(self):
        events, task, pins, receipt, recipe = fixture()
        verify(*fixture())
        with self.assertRaises(ValueError):
            verify(events, task, pins, dict(receipt, revision=3), recipe)
        with self.assertRaises(ValueError):
            verify(events, task, pins, receipt, 'foreign')

    def test_duplicate_keys(self):
        self.assertEqual(json.loads('{"id":1}', object_pairs_hook=unique), {'id': 1})
        with self.assertRaises(ValueError):
            json.loads('{"id":1,"id":2}', object_pairs_hook=unique)


if __name__ == '__main__':
    unittest.main()
