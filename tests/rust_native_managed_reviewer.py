#!/usr/bin/env python3
"""Run the actual managed native reviewer with an owned inert provider.

Real managed workers/candidate/three controls precede invocation; no positive SQL,
accepted task, paid model, automatic retry or global verification watchdog. Assert
whole-cohort original/certificate/context, one debit, replay and refusal/recovery.

Provider contract (engine primary native_provider_workspace.rs): the real cwd of
the inert provider is the engine-labelled I0 output leaf
`.swarm/biba-i0/reviewer/{request.event_id}` (claim = request.event_id, selected
by the verified request, never a client path); engine creation/labelling/inode
binding confer no authority and bytes written there stay I0. The fixture config
is serialized JSON embedded in the generated program (no Root file read, no cwd
fallback) and the real-invocation observation marker is published 0600 O_EXCL in
that I0 leaf. The historical root-level marker of older runs is recognized as an
incompatible schema (historical evidence) — never silently consumed.
"""
import argparse,inspect,json,os,subprocess,sys,traceback,uuid
from pathlib import Path
from urllib.parse import urlencode
from rust_native_http_cli import Server, finish as finish_server
import rust_native_managed_review_inputs as inspection
from rust_planning_rejection_recovery import PROGRAM as PLANNER_PROGRAM
from rust_planning_worker_public_flow import pending
from rust_native_task_validation import invoke
from rust_native_reviewer import finance

if __package__ in (None,''):
 sys.path.insert(0,str(Path(__file__).resolve().parent))


def provider_program(config):
 """Return the generated inert provider program bytes for THIS frozen config.

 Purpose: build the standalone `#!/usr/bin/python3` program the engine launches
 as the managed native reviewer. Inputs: `config` — the small dict of fixture
 options (`case` in pass/partial/protocol/publish-refusal/source/startup, `source` absolute path
 used only by the source variant, `marker_event` = the request event_id naming
 the I0 reviewer leaf). Output: bytes, with the config serialized JSON embedded
 quoting-safe (the json.dumps string literal is repr-escaped) so the provider
 NEVER reads a Root-relative config file and has NO cwd fallback. The program:
 reads the simulated protocol fixture from stdin, opens the observation marker
 in its cwd (the engine's I0 reviewer leaf) with O_CREAT|O_EXCL 0600 plus
 flush/fsync — pid/ppid/stdin_sha256/context_sha256/catalog_sha256/
 native_invocation_supported only, an observation never a permission — then for
 the `source` variant writes the DECLARED ABSOLUTE tracked file with real
 os.open 0700, never a relative Root path. Errors: a ValueError from the
 embedding if the config is not JSON-serializable. Limits: this program is an
 explicit simulated fixture protocol; standalone runs prove no Biba, no native
 permission and no acceptance.
 """
 embedded=json.dumps(config)
 text='''#!/usr/bin/python3
import hashlib,json,os,sys
%s
raw=sys.stdin.buffer.read()
body=managed_prompt_document(raw.decode());protocol=body['managed_protocol'];context=protocol['context']
config=json.loads(%r)
fd=os.open('managed-reviewer-invoked.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'x') as f:
 json.dump(dict(pid=os.getpid(),ppid=os.getppid(),stdin_sha256=hashlib.sha256(raw).hexdigest(),context_sha256=protocol['context_sha256'],catalog_sha256=protocol['catalog_sha256'],native_invocation_supported=body['native_invocation_supported']),f);f.flush();os.fsync(f.fileno())
entries=[]
quotes=[tuple(q) if isinstance(q,list) else (q['id'],q['text']) for q in protocol['catalog']['quotes']]
for task in context['tasks']:
 refs={span['reference'] if isinstance(span,dict) else (span if span>=0 else ~span)
       for original in protocol['catalog']['originals'] if original['name']==task['binding']['report'] and original['kind']=='source'
       for span in original['spans']}
 ref=next(quote_id for quote_id,text in quotes if quote_id in refs and len(text.encode())>=8)
 entries.append(dict(task=task['task'],reason='Current candidate inspected through actual native fixture',criteria=[dict(index=i+1,verdict='pass',evidence_ref=ref) for i,_ in enumerate(task.get('criteria') or [])]))
if config['case']=='startup':raise SystemExit(101)
if config['case']=='partial':entries=[]
if config['case']=='publish-refusal':pass
if config['case']=='source':
 fd=os.open(config['source'],os.O_WRONLY|os.O_CREAT|os.O_TRUNC,0o700)
 with os.fdopen(fd,'w') as f:f.write('Changed native reviewer candidate source\\n')
reply=dict(catalog_sha256=protocol['catalog_sha256'],candidate_commit=context['candidate_commit'],tasks=entries)
reply_text=json.dumps(reply)
# Keep the provider transport valid and let the domain decoder reject the
# original reply. The format fix already handles a correctly closed JSON fence.
if config['case']=='protocol':reply_text='\\x60\\x60\\x60json\\n'+reply_text
print(json.dumps(dict(type='item.completed',item=dict(type='agent_message',id='review',text=reply_text))),flush=True)
print(json.dumps(dict(type='turn.completed',usage=dict(input_tokens=7,output_tokens=8))),flush=True)
'''%(inspect.getsource(inspection.managed_prompt_document),embedded)
 return text.encode()


def reviewer_leaf(root,event_id):
 """Resolve the engine-labelled I0 reviewer leaf of a verified public claim.

 Purpose: bind every fixture marker read to the REAL output leaf the engine
 selected for `event_id`, instead of consuming an arbitrary caller path.
 Inputs: `root` — the owned run root containing `.swarm`; `event_id` — the
 public request event id (simple `managed-native-review-<hex>` token, no
 separators). Output: the `Path` `root/.swarm/biba-i0/reviewer/{event_id}`.
 Errors: ValueError for a non-simple claim, path traversal or containment
 mismatch (resolved leaf escaping the reviewer scope); FileNotFoundError when
 the engine has not created the scope or the leaf yet; RuntimeError if the
 leaf or the scope is a symlink (I0 leaf is engine-created, never a link).
 Limits: read-only; existing leaf bytes stay I0 and confer no authority.
 """
 if not event_id or set(event_id)-set('abcdefghijklmnopqrstuvwxyz0123456789-') or event_id.startswith('-'):
  raise ValueError('invalid review event claim: '+repr(event_id))
 scope=root/'.swarm'/'biba-i0'/'reviewer'
 if scope.is_symlink():
  raise RuntimeError('reviewer i0 scope must be engine-created, never a link: '+str(scope))
 if not scope.is_dir():
  raise FileNotFoundError('reviewer i0 scope absent (engine has not created it): '+str(scope))
 leaf=scope/event_id
 if leaf.is_symlink():
  raise RuntimeError('reviewer i0 leaf must be engine-created, never a link: '+str(leaf))
 if not leaf.is_dir():
  raise FileNotFoundError('reviewer i0 leaf absent (not a client path): '+str(leaf))
 if leaf.resolve().parent!=scope.resolve():
  raise ValueError('i0 leaf escapes reviewer containment: '+repr(event_id))
 return leaf


def read_reviewer_marker(root,event_id,expected_owner=None):
 """Read the real-invocation marker inside the claim's I0 reviewer leaf.

 Purpose: observe the provider's real invocation marker where the contract
 publishes it. Inputs: `root`, `event_id` as for `reviewer_leaf`; there is
 deliberately NO wait option — every caller reads ONCE after the CLI call
 whose real outcome is already known (the marker can only have been published
 or not); `expected_owner` optionally fixes the (st_dev, st_ino) the leaf must
 still have. Output: the marker's EXACT bytes — the source of truth for any
 later comparison, never re-serialized or canonicalized. Errors:
 FileNotFoundError when no marker was published after the real invocation
 (raised, never a silent success or a wait); RuntimeError for a symlinked
 marker, for an expected_owner mismatch, and when only the HISTORICAL root
 marker exists — an incompatible older schema, recognized as such instead of
 a silent fallback. Limits: the marker is fixture observation only: it proves
 neither Biba, nor native permission, nor acceptance, nor process identity
 (pid/ppid are coherence fields, never a qualification).
 """
 leaf=reviewer_leaf(root,event_id)
 if expected_owner is not None:
  info=os.stat(leaf)
  if (info.st_dev,info.st_ino)!=expected_owner:
   raise RuntimeError('reviewer i0 leaf owner changed since retention: '+repr(event_id))
 marker=leaf/'managed-reviewer-invoked.json'
 if marker.is_symlink():
  raise RuntimeError('reviewer marker must be a real file, never a link: '+str(marker))
 try:return marker.read_bytes()
 except FileNotFoundError as e:
  if (root/'managed-reviewer-invoked.json').exists():
   raise RuntimeError('historical root-level marker found: incompatible legacy schema, not consumed') from e
  raise


def diagnostic_rows(call, work, producer, label, query='', kind=''):
 """Read the retained producer journal through the real filtered CLI.

 The result is a cursor page ordered by the saved policy. This isolated run
 expects one page for its explicitly selected fields and asserts its boundary.
 """
 page=call(label,['logs','query',work,producer],dict(schema_version=1,query=query,kind=kind))
 assert not page['more'],page
 return page['entries']


def read_diagnostics_over_http(binary,root,out,environment,work,producer,attempt,wanted):
 """Round-trip the real wired journal with and without an owned web session.

 Requests carry their cookie only in memory. The native local guard and the
 separate Authority policy test cover different permission boundaries.
 """
 server=Server(binary,root,out,'review-diagnostics',environment=environment)
 primary=None
 try:
  path='/api/v1/logs?'+urlencode(dict(work=work,agent=producer,q=attempt,kind='review-info'))
  page=server.request(path)
  assert page['entries']==wanted and not page['more']
  server.request(path,authorized=False,status=403,observe=False)
  server.request('/api/v1/logs?'+urlencode(dict(work='missing-work',agent=producer,q=attempt)),status=404)
  assert server.key not in json.dumps(page)
  server.stop()
 except BaseException as error:
  primary=error
 finally:
  finish_server(server,primary)


def check_protocol_dispatch(root, work, after, task, review, private, frame, rows, call, shown, publish):
 """Apply an inert planner decision to the exact retained protocol refusal.

 Only the fixture planner spends one activation. The review stays refused,
 the original frame and worker/control records remain exact, and no reviewer
 call or acceptance occurs. The planner receives a frozen fixture proposal.
 """
 scope=task['scope_id']
 selected=pending(after,scope)
 assert review['id'] in selected
 first_pending=next(e for e in after['planning']['inbox'] if not e.get('decision'))
 assert first_pending['scope']==scope,first_pending['scope']
 instruction='Review the same evidence independently and return the complete criterion verdict in JSON.'
 proposal=dict(input_events=selected,reason='Respond to the verified reviewer protocol refusal',
               operations=[dict(kind='review-retry',id=task['id'],next=instruction)])
 needle="proposal=json.load(open('planning-proposal.json'))"
 assert PLANNER_PROGRAM.count(needle)==1
 program=PLANNER_PROGRAM.replace(needle,'proposal=json.loads('+repr(json.dumps(proposal))+')')
 compile(program,'inert-review-retry-planner','exec')
 executable=root/'codex'
 publish(executable,program.encode())
 executable.chmod(0o700)
 step=call('review-retry-planner-step',['planning','step',work])
 assert step['selected_scope']==scope and step['run']['decision_applied']
 current=shown('after-protocol-dispatch')
 current_task=next(t for t in current['tasks'] if t['id']==task['id'])
 assert task.get('next')!=instruction and current_task==dict(task,next=instruction),current_task
 inbox={event['id']:event for event in current['planning']['inbox']}
 decisions={inbox[event]['decision'] for event in selected}
 assert len(decisions)==1 and all(decisions)
 assert current['planning']['reviewer']==after['planning']['reviewer']
 after_rows=finance(root,work)
 assert len(after_rows)==len(rows)+1 and all(row in after_rows for row in rows)
 assert any(row[0]==step['claim_id'] for row in after_rows)
 assert private.read_bytes()==frame


def run(binary,profile,out,case='pass',reuse=None,before_binary=None,pending_dependent=False,cumulative_fixture=False,extra_tracked=0):
 """Run one owned native lifecycle; preserve original refusal before recovery.

 Optional reuse names actual retained setup/control originals, never copied
 state. Old-binary refusal is tested before changing the inert program.
 pending_dependent is declared at fixture birth, never injected into retained
 state. cumulative_fixture declares disjoint two-worker outputs and positive
 control fixtures before their initial authorization. All faults follow valid
 original inputs; mutable fixture bytes are restored in finally. Native
 opinion publication never accepts a task or settles billing. The fixture
 config is embedded in the generated program (no Root file) and the provider
 publishes its marker in the engine's I0 reviewer leaf named by the request
 event id. The publish-refusal fault is injected by this PARENT fixture owner
 before the public call, inside `.swarm` next to the i0 tree, with restoration
 preserved; the source fault writes the declared ABSOLUTE tracked file. extra_tracked exercises
 the focused dossier on an isolated large candidate. No
 product binary, guard, UID or privilege is modified.
 """
 out.mkdir(mode=0o700,parents=True,exist_ok=False);fixture=inspection.native.fixture
 inspection.run(binary,profile,out/'inspection',reuse=reuse,context_bytes=0,pending_dependent=pending_dependent,cumulative_fixture=cumulative_fixture,extra_tracked=extra_tracked)
 setup=json.loads((out/'inspection/setup.json').read_bytes());root=Path(setup['root']);work=setup['work']
 environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'));checks=[]
 def call(label,args,value=None,success=True,exe=binary):
  code,wire=invoke(exe,root,out,label,args,value,environment=environment)
  assert (code==0)==success,(label,wire)
  return wire
 def shown(label):return call(label,['work','show',work])['work']
 if extra_tracked:
  # The public inspector already compared the complete saved Work before and after.
  before=json.loads((out/'inspection/focused-large-witness-after.stdout').read_bytes())['work']
 else:
  before=shown('before-review')
 request=dict(schema_version=1,event_id='managed-native-review-'+uuid.uuid4().hex,expected_revision=before['revision'],task_id='task')
 if before_binary:
  refused=call('old-native-guard',['task','review',work],request,False,exe=before_binary)
  assert 'review-managed-candidate-unported' in json.dumps(refused),refused
  assert shown('after-old-guard')==before
  checks.append('old-binary-managed-invocation-refusal-before-change')
 if extra_tracked:
  inputs=json.loads((out/'inspection/focused-large-witness.stdout').read_bytes())
  assert inputs['preview']['work_revision']==request['expected_revision']
 else:
  inputs=call('valid-inputs',['task','review-inputs',work],request)
 producer=inputs['preview']['producer_agent_id']
 if case=='pass':
  # Successful inspection is the witness before applying a fixture-only cap.
  prompt_bytes=len(inputs['prompt'].encode())
  low_cap=prompt_bytes//2
  previous=inspection.ordinary.quotas(
   binary,root,out,'review-diag-lower-'+uuid.uuid4().hex,work,review_context_bytes=low_cap)
  refusal_state=shown('diagnostic-refusal-before')
  refused_request=dict(request,event_id='diagnostic-private-marker-'+uuid.uuid4().hex,
                       expected_revision=refusal_state['revision'])
  reservation=finance(root,work)
  for label in ('preflight-refused','preflight-refused-repeated'):
   rejected=call(label,['task','review',work],refused_request,False)
   assert 'review-context-bytes-exceeded' in json.dumps(rejected),rejected
  assert shown('diagnostic-refusal-after')==refusal_state and finance(root,work)==reservation
  assert not (root/'.swarm/biba-i0/reviewer'/refused_request['event_id']).exists()
  warning_rows=diagnostic_rows(call,work,producer,'diagnostic-warning-query',kind='review-warn')
  warning=[(row,json.loads(row['message'])) for row in warning_rows
           if 'review-context-bytes-exceeded' in row['message']
           and json.loads(row['message'])['work_revision']==refusal_state['revision']]
  assert [event['phase'] for _,event in warning]==['preflight','summary'],warning
  (warning_row,refusal),(summary_row,refused_summary)=warning
  assert refusal['phase']=='preflight' and refusal['level']=='warn' and refusal['outcome']=='refused'
  assert refusal['facts']['limits']['prompt_bytes']==low_cap
  assert refusal['facts']['prompt_bytes']>low_cap and refusal['facts']['source_bytes']==inputs['source_bytes']
  assert refusal['resume']=='resolve-effective-review-limit'
  assert diagnostic_rows(call,work,producer,'diagnostic-refusal-correlation',refusal['review_attempt'])==[warning_row,summary_row]
  assert refused_summary['facts']['last_phase']=='preflight' and refused_summary['facts']['review_id'] is None
  assert refused_summary['facts']['prompt_bytes']==refusal['facts']['prompt_bytes']
  assert refused_request['event_id'] not in warning_row['message']
  # Use the actual saved message cap to make just the diagnostic too large.
  # The authorized Root schema and review prompt cap remain the same.
  def log_cap(label, cap):
   """Apply a supported message cap to this Root only, preserving all other settings."""
   doc=call(label+'-show',['engine-settings','show'])
   values=dict(doc['values'],agent_log_message_max_bytes=cap)
   intent=dict(schema_version=doc['schema_version'],event_id=label+'-'+uuid.uuid4().hex,
               expected_revision=doc['revision'],values=values,reason='Owned diagnostic cap fixture',preview_token='')
   preview=call(label+'-preview',['engine-settings','preview'],intent)
   intent['preview_token']=preview['preview_token']
   call(label+'-apply',['engine-settings','apply'],intent)
   return doc['values']['agent_log_message_max_bytes']

  fault_request=dict(refused_request,event_id='diagnostic-sink-fault-'+uuid.uuid4().hex)
  previous_cap=log_cap('diagnostic-cap-lower','1')
  try:
   baseline=os.environ.get('SWARM_REVIEW_DIAG_BASELINE')
   if baseline:
    try:
     call('preflight-refused-with-log-fault-baseline',['task','review',work],fault_request,False,exe=Path(baseline))
    except json.JSONDecodeError:
     lines=(out/'preflight-refused-with-log-fault-baseline.stderr').read_text().splitlines()
     assert lines[0]=='review-diagnostic-sink: review-diagnostic-log-cap'
     assert json.loads('\n'.join(lines[1:]))['failure']['code']==rejected['failure']['code']
     checks.append('baseline-sink-fault-reproduced-multi-frame-json')
    else:
     raise AssertionError('Diagnostic baseline accepted the expected fault regression')
   fault=call('preflight-refused-with-log-fault',['task','review',work],fault_request,False)
   assert fault['failure']['code']==rejected['failure']['code'],fault
   assert 'review-context-bytes-exceeded' in json.dumps(fault),fault
   assert 'review-diagnostic-sink:review-diagnostic-log-cap' in fault['failure']['causes'],fault
  finally:
   log_cap('diagnostic-cap-restore',previous_cap)
  assert shown('diagnostic-sink-fault-work-unchanged')==refusal_state and finance(root,work)==reservation
  checks.append('review-diagnostic-sink-failure-preserves-business-json')
  inspection.ordinary.quotas(binary,root,out,'review-diag-restore-'+uuid.uuid4().hex,work,
                             review_context_bytes=previous['review_context_bytes'])
  before=shown('before-review-after-diagnostic-refusal')
  request['expected_revision']=before['revision']
  inputs=call('valid-inputs-after-diagnostic-refusal',['task','review-inputs',work],request)
  checks.append('review-diagnostics-size-refusal-no-job-no-provider-no-duplicate')
 protocol=inputs['managed_protocol']
 source=Path(setup['workspace'])/'tracked.txt';source_before=source.read_bytes()
 # The only executable changed belongs to this isolated fixture; provider
 # identity comes from real public setup, never a fabricated SQL row. The
 # config is frozen into the generated program — no Root-relative config file.
 provider_case='protocol' if case=='protocol-dispatch' else case
 program=provider_program(dict(case=provider_case,source=str(source),marker_event=request['event_id']))
 fixture.publish(root/'codex',program);(root/'codex').chmod(0o700)
 rows_before=finance(root,work)
 expected_success=case=='pass'
 # publish-refusal: this PARENT fixture owner plants the obstruction BEFORE
 # the public call, reproducing the real causal order (the provider runs and
 # publishes its marker first, then the engine finds the context path
 # occupied by a directory and refuses). Witness: absent before, real
 # directory after; removal before recovery and guaranteed in finally.
 obstruction=None
 if case=='publish-refusal':
  obstruction=root/'.swarm'/('native-review-context-v1-'+protocol['context_sha256']+'.json')
  assert not obstruction.exists()
  obstruction.mkdir(mode=0o700);assert obstruction.is_dir()
 try:
  result=call('native-review',['task','review',work],request,expected_success)
  after=shown('after-native');task=next(t for t in after['tasks'] if t['id']=='task');review=task['independent_review']
  # The marker lives in the engine-created I0 reviewer leaf named by the
  # request event id; a root-level marker would be outside the contract. The
  # EXACT bytes are frozen BEFORE parsing: the replay below compares these
  # bytes again, never a re-serialized/canonicalized copy of the witness.
  marker=read_reviewer_marker(root,request['event_id'])
  witness=json.loads(marker)
  assert witness['pid']>0 and witness['native_invocation_supported'] and witness['context_sha256']==protocol['context_sha256']
  assert after['planning']['reviewer']['calls']==before['planning']['reviewer'].get('calls',0)+1
  assert task['status']!='accepted'
  rows=finance(root,work);assert len(rows)==len(rows_before)+1 and any(row[0]==review['id'] and row[3]=='estimated' for row in rows)
  checks.append('actual-helper-provider-stream-and-one-budget-reservation-without-acceptance')
  private=root/'.swarm'/('native-review-'+fixture.digest(review['id'].encode())+'.receipt')
  frame=private.read_bytes();magic,size,digest,body=frame.split(b'\n',3)
  assert magic==b'SR1' and int(size)==len(body) and digest.decode()==fixture.digest(body)
  original=json.loads(body);assert original['waited'] and original['grant_attempted'] and original['channel_closed'] and original['schema_version']==2
  snapshot=original['managed_review'];assert snapshot['protocol']==protocol and snapshot['prompt_sha256']==witness['stdin_sha256']
  assert snapshot['protocol']['context_sha256']==protocol['context_sha256'] and (original['failed'] or original['original_reply'])
  fixture.publish(out/'retained-original.frame',frame)
  checks.append('framed-original-retains-full-cohort-protocol-frozen-policy-and-actual-wait')
  if case in ('protocol','protocol-dispatch'):
   assert original['failed'] and original['exit_code']==0 and original['original_reply']
   assert not original['output_complete'] and not original['raw_capture']['failed']
   assert any('review_fragment_protocol' in cause['labels'] for cause in original['causes'])
   assert task['status']=='submitted' and review['state']=='error'
   ready=dict(request,event_id=request['event_id']+'-next',expected_revision=after['revision'])
   refused=call('protocol-retry-unavailable',['task','review-inputs',work],ready,success=False)
   assert 'review-recovery' in json.dumps(refused),refused
   archive=call('protocol-is-not-process-failure',['task','review-archive-failure',review['id']],success=False)
   assert 'review-archive-managed-process-failure-required' in json.dumps(archive),archive
   assert shown('after-protocol-refusals')==after and finance(root,work)==rows
   assert private.read_bytes()==frame
   checks+=['terminal-protocol-refusal-retains-original-without-verdict','process-failure-archive-refuses-protocol-error']
   if case=='protocol-dispatch':
    check_protocol_dispatch(root,work,after,task,review,private,frame,rows,call,shown,fixture.publish)
    checks.append('managed-planner-applies-review-retry-without-review-debit')
   fixture.publish(out/'result.json',dict(status='PASS',checks=checks,paid_provider=False,accepted=False))
   print('MANAGED_REVIEW_PROTOCOL_DISPATCH_PASS' if case=='protocol-dispatch' else 'MANAGED_REVIEW_TERMINAL_PROTOCOL_WITNESS_PASS',flush=True)
   return
  if case=='startup':
   assert original['failed'] and original['exit_code']==101 and not original['original_reply']
   assert review['state']=='error'
   ready=dict(request,event_id=request['event_id']+'-next',expected_revision=after['revision'])
   call('before-archive-refusal',['task','review-inputs',work],ready,success=False)
   archive=call('archive-failure',['task','review-archive-failure',review['id']])
   assert archive['review_recorded'] and not archive['replayed'] and not archive['verdict_applicable'] and not archive['task_accepted']
   archived=shown('after-archive')
   archived_task=next(t for t in archived['tasks'] if t['id']=='task')
   assert archived['revision']==after['revision']+1 and archived_task['status']=='submitted'
   assert not archived_task.get('independent_review') and archived_task['previous_reviews'][-1]==review
   assert archived_task['attempts']==task['attempts'] and archived_task['automatic_validation']==task['automatic_validation']
   assert archived['planning']['reviewer']==after['planning']['reviewer'] and finance(root,work)==rows
   ready['expected_revision']=archived['revision']
   if case=='protocol':
    binding=protocol['context']['tasks'][0]['binding']
    path=root/'docs'/'swarm-review-evidence'/work/'task.json'
    path.parent.mkdir(parents=True,exist_ok=False)
    evidence=dict(schema_version=1,work_id=work,task_id='task',attempt_id=binding['attempt'],
                  candidate_commit=protocol['context']['candidate_commit'],report_sha256=binding['report_sha256'],
                  observations=[dict(criterion=1,source='fixture desktop observation',detail='Exact observed fixture behavior and result')])
    fixture.publish(path,dict(evidence,report_sha256='0'*64))
    call('mismatched-operator-evidence',['task','review-inputs',work],ready,success=False)
    fixture.publish(path,evidence)
    checks.append('operator-evidence-refuses-report-drift')
   preview=call('same-candidate-next-preview',['task','review-inputs',work],ready)
   if case=='protocol':
    evidence_name=path.relative_to(root).as_posix()
    sources=preview['managed_protocol']['catalog']['originals']
    assert any(item['name']==evidence_name and item['kind']=='source' and item['sha256']==fixture.digest(path.read_bytes()) for item in sources)
    assert not preview['preview']['provider_started'] and shown('preflight-unchanged')==archived
    checks.append('operator-evidence-is-attributed-citable-and-readonly')
   assert preview['managed_protocol']['context']['candidate_commit']==protocol['context']['candidate_commit']
   fixture.publish(root/'codex',provider_program(dict(case='pass',source=str(source),marker_event=ready['event_id'])))
   (root/'codex').chmod(0o700)
   next_result=call('same-candidate-next-review',['task','review',work],ready)
   assert next_result['verdict_applicable'] and next_result['review_recorded'] and not next_result['task_accepted']
   replay=call('archive-exact-replay',['task','review-archive-failure',review['id']])
   assert replay['replayed'] and not replay['verdict_applicable']
   assert replay['work']==next_result['work'] and private.read_bytes()==frame
   final_rows=finance(root,work)
   assert len(final_rows)==len(rows)+1 and all(row in final_rows for row in rows)
   assert next_result['work']['planning']['reviewer']['calls']==archived['planning']['reviewer']['calls']+1
   call('archive-passed-refusal',['task','review-archive-failure',next_result['review_id']],success=False)
   assert shown('final-archive-work')==next_result['work']
   checks+=['same-candidate-archive-preserves-failure-and-budget','separate-review-after-archive','archive-replay-and-passed-refusal']
   fixture.publish(out/'result.json',dict(status='PASS',checks=checks,paid_provider=False,accepted=False))
   print('MANAGED_REVIEW_FAILURE_ARCHIVE_PASS',flush=True)
   return
  if extra_tracked:
   assert case=='pass' and result['verdict_applicable'] and result['review_recorded']
   assert review['state']=='passed' and review['id']==result['review_id']
   checked=dict(status='PASS',checks=checks,paid_provider=False,accepted=False,
                provider_started=True,review_id=review['id'],preflight_until=original['job']['preflight_until'])
   fixture.publish(out/'result.json',checked)
   print('PASS managed-review-large-focused-native-invocation',flush=True)
   return
  if case=='publish-refusal':
   # The CLI refused while the parent-owned directory occupied the context
   # path: the review stays running with the receipt retained. The obstruction
   # is removed BEFORE recovery so reconcile runs on real restored state; the
   # finally below still guarantees removal on any earlier failure.
   assert review['state']=='running' and not original['failed']
   if obstruction is not None and obstruction.is_dir():obstruction.rmdir();obstruction=None
   recovered=call('recover-original',['task','review-reconcile',review['id']]);assert recovered['review_recorded'] and recovered['verdict_applicable'] and not recovered['task_accepted']
   after=shown('after-recovery');review=next(t for t in after['tasks'] if t['id']=='task')['independent_review']
   checks.append('original-publication-refusal-recovers-after-owned-fault-removal-without-new-call')
  elif case=='source':
   # Causal chronology is real: the provider writes the declared absolute
   # tracked file during invocation; the parent restores it and reconciles.
   assert source.read_bytes()!=source_before
   fixture.publish(source,source_before)
   recovered=call('source-restored-reconcile',['task','review-reconcile',review['id']]);assert recovered['verdict_applicable']==(not original['failed']) and not recovered['task_accepted']
   after=shown('after-source-restoration');review=next(t for t in after['tasks'] if t['id']=='task')['independent_review']
   checks.append('live-candidate-source-drift-refuses-and-restored-original-recovers-without-call')
  elif case=='partial':
   assert original['failed'] and original['original_reply'] and review['state']=='error' and not review.get('managed_tasks')
   recovered=call('failed-original-reconcile',['task','review-reconcile',review['id']]);assert recovered['replayed'] and not recovered['verdict_applicable']
   checks.append('partial-cohort-is-explicit-failed-call-not-partial-verdict')
  if not original['failed']:
   assert review['state']=='passed' and review['candidate_commit']==protocol['context']['candidate_commit']
   assert len(review['managed_tasks'])==len(protocol['context']['tasks'])
   context_file=root/review['context'];context_bytes=context_file.read_bytes();assert fixture.digest(context_bytes)==review['context_sha256']==protocol['context_sha256']
   assert json.loads(context_bytes)==protocol['context']
   checks.append('complete-cohort-candidate-and-content-addressed-context-published')
   # Valid replay precedes corruption. Retain exact owned bytes; no new
   # provider or refund follows a public-context corruption/refusal.
   call('context-valid',['task','review-reconcile',review['id']])
   try:
    fixture.publish(context_file,context_bytes+b' ')
    call('context-corruption-refusal',['task','review-reconcile',review['id']],success=False)
    assert shown('context-refused-work')==after
   finally:fixture.publish(context_file,context_bytes)
   call('context-restored',['task','review-reconcile',review['id']])
   checks.append('published-context-corruption-refuses-and-restores-without-state-change')
  if case=='pass':
   candidates=diagnostic_rows(call,work,producer,'diagnostic-info-query','review_attempt','review-info')
   phases=[json.loads(row['message']) for row in candidates]
   expected=['preflight','reservation','execution','grant','process','reply','receipt','publication','summary']
   assert [event['phase'] for event in phases]==expected,phases
   ids={event['review_attempt'] for event in phases}
   assert len(ids)==1 and refusal['review_attempt'] not in ids
   diagnostic_attempt=ids.pop()
   preflight,reserve,execution,grant,process,reply,receipt,publish,summary=phases
   assert all(event['elapsed_ms']>=0 and event['producer_attempt']==inputs['preview']['attempt_id'] for event in phases)
   assert reserve['facts']['review_id']==review['id'] and reserve['facts']['calls']==after['planning']['reviewer']['calls']
   assert grant['facts']['grant_written'] and process['facts']['helper_registered']
   assert reply['facts']['opinion']=='passed' and reply['facts']['exit_code']==0
   assert publish['facts']['review_recorded'] and publish['facts']['verdict_applicable'] and not publish['facts']['task_accepted']
   assert execution['facts']['review_id']==receipt['facts']['review_id']==review['id']
   assert receipt['facts']['waited'] and not receipt['facts']['failed']
   assert not process['facts']['duration_expired'] and process['facts']['transport_error_count']==0
   facts=summary['facts']
   assert facts['last_phase']=='publication' and facts['review_id']==review['id']
   assert facts['review_recorded'] and facts['verdict_applicable'] and not facts['task_accepted']
   assert facts['prompt_bytes']==preflight['facts']['prompt_bytes']
   assert facts['build']==call('diagnostic-binary-version',['version'])['binary']
   retained='\n'.join(row['message'] for row in candidates+warning_rows)
   for private in (str(root),request['event_id'],'Current candidate inspected through actual native fixture',
                   'UNTRACKED-PRIVATE-SOURCE-NOT-IN-CANDIDATE','Return only JSON','stdin_sha256','context_sha256'):
    assert private not in retained,private
   checks.append('review-diagnostics-phases-and-summary-no-private-data')
  replay=call('event-replay',['task','review',work],request);assert replay['replayed'] and replay['review_id']==review['id'] and not replay['task_accepted']
  assert shown('after-replay')==after and finance(root,work)==rows and read_reviewer_marker(root,request['event_id'])==marker
  checks.append('exact-event-and-explicit-original-replay-never-rerun-provider-or-debit')
  if case=='pass':
   assert diagnostic_rows(call,work,producer,'diagnostic-replay-correlation',diagnostic_attempt)==candidates
   assert diagnostic_rows(call,work,producer,'diagnostic-exact-kind-no-match',diagnostic_attempt,'review-warn')==[]
   # Web starts a real conductor. This observation is read-only and owns
   # the fixture Root; quiesce its automatic mission before launching Web.
   mission_before=call('diagnostic-http-mission-before',['mission','show',work])
   was_paused=mission_before['paused']
   assert isinstance(was_paused,bool),mission_before
   if not was_paused:
    call('diagnostic-http-pause',['mission','pause',work],dict(schema_version=1,
         event_id='review-diag-http-pause-'+uuid.uuid4().hex,expected_revision=after['revision'],
         reason='Isolated read-only review journal observation'))
   assert call('diagnostic-http-paused',['mission','show',work])['paused'] is True
   paused_work=shown('diagnostic-http-work-before')
   read_diagnostics_over_http(binary,root,out,environment,work,producer,diagnostic_attempt,candidates)
   assert shown('diagnostic-http-work-after')==paused_work and finance(root,work)==rows
   if not was_paused:
    call('diagnostic-http-unpause',['mission','unpause',work],dict(schema_version=1,
         event_id='review-diag-http-unpause-'+uuid.uuid4().hex,expected_revision=paused_work['revision'],
         reason='Restore fixture mission control after closing the read-only server'))
   assert call('diagnostic-http-mission-after',['mission','show',work])['paused'] is was_paused
   assert shown('diagnostic-http-restored')['tasks']==after['tasks'] and finance(root,work)==rows
   checks.append('review-diagnostics-replay-filter-and-protected-http')
  fixture.publish(out/'result.json',dict(status='PASS',case=case,checks=checks,root=str(root),work=work,review_id=review['id'],paid_provider=False,accepted=False,model_authenticated=False,os_sandbox=False,global_watchdog=None))
  print('MANAGED_NATIVE_REVIEWER_PASS '+case+' '+str(len(checks))+' assertions',flush=True)
 finally:
  if obstruction is not None and obstruction.is_dir():obstruction.rmdir()
  if source.read_bytes()!=source_before:fixture.publish(source,source_before)



def recover_original(binary,profile,out,previous):
 """Resume the actual retained successful call after generic publication fix.

 Requires owned original setup, the request retained by the real invoke
 (`native-review.input.json`, written before the call) and a current running
 review; the marker is read through the claim-based I0 leaf of THAT request.
 Public reconcile checks actual owner departure, wait, ledger, inputs and
 reservation. No SQL/receipt edits, new provider execution or consumption
 reset occurs.
 """
 out.mkdir(mode=0o700,parents=True,exist_ok=False);fixture=inspection.native.fixture
 setup=json.loads((previous/'inspection/setup.json').read_bytes());root=Path(setup['root']);work=setup['work']
 request=json.loads((previous/'native-review.input.json').read_bytes());protocol=json.loads((previous/'valid-inputs.stdout').read_bytes())['managed_protocol']
 environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'))
 def call(label,args,value=None):
  code,reply=invoke(binary,root,out,label,args,value,environment=environment);assert code==0,(label,reply);return reply
 before=call('before',['work','show',work])['work'];old=next(t for t in before['tasks'] if t['id']=='task')['independent_review'];assert old['state']=='running'
 marker=read_reviewer_marker(root,request['event_id']);rows=finance(root,work);calls=before['planning']['reviewer']['calls']
 restored=call('recover-actual-original',['task','review-reconcile',old['id']]);assert restored['review_recorded'] and restored['verdict_applicable'] and not restored['task_accepted']
 after=call('after',['work','show',work])['work'];review=next(t for t in after['tasks'] if t['id']=='task')['independent_review']
 assert review['state']=='passed' and len(review['managed_tasks'])==len(protocol['context']['tasks'])
 assert review['context_sha256']==protocol['context_sha256'] and fixture.digest((root/review['context']).read_bytes())==review['context_sha256']
 for label,args,value in [('reconcile-replay',['task','review-reconcile',old['id']],None),('exact-request-replay',['task','review',work],request)]:
  result=call(label,args,value);assert result['replayed'] and result['verdict_applicable'] and not result['task_accepted']
 assert call('final',['work','show',work])['work']==after and after['planning']['reviewer']['calls']==calls and finance(root,work)==rows and read_reviewer_marker(root,request['event_id'])==marker
 fixture.publish(out/'result.json',dict(status='PASS',root=str(root),work=work,review_id=old['id'],original_from=str(previous),recovered_without_provider_or_debit=True,accepted=False,global_watchdog=None))
 print('MANAGED_NATIVE_ORIGINAL_RECOVERY_PASS',flush=True)


def inspect_protocol_recovery(binary,profile,out,previous,before_binary):
 """Read the same owned candidate after its recorded protocol retry decision.

 The inputs are a qualified binary and the retained dispatch fixture. Verify
 provenance before reading, then compare the public inputs and original frame.
 No worker, planner, reviewer, fixture edit or new control execution is needed.
 """
 out.mkdir(mode=0o700,parents=True,exist_ok=False)
 fixture=inspection.native.fixture
 qualification=json.loads(profile.read_bytes())
 assert qualification['no_fixture_feature'] and qualification['sha256']==fixture.digest(binary.read_bytes())
 proof=json.loads((previous/'result.json').read_bytes())
 assert 'managed-planner-applies-review-retry-without-review-debit' in proof['checks']
 setup=json.loads((previous/'inspection/setup.json').read_bytes())
 root,work=Path(setup['root']),setup['work']
 environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'))
 def call(label,args,request=None,exe=binary):
  return invoke(exe,root,out,label,args,request,environment)
 code,wire=call('before',['work','show',work]);assert code==0,wire
 before=wire['work']
 assert before==json.loads((previous/'after-protocol-dispatch.stdout').read_bytes())['work']
 task=next(task for task in before['tasks'] if task['id']=='task')
 review=task['independent_review'];assert review['state']=='error' and task['status']=='submitted'
 frame=root/'.swarm'/('native-review-'+fixture.digest(review['id'].encode())+'.receipt')
 original=(previous/'retained-original.frame').read_bytes();assert frame.read_bytes()==original
 rows=finance(root,work)
 request=dict(schema_version=1,event_id='managed-review-read-'+uuid.uuid4().hex,expected_revision=before['revision'],task_id=task['id'])
 if before_binary:
  code,wire=call('old-input-refusal',['task','review-inputs',work],request,before_binary)
  assert code!=0 and 'task-validation-review-recovery-unported' in json.dumps(wire),wire
 code,wire=call('stale-input-refusal',['task','review-inputs',work],dict(request,expected_revision=before['revision']-1))
 assert code!=0 and 'review-revision-conflict' in json.dumps(wire),wire
 code,inputs=call('current-inputs',['task','review-inputs',work],request);assert code==0,inputs
 body=inspection.managed_prompt_document(inputs['prompt'])
 old=json.loads((previous/'valid-inputs.stdout').read_bytes())
 assert inputs['materials']==old['materials'] and inputs['managed_protocol']==old['managed_protocol']
 assert body['inspection_only'] and not body['native_invocation_supported'] and not body['native_verdict_supported']
 assert body['review_recovery']['review']==review['id'] and body['review_recovery']['instruction']==task['next']
 assert body['review_recovery']['original_body_sha256']==original.split(b'\n',3)[2].decode()
 code,wire=call('after',['work','show',work]);assert code==0 and wire['work']==before,wire
 assert finance(root,work)==rows and frame.read_bytes()==original
 fixture.publish(out/'result.json',dict(status='PASS',case='managed-protocol-retry-inspection',original_from=str(previous),review_id=review['id'],work_revision=before['revision'],original_frame_sha256=fixture.digest(original),prompt_sha256=inputs['prompt_sha256'],paid_provider=False,accepted=False))
 print('MANAGED_PROTOCOL_RETRY_INSPECTION_PASS',flush=True)


def bind_protocol_supplement(binary,profile,out,previous,source_file):
 """Attach one owned bundle and verify its effective read-only reviewer inputs.

 Reuse the same failed managed fixture and retain its originals. The explicit
 source file is operator-owned test input. Incorrect hashes and a second binding
 must refuse. The only successful mutation adds the evidence revision.
 """
 out.mkdir(mode=0o700,parents=True,exist_ok=False)
 fixture=inspection.native.fixture
 qualification=json.loads(profile.read_bytes())
 assert qualification['no_fixture_feature'] and qualification['sha256']==fixture.digest(binary.read_bytes())
 previous_result=json.loads((previous/'result.json').read_bytes())
 assert previous_result['status']=='PASS' and previous_result['case']=='managed-protocol-retry-inspection'
 dispatch=Path(previous_result['original_from'])
 setup=json.loads((dispatch/'inspection/setup.json').read_bytes())
 root,work=Path(setup['root']),setup['work']
 environment=dict(os.environ,CODEX_HOME=str(root/'codex-home'))
 sources=json.loads(source_file.read_bytes())
 def call(label,verb,request=None):
  return invoke(binary,root,out,label,verb,request,environment)
 code,wire=call('before',['work','show',work]);assert code==0,wire
 before=wire['work'];assert before==json.loads((previous/'after.stdout').read_bytes())['work']
 task=next(task for task in before['tasks'] if task['id']=='task');review=task['independent_review']
 frame=root/'.swarm'/('native-review-'+fixture.digest(review['id'].encode())+'.receipt')
 exact_frame=frame.read_bytes();assert fixture.digest(exact_frame)==previous_result['original_frame_sha256']
 rows=finance(root,work)
 request=dict(schema_version=1,expected_revision=before['revision'],event_id='bind-review-evidence-'+uuid.uuid4().hex,task_id=task['id'])
 broken=json.loads(json.dumps(sources))
 projection=next(source for source in broken if source.get('original'))
 projection['original']['sha256']='0'*64
 verb=['task','review-supplement',work]
 code,error=call('wrong-original',verb,dict(request=request,sources=broken));assert code!=0 and 'review-supplement-original' in json.dumps(error),error
 code,wire=call('after-refusal',['work','show',work]);assert code==0 and wire['work']==before
 code,bound=call('bind',verb,dict(request=request,sources=sources));assert code==0,bound
 current=bound['work'];assert current==dict(before,revision=before['revision']+1,updated=current['updated'])
 code,error=call('duplicate',verb,dict(request=dict(request,expected_revision=current['revision']),sources=sources));assert code!=0 and 'review-supplement-already-bound' in json.dumps(error),error
 live=dict(request,expected_revision=current['revision'],event_id='inspect-review-evidence-'+uuid.uuid4().hex)
 code,inputs=call('effective-inputs',['task','review-inputs',work],live);assert code==0,inputs
 prior=json.loads((previous/'current-inputs.stdout').read_bytes())
 complete={source['name']:source for source in inputs['materials']}
 assert all(complete[source['name']]==source for source in prior['materials'])
 assert len(complete)==len(prior['materials'])+len(sources)
 body=inspection.managed_prompt_document(inputs['prompt'])
 context=inputs['managed_protocol']['context']
 assert context['candidate_commit']==prior['managed_protocol']['context']['candidate_commit']
 assert body['inspection_only'] and not body['native_invocation_supported']
 for entry in sources:
  name='supplement/'+entry['name']
  assert complete[name]['sha256']==entry['sha256'] and complete[name]['content']==entry['content']
  assert any(s['path']==name and s['sha256']==entry['sha256'] for s in context['sources'])
  if entry.get('original'):
   original=entry['original']
   assert original['base64'] not in inputs['prompt']
   assert dict(projection=name,projection_sha256=entry['sha256'],original=original['name'],original_sha256=original['sha256'],comparison_sha256=original['comparison_sha256']) in body['supplement_originals']
 code,wire=call('after',['work','show',work]);assert code==0 and wire['work']==current
 assert finance(root,work)==rows and frame.read_bytes()==exact_frame
 fixture.publish(out/'result.json',dict(status='PASS',case='managed-protocol-review-supplement',old_revision=before['revision'],new_revision=current['revision'],candidate=context['candidate_commit'],sources={a['name']:a['sha256'] for a in sources},attached_body_sha256=bound['body_sha256'],original_frame_sha256=fixture.digest(exact_frame),paid_provider=False,accepted=False))
 print('MANAGED_PROTOCOL_REVIEW_SUPPLEMENT_PASS',flush=True)


def main():
 """Freeze actual normal-profile binary and the maintained helper import closure."""
 parser=argparse.ArgumentParser(description=__doc__)
 for name in ['binary','profile','output']:parser.add_argument('--'+name,type=Path,required=True)
 parser.add_argument('--extra-tracked',type=int,default=0)
 parser.add_argument('--case',choices=['pass','partial','protocol','protocol-dispatch','publish-refusal','source','startup'],default='pass');parser.add_argument('--reuse-from',type=Path);parser.add_argument('--before-binary',type=Path);parser.add_argument('--recover-from',type=Path)
 parser.add_argument('--inspect-retry-from',type=Path)
 parser.add_argument('--bind-supplement-from',type=Path);parser.add_argument('--supplement-sources',type=Path)
 a=parser.parse_args();out=a.output.resolve();fixture=inspection.native.fixture
 inputs=dict(binary=str(a.binary.resolve()),binary_sha256=fixture.digest(a.binary.read_bytes()),profile_sha256=fixture.digest(a.profile.read_bytes()),helpers=inspection.native.helper_inputs(Path(__file__)),global_watchdog=None)
 try:
  if a.bind_supplement_from:
   if a.supplement_sources is None:parser.error('--bind-supplement-from requires --supplement-sources')
   bind_protocol_supplement(a.binary.resolve(),a.profile.resolve(),out,a.bind_supplement_from.resolve(),a.supplement_sources.resolve())
  elif a.inspect_retry_from:inspect_protocol_recovery(a.binary.resolve(),a.profile.resolve(),out,a.inspect_retry_from.resolve(),a.before_binary.resolve() if a.before_binary else None)
  elif a.recover_from:recover_original(a.binary.resolve(),a.profile.resolve(),out,a.recover_from.resolve())
  else:run(a.binary.resolve(),a.profile.resolve(),out,a.case,reuse=a.reuse_from.resolve() if a.reuse_from else None,before_binary=a.before_binary.resolve() if a.before_binary else None,extra_tracked=a.extra_tracked)
  assert fixture.digest(a.binary.read_bytes())==inputs['binary_sha256'] and all(fixture.digest(Path(f).read_bytes())==h for f,h in inputs['helpers'].items())
  fixture.publish(out/'inputs.json',inputs)
 except BaseException:
  if out.exists():fixture.publish(out/'inputs.json',inputs);fixture.publish(out/'failure.json',dict(status='FAIL',cause=traceback.format_exc()))
  raise
if __name__=='__main__':main()
