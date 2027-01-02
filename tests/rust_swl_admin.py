#!/usr/bin/env python3
"""SWL_ catalogue in Administration: real binary, real web server, owned project.

Checks that the API publishes the exact document of `swl list --json`, refuses
writes, parameters and a missing session, and changes neither the settings nor
the mission rows. With --node, a browser script also checks the Admin view. The
right of each role is tested in swarm-authority; no account is used here.
Evidence stays in --output, which must be fresh.
"""
import argparse, json, os, sqlite3, subprocess, traceback
from http.client import HTTPConnection
from pathlib import Path

import rust_agent_model_route as retained
from rust_native_http_cli import Server

ROUTE = '/api/v1/swl-catalogue'


def project_state(root):
    """What a read must leave alone: settings bytes and every mission row."""
    db = sqlite3.connect(root / '.swarm/state.db')
    try:
        rows = [db.execute(f'SELECT * FROM {t} ORDER BY rowid').fetchall() for t in ('works', 'agents', 'events')]
    finally:
        db.close()
    return (root / '.swarm/engine-settings.json').read_bytes(), rows


def run(binary, output, node):
    output.mkdir(parents=True, exist_ok=False)
    f, checks = retained.Fixture(binary, output, 'swl-admin'), []
    listed = json.loads(subprocess.run([str(binary), 'swl', 'list', '--json'], check=True, capture_output=True).stdout)
    before, server = project_state(f.root), None
    try:
        server = Server(binary, f.root, output, 'swl-admin', environment=f.environment)
        server.capture_async(output / 'stream.jsonl')

        def call(path, status, method='GET', session=True, body=None):
            """One exchange; the expected status is part of the check."""
            headers = {'Origin': 'http://' + server.address}
            if session:
                headers['Cookie'] = server.cookie
            if body is not None:
                headers.update({'Content-Type': 'application/json', 'X-Swarm-CSRF': csrf})
            c = HTTPConnection(server.host, server.port)
            try:
                c.request(method, path, body, headers)
                reply = c.getresponse()
                raw = reply.read()
            finally:
                c.close()
            assert reply.status == status, (method, path, reply.status, raw[:300])
            return raw

        csrf = json.loads(call('/api/v1/native-session', 200))['csrf_token']
        assert json.loads(call(ROUTE, 200)) == listed and listed['modules']
        checks.append('api-and-command-publish-the-same-document')
        assert call(ROUTE, 200, method='HEAD') == b''
        assert b'web-method-refused' in call(ROUTE, 405, method='POST', body=b'{}')
        assert b'swl-query-invalid' in call(ROUTE + '?stage=attached', 400)
        assert call(ROUTE, 403, session=False) == b'web-access-refused'
        checks.append('writes-parameters-and-missing-session-are-refused')
        if node:
            environment = {**os.environ, 'SWL_URL': 'http://' + server.address, 'SWL_COOKIE': server.cookie, 'SWL_OUTPUT': str(output),
                           'SWL_LISTED': json.dumps([{k: m[k] for k in ('id', 'stage')} for m in listed['modules']])}
            subprocess.run([node, str(Path(__file__).with_name('rust_swl_admin_ui.cjs'))], check=True, env=environment)
            checks.append('admin-view')
        assert project_state(f.root) == before
        checks.append('settings-and-missions-unchanged')
    finally:
        if server is not None:
            server.cleanup()
    assert 'swl-query-invalid' in (output / 'stream.jsonl').read_text()
    checks.append('refusal-is-journalled')
    retained.publish(output / 'result.json', {'status': 'PASS', 'checks': checks, 'modules': len(listed['modules']),
                                              'catalogue_sha256': listed['catalogue_sha256'], 'binary_sha256': retained.digest(binary.read_bytes())})
    print('SWL_ADMIN_VERIFIED', len(checks), ' '.join(checks), flush=True)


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
