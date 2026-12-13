#!/usr/bin/env python3
"""S01-B / G-M: what reading the recorded controls receipt costs, by phase.

Measures the existing engine instrument, without any engine change: the
protected route ``/api/v1/agent-logs/task-review-files`` with ``timing=1``
returns monotonic phase durations of one named file read. For a managed task
its ``receipt`` phase is ``published_managed_candidate``: the same
``recorded_receipt`` code that binds B-ORIG-01 (the private job receipt of
recorded controls) for the reviewer and the publication, split into

- ``receipt_decode``: framed read and decoding of the job receipt,
- ``receipt_originals``: SQL job row and every step receipt re-read,
- ``receipt_publication``: public control data compared to the task,
- ``receipt_recheck``: second framed read of the same job receipt.

Inputs: the qualified binary, the evidence directory of a Work prepared by
``runtime510_two_lots --stop-after-controls`` with that same binary (two
managed lots really controlled, no review), the lot to read (``a`` or ``b``)
and the number of samples (a test input chosen by the caller, not a policy). One owned local web server is
started on the Root and stopped at the end; reads only, no provider, no
watchdog. Output: every raw sample, the size of the receipts read and
min/median/max per phase.

Limits: this is the reader path, outside the writer transaction; it measures
the phase costs of the shared code, not the writer's hold time nor a
neighbour's wait. Planning is paused first by the public operation because
the owned server embeds a conductor that otherwise moves the Work; a read
that still collides with a moved revision is repeated and counted. One machine, one receipt size, warm page cache after the
first sample (the first sample is kept and reported separately). It proves
no gain and sets no threshold.
"""
import argparse
import json
import os
from pathlib import Path
import statistics
import sys
import traceback
from urllib.parse import urlencode

REPOSITORY = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPOSITORY / 'tests'))
import rust_agent_model_route as fixture
import rust_native_http_cli as native
from rust_native_task_validation import invoke
from runtime510_managed_nominal import view_environment


def main():
    """Sample the timed read and retain raw values and their summary.

    Any refusal of the route or a missing timing field stops with
    ``failure.json``; the owned server is always stopped and cleanup errors
    are raised with the primary error.
    """
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['binary', 'previous', 'output']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--lot', choices=['a', 'b'], required=True)
    p.add_argument('--samples', type=int, required=True)
    a = p.parse_args()
    assert a.samples > 1
    binary = a.binary.resolve(strict=True); out = a.output.resolve()
    out.mkdir(mode=0o700, exist_ok=False)
    saved = json.loads((a.previous.resolve(strict=True) / 'result.json').read_bytes())
    assert saved['status'] == 'PREPARED_TWO_LOTS_CONTROLLED_UNREVIEWED' and saved['binary_sha256'] == fixture.digest(binary.read_bytes())
    root = Path(saved['root']); a.work = saved['work']; a.task = saved['lots'][a.lot]
    environment = dict(os.environ, CODEX_HOME=str(root / 'codex-home')); environment.pop('SWARM_TRUST_TOKEN', None)
    # The web server embeds a conductor. On the prepared Work its planner and
    # controls roles ran concurrently, a controls recheck met the planner's new
    # revision (task-validation-revision-conflict) and the server stopped
    # (web-conductor-after-http; that run is retained). Planning is therefore
    # paused first through the normal public operation, so the Work is at rest.
    code, shown = invoke(binary, root, out, 'work-before-pause', ['work', 'show', a.work], None, environment=view_environment(['work', 'show'], environment))
    assert code == 0, shown
    if not shown['work']['planning'].get('paused'):
        code, paused = invoke(binary, root, out, 'planning-pause', ['planning', 'pause', a.work], dict(schema_version=1,
            event_id='s01b-measure-pause-' + a.lot, expected_revision=shown['work']['revision'],
            reason='Keep the Work at rest while its recorded receipt is read'), environment=environment)
        assert code == 0, paused
    server = native.Server(binary, root, out, 'timing', environment=environment); primary = None
    try:
        server.capture_async(out / 'web.stdout')

        def api(path):
            """One authenticated GET on the owned server; a non-200 reply fails."""
            return server.request(path, observe=False)

        moved = []; reads = [0]

        def revision():
            """Read the Work's own revision by its normal CLI (not the planning route's)."""
            reads[0] += 1
            code, shown = invoke(binary, root, out, 'work-%04d' % reads[0], ['work', 'show', a.work], None, environment=view_environment(['work', 'show'], environment))
            assert code == 0, shown
            return shown['work']['revision']

        def read(**query):
            """One protected read bound to the revision read just before it.

            Starting the web server lets its runtime run a planning step on the
            prepared Work (observed: planning.claim then planning.rejected with
            the inert fixture provider, two revisions). A read that refuses with
            review-revision-conflict is repeated only when the revision really
            moved meanwhile; each such move is retained. Any other refusal, or a
            conflict on an unmoved revision, fails. No retry count or delay.
            """
            while True:
                before = revision()
                path = '/api/v1/agent-logs/task-review-files?' + urlencode(dict(work=a.work, task=a.task, revision=before, **query))
                try:
                    return api(path), before
                except AssertionError as error:
                    refused = error.args[0]
                    assert refused[1] == 409 and refused[2]['error'] == 'review-revision-conflict', refused
                    after = revision()
                    assert after != before, ('conflict on an unmoved revision', refused)
                    moved.append(dict(before=before, after=after, query=sorted(query)))

        listing, _ = read()
        fixture.publish(out / 'listing.json', listing)
        names = [entry['id'] for entry in listing['data']['files'] if entry['readable'] and entry['id'] != 'report']
        assert names, listing
        samples = []
        for index in range(a.samples):
            reply, at = read(file=names[0], timing=1)
            timing = reply['timing_ms']; phases = timing['receipt_phases']
            samples.append(dict(index=index, revision=at, engine=timing['engine'], work_snapshot=timing['work_snapshot'], receipt=timing['receipt'],
                submission=timing['submission'], git=timing['git'], **phases))
        fixture.publish(out / 'samples.json', samples)
        sizes = sorted((path.name, path.stat().st_size) for path in (root / '.swarm').glob('native-validation-*'))
        warm = samples[1:]
        summary = {key: dict(first=samples[0][key], min=min(s[key] for s in warm), median=statistics.median(s[key] for s in warm),
            max=max(s[key] for s in warm)) for key in samples[0] if key not in ('index', 'revision')}
        fixture.publish(out / 'result.json', dict(status='MEASURED_S01B_RECEIPT_PHASES', binary_sha256=fixture.digest(binary.read_bytes()),
            root=str(root), work=a.work, task=a.task, revisions=sorted({s['revision'] for s in samples}), work_moved_during_run=moved,
            file=names[0], samples=a.samples,
            unit='milliseconds', summary=summary, receipt_files=sizes,
            writer_hold_measured=False, neighbour_wait_measured=False, gain_claimed=False, global_watchdog=None))
        print('MEASURED receipt phases over %d samples; no gain claimed' % a.samples)
    except BaseException as error:
        primary = error
        fixture.publish(out / 'failure.json', dict(status='FAIL', cause=traceback.format_exc()))
    native.finish(server, primary)


if __name__ == '__main__':
    main()
