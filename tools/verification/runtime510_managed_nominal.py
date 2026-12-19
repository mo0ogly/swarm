#!/usr/bin/env python3
"""Qualify a separate managed reference case with real I0 controls/reviewer.

Existing public managed setup/worker helpers produce the candidate and handoffs.
Fixture-only Local identities and BLP policy are configured through the existing
public operations before planning, never represented as Fabrice's credentials.
No SQL write, SDK, engine edit, paid model, acceptance or watchdog is used. A
configured policy and diagnostic permit do not prove global BLP enforcement.
"""
import argparse
import json
import os
from pathlib import Path
import re
import sys
import traceback

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'tests'))
import rust_agent_model_route as fixture
import rust_managed_auto_worker as managed
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import provider_program, read_reviewer_marker
from rust_native_reviewer import finance


ADMIN = 'runtime-nominal-fixture-admin-token'
READER = 'runtime-nominal-fixture-reader-token'
LOW = 'runtime-nominal-fixture-low-token'
LABEL = dict(level='secret', compartments=['billing'])
CONTROL = """from pathlib import Path
import os,json,hashlib
raw=Path('tracked.txt').read_bytes()
assert raw==b'Committed planning input\\n'
fd=os.open('nominal-control-invoked.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'w') as stream:
 json.dump(dict(pid=os.getpid(),ppid=os.getppid(),cwd=os.getcwd(),input_sha256=hashlib.sha256(raw).hexdigest()),stream);stream.flush();os.fsync(stream.fileno())
print('NOMINAL-I0-CONTROL',flush=True)
"""


def build_managed_reviewer_program(sources, source_inventory, workflow, protocol, event_id):
    """Return the fixed inert program bound to the exact archived native framing.

    Read the 510 framing member and require its recorded source hash. Combine it
    with the actual public reviewer workflow and expected candidate protocol.
    Changed source/helper framing, invalid JSON or compilation errors propagate
    before admission. This emits no receipt or authority: the actual native
    controller must still run, wait and publish its own original. The child
    decodes the complete suffix, rejects duplicate/nonfinite JSON and requires
    actual native invocation. No Root response file or network is consulted.
    """
    source_name='rust/crates/swarm-engine/src/root_store/review_preview/inputs.rs'
    source=(sources/source_name).read_bytes();inventory=json.loads(source_inventory.read_bytes())
    assert fixture.digest(source)==inventory[source_name]
    strings=[json.loads(s) for s in re.findall(r'prompt.push_str\(("(?:[^"\\]|\\.)*")\);',source.decode())]
    framing=[s for s in strings if s.startswith('\nReview EVERY task')]
    assert len(framing)==1
    prefix=workflow['prompt']+framing[0]
    program=provider_program(dict(case='pass',source='',marker_event=event_id))
    old=b"body=json.loads(raw.decode().rsplit('Do not use tools.\\n',1)[1]);protocol=body['managed_protocol'];context=protocol['context']"
    assert program.count(old)==1
    replacement=("PREFIX="+repr(prefix.encode())+"\nEXPECTED="+repr(protocol)+"\n"
        "def unique(pairs):\n d={}\n for k,v in pairs:\n  if k in d:raise ValueError('duplicate JSON key')\n  d[k]=v\n return d\n"
        "def constant(value):raise ValueError('nonfinite JSON')\n"
        "if not raw.startswith(PREFIX):raise ValueError('exact reviewer framing required')\n"
        "body=json.loads(raw[len(PREFIX):].decode(),object_pairs_hook=unique,parse_constant=constant)\n"
        "protocol=body['managed_protocol'];context=protocol['context']\n"
        "if protocol!=EXPECTED or body['native_invocation_supported'] is not True:raise ValueError('actual native protocol required')")
    program=program.replace(old,replacement.encode());compile(program,'<fixed-owned-reviewer>','exec')
    return program


def work_attribute(root, work, revision):
    """Bind the two CLI views of this synthetic Work to the owned Root and current BLP revision."""
    directory = (root / '.swarm').stat()
    database = (root / '.swarm/state.db').stat()
    scope = f'swarm.work-views.v1:{directory.st_dev}:{directory.st_ino}:{database.st_dev}:{database.st_ino}:{work}'
    return dict(schema_version=1, event_id=f'views-{revision}-{work}', expected_revision=revision,
                expected_trust_revision=1, canonical_digest=fixture.digest(scope.encode()),
                project_path=str(root.resolve()), classification=LABEL,
                reason='Both CLI projections of the entire synthetic Work remain secret billing')


def view_environment(args, environment):
    """Supply the local synthetic operator only to CLI reads, never to a worker or server."""
    if list(args[:2]) in (['work', 'show'], ['task', 'review-status']):
        return dict(environment, SWARM_TRUST_TOKEN=ADMIN)
    return environment


class WorkViews:
    """Attach the billing classification through Trust for every Work this fixture creates."""

    def secure_views(self, journal):
        """Enroll the initial Work and track later explicit I3 attributions without hiding drift."""
        self.view_journal = journal
        self.attribute_work(self.work)

    def attribute_work(self, work):
        """Require a matching pre-state and a successful attribution before adopting new Trust bytes."""
        key = str(self.root)
        path = self.root / '.swarm/trust-actions.json'
        assert self.view_journal[key] == path.read_bytes()
        original = self.environment
        try:
            self.environment = dict(original, SWARM_TRUST_TOKEN=ADMIN)
            self.ok(['trust', 'blp-object-attribute'], work_attribute(self.root, work, 1))
        finally:
            self.environment = original
        self.view_journal[key] = path.read_bytes()

    def call(self, args, value=None):
        """Use a synthetic operator for views only and classify new Works after initial setup."""
        original = self.environment
        try:
            self.environment = view_environment(args, original)
            code, reply = super().call(args, value)
        finally:
            self.environment = original
        if not code and args[:2] == ['work', 'create'] and hasattr(self, 'view_journal'):
            self.attribute_work(reply['work']['id'])
        return code, reply


def configure_security(owned):
    """Configure real fixture Local mappings/BLP using public operations only.

    Save synthetic credentials in fixture inputs, not real secrets. Keep tokens
    out of the default environment inherited by workers. A valid diagnostic
    precedes low-clearance and anonymous refusals; none is a runtime permit.
    Return exact Trust bytes for later drift checking, never an authority token.
    """
    def trust(name, value, token='', success=True):
        """Retain authenticated CLI channels without leaking bearer environment."""
        prior = owned.environment.pop('SWARM_TRUST_TOKEN', None)
        try:
            owned.environment['SWARM_TRUST_TOKEN'] = token
            code, reply = owned.call(['trust', name], value)
            assert (code == 0) == success, (name, reply)
            return reply
        finally:
            owned.environment.pop('SWARM_TRUST_TOKEN', None)
            if prior:
                owned.environment['SWARM_TRUST_TOKEN'] = prior
    config = dict(schema_version=1,event_id='reference-security-init',expected_revision=0,
        reason='Explicit synthetic reference identities; no Fabrice account',
        policy=dict(mandate_ttl_seconds=3600,unknown_reconcile_seconds=0,
            evidence_retention_days=365,require_separation=True),
        identities=[dict(subject='fixture-admin',token=ADMIN,integrity=3,roles=['admin']),
            dict(subject='fixture-reader',token=READER,integrity=1,roles=['requester']),
            dict(subject='fixture-low',token=LOW,integrity=1,roles=['requester'])])
    trust('config-preview', config)
    trust('config-apply', config)
    policy=dict(schema_version=1,
        levels=[dict(id='public',name_fr='Public',name_en='Public'),dict(id='secret',name_fr='Secret',name_en='Secret')],
        compartments=['billing'],clearances={'fixture-admin':LABEL,'fixture-reader':LABEL,
            'fixture-low':dict(level='public',compartments=[])},preparation_quarantine=True)
    trust('blp-policy-apply',dict(schema_version=1,event_id='reference-blp-policy',expected_revision=0,
        expected_trust_revision=1,reason='Explicit source/sink diagnostic; quarantine remains enabled',policy=policy),ADMIN)
    shown=trust('blp-show',{},ADMIN)
    assert shown['capability']['configured'] and shown['capability']['preparation_quarantined']
    diagnostic=dict(schema_version=1,expected_revision=1,sources=[LABEL],destination=LABEL)
    positive=trust('blp-check',diagnostic,READER)
    assert positive['diagnostic_only'] and positive['allowed_by_supplied_labels'] and not positive['runtime_authorized']
    refused=trust('blp-check',diagnostic,LOW)
    assert not refused['allowed_by_supplied_labels'] and not refused['runtime_authorized']
    anonymous=trust('blp-show',{},success=False)
    assert anonymous['failure']['code']=='authorization_required'
    fixture.publish(owned.output/'security-checks.json',dict(
        local_identities=True,blp_configured=True,quarantine_enabled=True,
        authorized_diagnostic=True,low_clearance_diagnostic_refused=True,anonymous_refused=True,
        runtime_enforcement_proven=False,fabrice_identity_created=False))
    return (owned.root/'.swarm/trust-actions.json').read_bytes()


def verify_existing(a):
    """Verify exact replay funding and observe compiled security on the same Root.

    The retained successful managed result supplies only locators; actual CLI,
    journal, I0 witness and read-only ledger are rechecked. This phase launches
    no provider and changes no policy. A successful authenticated metadata read
    precedes the anonymous refusal. Metadata is a compiled declaration, not
    observed global enforcement or a release/reader authorization capsule.
    """
    previous=a.verify_existing.resolve(strict=True)
    saved=json.loads((previous/'result.json').read_bytes())
    binary=a.binary.resolve(strict=True);out=a.output.resolve();out.mkdir(mode=0o700,exist_ok=False)
    assert saved['status']=='PASS_MANAGED_LIFECYCLE_ONLY' and saved['binary_sha256']==fixture.digest(binary.read_bytes())
    root=Path(saved['root']);work=saved['work']
    request=json.loads((previous/'review.input.json').read_bytes())
    env=dict(os.environ,CODEX_HOME=str(root/'codex-home'));env.pop('SWARM_TRUST_TOKEN',None)
    try:
        def call(label,args,value=None,token=None,success=True):
            """Retain public channels and limit synthetic bearer use to this call."""
            environment=dict(env)
            if token is not None:environment['SWARM_TRUST_TOKEN']=token
            code,reply=invoke(binary,root,out,label,args,value,environment=view_environment(args,environment))
            assert (code==0)==success,(label,reply)
            return reply
        before=call('before',['work','show',work]);ledger=finance(root,work)
        fixture.publish(out/'finance-before.json',ledger)
        marker=read_reviewer_marker(root,request['event_id'])
        journal=(root/'.swarm/trust-actions.json').read_bytes()
        replay=call('replay',['task','review',work],request)
        assert replay['replayed'] and replay['review_id']==saved['review_id'] and not replay['task_accepted']
        assert call('after',['work','show',work])==before
        ledger_after=finance(root,work)
        fixture.publish(out/'finance-after.json',ledger_after)
        assert ledger_after==ledger and read_reviewer_marker(root,request['event_id'])==marker
        metadata=call('security-show',['trust','security-show'],dict(schema_version=1),ADMIN)
        assert metadata['kind']=='security-observation-v1' and metadata['observation_scope']=='configuration-and-compiled-declared-inventory-only'
        assert ADMIN not in json.dumps(metadata)
        refused=call('security-anonymous',['trust','security-show'],dict(schema_version=1),success=False)
        assert refused['failure']['code']=='authorization_required'
        assert (root/'.swarm/trust-actions.json').read_bytes()==journal
        assert call('after-security',['work','show',work])==before
        fixture.publish(out/'result.json',dict(status='PASS_REPLAY_AND_SECURITY_OBSERVATION',root=str(root),work=work,
            replay_without_provider_or_extra_debit=True,work_and_policy_unchanged=True,
            authenticated_metadata=True,anonymous_refused=True,
            blp_runtime_enforced=metadata['domains'][0]['runtime_enforced'],
            qualification=metadata['domains'][0]['qualification'],
            scope=metadata['observation_scope'],global_security_acceptance=False,global_watchdog=None))
        print('PASS replay without debit; authenticated security observation, no global security acceptance')
    except BaseException:
        fixture.publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
        raise


def main():
    """Run the separate managed fixture, then real candidate/control/review APIs.

    Inputs name a normal image/profile, its restored source tree/inventory, and
    a fresh evidence directory. Factory injection changes fixture orchestration
    only: all configuration still uses the real CLI and no engine reply is
    replaced. Restore the factory even on failure. Owned subreaper cleanup
    remains mandatory. Refusal stops dependent steps and retains the traceback.
    PASS covers this declared managed lifecycle, not ordinary S01 independence,
    human identity, global BLP integration or independent quality acceptance.
    """
    p=argparse.ArgumentParser(description=__doc__)
    for name in ['binary','profile','sources','source-inventory','output']:
        p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--verify-existing',type=Path)
    a=p.parse_args()
    if a.verify_existing:
        verify_existing(a)
        return
    binary=a.binary.resolve(strict=True);out=a.output.resolve()
    out.mkdir(mode=0o700,exist_ok=False)
    qualification=json.loads(a.profile.read_bytes());sha=fixture.digest(binary.read_bytes())
    assert qualification['sha256']==sha and qualification['no_fixture_feature'] and qualification['all_core_test_false'] and qualification['all_core_features_empty']
    original_factory=fixture.Fixture;security={}
    class SecuredFixture(WorkViews, original_factory):
        """Owned fixture construction followed by explicit public test enrollment."""
        def __init__(self,*args,**kwargs):
            """Preserve the normal constructor and configure no real user identity."""
            super().__init__(*args,**kwargs)
            self.environment.pop('SWARM_TRUST_TOKEN',None)
            security[str(self.root)]=configure_security(self)
            self.secure_views(security)
    try:
        fixture.Fixture=SecuredFixture
        controls=[dict(id='actual-candidate-source',command=['python3','-c',CONTROL],
            criteria=[1],inputs=['tracked.txt'],review_output=True,
            justification='Read committed candidate input and observe actual I0 control')]
        # No source_entries: retain the configured Git author rather than the
        # old helper's shadowed source-entry variable in its commit arguments.
        managed.worker.subreaper_scope(lambda:managed.run(binary,a.profile.resolve(),out/'workers',
            controls=controls,source_entries=None),lambda error:None,managed.parent_death.subreaper)
        birth=json.loads((out/'workers/fixture.json').read_bytes());root=Path(birth['root']);work=birth['work']
        environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'));environment.pop('SWARM_TRUST_TOKEN',None)
        def call(label,args,value=None):
            """Require retained CLI success without continuing past a refusal."""
            code,reply=invoke(binary,root,out,label,args,value,environment=view_environment(args,environment))
            assert code==0,(label,reply)
            return reply
        def show(label):
            """Read the real Work through its normal CLI, not a seeded snapshot."""
            return call(label,['work','show',work])['work']
        current=show('before-controls');mission=call('mission',['mission','show',work])
        if mission['paused']:
            call('resume-mission',['mission','resume',work],dict(schema_version=1,event_id='reference-resume-mission',expected_revision=current['revision'],reason='Explicit isolated control/review qualification'))
        current=show('before-planning')
        if current['planning'].get('paused'):
            call('resume-planning',['planning','resume',work],dict(schema_version=1,event_id='reference-resume-planning',expected_revision=current['revision'],reason='Keep planning active during isolated control/review qualification'))
        def request(event):
            """Bind every new intent to its current public optimistic revision."""
            return dict(schema_version=1,event_id=event,expected_revision=show(event+'-work')['revision'],task_id='task')
        candidate=call('candidate',['task','validation-candidate',work],request('reference-candidate'))
        controls=call('controls',['task','validate',work],request('reference-controls'))
        assert controls['controls_passed'] and not controls['task_accepted']
        review_request=request('reference-managed-review')
        inputs=call('review-inputs',['task','review-inputs',work],review_request)
        protocol=inputs['managed_protocol']
        workflow=call('reviewer-workflow',['agent-workflow','reviewer'])
        program=build_managed_reviewer_program(a.sources,a.source_inventory,workflow,protocol,review_request['event_id'])
        fixture.publish(out/'reviewer-program.py',program);fixture.publish(root/'codex',program);(root/'codex').chmod(0o700)
        before=show('before-review');review_request['expected_revision']=before['revision']
        result=call('review',['task','review',work],review_request)
        assert result['review_recorded'] and result['verdict_applicable'] and not result['task_accepted']
        after=show('after-review');review=next(t for t in after['tasks'] if t['id']=='task')['independent_review']
        assert review['state']=='passed' and len(review['managed_tasks'])==len(protocol['context']['tasks'])
        marker=read_reviewer_marker(root,review_request['event_id'])
        frame=(root/'.swarm'/('native-review-'+fixture.digest(review['id'].encode())+'.receipt')).read_bytes()
        magic,length,digest,body=frame.split(b'\n',3);original=json.loads(body)
        assert magic==b'SR1' and int(length)==len(body) and fixture.digest(body).encode()==digest
        assert original['waited'] and original['grant_attempted'] and original['channel_closed'] and not original['failed']
        assert original['managed_review']['protocol']==protocol
        assert original['managed_review']['prompt_sha256']==json.loads(marker)['stdin_sha256']
        fixture.publish(out/'original.frame',frame)
        reconciled=call('reconcile',['task','review-reconcile',review['id']])
        replay=call('replay',['task','review',work],review_request)
        assert reconciled['replayed'] and replay['replayed'] and replay['review_id']==review['id']
        assert show('after-replay')==after and read_reviewer_marker(root,review_request['event_id'])==marker
        assert (root/'.swarm/trust-actions.json').read_bytes()==security[str(root)]
        fixture.publish(out/'result.json',dict(status='PASS_MANAGED_LIFECYCLE_ONLY',root=str(root),work=work,
            binary_sha256=sha,review_id=review['id'],controls_passed=True,actual_reviewer=True,
            replay_without_provider=True,identity_blp_configured_before_planning=True,
            identity_blp_journal_unchanged=True,global_identity_blp_enforcement_proven=False,
            ordinary_nominal_qualified=False,S01_or_B_despite_A_qualified=False,task_accepted=False,
            sdk_used=False,global_watchdog=None))
        print('PASS managed controls and native reviewer; identity/BLP configured, global enforcement not claimed')
    except BaseException:
        fixture.publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
        raise
    finally:
        fixture.Fixture=original_factory


if __name__=='__main__':
    main()
