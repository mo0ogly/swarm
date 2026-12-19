#!/usr/bin/env python3
"""Qualify two managed lots with separate control inputs in one Work (T0.4).

Reuses the public managed fixture journey of ``runtime510_managed_nominal``.
The same Root/Work receives two requirements; task ``task`` carries lot A and
``task-2`` carries lot B. Each requirement has its own control, which reads
only its own committed lot and snapshot and applies the unchanged historical
rule ``check_lot.problems``. Lot and snapshot bytes are committed fixture data,
not worker output: this bench covers control inputs, candidates and review
sources, never worker-produced lots, parallel workers or payment.

After both real controls, lot A's review inputs are read, lot B is really
reviewed, lot A's inputs are read again and compared, then lot A is reviewed.
No SQL write, SDK, engine edit, paid model, acceptance or watchdog is used.
The review ceiling is an explicit fixture input fixed when planning is enabled.
PASS is limited to this sequential journey: it proves neither B despite a
non-terminal A (S01-A), nor quiescence, nor global identity/BLP enforcement.
"""
import argparse
import ast
import hashlib
import json
import os
from pathlib import Path
import sys
import traceback

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / 'tests'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_agent_model_route as fixture
import rust_managed_auto_worker as managed
import rust_managed_planning as planning
from rust_native_task_validation import invoke
from rust_native_managed_reviewer import read_reviewer_marker
from rust_native_reviewer import finance
import runtime510_managed_nominal as nominal


DATA = REPOSITORY / 'docs/recherche/s01-deux-lots-20261206'
RULE = REPOSITORY / 'benchmarks/billing/bench/check_lot.py'
# Lot letter -> fixture task. Task IDs are those of the reused public fixture.
LOTS = {'a': 'task', 'b': 'task-2'}
REQUIREMENTS = {'a': 'req-1', 'b': 'req-2'}
# Explicit fixture input, not product policy: one real review per lot in this
# journey, plus one per lot kept for the announced shared-input and
# neighbour-acceptance variants on this same Work. Never raised afterwards.
REVIEW_CALLS = 4


def rule_source():
    """Return the exact source text of ``check_lot.problems`` and its constants.

    The historical module imports a live API client; only the pure function and
    the constant it reads are extracted, byte for byte, by syntax tree position.
    A missing or duplicated definition raises instead of yielding an empty rule.
    """
    text = RULE.read_text()
    tree = ast.parse(text)
    wanted = [n for n in tree.body
              if (isinstance(n, ast.FunctionDef) and n.name == 'problems')
              or (isinstance(n, ast.Assign) and any(getattr(t, 'id', None) == 'TEXT_FIELDS' for t in n.targets))]
    assert sorted(type(n).__name__ for n in wanted) == ['Assign', 'FunctionDef'], 'historical rule not found exactly once'
    return '\n'.join(ast.get_source_segment(text, n) for n in wanted) + '\n'


def control_program(letter):
    """Build the inert control of one lot from the unchanged historical rule.

    It reads only ``docs/facturation/<letter>/lot.json`` and ``snapshot.json``
    in its working directory. Any reported problem, unreadable file or invalid
    JSON exits nonzero with the cause on stderr. Success writes one create-only
    witness with the input hashes and prints a lot-specific marker. It pays
    nothing and opens no network.
    """
    base = 'docs/facturation/' + letter + '/'
    return (rule_source() +
        "import hashlib,json,os,sys\n"
        "from pathlib import Path\n"
        "lot_raw=Path(" + repr(base + 'lot.json') + ").read_bytes();snap_raw=Path(" + repr(base + 'snapshot.json') + ").read_bytes()\n"
        "found=problems(json.loads(lot_raw),json.loads(snap_raw))\n"
        "for line in found:print(line,file=sys.stderr)\n"
        "if found:sys.exit(1)\n"
        "fd=os.open(" + repr('two-lots-control-' + letter + '.json') + ",os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)\n"
        "with os.fdopen(fd,'w') as stream:\n"
        " json.dump(dict(pid=os.getpid(),cwd=os.getcwd(),lot_sha256=hashlib.sha256(lot_raw).hexdigest(),snapshot_sha256=hashlib.sha256(snap_raw).hexdigest()),stream);stream.flush();os.fsync(stream.fileno())\n"
        "print(" + repr('LOT-' + letter.upper() + '-CONFORME') + ",flush=True)\n")


def rule_self_check(entries):
    """Check the extracted rule locally: valid witness first, then refusals.

    Runs the pure rule in this process, outside the engine: both prepared lots
    must conform to their own snapshot; a lot against the other snapshot and a
    truncated lot must report problems. This qualifies the adapter's rule only,
    not an engine control. Returns the retained observations.
    """
    scope = {}
    exec(compile(rule_source(), str(RULE), 'exec'), scope)
    problems = scope['problems']
    load = lambda letter, name: json.loads(entries['docs/facturation/' + letter + '/' + name])
    observed = {}
    for letter in LOTS:
        assert problems(load(letter, 'lot.json'), load(letter, 'snapshot.json')) == [], letter
    observed['own_snapshot_conforms'] = True
    crossed = problems(load('a', 'lot.json'), load('b', 'snapshot.json'))
    assert crossed, 'lot A must not conform to snapshot B'
    truncated = load('a', 'lot.json'); truncated['lines'] = truncated['lines'][:1]
    partial = problems(truncated, load('a', 'snapshot.json'))
    assert any('lot incomplet' in line for line in partial), partial
    observed.update(crossed_snapshot_refused=crossed, truncated_lot_refused=partial)
    return observed


def source_entries():
    """Return the four committed data files, read from the prepared pack."""
    entries = {}
    for letter in LOTS:
        for name in ('lot', 'snapshot'):
            raw = (DATA / (letter.upper() + '.' + name + '.json')).read_bytes()
            json.loads(raw)
            entries['docs/facturation/' + letter + '/' + name + '.json'] = raw
    return entries


def checks():
    """Return one control per requirement, each declaring only its own inputs."""
    return {REQUIREMENTS[letter]: [dict(
        id='lot-' + letter + '-complet', command=['python3', '-c', control_program(letter)], criteria=[1],
        inputs=['docs/facturation/' + letter + '/lot.json', 'docs/facturation/' + letter + '/snapshot.json'],
        review_output=True, justification='Lot ' + letter.upper() + ' complete against its own snapshot only')]
        for letter in LOTS}


def stable(value):
    """Canonical digest of one public JSON reply, for before/after comparison."""
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False).encode()).hexdigest()


def differing_keys(before, after):
    """List top-level keys whose values differ between two public replies."""
    return sorted(k for k in set(before) | set(after) if before.get(k) != after.get(k))


def main():
    """Run the two-lot managed journey on a fresh owned Root and retain evidence.

    Inputs: qualified normal image and profile, restored 510 sources and their
    inventory (for the exact reviewer framing), and a fresh output directory.
    Fixture orchestration is adapted by replacing four module-level helpers for
    the duration of the run and restoring them even on failure: the Work gets
    two criteria, planning is enabled with two requirement controls and the
    declared review ceiling, the planner proposal assigns ``task-2`` to the
    second requirement, and the source commit keeps the checkout's configured
    author. Every engine reply still comes from the real CLI. Any refusal stops
    dependent steps; the traceback is published in ``failure.json``.
    ``--stop-after-controls`` ends after both real controls with status
    ``PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED``, for a journey continued by another helper.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'profile', 'sources', 'source-inventory', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--stop-after-controls', action='store_true',
                   help='stop once both lots are really controlled, before any review call')
    a = p.parse_args()
    binary = a.binary.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    qualification = json.loads(a.profile.read_bytes()); sha = fixture.digest(binary.read_bytes())
    assert qualification['sha256'] == sha and qualification['no_fixture_feature'] and qualification['all_core_test_false'] and qualification['all_core_features_empty']
    entries = source_entries()
    saved = dict(factory=fixture.Fixture, fresh_work=planning.fresh_work, request=planning.request,
                 proposal=planning.proposal, git=planning.repository.git)
    security = {}
    try:
        fixture.publish(out / 'rule-self-check.json', rule_self_check(entries))
        fixture.publish(out / 'declared-inputs.json', dict(
            rule=str(RULE.relative_to(REPOSITORY)), rule_sha256=fixture.digest(RULE.read_bytes()),
            entries={k: fixture.digest(v) for k, v in entries.items()}, review_calls=REVIEW_CALLS,
            lots=LOTS, requirements=REQUIREMENTS))

        class SecuredFixture(nominal.WorkViews, saved['factory']):
            """Owned fixture construction followed by explicit public test enrollment."""
            def __init__(self, *args, **kwargs):
                """Preserve the normal constructor and configure no real user identity."""
                super().__init__(*args, **kwargs)
                self.environment.pop('SWARM_TRUST_TOKEN', None)
                security[str(self.root)] = nominal.configure_security(self)
                self.secure_views(security)

        def fresh_work(f, event):
            """Create the planned Work with one criterion per lot; other Works unchanged."""
            if event != 'managed-planning-create':
                return saved['fresh_work'](f, event)
            return f.ok(['work', 'create'], dict(schema_version=1, event_id=event, expected_revision=0,
                title='Two independent billing lots', objective='Prepare two complete fictitious lots without payment',
                scope='Owned local two-lot bench', criteria=['Lot A is complete against snapshot A', 'Lot B is complete against snapshot B']))['work']['id']

        def request(event='enable', **patch):
            """Enable planning with both requirement controls and the declared review ceiling."""
            if event == 'managed-planning-enable':
                patch = dict(patch, checks=checks(), max_review_calls=REVIEW_CALLS)
            return saved['request'](event, **patch)

        def proposal(owned, work, scope, operations):
            """Extend the inert planner proposal to the second requirement only."""
            adapted = []
            for operation in operations:
                operation = dict(operation)
                if operation['kind'] == 'delegate':
                    operation['requirements'] = sorted(REQUIREMENTS.values())
                elif operation['kind'] == 'task' and operation['id'] == LOTS['b']:
                    operation['requirements'] = [REQUIREMENTS['b']]
                adapted.append(operation)
            return saved['proposal'](owned, work, scope, adapted)

        author = saved['git'](REPOSITORY, 'config', 'user.name').decode().strip()
        assert author

        def git(directory, *arguments):
            """Keep the checkout's configured author on the fixture source commit.

            The reused planning helper reuses its author variable as the loop
            variable of committed entries; only that one ``user.name`` argument
            is restored here. Every other Git call passes through unchanged.
            """
            arguments = tuple('user.name=' + author if isinstance(x, str) and x.startswith('user.name=') else x for x in arguments)
            return saved['git'](directory, *arguments)

        fixture.Fixture = SecuredFixture; planning.fresh_work = fresh_work; planning.request = request
        planning.proposal = proposal; planning.repository.git = git
        managed.worker.subreaper_scope(lambda: managed.run(binary, a.profile.resolve(), out / 'workers',
            controls=None, source_entries=entries), lambda error: None, managed.parent_death.subreaper)
        birth = json.loads((out / 'workers/fixture.json').read_bytes()); root = Path(birth['root']); work = birth['work']
        environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)

        def call(label, args, value=None):
            """Require retained CLI success without continuing past a refusal."""
            code, reply = invoke(binary, root, out, label, args, value, environment=nominal.view_environment(args, environment))
            assert code == 0, (label, reply)
            return reply

        def show(label):
            """Read the real Work through its normal CLI, not a seeded snapshot."""
            return call(label, ['work', 'show', work])['work']

        def task(state, name):
            """Select one task of a public Work reply by its exact ID."""
            return next(t for t in state['tasks'] if t['id'] == name)

        def request_for(event, name):
            """Bind a new intent for one task to the current public revision."""
            return dict(schema_version=1, event_id=event, expected_revision=show(event + '-work')['revision'], task_id=name)

        current = show('before-controls'); mission = call('mission', ['mission', 'show', work])
        assert current['planning']['reviewer']['max_calls'] == REVIEW_CALLS, current['planning'].get('reviewer')
        if mission['paused']:
            call('resume-mission', ['mission', 'resume', work], dict(schema_version=1, event_id='two-lots-resume-mission', expected_revision=current['revision'], reason='Explicit isolated two-lot control/review qualification'))
        current = show('before-planning')
        if current['planning'].get('paused'):
            call('resume-planning', ['planning', 'resume', work], dict(schema_version=1, event_id='two-lots-resume-planning', expected_revision=current['revision'], reason='Keep planning active during isolated two-lot qualification'))
        assert {t['id']: t['requirements'] for t in show('requirements')['tasks']} == {LOTS[l]: [REQUIREMENTS[l]] for l in LOTS}

        candidates = {}
        for letter, name in LOTS.items():
            candidates[letter] = call('candidate-' + letter, ['task', 'validation-candidate', work], request_for('two-lots-candidate-' + letter, name))
            controls = call('controls-' + letter, ['task', 'validate', work], request_for('two-lots-controls-' + letter, name))
            assert controls['controls_passed'] and not controls['task_accepted'], controls

        # Retained candidate records: read-only observation of what each lot bound.
        storage = Path(show('storage')['planning']['repository']['storage'])
        records = {}
        for path in sorted((storage / 'candidates').glob('*/candidate.json')):
            record = json.loads(path.read_bytes()); records[record['task']] = record
        assert set(records) == set(LOTS.values()), sorted(records)
        observed = {}
        for letter, name in LOTS.items():
            record = records[name]; other = 'b' if letter == 'a' else 'a'
            slots = record['control_plan']['slots']
            assert len(record['control_plan']['policies']) == 1 and len(slots) == 1, record['control_plan']
            inputs = slots[0]['control']['inputs']
            assert inputs == ['docs/facturation/' + letter + '/lot.json', 'docs/facturation/' + letter + '/snapshot.json'], inputs
            assert not any(i.startswith('docs/facturation/' + other + '/') for i in inputs)
            witness = json.loads((Path(record['workspace']) / ('two-lots-control-' + letter + '.json')).read_bytes())
            assert witness['lot_sha256'] == fixture.digest(entries[inputs[0]]) and witness['snapshot_sha256'] == fixture.digest(entries[inputs[1]])
            assert not (Path(record['workspace']) / ('two-lots-control-' + other + '.json')).exists()
            observed[letter] = dict(task=name, previous=record['previous'], result=record['result'], commit=record['commit'],
                workspace=record['workspace'], control_id=slots[0]['control']['id'], inputs=inputs, witness=witness,
                tracked=sorted(record['tracked']))
        assert observed['a']['previous'] == observed['b']['previous'] and observed['a']['result'] != observed['b']['result']
        assert observed['a']['workspace'] != observed['b']['workspace'] and observed['a']['control_id'] != observed['b']['control_id']
        fixture.publish(out / 'candidates-observed.json', observed)

        if a.stop_after_controls:
            # Preparation for a later journey on this same Work: no review call
            # is consumed and the review ceiling stays as fixed at enablement.
            prepared = show('prepared')
            assert prepared['planning']['reviewer'].get('calls', 0) == 0
            assert (root / '.swarm/trust-actions.json').read_bytes() == security[str(root)]
            fixture.publish(out / 'result.json', dict(status='PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED', root=str(root), work=work,
                binary_sha256=sha, lots=LOTS, review_calls_limit=REVIEW_CALLS, review_calls_used=0,
                task_accepted=False, sdk_used=False, paid_provider=False, global_watchdog=None))
            print('PASS two managed lots prepared and controlled; no review call')
            return
        workflow = call('reviewer-workflow', ['agent-workflow', 'reviewer'])

        def review(letter):
            """Really review one lot with the fixed inert reviewer and check its original."""
            name = LOTS[letter]; intent = request_for('two-lots-review-' + letter, name)
            inputs = call('review-inputs-' + letter, ['task', 'review-inputs', work], intent)
            protocol = inputs['managed_protocol']
            assert [t['task'] for t in protocol['context']['tasks']] == [name], protocol['context']['tasks']
            program = nominal.build_managed_reviewer_program(a.sources, a.source_inventory, workflow, protocol, intent['event_id'])
            fixture.publish(out / ('reviewer-program-' + letter + '.py'), program); fixture.publish(root / 'codex', program); (root / 'codex').chmod(0o700)
            intent['expected_revision'] = show('before-review-' + letter)['revision']
            result = call('review-' + letter, ['task', 'review', work], intent)
            assert result['review_recorded'] and result['verdict_applicable'] and not result['task_accepted'], result
            state = show('after-review-' + letter); recorded = task(state, name)['independent_review']
            assert recorded['state'] == 'passed' and len(recorded['managed_tasks']) == 1
            marker = read_reviewer_marker(root, intent['event_id'])
            frame = (root / '.swarm' / ('native-review-' + fixture.digest(recorded['id'].encode()) + '.receipt')).read_bytes()
            magic, length, digest, body = frame.split(b'\n', 3); original = json.loads(body)
            assert magic == b'SR1' and int(length) == len(body) and fixture.digest(body).encode() == digest
            assert original['waited'] and original['grant_attempted'] and original['channel_closed'] and not original['failed']
            assert original['managed_review']['protocol'] == protocol
            assert original['managed_review']['prompt_sha256'] == json.loads(marker)['stdin_sha256']
            fixture.publish(out / ('original-' + letter + '.frame'), frame)
            return dict(review_id=recorded['id'], protocol_sha256=stable(protocol), prompt_sha256=original['managed_review']['prompt_sha256'], calls=state['planning']['reviewer'].get('calls'))

        # I-01: lot A's review inputs before and after lot B's real review.
        ledger_start = finance(root, work); fixture.publish(out / 'finance-before.json', ledger_start)
        before = call('a-inputs-before-b', ['task', 'review-inputs', work], request_for('two-lots-a-inputs-before', LOTS['a']))
        reviewed_b = review('b')
        after = call('a-inputs-after-b', ['task', 'review-inputs', work], request_for('two-lots-a-inputs-after', LOTS['a']))
        changed = differing_keys(before, after)
        comparison = dict(protocol_before=stable(before['managed_protocol']), protocol_after=stable(after['managed_protocol']),
            differing_top_level_keys=changed, reply_before=stable(before), reply_after=stable(after))
        fixture.publish(out / 'a-inputs-comparison.json', comparison)
        assert before['managed_protocol'] == after['managed_protocol'], comparison
        middle = show('between-reviews')
        assert task(middle, LOTS['a'])['status'] == 'submitted' and not task(middle, LOTS['a']).get('independent_review')
        reviewed_a = review('a')
        assert reviewed_a['protocol_sha256'] == comparison['protocol_before']

        final = show('final'); ledger_end = finance(root, work); fixture.publish(out / 'finance-after.json', ledger_end)
        assert all(task(final, name)['status'] == 'submitted' for name in LOTS.values())
        assert final['planning']['reviewer']['max_calls'] == REVIEW_CALLS
        assert (root / '.swarm/trust-actions.json').read_bytes() == security[str(root)]
        fixture.publish(out / 'result.json', dict(status='PASS_TWO_MANAGED_LOTS_SEQUENTIAL_ONLY', root=str(root), work=work,
            binary_sha256=sha, lots=LOTS, reviews=dict(a=reviewed_a, b=reviewed_b),
            a_protocol_unchanged_by_b_review=True, a_reply_differing_top_level_keys=changed,
            separate_candidates_same_base=True, each_control_reads_only_its_lot=True,
            review_calls_limit=REVIEW_CALLS, review_calls_used=final['planning']['reviewer'].get('calls'),
            lots_are_committed_fixture_data_not_worker_output=True, workers_parallel=False,
            B_despite_nonterminal_A_qualified=False, neighbour_acceptance_variant_run=False,
            identity_blp_journal_unchanged=True, global_identity_blp_enforcement_proven=False,
            task_accepted=False, sdk_used=False, paid_provider=False, global_watchdog=None))
        print('PASS two managed lots: separate candidates and control inputs; A review inputs unchanged by B review; no acceptance')
    except BaseException:
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
        raise
    finally:
        fixture.Fixture = saved['factory']; planning.fresh_work = saved['fresh_work']; planning.request = saved['request']
        planning.proposal = saved['proposal']; planning.repository.git = saved['git']


if __name__ == '__main__':
    main()
