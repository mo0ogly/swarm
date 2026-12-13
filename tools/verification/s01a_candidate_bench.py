#!/usr/bin/env python3
"""S01-A on a candidate binary: which running review the selector may pass over.

Continues a Work prepared by ``runtime510_two_lots --stop-after-controls`` with
the same candidate binary: two managed lots really controlled, no review yet.
Lot A's real review is started under ``gdb`` and stopped at one chosen point.
The binary is the unchanged qualified image; the debugger only chooses where
the owning process stops or dies. Then the real ``mission watch`` runs.

Cases (``--case``), each on its own prepared Work:

- ``withdraw-reader``: reclassify the reader before B, requiring empty refusals and operator recovery.
- ``ready-departed``: killed entering publication. Original complete, register
  ready, no intention, owner gone. Expected: lot B reviewed by the watch, lot A
  untouched, then lot A reconciled by the existing public operation.
- ``engaged``: killed right after the publication intention is committed.
  Expected: selector refusal, lot B not reviewed; after lot A is reconciled
  (same intention mode resumed) a second watch reviews lot B.
- ``live-owner``: held alive at the publication entry. Expected: selector
  refusal while the owner lives; after it is killed, lot B is reviewed.
- ``awaiting-original``: killed before the reviewer ran. Expected: selector
  refusal, lot B not reviewed; lot A is left for its own recovery path.
- ``claim-retired``: killed right after the claim, before any helper or
  permission. Expected: selector refusal; once the claim's own recorded
  preflight validity has passed, the existing public retirement ends it and
  its register row is final with the retirement event as intention; exact
  replay changes nothing; the next watch reviews lot A again and, staying in
  service, may start lot B before the helper's stop (then a recorded
  interrupted call).
- ``claim-recheck``: as ``ready-departed``, but the watch itself is stopped
  under ``gdb`` between its selector decision and lot B's claim, and lot A's
  publication is engaged meanwhile by a real reconciliation killed after its
  intention. Expected: lot B's claim refuses inside its own transaction, lot B
  not reviewed; after lot A is reconciled a second watch reviews lot B.

- ``controls-altered``: as ``awaiting-original``, then one retained input of
  lot B's own candidate copy is really altered on disk. Expected: before the
  alteration the watch's controls role accepts lot B's recorded controls;
  after it the same role refuses with the input cause, no control is rerun,
  lot B's public validation is unchanged and lot B is not reviewed.

Since the reviewer hold became a wait (2026-12-10), a watch whose selector
stops on lot A no longer exits: it emits one ``mission-review-waiting`` event
and stays in service. The helper stops it at that event; the refusal cases
require exactly one such event, a clean stop and exit 0.

- ``auto-ready`` / ``auto-engaged``: as ``ready-departed`` / ``engaged``, with
  the saved setting ``review_departed_owner_reconciliation`` switched to 1 by
  the public settings operations. Expected: the watch reconciles lot A itself
  (one recorded review, lot A's, no reviewer call, register final), records one
  ``selector-reconcile`` journal event, and does not review lot B while lot A
  awaits publication.
- ``auto-changed-settings``: as ``ready-departed``, but the setting is
  switched to 1 after lot A's review was claimed. Expected: no automatic
  reconciliation (the review is bound to the earlier settings revision), the
  manual behaviour applies: lot A passed over, lot B reviewed, lot A untouched.
- ``settings-changed-ready`` / ``settings-changed-engaged``: as
  ``ready-departed`` / ``engaged``, then a saved setting changes; no watch runs.
  Lot A's verdict can no longer be published (bound to its claim's settings
  revision). Expected: the public reconciliation refuses
  ``review-guard-generation-changed`` and leaves the register as found (a
  ``ready`` register is not engaged by a refusal known beforehand); the public
  stale retirement then succeeds and makes the register final. In the engaged
  variant the committed verdict intention is finalized by the retirement, its
  identifier and recorded mode unchanged. On images up to ``fe03a699bf`` the
  retirement refused ``review-progress-mode-changed`` and the review could not
  be left by any public operation (first observed on the retained root of
  ``s01-e1-bench-v8/auto-ready``). The engaged variant also requires the one
  ``intent-completed-stale`` journal event.
- ``guards-no-effect``: as ``ready-departed``; a public reconciliation of lot A
  is killed under gdb entering the register write of its intention, so every
  guard has passed and nothing is committed. Expected: register still
  ``ready``, job unchanged and no new file under ``.swarm/`` (SQLite side
  files aside); the difference over the whole root is retained as an
  observation. Witness: the complete reconciliation then does create files
  under ``.swarm/``. On image ``52c862a8`` the guards wrote the managed public
  context before the intention.

- ``retire-refused-ready``: as ``ready-departed``; the public stale retirement
  is tried while nothing changed. Expected: it refuses (in this managed Work
  with ``task-validation-managed-repository-unported``), the register stays
  ``ready``, and
  the public reconciliation then records the verdict. On images up to
  ``a308f5d9eb`` that refused retirement committed a stale intention and the
  verdict was then refused ``review-progress-mode-changed`` (finding C7).

In ``engaged`` the stale retirement is first tried while nothing changed: it
must refuse (same managed refusal) and leave the register
as found, and the verdict must still reconcile afterwards.

Since the wait-for-publication rule, once lot A is reconciled to a favourable
opinion the watch waits for its publication and does not review lot B
(``engaged``, ``claim-recheck``).

Every watch observation also records whether the controls role refused the
recorded controls of an unchanged candidate (``native-validation-source-changed``,
finding P-07): a control's own generated output in the candidate workspace is
not source, so this must never be seen while no input was altered.

Every watch observation also reads the selector's journal events for lot A:
one ``selector-pass`` (Info) when it was passed over, one ``selector-hold``
(Warn, with its recovery) when the selector stopped on it, never one per cycle.

No SQL write, SDK, engine test hook, paid model, acceptance or global watchdog.
One read-only register query per observation is evidence, never authority.
PASS covers these fixture journeys with an inert local reviewer; remote
providers, escaped descendants and parallel reviewers are not covered.
"""
import argparse
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import traceback
from types import SimpleNamespace

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / 'tests'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_agent_model_route as fixture
from rust_mission_report_relay import rows
from rust_planning_worker_public_flow import pending
from rust_native_task_validation import invoke
from runtime510_managed_nominal import view_environment
from rust_native_managed_reviewer import provider_program
from rust_native_reviewer import finance
import runtime510_masked_baseline as base

BREAKPOINT = 'swarm_engine::root_store::review_preview::reviewer_candidate::publication::record_mode'
# Candidate custody acquired by a verdict publication right after its intention
# is committed. The instantiation is named exactly: the same generic function
# is also called earlier, while observing the reviewer process.
# Inside the publication transaction, entering the certificate write: the
# intention is committed, nothing else is. (Before the verdict guards ran ahead
# of the intention, the stop was the candidate custody, ``sources::job``.)
ENGAGED = 'reviewer_candidate::publication::public_file$'
# Entering the register write of the intention: the verdict's guards have all
# passed and the intention is not committed yet.
COMMITTING = 'reviewer_candidate::progress::commit_publication$'
# Refusal of a stale retirement when no setting changed, in a managed Work:
# its check of the sources is not ported for a managed repository, so the
# engine refuses there instead of concluding "still applicable" (observed on
# image 52c862a8, s01-e1-bench-v10/red-retire-refused-ready).
STALE_UNPORTED = 'task-validation-managed-repository-unported'
# That earlier call: the job is claimed and the reviewer has not produced an original.
AWAITING = 'reviewer_candidate::sources::job::<core::option::Option<swarm_engine::root_store::review_preview::reviewer_candidate::material::Material>'
REFUSAL = 'review-running-state-requires-reconciliation'
# Entered with the committed claim, before any helper process or permission.
CLAIMED = 'swarm_engine::root_store::review_preview::reviewer_candidate::runtime::execute_using'
# Entered by a fresh review after the selector chose its task, before its
# candidate is acquired and before the claim transaction is opened: no SQL
# lock is held at this stop. The claim function itself is inlined in the
# qualified image, so this exact generic instantiation is named instead.
CLAIMING = 'reviewer_candidate::sources::request::<swarm_engine::root_store::review_preview::reviewer_candidate::runtime::TaskReviewOutcome'
# P-07: refusal of recorded controls by the watch's controls role. Seen in every
# watch of the 2026-12-10 six-case run (binary e4c9338d) although no input had
# changed; retained there as the failing baseline of this guard.
STALE_CONTROLS = 'native-validation-source-changed'
# Refusal observed once a retained input was really altered: the pinned
# candidate's own raw-source check fires before the input inventory is re-read
# (``managed-input-inventory-changed`` was first assumed here; that run is retained).
ALTERED_INPUT = 'managed-candidate-raw-source-changed'
# Emitted once by the watch when its reviewer role ends on the selector's normal
# refusal; the watch stays in service.
WAITING = 'mission-review-waiting'
HOLD_EVENT = ('review-warn', 'selector-hold', REFUSAL, 'warn', 'refused', 'reconcile-current-review')


def hold_event(recovery):
    """The selector's hold event with the recovery the engine computed for the
    held review (since S01-X the journal no longer carries a fixed recovery:
    observed on image 5bad5c7d, s01-e1-bench-v12/live-owner and three others)."""
    return HOLD_EVENT[:5] + (recovery,)
PASS_EVENT = ('review-info', 'selector-pass', None, 'info', 'observed', None)
AWAITED = 'review-awaits-managed-publication'
AWAIT_EVENT = ('review-warn', 'selector-await', AWAITED, 'warn', 'refused', 'publish-reviewed-task')
RECONCILE_EVENT = ('review-info', 'selector-reconcile', None, 'info', 'observed', None)
AUTOMATIC = 'review_departed_owner_reconciliation'


def watch_program(prefixes, reviewer_prompt, review_program):
    """Build the inert provider used during the watch cycle.

    Planner and subplanner frames are acknowledged exactly as in the baseline.
    A reviewer frame runs ``review_program`` (this revision's maintained inert
    managed reviewer, which decodes the real prompt document) on the same
    stdin bytes. The baseline's
    refuse-on-review branch is replaced, and the replacement is checked to have
    happened exactly once so a changed baseline program cannot pass silently.
    """
    text = base.ack_program(prefixes, reviewer_prompt).decode()
    head = "if raw.startswith(REVIEWER.encode()):\n"
    start = text.index(head); end = text.index("matches=[")
    read = b"raw=sys.stdin.buffer.read()"
    assert text.count(head) == 1 and review_program.count(read) == 1
    embedded = review_program.replace(read, b"raw=RAW")
    body = ("REVIEW_PROGRAM=" + repr(embedded) + "\n" + head +
            " exec(compile(REVIEW_PROGRAM,'<owned-reviewer>','exec'),{'__name__':'__main__','RAW':raw})\n"
            " sys.exit(0)\n")
    program = text[:start] + body + text[end:]
    compile(program, '<owned-watch-provider>', 'exec')
    return program.encode()


def stopped_under_debugger(binary, root, work, request, environment, out, location, hold=None):
    """Run one real ``task review`` under gdb and stop it at ``location``.

    ``location`` is ``('break', symbol)`` or ``('rbreak', regex)``. Without
    ``hold`` the process is killed at the stop and the retained gdb output is
    returned. With ``hold`` (a path), gdb touches ``<hold>.reached`` and keeps
    the stopped process alive until ``hold`` exists, then kills it; the running
    gdb process is returned once the stop is reached. The stop must be reported
    by gdb; a run that completes or dies elsewhere raises. gdb follows the
    parent only, so the reviewer child runs untraced. No timeout: the hold
    loop is a fixture rendezvous ended by this helper.
    """
    path = out / 'a-review.input.json'; fixture.publish(path, request)
    argv = ['gdb', '-q', '-batch', '-ex', 'set confirm off', '-ex', 'set pagination off',
            '-ex', 'set follow-fork-mode parent', '-ex', 'set detach-on-fork on',
            '-ex', location[0] + ' ' + location[1], '-ex', 'run']
    if hold is not None:
        argv += ['-ex', "shell touch '" + str(hold) + ".reached'; while [ ! -e '" + str(hold) + "' ]; do sleep 0.2; done"]
    argv += ['-ex', 'kill', '--args', str(binary), 'task', 'review', work, '--root', str(root), '--json', '--input', str(path)]
    fixture.publish(out / 'a-review.gdb-command.json', dict(argv=argv, global_watchdog=None))
    if hold is None:
        done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
        fixture.publish(out / 'a-review.gdb.stdout', done.stdout); fixture.publish(out / 'a-review.gdb.stderr', done.stderr)
        text = done.stdout.decode(errors='replace')
        assert re.search(r'Breakpoint \d+, ', text), 'debugger stop was not reached'
        assert 'exited normally' not in text and 'exited with code' not in text and 'killed' in text
        return text
    streams = [open(out / name, 'wb') for name in ('a-review.gdb.stdout', 'a-review.gdb.stderr')]
    process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=streams[0], stderr=streams[1], env=environment)
    for stream in streams:
        stream.close()
    while not Path(str(hold) + '.reached').exists():
        if process.poll() is not None:
            raise RuntimeError('debugger ended before the stop was reached')
        time.sleep(0.2)
    return process


def withdraw_reader(binary, root, work, out, environment, review, journal):
    """Test both representations before and after a real policy withdrawal.

    This inert Work stays classified secret/billing. Only the observer loses
    clearance. The operator retains read access. Fail on any leaked stdout,
    unexpected diagnostic, changed Work or unverified control before injection.
    Return the newly attributed journal for the subsequent watch drift check.
    """
    import runtime510_managed_nominal as nominal
    path = root / '.swarm/trust-actions.json'
    admin = nominal.ADMIN
    reader = nominal.READER
    def trust(name, op, body, token):
        """Keep both CLI channels and supply the synthetic credential only to Trust."""
        code, reply = invoke(binary, root, out, name, ['trust', op], body,
                             environment=dict(environment, SWARM_TRUST_TOKEN=token))
        return code, reply

    def read(prefix, token, error=None):
        """Read the exact output channel in text and JSON. A refusal must disclose nothing."""
        observed = {}
        for cmd in (['work', 'show'], ['task', 'review-status']):
            for mode in (['--json'], ['--lang', 'fr'], ['--lang', 'en']):
                name = prefix + '-' + cmd[1] + '-' + mode[-1].strip('-')
                argv = [str(binary), *cmd, work, '--root', str(root), *mode]
                r = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL,
                                   env=dict(environment, SWARM_TRUST_TOKEN=token))
                fixture.publish(out / (name + '.stdout'), r.stdout)
                fixture.publish(out / (name + '.stderr'), r.stderr)
                fixture.publish(out / (name + '.json'), dict(argv=argv, exit=r.returncode))
                if error:
                    assert r.returncode != 0 and not r.stdout and r.stderr, name
                    assert all(x.encode() not in r.stderr for x in (review, work, admin, reader)), name
                    if mode == ['--json']:
                        assert error in json.loads(r.stderr)['failure']['causes'], name
                else:
                    assert r.returncode == 0 and r.stdout and not r.stderr, name
                    if mode == ['--json'] or cmd[0] == 'task':
                        assert review.encode() in r.stdout, name
                    observed[(cmd[1], mode[-1])] = r.stdout
        return observed

    witness = read('granted', reader)
    read('anonymous', '', 'work-reader-authentication-required')
    read('unknown', 'synthetic-unknown-reader', 'authorization_required')
    read('low', nominal.LOW, 'work-reader-access-denied')
    assert path.read_bytes() == journal
    code, shown = trust('current-policy', 'blp-show', {}, admin)
    assert code == 0
    policy = shown['record']['history'][-1]['policy']
    assert policy['clearances']['fixture-reader'] == nominal.LABEL
    policy['clearances']['fixture-reader'] = dict(level='public', compartments=[])
    code, _ = trust('withdraw', 'blp-policy-apply', dict(schema_version=1,
        event_id='withdraw-reader', expected_revision=1, expected_trust_revision=1,
        reason='Withdraw the test observer before disclosure', policy=policy), admin)
    assert code == 0
    read('unattributed', admin, 'work-reader-attribution-required')
    attribute = nominal.work_attribute(root, work, 2)
    code, _ = trust('i1-denied', 'blp-object-attribute', attribute, reader)
    assert code != 0
    code, _ = trust('rebind', 'blp-object-attribute', attribute, admin)
    assert code == 0
    current = path.read_bytes()
    assert current != journal and read('control-after', admin) == witness
    read('revoked', reader, 'work-reader-access-denied')
    assert read('recovered', admin) == witness and current == path.read_bytes()
    fixture.publish(out / 'withdrawal.json', dict(work=work, review=review,
        before=fixture.digest(journal), after=fixture.digest(current), observer_refused=True,
        operator_unchanged=True, modes=['json', 'fr', 'en']))
    return current


def main():
    """Run the positive journey on the prepared Work and retain every observation.

    Inputs: the qualified candidate image, its restored effective sources and
    inventory (exact reviewer and planner framing), the evidence directory of
    the prepared two-lot run, and a fresh output directory. Any required
    success that refuses, or a state other than the announced one, stops with
    ``failure.json``. Lot A is reconciled at the end; no task is accepted.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'sources', 'source-inventory', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--case', choices=['withdraw-reader', 'ready-departed', 'engaged', 'live-owner', 'awaiting-original', 'claim-retired', 'claim-recheck', 'controls-altered', 'auto-ready', 'auto-engaged', 'auto-changed-settings', 'settings-changed-ready', 'settings-changed-engaged', 'guards-no-effect', 'retire-refused-ready'], default='ready-departed')
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); previous = a.previous.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((previous / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); work = saved['work']; lots = saved['lots']
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    owned = SimpleNamespace(root=root, work=work)
    # Pre-bound so the failure path can release an owner still held under gdb.
    hold = None; debugger = None
    try:
        def call(label, args, value=None, success=True):
            """Retain one public call and require the announced success or refusal."""
            code, reply = invoke(binary, root, out, label, args, value, environment=view_environment(args, environment))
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
            fixture.publish(root / 'codex', program); (root / 'codex').chmod(0o700)

        def register(job):
            """Read one register row read-only; evidence, never authority."""
            return rows(owned, 'SELECT state,sequence,receipt_sha256,intent_id,intent_mode FROM native_review_progress WHERE job_id=?', (job,))

        def selector_events(review_id):
            """Read the selector's journal events about one review, in order.

            Read-only evidence from the producer's mission journal. Each item is
            (kind, phase, cause, level, outcome, resume); facts are checked here.
            """
            found = []
            for kind, message in rows(owned, "SELECT kind,message FROM agent_logs WHERE kind LIKE 'review-%' ORDER BY seq", ()):
                event = json.loads(message)
                if not str(event.get('phase', '')).startswith('selector-') or event['facts'].get('review_id') != review_id:
                    continue
                assert event['component'] == 'swarm-engine' and event['family'] == 'review' and event['operation'] == 'task-review', event
                if event['phase'] == 'selector-reconcile':
                    assert event['cause'] is None and event['facts']['passed_over'] is False and event['facts']['reconciliation_started'] is True, event
                elif event['phase'] == 'selector-await':
                    assert event['cause'] == AWAITED and event['facts']['publication_awaited'] is True and event['facts']['passed_over'] is False, event
                else:
                    assert event['facts']['reconciliation_required'] is True and event['facts']['passed_over'] == (event['cause'] is None), event
                found.append((kind, event['phase'], event['cause'], event['level'], event['outcome'], event.get('resume')))
            return found

        start = show('start')
        assert all(task(start, n)['status'] == 'submitted' and not task(start, n).get('independent_review') for n in lots.values())
        assert not start['planning'].get('paused') and start['planning']['reviewer'].get('calls', 0) == 0
        journal = (root / '.swarm/trust-actions.json').read_bytes()
        workflow = call('reviewer-workflow', ['agent-workflow', 'reviewer'])
        prefixes = base.planner_prefixes(a.sources, a.source_inventory, call)
        ack = base.ack_program(prefixes, workflow['prompt']); install(ack)
        drained = []
        while True:
            current = show('drain-before-' + str(len(drained)))
            waiting = sum(len(pending(current, s['id'])) for s in current['planning']['scopes'])
            if not waiting:
                break
            step = call('drain-' + str(len(drained)), ['planning', 'step', work])['run']
            assert step['decision_applied'], step
            left = sum(len(pending(x, s['id'])) for x in [show('drain-after-' + str(len(drained)))] for s in x['planning']['scopes'])
            assert left < waiting, ('planner drain made no progress', waiting, left)
            drained.append(dict(claim=step['claim_id'], pending_before=waiting, pending_after=left))

        def select_automatic(event):
            """Switch the saved reconciliation mode to automatic through the public
            settings operations (preview, then apply with its token)."""
            saved_settings = call(event + '-before', ['engine-settings', 'show'])
            assert saved_settings['values'][AUTOMATIC] == '0', saved_settings['values'].get(AUTOMATIC)
            change = dict(schema_version=saved_settings['schema_version'], event_id=event,
                expected_revision=saved_settings['revision'], reason='Let the conductor reconcile a departed owner review',
                values={**saved_settings['values'], AUTOMATIC: '1'}, preview_token='')
            change['preview_token'] = call(event + '-preview', ['engine-settings', 'preview'], change)['preview_token']
            call(event + '-apply', ['engine-settings', 'apply'], change)
            assert call(event + '-after', ['engine-settings', 'show'])['values'][AUTOMATIC] == '1'

        if a.case in ('auto-ready', 'auto-engaged'):
            # Before lot A's review starts: a review is bound to the settings
            # revision of its claim and cannot be published under another one.
            select_automatic('candidate-automatic-reconciliation')
        a_intent = intent('candidate-review-a', lots['a'])
        call('a-inputs', ['task', 'review-inputs', work], a_intent)
        install(provider_program(dict(case='pass', source='', marker_event=a_intent['event_id'])))
        a_intent['expected_revision'] = show('a-pre-admission')['revision']
        hold = out / 'release-owner' if a.case == 'live-owner' else None
        location = {'engaged': ('rbreak', ENGAGED), 'auto-engaged': ('rbreak', ENGAGED), 'settings-changed-engaged': ('rbreak', ENGAGED), 'awaiting-original': ('rbreak', AWAITING), 'controls-altered': ('rbreak', AWAITING),
                    'claim-retired': ('break', CLAIMED)}.get(a.case, ('break', BREAKPOINT))
        debugger = stopped_under_debugger(binary, root, work, a_intent, environment, out, location, hold)
        stopped_state = show('a-stopped'); a_review = task(stopped_state, lots['a'])['independent_review']
        assert a_review['state'] == 'running' and stopped_state['planning']['reviewer']['calls'] == 1
        private = root / '.swarm' / ('native-review-' + fixture.digest(a_review['id'].encode()) + '.receipt')
        job_sql = 'SELECT phase,permission,receipt_sha256,published_revision FROM native_review_jobs WHERE id=?'
        a_register = register(a_review['id']); job_before = rows(owned, job_sql, (a_review['id'],))
        assert len(a_register) == 1 and len(job_before) == 1, (a_register, job_before)
        assert selector_events(a_review['id']) == []
        if a.case == 'claim-retired':
            # Killed with the claim committed and nothing else: no helper, no permission.
            assert not private.exists() and a_register == [('awaiting_original', 1, None, None, None)], a_register
            assert job_before == [('claimed', 0, None, None)], job_before
            frame = None
        elif a.case in ('awaiting-original', 'controls-altered'):
            # Killed before the reviewer ran: no original, nothing to compare later.
            assert not private.exists() and a_register == [('awaiting_original', 1, None, None, None)], a_register
            # Observed on the first run: the permission is already committed at this
            # stop (phase permitted); what matters is that no original or result exists.
            assert job_before[0][0] in ('claimed', 'registered', 'permitted') and job_before[0][2:] == (None, None), job_before
            frame = None
        else:
            frame = private.read_bytes()
            magic, length, digest, body = frame.split(b'\n', 3); original = json.loads(body)
            assert magic == b'SR1' and int(length) == len(body) and fixture.digest(body).encode() == digest
            assert original['waited'] and original['output_complete'] and not original['failed'] and original['exit_code'] == 0
            assert job_before == [('permitted', 1, None, None)], job_before
            assert a_register[0][2] == fixture.digest(body), a_register
        if a.case in ('awaiting-original', 'claim-retired', 'controls-altered'):
            pass
        elif a.case in ('engaged', 'auto-engaged', 'settings-changed-engaged'):
            assert a_register[0][0] == 'publication_committed' and a_register[0][1] == 3 and a_register[0][3] and a_register[0][4] == 'verdict', a_register
        else:
            assert a_register[0][0] == 'ready' and a_register[0][1] == 2 and a_register[0][3] is None, a_register
        fixture.publish(out / 'a-stopped.json', dict(case=a.case, review_id=a_review['id'], register=a_register, job=job_before))

        if a.case == 'withdraw-reader':
            journal = withdraw_reader(binary, root, work, out, environment, a_review['id'], journal)
        b_probe = intent('candidate-b-witness', lots['b'])
        b_protocol = call('b-inputs-witness', ['task', 'review-inputs', work], b_probe)['managed_protocol']
        assert [t['task'] for t in b_protocol['context']['tasks']] == [lots['b']]
        program = watch_program(prefixes, workflow['prompt'], provider_program(dict(case='pass', source='', marker_event='candidate-watch-review-b')))
        fixture.publish(out / 'watch-program.py', program)
        watches = []

        def watch(label, until_exit=False):
            """Run one real watch and return what it left, without judging it.

            By default the helper stops the watch at its first review event:
            a recorded review, or ``mission-review-waiting`` when the reviewer
            role ended on the selector's normal refusal (the watch then stays
            in service; until 2026-12-10 it exited by itself on that refusal).
            With ``until_exit`` nothing is signalled and the watch's own exit is
            awaited: for a pass that must fail on another role. No timeout.
            """
            install(program)
            if until_exit:
                target = out / label; target.mkdir(mode=0o700)
                argv = [str(binary), 'mission', 'watch', work, '--root', str(root), '--json']
                fixture.publish(target / 'command.json', dict(argv=argv, global_watchdog=None))
                with open(target / 'watch.stdout', 'xb') as stdout, open(target / 'watch.stderr', 'xb') as errors:
                    code = subprocess.run(argv, env=environment, stdin=subprocess.DEVNULL, stdout=stdout, stderr=errors).returncode
                records = [json.loads(line) for line in (target / 'watch.stdout').read_bytes().splitlines() if line.startswith(b'{')]
                stopped = False
            else:
                code, records, stopped = base.watch_once(binary, root, work, environment, out / label)
            stderr = (out / label / 'watch.stderr').read_bytes().decode(errors='replace')
            after = show('after-' + label); b_review = task(after, lots['b']).get('independent_review') or {}
            observed = dict(label=label, exit=code, stopped_by_helper=stopped, events=[r.get('event') for r in records],
                selector_refusal_seen=REFUSAL in stderr or any(REFUSAL in json.dumps(r) for r in records),
                waiting=[r for r in records if r.get('event') == WAITING],
                b_state=b_review.get('state'), b_review_id=b_review.get('id'),
                a_state=task(after, lots['a'])['independent_review']['state'],
                review_calls=after['planning']['reviewer']['calls'], a_register=register(a_review['id']),
                a_job=rows(owned, job_sql, (a_review['id'],)), a_original_unchanged=(private.read_bytes() if private.exists() else None) == frame,
                a_review_record_unchanged=task(after, lots['a'])['independent_review'] == a_review,
                a_selector_events=selector_events(a_review['id']),
                controls_refused_unchanged_source=STALE_CONTROLS in stderr, altered_input_refused=ALTERED_INPUT in stderr,
                planning_failure=after['planning'].get('failure') or '', stderr_tail=stderr[-500:])
            watches.append(observed); fixture.publish(out / 'watches-observed.json', watches)
            return observed

        def watch_stopped_before_claim(label, script):
            """Run one real watch under gdb, stop it entering lot B's claim, run ``script``, resume.

            The stop is after the selector's decision and before the claim opens
            its transaction. gdb runs in non-stop mode: only the reviewer thread
            is held, so the watch's other threads (lease heartbeat, controls,
            planner) keep running and release their SQL locks. An all-stop run
            on 2026-12-10 froze a thread inside a transaction and lot A's
            engagement was refused with SQLITE_BUSY; that attempt is retained.
            The observation records what the watch then did, without judging it. gdb chatter shares the retained streams;
            only complete JSON lines are read as watch records.
            """
            install(program); target = out / label; target.mkdir(mode=0o700)
            # Lot B's claim refusal is now a wait and the watch stays in service:
            # its own JSONL goes to a file, and a detached helper sends it SIGINT
            # once the waiting event is there (a rendezvous on an observed event,
            # not a timeout). gdb passes that signal through without stopping.
            produced = target / 'watch.jsonl'; stopper = target / 'stop-at-waiting.sh'
            fixture.publish(stopper, ("pid=$(cat '" + str(target / 'watch.pid') + "')\n"
                "while ! grep -q '" + WAITING + "' '" + str(produced) + "' 2>/dev/null; do kill -0 \"$pid\" 2>/dev/null || exit 0; sleep 0.2; done\n"
                "kill -INT \"$pid\"\n").encode())
            argv = ['gdb', '-q', '-batch', '-ex', 'set confirm off', '-ex', 'set pagination off', '-ex', 'set non-stop on',
                    '-ex', 'set follow-fork-mode parent', '-ex', 'set detach-on-fork on', '-ex', 'handle SIGINT nostop noprint pass',
                    '-ex', 'rbreak ' + CLAIMING,
                    # The arguments are repeated on ``run``: a bare ``run > file`` replaces
                    # them and the watch only printed its usage (first candidate run, retained).
                    '-ex', "run 'mission' 'watch' '" + work + "' '--root' '" + str(root) + "' '--json' > '" + str(produced) + "'",
                    '-ex', "python open(" + repr(str(target / 'watch.pid')) + ", 'w').write(str(gdb.selected_inferior().pid))",
                    '-ex', "shell sh '" + str(script) + "'", '-ex', "shell sh '" + str(stopper) + "' >/dev/null 2>&1 </dev/null &",
                    '-ex', 'continue -a', str(binary)]
            fixture.publish(target / 'command.json', dict(argv=argv, global_watchdog=None))
            done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
            fixture.publish(target / 'watch.stdout', done.stdout); fixture.publish(target / 'watch.stderr', done.stderr)
            text = done.stdout.decode(errors='replace'); stderr = done.stderr.decode(errors='replace')
            assert len(re.findall(r'Breakpoint \d+, ', text)) == 1, 'the watch must stop exactly once entering the claim'
            records = [json.loads(line) for line in produced.read_bytes().splitlines() if line.startswith(b'{')]
            assert any(r.get('event') == 'mission-watch-started' for r in records), 'the watch did not start under gdb'
            after = show('after-' + label); b_review = task(after, lots['b']).get('independent_review') or {}
            observed = dict(label=label, exit=re.findall(r'exited with code (\d+)', text) or re.findall(r'exited normally', text),
                stopped_by_helper=False, events=[r.get('event') for r in records],
                selector_refusal_seen=REFUSAL in stderr or REFUSAL in text or any(REFUSAL in json.dumps(r) for r in records),
                waiting=[r for r in records if r.get('event') == WAITING],
                b_state=b_review.get('state'), b_review_id=b_review.get('id'),
                a_state=task(after, lots['a'])['independent_review']['state'],
                review_calls=after['planning']['reviewer']['calls'], a_register=register(a_review['id']),
                a_job=rows(owned, job_sql, (a_review['id'],)), a_original_unchanged=(private.read_bytes() if private.exists() else None) == frame,
                a_review_record_unchanged=task(after, lots['a'])['independent_review'] == a_review,
                a_selector_events=selector_events(a_review['id']),
                controls_refused_unchanged_source=STALE_CONTROLS in stderr or STALE_CONTROLS in text,
                altered_input_refused=ALTERED_INPUT in stderr or ALTERED_INPUT in text,
                planning_failure=after['planning'].get('failure') or '', stderr_tail=stderr[-500:])
            watches.append(observed); fixture.publish(out / 'watches-observed.json', watches)
            return observed

        def unstarted_recovery():
            """Recovery the engine computes for lot A stopped before any original:
            the unstarted retirement only while no grant exists (claimed or
            registered without permission), otherwise none is public."""
            phase, permission = job_before[0][0], job_before[0][1]
            return 'retire-unstarted-review' if phase in ('claimed', 'registered') and permission == 0 else 'no-public-recovery'

        def refused(observed, recovery):
            """Require the selector refusal with lot B unreviewed and lot A untouched."""
            assert observed['selector_refusal_seen'] and observed['b_state'] is None and observed['review_calls'] == 1, observed
            assert observed['a_state'] == 'running' and observed['a_register'] == a_register and observed['a_job'] == job_before, observed
            assert observed['a_original_unchanged'] and observed['a_review_record_unchanged'], observed
            held = hold_event(recovery)
            assert observed['a_selector_events'][-1] == held and observed['a_selector_events'].count(held) == 1, observed
            assert not observed['controls_refused_unchanged_source'], observed
            # The refusal is a wait, announced once; the watch did not end on it.
            assert len(observed['waiting']) == 1 and observed['stopped_by_helper'] and observed['exit'] == 0, observed
            wait = observed['waiting'][0]
            # The recovery is computed by the engine for lot A (review_waits); the
            # announcement names lot A's review and that same recovery.
            assert wait['reviews'] == [dict(task_id=lots['a'], review_id=a_review['id'], recovery=recovery)], wait
            assert 'wait_read_error' not in wait, wait
            assert wait['reason'] == REFUSAL and wait['phase'] == 'reviewer' and wait['recovery'] == recovery \
                and wait['review_started'] is False and wait['provider_attempted'] is False and wait['watch_continues'] is True, observed

        def reviewed(observed, expected_register):
            """Require lot B really reviewed by the watch and lot A's register as given."""
            assert observed['b_state'] == 'passed' and observed['review_calls'] == 2, observed
            assert observed['a_register'] == expected_register and observed['a_original_unchanged'], observed
            assert not observed['controls_refused_unchanged_source'], observed

        def awaited(observed, expected_register, expected_events):
            """Require the watch to wait for lot A's publication: lot B not reviewed."""
            assert observed['b_state'] is None and observed['review_calls'] == 1 and observed['a_state'] == 'passed', observed
            assert observed['a_register'] == expected_register and observed['a_original_unchanged'], observed
            assert len(observed['waiting']) == 1 and observed['waiting'][0]['reason'] == AWAITED \
                and observed['waiting'][0]['recovery'] == 'publish-reviewed-task' and observed['exit'] == 0, observed
            assert observed['waiting'][0]['reviews'] == [dict(task_id=lots['a'], review_id=a_review['id'], recovery='publish-reviewed-task')], observed
            assert observed['a_selector_events'] == expected_events and not observed['controls_refused_unchanged_source'], observed

        def reconcile():
            """Recover lot A through the existing public operation; return its final register."""
            install(ack)
            recovered = call('a-reconcile', ['task', 'review-reconcile', a_review['id']])
            assert recovered['review_recorded'] and not recovered['replayed'] and not recovered['task_accepted'], recovered
            state = show('after-reconcile'); final_register = register(a_review['id'])
            assert task(state, lots['a'])['independent_review']['state'] == 'passed'
            assert final_register[0][0] == 'final' and final_register[0][1] == 4 and final_register[0][4] == 'verdict', final_register
            return final_register

        if a.case in ('auto-ready', 'auto-engaged'):
            # Automatic mode was selected before lot A's review; nothing else
            # differs from ``ready-departed`` / ``engaged`` until the watch runs.
            observed = watch('watch-automatic')
            # The watch reconciled lot A itself: one recorded review, lot A's own,
            # without a reviewer call; lot B is not reviewed while lot A awaits publication.
            produced = (out / 'watch-automatic' / 'watch.stdout').read_bytes().splitlines()
            recorded = [r for r in map(json.loads, (line for line in produced if line.startswith(b'{'))) if r.get('event') == 'mission-review-recorded']
            assert len(recorded) == 1 and recorded[0]['review_id'] == a_review['id'] and recorded[0]['review_recorded'] \
                and not recorded[0]['replayed'] and not recorded[0]['task_accepted'], recorded
            assert observed['a_state'] == 'passed' and observed['b_state'] is None and observed['review_calls'] == 1, observed
            # The next pass may already have recorded its wait for lot A's publication
            # (observed on image 95450007: journal event written, watch stopped before
            # announcing it).
            assert observed['a_original_unchanged'] and observed['a_selector_events'] in ([RECONCILE_EVENT], [RECONCILE_EVENT, AWAIT_EVENT]), observed
            assert not observed['controls_refused_unchanged_source'] and observed['exit'] == 0, observed
            # The helper's stop may land after the next pass, which then waits for lot A's publication.
            assert all(w['reason'] == 'review-awaits-managed-publication' for w in observed['waiting']) and len(observed['waiting']) <= 1, observed
            final_register = observed['a_register']
            assert final_register[0][0] == 'final' and final_register[0][1] == 4 and final_register[0][4] == 'verdict', final_register
        elif a.case == 'auto-changed-settings':
            # The mode is switched after lot A's review was claimed: that review is
            # bound to the earlier settings revision, so the selector must not try
            # to reconcile it (on image 74b1f5bf it did, engaged the publication and
            # was refused review-guard-generation-changed). Manual behaviour applies.
            select_automatic('candidate-automatic-after-claim')
            reviewed(watch('watch'), a_register)
            assert watches[-1]['a_state'] == 'running' and watches[-1]['a_job'] == job_before and watches[-1]['a_review_record_unchanged']
            assert watches[-1]['a_selector_events'] == [PASS_EVENT], watches[-1]
            final_register = a_register
        elif a.case in ('settings-changed-ready', 'settings-changed-engaged'):
            # Any saved settings change moves the revision lot A's review is bound to.
            select_automatic('candidate-settings-after-claim')
            install(ack)
            refusal = call('a-reconcile-refused', ['task', 'review-reconcile', a_review['id']], success=False)
            assert refusal['error'] == 'review-guard-generation-changed', refusal
            after_refusal = register(a_review['id'])
            fixture.publish(out / 'a-after-refusal.json', dict(register=after_refusal, job=rows(owned, job_sql, (a_review['id'],))))
            # The refusal is known before any intention: a ready register stays ready.
            assert after_refusal == a_register and rows(owned, job_sql, (a_review['id'],)) == job_before, after_refusal
            assert task(show('after-refusal'), lots['a'])['independent_review'] == a_review
            retired = call('a-retire-stale', ['task', 'review-retire-stale', a_review['id']])
            assert retired['review_recorded'] and not retired['verdict_applicable'] and not retired['replayed'] and not retired['task_accepted'], retired
            final_register = register(a_review['id'])
            # The intention finalized is the one that was committed: an engaged
            # verdict keeps its identifier and recorded mode, nothing is rewritten.
            expected_mode = 'verdict' if a.case == 'settings-changed-engaged' else 'stale-original'
            assert final_register[0][0] == 'final' and final_register[0][1] == 4 and final_register[0][4] == expected_mode, final_register
            completed = [json.loads(m) for (m,) in rows(owned, "SELECT message FROM agent_logs WHERE kind LIKE 'review-%' ORDER BY seq", ())]
            completed = [e for e in completed if e.get('phase') == 'intent-completed-stale' and e['facts'].get('review_id') == a_review['id']]
            fixture.publish(out / 'a-intent-completed.json', completed)
            if a.case == 'settings-changed-engaged':
                assert final_register[0][3] == a_register[0][3], (final_register, a_register)
                assert len(completed) == 1 and completed[0]['level'] == 'warn' and completed[0]['cause'] == 'review-verdict-intention-retired-stale' \
                    and completed[0]['facts']['intent_id'] == a_register[0][3] and completed[0]['facts']['verdict_published'] is False, completed
                assert not retired.get('review_diagnostic_failures'), retired
            else:
                assert completed == [], completed
            retired_job = rows(owned, job_sql, (a_review['id'],))
            assert retired_job[0][0] == 'refused' and retired_job[0][2] and retired_job[0][3], retired_job
            assert task(show('after-retire'), lots['a'])['independent_review']['state'] not in ('running', 'passed')
            assert private.read_bytes() == frame, 'the retirement must keep the original'
            # The retirement replays without a second effect.
            replay = call('a-retire-replay', ['task', 'review-retire-stale', a_review['id']])
            assert replay['replayed'] and not replay['verdict_applicable'] and register(a_review['id']) == final_register, replay
        elif a.case == 'retire-refused-ready':
            install(ack)
            still = call('a-retire-still-applicable', ['task', 'review-retire-stale', a_review['id']], success=False)
            assert still['error'] == STALE_UNPORTED, still
            after_refusal = register(a_review['id'])
            fixture.publish(out / 'a-after-refusal.json', dict(register=after_refusal, job=rows(owned, job_sql, (a_review['id'],))))
            # A refused retirement commits no intention: the verdict stays possible.
            assert after_refusal == a_register and rows(owned, job_sql, (a_review['id'],)) == job_before, after_refusal
            assert task(show('after-refusal'), lots['a'])['independent_review'] == a_review
            final_register = reconcile()
        elif a.case == 'guards-no-effect':
            def tree():
                """Digest every file of the fixture root; evidence only."""
                return {str(p.relative_to(root)): fixture.digest(p.read_bytes()) for p in sorted(root.rglob('*')) if p.is_file() and not p.is_symlink()}
            sidecar = lambda name: name.endswith(('-wal', '-shm', '-journal'))
            before_tree = tree(); install(ack)
            argv = ['gdb', '-q', '-batch', '-ex', 'set confirm off', '-ex', 'set pagination off',
                    '-ex', 'set follow-fork-mode parent', '-ex', 'set detach-on-fork on', '-ex', 'rbreak ' + COMMITTING,
                    '-ex', 'run', '-ex', 'kill', '--args', str(binary), 'task', 'review-reconcile', a_review['id'], '--root', str(root), '--json']
            fixture.publish(out / 'guards-only.command.json', dict(argv=argv, global_watchdog=None))
            done = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, env=environment)
            fixture.publish(out / 'guards-only.gdb.stdout', done.stdout); fixture.publish(out / 'guards-only.gdb.stderr', done.stderr)
            text = done.stdout.decode(errors='replace')
            assert len(re.findall(r'Breakpoint \d+, ', text)) == 1 and 'killed' in text, 'the reconciliation must stop once entering its intention'
            guarded_tree = tree()
            difference = dict(added=sorted(set(guarded_tree) - set(before_tree)), removed=sorted(set(before_tree) - set(guarded_tree)),
                changed=sorted(n for n in set(before_tree) & set(guarded_tree) if before_tree[n] != guarded_tree[n]))
            fixture.publish(out / 'guards-only-difference.json', difference)
            assert register(a_review['id']) == a_register and rows(owned, job_sql, (a_review['id'],)) == job_before
            written = [n for n in difference['added'] + difference['changed'] if n.startswith('.swarm/') and not sidecar(n) and not n.endswith(('.db', '.sqlite', '.sqlite3'))]
            assert written == [], written
            # Witness: the complete publication does write under .swarm/.
            final_register = reconcile(); published_tree = tree()
            published = sorted(n for n in set(published_tree) - set(guarded_tree) if n.startswith('.swarm/') and not sidecar(n))
            fixture.publish(out / 'published-files.json', published)
            assert published, 'the complete reconciliation must create its public files'
        elif a.case in ('ready-departed', 'withdraw-reader'):
            reviewed(watch('watch'), a_register)
            assert watches[-1]['a_state'] == 'running' and watches[-1]['a_job'] == job_before and watches[-1]['a_review_record_unchanged']
            assert watches[-1]['a_selector_events'] == [PASS_EVENT], watches[-1]
            final_register = reconcile()
        elif a.case == 'engaged':
            # Publication intention committed, owner gone: never passed over.
            refused(watch('watch-engaged'), 'reconcile-current-review')
            # Nothing changed: the stale retirement may not take this verdict.
            still = call('a-retire-still-applicable', ['task', 'review-retire-stale', a_review['id']], success=False)
            assert still['error'] == STALE_UNPORTED, still
            assert register(a_review['id']) == a_register and rows(owned, job_sql, (a_review['id'],)) == job_before
            final_register = reconcile()
            # Lot A now holds a favourable opinion awaiting publication: the watch
            # waits for it and opens no review of lot B (cumulative candidates).
            awaited(watch('watch-after-reconcile'), final_register, [HOLD_EVENT, AWAIT_EVENT])
        elif a.case == 'claim-recheck':
            # Lot A becomes engaged after the selector passed it over and before
            # lot B's claim: a real reconciliation killed right after its intention.
            inner = ['gdb', '-q', '-batch', '-ex', 'set confirm off', '-ex', 'set pagination off',
                     '-ex', 'set follow-fork-mode parent', '-ex', 'set detach-on-fork on', '-ex', 'rbreak ' + ENGAGED,
                     '-ex', 'run', '-ex', 'kill', '--args', str(binary), 'task', 'review-reconcile', a_review['id'], '--root', str(root), '--json']
            script = out / 'engage-a.sh'
            fixture.publish(script, ("exec " + " ".join("'" + part + "'" for part in inner)
                + " >'" + str(out / 'engage-a.gdb.stdout') + "' 2>'" + str(out / 'engage-a.gdb.stderr') + "' </dev/null\n").encode())
            observed = watch_stopped_before_claim('watch-recheck', script)
            engaged_text = (out / 'engage-a.gdb.stdout').read_bytes().decode(errors='replace')
            assert re.search(r'Breakpoint \d+, ', engaged_text) and 'killed' in engaged_text, 'lot A was not engaged at the stop'
            engaged_register = observed['a_register']
            assert engaged_register[0][0] == 'publication_committed' and engaged_register[0][1] == 3 and engaged_register[0][4] == 'verdict', observed
            assert observed['selector_refusal_seen'] and observed['b_state'] is None and observed['review_calls'] == 1, observed
            assert len(observed['waiting']) == 1 and observed['waiting'][0]['reason'] == REFUSAL, observed
            assert observed['a_state'] == 'running' and observed['a_job'] == job_before and observed['a_original_unchanged'], observed
            # The selector passed lot A over; the refusal came from lot B's claim.
            # A next pass may already have held on the now engaged lot A before the
            # stop (observed on image 8b955bbe, s01-e1-bench-v11/claim-recheck).
            assert observed['a_selector_events'] in ([PASS_EVENT], [PASS_EVENT, HOLD_EVENT]), observed
            prior = observed['a_selector_events']
            assert not observed['controls_refused_unchanged_source'], observed
            final_register = reconcile()
            awaited(watch('watch-after-reconcile'), final_register, prior + [AWAIT_EVENT])
        elif a.case == 'claim-retired':
            refused(watch('watch-claimed'), unstarted_recovery())
            # Contract wait: retirement requires the claim's own recorded preflight
            # validity to have passed. The instant is read from the job row; this
            # is not a watchdog and nothing is shortened or rewritten.
            until = rows(owned, 'SELECT preflight_until FROM native_review_jobs WHERE id=?', (a_review['id'],))[0][0]
            stamp = datetime.datetime.fromisoformat(until[:26].rstrip('Z') + '+00:00')
            waited = max(0.0, (stamp - datetime.datetime.now(datetime.timezone.utc)).total_seconds())
            time.sleep(waited + 1.0)
            retire = dict(schema_version=1, event_id='candidate-retire-a', expected_revision=show('retire-work')['revision'], task_id=lots['a'])
            retired = call('a-retire', ['task', 'review-retire-unstarted', a_review['id']], retire)
            assert not retired['review_recorded'] and not retired['verdict_applicable'] and not retired['task_accepted'] and not retired['replayed'], retired
            final_register = register(a_review['id'])
            assert final_register == [('final', 3, None, 'candidate-retire-a', 'claim-retired')], final_register
            assert rows(owned, job_sql, (a_review['id'],))[0][:2] == ('refused', 0)
            replayed = call('a-retire-replay', ['task', 'review-retire-unstarted', a_review['id']], retire)
            assert replayed['replayed'] and register(a_review['id']) == final_register, replayed
            retired_state = show('after-retire')
            assert not task(retired_state, lots['a']).get('independent_review') and retired_state['planning']['reviewer']['calls'] == 1
            fixture.publish(out / 'a-retired.json', dict(preflight_until=until, waited_seconds=waited, register=final_register, outcome=retired))
            # Lot A is free again: the watch reviews the first eligible task afresh.
            install(program)
            code, records, stopped = base.watch_once(binary, root, work, environment, out / 'watch-after-retire')
            after = show('after-watch-after-retire'); fresh = task(after, lots['a']).get('independent_review') or {}
            retire_stderr = (out / 'watch-after-retire' / 'watch.stderr').read_bytes().decode(errors='replace')
            assert STALE_CONTROLS not in retire_stderr, retire_stderr[-500:]
            # A watch that stays in service goes on to lot B after lot A. The helper's
            # SIGINT follows the first review event, so lot B's call may have started:
            # it then ends as a recorded interrupted call, never as a silent loss.
            # (Until the controls recheck fix the watch died after lot A and exactly
            # two calls were seen; that first v3 run is retained as a bench failure.)
            later = task(after, lots['b']).get('independent_review') or {}
            interrupted = [r for r in records if r.get('event') == 'mission-review-interrupted']
            watches.append(dict(label='watch-after-retire', exit=code, stopped_by_helper=stopped, events=[r.get('event') for r in records],
                controls_refused_unchanged_source=False,
                a_state=fresh.get('state'), a_review_id=fresh.get('id'), b_review_id=None, review_calls=after['planning']['reviewer']['calls'],
                b_started_state=later.get('state'), b_started_review_id=later.get('id'), interrupted=interrupted,
                a_register=register(a_review['id']), a_selector_events=selector_events(a_review['id'])))
            fixture.publish(out / 'watches-observed.json', watches)
            assert fresh.get('state') == 'passed' and fresh['id'] != a_review['id'], watches[-1]
            assert after['planning']['reviewer']['calls'] == (3 if later else 2), watches[-1]
            if later:
                assert later['state'] in ('passed', 'error'), watches[-1]
                if later['state'] == 'error':
                    assert len(interrupted) == 1 and interrupted[0]['reason'] == 'sigint' and interrupted[0]['failed_call_recorded'] is True \
                        and interrupted[0]['decision_applied'] is False and interrupted[0]['task_accepted'] is False, watches[-1]
            else:
                assert not interrupted, watches[-1]
            assert register(fresh['id'])[0][0] == 'final' and register(a_review['id']) == final_register
            assert watches[-1]['a_selector_events'] == [hold_event(unstarted_recovery())], watches[-1]
        elif a.case == 'awaiting-original':
            # Owner gone before any original: nothing proves lot A's call ended well.
            refused(watch('watch-awaiting-original'), unstarted_recovery())
            final_register = a_register
        elif a.case == 'controls-altered':
            validation_sql = 'SELECT id,phase,receipt_sha256,published_revision FROM native_validation_jobs ORDER BY id'
            jobs_before = rows(owned, validation_sql, ()); b_validation = task(show('b-validation-before'), lots['b'])['automatic_validation']
            # Witness with the same preconditions: nothing altered, recorded controls accepted.
            witness = watch('watch-unaltered'); refused(witness, unstarted_recovery())
            assert not witness['altered_input_refused'], witness
            # The public fresh preview names lot B's own candidate copy; one of its
            # retained inputs is then really altered on disk (same inode, one byte more).
            preview = call('b-validation-preview', ['task', 'validation-preview', work], intent('candidate-b-controls-preview', lots['b']))
            names = [n for n in preview['artifacts'] if n.endswith('/copy/docs/facturation/b/lot.json')]
            assert len(names) == 1, names
            target = root / names[0]; original_bytes = target.read_bytes()
            assert fixture.digest(original_bytes) == preview['artifacts'][names[0]]
            with open(target, 'ab') as stream:
                stream.write(b' '); stream.flush(); os.fsync(stream.fileno())
            # The reviewer role waits on lot A; the controls role must still fail the watch.
            altered = watch('watch-altered', until_exit=True)
            assert altered['exit'] == 2 and len(altered['waiting']) <= 1, altered
            assert altered['altered_input_refused'] and altered['b_state'] is None and altered['review_calls'] == 1, altered
            assert altered['a_state'] == 'running' and altered['a_register'] == a_register and altered['a_review_record_unchanged'], altered
            after_alteration = show('b-validation-after')
            assert task(after_alteration, lots['b'])['automatic_validation'] == b_validation and task(after_alteration, lots['b'])['status'] == 'submitted'
            assert rows(owned, validation_sql, ()) == jobs_before, 'no control may be rerun or rewritten by the recheck'
            fixture.publish(out / 'b-altered.json', dict(path=names[0], before_sha256=fixture.digest(original_bytes),
                after_sha256=fixture.digest(target.read_bytes()), validation_jobs=jobs_before))
            final_register = a_register
        else:
            # Ready and unengaged, but the owner is still alive at its stop.
            refused(watch('watch-live-owner'), 'wait-for-review-owner')
            fixture.publish(hold, b'release\n')
            assert debugger.wait() is not None
            assert 'killed' in (out / 'a-review.gdb.stdout').read_bytes().decode(errors='replace')
            reviewed(watch('watch-after-departure'), a_register)
            assert watches[-1]['a_selector_events'] == [hold_event('wait-for-review-owner'), PASS_EVENT], watches[-1]
            final_register = reconcile()
        final = show('final'); b_id = watches[-1]['b_review_id'] if watches else None
        if a.case in ('auto-ready', 'auto-engaged', 'engaged', 'claim-recheck'):
            # Lot A was reconciled; lot B waits for lot A's publication.
            b_register = None
            assert b_id is None and final['planning']['reviewer']['calls'] == 1
            assert task(final, lots['a'])['independent_review']['state'] == 'passed'
        elif a.case in ('guards-no-effect', 'retire-refused-ready'):
            b_register = None
            assert b_id is None and final['planning']['reviewer']['calls'] == 1
        elif a.case in ('settings-changed-ready', 'settings-changed-engaged'):
            # No watch ran: lot A retired as stale, lot B never reviewed.
            b_register = None
            assert b_id is None and final['planning']['reviewer']['calls'] == 1
        elif a.case in ('awaiting-original', 'controls-altered'):
            # Lot A is left as found for its owner's recovery path; lot B stays unreviewed.
            b_register = None
            assert b_id is None and final['planning']['reviewer']['calls'] == 1
        elif a.case == 'claim-retired':
            # The fresh review went to lot A; lot B's own call, if the watch reached
            # it before the stop, is recorded in the watch observation above.
            b_register = None
            assert b_id is None and final['planning']['reviewer']['calls'] == watches[-1]['review_calls']
        else:
            b_register = register(b_id)
            assert b_register and b_register[0][0] == 'final', b_register
            assert final['planning']['reviewer']['calls'] == 2
        assert all(task(final, n)['status'] == 'submitted' for n in lots.values())
        assert (root / '.swarm/trust-actions.json').read_bytes() == journal
        fixture.publish(out / 'result.json', dict(status='PASS_S01A_' + a.case.upper().replace('-', '_'), case=a.case, root=str(root), work=work,
            binary_sha256=saved['binary_sha256'], planner_drain=drained, a_review_id=a_review['id'], b_review_id=b_id,
            a_stopped_register=a_register, watches=watches, a_register_after_reconcile=final_register, b_register=b_register,
            task_accepted=False, debugger_location=list(location), paid_provider=False, sdk_used=False, global_watchdog=None))
        print('PASS candidate case ' + a.case + ': selector behaved as specified; lot A untouched until reconciled; no acceptance')
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        # A case that fails before releasing the owner held under gdb (live-owner)
        # must not leave gdb, the stopped owner and its wait loop alive: observed
        # on 11 December 2026 after the first profile 12 pass of live-owner.
        if hold is not None and not hold.exists():
            fixture.publish(hold, b'release\n')
        if isinstance(debugger, subprocess.Popen):
            debugger.wait()
        raise


if __name__ == '__main__':
    main()
