#!/usr/bin/env python3
"""Observer recipe: real binary and web server, owned project, loopback AI double.

Checks the sheets, the log right boundary, the exact-preview rule, the budget
reservation, the refusal of bad AI answers, the model reserved for the kiosk and
the learning loop: rated, accepted, used, withdrawn. No account is contacted. Agent
rows are seeded in the owned database because no provider runs here; a real
stopped agent stays to be observed separately. With --node, a browser script
also checks the panel. Evidence stays in --output, which must be fresh.
"""
import argparse, json, os, sqlite3, subprocess, threading, traceback
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import rust_agent_model_route as retained
from rust_native_http_cli import Server

KEY = 'OWNED_FAKE_OBSERVER_KEY'
CODE = 'agent-execution-context-stale'
SECRET = 'PRIVATE_PROMPT_OF_THE_AGENT'


def seed(root, work):
    """One stopped agent whose log quotes a real refusal code."""
    body = json.dumps({'id': 'ag1', 'work_id': work, 'task_id': 'task', 'attempt_id': 'at1', 'provider': 'fixture',
                       'status': 'failed', 'prompt': SECRET, 'command': SECRET}).encode()
    with sqlite3.connect(root / '.swarm/state.db') as db:
        db.execute("INSERT INTO agents(id,work_id,task_id,cwd,status,body,request) VALUES('ag1',?,'task','/fixture','failed',?,?)", (work, body, body))
        for kind, text in (('command', 'start'), ('lifecycle', 'refused: ' + CODE), ('output', '<img src=x onerror=alert(1)>')):
            db.execute("INSERT INTO agent_logs(agent_id,at,kind,message) VALUES('ag1','2026-12-30T10:00:00Z',?,?)", (kind, text))
    db.close()


def mission_rows(root):
    """Mission content a question must never change; reservations are apart."""
    db = sqlite3.connect(root / '.swarm/state.db')
    try:
        return [db.execute(f'SELECT * FROM {t} ORDER BY rowid').fetchall() for t in ('works', 'agents', 'events', 'agent_logs')]
    finally:
        db.close()


def run(binary, output, node):
    output.mkdir(parents=True, exist_ok=False)
    f = retained.Fixture(binary, output, 'observer')
    seed(f.root, f.work)
    scenarios = output / 'scenarios.json'
    one = lambda i, theme: {'id': i, 'series': 'case', 'parent': None, 'family': theme, 'state': None, 'title': {'fr': 'Titre ' + i, 'en': None},
                            'rule': {'fr': 'Règle ' + i, 'en': None}, 'defect': None, 'limits': None, 'anomalies': [], 'modules': []}
    retained.publish(scenarios, {'schema': 'swarm-scenarios', 'schema_version': 1, 'source': 'fixture', 'revision': 'a' * 64, 'scenarios': [
        one('H01', 'Continuité, tâches indépendantes, relances et remplacement'), one('Z99', 'Autre thème')]})
    f.ok(['observer', 'scenarios', 'import', '--input', str(scenarios)])
    before, received, models, checks, mode = mission_rows(f.root), [], [], [], ['ok']
    # Two accepted answers, four refused ones, and one per browser profile.
    browser = 2 if node else 0
    budget = 6 + browser

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            payload = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            assert set(payload) == {'model', 'messages', 'stream'}, 'the model receives no tool'
            received.append(payload['messages'][0]['content'])
            models.append(payload['model'])
            answer = {'version': 1, 'verdict': 'intended_protection', 'explanation': [{'text': 'Ordre périmé.', 'sources': [CODE]}],
                      'way_forward': [{'text': 'Relire la tâche.', 'sources': ['f1']}], 'missing': []}
            if mode[0] == 'verdict':
                answer['verdict'] = 'probable_defect'
            if mode[0] == 'source':
                answer['explanation'][0]['sources'] = ['code-invente']
            text = {'prose': 'Tout va bien.', 'echo': KEY}.get(mode[0]) or json.dumps(answer)
            raw = json.dumps({'choices': [{'index': 0, 'finish_reason': 'stop', 'message': {'content': text}}]}).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    provider = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    thread = threading.Thread(target=provider.serve_forever)
    thread.start()
    server = None
    try:
        server = Server(binary, f.root, output, 'observer', environment={**f.environment, 'NO_PROXY': '127.0.0.1', 'no_proxy': '127.0.0.1'})
        server.capture_async(output / 'stream.jsonl')

        def call(path, body=None, status=200, method=None):
            headers = {'Cookie': server.cookie, 'Origin': 'http://' + server.address}
            if body is not None:
                headers.update({'Content-Type': 'application/json', 'X-Swarm-CSRF': csrf})
            c = HTTPConnection(server.host, server.port, timeout=None)
            try:
                c.request(method or ('GET' if body is None else 'POST'), path, None if body is None else json.dumps(body).encode(), headers)
                reply = c.getresponse()
                raw = reply.read()
            finally:
                c.close()
            assert reply.status == status, (path, reply.status, raw[:400])
            assert KEY.encode() not in raw and SECRET.encode() not in raw, path
            return json.loads(raw)

        csrf = call('/api/v1/native-session')['csrf_token']
        sheet_of = lambda report, i: next(s for s in report['sheets'] if s['id'] == i)
        report = call('/api/v1/observer?work=' + f.work)
        agent = sheet_of(report, 'ag1')
        assert report['scenarios']['total'] == 2 and 'logs' not in agent and CODE not in json.dumps(agent)
        checks.append('sheet-without-log-content')
        subject = f'?work={f.work}&kind=agent&subject=ag1'
        logged = call('/api/v1/logs/observer' + subject)
        assert logged['sheet']['verdict'] == 'intended_protection' and logged['sheet']['codes'][0]['code'] == CODE
        assert 'rust/crates/swarm-engine/src/' in logged['dossier'] and any(s['id'] == 'H01' for s in logged['sheet']['scenarios'])
        checks.append('log-path-explains-the-stop-and-locates-the-code')
        assert call('/api/v1/observer?code=' + CODE)['catalogued'] and not call('/api/v1/observer?code=agent-invented')['catalogued']
        for path, body, method, status in (('/api/v1/observer', None, None, 400), (f'/api/v1/observer{subject}&root=x', None, None, 400),
                                           ('/api/v1/observer?work=' + f.work, {}, 'POST', 405)):
            call(path, body, status, method)
        checks.append('queries-are-closed')
        # Off until an operator sets the advice budget; then a connection is needed.
        ask = '/api/v1/logs/observer/advice'
        assert call(ask) == {'schema_version': 1, 'available': False, 'reason': 'observer-advice-budget-not-configured', 'providers': [], 'dedicated': False}
        change = {'schema_version': 1, 'event_id': 'advice', 'expected_revision': '0', 'reason': 'Owned fixture', 'policy': {
            'limit_micro_usd': str(10000 * budget), 'reserve_per_call_micro_usd': '10000', 'estimate_source': 'Owned fixture'}, 'preview_token': ''}
        shown = call('/api/v1/admin-advice-budget/preview', change)
        call('/api/v1/admin-advice-budget/apply', {**change, 'preview_token': shown['preview_token']})
        assert call(ask)['available'] is False
        link = {'version': 1, 'expected_digest': call('/api/v1/providers/connections')['digest'], 'replace_key': True, 'preview': True, 'connection': {
            'id': 'double', 'label': 'Double', 'base_url': f'http://127.0.0.1:{provider.server_port}/v1', 'model': 'fixture', 'key': KEY, 'disabled': False}}
        token = call('/api/v1/providers/connections', link)['preview_token']
        call('/api/v1/providers/connections', {**link, 'preview': False, 'preview_token': token})
        assert call(ask)['providers'] == [{'name': 'api-double', 'model': 'fixture'}]
        checks.append('ai-is-off-by-default')
        used = lambda: int(call('/api/v1/admin-advice-budget')['reserved_estimate_micro_usd'])
        question = {'schema_version': 1, 'event_id': 'q1', 'work': f.work, 'kind': 'agent', 'subject': 'ag1', 'language': 'fr',
                    'question': '', 'provider': 'api-double', 'model': '', 'prompt_sha256': ''}
        view = call(ask, question)
        assert not received and used() == 0 and view['scenarios_named'] == 2 and view['reserved_estimate_micro_usd'] == 10000
        assert all(x in view['prompt'] for x in (CODE, 'Titre H01', 'Règle H01', 'Titre Z99')) and 'Règle Z99' not in view['prompt']
        call(ask, {**question, 'model': view['model'], 'prompt_sha256': '0' * 64}, 400)
        assert not received and used() == 0
        checks.append('preview-and-changed-request-contact-nobody')
        sent = {**question, 'model': view['model'], 'prompt_sha256': view['prompt_sha256']}
        reply = call(ask, sent)
        assert reply['ok'] and reply['advice']['explanation'][0]['sources'] == [CODE] and received == [view['prompt']] and used() == 10000
        call(ask, sent, 400)
        assert len(received) == 1 and used() == 10000
        checks.append('one-gesture-one-call-with-the-shown-bytes')
        if node:
            environment = {**os.environ, 'OBSERVER_URL': 'http://' + server.address, 'OBSERVER_COOKIE': server.cookie, 'OBSERVER_WORK': f.work, 'OBSERVER_OUTPUT': str(output)}
            subprocess.run([node, str(Path(__file__).with_name('rust_observer_ui.cjs'))], check=True, env=environment)
            assert mission_rows(f.root) == before
            checks.append('browser-panel')
            # The lesson accepted in the browser changes the request: the old preview is stale.
            call(ask, {**sent, 'event_id': 'stale'}, 400)
            sent['prompt_sha256'] = call(ask, question)['prompt_sha256']
        for i, (kind, error) in enumerate((('verdict', 'observer-answer-changes-verdict'), ('source', 'observer-answer-source-unknown'),
                                           ('prose', 'observer-answer-invalid'), ('echo', 'observer-answer-invalid'))):
            mode[0] = kind
            reply = call(ask, {**sent, 'event_id': f'bad{i}'})
            assert (reply['ok'], reply['advice'], reply['error']) == (False, None, error), reply
        checks.append('bad-answers-are-refused-whole')
        mode[0] = 'ok'
        # A rated sheet teaches nothing until an administrator accepts the lesson.
        learn, lesson = '/api/v1/observer/knowledge', 'Relire la tâche puis relancer.'
        rating = {'schema_version': 1, 'event_id': 'rate', 'work': f.work, 'kind': 'agent', 'subject': 'ag1', 'language': 'fr', 'rating': 'wrong',
                  'model': None, 'question': '', 'answer': '', 'comment': 'Trop vague', 'lesson': lesson}
        first = call('/api/v1/logs/observer/feedback', rating)
        assert first['status'] == 'pending' and call('/api/v1/logs/observer/feedback', rating) == first
        call('/api/v1/observer/feedback', {**rating, 'event_id': 'x', 'verdict': 'not_blocked'}, 400)
        used_lessons = lambda: [x['text'] for x in call('/api/v1/logs/observer' + subject)['sheet']['lessons']]
        assert lesson not in used_lessons()
        state = call(learn)
        entry = next(x for x in state['knowledge']['feedback'] if x['id'] == first['id'])
        assert entry['situation']['codes'] == [CODE] and state['insights']['pending'] == 1
        change = lambda **more: {'schema_version': 1, 'expected_revision': call(learn)['knowledge']['revision'], **more}
        decide = lambda status: change(action='decide', id=first['id'], status=status, lesson=lesson, reason='Vérifié')
        call(learn, {**decide('accepted'), 'expected_revision': 0}, 400)
        call(learn, decide('accepted'))
        assert lesson in used_lessons()
        checks.append('lesson-used-only-once-accepted')
        # The reserved model replaces the choice and never follows the missions.
        call(learn, change(action='set_model', model={'connection': 'api-absent', 'model': None}), 409)
        call(learn, change(action='set_model', model={'connection': 'api-double', 'model': 'kiosk-model'}))
        assert (lambda a: (a['dedicated'], a['providers']))(call(ask)) == (True, [{'name': 'api-double', 'model': 'kiosk-model'}])
        view = call(ask, question)
        assert view['model'] == 'kiosk-model' and lesson in view['prompt']
        call(ask, {**question, 'event_id': 'old', 'model': 'fixture', 'prompt_sha256': view['prompt_sha256']}, 400)
        assert call(ask, {**question, 'event_id': 'q2', 'model': 'kiosk-model', 'prompt_sha256': view['prompt_sha256']})['ok'] and models[-1] == 'kiosk-model'
        assert set(models[:-1]) == {'fixture'}
        call(learn, change(action='set_model', model=None))
        call(learn, decide('withdrawn'))
        assert lesson not in used_lessons() and call(ask)['dedicated'] is False
        # A connection disabled meanwhile is a refusal before sending, not a failure.
        off = {**link, 'expected_digest': call('/api/v1/providers/connections')['digest'], 'replace_key': False,
               'connection': {**link['connection'], 'key': '', 'disabled': True}}
        token = call('/api/v1/providers/connections', off)['preview_token']
        call('/api/v1/providers/connections', {**off, 'preview': False, 'preview_token': token})
        call(ask, question, 409)
        on = {**off, 'expected_digest': call('/api/v1/providers/connections')['digest'], 'connection': {**off['connection'], 'disabled': False}}
        token = call('/api/v1/providers/connections', on)['preview_token']
        call('/api/v1/providers/connections', {**on, 'preview': False, 'preview_token': token})
        checks.append('reserved-model-answers-alone')
        sent['prompt_sha256'] = call(ask, question)['prompt_sha256']
        call(ask, {**sent, 'event_id': 'over'}, 409)
        assert len(received) == budget and used() == 10000 * budget
        checks.append('budget-limit-stops-the-next-call')
        assert mission_rows(f.root) == before
        checks.append('mission-rows-unchanged')
        # A refused answer is found again by its code in the web outcomes.
        assert 'observer-answer-source-unknown' in (output / 'stream.jsonl').read_text()
        checks.append('refused-answer-is-journalled')
    finally:
        try:
            if server is not None:
                server.cleanup()
        finally:
            provider.shutdown()
            provider.server_close()
            thread.join()
    retained.publish(output / 'result.json', {'status': 'PASS', 'checks': checks, 'remote_accounts_contacted': False, 'binary_sha256': retained.digest(binary.read_bytes())})
    print('OBSERVER_VERIFIED', len(checks), ' '.join(checks), flush=True)


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', required=True, type=Path)
    p.add_argument('--output', required=True, type=Path)
    p.add_argument('--node', help='node executable for the browser check')
    a = p.parse_args()
    try:
        run(a.binary.resolve(), a.output.resolve(), a.node)
    except BaseException:
        if a.output.exists():
            retained.publish(a.output / 'failure.txt', traceback.format_exc().encode())
        raise
