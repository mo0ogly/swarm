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
    """Seed one interrupted attempt via a raw write with all triggers active.

    The retained works-body triggers call swarm_identity_plan_digest_v1 on
    write, so a deterministic callback answers only the exact probe-calculated
    digests and refuses every other value; no fake digest, no disabled trigger.
    The status/attempt edit must leave the identity-plan digest unchanged.
    """
    with sqlite3.connect(root/'.swarm/state.db') as db:
        prior=db.execute('SELECT body FROM works WHERE id=?',(work,)).fetchone()[0]
        if isinstance(prior,str):prior=prior.encode('utf-8')
        assert isinstance(prior,bytes)
        value=json.loads(prior);value['tasks'][0]['status']='blocked';value['tasks'][0]['attempts']=[dict(id='a-previous',status='interrupted')]
        raw=json.dumps(value).encode()
        digests=probe_digests(probe,[prior,raw],out)
        assert digests[prior]==digests[raw],'fixture changed identity plan'
        def digest(value):
            """Return only exact Rust-calculated fixture digests; unknown data refuse."""
            if isinstance(value,str):value=value.encode('utf-8')
            if not isinstance(value,bytes) or value not in digests:raise ValueError('unknown fixture projection input')
            return digests[value]
        db.create_function('swarm_identity_plan_digest_v1',1,digest,deterministic=True)
        db.execute('UPDATE works SET body=? WHERE id=?',(raw,work))



def main():
    """Retain actual served UI assertions and close the single owned server.

    Requires an explicit frozen native binary and fresh output. Failure keeps
    original channels and Root. Success proves this fixture only; no install.
    """
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--binary',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);binary=a.binary.resolve();root=native.owned_root(binary)
    spec=out/'create.json';retained.publish(spec,dict(schema_version=1,event_id='correction-ui',expected_revision=0,title='Correction receipt fixture',objective='Observe actual route',scope='No provider',criteria=['Receipt']))
    work=native.cli(binary,root,['work','create','--input',str(spec)])['work']['id']
    spec=out/'task.json';retained.publish(spec,dict(schema_version=1,event_id='task-ui',expected_revision=1,id='task',title='Correction task',deliverable='Receipt',criteria=['Visible']))
    native.cli(binary,root,['task','add',work,'--input',str(spec)])
    probe=memory_files_oracle.build_projection(out/'projection-probe')
    seed_terminal_attempt(root,work,out,probe)
    server=native.Server(binary,root,out,'correction');primary=None
    try:
        server.capture_async(out/'server.raw')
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
