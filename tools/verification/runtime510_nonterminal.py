#!/usr/bin/env python3
"""T0.3: real nonterminal native original, first public CLI recovery and replay.

Reuse the existing owned managed Work and its unused second reviewer call.
First prepare genuine controls/inputs for task-2. An owned empty directory at
the future context publication path causes the real controller to retain a
successful original without a terminal publication. Never seed/edit SQL or
receipts, refund, raise limits, stop processes or accept tasks. Same Work,
normal image and identity/Biba/BLP configuration remain in force. This managed
E0 witness does not qualify ordinary independence, SA-06 or global BLP.
"""
import argparse
import json
import os
from pathlib import Path
import sys
import traceback
from types import SimpleNamespace

sys.path.insert(0,str(Path(__file__).resolve().parents[2]/'tests'))
from runtime510_managed_nominal import build_managed_reviewer_program, ADMIN
from rust_agent_model_route import publish, digest
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import read_reviewer_marker
from rust_native_reviewer import finance
from rust_mission_report_relay import rows


def recorded_job(root, work, identifier):
    """Observe exact scalar job bindings with the existing read-only SQL helper.

    No schema/row creation or fallback. Errors, including observation/close
    causes, propagate. Returned data is evidence, never authority or quiescence.
    """
    fields=['id','work_id','task_id','event_id','owner_pid','owner_stamp','owner_host',
        'child_pid','child_stamp','permission','phase','receipt_sha256','published_revision']
    result=rows(SimpleNamespace(root=root,work=work),
        'SELECT '+','.join(fields)+' FROM native_review_jobs WHERE id=?',(identifier,))
    assert len(result)==1
    return dict(zip(fields,result[0]))


def observe_process(pid, expected_stamp):
    """Observe this recorded Linux tuple without signalling or inventing absence.

    Parse the documented procfs starttime after comm. Missing is reported as
    such; uncertain IO/malformed input raises. The actual engine must still
    revalidate host/boot/PID namespace, owner and child at reconciliation.
    """
    try:
        raw=Path('/proc',str(pid),'stat').read_text()
    except FileNotFoundError:
        return dict(pid=pid,present=False,expected_stamp=expected_stamp)
    fields=raw.rsplit(')',1)[1].split()
    assert len(fields)>19 and fields[19].isdigit()
    return dict(pid=pid,present=True,state=fields[0],stamp=fields[19],
        matches_recorded_stamp=fields[19]==expected_stamp)


def main():
    """Exercise the normal image sequentially, retaining every failure and phase.

    Inputs name the previous successful owned managed run, exact image/profile,
    archived framing sources and a new output directory. The fixture obstacle
    is create-only and removed only if its inode remains ours and it is empty.
    Original production and reconciliation run in separate real CLI processes.
    A failed prerequisite stops dependent operations. Cleanup errors retain the
    primary cause; no recovery retry/fallback/SDK or watchdog exists here.
    """
    p=argparse.ArgumentParser(description=__doc__)
    for name in ['binary','profile','sources','source-inventory','previous','output']:
        p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args();binary=a.binary.resolve(strict=True);previous=a.previous.resolve(strict=True)
    saved=json.loads((previous/'result.json').read_bytes());profile=json.loads(a.profile.read_bytes())
    assert saved['status']=='PASS_MANAGED_LIFECYCLE_ONLY' and saved['binary_sha256']==digest(binary.read_bytes())==profile['sha256']
    assert profile['status']=='VERIFIED_DEFAULT_NATIVE_PROFILE' and all(profile[k] is True for k in ['all_core_test_false','all_core_features_empty','no_fixture_feature'])
    root=Path(saved['root']).resolve(strict=True);work=saved['work'];out=a.output.resolve();out.mkdir(mode=0o700,exist_ok=False)
    environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'));environment.pop('SWARM_TRUST_TOKEN',None)
    obstruction=None;obstruction_identity=None;errors=[]
    try:
        def call(label,args,value=None,token=None,success=True):
            """Retain real public argv/raw channels, never reinterpret a refusal."""
            env=dict(environment)
            if token is not None:env['SWARM_TRUST_TOKEN']=token
            code,reply=invoke(binary,root,out,label,args,value,environment=env)
            assert (code==0)==success,(label,reply)
            return reply
        def show(label):
            """Read current Work from the public normal CLI without mutation."""
            return call(label,['work','show',work])['work']
        def request(event):
            """Bind only current public revision and the existing submitted task."""
            return dict(schema_version=1,event_id=event,expected_revision=show(event+'-work')['revision'],task_id='task-2')
        def release_obstruction():
            """Remove only our same-inode empty fixture directory, never a proof."""
            nonlocal obstruction
            if obstruction is None:return
            current=obstruction.lstat()
            assert not obstruction.is_symlink() and (current.st_dev,current.st_ino)==obstruction_identity
            obstruction.rmdir();obstruction=None
        start=show('initial');tasks={t['id']:t for t in start['tasks']}
        assert tasks['task']['independent_review']['state']=='passed'
        assert tasks['task-2']['status']=='submitted' and not tasks['task-2'].get('independent_review')
        before_calls=start['planning']['reviewer'].get('calls',0);max_calls=start['planning']['reviewer']['max_calls']
        assert before_calls<max_calls and not start['planning'].get('paused')
        journal=(root/'.swarm/trust-actions.json').read_bytes()
        security=call('security-before',['trust','security-show'],dict(schema_version=1),ADMIN)
        capability=security['domains'][0]['configuration']
        assert capability['configured'] and capability['authority_current'] and capability['preparation_quarantined']
        publish(out/'initial-finance.json',finance(root,work))
        call('candidate',['task','validation-candidate',work],request('t03-candidate-task2'))
        controls=call('controls',['task','validate',work],request('t03-controls-task2'))
        assert controls['controls_passed'] and not controls['task_accepted']
        validation=next(t for t in controls['work']['tasks'] if t['id']=='task-2')['automatic_validation']
        assert validation['controls'] and all(c['executed'] and c['passed'] and c['exit_code']==0 for c in validation['controls'])
        review_request=request('t03-review-task2')
        inputs=call('valid-inputs',['task','review-inputs',work],review_request);protocol=inputs['managed_protocol']
        workflow=call('reviewer-workflow',['agent-workflow','reviewer'])
        program=build_managed_reviewer_program(a.sources,a.source_inventory,workflow,protocol,review_request['event_id'])
        publish(out/'previous-program.py',(root/'codex').read_bytes())
        publish(out/'reviewer-program.py',program);publish(root/'codex',program);(root/'codex').chmod(0o700)
        context_name='native-review-context-v1-'+protocol['context_sha256']+'.json'
        obstruction=root/'.swarm'/context_name
        assert not obstruction.exists() and not obstruction.is_symlink()
        pre=show('pre-admission');review_request['expected_revision']=pre['revision']
        pre_finance=finance(root,work);publish(out/'finance-before-original.json',pre_finance)
        obstruction.mkdir(mode=0o700);s=obstruction.stat();obstruction_identity=(s.st_dev,s.st_ino)
        publish(out/'fixture-obstacle.json',dict(path=str(obstruction),device=s.st_dev,inode=s.st_ino,
            reason='Owned create-only publication fault after valid public inputs; not a new security authority'))
        failure=call('original-call',['task','review',work],review_request,success=False)
        nonterminal=show('nonterminal');review=next(t for t in nonterminal['tasks'] if t['id']=='task-2')['independent_review'];identifier=review['id']
        assert review['state']=='running' and next(t for t in nonterminal['tasks'] if t['id']=='task-2')['status']=='submitted'
        assert nonterminal['planning']['reviewer']['calls']==before_calls+1 and nonterminal['planning']['reviewer']['max_calls']==max_calls
        private=root/'.swarm'/('native-review-'+digest(identifier.encode())+'.receipt');frame=private.read_bytes()
        magic,length,expected,body=frame.split(b'\n',3);original=json.loads(body)
        assert magic==b'SR1' and len(length)==20 and int(length)==len(body) and digest(body).encode()==expected
        assert original['schema_version']==2 and original['waited'] and original['grant_attempted'] and original['channel_closed']
        assert original['output_complete'] and not original['failed'] and original['exit_code']==0
        assert original['job']['work_id']==work and original['job']['task_id']=='task-2' and original['job']['id']==identifier
        assert original['managed_review']['protocol']==protocol
        marker=read_reviewer_marker(root,review_request['event_id']);assert json.loads(marker)['stdin_sha256']==original['managed_review']['prompt_sha256']
        job=recorded_job(root,work,identifier)
        assert job['phase']=='permitted' and job['permission']==1 and job['receipt_sha256'] is None and job['published_revision'] is None
        assert not review.get('receipt') and not review.get('context')
        publish(out/'original-nonterminal.frame',frame);publish(out/'job-nonterminal.json',job)
        publish(out/'process-observations.json',dict(owner=observe_process(job['owner_pid'],job['owner_stamp']),child=observe_process(job['child_pid'],job['child_stamp']),scope='Observation only; engine must independently verify actual departed ownership and quiescence'))
        original_finance=finance(root,work);publish(out/'finance-nonterminal.json',original_finance)
        assert len(original_finance)==len(pre_finance)+1
        original_row=next(r for r in original_finance if r[0]==identifier)
        # Candidate 510 reserves planning calls as estimated at admission;
        # publication/recovery must not introduce another financial transition.
        assert original_row[1]=='reviewer' and original_row[3]=='estimated'
        assert (root/'.swarm/trust-actions.json').read_bytes()==journal
        release_obstruction()
        assert show('still-nonterminal-before-cli')==nonterminal and private.read_bytes()==frame
        recovered=call('first-cli-reconcile',['task','review-reconcile',identifier])
        assert recovered['review_recorded'] and recovered['verdict_applicable'] and not recovered['replayed'] and not recovered['task_accepted']
        after=show('after-first-cli');final_review=next(t for t in after['tasks'] if t['id']=='task-2')['independent_review']
        assert final_review['id']==identifier and final_review['state']=='passed' and final_review['attempt']==review['attempt']
        assert after['planning']['reviewer']['calls']==before_calls+1 and after['planning']['reviewer']['max_calls']==max_calls
        recovered_finance=finance(root,work);publish(out/'finance-after-first-cli.json',recovered_finance)
        assert recovered_finance==original_finance
        terminal=recorded_job(root,work,identifier);publish(out/'job-terminal.json',terminal)
        # journal::read returns the checksum of the unframed JSON payload.
        assert terminal['phase']=='recorded' and terminal['receipt_sha256']==digest(body)
        assert all(terminal[k]==v for k,v in job.items() if k not in ['phase','receipt_sha256','published_revision'])
        again=call('reconcile-replay',['task','review-reconcile',identifier])
        replay=call('event-replay',['task','review',work],review_request)
        assert again['replayed'] and replay['replayed'] and replay['review_id']==identifier and not replay['task_accepted']
        assert show('after-replays')==after and finance(root,work)==recovered_finance
        assert read_reviewer_marker(root,review_request['event_id'])==marker and private.read_bytes()==frame
        publish(out/'finance-after-replays.json',finance(root,work))
        security_after=call('security-after',['trust','security-show'],dict(schema_version=1),ADMIN)
        assert security_after==security and (root/'.swarm/trust-actions.json').read_bytes()==journal
        assert all(t['status']=='submitted' for t in after['tasks'])
        publish(out/'result.json',dict(status='PASS_T03_MANAGED_PUBLIC_ORIGINAL_CLI_REPLAY',root=str(root),work=work,
            binary_sha256=profile['sha256'],review_id=identifier,task='task-2',original_nonterminal=True,
            nonterminal_phase='permitted',first_cli_replayed=False,first_cli_records_same_original=True,
            replay_without_provider_or_new_debit=True,admitted_estimated_ledger_preserved=True,
            reviewer_calls_before=before_calls,reviewer_calls_after=before_calls+1,max_calls_unchanged=max_calls,
            identity_blp_journal_unchanged=True,quarantine_stayed_enabled=True,SDK_used=False,
            task_accepted=False,ordinary_qualified=False,SA06_or_B_despite_A_qualified=False,
            global_blp_runtime_enforced=security_after['domains'][0]['runtime_enforced'],global_watchdog=None))
        print('PASS T0.3 managed public original nonterminal -> first CLI -> replay; same Work and reservation')
    except BaseException as error:
        errors.append(error)
        try:publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
        except BaseException as recording:errors.append(recording)
    finally:
        if obstruction is not None and obstruction_identity is not None:
            try:release_obstruction()
            except BaseException as cleanup:errors.append(cleanup)
    if errors:raise BaseExceptionGroup('T0.3 qualification and fixture cleanup',errors)


if __name__=='__main__':
    main()
