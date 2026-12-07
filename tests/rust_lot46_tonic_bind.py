#!/usr/bin/env python3
"""Lot 46: Tonic/UDS bind to the engine mission receiver on one real Root.

FR — Prépare un vrai agent natif terminé par la CLI publique (fixture du relais
de rapport), puis exerce `q05-engine-server`, qui prend lui-même le bail natif
de mission et appelle `relay_mission_report` à chaque dépôt gRPC. Cas, dans
l'ordre et sur la même racine :
  0. pair noyau inattendu : refus `PermissionDenied`, état métier inchangé ;
  1. mandat retiré (`mission stop` public après la prise du bail) : refus typé,
     état métier inchangé, tâche toujours `blocked` ;
  2. nouveau consentement public et nouveau bail : dépôt avec perte simulée de
     la réponse, relecture `submitted`, rejeu `not-applicable` sans seconde
     mutation (un seul événement `task.submit`) ;
  3. second serveur pendant le bail : refus `mission-lease-already-held` ;
  4. portée de lecture : un serveur lié à un autre Work de la même racine
     refuse la lecture de cet agent (`PermissionDenied`,
     `q05-bind-read-work-mismatch`) sans renvoyer son statut, état inchangé.
Les comparaisons d'état portent sur toutes les tables SQLite sauf la tenue du
bail (`LEASE_TABLES`), listée dans la preuve ; un écart publie les tables
divergentes dans `<cas>-state-diff.json`.
Aucune écriture SQL du harnais, aucun délai global : l'attente du serveur suit
sa ligne `q05-bind-ready` ou sa sortie. Les preuves vont dans --output.

EN — Builds a real completed native worker through public CLI, then drives
the bind server (own native lease + relay_mission_report) through: wrong peer,
mandate revoked before effect, recovery with lost reply and replay without a
second mutation, and exclusive lease. Read-only SQL snapshots; no watchdog.
Limits: same local account for client and server (kernel identity checked,
not agent authentication); no cross-account Q05 topology here; task
acceptance, review and installation are not established.
"""
import argparse
import json
import os
import sqlite3
import subprocess
import threading
import traceback
from pathlib import Path

import rust_agent_model_route as fixture
import rust_mission_report_relay as relay
import rust_mission_watch_worker as worker
import rust_native_parent_death as parent_death

check = worker.check
# Lease bookkeeping written by any claim/renewal/stop of the native mission
# lease, including this server's own: current lease row, epoch and the claim
# receipt. Everything else is business state and must not change on refusal.
LEASE_TABLES = ('mission_supervision', 'native_mission_lease_epochs', 'native_mission_claim_receipts')


def snapshot(owned):
    """Read every table except lease bookkeeping, read-only and without waiting.

    Returns (tables, excluded) so the evidence names exactly what was not
    compared. SQLite errors propagate; this never writes the Root.
    """
    db = sqlite3.connect((owned.root / '.swarm/state.db').as_uri() + '?mode=ro', uri=True, timeout=0)
    try:
        names = [r[0] for r in db.execute("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")]
        excluded = [n for n in names if n in LEASE_TABLES]
        tables = {}
        for name in names:
            if name in excluded:
                continue
            quoted = '"' + name.replace('"', '""') + '"'
            tables[name] = [list(map(repr, row)) for row in db.execute(f'SELECT * FROM {quoted} ORDER BY rowid')]
        return tables, excluded
    finally:
        db.close()


def unchanged(owned, before, out, name, code):
    """Require business tables to equal `before`; publish differing table names."""
    after = snapshot(owned)[0]
    if after != before:
        fixture.publish(out / f'{name}-state-diff.json', dict(
            differing_tables=sorted(t for t in set(before) | set(after) if before.get(t) != after.get(t))))
    check(after == before, code)


def submit_events(owned):
    """Count canonical task.submit events of the owned Work (read-only)."""
    return relay.rows(owned, "SELECT count(*) FROM events WHERE work_id=? AND kind='task.submit'", (owned.work,))[0][0]


class BindServer:
    """One owned q05-engine-server process; stdin close requests shutdown.

    Start waits for the ready journal line or process exit (failure keeps the
    journal). The journal is drained by a thread into out/<label>.jsonl.
    work selects the mission Work of the server (default: the fixture Work).
    """

    def __init__(self, binary, owned, out, label, socket, peer, work=None):
        self.out = out
        self.label = label
        self.lines = []
        env = dict(owned.environment, Q05_SOCKET=str(socket), Q05_PEER_UID=str(peer[0]),
                   Q05_PEER_GID=str(peer[1]), Q05_ENGINE_ROOT=str(owned.root), Q05_ENGINE_WORK_ID=work or owned.work)
        self.stderr = open(out / f'{label}.stderr', 'wb')
        self.process = subprocess.Popen([str(binary)], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.stderr)
        self.ready = False
        for raw in self.process.stdout:
            record = json.loads(raw)
            self.lines.append(record)
            if record.get('code') == 'q05-bind-ready':
                self.ready = True
                break
        self.drain = threading.Thread(target=self._drain, daemon=True)
        self.drain.start()

    def _drain(self):
        for raw in self.process.stdout:
            self.lines.append(json.loads(raw))

    def stop(self):
        """Close stdin, reap, publish journal; return exit code."""
        try:
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        code = self.process.wait()
        self.drain.join()
        self.stderr.close()
        fixture.publish(self.out / f'{self.label}.journal.json', dict(exit=code, lines=self.lines))
        return code


def call(client, socket, action, agent, out, name):
    """Run the witness client once and publish its single JSON result line."""
    done = subprocess.run([str(client), str(socket), action, agent], stdin=subprocess.DEVNULL, capture_output=True)
    check(done.returncode == 0, f'client {action} did not complete an RPC')
    result = json.loads(done.stdout)
    fixture.publish(out / f'{name}.json', result)
    return result


def consent(owned, event):
    """Record a new explicit public mission consent with the saved profile."""
    current = relay.work(owned)
    saved = current['launch_profile']
    profile = {k: saved[k] for k in ['provider', 'role', 'level', 'capture_output']}
    profile['workspace'] = str(Path(saved['workspace']).relative_to(owned.root))
    owned.ok(['mission', 'start', owned.work], dict(schema_version=1, event_id=event, expected_revision=current['revision'],
             reason='Lot 46 bind: explicit new consent', slots=1, profile=profile))


def codes(server):
    return [line['code'] for line in server.lines]


def run(swarm, server_bin, client_bin, out):
    """Execute cases 0-3 in order on one prepared Root; return the evidence."""
    owned, proof, _report = relay.prepare(swarm, out)
    agent = proof['agent']
    peer = (os.getuid(), os.getgid())
    sockets = out / 's'
    sockets.mkdir(mode=0o700)
    socket = sockets / 'rpc.sock'
    check(len(str(socket)) < 100, 'socket path too long for AF_UNIX')
    evidence = dict(root=str(owned.root), work=owned.work, agent=agent)

    # 0. Pair noyau inattendu.
    base, excluded = snapshot(owned)
    evidence['excluded_tables'] = excluded
    wrong = BindServer(server_bin, owned, out, 'case0-server', socket, (peer[0] + 1, peer[1]))
    check(wrong.ready, 'case0 server not ready')
    r0 = call(client_bin, socket, 'submit', agent, out, 'case0-submit')
    check(not r0['ok'] and r0['code'] == 'PermissionDenied', 'wrong peer was not refused')
    check(wrong.stop() == 0, 'case0 server exit')
    unchanged(owned, base, out, 'case0', 'wrong peer changed business state')
    check('q05-bind-peer-identity-mismatch' in codes(wrong), 'peer refusal not journaled')

    # 1. Mandat retiré après la prise du bail, avant l'effet.
    s1 = BindServer(server_bin, owned, out, 'case1-server', socket, peer)
    check(s1.ready, 'case1 server not ready')
    check(call(client_bin, socket, 'read', agent, out, 'case1-read-before')['payload'] == 'blocked', 'task not blocked before')
    current = relay.work(owned)
    owned.ok(['mission', 'stop', owned.work], dict(schema_version=1, event_id='lot46-bind-stop',
             expected_revision=current['revision'], reason='Lot 46 bind: revoke mandate before effect'))
    before, _ = snapshot(owned)
    r1 = call(client_bin, socket, 'submit', agent, out, 'case1-submit')
    r1_read = call(client_bin, socket, 'read', agent, out, 'case1-read-after')
    check(s1.stop() == 0, 'case1 server exit')
    check(not r1['ok'], 'submit under revoked mandate succeeded')
    unchanged(owned, before, out, 'case1', 'refused submit changed business state')
    check(r1_read['payload'] == 'blocked' and submit_events(owned) == 0, 'refusal produced a submission')
    evidence['case1'] = dict(code=r1['code'], message=r1['message'], journal=codes(s1))

    # 2. Nouveau consentement, nouveau bail, perte de réponse, rejeu.
    consent(owned, 'lot46-bind-reconsent')
    s2 = BindServer(server_bin, owned, out, 'case2-server', socket, peer)
    check(s2.ready, 'case2 server not ready')
    lost = call(client_bin, socket, 'submit-and-lose', agent, out, 'case2-submit-lost')
    check(not lost['ok'] and lost['code'] == 'Unavailable' and 'q05-bind-reply-dropped' in lost['message'], 'reply loss witness')
    check(call(client_bin, socket, 'read', agent, out, 'case2-read')['payload'] == 'submitted', 'effect not durable after lost reply')
    committed, _ = snapshot(owned)
    check(submit_events(owned) == 1, 'expected exactly one task.submit event')
    replay = call(client_bin, socket, 'submit', agent, out, 'case2-replay')
    check(replay['ok'] and replay['payload'] == 'not-applicable', 'replay was not recognized as already applied')
    unchanged(owned, committed, out, 'case2-replay', 'replay mutated business state')
    check(submit_events(owned) == 1, 'replay added a task.submit event')

    # 3. Bail exclusif : un second serveur est refusé au démarrage.
    other_socket = sockets / 'rpc2.sock'
    s3 = BindServer(server_bin, owned, out, 'case3-server', other_socket, peer)
    check(not s3.ready, 'second server obtained a held lease')
    code3 = s3.stop()
    check(code3 != 0 and any(l.get('engine_code') == 'mission-lease-already-held' for l in s3.lines), 'lease exclusivity not observed')
    check(s2.stop() == 0, 'case2 server exit')
    journal2 = codes(s2)
    check(journal2.count('q05-bind-submitted') == 1 and journal2.count('q05-bind-reply-dropped') == 1
          and journal2.count('q05-bind-not-applicable') == 1, 'case2 journal does not match a single effect')
    evidence['case2'] = dict(journal=journal2, submit_events=1)

    # 4. Portée de lecture : serveur lié à un autre Work de la même racine.
    # The lease claim only requires a recorded Work; no consent is needed to
    # hold a lease, and none is given on this unrelated Work.
    other = owned.ok(['work', 'create'], dict(schema_version=1, event_id='lot46-bind-other-work', expected_revision=0,
                     title='Lot 46 other Work', objective='Hold a mission lease unrelated to the fixture agent',
                     scope='Isolated fixture scope, no execution', criteria=['Read scope stays inside the mission Work']))['work']
    check(other['id'] != owned.work, 'second Work reused the fixture Work id')
    foreign, _ = snapshot(owned)
    s4 = BindServer(server_bin, owned, out, 'case4-server', socket, peer, work=other['id'])
    check(s4.ready, 'case4 server not ready')
    r4 = call(client_bin, socket, 'read', agent, out, 'case4-read-foreign')
    check(s4.stop() == 0, 'case4 server exit')
    check(not r4['ok'] and r4['code'] == 'PermissionDenied' and r4['message'] == 'q05-bind-read-work-mismatch'
          and not r4['payload'], 'read of an agent outside the mission Work was not refused')
    unchanged(owned, foreign, out, 'case4', 'refused foreign read changed business state')
    check(codes(s4).count('q05-bind-read-work-mismatch') == 1 and 'q05-bind-read' not in codes(s4),
          'foreign read refusal not journaled exactly once')
    evidence['case4'] = dict(other_work=other['id'], code=r4['code'], message=r4['message'], journal=codes(s4))
    task = next(t for t in relay.work(owned)['tasks'] if t['id'] == 'task')
    return dict(status='PASS', **evidence, final_task_status=task['status'], task_accepted=False,
                cross_account_topology=False, installed=False, global_watchdog=None)


def main():
    """Bind to the qualified swarm bytes and the built bind binaries."""
    p = argparse.ArgumentParser(description=__doc__)
    for flag in ['binary', 'profile', 'server', 'client', 'output']:
        p.add_argument('--' + flag, required=True, type=Path)
    a = p.parse_args()
    out = a.output.resolve()
    out.mkdir(parents=True)
    swarm = a.binary.resolve()
    profile = json.loads(a.profile.read_bytes())
    check(profile['no_fixture_feature'] and profile['sha256'] == fixture.digest(swarm.read_bytes()), 'swarm binary/profile mismatch')
    fixture.publish(out / 'inputs.json', dict(swarm_sha256=profile['sha256'],
                    server_sha256=fixture.digest(a.server.read_bytes()), client_sha256=fixture.digest(a.client.read_bytes())))
    result = worker.subreaper_scope(lambda: run(swarm, a.server.resolve(), a.client.resolve(), out),
                                    lambda e: fixture.publish(out / 'failure.json', dict(status='FAIL', cause=''.join(traceback.format_exception(e)))),
                                    parent_death.subreaper)
    fixture.publish(out / 'result.json', result)
    print('PASS lot46 Tonic bind: peer refusal, revoked mandate zero effect, single effect after lost reply, exclusive lease, read scope', flush=True)


if __name__ == '__main__':
    main()
