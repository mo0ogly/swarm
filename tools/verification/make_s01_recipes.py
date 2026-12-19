#!/usr/bin/env python3
"""Generate the two-lot S01 bench recipes from one qualified profile.

Every S01 bench recipe written by hand on 10 December 2026 has the same shape:
for each case, one ``runtime510_two_lots.py --stop-after-controls`` preparation
followed by one tool that judges the case, all bound to one qualified profile
folder and one bench output folder. Only the profile, the bench folder, the
recipe id and the list of cases change between them. This tool writes that
shape so a new binary gets its recipes without copying and editing JSON.

It generates a manifest only. It runs nothing, starts no engine, reads no
mission state and grants no right; ``recipe.py run`` remains the executor and
``recipe.py verify`` the evidence check. A generated manifest proves nothing
by itself.

Steps (``--step``, repeatable, order kept):

* ``bench:CASE[@DIR]`` — ``s01a_candidate_bench.py --case CASE``;
* ``planner-wait[@DIR]`` — ``p08_planner_wait.py``;
* ``stale:EXPECT:NAME[@DIR]`` — ``p09_controls_stale.py --expect EXPECT``,
  with ``NAME`` as the step name;
* ``waits:EXPECT:NAME[@DIR]`` — ``t5_review_waits_for_publication.py
  --expect EXPECT``, with ``NAME`` as the step name.

``--declare-tool NAME`` (repeatable: ``planner-wait``, ``stale``, ``waits``)
declares an optional tool even when no step runs it, and
``--declare-all-tools`` declares all three, as the bench recipes written from
the seventh binary on do; otherwise a tool is declared only when a step runs
it.

The step name (``CASE``, ``planner-wait`` or ``NAME``) gives the two step ids
``prepare-<name>`` and ``case-<name>``. ``DIR`` is the folder name under the
bench folder and defaults to the step name; a rerun into a fresh folder keeps
its ids and passes ``@<name>-02``. The preparation writes ``prep-<DIR>``.

Refusals (exit 2, nothing written): unknown case or expectation, malformed or
repeated step name, repeated folder, profile folder without exactly one
``swarm-rust-<sha256>`` file whose bytes hash to its name, missing profile
receipt, source archive or inventory, declared input absent from the
checkout, and an existing output file whose bytes differ (never overwritten).
``--check FILE`` writes nothing: exit 0 when FILE holds exactly the generated
bytes, exit 1 with the first differing step otherwise.

Limits. The expected output lines and the case names are copied from the
three tools; the self-test compares them with the tools' sources, so a tool
that renames a case or rewords its PASS line makes that test fail rather than
producing a recipe that can never pass. ``s01-recipe-inputs.json`` holds the
declared inputs common to the hand-written recipes (``p08_planner_wait.py``
and ``p09_controls_stale.py`` are added only when a step runs them); this
tool checks that each path exists, not that the list is the complete import
closure of the bench.
"""
import argparse
import hashlib
import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = 'tools/verification/'
PREPARE = TOOLS + 'runtime510_two_lots.py'
BENCH = TOOLS + 's01a_candidate_bench.py'
PLANNER_WAIT = TOOLS + 'p08_planner_wait.py'
STALE = TOOLS + 'p09_controls_stale.py'
WAITS = TOOLS + 't5_review_waits_for_publication.py'
# Tools added to the declared inputs by --declare-all-tools, as the bench
# recipes written from the seventh binary on do.
OPTIONAL_TOOLS = (PLANNER_WAIT, STALE, WAITS)
# Names accepted by --declare-tool, one per optional tool.
TOOL_NAMES = {'planner-wait': PLANNER_WAIT, 'stale': STALE, 'waits': WAITS}

# Vocabulary of the judged tools (their argparse choices), not operator policy.
BENCH_CASES = ('withdraw-reader', 'ready-departed', 'engaged', 'live-owner', 'awaiting-original',
               'claim-retired', 'claim-recheck', 'controls-altered', 'auto-ready',
               'auto-engaged', 'auto-changed-settings', 'settings-changed-ready',
               'settings-changed-engaged', 'guards-no-effect', 'retire-refused-ready')
STALE_EXPECTATIONS = ('conflict', 'recheck', 'reviewer-deferred')
WAITS_EXPECTATIONS = ('reviews', 'waits')

# Final PASS lines printed by the tools; a recipe step requires its line.
PREPARE_PASS = 'PASS two managed lots prepared and controlled; no review call'
BENCH_PASS = ('PASS candidate case {case}: selector behaved as specified; '
              'lot A untouched until reconciled; no acceptance')
PLANNER_WAIT_PASS = ('PASS planner idle while a favourable managed review awaits '
                     'publication; applied after task publish')
STALE_PASS = 'PASS controls held over a moved Work: {expect}'
WAITS_PASS = 'PASS watch with a favourable managed opinion awaiting publication: {expect}'

# Environment of every hand-written S01 recipe: no bytecode written into the
# tested sources, and an explicitly empty Trust token so no ambient credential
# reaches a fixture.
ENVIRONMENT = {'PYTHONDONTWRITEBYTECODE': '1', 'SWARM_TRUST_TOKEN': ''}

NAME = re.compile(r'[a-z0-9]+(?:-[a-z0-9]+)*')
BINARY = re.compile(r'swarm-rust-([0-9a-f]{64})')


class Refusal(Exception):
    """A generation request this tool will not serve; the message is the diagnostic."""


def base_inputs(reference=None):
    """Return the declared inputs common to every S01 bench recipe.

    The list is read from ``s01-recipe-inputs.json`` beside this file, the one
    versioned source for it. Raises ``Refusal`` when that file is unreadable,
    is not a sorted list of unique relative paths, or misses the preparation
    or bench tool that every recipe runs.
    """
    path = Path(reference) if reference else Path(__file__).with_name('s01-recipe-inputs.json')
    try:
        value = json.loads(path.read_text(encoding='utf-8'))
    except (OSError, ValueError) as error:
        raise Refusal('input list unreadable: %s (%s)' % (path, error.__class__.__name__)) from error
    if (not isinstance(value, list) or not all(isinstance(item, str) and item and not item.startswith('/')
                                                 and '..' not in Path(item).parts for item in value)
            or value != sorted(set(value))):
        raise Refusal('input list must be a sorted list of unique relative paths: %s' % path)
    for required in (PREPARE, BENCH):
        if required not in value:
            raise Refusal('input list misses %s' % required)
    return value


def parse_step(text):
    """Turn one ``--step`` value into ``(name, directory, tool, extra argv, pass line)``.

    Raises ``Refusal`` on an unknown kind, case or expectation and on a name
    or folder that is not lowercase words joined by single hyphens.
    """
    spec, _, directory = text.partition('@')
    parts = spec.split(':')
    if parts[0] == 'bench' and len(parts) == 2:
        if parts[1] not in BENCH_CASES:
            raise Refusal('unknown bench case: %s' % parts[1])
        name, tool, extra, line = parts[1], BENCH, ['--case', parts[1]], BENCH_PASS.format(case=parts[1])
    elif parts == ['planner-wait']:
        name, tool, extra, line = 'planner-wait', PLANNER_WAIT, [], PLANNER_WAIT_PASS
    elif parts[0] == 'stale' and len(parts) == 3:
        if parts[1] not in STALE_EXPECTATIONS:
            raise Refusal('unknown stale expectation: %s' % parts[1])
        name, tool, extra, line = parts[2], STALE, ['--expect', parts[1]], STALE_PASS.format(expect=parts[1])
    elif parts[0] == 'waits' and len(parts) == 3:
        if parts[1] not in WAITS_EXPECTATIONS:
            raise Refusal('unknown publication-wait expectation: %s' % parts[1])
        name, tool, extra, line = parts[2], WAITS, ['--expect', parts[1]], WAITS_PASS.format(expect=parts[1])
    else:
        raise Refusal('malformed step: %s' % text)
    directory = directory or name
    if '@' in text and not text.partition('@')[2]:
        raise Refusal('empty folder in step: %s' % text)
    for label, value in (('step name', name), ('folder', directory)):
        if not NAME.fullmatch(value):
            raise Refusal('invalid %s: %s' % (label, value))
    return name, directory, tool, extra, line


def qualified_binary(profile):
    """Return the one ``swarm-rust-<sha256>`` path of ``profile`` after hashing it.

    Raises ``Refusal`` when the folder is unreadable, holds zero or several
    such files, lacks ``result.json``, ``after.json`` or ``restored-sources``,
    or when the file's bytes do not hash to the digest in its name. Reads the
    binary once; changes nothing.
    """
    try:
        found = sorted(entry for entry in os.listdir(profile) if BINARY.fullmatch(entry))
    except OSError as error:
        raise Refusal('profile folder unreadable: %s (%s)' % (profile, error.__class__.__name__)) from error
    if len(found) != 1:
        raise Refusal('profile folder must hold exactly one swarm-rust-<sha256> file, found %d: %s' % (len(found), profile))
    for required, check in (('result.json', os.path.isfile), ('after.json', os.path.isfile), ('restored-sources', os.path.isdir)):
        if not check(os.path.join(profile, required)):
            raise Refusal('profile folder misses %s: %s' % (required, profile))
    path = os.path.join(profile, found[0])
    digest = hashlib.sha256()
    try:
        with open(path, 'rb') as stream:
            for block in iter(lambda: stream.read(1 << 20), b''):
                digest.update(block)
    except OSError as error:
        raise Refusal('binary unreadable: %s (%s)' % (path, error.__class__.__name__)) from error
    if digest.hexdigest() != BINARY.fullmatch(found[0]).group(1):
        raise Refusal('binary bytes do not match the digest in its name: %s' % path)
    return path


def build(recipe_id, profile, bench, steps, root=ROOT, inputs=None, tools=(), binary=None):
    """Return the manifest dictionary for ``steps`` (``parse_step`` results).

    ``profile`` and ``bench`` are absolute folder paths written as given.
    Raises ``Refusal`` for an invalid id, no step, a repeated step name or
    folder, an unqualified profile (see ``qualified_binary``) or a declared
    input absent under ``root``. Reads the profile and stats the inputs.

    ``tools`` lists optional tool paths (``OPTIONAL_TOOLS``) to declare even
    when unused; another path refuses. ``binary``
    is for tests only and is not reachable from the command line: it names
    the binary path to write and skips the profile qualification, so that a
    committed recipe can be regenerated without its evidence volume.
    """
    if not NAME.fullmatch(recipe_id):
        raise Refusal('invalid recipe id: %s' % recipe_id)
    if not steps:
        raise Refusal('at least one --step is required')
    for label, values in (('step name', [step[0] for step in steps]), ('folder', [step[1] for step in steps])):
        repeated = sorted({value for value in values if values.count(value) > 1})
        if repeated:
            raise Refusal('repeated %s: %s' % (label, ', '.join(repeated)))
    for label, value in (('profile', profile), ('bench', bench)):
        if not os.path.isabs(value) or os.path.normpath(value) != value:
            raise Refusal('%s folder must be a normalized absolute path: %s' % (label, value))
    unknown = sorted(set(tools) - set(OPTIONAL_TOOLS))
    if unknown:
        raise Refusal('not an optional tool: %s' % ', '.join(unknown))
    binary = binary if binary is not None else qualified_binary(profile)
    declared = sorted(set(inputs if inputs is not None else base_inputs()) | {step[2] for step in steps}
                      | set(tools))
    if any(step[0] == 'withdraw-reader' for step in steps):
        declared = sorted(set(declared) | {
            'docs/recherche/s01-deux-lots-20261206/' + item
            for item in ('A.lot.json', 'A.snapshot.json', 'B.lot.json', 'B.snapshot.json', 'operations.fragment.json')
        })
    missing = [item for item in declared if not (Path(root) / item).is_file()]
    if missing:
        raise Refusal('declared input absent from the checkout: %s' % ', '.join(missing))
    sources = ['--sources', profile + '/restored-sources', '--source-inventory', profile + '/after.json']
    manifest_steps = []
    for name, directory, tool, extra, line in steps:
        prepared = bench + '/prep-' + directory
        manifest_steps.append({
            'id': 'prepare-' + name,
            'command': ['python3', '-B', PREPARE, '--binary', binary, '--profile', profile + '/result.json',
                        *sources, '--output', prepared, '--stop-after-controls'],
            'expected_exit': 0, 'required_stdout': [PREPARE_PASS], 'required_stderr': []})
        manifest_steps.append({
            'id': 'case-' + name,
            'command': ['python3', '-B', tool, '--binary', binary, *sources, '--previous', prepared,
                        '--output', bench + '/' + directory, *extra],
            'expected_exit': 0, 'required_stdout': [line], 'required_stderr': []})
    return {'schema_version': 1, 'id': recipe_id, 'inputs': declared,
            'environment': dict(ENVIRONMENT), 'steps': manifest_steps}


def render(manifest):
    """Serialize a manifest exactly as the hand-written recipes are stored."""
    return (json.dumps(manifest, indent=2, ensure_ascii=False) + '\n').encode('utf-8')


def first_difference(expected, actual):
    """Name the first place where two manifest byte strings differ, for a diagnostic."""
    try:
        old, new = json.loads(actual), json.loads(expected)
    except ValueError:
        return 'existing file is not JSON'
    if not isinstance(old, dict):
        return 'existing file is not a manifest object'
    for key in ('schema_version', 'id', 'inputs', 'environment'):
        if old.get(key) != new[key]:
            return 'field ' + key
    olds = old.get('steps') if isinstance(old.get('steps'), list) else []
    for index, step in enumerate(new['steps']):
        if index >= len(olds) or olds[index] != step:
            return 'step %d (%s)' % (index + 1, step['id'])
    if len(olds) != len(new['steps']):
        return 'step count'
    return 'formatting only'


def write_new(path, data):
    """Create ``path`` with ``data`` through a synced sibling temporary file.

    An existing file with the same bytes is left untouched; one with other
    bytes raises ``Refusal`` and is not modified. A failed write leaves no
    partial manifest at ``path``.
    """
    path = Path(path)
    if path.exists():
        if path.read_bytes() == data:
            return False
        raise Refusal('output exists with different bytes, not overwritten: %s' % path)
    temporary = path.with_name(path.name + '.tmp-%d' % os.getpid())
    try:
        with open(temporary, 'xb') as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temporary, path)  # fails if another writer created the path meanwhile
    finally:
        try:
            os.unlink(temporary)
        except FileNotFoundError:
            pass
    return True


def main(argv=None):
    """Command entry point; see the module documentation for the exit codes."""
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--id', required=True, help='recipe id, also the file stem by convention')
    parser.add_argument('--profile', required=True, help='qualified profile folder (absolute)')
    parser.add_argument('--bench', required=True, help='bench output folder (absolute)')
    parser.add_argument('--step', action='append', default=[], metavar='SPEC')
    parser.add_argument('--declare-tool', action='append', default=[], choices=sorted(TOOL_NAMES), help='declare one optional tool even when unused')
    parser.add_argument('--declare-all-tools', action='store_true', help='declare the three optional tools even when unused')
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument('--output', help='manifest to create; never overwrites other bytes')
    target.add_argument('--check', help='existing manifest to compare, nothing written')
    a = parser.parse_args(argv)
    try:
        data = render(build(a.id, a.profile, a.bench, [parse_step(step) for step in a.step], tools=OPTIONAL_TOOLS if a.declare_all_tools else [TOOL_NAMES[n] for n in a.declare_tool]))
        if a.check:
            try:
                existing = Path(a.check).read_bytes()
            except OSError as error:
                raise Refusal('manifest unreadable: %s (%s)' % (a.check, error.__class__.__name__)) from error
            if existing == data:
                print('SAME ' + a.check)
                return 0
            print('DIFFERENT %s: %s' % (a.check, first_difference(data, existing)))
            return 1
        print(('WROTE ' if write_new(a.output, data) else 'UNCHANGED ') + a.output)
        return 0
    except Refusal as refusal:
        print('REFUSED ' + str(refusal), file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())
