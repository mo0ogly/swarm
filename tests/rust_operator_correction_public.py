"""Provider-free real CLI/server/browser correction recipe on an owned Root.

Initial Work/task are public CLI mutations; only a terminal attempt fixture is
seeded before server startup (no provider call). Evidence stays fresh, secrets
are passed to the browser on stdin only. No global watchdog or live mission.
"""
import argparse,hashlib,json,os,sqlite3,subprocess
from pathlib import Path
import rust_native_http_cli as native
import rust_agent_model_route as retained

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
    with sqlite3.connect(root/'.swarm/state.db') as db:
        value=json.loads(db.execute('SELECT body FROM works WHERE id=?',(work,)).fetchone()[0]);value['tasks'][0]['status']='blocked';value['tasks'][0]['attempts']=[dict(id='a-previous',status='interrupted')]
        db.execute('UPDATE works SET body=? WHERE id=?',(json.dumps(value).encode(),work))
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
