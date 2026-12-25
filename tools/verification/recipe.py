#!/usr/bin/env python3
"""Run permanent, source-bound fixture recipes and verify retained evidence.

Executes explicit authorized argv without an implicit shell, retry or global
watchdog. A recipe grants no rights, deployment, paid calls or live-state access.
PASS covers declared inputs/assertions only, not effective-graph qualification,
independent review, authenticity or acceptance. Environment capture excludes the
inherited environment; recipe authors must never put credentials in a manifest.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import tarfile
import tempfile
import time

REPOSITORY = Path(__file__).resolve().parents[2]


def digest(raw):
    """Hash complete bytes, never partial output or a declared digest alone."""
    return hashlib.sha256(raw).hexdigest()


def _ancestor_modes_private(path, *, observer=None):
    """Report whether every ancestor component of an existing directory is
    private to group and other (no group/other write bit).

    Purpose: decide whether the pinned recipe TMPDIR can host fixtures that
    verify private-directory contracts (swarm-enrollment-config
    `open_private_directory` refuses any group/other-writable ancestor).
    Inputs: `path`, an existing directory. Output: True when every component
    from `/` down to `path` has no group/other write bit; False otherwise.
    Errors: OSError from os.stat propagates (unreadable ancestor is not
    proven private). Limits: checks write bits only — a later change of
    ownership or mode invalidates a past result; not a security boundary,
    a run-local placement decision. Optional observer receives only examined
    ancestor path/mode pairs without changing the checks; callback errors propagate.
    """
    resolved = Path(path).resolve()
    for candidate in (resolved, *resolved.parents):
        mode = os.stat(candidate).st_mode
        if observer is not None:
            observer({'path': str(candidate), 'mode': mode & 0o7777})
        if mode & 0o022:
            return False
    return True


def publish(path, raw):
    """Publish fresh evidence atomically; errors leave any existing file intact.

    Adjacent temp, fsync and exclusive link prevent partial overwrite/ENOSPC loss.
    Failure propagates; this grants no permission to replace historical evidence.
    """
    path = Path(path)
    if not isinstance(raw, bytes):
        raw = (json.dumps(raw, ensure_ascii=False, indent=2) + '\n').encode()
    fd, temporary = tempfile.mkstemp(dir=path.parent, prefix='.recipe-')
    try:
        with os.fdopen(fd, 'wb') as stream:
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        if Path(temporary).read_bytes() != raw:
            raise OSError('recipe-publication-bytes-differ')
        os.link(temporary, path)
        directory = os.open(path.parent, os.O_RDONLY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
    finally:
        Path(temporary).unlink(missing_ok=True)


def load_recipe(raw):
    """Validate v1 recipe structure, explicit assertions and environment overrides.

    Reject unknown fields, zero steps, bool-as-exit-code, empty assertions and
    reserved HOME/CODEX_HOME overrides. The manifest is data, not authorization;
    semantic coverage and absence of secrets remain the author's responsibility.
    """
    def unique_object(pairs):
        """Refuse ambiguous duplicate JSON keys, including nested step fields."""
        value = {}
        for key, item in pairs:
            if key in value:
                raise ValueError('recipe-duplicate-key')
            value[key] = item
        return value
    value = json.loads(raw.decode('utf-8'), object_pairs_hook=unique_object)
    if not isinstance(value, dict) or set(value) != {'schema_version', 'id', 'inputs', 'environment', 'steps'}:
        raise ValueError('recipe-fields-invalid')
    if type(value['schema_version']) is not int or value['schema_version'] != 1:
        raise ValueError('recipe-version-invalid')
    if not isinstance(value['id'], str) or not value['id'].strip():
        raise ValueError('recipe-id-required')
    if not isinstance(value['inputs'], list) or not value['inputs']:
        raise ValueError('recipe-inputs-required')
    for pattern in value['inputs']:
        if not isinstance(pattern, str) or not pattern or '\0' in pattern or Path(pattern).is_absolute() or '..' in Path(pattern).parts:
            raise ValueError('recipe-input-pattern-invalid')
    if not isinstance(value['environment'], dict):
        raise ValueError('recipe-environment-invalid')
    for key, item in value['environment'].items():
        if not isinstance(key, str) or not key or '=' in key or '\0' in key or key.lower() in {'home', 'codex_home'} or not isinstance(item, str) or '\0' in item:
            raise ValueError('recipe-environment-override-invalid')
    if not isinstance(value['steps'], list) or not value['steps']:
        raise ValueError('recipe-steps-required')
    seen = set()
    for step in value['steps']:
        if not isinstance(step, dict) or set(step) != {'id', 'command', 'expected_exit', 'required_stdout', 'required_stderr'}:
            raise ValueError('recipe-step-fields-invalid')
        if not isinstance(step['id'], str) or not step['id'].strip() or step['id'] in seen:
            raise ValueError('recipe-step-id-invalid')
        seen.add(step['id'])
        args = step['command']
        if not isinstance(args, list) or not args or not all(isinstance(arg, str) and '\0' not in arg for arg in args) or not args[0]:
            raise ValueError('recipe-argv-invalid')
        if type(step['expected_exit']) is not int or step['expected_exit'] < 0:
            raise ValueError('recipe-expected-exit-invalid')
        assertions = []
        for key in ('required_stdout', 'required_stderr'):
            items = step[key]
            if not isinstance(items, list) or not all(isinstance(item, str) and item.strip() for item in items):
                raise ValueError('recipe-assertions-invalid')
            assertions.extend(items)
        if not assertions:
            raise ValueError('recipe-observable-assertion-required')
    return value


def snapshot(root, patterns, output, recipe_path):
    """Hash declared contained files, rejecting missing patterns or escaping links.

    Exclude this fresh evidence directory, root live state/Git, dependency/build
    caches. This inventories declared source only; it is not compiler dependency
    discovery. Added/removed/changed declared files are detected between steps.
    """
    selected = set()
    excluded = [output, root / '.swarm', root / '.git', root / 'node_modules', root / 'rust/target']
    for pattern in patterns:
        matches = set()
        for path in root.glob(pattern):
            if not path.is_file() or any(path.is_relative_to(folder) for folder in excluded) or '__pycache__' in path.parts:
                continue
            if not path.resolve().is_relative_to(root):
                raise ValueError('recipe-input-outside-root')
            matches.add(path)
        if not matches:
            raise ValueError('recipe-input-pattern-empty')
        selected.update(matches)
    if recipe_path.is_relative_to(root):
        selected.add(recipe_path)
    return {str(path.relative_to(root)): digest(path.read_bytes()) for path in sorted(selected)}


def archive_inputs(root, inputs, output):
    """Save exact declared source bytes; refuse a source change during archiving."""
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode='w:gz') as archive:
        for name, expected in inputs.items():
            raw = (root / name).read_bytes()
            if digest(raw) != expected:
                raise ValueError('recipe-source-changed-during-archive')
            info = tarfile.TarInfo(name)
            info.size = len(raw)
            archive.addfile(info, io.BytesIO(raw))
    publish(output / 'declared-inputs.tar.gz', data.getvalue())


def run_recipe(root, recipe_path, output):
    """Run an authorized recipe sequentially with EOF stdin and no global timeout.

    Fresh output only. Preserve original stdout/stderr, launcher identity, declared
    environment and source bytes. Unexpected exit/assertion/source change stops
    later steps. FAIL retains cause and evidence; interruption never becomes PASS.
    The explicit Python fixture resolution/placement is retained with an internal
    readback receipt. Import/cache internals stay unobserved; resolver semantics
    belong to the declared helper. Its retained observation/close causes are
    summarized by type, errno and phase in evidence_failures, without secondary
    message contents. The primary resolution error stays in failure. Proof
    publication failure stops steps, preserving any primary error.
    Complete evidence publication can still fail: that output remains incomplete.
    Preserve the invoked launcher name and symlink path (including relative PATH
    directories) because multicall tools/virtual environments consume argv0.
    The separately recorded resolved target/hash is provenance, not a replacement
    invocation. No retry, supervision, deployment or acceptance is created.
    """
    root, recipe_path, output = Path(root).resolve(), Path(recipe_path).resolve(), Path(output).resolve()
    if output.exists() or output in {root, root / '.swarm', root / '.git'} or output.is_relative_to(root / '.swarm') or output.is_relative_to(root / '.git'):
        raise ValueError('recipe-output-must-be-new-outside-live-state')
    original = recipe_path.read_bytes()
    recipe = load_recipe(original)
    before = snapshot(root, recipe['inputs'], output, recipe_path)
    output.mkdir(mode=0o700)
    tracked = []
    steps = []
    failure = None
    after = None
    evidence_failures = []
    proof_attempted = False
    proof = dict(schema_version=1, invocation=digest(str(output).encode()),
                 base=str(root), scope='Python runner explicit resolution only',
                 import_={'status': 'not_started', 'internal_resolution': 'not_observed'},
                 resolution=[], placement=[])
    proof['import'] = proof.pop('import_')
    def observe(event):
        """Bind a safe helper event to this invocation without extra setting IO."""
        proof['resolution'].append(dict(event, invocation=proof['invocation'],
                                        resolution_id=proof['invocation'] + ':explicit:0',
                                        sequence=len(proof['resolution']), phase='explicit'))
    def placement(kind, **details):
        """Retain reached placement operations, including effects before refusal."""
        proof['placement'].append(dict(kind=kind, **details))
    def publish_proof():
        """Publish once and reread proof/receipt; retain secondary failures safely.

        Internal readback is no independent reception. Failure stops dependent
        steps but does not erase a resolver failure or claim rollback of mkdir.
        An incomplete output stays incomplete; no implicit publication retry.
        """
        nonlocal proof_attempted
        proof_attempted = True
        try:
            save('fixture-area-proof.json', proof)
            raw_proof = (output/'fixture-area-proof.json').read_bytes()
            save('fixture-area-proof.receipt.json', dict(schema_version=1,
                 invocation=proof['invocation'], reader='runner-readback',
                 sha256=digest(raw_proof), bytes=len(raw_proof)))
        except Exception as error:
            evidence_failures.append({'type': type(error).__name__,
                                      'errno': getattr(error, 'errno', None),
                                      'phase': 'fixture-proof-publication'})
            raise
    def save(name, value):
        """Publish one owned immutable artifact and retain its hash for verification."""
        publish(output / name, value)
        tracked.append(name)
    try:
        save('recipe.original.json', original)
        save('runner.py', Path(__file__).read_bytes())
        proof['producer'] = {'runner_sha256': digest((output/'runner.py').read_bytes()),
                             'helper_sha256': before.get('tests/fixture_area.py'),
                             'helper_binding': 'declared' if 'tests/fixture_area.py' in before else 'not_declared'}
        save('inputs.before.json', before)
        archive_inputs(root, before, output)
        tracked.append('declared-inputs.tar.gz')
        environment = dict(os.environ)
        overrides = {key: item.replace('{root}', str(root)) for key, item in recipe['environment'].items()}
        # Operator /tmp interdiction (2026-10-31): recipe steps must not allocate
        # project data in the system temp directory. TMPDIR is pinned under the
        # configured fixture area so every temp API honoring TMPDIR (Python
        # tempfile, Rust env::temp_dir/TempDir, Node os.tmpdir(), Go t.TempDir())
        # lands there for the duration of the run. Explicit dir=/temp_dir() uses
        # that bypass TMPDIR remain a source-level obligation (see
        # tools/check_tmp_interdiction.py) — this override is the runner net,
        # not a substitute for the source contract.
        # Area = Admin setting `runtime_temporary_directory` (saved value, else
        # shipped installation default), resolved by tests/fixture_area.py.
        import importlib.util
        spec = importlib.util.spec_from_file_location('fixture_area', root / 'tests' / 'fixture_area.py')
        area = importlib.util.module_from_spec(spec)
        proof['import']['status'] = 'started'
        try:
            spec.loader.exec_module(area)
        except BaseException as error:
            proof['import'].update(status='failed', error_type=type(error).__name__,
                                   errno=getattr(error, 'errno', None))
            raise
        proof['import']['status'] = 'succeeded'
        resolved = area.configured_area(root, observer=observe)
        if not proof['resolution'] or proof['resolution'][-1].get('kind') != 'resolved' \
                or proof['resolution'][-1].get('path') != str(resolved):
            raise ValueError('recipe-fixture-resolution-proof-missing')
        interdiction_dir = resolved / 'runner-tmp'
        placement('mkdir_requested', path=str(interdiction_dir))
        interdiction_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        placement('mkdir_completed', path=str(interdiction_dir))
        if not _ancestor_modes_private(interdiction_dir, observer=lambda e: placement('ancestor', **e)):
            # The configured area may sit under a group/other-writable ancestor
            # (typical checkouts are 775). Fixtures that verify private-directory
            # contracts (swarm-enrollment-config store.rs refuses any
            # group-writable ancestor) fail there even though each tempdir
            # itself is 0700. Fall back to the operator private state area
            # (~/.local/state/<project>-fixtures/, the fallback the user rule
            # reserves for checks requiring non-group-writable ancestors);
            # never /tmp. The root name is kept SHORT on purpose: Chrome binds
            # its ProcessSingleton socket at
            # `$TMPDIR/.com.google.Chrome.XXXXXX/SingletonSocket` and dies with
            # SIGTRAP (CHECK/ud2) as soon as that absolute path exceeds the
            # sockaddr_un usable bound (measured 2026-10-31: a 107-byte socket
            # path launches, a 108-byte path traps). The former root
            # swarm-recipe-fallback-fixtures (67 + 49 = 116 bytes) killed every
            # browser qualification run; swarm-fixtures (51 + 49 = 93 bytes,
            # <project>-fixtures/ per the operator rule) keeps a safe margin.
            placement('fallback_selected', reason='ancestor-modes-not-private')
            fallback = Path.home() / '.local/state/swarm-fixtures'
            placement('mkdir_requested', path=str(fallback))
            fallback.mkdir(mode=0o700, parents=True, exist_ok=True)
            placement('mkdir_completed', path=str(fallback))
            interdiction_dir = fallback / 'runner-tmp'
            placement('mkdir_requested', path=str(interdiction_dir))
            interdiction_dir.mkdir(mode=0o700, exist_ok=True)
            placement('mkdir_completed', path=str(interdiction_dir))
            if not _ancestor_modes_private(interdiction_dir, observer=lambda e: placement('ancestor', **e)):
                raise ValueError('recipe-tmpdir-ancestors-not-private: ' + str(interdiction_dir))
        overrides['TMPDIR'] = str(interdiction_dir)
        environment.update(overrides)
        placement('tmpdir_prepared', tmpdir=overrides['TMPDIR'])
        publish_proof()
        save('environment.json', {'overrides': overrides, 'scope': 'Inherited environment not logged; compiler graph/profile needs separate qualification; TMPDIR pinned under the configured fixture area (Admin setting runtime_temporary_directory) per the 2026-10-31 operator interdiction, with fallback to the operator private state area when checkout ancestors are group-writable (private-directory contracts)'})
        for number, step in enumerate(recipe['steps'], 1):
            args = [arg.replace('{root}', str(root)) for arg in step['command']]
            search_path = os.pathsep.join(str(root / part) if not Path(part).is_absolute() else part for part in environment.get('PATH', os.defpath).split(os.pathsep))
            candidate = str(root / args[0]) if os.path.dirname(args[0]) else args[0]
            executable = shutil.which(candidate, path=search_path)
            if executable is None:
                raise FileNotFoundError('recipe-executable-unavailable')
            args[0] = str(Path(executable).absolute())
            launcher_hash = digest(Path(executable).read_bytes())
            prefix = f'step-{number:04}'
            stdout, stderr = output / (prefix + '.stdout'), output / (prefix + '.stderr')
            print(json.dumps({'state': 'RUN', 'step': step['id']}), flush=True)
            started = time.monotonic()
            with stdout.open('xb') as out, stderr.open('xb') as err:
                tracked.extend([stdout.name, stderr.name])
                process = subprocess.run(args, cwd=root, env=environment, input=b'', stdout=out, stderr=err)
                out.flush(); os.fsync(out.fileno())
                err.flush(); os.fsync(err.fileno())
            record = dict(id=step['id'], command=args, expected_exit=step['expected_exit'], exit=process.returncode, seconds=time.monotonic()-started, executable=str(Path(executable).resolve()), launcher_sha256=launcher_hash)
            steps.append(record)
            save(prefix + '.json', record)
            if process.returncode != step['expected_exit']:
                raise ValueError('recipe-unexpected-exit')
            if any(token.encode() not in stdout.read_bytes() for token in step['required_stdout']) or any(token.encode() not in stderr.read_bytes() for token in step['required_stderr']):
                raise ValueError('recipe-observable-assertion-missing')
            if digest(Path(executable).read_bytes()) != launcher_hash:
                raise ValueError('recipe-launcher-changed')
            after = snapshot(root, recipe['inputs'], output, recipe_path)
            if before != after or recipe_path.read_bytes() != original or (output/'runner.py').read_bytes() != Path(__file__).read_bytes():
                raise ValueError('recipe-declared-inputs-changed')
            print(json.dumps({'state': 'PASS', 'step': step['id']}), flush=True)
    except BaseException as error:
        failure = {'type': type(error).__name__, 'cause': str(error), 'errno': getattr(error, 'errno', None)}
        # These attributes are the fixture helper's documented retained causes.
        # Serialize safe classifications, never arbitrary secondary messages.
        for attribute, phase in (('fixture_observation_errors', 'fixture-resolution-observation'),
                                 ('fixture_close_errors', 'fixture-resolution-close')):
            evidence_failures.extend({'type': type(secondary).__name__,
                                      'errno': getattr(secondary, 'errno', None),
                                      'phase': phase}
                                     for secondary in getattr(error, attribute, ()))
    if not proof_attempted:
        try:
            publish_proof()
        except Exception:
            # Publication failure was retained; keep the resolver/import primary.
            pass
    if after is None:
        try:
            after = snapshot(root, recipe['inputs'], output, recipe_path)
        except Exception as error:
            after = {'snapshot_failed': type(error).__name__}
    save('inputs.after.json', after)
    status = 'PASS' if failure is None else 'FAIL'
    artifacts = {name: digest((output/name).read_bytes()) for name in tracked}
    result = dict(schema_version=1, recipe=recipe['id'], status=status, scope='Declared recipe checks only; not independent/effective-graph qualification or acceptance', global_watchdog=None, source_stable=before==after, steps=steps, failure=failure, evidence_failures=evidence_failures, fixture_area_proof_required=True, artifacts=artifacts)
    publish(output/'result.json', result)
    return result


def verify_evidence(output):
    """Verify retained hashes/source archive without rerunning or authenticating it.

    Missing/changed/escaping artifacts or incoherent PASS refuse. Recorded FAIL
    stays FAIL even when its files are intact. Self-consistency proves no trusted
    author, independent review, current checkout compatibility or deployment.
    """
    output = Path(output).resolve()
    result = json.loads((output/'result.json').read_bytes())
    if result.get('schema_version') != 1 or result.get('status') not in {'PASS', 'FAIL'}:
        raise ValueError('recipe-result-invalid')
    mandatory = {'recipe.original.json', 'runner.py', 'inputs.before.json', 'inputs.after.json', 'declared-inputs.tar.gz', 'environment.json'}
    for number, actual in enumerate(result['steps'], 1):
        mandatory.update(f'step-{number:04}' + suffix for suffix in ('.json', '.stdout', '.stderr'))
    if not mandatory.issubset(result['artifacts']):
        raise ValueError('recipe-artifact-table-incomplete')
    for name, expected in result['artifacts'].items():
        path = output/name
        if Path(name).is_absolute() or '..' in Path(name).parts or not path.resolve().is_relative_to(output) or digest(path.read_bytes()) != expected:
            raise ValueError('recipe-artifact-changed-or-invalid')
    recipe = load_recipe((output/'recipe.original.json').read_bytes())
    before = json.loads((output/'inputs.before.json').read_bytes())
    after = json.loads((output/'inputs.after.json').read_bytes())
    with tarfile.open(output/'declared-inputs.tar.gz', 'r:gz') as archive:
        if len(archive.getmembers()) != len(before) or set(archive.getnames()) != set(before) or any(not entry.isfile() for entry in archive.getmembers()):
            raise ValueError('recipe-source-archive-incomplete')
        for name, expected in before.items():
            if Path(name).is_absolute() or '..' in Path(name).parts or digest(archive.extractfile(name).read()) != expected:
                raise ValueError('recipe-source-archive-invalid')
    if result['status'] == 'PASS':
        if result.get('fixture_area_proof_required'):
            required = {'fixture-area-proof.json', 'fixture-area-proof.receipt.json'}
            if not required.issubset(result['artifacts']) or result.get('evidence_failures'):
                raise ValueError('recipe-fixture-proof-incomplete')
            raw_proof = (output/'fixture-area-proof.json').read_bytes()
            proof = json.loads(raw_proof)
            receipt = json.loads((output/'fixture-area-proof.receipt.json').read_bytes())
            environment = json.loads((output/'environment.json').read_bytes())
            if receipt.get('sha256') != digest(raw_proof) or receipt.get('bytes') != len(raw_proof) \
                    or receipt.get('invocation') != proof.get('invocation') \
                    or proof.get('schema_version') != 1 or receipt.get('schema_version') != 1 \
                    or receipt.get('reader') != 'runner-readback' \
                    or proof.get('producer', {}).get('runner_sha256') != result['artifacts']['runner.py'] \
                    or proof.get('producer', {}).get('helper_sha256') != before.get('tests/fixture_area.py') \
                    or proof.get('producer', {}).get('helper_binding') != ('declared' if 'tests/fixture_area.py' in before else 'not_declared') \
                    or proof.get('import', {}).get('status') != 'succeeded' \
                    or not proof.get('resolution') \
                    or proof['resolution'][-1].get('kind') != 'resolved' \
                    or not proof.get('placement') \
                    or proof['placement'][0].get('path') != str(Path(proof['resolution'][-1]['path'])/'runner-tmp') \
                    or proof['placement'][-1].get('tmpdir') != environment['overrides'].get('TMPDIR'):
                raise ValueError('recipe-fixture-proof-incoherent')
        if before != after or not result['source_stable'] or len(result['steps']) != len(recipe['steps']) or result['failure'] is not None:
            raise ValueError('recipe-pass-incoherent')
        for number, (declared, actual) in enumerate(zip(recipe['steps'], result['steps']), 1):
            if json.loads((output/f'step-{number:04}.json').read_bytes()) != actual or actual['exit'] != declared['expected_exit'] or actual['id'] != declared['id']:
                raise ValueError('recipe-step-incoherent')
            stdout = (output/f'step-{number:04}.stdout').read_bytes()
            stderr = (output/f'step-{number:04}.stderr').read_bytes()
            if any(s.encode() not in stdout for s in declared['required_stdout']) or any(s.encode() not in stderr for s in declared['required_stderr']):
                raise ValueError('recipe-step-assertion-incoherent')
    return {'integrity': 'VERIFIED', 'recorded_status': result['status'], 'recipe': recipe['id']}


def _git_tracked_files(root):
    """Return the set of Git-tracked POSIX paths relative to `root`."""
    return set(
        item for item in subprocess.check_output(
            ['git', 'ls-files', '-z'], cwd=root
        ).decode('utf-8').split('\0') if item
    )


def _tracked_file_contained(root, rel):
    """Return True if `root / rel` is an existing regular file contained under `root`."""
    candidate = root / rel
    try:
        return candidate.is_file() and candidate.resolve().is_relative_to(root)
    except OSError:
        return False


def _pattern_matches_tracked(root, tracked, pattern):
    """Return True if `pattern` matches at least one existing contained Git-tracked file."""
    if not any(ch in pattern for ch in '*?['):
        return pattern in tracked and _tracked_file_contained(root, pattern)
    if hasattr(PurePosixPath, 'full_match'):
        for rel in tracked:
            if PurePosixPath(rel).full_match(pattern) and _tracked_file_contained(root, rel):
                return True
        return False
    for path in root.glob(pattern):
        if path.is_file() and path.resolve().is_relative_to(root):
            if path.relative_to(root).as_posix() in tracked:
                return True
    return False


_FORBIDDEN_WORKSTATION_PREFIXES = (
    '/home/',
    '/Users/',
    '/run/media/',
    '/mnt/',
    '/tmp/',
    '/var/tmp/',
    '~/',
)
_FORBIDDEN_WORKSTATION_EXACT = ('/tmp', '/var/tmp', '~')


def _is_forbidden_workstation_path(value):
    """Return True if `value` hardcodes a workstation-local, home, or `/tmp` path."""
    if value in _FORBIDDEN_WORKSTATION_EXACT:
        return True
    return any(value.startswith(prefix) for prefix in _FORBIDDEN_WORKSTATION_PREFIXES)


def _has_forbidden_path_or_escape(value):
    """Return True if `value` is a forbidden workstation path or escapes via `..`."""
    if _is_forbidden_workstation_path(value):
        return True
    candidate = value[len('{root}/'):] if value.startswith('{root}/') else value
    if not candidate.startswith('-') and '..' in PurePosixPath(candidate).parts:
        return True
    return False


def _find_machine_local_paths(data):
    """Find hardcoded workstation/temp paths or `{root}` escapes in a recipe.

    Inspects `environment` values (including colon-separated path entries) and
    every `step['command']` argument (including values after `=` in flags like
    `--target-dir=/run/media/...` or `--manifest-path=../outside/Cargo.toml`),
    plus `..` path-segment traversals escaping `{root}` in commands or
    environment. Returns a list of safe diagnostic tokens.
    """
    violations = []
    for env_key, env_val in sorted(data['environment'].items()):
        candidates = [env_val]
        if ':' in env_val:
            candidates.extend(part for part in env_val.split(':') if part)
        if any(_has_forbidden_path_or_escape(item) for item in candidates):
            violations.append(f'env:{env_key}')
    for step in data['steps']:
        for arg in step['command']:
            if not arg:
                continue
            candidates = [arg]
            if '=' in arg:
                candidates.append(arg.split('=', 1)[1])
            if any(_has_forbidden_path_or_escape(item) for item in candidates):
                violations.append(f"{step['id']}:{arg}")
    return violations


def check_portability(root, recipe_path, *, tracked=None):
    """Verify a recipe manifest references only Git-tracked inputs and portable paths.

    Inputs: `root` (Git checkout), `recipe_path` (v1 recipe JSON), and optional
    precomputed `tracked` set from `_git_tracked_files(root)`.
    Output: dict with `status='PASS'`, `recipe`, `inputs_checked`, `steps_checked`.
    Errors: raises ValueError on invalid recipe schema, any `inputs` glob matching
    zero existing Git-tracked files (e.g. local workstation files such as
    `.cargo/external-targets.json`), any step command invoking a repo-relative
    script path that is not tracked in Git (e.g. `tools/verification/build_entry.py`),
    or hardcoded workstation/temp paths (`/home/`, `/Users/`, `/run/media/`,
    `/mnt/`, `/tmp`, `/var/tmp`) or `..` root-escapes in commands or environment.
    Limits: static Git-index check only; does not execute the recipe or guarantee
    compiler-graph completeness.
    """
    root = Path(root).resolve()
    recipe_path = Path(recipe_path).resolve()
    data = load_recipe(recipe_path.read_bytes())
    if tracked is None:
        tracked = _git_tracked_files(root)
    missing_inputs = [
        pattern for pattern in data['inputs']
        if not _pattern_matches_tracked(root, tracked, pattern)
    ]
    untracked_scripts = []
    for step in data['steps']:
        for arg in step['command']:
            if not arg or arg.startswith('-'):
                continue
            normalized = arg
            if normalized.startswith('{root}/'):
                normalized = normalized[len('{root}/'):]
            elif normalized.startswith('./'):
                normalized = normalized[2:]
            if ('/' in normalized
                    and Path(normalized).suffix in {'.py', '.sh', '.cjs', '.mjs', '.js'}
                    and not Path(normalized).is_absolute()):
                rel = Path(os.path.normpath(normalized)).as_posix()
                if rel not in tracked:
                    untracked_scripts.append(f"{step['id']}:{arg}")
    machine_local = _find_machine_local_paths(data)
    if missing_inputs or untracked_scripts or machine_local:
        parts = []
        if missing_inputs:
            parts.append('untracked-or-empty-inputs=' + ','.join(missing_inputs))
        if untracked_scripts:
            parts.append('untracked-command-scripts=' + ','.join(untracked_scripts))
        if machine_local:
            parts.append('machine-local-paths=' + ','.join(machine_local))
        raise ValueError('recipe-not-portable: ' + '; '.join(parts))
    return {
        'status': 'PASS',
        'recipe': data['id'],
        'inputs_checked': len(data['inputs']),
        'steps_checked': len(data['steps']),
    }


def check_portability_batch(root, recipe_paths):
    """Check portability of multiple recipes using one shared Git file inventory.

    Inputs: `root` (Git checkout) and iterable of recipe `Path`s.
    Output: dict with `status='PASS'`, `recipes_checked`, and `recipes` list.
    Errors: raises ValueError listing every failing recipe if any check fails.
    """
    root = Path(root).resolve()
    tracked = _git_tracked_files(root)
    checked = []
    failures = []
    for path in sorted(Path(p).resolve() for p in recipe_paths):
        rel = path.relative_to(root).as_posix() if path.is_relative_to(root) else str(path)
        try:
            res = check_portability(root, path, tracked=tracked)
            checked.append(res['recipe'])
        except Exception as error:
            failures.append(f'{rel}: {error}')
    if failures:
        raise ValueError(
            f'recipes-not-portable ({len(failures)}/{len(checked) + len(failures)}): '
            + ' | '.join(failures)
        )
    return {
        'status': 'PASS',
        'recipes_checked': len(checked),
        'recipes': checked,
    }


def changed_recipes_since(root, base_ref):
    """Return paths of recipes added or modified since `base_ref`.

    Inputs: `root` (Git checkout) and valid Git commit/ref `base_ref`.
    Output: sorted list of existing `Path`s under `tools/verification/recipes/*.json`.
    Errors: raises ValueError if `base_ref` does not resolve to a valid commit
    (never turns an invalid/missing base ref into a silent empty PASS).
    """
    root = Path(root).resolve()
    verify = subprocess.run(
        ['git', 'rev-parse', '--verify', f'{base_ref}^{{commit}}'],
        cwd=root, capture_output=True, text=True, check=False,
    )
    if verify.returncode != 0:
        raise ValueError(f'recipe-portability-invalid-base-ref: {base_ref}')
    raw = subprocess.check_output(
        ['git', 'diff', '--name-only', '-z', '--diff-filter=ACMR', base_ref, '--',
         'tools/verification/recipes/*.json'],
        cwd=root,
    )
    paths = [
        root / rel for rel in raw.decode('utf-8').split('\0')
        if rel and (root / rel).is_file()
    ]
    return sorted(paths)


def main():
    """Expose explicit run/verify/check-portability; failures never exit as PASS."""
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='action', required=True)
    run = sub.add_parser('run')
    run.add_argument('--recipe', type=Path, required=True)
    run.add_argument('--output', type=Path, required=True)
    run.add_argument('--root', type=Path, default=REPOSITORY)
    verify = sub.add_parser('verify')
    verify.add_argument('--evidence', type=Path, required=True)
    portability = sub.add_parser('check-portability')
    target_group = portability.add_mutually_exclusive_group(required=True)
    target_group.add_argument('--recipe', type=Path)
    target_group.add_argument('--all', action='store_true')
    target_group.add_argument('--changed-since', type=str)
    portability.add_argument('--root', type=Path, default=REPOSITORY)
    args = parser.parse_args()
    try:
        if args.action == 'run':
            value = run_recipe(args.root, args.recipe, args.output)
            print(json.dumps({'status': value['status'], 'evidence': str(args.output), 'steps': len(value['steps'])}))
            return 0 if value['status'] == 'PASS' else 1
        if args.action == 'check-portability':
            if args.recipe is not None:
                value = check_portability(args.root, args.recipe)
            elif args.all:
                root = Path(args.root).resolve()
                recipes = sorted((root / 'tools/verification/recipes').glob('*.json'))
                value = check_portability_batch(root, recipes)
            else:
                recipes = changed_recipes_since(args.root, args.changed_since)
                value = check_portability_batch(args.root, recipes)
                value['base_ref'] = args.changed_since
            print(json.dumps(value))
            return 0
        value = verify_evidence(args.evidence)
        print(json.dumps(value))
        return 0 if value['recorded_status'] == 'PASS' else 1
    except Exception as error:
        print(json.dumps({'status': 'REFUSED', 'cause': str(error), 'type': type(error).__name__}))
        return 2


if __name__ == '__main__':
    raise SystemExit(main())
