#!/usr/bin/env python3
"""Baseline for S01-A: a non-terminal review of lot A masks lot B in mission watch.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls``: two
managed lots really controlled, no review yet. Steps, all through public
operations of the unchanged normal image:

1. Drain pending planner events with public planning steps whose inert
   program acknowledges exactly the events delivered on its stdin, without
   any operation, so that the following watch cycle has only the review role
   to serve.
2. Make lot A's review non-terminal with the T0.3 technique: an owned empty
   directory at the future public context path makes the real controller keep
   its complete original while the review stays ``running``.
3. Valid witness: lot B's review inputs are readable and bind only lot B.
4. Run the real ``mission watch`` and observe the automatic review selector.
   Expected from the archived selector: refusal
   ``review-running-state-requires-reconciliation`` and no review of lot B.
5. Ask lot B's review directly by task ID and record whether the engine admits
   it while lot A is still non-terminal. The outcome is recorded either way.

No SQL write, SDK, engine edit, paid model, acceptance or global watchdog. The
watch is stopped only by its own exit or by this helper's SIGINT after an
observed review record. This is the baseline to compare a future selector
against; it changes nothing in the engine and proves no quiescence.
"""
import argparse
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import traceback

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / 'tests'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_agent_model_route as fixture
import rust_mission_watch_worker as worker
from rust_planning_worker_public_flow import pending
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import read_reviewer_marker
from rust_native_reviewer import finance
import runtime510_managed_nominal as nominal

REFUSAL = 'review-running-state-requires-reconciliation'


def planner_prefixes(sources, source_inventory, call):
    """Return the exact planner and subplanner prompt prefixes of this version.

    Combines each public role workflow with the instructions constant of the
    archived planning material, whose hash must match the source inventory.
    A changed source, missing constant or workflow hash mismatch raises.
    """
    material = 'rust/crates/swarm-engine/src/planning_run_material.rs'
    raw = (sources / material).read_bytes()
    assert fixture.digest(raw) == json.loads(source_inventory.read_bytes())[material]
    source = raw.decode(); start = 'const INSTRUCTIONS: &str = r#"'
    assert source.count(start) == 1 and 'INSTRUCTIONS.as_bytes()' in source
    instructions = source.split(start, 1)[1].split('"#;', 1)[0]
    prefixes = {}
    for role in ['planner', 'subplanner']:
        frame = call(role + '-workflow', ['agent-workflow', role])
        assert fixture.digest(frame['prompt'].encode()) == frame['prompt_sha256']
        prefixes[role] = frame['prompt'] + '\n\n' + instructions + '\n\n'
    return prefixes


def ack_program(prefixes, reviewer_prompt):
    """Build the inert program that acknowledges delivered planner events only.

    A planner or subplanner frame must match its exact prefix; the whole JSON
    suffix is decoded strictly and the reply lists exactly the delivered event
    IDs with no operation. A reviewer frame writes one create-only witness and
    exits nonzero: in this baseline no review may be started by the selector.
    Any other input, duplicate key or nonfinite constant raises. No Root file
    or network is read.
    """
    text = '''#!/usr/bin/python3
import hashlib,json,os,sys
PREFIXES=json.loads(%r)
REVIEWER=json.loads(%r)
def unique(pairs):
 result={}
 for key,value in pairs:
  if key in result:raise ValueError('duplicate-json-key')
  result[key]=value
 return result
def nonfinite(value):raise ValueError('nonfinite-json')
raw=sys.stdin.buffer.read()
if raw.startswith(REVIEWER.encode()):
 fd=os.open('baseline-unexpected-provider.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
 with os.fdopen(fd,'w') as stream:
  json.dump(dict(pid=os.getpid(),stdin_bytes=len(raw)),stream);stream.flush();os.fsync(stream.fileno())
 sys.exit(1)
matches=[p.encode() for p in PREFIXES.values() if raw.startswith(p.encode())]
if len(matches)!=1:raise ValueError('exact-planner-frame-required')
body=json.loads(raw[len(matches[0]):].decode('utf-8'),object_pairs_hook=unique,parse_constant=nonfinite)
if not isinstance(body,dict) or not isinstance(body.get('events'),list) or not isinstance(body.get('scope'),dict):raise ValueError('context-shape')
events=[e['id'] for e in body['events']]
if any(not isinstance(e,str) for e in events) or len(set(events))!=len(events):raise ValueError('event-shape')
fd=os.open('baseline-planner-ack.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'w') as stream:
 json.dump(dict(pid=os.getpid(),scope=body['scope']['id'],stdin_sha256=hashlib.sha256(raw).hexdigest(),input_events=events),stream);stream.flush();os.fsync(stream.fileno())
print(json.dumps(dict(type='result',structured_output=dict(input_events=events,reason='Owned inert baseline fixture: acknowledge delivered events only',operations=[]),usage=dict(input_tokens=7,output_tokens=8))),flush=True)
''' % (json.dumps(prefixes), json.dumps(reviewer_prompt))
    compile(text, '<owned-ack-planner>', 'exec')
    return text.encode()


def watch_once(binary, root, work, environment, out):
    """Run one real ``mission watch`` until it exits or records a review event.

    Returns ``(exit_code, records, stopped_by_helper)``. Output is spooled to
    ``out``; inotify and a held pidfd observe progress without a wall timeout.
    SIGINT is sent to the owned watch only after a stdout record whose event
    name mentions a review; otherwise the helper waits for the watch's own exit.
    Field names such as ``automatic_reviewer`` are not a stop condition (the
    2026-12-09 first run stopped early on exactly that; see the report). Stream and
    descriptor cleanup errors are raised together with any primary error.
    """
    out.mkdir(mode=0o700)
    notifications = worker.watch_directory(out, modifications=True)
    streams = [worker.spool(out / name) for name in ['watch.stdout', 'watch.stderr']]
    argv = [str(binary), 'mission', 'watch', work, '--root', str(root), '--json']
    fixture.publish(out / 'command.json', dict(argv=argv, global_watchdog=None))
    process = subprocess.Popen(argv, env=environment, stdin=subprocess.DEVNULL, stdout=streams[0], stderr=streams[1])
    descriptor = os.pidfd_open(process.pid)
    stopped = False; errors = []; records = []
    try:
        while True:
            raw = (out / 'watch.stdout').read_bytes()
            records = [json.loads(line) for line in raw.splitlines(keepends=True) if line.endswith(b'\n')]
            if any('review' in str(r.get('event', '')) for r in records):
                signal.pidfd_send_signal(descriptor, signal.SIGINT); stopped = True
                break
            ready, _, _ = select.select([notifications, descriptor], [], [])
            if descriptor in ready:
                break
            os.read(notifications, 65536)
    except BaseException as error:
        errors.append(error)
        if process.poll() is None:
            signal.pidfd_send_signal(descriptor, signal.SIGINT); stopped = True
    code = process.wait()
    for stream in streams:
        for operation in (stream.flush, lambda stream=stream: os.fsync(stream.fileno()), stream.close):
            try: operation()
            except BaseException as error: errors.append(error)
    for fd in (notifications, descriptor):
        try: os.close(fd)
        except BaseException as error: errors.append(error)
    if errors:
        raise BaseExceptionGroup('baseline watch and cleanup', errors)
    raw = (out / 'watch.stdout').read_bytes()
    records = [json.loads(line) for line in raw.splitlines(keepends=True) if line.endswith(b'\n')]
    fixture.publish(out / 'exit.json', dict(exit=code, stopped_by_helper=stopped))
    return code, records, stopped


def main():
    """Run the baseline on the prepared Work and retain every observation.

    Inputs: qualified image, restored 510 sources and inventory (exact reviewer
    framing), the evidence directory of the prepared two-lot run and a fresh
    output directory. A required success that refuses, or the absence of the
    expected selector refusal, stops with ``failure.json``. The owned obstacle
    directory is removed in a ``finally`` block, by inode identity only; lot A's
    review is left non-terminal and is not reconciled here.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    obstruction = None; identity = None
    try:
        def call(label, args, value=None, success=True):
            """Retain one public call and require the announced success or refusal."""
            code, reply = invoke(binary, root, out, label, args, value, environment=environment)
            assert (code == 0) == success, (label, code, reply)
            return reply

        def show(label):
            """Read the real Work through its normal CLI."""
            return call(label, ['work', 'show', work])['work']

        def task(state, name):
            """Select one task of a public Work reply by its exact ID."""
            return next(t for t in state['tasks'] if t['id'] == name)

        def intent(event, name):
            """Bind a new intent for one task to the current public revision."""
            return dict(schema_version=1, event_id=event, expected_revision=show(event + '-work')['revision'], task_id=name)

        def install(program):
            """Publish the owned inert provider program used by the next role call."""
            fixture.publish(root / 'codex', program if isinstance(program, bytes) else program.encode()); (root / 'codex').chmod(0o700)

        start = show('start')
        assert all(task(start, n)['status'] == 'submitted' and not task(start, n).get('independent_review') for n in lots.values())
        assert not start['planning'].get('paused') and start['planning']['reviewer'].get('calls', 0) == 0
        journal = (root / '.swarm/trust-actions.json').read_bytes()
        workflow = call('reviewer-workflow', ['agent-workflow', 'reviewer'])

        # 1. Drain pending planner events: each public step serves the scope the
        # engine chooses, and the inert program acknowledges exactly the events
        # delivered on its stdin, with no operation.
        ack = ack_program(planner_prefixes(a.sources, a.source_inventory, call), workflow['prompt'])
        fixture.publish(out / 'ack-program.py', ack); install(ack)
        drained = []
        while True:
            current = show('drain-before-' + str(len(drained)))
            waiting = sum(len(pending(current, s['id'])) for s in current['planning']['scopes'])
            if not waiting:
                break
            step = call('drain-' + str(len(drained)), ['planning', 'step', work])['run']
            assert step['decision_applied'], step
            remaining = show('drain-after-' + str(len(drained)))
            left_now = sum(len(pending(remaining, s['id'])) for s in remaining['planning']['scopes'])
            assert left_now < waiting, ('planner drain made no progress', waiting, left_now)
            drained.append(dict(claim=step['claim_id'], pending_before=waiting, pending_after=left_now))
        after_drain = show('after-drain')
        left = {s['id']: pending(after_drain, s['id']) for s in after_drain['planning']['scopes']}
        fixture.publish(out / 'planner-drain.json', dict(drained=drained, pending_after=left, activations=after_drain['planning']['activations']))
        assert not after_drain['planning'].get('failure') and not after_drain['planning'].get('paused')
        assert all(task(after_drain, n)['status'] == 'submitted' for n in lots.values()) and len(after_drain['tasks']) == len(start['tasks'])

        # 2. Lot A: real controller, complete original, no terminal publication.
        a_intent = intent('baseline-review-a', lots['a'])
        a_protocol = call('a-inputs', ['task', 'review-inputs', work], a_intent)['managed_protocol']
        install(nominal.build_managed_reviewer_program(a.sources, a.source_inventory, workflow, a_protocol, a_intent['event_id']))
        obstruction = root / '.swarm' / ('native-review-context-v1-' + a_protocol['context_sha256'] + '.json')
        assert not obstruction.exists() and not obstruction.is_symlink()
        a_intent['expected_revision'] = show('a-pre-admission')['revision']
        obstruction.mkdir(mode=0o700); s = obstruction.stat(); identity = (s.st_dev, s.st_ino)
        fixture.publish(out / 'fixture-obstacle.json', dict(path=str(obstruction), device=s.st_dev, inode=s.st_ino,
            reason='Owned create-only publication fault after valid public inputs; not a security authority'))
        call('a-original-call', ['task', 'review', work], a_intent, success=False)
        masked = show('a-nonterminal'); a_review = task(masked, lots['a'])['independent_review']
        assert a_review['state'] == 'running' and task(masked, lots['a'])['status'] == 'submitted'
        assert masked['planning']['reviewer']['calls'] == 1
        private = root / '.swarm' / ('native-review-' + fixture.digest(a_review['id'].encode()) + '.receipt'); frame = private.read_bytes()
        magic, length, digest, body = frame.split(b'\n', 3); original = json.loads(body)
        assert magic == b'SR1' and int(length) == len(body) and fixture.digest(body).encode() == digest
        assert original['waited'] and original['output_complete'] and not original['failed'] and original['exit_code'] == 0
        fixture.publish(out / 'a-original-nonterminal.frame', frame)

        # 3. Valid witness for lot B before observing the selector.
        b_probe = call('b-inputs-witness', ['task', 'review-inputs', work], intent('baseline-b-witness', lots['b']))
        assert [t['task'] for t in b_probe['managed_protocol']['context']['tasks']] == [lots['b']]
        assert not task(show('b-witness-state'), lots['b']).get('independent_review')

        # 4. Real watch: the automatic selector meets lot A first.
        install(ack)
        before_watch = show('before-watch'); ledger = finance(root, work)
        pending_before_watch = {s['id']: pending(before_watch, s['id']) for s in before_watch['planning']['scopes']}
        code, records, stopped = watch_once(binary, root, work, environment, out / 'watch')
        stderr = (out / 'watch/watch.stderr').read_bytes().decode(errors='replace')
        after_watch = show('after-watch')
        observed = dict(exit=code, stopped_by_helper=stopped, events=[r.get('event') for r in records],
            refusal_in_stderr=REFUSAL in stderr, refusal_in_stdout=any(REFUSAL in json.dumps(r) for r in records),
            pending_planner_events_before=pending_before_watch,
            b_reviewed=bool(task(after_watch, lots['b']).get('independent_review')),
            a_state=task(after_watch, lots['a'])['independent_review']['state'],
            review_calls=after_watch['planning']['reviewer']['calls'],
            unexpected_provider=sorted(str(p) for p in root.rglob('baseline-unexpected-provider.json')),
            planning_failure=after_watch['planning'].get('failure') or '')
        fixture.publish(out / 'watch-observed.json', observed)
        assert observed['refusal_in_stderr'] or observed['refusal_in_stdout'], observed
        assert not observed['b_reviewed'] and observed['a_state'] == 'running' and observed['review_calls'] == 1, observed
        assert not observed['unexpected_provider'] and private.read_bytes() == frame and finance(root, work) == ledger

        # 5. Direct request for lot B while lot A stays non-terminal: recorded either way.
        b_intent = intent('baseline-review-b', lots['b'])
        b_protocol = call('b-inputs', ['task', 'review-inputs', work], b_intent)['managed_protocol']
        install(nominal.build_managed_reviewer_program(a.sources, a.source_inventory, workflow, b_protocol, b_intent['event_id']))
        b_intent['expected_revision'] = show('b-pre-admission')['revision']
        b_code, b_reply = invoke(binary, root, out, 'b-direct-review', ['task', 'review', work], b_intent, environment=environment)
        final = show('final'); b_review = task(final, lots['b']).get('independent_review') or {}
        direct = dict(exit=b_code, admitted=b_code == 0, state=b_review.get('state'),
            refusal=None if b_code == 0 else (b_reply.get('failure') or {}).get('code'),
            review_calls=final['planning']['reviewer']['calls'],
            a_state=task(final, lots['a'])['independent_review']['state'], a_original_unchanged=private.read_bytes() == frame)
        if b_code == 0:
            assert b_reply['review_recorded'] and not b_reply['task_accepted'] and b_review['state'] == 'passed'
            assert json.loads(read_reviewer_marker(root, b_intent['event_id']))['stdin_sha256']
        fixture.publish(out / 'b-direct.json', direct)
        assert direct['a_state'] == 'running' and direct['a_original_unchanged']
        assert all(task(final, n)['status'] == 'submitted' for n in lots.values())
        assert (root / '.swarm/trust-actions.json').read_bytes() == journal
        fixture.publish(out / 'result.json', dict(status='PASS_BASELINE_SELECTOR_MASKS_B', root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], planner_drain=drained, watch=observed, b_direct=direct,
            a_review_id=a_review['id'], a_left_nonterminal=True, a_reconciled=False, task_accepted=False,
            selector_changed=False, quiescence_proven=False, paid_provider=False, sdk_used=False, global_watchdog=None))
        print('PASS baseline: watch selector refuses on running lot A and does not review lot B; direct lot B outcome recorded')
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise
    finally:
        if obstruction is not None and identity is not None and obstruction.is_dir() and not obstruction.is_symlink():
            current = obstruction.lstat()
            if (current.st_dev, current.st_ino) == identity:
                obstruction.rmdir()


if __name__ == '__main__':
    main()
