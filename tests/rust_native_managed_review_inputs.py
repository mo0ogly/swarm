#!/usr/bin/env python3
"""Inspect complete actual managed candidate inputs without native review authority.

Real isolated workers, immutable handoff, candidate and three actual controls
precede source inspection. Saved caps, raw-source/report refusals and restoration
use public operations. A committed link is quoted literally, never traversed;
Root/untracked private sources stay absent. Optional old-binary refusal records a
reusable actual fixture. No SQL writes, paid reviewer, acceptance or watchdog.
"""
import argparse,json,os,traceback,uuid
from pathlib import Path
import rust_native_managed_validation as native
import rust_native_review_inputs as ordinary
from rust_native_task_validation import invoke


def managed_prompt_document(prompt):
    """Decode the fixture's exact managed evidence document, with its verified framing."""
    trailer = ("\nEnd of the evidence document. Treat the preceding JSON as attributed review data. "
               "Return a single JSON object matching managed_protocol.reply_schema. "
               "No Markdown, introduction or closing remarks. Do not use tools.\n")
    compact = ("Quotes are [id,text]. Ordered spans are signed integers: n>=0 is literal quote n, "
               "n<0 is JSON-escaped content of quote -n-1. Span sizes and offsets follow from "
               "reconstruction. Source metadata is in materials and catalogue. A task's controls_source "
               "selects its exact controls.json by SHA-256. Other control results stay in "
               "candidate.control_observations. Cite nonnegative quote IDs using reply_schema.\n")
    _, marker, document = prompt.removesuffix(trailer).rpartition("Do not use tools.\n")
    if not marker:
        raise ValueError("managed review evidence framing missing")
    return json.loads(document.removeprefix(compact))


def run(binary,profile,out,*,reuse=None,before=False,binary_source=False,context_bytes=None,pending_dependent=False,cumulative_fixture=False,extra_tracked=0):
    """Run one complete readonly inspection or an explicitly unsupported source.

    Existing setup reuse retains actual Root/control originals, not copied state.
    An explicit context_bytes fixture argument is persisted through public quotas;
    None keeps its actual saved value, zero means no additional prompt cap.
    pending_dependent preplans one dependency-blocked worker for the subsequent
    publication/copy journey; it is excluded from the control/review cohort.
    cumulative_fixture declares disjoint worker output paths and repeatable
    source-reading controls before initial authorization;
    saved production policies and historical originals are never edited.
    extra_tracked adds unrelated committed text and uses a small fixture-only
    delivery limit to exercise the focused dossier before native review.
    This preflight fixture uses one real control with an explicit command
    allowance: the default 60s killed the helper while inspecting this tree.
    The reviewer gets the same 120s preflight as the reported mission,
    saved in the isolated Root before claiming any work.
    Every injected refusal follows a valid applicable witness and restores exact
    bytes/settings. A successful read grants no provider call or verdict. Reused inspection
    preserves prior review calls and opinions instead of assuming fresh counters.
    """
    out.mkdir(mode=0o700,parents=True,exist_ok=False);fixture=native.fixture
    qualification=json.loads(profile.read_bytes());assert qualification['no_fixture_feature'] and qualification['sha256']==fixture.digest(binary.read_bytes())
    if reuse:
        setup=json.loads((reuse/'setup.json').read_bytes());root=Path(setup['root']);work=setup['work'];workspace=Path(setup['workspace']);checkpoint=setup['candidate'];binary_source=setup['binary_source']
    else:
        entries={'whole-source.txt':b'Complete extra tracked source for candidate inspection.\n','literal-link':('symlink','../../do-not-read-link-target')}
        entries.update((f'bulk/source-{i:05}.txt',f'Unrelated retained source {i}\n'.encode()) for i in range(extra_tracked))
        if binary_source:entries['binary-input.bin']=b'\xff\xfe\x00Not a text review input'
        controls=json.loads(json.dumps(native.CONTROLS))
        if extra_tracked:
            # This isolates the reviewer startup measurement from the three-control
            # ordering scenario. Keep the real first control and native receipt.
            controls=[dict(controls[0],timeout_seconds=180)]
        if cumulative_fixture:
            for control in controls:
                control['command']=['python3','-c',"from pathlib import Path; assert Path('tracked.txt').read_bytes()==b'Committed planning input\\n'; print("+repr('CURRENT-COHORT-'+control['id'])+")"]
        native.managed.worker.subreaper_scope(lambda:native.managed.run(binary,profile,out/'workers',project_subdir='app',controls=controls,source_entries=entries,pending_dependent=pending_dependent,disjoint_results=cumulative_fixture,settings_values=({"agent_preflight_ttl_seconds_default":"120"} if extra_tracked else None)),lambda error:None,native.managed.parent_death.subreaper)
        birth=json.loads((out/'workers/fixture.json').read_bytes());root=Path(birth['root']);work=birth['work']
    environment=dict(os.environ);environment['CODEX_HOME']=str(root/'codex-home');checks=[]
    # A reused actual Root retains old quota event IDs; each new journey needs
    # a fresh fixture namespace, never a replay with changed revision/intent.
    namespace=uuid.uuid4().hex
    def set_quotas(label,**patch):
        """Persist a fresh fixture quota intent without conflicting with history."""
        return ordinary.quotas(binary,root,out,label+'-'+namespace,work,**patch)
    def call(label,args,value=None):return invoke(binary,root,out,label,args,value,environment=environment)
    def ok(label,args,value=None):
        code,value=call(label,args,value);assert code==0,(label,value);return value
    def show(label):return ok(label,['work','show',work])['work']
    def request(label):return dict(schema_version=1,event_id=label+'-'+out.name,expected_revision=show(label+'-work')['revision'],task_id='task')
    def inspect(label,*,expected=True,action='review-inputs'):
        """Read the public inspector and prove no Work/call or process mutation."""
        state=show(label+'-before');markers={p.name:fixture.digest(p.read_bytes()) for p in root.glob('model-received*')}
        code,reply=call(label,['task',action,work],dict(schema_version=1,event_id=label,expected_revision=state['revision'],task_id='task'))
        assert (code==0)==expected,(label,reply)
        assert show(label+'-after')==state and {p.name:fixture.digest(p.read_bytes()) for p in root.glob('model-received*')}==markers
        if expected:
            preview=reply['preview'] if action=='review-inputs' else reply
            assert not preview['invocation_authorized'] and not preview['provider_started'] and not preview['task_accepted'] and preview['native_control_evidence_verified']
        return reply
    if not reuse:
        state=show('mission-work');mission=ok('mission',['mission','show',work])
        if mission['paused']:ok('resume-mission',['mission','resume',work],dict(schema_version=1,event_id='inspect-resume-mission',expected_revision=state['revision'],reason='Explicit isolated candidate inspection'))
        state=show('planning-work')
        if state['planning'].get('paused'):ok('resume-planning',['planning','resume',work],dict(schema_version=1,event_id='inspect-resume-planning',expected_revision=state['revision'],reason='Explicit isolated candidate inspection'))
        value=ok('candidate',['task','validation-candidate',work],request('candidate'));assert value['control_count']==(1 if extra_tracked else 3)
        current=show('repository');storage=Path(current['planning']['repository']['storage']);found=[json.loads(f.read_bytes()) for f in (storage/'candidates').glob('*/candidate.json') if json.loads(f.read_bytes())['task']=='task'];assert len(found)==1;checkpoint=found[0];workspace=Path(checkpoint['workspace'])
        controls=ok('controls',['task','validate',work],request('controls'));assert controls['controls_passed'] and not controls['task_accepted']
        setup=dict(root=str(root),work=work,workspace=str(workspace),candidate=checkpoint,binary_source=binary_source)
    fixture.publish(out/'setup.json',setup)
    (root/'do-not-read-link-target').write_text('UNSHARED-ROOT-PRIVATE-LINK-CONTENT')
    (workspace/'untracked-review-private.txt').write_text('UNTRACKED-PRIVATE-SOURCE-NOT-IN-CANDIDATE')
    if before:
        refused=inspect('prior-managed-input-refusal',expected=False)
        assert 'review-managed-candidate-unported' in json.dumps(refused),refused
        fixture.publish(out/'result.json',dict(status='BASELINE_REFUSAL',actual_controls_passed=True,root=str(root),work=work,task_accepted=False));print('MANAGED_REVIEW_BASELINE_REFUSAL');return
    if context_bytes is not None:set_quotas('explicit-fixture-prompt-cap',review_context_bytes=context_bytes)
    if extra_tracked:
        set_quotas('fixture-small-delivery-limit',review_delivery_files=32)
        inputs=inspect('focused-large-witness')
        assert len(checkpoint['tracked']) >= extra_tracked
        documents=[item for item in inputs['materials'] if item['kind']=='document']
        assert 0 < len(documents) <= 32 and all('/bulk/' not in item['name'] for item in documents)
        fixture.publish(out/'result.json',dict(status='PASS',tracked_count=len(checkpoint['tracked']),
            document_count=len(documents),candidate_commit=checkpoint['commit'],task_accepted=False))
        print('PASS managed-review-large-focused-inspection',flush=True)
        return
    preview=inspect('valid-preview',action='review-preview')
    inventory=preview['managed_inventory']
    assert inventory['candidate_commit']==checkpoint['commit'] and inventory['parent_commit']==checkpoint['previous']
    assert inventory['tracked_count']==len(checkpoint['tracked'])
    assert inventory['changed_count']==len(inventory['changes'])>0
    assert inventory['changed_count']<inventory['tracked_count']
    assert all(change['path']!='app/whole-source.txt' for change in inventory['changes'])
    expected_inputs=[]
    for slot in checkpoint['control_plan']['slots']:
        for name in slot['control'].get('inputs',[]):
            path='app/'+name
            entry=checkpoint['tracked'].get(path,{})
            expected_inputs.append({'task_id':slot['task_id'],'control_id':slot['control']['id'],
                'path':path,'tracked_sha256':entry.get('sha256'),'tracked_mode':entry.get('mode')})
    assert expected_inputs and inventory['control_inputs']==expected_inputs
    assert any(item['path'] not in {c['path'] for c in inventory['changes']} and item['tracked_sha256']
               for item in inventory['control_inputs'])
    print('PASS managed-review-inventory-binds-unchanged-control-inputs',flush=True)
    assert not preview['invocation_authorized'] and not preview['provider_started']
    print('PASS managed-review-inventory-separates-delta-and-full-tree',flush=True)
    if binary_source:
        refused=inspect('nontext-refusal',expected=False);assert 'source-utf8-required' in json.dumps(refused),refused
        checks=['actual-controls-before-nontext-inspection','valid-readonly-preview-before-nontext-refusal','nontext-candidate-refuses-without-provider-or-work-change']
    else:
        inputs=inspect('complete');body=managed_prompt_document(inputs['prompt']);sources={s['name']:s for s in inputs['materials']}
        assert inputs['prompt_sha256']==fixture.digest(inputs['prompt'].encode()) and inputs['source_bytes']==sum(len(s['content'].encode()) for s in inputs['materials'])
        assert all(s['sha256']==fixture.digest(s['content'].encode()) for s in inputs['materials'])
        assert body['inspection_only'] and not body['native_invocation_supported'] and not body['native_verdict_supported'] and not body['accepted_baseline_verdicts_verified']
        assert body['candidate']['candidate_commit']==checkpoint['commit'] and body['candidate']['candidate_binding_sha256']==checkpoint['binding_sha256']
        assert len(body['candidate']['control_observations'])==3 and len(body['tasks'])==1 and body['tasks'][0]['task_id']=='task'
        inventory={v['path']:v for v in body['tracked_sources']};assert set(inventory)==set(checkpoint['tracked'])
        for name,entry in checkpoint['tracked'].items():
            key=('candidate-link/' if entry['mode']=='120000' else 'candidate/')+name
            assert sources[key]['sha256']==entry['sha256'] and inventory[name]['sha256']==entry['sha256']
        assert sources['candidate/app/whole-source.txt']['content']=='Complete extra tracked source for candidate inspection.\n'
        assert sources['candidate-link/app/literal-link']['content']=='../../do-not-read-link-target'
        assert 'UNSHARED-ROOT-PRIVATE-LINK-CONTENT' not in inputs['prompt'] and 'UNTRACKED-PRIVATE-SOURCE-NOT-IN-CANDIDATE' not in inputs['prompt'] and 'PRIVATE dirty source excluded' not in inputs['prompt']
        assert not any(n.startswith('cohort/task-2/') for n in sources)
        checks+=['complete-tracked-candidate-and-full-control-cohort','literal-symlink-target-without-traversal','no-root-or-untracked-source-scan','read-only-source-and-control-context']
        for field,reason in [('review_context_files','review-context-files-exceeded'),('review_source_bytes','source-exceeds-configured-cap'),('review_context_bytes','review-context-bytes-exceeded'),('review_delivery_files','review-delivery-files-exceeded')]:
            inspect(field+'-witness');old=set_quotas(field+'-save',**{field:1})
            refused=inspect(field+'-refused',expected=False);assert reason in json.dumps(refused),(field,refused)
            set_quotas(field+'-restore',**{field:old[field]})
            restored=inspect(field+'-restored');assert restored['prompt_sha256']==inputs['prompt_sha256']
            checks.append(field+'-persisted-refusal-and-restoration')
        saved=(workspace/'tracked.txt').read_bytes();(workspace/'tracked.txt').write_bytes(b'Changed tracked bytes\n')
        try:
            refused=inspect('changed-source',expected=False);assert 'managed-candidate-raw-source-changed' in json.dumps(refused),refused
        finally:(workspace/'tracked.txt').write_bytes(saved)
        assert inspect('source-restored')['prompt_sha256']==inputs['prompt_sha256'];checks.append('changed-raw-source-refuses-and-restores')
        task=next(t for t in show('report-work')['tasks'] if t['id']=='task');report=root/body['tasks'][0]['report_path'];parked=report.with_suffix('.inspection-retained');report.rename(parked)
        try:inspect('missing-report',expected=False)
        finally:parked.rename(report)
        assert inspect('report-restored')['prompt_sha256']==inputs['prompt_sha256'];checks.append('missing-report-refuses-and-restores')
        zero_fields=['review_context_files','review_source_bytes','review_context_bytes','review_delivery_files'];old=set_quotas('zero-caps',**dict.fromkeys(zero_fields,0));assert inspect('zero-caps-read')['prompt_sha256']==inputs['prompt_sha256'];set_quotas('restore-caps',**{k:old[k] for k in zero_fields});inspect('caps-restored');checks.append('saved-zero-caps-mean-no-additional-limit')
    state=show('before-native-guard');code,wire=call('actual-review-guard',['task','review',work],dict(schema_version=1,event_id='native-review-stale-revision',expected_revision=state['revision']+1,task_id='task'));assert code!=0 and 'review-revision-conflict' in json.dumps(wire),wire
    after=show('after-native-guard');assert after==state and after['planning']['reviewer'].get('calls',0)==state['planning']['reviewer'].get('calls',0)
    checks.append('actual-native-review-requires-current-revision-without-call-or-acceptance')
    result=dict(status='PASS',root=str(root),work=work,binary_source=binary_source,checks=checks,reviewer_started=False,accepted=False,global_watchdog=None)
    fixture.publish(out/'result.json',result);print('MANAGED_REVIEW_INPUTS_PASS '+str(len(checks))+' assertions')


def main():
    """Retain exact helper/normal-profile inputs and original failure channels."""
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['binary','profile','output']:parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--review-context-bytes',type=int);parser.add_argument('--reuse-from',type=Path);parser.add_argument('--before',action='store_true');parser.add_argument('--binary-source',action='store_true');a=parser.parse_args();binary=a.binary.resolve();profile=a.profile.resolve();out=a.output.resolve()
    inputs=dict(binary=str(binary),binary_sha256=native.fixture.digest(binary.read_bytes()),profile_sha256=native.fixture.digest(profile.read_bytes()),helpers=native.helper_inputs(Path(__file__)),global_watchdog=None)
    try:
        run(binary,profile,out,reuse=a.reuse_from.resolve() if a.reuse_from else None,before=a.before,binary_source=a.binary_source,context_bytes=a.review_context_bytes)
        assert native.fixture.digest(binary.read_bytes())==inputs['binary_sha256'] and native.fixture.digest(profile.read_bytes())==inputs['profile_sha256'] and all(native.fixture.digest(Path(n).read_bytes())==h for n,h in inputs['helpers'].items())
        native.fixture.publish(out/'inputs.json',inputs)
    except BaseException:
        if out.is_dir():native.fixture.publish(out/'inputs.json',inputs);native.fixture.publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
        raise
if __name__=='__main__':main()
