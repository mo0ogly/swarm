"""Provider-free real CLI/server/browser correction recipe on an owned Root.

Initial Work/task are public CLI mutations; only a terminal attempt fixture is
seeded before server startup with the real v1 Rust identity projection and all
SQLite triggers active. A separate fixture probe never replaces the frozen
normal product image. Evidence stays fresh, secrets
are passed to the browser on stdin only. No global watchdog or live mission.
"""
import argparse,hashlib,json,os,re,sqlite3,subprocess
from pathlib import Path
import rust_native_http_cli as native
import rust_agent_model_route as retained
import memory_files_oracle


def probe_digests(probe,values,out):
    """Hash exact fixture bodies with the real existing Rust projection probe.

    Retains this run's argv, input hashes, the probe binary hash and the exact
    stdin/stdout/stderr under ``out``; a probe failure or unexpected answer
    refuses. The probe opens only its own in-memory database, never a Root.
    """
    payload=b''.join((json.dumps(dict(name=str(i),raw=value.hex(),projection=1))+'\n').encode() for i,value in enumerate(values))
    label='attempt-body-projection-'+hashlib.sha256(payload).hexdigest()[:16]
    retained.publish(out/(label+'.input.ndjson'),payload)
    image=hashlib.sha256(probe.read_bytes()).hexdigest()
    retained.publish(out/(label+'.command.json'),dict(argv=[str(probe)],binary_sha256=image,inputs=[hashlib.sha256(value).hexdigest() for value in values]))
    result=subprocess.run([str(probe)],input=payload,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    retained.publish(out/(label+'.stdout'),result.stdout)
    retained.publish(out/(label+'.stderr'),result.stderr)
    retained.publish(out/(label+'.run.json'),dict(argv=[str(probe)],returncode=result.returncode,sha256=hashlib.sha256(probe.read_bytes()).hexdigest(),inputs=[hashlib.sha256(value).hexdigest() for value in values]))
    assert result.returncode==0,result.stderr
    assert hashlib.sha256(probe.read_bytes()).hexdigest()==image,'projection binary changed'
    answers=[json.loads(line) for line in result.stdout.splitlines()]
    assert [v['name'] for v in answers]==[str(i) for i in range(len(values))] and all(v['code']=='ok' and isinstance(v['digest'],str) and re.fullmatch('[0-9a-f]{64}',v['digest']) for v in answers)
    return {value:answer['digest'] for value,answer in zip(values,answers)}


def seed_terminal_attempt(root,work,out,probe):
    """Seed paired, synthetic interrupted history before the server starts.

    This is an owned fixture, never a live Root or evidence that a worker ran.
    Real Rust projections cover only the two Work bodies. Identity triggers and
    foreign keys stay active, and their inventory is checked. One transaction
    writes the blocked attempt and its matching historical Agent; no PID, native
    execution, usage, report, review or acceptance is invented. Pre-commit errors
    attempt rollback; post-commit/rollback/close causes remain explicit and the
    fixture is retained rather than retried or described as unchanged.
    """
    agent_id='correction-fixture-agent'
    agent=dict(progress={},diagnostic=dict(agent_id='',attempt_id='',observed_errors=0,
               consecutive_error_limit=0,limit_reached=False,consecutive_error_limit_reached=False),
               recovery={},limits={},id=agent_id,work_id=work,task_id='task',
               attempt_id='a-previous',provider='fixture',role='fixture-worker',
               workspace='/isolated/'+agent_id,status='interrupted',
               activity='Synthetic retained fixture history; no process executed',
               started='2026-10-21T10:00:00Z',ended='2026-10-21T10:00:01Z')
    agent_bytes=json.dumps(agent).encode()
    db=sqlite3.connect(root/'.swarm/state.db',isolation_level=None)
    errors=[];committed=False
    try:
        db.execute('PRAGMA foreign_keys=ON')
        assert db.execute('PRAGMA foreign_keys').fetchone()==(1,),'fixture foreign keys disabled'
        triggers=db.execute("SELECT name,sql FROM sqlite_master WHERE type='trigger' ORDER BY name").fetchall()
        db.execute('BEGIN IMMEDIATE')
        prior=db.execute('SELECT body FROM works WHERE id=?',(work,)).fetchone()[0]
        if isinstance(prior,str):prior=prior.encode('utf-8')
        assert isinstance(prior,bytes)
        value=json.loads(prior)
        assert len(value['tasks'])==1 and value['tasks'][0]['id']=='task'
        value['tasks'][0]['status']='blocked'
        value['tasks'][0]['attempts']=[dict(id='a-previous',status='interrupted')]
        raw=json.dumps(value).encode()
        digests=probe_digests(probe,[prior,raw],out)
        assert digests[prior]==digests[raw],'fixture changed identity plan'
        def digest(value):
            """Answer only the exact real Rust Work projections; unknown input refuses."""
            if isinstance(value,str):value=value.encode('utf-8')
            if not isinstance(value,bytes) or value not in digests:raise ValueError('unknown fixture projection input')
            return digests[value]
        db.create_function('swarm_identity_plan_digest_v1',1,digest,deterministic=True)
        db.execute('UPDATE works SET body=? WHERE id=?',(raw,work))
        db.execute('INSERT INTO agents(id,work_id,task_id,cwd,status,desired,body,request) VALUES(?,?,?,?,?,?,?,?)',
                   (agent_id,work,'task',agent['workspace'],'interrupted','',agent_bytes,b'{}'))
        row=db.execute('SELECT id,work_id,task_id,cwd,status,desired,body,request FROM agents WHERE id=?',(agent_id,)).fetchone()
        assert row[:6]==(agent_id,work,'task',agent['workspace'],'interrupted','')
        assert bytes(row[6])==agent_bytes and bytes(row[7])==b'{}','fixture Agent readback differs'
        stored=db.execute('SELECT body FROM works WHERE id=?',(work,)).fetchone()[0]
        if isinstance(stored,str):stored=stored.encode('utf-8')
        assert stored==raw,'fixture Work readback differs'
        assert db.execute('PRAGMA foreign_key_check').fetchall()==[],'fixture foreign-key violation'
        assert db.execute("SELECT name,sql FROM sqlite_master WHERE type='trigger' ORDER BY name").fetchall()==triggers,'fixture triggers changed'
        db.execute('COMMIT');committed=True
    except BaseException as error:
        errors.append(error)
        if db.in_transaction:
            try:db.execute('ROLLBACK')
            except BaseException as secondary:errors.append(secondary)
    finally:
        try:db.close()
        except BaseException as secondary:errors.append(secondary)
    if errors:
        if len(errors)==1:raise errors[0]
        raise BaseExceptionGroup('Fixture history, rollback and close causes retained',errors)
    retained.publish(out/'seed-pair.json',dict(committed=committed,work=work,task='task',
                     agent=agent_id,attempt='a-previous',foreign_keys=True,triggers_unchanged=True,
                     work_identity_digest=digests[prior],agent_body_sha256=hashlib.sha256(agent_bytes).hexdigest(),
                     scope='Synthetic interrupted fixture history only; no process, provider or acceptance'))


def main():
    """Retain actual served UI assertions and close the single owned server.

    Requires an explicit frozen native binary and fresh output. By default the
    real projection probe is built separately. Local diagnosis may explicitly
    select an existing fixture-only probe plus its complete hash; that binds
    bytes, not compilation provenance or the production profile. Failure keeps
    original channels and Root. Success proves this fixture only; no install.
    """
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--binary',type=Path,required=True);p.add_argument('--output',type=Path,required=True);p.add_argument('--projection-probe',type=Path);p.add_argument('--projection-probe-sha256');a=p.parse_args()
    out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);binary=a.binary.resolve();root=native.owned_root(binary)
    spec=out/'create.json';retained.publish(spec,dict(schema_version=1,event_id='correction-ui',expected_revision=0,title='Correction receipt fixture',objective='Observe actual route',scope='No provider',criteria=['Receipt']))
    work=native.cli(binary,root,['work','create','--input',str(spec)])['work']['id']
    spec=out/'task.json';retained.publish(spec,dict(schema_version=1,event_id='task-ui',expected_revision=1,id='task',title='Correction task',deliverable='Receipt',criteria=['Visible']))
    native.cli(binary,root,['task','add',work,'--input',str(spec)])
    if (a.projection_probe is None)!=(a.projection_probe_sha256 is None):
        p.error('Existing diagnostic probe requires its explicit SHA256 and path together')
    if a.projection_probe is None:
        probe=memory_files_oracle.build_projection(out/'projection-probe')
    else:
        if not re.fullmatch('[0-9a-f]{64}',a.projection_probe_sha256):
            p.error('Diagnostic probe SHA256 must be complete lowercase hex')
        probe=a.projection_probe.resolve(strict=True)
        assert hashlib.sha256(probe.read_bytes()).hexdigest()==a.projection_probe_sha256,'diagnostic probe bytes changed'
        retained.publish(out/'projection-probe-selection.json',dict(mode='explicit-existing-diagnostic',
                         binary=str(probe),sha256=a.projection_probe_sha256,
                         scope='Caller-selected fixture-only probe; hash binds bytes, not source provenance or production qualification'))
    seed_terminal_attempt(root,work,out,probe)
    server=native.Server(binary,root,out,'correction');primary=None
    try:
        server.capture_async(out/'server.raw')
        # Fail at the first fixture boundary, before opening the browser.
        status=server.request('/api/v1/mission?work='+work+'&action=status',observe=False,status=200)
        assert isinstance(status.get('tasks'),list) and [task.get('id') for task in status['tasks']]==['task'],'fixture mission projection missing task'
        retained.publish(out/'mission-status-witness.json',dict(status=200,task_ids=['task'],scope='Protected read of paired fixture history; no execution or acceptance'))
        browser=out/'browser';browser.mkdir()
        with (out/'browser.stdout').open('xb') as stdout,(out/'browser.stderr').open('xb') as stderr:
            run=subprocess.run(['node','tests/operator_correction_ui.cjs'],input=json.dumps(dict(address=server.address,key=server.key,root=str(root),output=str(browser),work=work)).encode(),stdout=stdout,stderr=stderr)
        assert run.returncode==0,'Browser failed; see retained stderr'
        result=json.loads((browser/'result.json').read_text());assert result['status']=='PASS' and result['checks']
        retained.publish(out/'result.json',dict(status='PASS',checks=result['checks'],binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),root=str(root),scope='isolated public CLI/HTTP/browser, no provider or installation'))
        print('OPERATOR_CORRECTION_PUBLIC_PASS',len(result['checks']),flush=True)
    except BaseException as error:primary=error
    native.finish(server,primary)

if __name__=='__main__':main()
