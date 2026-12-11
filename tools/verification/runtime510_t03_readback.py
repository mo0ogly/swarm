#!/usr/bin/env python3
"""Complete T0.3 readback/replays after the retained fixture hash assertion.

No original production or budget mutation: reuse the exact recorded first CLI
result and its original nonterminal observations. The first recipe stays FAIL.
This supplement can qualify their combined evidence, never rewrite that run.
"""
import argparse
import json
import os
from pathlib import Path
import traceback

from runtime510_nonterminal import recorded_job
from runtime510_managed_nominal import ADMIN
from rust_agent_model_route import publish, digest
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import read_reviewer_marker
from rust_native_reviewer import finance


def main():
    """Revalidate retained phases, then replay through the same normal CLI.

    Required inputs bind the normal image/profile and failed producer run.
    Output must be new. Read-only evidence is not runtime authority: public
    reconcile/event replay must independently validate the immutable original
    and certificate. No SQL writes, SDK, retries, provider, watchdog, refund or
    acceptance. Exceptions retain traceback and original causes, then stop.
    """
    p=argparse.ArgumentParser(description=__doc__)
    for name in ['binary','profile','previous','output']:
        p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args();binary=a.binary.resolve(strict=True);previous=a.previous.resolve(strict=True)
    out=a.output.resolve();out.mkdir(mode=0o700,exist_ok=False)
    try:
        def retained(name):
            """Read exact retained JSON; missing/malformed observations refuse."""
            return json.loads((previous/name).read_bytes())
        profile=json.loads(a.profile.read_bytes())
        assert profile['status']=='VERIFIED_DEFAULT_NATIVE_PROFILE' and digest(binary.read_bytes())==profile['sha256']
        assert all(profile[k] is True for k in ['all_core_test_false','all_core_features_empty','no_fixture_feature'])
        failure=retained('failure.json');assert failure['status']=='FAIL'
        assert "terminal['receipt_sha256']==digest(frame)" in failure['cause']
        job=retained('job-nonterminal.json');terminal=retained('job-terminal.json')
        command=retained('initial.command.json')
        argv=command['argv'];assert argv[0]==str(binary) and argv[1:3]==['work','show'] and argv[4]=='--root' and argv[6:]==['--json']
        root=Path(argv[5]).resolve(strict=True)
        work=job['work_id'];identifier=job['id'];assert argv[3]==work
        env=dict(os.environ,CODEX_HOME=str(root/'codex-home'));env.pop('SWARM_TRUST_TOKEN',None)
        def call(label,args,value=None,token=None):
            """Preserve actual CLI channels; only Trust receives synthetic bearer."""
            environment=dict(env)
            if token is not None:environment['SWARM_TRUST_TOKEN']=token
            code,reply=invoke(binary,root,out,label,args,value,environment=environment)
            assert code==0,(label,reply)
            return reply
        first=retained('first-cli-reconcile.stdout');nonterminal=retained('nonterminal.stdout')['work']
        pre=retained('pre-admission.stdout')['work'];after=retained('after-first-cli.stdout')['work']
        request=retained('original-call.input.json');frame=(previous/'original-nonterminal.frame').read_bytes()
        magic,length,checksum,body=frame.split(b'\n',3);original=json.loads(body)
        assert magic==b'SR1' and len(length)==20 and int(length)==len(body) and checksum.decode()==digest(body)
        assert job['phase']=='permitted' and job['permission']==1 and job['receipt_sha256'] is None and job['published_revision'] is None
        assert original['job']['id']==identifier and original['job']['work_id']==work and original['job']['task_id']=='task-2'
        assert original['schema_version']==2 and all(original[k] for k in ['waited','grant_attempted','channel_closed','output_complete'])
        assert not original['failed'] and original['exit_code']==0
        pending=next(t for t in nonterminal['tasks'] if t['id']=='task-2')['independent_review']
        assert pending['state']=='running' and not pending.get('receipt') and not pending.get('context')
        assert first['review_id']==identifier and first['review_recorded'] and first['verdict_applicable'] and not first['replayed'] and not first['task_accepted']
        assert terminal['phase']=='recorded' and terminal['receipt_sha256']==digest(body) and terminal['published_revision']==after['revision']
        assert all(terminal[k]==v for k,v in job.items() if k not in ['phase','receipt_sha256','published_revision'])
        final=next(t for t in after['tasks'] if t['id']=='task-2')['independent_review']
        assert final['id']==identifier and final['attempt']==pending['attempt'] and final['state']=='passed'
        assert all(t['status']=='submitted' for t in after['tasks']) and not after['planning'].get('paused')
        initial_ledger=retained('finance-before-original.json');ledger=retained('finance-nonterminal.json')
        assert len(ledger)==len(initial_ledger)+1 and ledger==retained('finance-after-first-cli.json')
        added=next(r for r in ledger if r[0]==identifier);assert added[1]=='reviewer' and added[3]=='estimated'
        initial_ids={r[0] for r in initial_ledger};assert [r for r in ledger if r[0] in initial_ids]==initial_ledger
        assert after['planning']['reviewer']['calls']==pre['planning']['reviewer']['calls']+1
        assert after['planning']['reviewer']['max_calls']==pre['planning']['reviewer']['max_calls']
        assert call('before-replays',['work','show',work])['work']==after
        assert recorded_job(root,work,identifier)==terminal and [list(r) for r in finance(root,work)]==ledger
        private=root/'.swarm'/('native-review-'+digest(identifier.encode())+'.receipt');assert private.read_bytes()==frame
        marker=read_reviewer_marker(root,request['event_id']);assert json.loads(marker)['stdin_sha256']==original['managed_review']['prompt_sha256']
        journal=(root/'.swarm/trust-actions.json').read_bytes();publish(out/'trust-journal-before.sha256',(digest(journal)+'\n').encode())
        publish(out/'marker-before.json',marker);publish(out/'finance-before.json',ledger)
        publications={}
        for field in ['receipt','context']:
            name=final[field];assert name.startswith('.swarm/') and len(Path(name).parts)==2
            raw=(root/name).read_bytes();assert digest(raw)==final[field+'_sha256']
            publications[field]=raw;publish(out/(field+'.json'),raw)
        replay=call('reconcile-replay',['task','review-reconcile',identifier])
        event=call('event-replay',['task','review',work],request)
        assert all(r['review_id']==identifier and r['replayed'] and r['review_recorded'] and r['verdict_applicable'] and not r['task_accepted'] for r in [replay,event])
        assert call('after-replays',['work','show',work])['work']==after
        assert [list(r) for r in finance(root,work)]==ledger and recorded_job(root,work,identifier)==terminal
        assert private.read_bytes()==frame and read_reviewer_marker(root,request['event_id'])==marker
        assert all((root/final[f]).read_bytes()==v for f,v in publications.items())
        security=call('security-after',['trust','security-show'],dict(schema_version=1),ADMIN)
        assert security==retained('security-before.stdout') and (root/'.swarm/trust-actions.json').read_bytes()==journal
        publish(out/'finance-after.json',finance(root,work));publish(out/'job-after.json',terminal)
        publish(out/'result.json',dict(status='PASS_T03_COMBINED_ORIGINAL_FIRST_CLI_REPLAYS',
            producer_run_status='FAIL_RETAINED_HELPER_ASSERTION',producer_run=str(previous),root=str(root),work=work,
            review_id=identifier,binary_sha256=profile['sha256'],original_nonterminal=True,first_cli_replayed=False,
            first_cli_records_same_original=True,reconcile_and_event_replays=True,replay_without_provider_or_new_debit=True,
            body_sha256=digest(body),frame_sha256=digest(frame),admitted_estimated_ledger_preserved=True,
            reviewer_calls_before=pre['planning']['reviewer']['calls'],reviewer_calls_after=after['planning']['reviewer']['calls'],
            max_calls_unchanged=after['planning']['reviewer']['max_calls'],identity_blp_configuration_unchanged=True,
            quarantine_stayed_enabled=security['domains'][0]['configuration']['preparation_quarantined'],
            global_blp_runtime_enforced=security['domains'][0]['runtime_enforced'],task_accepted=False,
            ordinary_qualified=False,SA06_or_B_despite_A_qualified=False,SDK_used=False,global_watchdog=None))
        print('PASS T0.3 combined original and first CLI retained; same-Work replays without new debit')
    except BaseException:
        publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()));raise


if __name__=='__main__':
    main()
